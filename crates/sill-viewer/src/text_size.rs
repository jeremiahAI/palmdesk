//! Aa, the phones' Text Size, in the stream toolbar: the scale this window asks the
//! host to size a streamed window at, sent in the viewport (kind 9) as the phones
//! send it. Off and 0.5× to 1.5× in 0.25 steps (Sill's `TextScale`). Off, no scale,
//! leaves the window alone on a Mac host, except on its virtual display, where no
//! scale is 1×; a PC host fits a streamed window at 1× with no scale, so neither
//! offers Off. It applies only while a window streams: over the Desktop the button
//! is muted and its menu says why, and it keeps its scale for the next window. The
//! host puts the window back when Aa goes Off, the stream moves on, or the session
//! ends.

/// Where the menu lists Off: one step below the smallest scale.
pub const OFF: f64 = 0.25;
/// The scales, 0.5× to 1.5× in 0.25 steps.
pub const SCALES: [f64; 5] = [0.5, 0.75, 1.0, 1.25, 1.5];
/// What the menu says while no window streams (the phones' words).
pub const UNAVAILABLE: &str = "Available for a window.";
/// The phones' words in the off-console view, where no window is sized.
pub const UNAVAILABLE_VIEW: &str = "Available once your account is back on this Mac’s screen.";

/// The menu's entries, top to bottom: Off first when offered.
pub fn detents(offers_off: bool) -> Vec<f64> {
    let mut d = if offers_off { vec![OFF] } else { vec![] };
    d.extend(SCALES);
    d
}
/// Where `scale` sits: its own value, Off's place for none where Off is offered, else 1×.
pub fn position(scale: Option<f64>, offers_off: bool) -> f64 {
    scale.unwrap_or(if offers_off { OFF } else { 1. })
}
/// The scale an entry stands for: none for Off.
pub fn scale_at(position: f64) -> Option<f64> {
    (position != OFF).then_some(position)
}
/// "Off", or "0.5×", "1×", "1.25×".
pub fn title(position: f64) -> String {
    if position == OFF {
        return "Off".into();
    }
    let mut t = format!("{position:.2}");
    while t.ends_with('0') {
        t.pop();
    }
    if t.ends_with('.') {
        t.pop();
    }
    t + "×"
}
/// The toolbar's label: "Aa" untouched, else the scale, as Android's Aa shows it.
pub fn label(scale: Option<f64>) -> String {
    scale.map_or_else(|| "Aa".into(), title)
}
/// Whether the menu has Off. The phones' rule (`TextScale.offersOff`): while a
/// window streams, by whether it streams on the Mac's virtual display, when the
/// host says; otherwise by the host's Virtual Display setting. Never on a PC host.
pub fn offers_off(
    host_os: Option<&str>,
    virtual_display: Option<bool>,
    window_streams: bool,
    on_virtual_display: Option<bool>,
) -> bool {
    if host_os == Some("windows") {
        return false;
    }
    if window_streams && let Some(staged) = on_virtual_display {
        return !staged;
    }
    virtual_display != Some(true)
}
/// Why Aa can't be used now, or None when it can: only while a window streams,
/// and not in the off-console view.
pub fn unavailable(window_streams: bool, off_console_view: bool) -> Option<&'static str> {
    if off_console_view {
        Some(UNAVAILABLE_VIEW)
    } else if !window_streams {
        Some(UNAVAILABLE)
    } else {
        None
    }
}
/// The button's tooltip.
pub fn tooltip(scale: Option<f64>, offers_off: bool, why: Option<&str>) -> String {
    let t = title(position(scale, offers_off));
    match why {
        None => format!("Text size: {t}"),
        Some(why) => format!("Text size · {why}"),
    }
}

/// `SILL_TEST_TEXT_SIZE=<scale|off>[,menu]`, for harness photos only: the scale a window starts
/// with, the toolbar kept up, and with `menu` Aa's menu opened a few seconds after the first frame,
/// so a photo needs no input on the PC.
pub fn test_hook() -> Option<(Option<f64>, bool)> {
    static HOOK: std::sync::OnceLock<Option<(Option<f64>, bool)>> = std::sync::OnceLock::new();
    *HOOK.get_or_init(|| parse_test_hook(&std::env::var("SILL_TEST_TEXT_SIZE").ok()?))
}

fn parse_test_hook(v: &str) -> Option<(Option<f64>, bool)> {
    let (v, menu) = match v.strip_suffix(",menu") {
        Some(v) => (v, true),
        None => (v, false),
    };
    let scale = match v {
        "off" => None,
        v => Some(v.parse::<f64>().ok().filter(|s| SCALES.contains(s))?),
    };
    Some((scale, menu))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_phones_steps_and_limits() {
        assert_eq!(detents(true), vec![0.25, 0.5, 0.75, 1., 1.25, 1.5]);
        assert_eq!(detents(false), SCALES.to_vec());
        assert_eq!(scale_at(OFF), None);
        assert_eq!(scale_at(1.25), Some(1.25));
        assert_eq!(
            detents(true).iter().map(|d| title(*d)).collect::<Vec<_>>(),
            ["Off", "0.5×", "0.75×", "1×", "1.25×", "1.5×"]
        );
        assert!(
            detents(true)
                .iter()
                .filter_map(|d| scale_at(*d))
                .all(|s| (0.25..=4.).contains(&s)),
            "every scale a host takes"
        );
    }
    #[test]
    fn untouched_shows_aa_and_sits_at_off_or_one() {
        assert_eq!(label(None), "Aa");
        assert_eq!(label(Some(0.75)), "0.75×");
        assert_eq!(position(None, true), OFF);
        assert_eq!(position(None, false), 1.);
    }
    #[test]
    fn off_only_where_no_scale_leaves_the_window_alone() {
        assert!(offers_off(Some("macos"), Some(false), true, None));
        assert!(offers_off(None, None, false, None), "before the host says");
        assert!(
            !offers_off(Some("macos"), Some(true), false, None),
            "next window goes on the virtual display"
        );
        assert!(
            offers_off(Some("macos"), Some(true), true, Some(false)),
            "streams in place with the setting on"
        );
        assert!(
            !offers_off(Some("macos"), Some(false), true, Some(true)),
            "still staged after the setting went off"
        );
        assert!(
            !offers_off(Some("windows"), Some(false), true, None),
            "a PC fits an unscaled window at 1×"
        );
    }
    #[test]
    fn says_why_when_it_cannot_apply() {
        assert_eq!(unavailable(true, false), None);
        assert_eq!(unavailable(false, false), Some(UNAVAILABLE));
        assert_eq!(unavailable(true, true), Some(UNAVAILABLE_VIEW));
        assert_eq!(tooltip(Some(1.25), true, None), "Text size: 1.25×");
        assert_eq!(
            tooltip(Some(1.25), true, Some(UNAVAILABLE)),
            "Text size · Available for a window."
        );
    }

    #[test]
    fn test_hook_takes_only_a_step() {
        assert_eq!(parse_test_hook("1.25,menu"), Some((Some(1.25), true)));
        assert_eq!(parse_test_hook("off"), Some((None, false)));
        assert_eq!(parse_test_hook("2"), None);
    }
}
