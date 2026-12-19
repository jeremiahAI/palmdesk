//! Offline release packaging, signing, and verification tool for Sill Windows updates.
//! Runs on macOS and Windows. Never prints a private key seed.
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use ring::{
    rand::{SecureRandom, SystemRandom},
    signature::{Ed25519KeyPair, KeyPair},
};
use sill_windows::update::{
    archive,
    feed::{format_unix_rfc3339, now_unix},
    manifest::{
        Manifest, RELEASE_KEYS, REQUIRED_EXE, build_and_sign, decode_pubkey, key_id, parse_build,
    },
};
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
};

fn usage() -> &'static str {
    "Usage:\n  \
     sill-update-sign new-key <path>\n  \
     sill-update-sign pack <payload-dir> <out.zip>\n  \
     sill-update-sign sign <key-path> <zip> --tag windows-vX.Y.Z --build N [--signed <rfc3339>]\n  \
     sill-update-sign verify <zip> <manifest> <pubkey-b64>\n  \
     sill-update-sign verify-release <zip> <manifest>"
}

fn new_key(path: &Path) -> Result<(String, String)> {
    let rng = SystemRandom::new();
    let mut seed = [0u8; 32];
    rng.fill(&mut seed)
        .map_err(|_| anyhow::anyhow!("random number generation failed"))?;

    let pair = Ed25519KeyPair::from_seed_unchecked(&seed)
        .map_err(|_| anyhow::anyhow!("failed to construct Ed25519 key pair"))?;
    let pubkey: [u8; 32] = pair
        .public_key()
        .as_ref()
        .try_into()
        .map_err(|_| anyhow::anyhow!("unexpected public key length"))?;

    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut file = opts
        .open(path)
        .with_context(|| format!("create private key file {}", path.display()))?;
    file.write_all(&seed)?;
    file.sync_all()?;

    Ok((BASE64.encode(pubkey), key_id(&pubkey)))
}

fn pack(payload_dir: &Path, out_zip: &Path) -> Result<usize> {
    let mut names: Vec<&str> = sill_viewer::runtime::FILES.to_vec();
    names.push(REQUIRED_EXE);
    names.sort_unstable();

    let mut owned: Vec<(&str, PathBuf)> = Vec::with_capacity(names.len());
    for name in &names {
        let path = payload_dir.join(name);
        ensure!(
            sill_viewer::runtime::regular_nonempty(&path),
            "missing or invalid payload file: {}",
            path.display()
        );
        owned.push((*name, path));
    }
    let refs: Vec<(&str, &Path)> = owned.iter().map(|(n, p)| (*n, p.as_path())).collect();
    archive::write_zip(out_zip, &refs)?;
    Ok(names.len())
}

fn manifest_path_for(zip_path: &Path) -> PathBuf {
    let mut os = zip_path.as_os_str().to_os_string();
    os.push(".manifest");
    PathBuf::from(os)
}

fn read_seed(path: &Path) -> Result<[u8; 32]> {
    let raw = fs::read(path).with_context(|| format!("read key file {}", path.display()))?;
    raw.try_into()
        .map_err(|_| anyhow::anyhow!("key file must be exactly 32 raw seed bytes"))
}

fn sign(
    key_path: &Path,
    zip_path: &Path,
    tag: &str,
    build: u32,
    signed_utc: Option<&str>,
) -> Result<PathBuf> {
    let seed = read_seed(key_path)?;
    let summary = archive::inspect_zip(zip_path)?;
    ensure!(
        summary.files.iter().any(|f| f.name == REQUIRED_EXE),
        "zip does not contain {REQUIRED_EXE}"
    );
    let ts = match signed_utc {
        Some(s) => s.to_owned(),
        None => format_unix_rfc3339(now_unix())?,
    };
    let manifest_bytes = build_and_sign(
        &seed,
        tag,
        build,
        summary.zip_size,
        &summary.zip_sha256,
        &summary.files,
        &ts,
    )?;
    let out_path = manifest_path_for(zip_path);
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(&out_path)
        .with_context(|| format!("write {}", out_path.display()))?;
    file.write_all(&manifest_bytes)?;
    file.sync_all()?;
    Ok(out_path)
}

fn verify(zip_path: &Path, manifest_path: &Path, pubkey_b64: &str) -> Result<Manifest> {
    let pubkey =
        decode_pubkey(pubkey_b64).ok_or_else(|| anyhow::anyhow!("invalid base64 public key"))?;
    let manifest_bytes = fs::read(manifest_path)
        .with_context(|| format!("read manifest {}", manifest_path.display()))?;
    let manifest = Manifest::parse(&manifest_bytes).map_err(|p| anyhow::anyhow!("{p}"))?;
    manifest
        .verify(&[pubkey])
        .map_err(|p| anyhow::anyhow!("{p}"))?;

    let mut zf = fs::File::open(zip_path)
        .with_context(|| format!("open zip {}", zip_path.display()))?;
    let (zip_size, zip_sha256) = archive::hash_file(&mut zf)?;
    ensure!(
        zip_size == manifest.size,
        "zip size ({zip_size}) does not match manifest ({})",
        manifest.size
    );
    ensure!(
        zip_sha256 == manifest.sha256,
        "zip sha256 does not match manifest"
    );
    archive::verify_against_manifest(zip_path, &manifest)?;
    Ok(manifest)
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("new-key") => {
            ensure!(args.len() == 2, "{}", usage());
            let (pubkey_b64, kid) = new_key(Path::new(&args[1]))?;
            println!("public key: {pubkey_b64}");
            println!("key id: {kid}");
        }
        Some("pack") => {
            ensure!(args.len() == 3, "{}", usage());
            let count = pack(Path::new(&args[1]), Path::new(&args[2]))?;
            println!("packed {count} files into {}", args[2]);
        }
        Some("sign") => {
            ensure!(args.len() >= 5, "{}", usage());
            let key_path = Path::new(&args[1]);
            let zip_path = Path::new(&args[2]);
            let mut tag: Option<String> = None;
            let mut build: Option<u32> = None;
            let mut signed: Option<String> = None;
            let mut i = 3usize;
            while i < args.len() {
                match args[i].as_str() {
                    "--tag" => {
                        i += 1;
                        tag = Some(args.get(i).context("--tag requires a value")?.clone());
                    }
                    "--build" => {
                        i += 1;
                        let val = args.get(i).context("--build requires a value")?;
                        build = Some(
                            parse_build(val).context("--build must be 1..=9 ASCII digits")?,
                        );
                    }
                    "--signed" => {
                        i += 1;
                        signed = Some(args.get(i).context("--signed requires a value")?.clone());
                    }
                    other => bail!("unknown option: {other}\n{}", usage()),
                }
                i += 1;
            }
            let tag = tag.context("--tag is required")?;
            let build = build.context("--build is required")?;
            let out = sign(key_path, zip_path, &tag, build, signed.as_deref())?;
            println!("wrote {}", out.display());
        }
        Some("verify-release") => {
            ensure!(args.len() == 3, "{}", usage());
            let zip = Path::new(&args[1]);
            let manifest = Path::new(&args[2]);
            ensure!(
                RELEASE_KEYS
                    .iter()
                    .any(|key| verify(zip, manifest, key).is_ok()),
                "release manifest does not verify with a compiled release key"
            );
            println!("verified with a compiled release key");
        }
        Some("verify") => {
            ensure!(args.len() == 4, "{}", usage());
            let m = verify(Path::new(&args[1]), Path::new(&args[2]), &args[3])?;
            println!(
                "verified {} (build {}), key {}, {} files",
                m.tag,
                m.build,
                m.key_id,
                m.files.len()
            );
        }
        _ => bail!("{}", usage()),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_pack_sign_verify_and_tamper_rejection() {
        let tmp = tempfile::tempdir().unwrap();
        let key_path = tmp.path().join("release.key");
        let (pubkey_b64, kid) = new_key(&key_path).unwrap();
        assert_eq!(kid.len(), 8);
        assert_eq!(fs::read(&key_path).unwrap().len(), 32);
        // Refuses overwriting existing key
        assert!(new_key(&key_path).is_err());

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&key_path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }

        let payload_dir = tmp.path().join("payload");
        fs::create_dir(&payload_dir).unwrap();
        // Missing files fail pack
        let zip_path = tmp.path().join("Palmdesk-Windows.zip");
        assert!(pack(&payload_dir, &zip_path).is_err());

        fs::write(payload_dir.join(REQUIRED_EXE), b"MZ-sill-windows-exe").unwrap();
        for name in sill_viewer::runtime::FILES {
            fs::write(payload_dir.join(name), format!("content-{name}")).unwrap();
        }
        let count = pack(&payload_dir, &zip_path).unwrap();
        assert_eq!(count, sill_viewer::runtime::FILES.len() + 1);

        let manifest_path = sign(
            &key_path,
            &zip_path,
            "v0.2.0",
            12,
            Some("2026-11-12T03:00:00Z"),
        )
        .unwrap();
        assert_eq!(manifest_path, tmp.path().join("Palmdesk-Windows.zip.manifest"));

        let verified = verify(&zip_path, &manifest_path, &pubkey_b64).unwrap();
        assert_eq!(verified.tag, "v0.2.0");
        assert_eq!(verified.build, 12);
        assert_eq!(verified.key_id, kid);

        // Wrong pubkey refused
        let other_key = tmp.path().join("other.key");
        let (other_pub, _) = new_key(&other_key).unwrap();
        assert!(verify(&zip_path, &manifest_path, &other_pub).is_err());

        // Flipped signature refused
        let mut bad_manifest = fs::read_to_string(&manifest_path).unwrap();
        let sig_idx = bad_manifest.rfind("signature ").unwrap() + "signature ".len();
        let bytes = unsafe { bad_manifest.as_bytes_mut() };
        bytes[sig_idx] = if bytes[sig_idx] == b'A' { b'B' } else { b'A' };
        let bad_manifest_path = tmp.path().join("bad.manifest");
        fs::write(&bad_manifest_path, bad_manifest).unwrap();
        assert!(verify(&zip_path, &bad_manifest_path, &pubkey_b64).is_err());

        // Tampered zip refused
        let mut zip_bytes = fs::read(&zip_path).unwrap();
        let pos = zip_bytes
            .windows(b"MZ-sill-windows-exe".len())
            .position(|w| w == b"MZ-sill-windows-exe")
            .unwrap();
        zip_bytes[pos] ^= 0xff;
        let bad_zip = tmp.path().join("bad.zip");
        fs::write(&bad_zip, zip_bytes).unwrap();
        assert!(verify(&bad_zip, &manifest_path, &pubkey_b64).is_err());
    }
}
