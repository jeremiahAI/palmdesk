//! Strict ZIP reader and stored-entry writer for signed Sill Windows update archives.
use crate::update::manifest::{
    MAX_ARCHIVE_BYTES, Manifest, ManifestFile, hex_encode, valid_payload_name,
};
use anyhow::{Context, Result, bail, ensure};
use flate2::{Crc, read::DeflateDecoder};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    path::Path,
};

const SIG_LFH: u32 = 0x0403_4b50;
const SIG_CDH: u32 = 0x0201_4b50;
const SIG_EOCD: u32 = 0x0605_4b50;
const SIG_ZIP64_LOCATOR: u32 = 0x0706_4b50;
const SIG_ZIP64_EOCD: u32 = 0x0606_4b50;

const METHOD_STORED: u16 = 0;
const METHOD_DEFLATE: u16 = 8;

/// Allowed general-purpose flags: UTF-8 (bit 11) and deflate compression-level hints (bits 1..=2).
/// Encryption (bit 0), data descriptor (bit 3), strong encryption (bit 6), masked CD (bit 13), etc. are refused.
const ALLOWED_FLAGS_MASK: u16 = 0x0806;

#[derive(Clone, Debug)]
struct CdEntry {
    name: String,
    flags: u16,
    method: u16,
    crc32: u32,
    compressed_size: u32,
    uncompressed_size: u32,
    local_header_offset: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ZipSummary {
    pub zip_size: u64,
    pub zip_sha256: String,
    pub files: Vec<ManifestFile>,
}

fn read_u16_le(buf: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([buf[off], buf[off + 1]])
}

fn read_u32_le(buf: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]])
}

fn check_no_zip64_extra(extra: &[u8]) -> Result<()> {
    let mut off = 0;
    while off + 4 <= extra.len() {
        let header_id = read_u16_le(extra, off);
        let data_size = read_u16_le(extra, off + 2) as usize;
        ensure!(header_id != 0x0001, "zip64 extra field is not allowed");
        off = off
            .checked_add(4)
            .and_then(|o| o.checked_add(data_size))
            .filter(|&o| o <= extra.len())
            .context("malformed zip extra field")?;
    }
    ensure!(off == extra.len(), "trailing bytes in zip extra field");
    Ok(())
}

fn parse_central_directory<R: Read + Seek>(reader: &mut R) -> Result<(Vec<CdEntry>, u64)> {
    let file_len = reader.seek(SeekFrom::End(0))?;
    ensure!(
        (22..=MAX_ARCHIVE_BYTES).contains(&file_len),
        "zip size is out of bounds"
    );

    let tail_len = file_len.min(22 + 65_535) as usize;
    let tail_start = file_len - tail_len as u64;
    reader.seek(SeekFrom::Start(tail_start))?;
    let mut tail = vec![0u8; tail_len];
    reader.read_exact(&mut tail)?;

    // Locate EOCD such that comment_len reaches the exact end of the file.
    let mut eocd_rel = None;
    for pos in (0..=tail_len - 22).rev() {
        if read_u32_le(&tail, pos) == SIG_EOCD {
            let comment_len = read_u16_le(&tail, pos + 20) as usize;
            if pos + 22 + comment_len == tail_len {
                eocd_rel = Some(pos);
                break;
            }
        }
    }
    let eocd_rel = eocd_rel.context("missing zip end-of-central-directory record")?;
    let eocd_offset = tail_start + eocd_rel as u64;

    // Refuse ZIP64 locator immediately preceding EOCD.
    if eocd_rel >= 20 && read_u32_le(&tail, eocd_rel - 20) == SIG_ZIP64_LOCATOR {
        bail!("zip64 archives are not allowed");
    }

    let disk_no = read_u16_le(&tail, eocd_rel + 4);
    let cd_disk = read_u16_le(&tail, eocd_rel + 6);
    let entries_disk = read_u16_le(&tail, eocd_rel + 8);
    let entries_total = read_u16_le(&tail, eocd_rel + 10);
    let cd_size = read_u32_le(&tail, eocd_rel + 12);
    let cd_offset = read_u32_le(&tail, eocd_rel + 16);

    ensure!(
        disk_no == 0 && cd_disk == 0 && entries_disk == entries_total,
        "multi-disk zip archives are not allowed"
    );
    ensure!(
        entries_total != 0xFFFF && cd_size != 0xFFFF_FFFF && cd_offset != 0xFFFF_FFFF,
        "zip64 archives are not allowed"
    );
    ensure!(entries_total > 0, "zip archive is empty");
    ensure!(
        u64::from(cd_offset) + u64::from(cd_size) == eocd_offset,
        "zip central directory bounds do not match archive layout"
    );

    reader.seek(SeekFrom::Start(u64::from(cd_offset)))?;
    let mut cd_bytes = vec![0u8; cd_size as usize];
    reader.read_exact(&mut cd_bytes)?;

    let mut off = 0usize;
    let mut entries = Vec::with_capacity(entries_total as usize);
    let mut seen_names = HashSet::new();
    let mut seen_lower = HashSet::new();
    let mut total_uncompressed: u64 = 0;

    for _ in 0..entries_total {
        ensure!(off + 46 <= cd_bytes.len(), "truncated central directory entry");
        let sig = read_u32_le(&cd_bytes, off);
        ensure!(sig != SIG_ZIP64_EOCD, "zip64 archives are not allowed");
        ensure!(sig == SIG_CDH, "invalid central directory signature");

        let version_made_by = read_u16_le(&cd_bytes, off + 4);
        let flags = read_u16_le(&cd_bytes, off + 8);
        let method = read_u16_le(&cd_bytes, off + 10);
        let crc32 = read_u32_le(&cd_bytes, off + 16);
        let compressed_size = read_u32_le(&cd_bytes, off + 20);
        let uncompressed_size = read_u32_le(&cd_bytes, off + 24);
        let name_len = read_u16_le(&cd_bytes, off + 28) as usize;
        let extra_len = read_u16_le(&cd_bytes, off + 30) as usize;
        let comment_len = read_u16_le(&cd_bytes, off + 32) as usize;
        let start_disk = read_u16_le(&cd_bytes, off + 34);
        let ext_attr = read_u32_le(&cd_bytes, off + 38);
        let local_header_offset = read_u32_le(&cd_bytes, off + 42);

        ensure!(start_disk == 0, "multi-disk zip entry is not allowed");
        ensure!(
            compressed_size != 0xFFFF_FFFF
                && uncompressed_size != 0xFFFF_FFFF
                && local_header_offset != 0xFFFF_FFFF,
            "zip64 entry is not allowed"
        );
        ensure!(flags & 0x0001 == 0, "encrypted zip entry is not allowed");
        ensure!(
            flags & !ALLOWED_FLAGS_MASK == 0,
            "unsupported zip entry flags"
        );
        ensure!(
            matches!(method, METHOD_STORED | METHOD_DEFLATE),
            "unsupported zip compression method"
        );
        if method == METHOD_STORED {
            ensure!(
                compressed_size == uncompressed_size,
                "stored entry compressed size differs from uncompressed size"
            );
        }
        // Refuse DOS directory bit (0x10) and Unix non-regular file modes (dir/symlink/etc.).
        ensure!(ext_attr & 0x10 == 0, "directories are not allowed in zip");
        if (version_made_by >> 8) == 3 {
            let mode = (ext_attr >> 16) & 0o170000;
            ensure!(
                mode == 0 || mode == 0o100000,
                "non-regular file entry is not allowed in zip"
            );
        }

        let header_end = off + 46;
        let name_end = header_end + name_len;
        let extra_end = name_end + extra_len;
        let next_off = extra_end + comment_len;
        ensure!(next_off <= cd_bytes.len(), "truncated central directory data");

        let name = std::str::from_utf8(&cd_bytes[header_end..name_end])
            .context("zip entry name is not UTF-8")?
            .to_owned();
        ensure!(valid_payload_name(&name), "disallowed zip entry name: {name}");
        ensure!(
            seen_names.insert(name.clone()) && seen_lower.insert(name.to_ascii_lowercase()),
            "duplicate zip entry name: {name}"
        );
        check_no_zip64_extra(&cd_bytes[name_end..extra_end])?;

        total_uncompressed = total_uncompressed
            .checked_add(u64::from(uncompressed_size))
            .filter(|&t| t <= MAX_ARCHIVE_BYTES)
            .context("zip total uncompressed size exceeds 512 MB")?;

        entries.push(CdEntry {
            name,
            flags,
            method,
            crc32,
            compressed_size,
            uncompressed_size,
            local_header_offset,
        });
        off = next_off;
    }

    ensure!(off == cd_bytes.len(), "trailing bytes in central directory");
    Ok((entries, u64::from(cd_offset)))
}

fn read_local_header_and_data_range<R: Read + Seek>(
    reader: &mut R,
    entry: &CdEntry,
    cd_offset: u64,
) -> Result<(u64, u64)> {
    let start = u64::from(entry.local_header_offset);
    ensure!(start + 30 <= cd_offset, "local header offset out of bounds");
    reader.seek(SeekFrom::Start(start))?;
    let mut lfh = [0u8; 30];
    reader.read_exact(&mut lfh)?;
    ensure!(read_u32_le(&lfh, 0) == SIG_LFH, "invalid local file header signature");

    let flags = read_u16_le(&lfh, 6);
    let method = read_u16_le(&lfh, 8);
    let crc32 = read_u32_le(&lfh, 14);
    let compressed_size = read_u32_le(&lfh, 18);
    let uncompressed_size = read_u32_le(&lfh, 22);
    let name_len = read_u16_le(&lfh, 26) as usize;
    let extra_len = read_u16_le(&lfh, 28) as usize;

    ensure!(
        flags == entry.flags
            && method == entry.method
            && crc32 == entry.crc32
            && compressed_size == entry.compressed_size
            && uncompressed_size == entry.uncompressed_size,
        "local header does not match central directory for {}",
        entry.name
    );

    let data_start = start
        .checked_add(30)
        .and_then(|o| o.checked_add(name_len as u64))
        .and_then(|o| o.checked_add(extra_len as u64))
        .context("local header overflow")?;
    let data_end = data_start
        .checked_add(u64::from(compressed_size))
        .filter(|&e| e <= cd_offset)
        .context("entry data extends past central directory")?;

    let mut name_buf = vec![0u8; name_len];
    reader.read_exact(&mut name_buf)?;
    ensure!(
        name_buf.as_slice() == entry.name.as_bytes(),
        "local header filename mismatch"
    );
    let mut extra_buf = vec![0u8; extra_len];
    reader.read_exact(&mut extra_buf)?;
    check_no_zip64_extra(&extra_buf)?;

    Ok((data_start, data_end))
}

fn ensure_non_overlapping(mut ranges: Vec<(u64, u64)>) -> Result<()> {
    ranges.sort_unstable_by_key(|&(start, _)| start);
    for pair in ranges.windows(2) {
        ensure!(pair[0].1 <= pair[1].0, "overlapping zip entries are not allowed");
    }
    Ok(())
}

fn stream_entry<R: Read + Seek, W: Write>(
    reader: &mut R,
    entry: &CdEntry,
    data_start: u64,
    mut out: Option<&mut W>,
) -> Result<(u64, String)> {
    reader.seek(SeekFrom::Start(data_start))?;
    let limited = reader.take(u64::from(entry.compressed_size));
    let mut hasher = Sha256::new();
    let mut crc = Crc::new();
    let mut written: u64 = 0;
    let mut buf = [0u8; 64 * 1024];

    let mut copy_loop = |src: &mut dyn Read,
                     hasher: &mut Sha256,
                     crc: &mut Crc,
                     written: &mut u64,
                     out: &mut Option<&mut W>|
     -> Result<()> {
        loop {
            let n = src.read(&mut buf)?;
            if n == 0 {
                break;
            }
            *written = written
                .checked_add(n as u64)
                .filter(|&w| w <= u64::from(entry.uncompressed_size))
                .context("zip entry expanded beyond declared size")?;
            hasher.update(&buf[..n]);
            crc.update(&buf[..n]);
            if let Some(w) = out.as_mut() {
                w.write_all(&buf[..n])?;
            }
        }
        Ok(())
    };

    match entry.method {
        METHOD_STORED => {
            let mut src = limited;
            copy_loop(&mut src, &mut hasher, &mut crc, &mut written, &mut out)?;
        }
        METHOD_DEFLATE => {
            let mut decoder = DeflateDecoder::new(limited);
            copy_loop(&mut decoder, &mut hasher, &mut crc, &mut written, &mut out)?;
        }
        _ => bail!("unsupported zip compression method"),
    }

    ensure!(
        written == u64::from(entry.uncompressed_size),
        "zip entry {} truncated (got {written}, expected {})",
        entry.name,
        entry.uncompressed_size
    );
    ensure!(
        crc.sum() == entry.crc32,
        "zip entry {} CRC-32 mismatch",
        entry.name
    );

    Ok((written, hex_encode(&hasher.finalize())))
}

/// Extract a zip into `dest_dir`, strictly validating every entry against `manifest`.
/// Every file is created with `create_new(true)`.
pub fn extract_and_verify(zip_path: &Path, manifest: &Manifest, dest_dir: &Path) -> Result<()> {
    let mut file = File::open(zip_path)?;
    extract_reader(&mut file, manifest, Some(dest_dir))
}

/// Verify a zip against `manifest` without writing files to disk.
pub fn verify_against_manifest(zip_path: &Path, manifest: &Manifest) -> Result<()> {
    let mut file = File::open(zip_path)?;
    extract_reader(&mut file, manifest, None)
}

fn extract_reader<R: Read + Seek>(
    reader: &mut R,
    manifest: &Manifest,
    dest_dir: Option<&Path>,
) -> Result<()> {
    let (entries, cd_offset) = parse_central_directory(reader)?;

    let expected_map: HashMap<&str, &ManifestFile> = manifest
        .files
        .iter()
        .map(|f| (f.name.as_str(), f))
        .collect();
    ensure!(
        entries.len() == expected_map.len(),
        "zip entry count ({}) does not match manifest ({})",
        entries.len(),
        expected_map.len()
    );

    let mut ranges = Vec::with_capacity(entries.len());
    let mut data_starts = Vec::with_capacity(entries.len());
    for entry in &entries {
        let mf = expected_map
            .get(entry.name.as_str())
            .with_context(|| format!("zip entry {} is not listed in the manifest", entry.name))?;
        ensure!(
            u64::from(entry.uncompressed_size) == mf.size,
            "zip entry {} size does not match manifest",
            entry.name
        );
        let (data_start, data_end) = read_local_header_and_data_range(reader, entry, cd_offset)?;
        ranges.push((u64::from(entry.local_header_offset), data_end));
        data_starts.push(data_start);
    }
    ensure_non_overlapping(ranges)?;

    let mut total_written: u64 = 0;
    for (entry, data_start) in entries.iter().zip(data_starts) {
        let mf = expected_map[entry.name.as_str()];
        let (size, sha256) = if let Some(dir) = dest_dir {
            let out_path = dir.join(&entry.name);
            let mut out_file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&out_path)
                .with_context(|| format!("create {}", out_path.display()))?;
            let res = stream_entry(reader, entry, data_start, Some(&mut out_file))?;
            out_file.sync_all()?;
            res
        } else {
            let mut sink: Option<&mut io::Sink> = None;
            stream_entry(reader, entry, data_start, sink.take())?
        };

        ensure!(
            size == mf.size && sha256 == mf.sha256,
            "extracted file {} did not match manifest hash/size",
            entry.name
        );
        total_written = total_written
            .checked_add(size)
            .filter(|&t| t <= MAX_ARCHIVE_BYTES)
            .context("extracted total exceeds 512 MB")?;
    }

    Ok(())
}

/// Strictly inspect a zip (for `sill-update-sign sign`), returning the zip's own
/// size/sha256 and sorted `ManifestFile` entries.
pub fn inspect_zip(zip_path: &Path) -> Result<ZipSummary> {
    let mut file = File::open(zip_path)?;
    let (zip_size, zip_sha256) = hash_file(&mut file)?;
    ensure!(
        zip_size > 0 && zip_size <= MAX_ARCHIVE_BYTES,
        "zip size is out of bounds"
    );

    let (entries, cd_offset) = parse_central_directory(&mut file)?;
    let mut ranges = Vec::with_capacity(entries.len());
    let mut data_starts = Vec::with_capacity(entries.len());
    for entry in &entries {
        let (data_start, data_end) = read_local_header_and_data_range(&mut file, entry, cd_offset)?;
        ranges.push((u64::from(entry.local_header_offset), data_end));
        data_starts.push(data_start);
    }
    ensure_non_overlapping(ranges)?;

    let mut files = Vec::with_capacity(entries.len());
    for (entry, data_start) in entries.iter().zip(data_starts) {
        let mut sink: Option<&mut io::Sink> = None;
        let (size, sha256) = stream_entry(&mut file, entry, data_start, sink.take())?;
        ensure!(size > 0, "empty file {} is not allowed", entry.name);
        files.push(ManifestFile {
            sha256,
            size,
            name: entry.name.clone(),
        });
    }
    files.sort_by(|a, b| a.name.cmp(&b.name));

    Ok(ZipSummary {
        zip_size,
        zip_sha256,
        files,
    })
}

pub fn hash_file(file: &mut File) -> Result<(u64, String)> {
    file.seek(SeekFrom::Start(0))?;
    let mut hasher = Sha256::new();
    let mut total: u64 = 0;
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        total = total
            .checked_add(n as u64)
            .context("file size overflow")?;
        hasher.update(&buf[..n]);
    }
    Ok((total, hex_encode(&hasher.finalize())))
}

/// Write a stored-entry ZIP archive from `(name, source_path)` pairs.
pub fn write_zip(out_path: &Path, entries: &[(&str, &Path)]) -> Result<()> {
    let mut loaded = Vec::with_capacity(entries.len());
    let mut total: u64 = 0;
    for &(name, path) in entries {
        ensure!(valid_payload_name(name), "invalid payload file name: {name}");
        let meta = fs::symlink_metadata(path)
            .with_context(|| format!("missing payload file {}", path.display()))?;
        ensure!(
            meta.is_file() && meta.len() > 0,
            "payload file must be a non-empty regular file: {}",
            path.display()
        );
        total = total
            .checked_add(meta.len())
            .filter(|&t| t <= MAX_ARCHIVE_BYTES)
            .context("payload exceeds 512 MB")?;
        let data = fs::read(path)?;
        loaded.push((name, data));
    }
    let refs: Vec<(&str, &[u8])> = loaded.iter().map(|(n, d)| (*n, d.as_slice())).collect();
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(out_path)?;
    write_stored_zip(&mut file, &refs)?;
    file.sync_all()?;
    Ok(())
}

/// Write a stored-entry ZIP archive to any `Write`.
pub fn write_stored_zip<W: Write>(out: &mut W, entries: &[(&str, &[u8])]) -> Result<()> {
    ensure!(!entries.is_empty(), "cannot write an empty zip");
    ensure!(entries.len() < 0xFFFF, "too many zip entries");

    let mut seen = HashSet::new();
    let mut total: u64 = 0;
    let mut cd = Vec::new();
    let mut offset: u64 = 0;

    for &(name, data) in entries {
        ensure!(valid_payload_name(name), "invalid payload file name: {name}");
        ensure!(
            seen.insert(name.to_ascii_lowercase()),
            "duplicate zip entry name: {name}"
        );
        ensure!(!data.is_empty(), "empty zip entry is not allowed: {name}");
        let size = u32::try_from(data.len()).context("entry too large")?;
        total = total
            .checked_add(u64::from(size))
            .filter(|&t| t <= MAX_ARCHIVE_BYTES)
            .context("zip total exceeds 512 MB")?;
        let lfh_offset = u32::try_from(offset).context("zip offset exceeds 32-bit limit")?;

        let mut crc = Crc::new();
        crc.update(data);
        let crc32 = crc.sum();
        let name_bytes = name.as_bytes();
        let name_len = u16::try_from(name_bytes.len()).context("name too long")?;

        // Local file header (30 bytes + name)
        let mut lfh = [0u8; 30];
        lfh[0..4].copy_from_slice(&SIG_LFH.to_le_bytes());
        lfh[4..6].copy_from_slice(&20u16.to_le_bytes()); // version needed: 2.0
        lfh[6..8].copy_from_slice(&0u16.to_le_bytes()); // flags
        lfh[8..10].copy_from_slice(&METHOD_STORED.to_le_bytes());
        lfh[14..18].copy_from_slice(&crc32.to_le_bytes());
        lfh[18..22].copy_from_slice(&size.to_le_bytes());
        lfh[22..26].copy_from_slice(&size.to_le_bytes());
        lfh[26..28].copy_from_slice(&name_len.to_le_bytes());
        out.write_all(&lfh)?;
        out.write_all(name_bytes)?;
        out.write_all(data)?;
        offset = offset
            .checked_add(30 + u64::from(name_len) + u64::from(size))
            .context("zip size overflow")?;

        // Central directory header (46 bytes + name)
        let mut cdh = [0u8; 46];
        cdh[0..4].copy_from_slice(&SIG_CDH.to_le_bytes());
        cdh[4..6].copy_from_slice(&20u16.to_le_bytes()); // version made by: DOS 2.0
        cdh[6..8].copy_from_slice(&20u16.to_le_bytes()); // version needed: 2.0
        cdh[8..10].copy_from_slice(&0u16.to_le_bytes()); // flags
        cdh[10..12].copy_from_slice(&METHOD_STORED.to_le_bytes());
        cdh[16..20].copy_from_slice(&crc32.to_le_bytes());
        cdh[20..24].copy_from_slice(&size.to_le_bytes());
        cdh[24..28].copy_from_slice(&size.to_le_bytes());
        cdh[28..30].copy_from_slice(&name_len.to_le_bytes());
        cdh[42..46].copy_from_slice(&lfh_offset.to_le_bytes());
        cd.extend_from_slice(&cdh);
        cd.extend_from_slice(name_bytes);
    }

    let cd_offset = u32::try_from(offset).context("central directory offset overflow")?;
    let cd_size = u32::try_from(cd.len()).context("central directory size overflow")?;
    let count = entries.len() as u16;
    out.write_all(&cd)?;

    let mut eocd = [0u8; 22];
    eocd[0..4].copy_from_slice(&SIG_EOCD.to_le_bytes());
    eocd[8..10].copy_from_slice(&count.to_le_bytes());
    eocd[10..12].copy_from_slice(&count.to_le_bytes());
    eocd[12..16].copy_from_slice(&cd_size.to_le_bytes());
    eocd[16..20].copy_from_slice(&cd_offset.to_le_bytes());
    out.write_all(&eocd)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::update::manifest::build_and_sign;
    use flate2::{Compression, write::DeflateEncoder};

    const SEED: [u8; 32] = [0x11; 32];

    fn make_deflate_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut cd = Vec::new();
        for &(name, data) in entries {
            let mut crc = Crc::new();
            crc.update(data);
            let crc32 = crc.sum();
            let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
            enc.write_all(data).unwrap();
            let comp = enc.finish().unwrap();

            let off = out.len() as u32;
            let name_bytes = name.as_bytes();
            let mut lfh = [0u8; 30];
            lfh[0..4].copy_from_slice(&SIG_LFH.to_le_bytes());
            lfh[4..6].copy_from_slice(&20u16.to_le_bytes());
            lfh[8..10].copy_from_slice(&METHOD_DEFLATE.to_le_bytes());
            lfh[14..18].copy_from_slice(&crc32.to_le_bytes());
            lfh[18..22].copy_from_slice(&(comp.len() as u32).to_le_bytes());
            lfh[22..26].copy_from_slice(&(data.len() as u32).to_le_bytes());
            lfh[26..28].copy_from_slice(&(name_bytes.len() as u16).to_le_bytes());
            out.extend_from_slice(&lfh);
            out.extend_from_slice(name_bytes);
            out.extend_from_slice(&comp);

            let mut cdh = [0u8; 46];
            cdh[0..4].copy_from_slice(&SIG_CDH.to_le_bytes());
            cdh[4..6].copy_from_slice(&20u16.to_le_bytes());
            cdh[6..8].copy_from_slice(&20u16.to_le_bytes());
            cdh[10..12].copy_from_slice(&METHOD_DEFLATE.to_le_bytes());
            cdh[16..20].copy_from_slice(&crc32.to_le_bytes());
            cdh[20..24].copy_from_slice(&(comp.len() as u32).to_le_bytes());
            cdh[24..28].copy_from_slice(&(data.len() as u32).to_le_bytes());
            cdh[28..30].copy_from_slice(&(name_bytes.len() as u16).to_le_bytes());
            cdh[42..46].copy_from_slice(&off.to_le_bytes());
            cd.extend_from_slice(&cdh);
            cd.extend_from_slice(name_bytes);
        }
        let cd_off = out.len() as u32;
        let cd_size = cd.len() as u32;
        let count = entries.len() as u16;
        out.extend_from_slice(&cd);
        let mut eocd = [0u8; 22];
        eocd[0..4].copy_from_slice(&SIG_EOCD.to_le_bytes());
        eocd[8..10].copy_from_slice(&count.to_le_bytes());
        eocd[10..12].copy_from_slice(&count.to_le_bytes());
        eocd[12..16].copy_from_slice(&cd_size.to_le_bytes());
        eocd[16..20].copy_from_slice(&cd_off.to_le_bytes());
        out.extend_from_slice(&eocd);
        out
    }

    fn sign_for_zip(zip_path: &Path) -> Manifest {
        let summary = inspect_zip(zip_path).unwrap();
        let bytes = build_and_sign(
            &SEED,
            "v0.2.0",
            12,
            summary.zip_size,
            &summary.zip_sha256,
            &summary.files,
            "2026-11-12T03:00:00Z",
        )
        .unwrap();
        Manifest::parse(&bytes).unwrap()
    }

    #[test]
    fn stored_and_deflate_roundtrip_extract_and_verify() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("src");
        fs::create_dir(&src).unwrap();
        fs::write(src.join("sill-windows.exe"), b"MZ-fake-exe-payload").unwrap();
        fs::write(src.join("avcodec-62.dll"), vec![0x5a; 4096]).unwrap();

        // Stored zip
        let stored_zip = tmp.path().join("stored.zip");
        write_zip(
            &stored_zip,
            &[
                ("avcodec-62.dll", &src.join("avcodec-62.dll")),
                ("sill-windows.exe", &src.join("sill-windows.exe")),
            ],
        )
        .unwrap();
        let manifest = sign_for_zip(&stored_zip);
        let out_stored = tmp.path().join("out_stored");
        fs::create_dir(&out_stored).unwrap();
        extract_and_verify(&stored_zip, &manifest, &out_stored).unwrap();
        assert_eq!(
            fs::read(out_stored.join("sill-windows.exe")).unwrap(),
            b"MZ-fake-exe-payload"
        );
        assert_eq!(
            fs::read(out_stored.join("avcodec-62.dll")).unwrap(),
            vec![0x5a; 4096]
        );

        // create_new refuses extracting into an already-populated folder
        assert!(extract_and_verify(&stored_zip, &manifest, &out_stored).is_err());

        // Deflate zip
        let deflate_zip = tmp.path().join("deflate.zip");
        let deflate_bytes = make_deflate_zip(&[
            ("avcodec-62.dll", &vec![0x5a; 4096]),
            ("sill-windows.exe", b"MZ-fake-exe-payload"),
        ]);
        fs::write(&deflate_zip, deflate_bytes).unwrap();
        let manifest = sign_for_zip(&deflate_zip);
        let out_deflate = tmp.path().join("out_deflate");
        fs::create_dir(&out_deflate).unwrap();
        extract_and_verify(&deflate_zip, &manifest, &out_deflate).unwrap();
        assert_eq!(
            fs::read(out_deflate.join("sill-windows.exe")).unwrap(),
            b"MZ-fake-exe-payload"
        );
    }

    #[test]
    fn refuses_bad_method_encryption_zip64_path_traversal_duplicates_and_hash_mismatch() {
        let tmp = tempfile::tempdir().unwrap();
        let mut base = Vec::new();
        write_stored_zip(&mut base, &[("sill-windows.exe", b"payload-1234")]).unwrap();
        let zip_path = tmp.path().join("base.zip");
        fs::write(&zip_path, &base).unwrap();
        let manifest = sign_for_zip(&zip_path);

        // Tamper manifest hash -> extraction fails
        let mut bad_hash = manifest.clone();
        bad_hash.files[0].sha256 = "0".repeat(64);
        let out = tmp.path().join("out_bad_hash");
        fs::create_dir(&out).unwrap();
        assert!(extract_and_verify(&zip_path, &bad_hash, &out).is_err());

        // Extra entry not in manifest -> refused
        let mut extra = Vec::new();
        write_stored_zip(
            &mut extra,
            &[("sill-windows.exe", b"payload-1234"), ("extra.dll", b"x")],
        )
        .unwrap();
        let extra_path = tmp.path().join("extra.zip");
        fs::write(&extra_path, &extra).unwrap();
        let out2 = tmp.path().join("out_extra");
        fs::create_dir(&out2).unwrap();
        assert!(extract_and_verify(&extra_path, &manifest, &out2).is_err());

        // Encrypted flag bit 0 -> refused
        let mut enc = base.clone();
        let cd_pos = enc.windows(4).position(|w| w == SIG_CDH.to_le_bytes()).unwrap();
        enc[6] |= 1;
        enc[cd_pos + 8] |= 1;
        let enc_path = tmp.path().join("enc.zip");
        fs::write(&enc_path, &enc).unwrap();
        assert!(inspect_zip(&enc_path).is_err());

        // Unsupported compression method (9 = deflate64) -> refused
        let mut bad_method = base.clone();
        bad_method[8] = 9;
        bad_method[cd_pos + 10] = 9;
        let method_path = tmp.path().join("method.zip");
        fs::write(&method_path, &bad_method).unwrap();
        assert!(inspect_zip(&method_path).is_err());

        // Path traversal name -> refused
        let mut traversal = base.clone();
        let name_pos = traversal
            .windows(b"sill-windows.exe".len())
            .position(|w| w == b"sill-windows.exe")
            .unwrap();
        traversal[name_pos..name_pos + 3].copy_from_slice(b"../");
        let cd_name_pos = cd_pos + 46;
        traversal[cd_name_pos..cd_name_pos + 3].copy_from_slice(b"../");
        let trav_path = tmp.path().join("trav.zip");
        fs::write(&trav_path, &traversal).unwrap();
        assert!(inspect_zip(&trav_path).is_err());

        // Duplicate entry names -> refused
        let mut dup = Vec::new();
        let name = b"sill-windows.exe";
        let data = b"abc";
        let mut crc = Crc::new();
        crc.update(data);
        let crc32 = crc.sum();
        let mut cd = Vec::new();
        for _ in 0..2 {
            let off = dup.len() as u32;
            let mut lfh = [0u8; 30];
            lfh[0..4].copy_from_slice(&SIG_LFH.to_le_bytes());
            lfh[14..18].copy_from_slice(&crc32.to_le_bytes());
            lfh[18..22].copy_from_slice(&3u32.to_le_bytes());
            lfh[22..26].copy_from_slice(&3u32.to_le_bytes());
            lfh[26..28].copy_from_slice(&(name.len() as u16).to_le_bytes());
            dup.extend_from_slice(&lfh);
            dup.extend_from_slice(name);
            dup.extend_from_slice(data);
            let mut cdh = [0u8; 46];
            cdh[0..4].copy_from_slice(&SIG_CDH.to_le_bytes());
            cdh[16..20].copy_from_slice(&crc32.to_le_bytes());
            cdh[20..24].copy_from_slice(&3u32.to_le_bytes());
            cdh[24..28].copy_from_slice(&3u32.to_le_bytes());
            cdh[28..30].copy_from_slice(&(name.len() as u16).to_le_bytes());
            cdh[42..46].copy_from_slice(&off.to_le_bytes());
            cd.extend_from_slice(&cdh);
            cd.extend_from_slice(name);
        }
        let cd_off = dup.len() as u32;
        let cd_size = cd.len() as u32;
        dup.extend_from_slice(&cd);
        let mut eocd = [0u8; 22];
        eocd[0..4].copy_from_slice(&SIG_EOCD.to_le_bytes());
        eocd[8..10].copy_from_slice(&2u16.to_le_bytes());
        eocd[10..12].copy_from_slice(&2u16.to_le_bytes());
        eocd[12..16].copy_from_slice(&cd_size.to_le_bytes());
        eocd[16..20].copy_from_slice(&cd_off.to_le_bytes());
        dup.extend_from_slice(&eocd);
        let dup_path = tmp.path().join("dup.zip");
        fs::write(&dup_path, &dup).unwrap();
        assert!(inspect_zip(&dup_path).is_err());
    }
}
