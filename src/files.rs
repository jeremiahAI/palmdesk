//! Files between a device and this PC. The wire shapes and the rules are `sill_core::files`, shared with
//! the viewer; only the lock's rule is the host's.
pub use sill_core::files::*;

use crate::lock_policy::Reading;

/// Files are refused when the lock reading at arrival or now protects the PC (locked, off console, or
/// the secure desktop), the same rule as the clipboard. Only a cancel goes through.
pub fn lock_refuses(arrived: Reading, now: Reading) -> bool {
    arrived.max(now).protected()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lock_refuses_files_at_arrival_or_now() {
        assert!(!lock_refuses(Reading::Unlocked, Reading::Unlocked));
        assert!(lock_refuses(Reading::ScreenLocked, Reading::Unlocked));
        assert!(lock_refuses(Reading::Unlocked, Reading::OffConsole));
        assert!(lock_refuses(Reading::Unlocked, Reading::SecureDesktop));
    }
}
