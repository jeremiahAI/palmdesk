//! Clipboard images (generation 2), as the Mac host sends and takes them: PNG or JPEG, at most
//! `MAX_IMAGE_BYTES` at home and `AWAY_IMAGE_BYTES` to a device away from home, a bigger copy made
//! smaller to fit (`fitted`, the Mac's ClipboardImage.fitted). Windows keeps images as a DIB, so this
//! also turns a packed DIB into a PNG (`dib_png`) and a PNG or JPEG into a DIB (`dib`). Pure.
use anyhow::{Result, ensure};
use image::{
    DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits, RgbImage, imageops::FilterType,
};
use std::io::Cursor;

/// The most image either way: 8 MiB of PNG or JPEG.
pub const MAX_IMAGE_BYTES: usize = 8 << 20;
/// The most this host sends to a device away from home (Tailscale, a public address): 2 MiB.
pub const AWAY_IMAGE_BYTES: usize = 2 << 20;
/// The largest side a clipboard image may have here.
const MAX_SIDE: u32 = 16384;

pub fn image_cap(away: bool) -> usize {
    if away {
        AWAY_IMAGE_BYTES
    } else {
        MAX_IMAGE_BYTES
    }
}

/// "png" or "jpeg" by the first bytes, else None: what either side takes.
pub fn image_type(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("png")
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("jpeg")
    } else {
        None
    }
}

fn limits() -> Limits {
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(1024 * 1024 * 1024);
    limits
}

/// A PNG or JPEG decoded within this host's limits.
pub fn decode(bytes: &[u8]) -> Result<DynamicImage> {
    let format = match image_type(bytes) {
        Some("png") => ImageFormat::Png,
        Some(_) => ImageFormat::Jpeg,
        None => anyhow::bail!("clipboard image must be PNG or JPEG"),
    };
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    reader.limits(limits());
    Ok(reader.decode()?)
}

fn png(image: &DynamicImage) -> Result<Vec<u8>> {
    let mut out = Cursor::new(vec![]);
    image.write_to(&mut out, ImageFormat::Png)?;
    Ok(out.into_inner())
}

/// The image on white, without alpha (a JPEG or a 24-bit DIB has none: its transparent areas would come
/// out black).
fn flattened(image: &DynamicImage) -> RgbImage {
    if !image.color().has_alpha() {
        return image.to_rgb8();
    }
    let rgba = image.to_rgba8();
    RgbImage::from_fn(rgba.width(), rgba.height(), |x, y| {
        let p = rgba.get_pixel(x, y).0;
        let a = p[3] as u32;
        let mix = |c: u8| ((c as u32 * a + 255 * (255 - a) + 127) / 255) as u8;
        image::Rgb([mix(p[0]), mix(p[1]), mix(p[2])])
    })
}

fn jpeg(image: &RgbImage) -> Result<Vec<u8>> {
    let mut out = vec![];
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 85).encode_image(image)?;
    Ok(out)
}

/// `bytes` ready to send within `max`: a PNG or JPEG within it as it is; else a screenshot-like image as
/// PNG when that fits, its text and edges sharp; else a JPEG at quality 85 on white, its longer side
/// shrunk by the square root of how far over it came, with a tenth more, by half at most each time; at
/// most 8 tries, never under 16 pixels (the Mac's ClipboardImage.fitted). A photograph (a JPEG) is never
/// tried as PNG, nor a PNG over the cap as PNG again. None when it cannot be read or nothing fits.
pub fn fitted(bytes: &[u8], max: usize) -> Option<Vec<u8>> {
    let kind = image_type(bytes)?;
    if bytes.len() <= max {
        return Some(bytes.to_vec());
    }
    fitted_image(&decode(bytes).ok()?, kind == "jpeg" || kind == "png", max)
}

/// As `fitted`, for an image already decoded (a DIB from the Windows clipboard); `encoded` says it came
/// as a PNG or JPEG over the cap, so PNG is not tried again.
pub fn fitted_image(image: &DynamicImage, encoded: bool, max: usize) -> Option<Vec<u8>> {
    if !encoded
        && let Ok(png) = png(image)
        && png.len() <= max
    {
        return Some(png);
    }
    let flat = DynamicImage::ImageRgb8(flattened(image));
    let longer = image.width().max(image.height());
    let mut side = longer as f64;
    for _ in 0..8 {
        let scaled = if side as u32 >= longer {
            flat.clone()
        } else {
            flat.resize(side as u32, side as u32, FilterType::Triangle)
        };
        let out = jpeg(&scaled.to_rgb8()).ok()?;
        if out.len() <= max {
            return Some(out);
        }
        side *= ((max as f64 / out.len() as f64).sqrt() * 0.9).max(0.5);
        if side < 16. {
            return None;
        }
    }
    None
}

/// A packed DIB (CF_DIB: BITMAPINFO and bits, without the 14-byte file header) as an image.
pub fn dib_image(dib: &[u8]) -> Result<DynamicImage> {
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
    let offset = 14usize
        .checked_add(header)
        .and_then(|n| n.checked_add(colors.checked_mul(4)?))
        .and_then(|n| {
            n.checked_add(if header == 40 && compression == 3 {
                12
            } else {
                0
            })
        })
        .ok_or_else(|| anyhow::anyhow!("DIB size overflow"))?;
    ensure!(header >= 40 && offset <= dib.len() + 14, "bad DIB offset");
    let mut bmp = b"BM".to_vec();
    bmp.extend(((dib.len() + 14) as u32).to_le_bytes());
    bmp.extend([0u8; 4]);
    bmp.extend((offset as u32).to_le_bytes());
    bmp.extend(dib);
    let mut decoder = image::codecs::bmp::BmpDecoder::new(Cursor::new(&bmp))?;
    decoder.set_limits(limits())?;
    let mut image = DynamicImage::from_decoder(decoder)?;
    // A 32-bit DIB with BI_RGB keeps its fourth byte unused, and many apps leave it 0: opaque, not clear.
    if bits == 32 && compression == 0 {
        image = DynamicImage::ImageRgb8(image.to_rgb8());
    }
    Ok(image)
}

/// A packed DIB as a PNG.
pub fn dib_png(dib: &[u8]) -> Result<Vec<u8>> {
    png(&dib_image(dib)?)
}

/// A PNG or JPEG as a packed 24-bit DIB on white (BITMAPINFOHEADER, bottom-up), which every Windows
/// app pastes; the PNG itself goes beside it for apps that keep transparency.
pub fn dib(bytes: &[u8]) -> Result<Vec<u8>> {
    let rgb = flattened(&decode(bytes)?);
    let (w, h) = rgb.dimensions();
    let stride = (w as usize * 3).div_ceil(4) * 4;
    let size = stride
        .checked_mul(h as usize)
        .ok_or_else(|| anyhow::anyhow!("DIB size overflow"))?;
    let mut out = Vec::with_capacity(40 + size);
    out.extend(40u32.to_le_bytes());
    out.extend((w as i32).to_le_bytes());
    out.extend((h as i32).to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(24u16.to_le_bytes());
    out.extend(0u32.to_le_bytes());
    out.extend((size as u32).to_le_bytes());
    out.extend(2835i32.to_le_bytes());
    out.extend(2835i32.to_le_bytes());
    out.extend([0u8; 8]);
    let raw = rgb.as_raw();
    for y in (0..h as usize).rev() {
        let row = &raw[y * w as usize * 3..(y + 1) * w as usize * 3];
        for p in row.chunks_exact(3) {
            out.extend([p[2], p[1], p[0]]);
        }
        out.resize(out.len() + stride - w as usize * 3, 0);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgba, RgbaImage};

    fn noise(w: u32, h: u32) -> DynamicImage {
        let mut seed = 7u32;
        DynamicImage::ImageRgba8(RgbaImage::from_fn(w, h, |_, _| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            let b = seed.to_le_bytes();
            Rgba([b[0], b[1], b[2], 255])
        }))
    }

    #[test]
    fn types_by_magic() {
        assert_eq!(image_type(b"\x89PNG\r\n\x1a\nrest"), Some("png"));
        assert_eq!(image_type(&[0xff, 0xd8, 0xff, 0xe0]), Some("jpeg"));
        assert_eq!(image_type(b"GIF89a"), None);
        assert_eq!(image_cap(false), 8 << 20);
        assert_eq!(image_cap(true), 2 << 20);
    }

    #[test]
    fn a_small_image_goes_as_it_is_and_a_big_one_is_made_to_fit() {
        let small = png(&noise(8, 8)).unwrap();
        assert_eq!(fitted(&small, 1 << 20).unwrap(), small);
        let big = png(&noise(600, 400)).unwrap();
        assert!(big.len() > 200_000);
        let fit = fitted(&big, 100_000).unwrap();
        assert!(fit.len() <= 100_000);
        // A PNG over the cap is not encoded as PNG again: it comes back a JPEG.
        assert_eq!(image_type(&fit), Some("jpeg"));
        assert!(fitted(b"GIF89a", 10).is_none());
        // Nothing fits in a few bytes.
        assert!(fitted(&big, 50).is_none());
    }

    #[test]
    fn a_screenshot_like_dib_goes_as_png_when_it_fits() {
        let flat =
            DynamicImage::ImageRgba8(RgbaImage::from_pixel(300, 200, Rgba([20, 90, 200, 255])));
        let out = fitted_image(&flat, false, 1 << 20).unwrap();
        assert_eq!(image_type(&out), Some("png"));
    }

    #[test]
    fn dib_round_trip_keeps_pixels_upright_and_flattens_alpha() {
        let mut img = RgbaImage::from_pixel(5, 3, Rgba([0, 0, 0, 0]));
        img.put_pixel(0, 0, Rgba([255, 0, 0, 255]));
        img.put_pixel(4, 2, Rgba([0, 0, 255, 255]));
        let bytes = png(&DynamicImage::ImageRgba8(img)).unwrap();
        let packed = dib(&bytes).unwrap();
        assert_eq!(u32::from_le_bytes(packed[0..4].try_into().unwrap()), 40);
        // Rows are padded to four bytes: 5 px * 3 = 15 → 16.
        assert_eq!(packed.len(), 40 + 16 * 3);
        let back = dib_image(&packed).unwrap().to_rgb8();
        assert_eq!(back.dimensions(), (5, 3));
        assert_eq!(back.get_pixel(0, 0).0, [255, 0, 0]);
        assert_eq!(back.get_pixel(4, 2).0, [0, 0, 255]);
        // Clear pixels come out white, not black.
        assert_eq!(back.get_pixel(2, 1).0, [255, 255, 255]);
        let again = decode(&dib_png(&packed).unwrap()).unwrap().to_rgb8();
        assert_eq!(again, back);
    }

    #[test]
    fn a_jpeg_becomes_a_dib() {
        let rgb = flattened(&noise(32, 16));
        let bytes = jpeg(&rgb).unwrap();
        let back = dib_image(&dib(&bytes).unwrap()).unwrap();
        assert_eq!((back.width(), back.height()), (32, 16));
        assert!(dib(b"GIF89a").is_err());
        assert!(dib_image(&[0; 10]).is_err());
    }
}
