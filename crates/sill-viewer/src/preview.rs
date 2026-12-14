//! Pictures of each saved host's last screen, shown on its Devices tile.
//!
//! The rules follow the Android and iOS clients: a session's end keeps a picture
//! of the last frame for a saved host, at most 640 px wide in the frame's shape,
//! as `<id>.jpg` in a `previews` folder. A frame that came out black never
//! replaces a good picture, and pictures of hosts no longer saved are deleted.
use crate::video::Rgba;
use anyhow::{Context, Result};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    time::SystemTime,
};

/// The widest a picture is kept, in pixels: a 320 DIP tile band at 200 %.
pub const MAX_WIDTH: u32 = 640;
/// The brightest a colour channel may be in a picture that counts as black.
pub const BLACK_LEVEL: u8 = 24;
const QUALITY: u8 = 80;

/// The folder the pictures live in, under the viewer's data directory.
pub fn folder(directory: &Path) -> PathBuf {
    directory.join("previews")
}

/// The picture's size for a `width` × `height` frame: at most `MAX_WIDTH` wide,
/// never wider than the frame, in its shape, the height rounded down (at least a
/// pixel). None for no frame.
pub fn size(width: u32, height: u32) -> Option<(u32, u32)> {
    if width == 0 || height == 0 {
        return None;
    }
    let w = width.min(MAX_WIDTH);
    let h = ((height as u64 * w as u64) / width as u64).max(1) as u32;
    Some((w, h))
}

/// Whether an RGBA picture is black: no pixel with a colour channel above
/// `BLACK_LEVEL`. A host's screen always has something brighter; a capture
/// that came out black (no frame yet, a lost device) must never replace a good
/// picture. A short or empty buffer counts as black.
pub fn looks_black(rgba: &[u8], width: u32, height: u32) -> bool {
    let n = width as usize * height as usize;
    if n == 0 || rgba.len() < n * 4 {
        return true;
    }
    !rgba[..n * 4]
        .chunks_exact(4)
        .any(|p| p[0] > BLACK_LEVEL || p[1] > BLACK_LEVEL || p[2] > BLACK_LEVEL)
}

/// The safe file name for a host's picture, `<id>.jpg`; None for an id that is
/// empty, longer than 128 characters or has anything but letters, digits, `-`
/// and `_` (a saved host's id is base64url, so it never could traverse paths).
pub fn file_name(id: &str) -> Option<String> {
    (!id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'))
    .then(|| format!("{id}.jpg"))
}

/// The `.jpg` names in the folder whose id is not among `saved`.
pub fn stale<'a>(files: &'a [String], saved: &HashSet<&str>) -> Vec<&'a String> {
    files
        .iter()
        .filter(|f| f.strip_suffix(".jpg").is_some_and(|id| !saved.contains(id)))
        .collect()
}

/// The part of a `source` picture that fills a `target` box without stretching:
/// its full width or height, cut evenly from both sides of the other. Returns
/// `(x, y, width, height)` in source pixels.
pub fn fill_crop(source: (u32, u32), target: (i32, i32)) -> (i32, i32, i32, i32) {
    let (sw, sh) = (source.0 as i64, source.1 as i64);
    let (tw, th) = (target.0.max(1) as i64, target.1.max(1) as i64);
    if sw == 0 || sh == 0 {
        return (0, 0, 0, 0);
    }
    if sw * th > sh * tw {
        // Wider than the box: keep the height, cut the sides.
        let w = (sh * tw / th).clamp(1, sw);
        (((sw - w) / 2) as i32, 0, w as i32, sh as i32)
    } else {
        let h = (sw * th / tw).clamp(1, sh);
        (0, ((sh - h) / 2) as i32, sw as i32, h as i32)
    }
}

/// Scales a frame to its picture size. None for a black or empty frame.
pub fn shrink(frame: &Rgba) -> Option<image::RgbaImage> {
    let (w, h) = size(frame.width, frame.height)?;
    let full = image::RgbaImage::from_raw(frame.width, frame.height, frame.bytes.clone())?;
    let small = if (w, h) == (frame.width, frame.height) {
        full
    } else {
        image::imageops::resize(&full, w, h, image::imageops::FilterType::Triangle)
    };
    (!looks_black(small.as_raw(), w, h)).then_some(small)
}

/// Keeps `frame` as `id`'s picture. Returns false, keeping any older picture,
/// when the frame is black or the id has no safe file name. The file is written
/// beside its final name and moved over it, so a tile never reads half a JPEG.
pub fn save(directory: &Path, id: &str, frame: &Rgba) -> Result<bool> {
    let Some(name) = file_name(id) else {
        return Ok(false);
    };
    let Some(small) = shrink(frame) else {
        return Ok(false);
    };
    let folder = folder(directory);
    std::fs::create_dir_all(&folder)?;
    let rgb = image::DynamicImage::ImageRgba8(small).into_rgb8();
    let mut bytes = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, QUALITY).encode_image(&rgb)?;
    let part = folder.join(format!("{name}.part"));
    std::fs::write(&part, &bytes)?;
    std::fs::rename(&part, folder.join(&name)).context("replace preview")?;
    Ok(true)
}

/// A picture read from the folder: its host, when it was written, and its
/// pixels as top-down BGRA (what a GDI DIB wants), or None when unchanged.
pub struct Loaded {
    pub id: String,
    pub modified: SystemTime,
    pub picture: Option<(u32, u32, Vec<u8>)>,
}

/// Deletes the pictures of hosts no longer saved, then reads the saved hosts'
/// pictures. One whose time matches `known` comes back without pixels, so a
/// refresh only decodes what changed. A host missing from the result has none.
pub fn scan(directory: &Path, saved: &[&str], known: &HashMap<String, SystemTime>) -> Vec<Loaded> {
    let folder = folder(directory);
    let Ok(entries) = std::fs::read_dir(&folder) else {
        return vec![];
    };
    let files: Vec<String> = entries
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    let keep: HashSet<&str> = saved.iter().copied().collect();
    for f in stale(&files, &keep) {
        let _ = std::fs::remove_file(folder.join(f));
    }
    saved
        .iter()
        .filter_map(|id| {
            let name = file_name(id)?;
            files.contains(&name).then_some(())?;
            let path = folder.join(&name);
            let modified = std::fs::metadata(&path).ok()?.modified().ok()?;
            let picture = if known.get(*id) == Some(&modified) {
                None
            } else {
                let rgba = image::open(&path).ok()?.into_rgba8();
                let (w, h) = rgba.dimensions();
                let mut bgra = rgba.into_raw();
                for p in bgra.chunks_exact_mut(4) {
                    p.swap(0, 2);
                }
                Some((w, h, bgra))
            };
            Some(Loaded {
                id: id.to_string(),
                modified,
                picture,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(width: u32, height: u32, value: u8) -> Rgba {
        Rgba {
            width,
            height,
            bytes: vec![value; width as usize * height as usize * 4],
        }
    }

    #[test]
    fn preview_size_is_at_most_640_wide_in_the_frames_shape() {
        assert_eq!(size(2560, 1600), Some((640, 400)));
        assert_eq!(size(1920, 1080), Some((640, 360)));
        assert_eq!(size(500, 300), Some((500, 300)));
        assert_eq!(size(6400, 1), Some((640, 1)));
        assert_eq!(size(0, 100), None);
        assert_eq!(size(100, 0), None);
    }

    #[test]
    fn preview_black_means_every_channel_at_most_24() {
        assert!(looks_black(&[24, 24, 24, 255].repeat(4), 2, 2));
        assert!(!looks_black(&[0, 0, 25, 0], 1, 1));
        assert!(!looks_black(&[0, 25, 0, 0], 1, 1));
        assert!(!looks_black(&[25, 0, 0, 0], 1, 1));
        // Alpha is not looked at.
        assert!(looks_black(&[0, 0, 0, 255], 1, 1));
        assert!(looks_black(&[], 0, 0));
        assert!(looks_black(&[255; 4], 2, 2), "short buffer");
    }

    #[test]
    fn preview_file_names_are_safe() {
        let id = "q3Lw0_-x9ZcY2aT7Rk5mN1bV8sH4fD6gJ0uE2iO3pAw";
        assert_eq!(file_name(id), Some(format!("{id}.jpg")));
        for bad in ["", "../hosts", "a/b", "a\\b", "a.b", "é", "a b"] {
            assert_eq!(file_name(bad), None, "{bad:?}");
        }
        assert!(file_name(&"a".repeat(128)).is_some());
        assert!(file_name(&"a".repeat(129)).is_none());
    }

    #[test]
    fn preview_stale_files_are_jpgs_of_hosts_no_longer_saved() {
        let files = ["a.jpg", "b.jpg", "a.jpg.part", "notes.txt"].map(String::from);
        let saved = HashSet::from(["a"]);
        assert_eq!(stale(&files, &saved), vec!["b.jpg"]);
    }

    #[test]
    fn preview_fill_crop_cuts_evenly_and_never_stretches() {
        // 16:10 into a wide band: keep the width, cut top and bottom.
        assert_eq!(fill_crop((640, 400), (320, 96)), (0, 104, 640, 192));
        // A tall picture into the same band.
        assert_eq!(fill_crop((400, 640), (320, 96)), (0, 260, 400, 120));
        // Into a square: keep the height, cut the sides.
        assert_eq!(fill_crop((640, 400), (100, 100)), (120, 0, 400, 400));
        assert_eq!(fill_crop((640, 400), (640, 400)), (0, 0, 640, 400));
        assert_eq!(fill_crop((0, 0), (10, 10)), (0, 0, 0, 0));
    }

    #[test]
    fn preview_save_keeps_a_good_picture_over_a_black_frame() {
        let dir = tempfile::tempdir().unwrap();
        let id = "host_1";
        assert!(save(dir.path(), id, &frame(1280, 800, 200)).unwrap());
        let path = folder(dir.path()).join("host_1.jpg");
        let before = std::fs::read(&path).unwrap();
        let small = image::open(&path).unwrap();
        assert_eq!((small.width(), small.height()), (640, 400));
        assert!(!save(dir.path(), id, &frame(1280, 800, 10)).unwrap());
        assert_eq!(std::fs::read(&path).unwrap(), before);
        assert!(!save(dir.path(), "../x", &frame(8, 8, 200)).unwrap());
    }

    #[test]
    fn preview_scan_deletes_stale_and_skips_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        save(dir.path(), "kept", &frame(64, 40, 200)).unwrap();
        save(dir.path(), "gone", &frame(64, 40, 200)).unwrap();
        let loaded = scan(dir.path(), &["kept", "none"], &HashMap::new());
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].id, "kept");
        let (w, h, bgra) = loaded[0].picture.as_ref().unwrap();
        assert_eq!((*w, *h, bgra.len()), (64, 40, 64 * 40 * 4));
        assert!(!folder(dir.path()).join("gone.jpg").exists());
        let known = HashMap::from([("kept".to_string(), loaded[0].modified)]);
        let again = scan(dir.path(), &["kept"], &known);
        assert!(again[0].picture.is_none());
    }
}
