//! This PC's clipboard, read and written for the stream window (the Windows host's own code in
//! src/clipboard_windows.rs does the same for its side).
use crate::clipboard::FromHost;
use anyhow::{Result, ensure};
use windows::{
    Win32::{
        Foundation::*,
        System::{DataExchange::*, Memory::*},
    },
    core::w,
};

const CF_DIB: u32 = 8;
const CF_UNICODETEXT: u32 = 13;

/// What the clipboard holds now, as far as this viewer sends it.
#[derive(Default)]
pub struct Local {
    /// Marked by a password manager or clipboard tool as not to be shared or kept.
    pub private: bool,
    /// Written by this viewer from a host.
    pub own: bool,
    pub text: Option<String>,
    pub png: Option<Vec<u8>>,
}

struct Board;
impl Drop for Board {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseClipboard();
        }
    }
}
fn open(hwnd: HWND) -> Result<Board> {
    // Another app can hold the clipboard for a moment after a copy.
    for _ in 0..5 {
        if unsafe { OpenClipboard(Some(hwnd)) }.is_ok() {
            return Ok(Board);
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    anyhow::bail!("the clipboard is busy")
}
fn marker() -> &'static [u8; 16] {
    static MARKER: std::sync::OnceLock<[u8; 16]> = std::sync::OnceLock::new();
    MARKER.get_or_init(|| {
        use std::hash::{BuildHasher, Hasher};
        let mut out = [0; 16];
        for half in out.chunks_mut(8) {
            let mut h = std::collections::hash_map::RandomState::new().build_hasher();
            h.write_u32(std::process::id());
            half.copy_from_slice(&h.finish().to_le_bytes());
        }
        out
    })
}
fn origin() -> u32 {
    unsafe { RegisterClipboardFormatW(w!("PalmdeskClipboardOrigin")) }
}
unsafe fn get_bytes(format: u32, cap: usize) -> Result<Vec<u8>> {
    unsafe {
        let h = HGLOBAL(GetClipboardData(format)?.0);
        let n = GlobalSize(h);
        ensure!(n > 0 && n <= cap, "clipboard allocation size");
        let ptr = GlobalLock(h);
        ensure!(!ptr.is_null(), "clipboard lock");
        let bytes = std::slice::from_raw_parts(ptr as *const u8, n).to_vec();
        let _ = GlobalUnlock(h);
        Ok(bytes)
    }
}
/// Memory holding `bytes`, ready for SetClipboardData, which takes it over.
unsafe fn global(bytes: &[u8]) -> Result<HGLOBAL> {
    unsafe {
        let h = GlobalAlloc(GMEM_MOVEABLE, bytes.len())?;
        let ptr = GlobalLock(h);
        if ptr.is_null() {
            let _ = GlobalFree(Some(h));
            anyhow::bail!("clipboard write lock");
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr as *mut u8, bytes.len());
        let _ = GlobalUnlock(h);
        Ok(h)
    }
}
pub fn sequence() -> u32 {
    unsafe { GetClipboardSequenceNumber() }
}
/// Reads text, or with `images` a PNG (the "PNG" format, else CF_DIB made PNG).
pub fn read(hwnd: HWND, images: bool) -> Result<Local> {
    let _board = open(hwnd)?;
    let mut local = Local::default();
    unsafe {
        let available = |f: u32| IsClipboardFormatAvailable(f).is_ok();
        let exclude = RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing"));
        let history = RegisterClipboardFormatW(w!("CanIncludeInClipboardHistory"));
        local.private = available(exclude)
            || (available(history) && get_bytes(history, 64).is_ok_and(|b| b.get(..4) == Some(&[0; 4])));
        local.own = available(origin())
            && get_bytes(origin(), 64).is_ok_and(|b| b.get(..16) == Some(marker().as_slice()));
        if local.private || local.own {
            return Ok(local);
        }
        if available(CF_UNICODETEXT) {
            let bytes = get_bytes(CF_UNICODETEXT, 8 << 20)?;
            let units: Vec<u16> = bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|b| u16::from_le_bytes(*b))
                .take_while(|u| *u != 0)
                .collect();
            local.text = Some(String::from_utf16_lossy(&units)).filter(|t| !t.is_empty());
        }
        if local.text.is_none() && images {
            let png = RegisterClipboardFormatW(w!("PNG"));
            if available(png) {
                let bytes = get_bytes(png, 64 << 20)?;
                if crate::clipboard::image_type(&bytes) == Some("png") {
                    local.png = Some(bytes);
                }
            } else if available(CF_DIB) {
                local.png = Some(dib_png(&get_bytes(CF_DIB, 128 << 20)?)?);
            }
        }
    }
    Ok(local)
}
/// CF_DIB is a packed BITMAPINFO without the 14-byte BMP file header.
fn dib_png(dib: &[u8]) -> Result<Vec<u8>> {
    use image::ImageDecoder;
    ensure!(dib.len() >= 40, "short clipboard DIB");
    let header = u32::from_le_bytes(dib[0..4].try_into()?) as usize;
    let bits = u16::from_le_bytes(dib[14..16].try_into()?);
    let compression = u32::from_le_bytes(dib[16..20].try_into()?);
    let used = u32::from_le_bytes(dib[32..36].try_into()?) as usize;
    let colors = if used > 0 {
        used
    } else if bits <= 8 {
        1usize << bits
    } else {
        0
    };
    let masks = if header == 40 && compression == 3 { 12 } else { 0 };
    let offset = 14usize
        .checked_add(header)
        .and_then(|n| n.checked_add(colors.checked_mul(4)?))
        .and_then(|n| n.checked_add(masks))
        .ok_or_else(|| anyhow::anyhow!("DIB size overflow"))?;
    ensure!(header >= 40 && offset <= dib.len() + 14, "bad DIB offset");
    let mut bmp = b"BM".to_vec();
    bmp.extend(((dib.len() + 14) as u32).to_le_bytes());
    bmp.extend([0u8; 4]);
    bmp.extend((offset as u32).to_le_bytes());
    bmp.extend(dib);
    let mut decoder = image::codecs::bmp::BmpDecoder::new(std::io::Cursor::new(&bmp))?;
    decoder.set_limits(limits())?;
    let image = image::DynamicImage::from_decoder(decoder)?;
    let mut png = std::io::Cursor::new(vec![]);
    image.write_to(&mut png, image::ImageFormat::Png)?;
    Ok(png.into_inner())
}
fn limits() -> image::Limits {
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(128 * 1024 * 1024);
    limits
}
/// Writes a host's copy, marked as this viewer's; the clipboard's sequence number after it.
pub fn write(hwnd: HWND, clip: &FromHost) -> Result<u32> {
    let mut formats: Vec<(u32, Vec<u8>)> = vec![];
    match clip {
        FromHost::Text(text) => formats.push((
            CF_UNICODETEXT,
            text.encode_utf16().chain(Some(0)).flat_map(u16::to_le_bytes).collect(),
        )),
        FromHost::Image(bytes) => {
            let format = if crate::clipboard::image_type(bytes) == Some("png") {
                image::ImageFormat::Png
            } else {
                image::ImageFormat::Jpeg
            };
            let mut reader = image::ImageReader::with_format(std::io::Cursor::new(bytes), format);
            reader.limits(limits());
            let image = reader.decode()?;
            let png = if format == image::ImageFormat::Png {
                bytes.clone()
            } else {
                let mut out = std::io::Cursor::new(vec![]);
                image.write_to(&mut out, image::ImageFormat::Png)?;
                out.into_inner()
            };
            let mut bmp = std::io::Cursor::new(vec![]);
            image.write_to(&mut bmp, image::ImageFormat::Bmp)?;
            let bmp = bmp.into_inner();
            ensure!(bmp.len() > 14, "image conversion produced no DIB");
            formats.push((unsafe { RegisterClipboardFormatW(w!("PNG")) }, png));
            formats.push((CF_DIB, bmp[14..].to_vec()));
        }
    }
    formats.push((origin(), marker().to_vec()));
    // Kept out of Windows clipboard history and cloud sync: the copy expires here.
    formats.push((unsafe { RegisterClipboardFormatW(w!("CanIncludeInClipboardHistory")) }, vec![0; 4]));
    formats.push((unsafe { RegisterClipboardFormatW(w!("CanUploadToCloudClipboard")) }, vec![0; 4]));
    // Everything is allocated before the clipboard is emptied, so a failure leaves this PC's
    // own copy in place.
    let mut handles = vec![];
    for (format, bytes) in &formats {
        match unsafe { global(bytes) } {
            Ok(h) => handles.push((*format, h)),
            Err(e) => {
                for (_, h) in handles {
                    let _ = unsafe { GlobalFree(Some(h)) };
                }
                return Err(e);
            }
        }
    }
    let board = match open(hwnd) {
        Ok(board) => board,
        Err(e) => {
            for (_, h) in handles {
                let _ = unsafe { GlobalFree(Some(h)) };
            }
            return Err(e);
        }
    };
    unsafe {
        let emptied = EmptyClipboard();
        for (format, h) in handles {
            if emptied.is_err() || SetClipboardData(format, Some(HANDLE(h.0))).is_err() {
                let _ = GlobalFree(Some(h));
            }
        }
        emptied?;
    }
    drop(board);
    Ok(sequence())
}
/// Empties the clipboard if it still holds this viewer's write `sequence`.
pub fn clear(hwnd: HWND, written: u32) -> Result<()> {
    if sequence() != written {
        return Ok(());
    }
    let _board = open(hwnd)?;
    unsafe { EmptyClipboard()? };
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dib_becomes_png() {
        // A 2x1 32-bit BI_RGB DIB.
        let mut dib = vec![];
        for v in [40u32, 2, 1] {
            dib.extend(v.to_le_bytes());
        }
        dib.extend(1u16.to_le_bytes());
        dib.extend(32u16.to_le_bytes());
        dib.extend([0u8; 24]);
        dib.extend([0, 0, 255, 0, 0, 255, 0, 0]);
        let png = dib_png(&dib).unwrap();
        assert_eq!(crate::clipboard::image_type(&png), Some("png"));
        assert!(dib_png(&dib[..20]).is_err());
    }
}
