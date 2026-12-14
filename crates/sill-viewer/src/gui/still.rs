//! The lost session's last frame, kept as a GDI bitmap so the reconnect
//! overlay can sit over it, dimmed, instead of over a blank window.
use super::*;

pub(super) struct Still {
    bitmap: HBITMAP,
    size: [u32; 2],
    /// The frame already scaled to the last rectangle drawn, so repaints
    /// during the overlay are a copy, not a resample.
    scaled: RefCell<Option<(HBITMAP, RECT)>>,
}
impl Still {
    pub(super) fn new(frame: &Rgba) -> Option<Self> {
        let (width, height) = (frame.width, frame.height);
        let n = width as usize * height as usize * 4;
        if width == 0 || height == 0 || frame.bytes.len() < n {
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
            let out = std::slice::from_raw_parts_mut(bits.cast::<u8>(), n);
            for (o, i) in out.chunks_exact_mut(4).zip(frame.bytes.chunks_exact(4)) {
                o.copy_from_slice(&[i[2], i[1], i[0], 255]);
            }
            Some(Self {
                bitmap,
                size: [width, height],
                scaled: RefCell::new(None),
            })
        }
    }
    pub(super) fn size(&self) -> [u32; 2] {
        self.size
    }
    /// Draws the frame into `r`, then darkens it by `dim` (0..1).
    pub(super) fn draw(&self, dc: HDC, r: RECT, dim: f64) {
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        if w <= 0 || h <= 0 {
            return;
        }
        unsafe {
            let src = CreateCompatibleDC(Some(dc));
            let mut scaled = self.scaled.borrow_mut();
            if scaled.as_ref().is_none_or(|(_, at)| *at != r) {
                if let Some((old, _)) = scaled.take() {
                    let _ = DeleteObject(old.into());
                }
                let fresh = CreateCompatibleBitmap(dc, w, h);
                let into = CreateCompatibleDC(Some(dc));
                let a = SelectObject(into, fresh.into());
                let b = SelectObject(src, self.bitmap.into());
                SetStretchBltMode(into, HALFTONE);
                let _ = SetBrushOrgEx(into, 0, 0, None);
                let [sw, sh] = self.size.map(|v| v as i32);
                let _ = StretchBlt(into, 0, 0, w, h, Some(src), 0, 0, sw, sh, SRCCOPY);
                SelectObject(src, b);
                SelectObject(into, a);
                let _ = DeleteDC(into);
                *scaled = Some((fresh, r));
            }
            if let Some((bitmap, _)) = scaled.as_ref() {
                let old = SelectObject(src, (*bitmap).into());
                let _ = BitBlt(dc, r.left, r.top, w, h, Some(src), 0, 0, SRCCOPY);
                SelectObject(src, old);
            }
            let _ = DeleteDC(src);
        }
        darken(dc, r, dim);
    }
}
/// Blends black over `r` at `amount` (0..1).
pub(super) fn darken(dc: HDC, r: RECT, amount: f64) {
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    if w <= 0 || h <= 0 || amount <= 0. {
        return;
    }
    unsafe {
        let src = CreateCompatibleDC(Some(dc));
        let black = CreateCompatibleBitmap(dc, 1, 1);
        let old = SelectObject(src, black.into());
        let _ = PatBlt(src, 0, 0, 1, 1, BLACKNESS);
        let _ = GdiAlphaBlend(
            dc,
            r.left,
            r.top,
            w,
            h,
            src,
            0,
            0,
            1,
            1,
            BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: (amount.min(1.) * 255.).round() as u8,
                AlphaFormat: 0,
            },
        );
        SelectObject(src, old);
        let _ = DeleteObject(black.into());
        let _ = DeleteDC(src);
    }
}
impl Drop for Still {
    fn drop(&mut self) {
        unsafe {
            if let Some((scaled, _)) = self.scaled.borrow_mut().take() {
                let _ = DeleteObject(scaled.into());
            }
            let _ = DeleteObject(self.bitmap.into());
        }
    }
}
