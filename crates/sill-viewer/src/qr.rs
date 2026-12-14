//! The pairing QR code: the modules of a `sill://pair` link, with the white margin a
//! camera needs. Level M, like the Mac host's code, so both read the same way.
use qrcode::{Color, EcLevel, QrCode};

/// White modules around the symbol, as the standard asks.
pub const QUIET: usize = 4;

pub struct Qr {
    /// Modules per side, quiet zone included.
    side: usize,
    dark: Vec<bool>,
}

impl Qr {
    pub fn new(text: &str) -> Option<Self> {
        let code = QrCode::with_error_correction_level(text, EcLevel::M).ok()?;
        let inner = code.width();
        let side = inner + 2 * QUIET;
        let colors = code.to_colors();
        let mut dark = vec![false; side * side];
        for y in 0..inner {
            for x in 0..inner {
                dark[(y + QUIET) * side + x + QUIET] = colors[y * inner + x] == Color::Dark;
            }
        }
        Some(Self { side, dark })
    }
    pub fn side(&self) -> usize {
        self.side
    }
    pub fn dark(&self, x: usize, y: usize) -> bool {
        self.dark[y * self.side + x]
    }
    /// Whole pixels per module so the code fills at most `room` pixels: a camera
    /// reads crisp module edges best, and a fractional module smears them.
    pub fn module_px(&self, room: i32) -> i32 {
        (room / self.side as i32).max(1)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A link the size the host makes: fingerprint, secret, name and three addresses.
    pub(crate) const LINK: &str = "sill://pair?v=1&m=K7QX2MDV9P4HNT3R&k=Z3K8N2QW5RTY7UPA4SDF6GHJ9KLZ2XCV8BNM3QWE5RTY7UPA4SD&s=F6GHJ9KLZ2XCV8BNM3QWE5R&n=Studio%20PC&p=7455&a=192.168.1.20&a=10.0.0.7&a=%5Bfd7a%3A115c%3Aa1e0%3A%3A1%5D";

    /// Reads `qr` back the way a phone camera would, from pixels.
    pub(crate) fn decode(qr: &Qr, px: usize) -> String {
        let size = qr.side() * px;
        let mut image = rqrr::PreparedImage::prepare_from_greyscale(size, size, |x, y| {
            if qr.dark(x / px, y / px) { 0 } else { 255 }
        });
        let grids = image.detect_grids();
        assert_eq!(grids.len(), 1);
        grids[0].decode().unwrap().1
    }

    #[test]
    fn reads_back_as_the_link() {
        let qr = Qr::new(LINK).unwrap();
        assert_eq!(decode(&qr, 4), LINK);
    }

    #[test]
    fn keeps_a_white_quiet_zone() {
        let qr = Qr::new(LINK).unwrap();
        let s = qr.side();
        for i in 0..s {
            for q in 0..QUIET {
                assert!(!qr.dark(i, q) && !qr.dark(q, i));
                assert!(!qr.dark(i, s - 1 - q) && !qr.dark(s - 1 - q, i));
            }
        }
        // The finder pattern's corner starts right inside it.
        assert!(qr.dark(QUIET, QUIET));
    }

    #[test]
    fn modules_are_whole_pixels() {
        let qr = Qr::new(LINK).unwrap();
        let px = qr.module_px(220);
        assert!(px >= 1 && px * qr.side() as i32 <= 220);
        assert_eq!(Qr::new("x").unwrap().module_px(5), 1);
    }
}
