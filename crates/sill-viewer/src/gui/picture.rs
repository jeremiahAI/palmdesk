//! A saved host's last-screen picture as a GDI bitmap, drawn cropped to fill
//! its tile's band or the details hero.
use super::*;

pub(super) struct Preview {
    bitmap: HBITMAP,
    size: (u32, u32),
    pub(super) modified: std::time::SystemTime,
}
impl Preview {
    /// A DIB from top-down BGRA pixels.
    fn new(width: u32, height: u32, bgra: &[u8], modified: std::time::SystemTime) -> Option<Self> {
        if width == 0 || height == 0 || bgra.len() < width as usize * height as usize * 4 {
            return None;
        }
        unsafe {
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width as i32,
                    biHeight: -(height as i32),
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let bitmap = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
            if bits.is_null() {
                let _ = DeleteObject(bitmap.into());
                return None;
            }
            let n = width as usize * height as usize * 4;
            std::ptr::copy_nonoverlapping(bgra.as_ptr(), bits.cast(), n);
            // GDI ignores alpha for StretchBlt; AlphaBlend's constant alpha wants it opaque.
            for a in std::slice::from_raw_parts_mut(bits.cast::<u8>(), n)
                .iter_mut()
                .skip(3)
                .step_by(4)
            {
                *a = 255;
            }
            Some(Self {
                bitmap,
                size: (width, height),
                modified,
            })
        }
    }
    /// Draws the picture over `r`, cropped to fill it without stretching, at
    /// `opacity` (0..1) over what is already there.
    pub(super) fn draw(&self, dc: HDC, r: RECT, opacity: f64) {
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        if w <= 0 || h <= 0 || opacity <= 0. {
            return;
        }
        let (sx, sy, sw, sh) = crate::preview::fill_crop(self.size, (w, h));
        unsafe {
            let src = CreateCompatibleDC(Some(dc));
            let old = SelectObject(src, self.bitmap.into());
            if opacity >= 1. {
                let mode = SetStretchBltMode(dc, HALFTONE);
                let _ = SetBrushOrgEx(dc, 0, 0, None);
                let _ = StretchBlt(dc, r.left, r.top, w, h, Some(src), sx, sy, sw, sh, SRCCOPY);
                SetStretchBltMode(dc, STRETCH_BLT_MODE(mode));
            } else {
                let _ = GdiAlphaBlend(
                    dc,
                    r.left,
                    r.top,
                    w,
                    h,
                    src,
                    sx,
                    sy,
                    sw,
                    sh,
                    BLENDFUNCTION {
                        BlendOp: AC_SRC_OVER as u8,
                        BlendFlags: 0,
                        SourceConstantAlpha: (opacity * 255.).round() as u8,
                        AlphaFormat: 0,
                    },
                );
            }
            SelectObject(src, old);
            let _ = DeleteDC(src);
        }
    }
}
impl Drop for Preview {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteObject(self.bitmap.into());
        }
    }
}
impl App {
    /// Swaps in the pictures a refresh read: new and changed ones replace the
    /// old bitmaps; a host with no file any more loses its picture.
    pub(super) fn take_previews(&mut self, loaded: Vec<crate::preview::Loaded>) {
        let mut next = std::collections::HashMap::new();
        for l in loaded {
            let kept = match l.picture {
                Some((w, h, bgra)) => Preview::new(w, h, &bgra, l.modified),
                None => self.previews.remove(&l.id),
            };
            if let Some(p) = kept {
                next.insert(l.id, p);
            }
        }
        self.previews = next;
    }
    pub(super) fn preview_of(&self, row: &Row) -> Option<&Preview> {
        row.id.as_ref().and_then(|id| self.previews.get(id))
    }
}
