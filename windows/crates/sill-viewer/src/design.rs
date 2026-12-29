//! Platform-independent viewer presentation policy. Coordinates are DIPs until rasterization.
#[cfg(windows)]
pub(crate) mod colors {
    pub const BLACK: u32 = 0x000000;
    pub const COAL: u32 = 0x161616;
    pub const COAL_RAISED: u32 = 0x1f1f1f;
    pub const ASH: u32 = 0x2e2e2e;
    pub const SMOKE: u32 = 0x9c9c99;
    pub const SNOW: u32 = 0xf4f4f2;
    pub const MINT: u32 = 0xa9f0c8;
    pub const MINT_PRESSED: u32 = 0x93e2b6;
    pub const PINE: u32 = 0x0c3b2b;
    pub const SPRUCE: u32 = 0x0b7a52;
    pub const SPRUCE_PRESSED: u32 = 0x096544;

    pub const DARK: [u32; 7] = [BLACK, COAL, ASH, COAL_RAISED, SNOW, SMOKE, MINT];
    pub const LIGHT: [u32; 7] = [SNOW, 0xffffff, 0xdedede, 0xe7e7e7, 0x1b1b1b, 0x626262, SPRUCE];
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}
pub fn px(dips: f64, dpi: u32) -> i32 {
    (dips * dpi as f64 / 96.).round() as i32
}
pub fn grid_columns(width: f64) -> usize {
    (((width - 56. + 12.) / 192.).floor() as usize).max(1)
}
pub fn tile_rect(index: usize, width: i32, dpi: u32, scroll: i32) -> Rect {
    let dips = width as f64 * 96. / dpi.max(1) as f64;
    let columns = grid_columns(dips);
    let tile = ((dips - 56. - (columns - 1) as f64 * 12.) / columns as f64).min(240.);
    Rect {
        x: px(28. + (index % columns) as f64 * (tile + 12.), dpi),
        y: px(100. + (index / columns) as f64 * 168., dpi) - scroll,
        width: px(tile, dpi),
        height: px(156., dpi),
    }
}
/// The Devices grid with group sections: `sections` holds each section's tile count, in order (the
/// rows are kept section by section). Headed, each section gets a header band above its tiles;
/// not headed (no groups), the grid is `tile_rect`'s flat one. Rects are in the content area's
/// pixels, y from the window's top, less `scroll`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GridLayout {
    pub tiles: Vec<Rect>,
    pub headers: Vec<Rect>,
    /// Where the content ends, unscrolled.
    pub bottom: i32,
}
pub const SECTION_HEADER: f64 = 36.;
pub fn grid_layout(
    sections: &[usize],
    headed: bool,
    width: i32,
    dpi: u32,
    scroll: i32,
) -> GridLayout {
    let count: usize = sections.iter().sum();
    if !headed {
        let tiles: Vec<Rect> = (0..count)
            .map(|i| tile_rect(i, width, dpi, scroll))
            .collect();
        let bottom = tiles.last().map_or(0, |t| t.y + scroll + px(168., dpi));
        return GridLayout {
            tiles,
            headers: vec![],
            bottom,
        };
    }
    let dips = width as f64 * 96. / dpi.max(1) as f64;
    let columns = grid_columns(dips);
    let mut out = GridLayout::default();
    let mut y = 100.;
    for &n in sections {
        out.headers.push(Rect {
            x: px(28., dpi),
            y: px(y, dpi) - scroll,
            width: (width - px(56., dpi)).max(1),
            height: px(SECTION_HEADER, dpi),
        });
        y += SECTION_HEADER;
        for i in 0..n {
            let t = tile_rect(i, width, dpi, 0);
            out.tiles.push(Rect {
                y: px(y + (i / columns) as f64 * 168., dpi) - scroll,
                ..t
            });
        }
        y += n.div_ceil(columns) as f64 * 168.;
    }
    out.bottom = px(y, dpi);
    out
}
/// Arrow-key movement in the drawn grid: Up and Down go to the nearest tile, by x, in the row above
/// or below (which may be in another section); Left and Right go to the previous or next tile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Left,
    Right,
    Up,
    Down,
}
pub fn grid_step(tiles: &[Rect], index: usize, step: Step) -> usize {
    let Some(here) = tiles.get(index) else {
        return index;
    };
    let row = |below: bool| {
        tiles
            .iter()
            .map(|t| t.y)
            .filter(|&y| if below { y > here.y } else { y < here.y })
            .reduce(|a, b| if below { a.min(b) } else { a.max(b) })
    };
    match step {
        Step::Left => index.saturating_sub(1),
        Step::Right => (index + 1).min(tiles.len() - 1),
        Step::Up | Step::Down => row(step == Step::Down)
            .and_then(|y| {
                tiles
                    .iter()
                    .enumerate()
                    .filter(|(_, t)| t.y == y)
                    .min_by_key(|(_, t)| (t.x - here.x).abs())
                    .map(|(i, _)| i)
            })
            .unwrap_or(index),
    }
}
/// The main window's sections, in pane order. Names match the Mac app.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    Devices,
    ThisPc,
    Activity,
}
impl Page {
    pub const ALL: [Page; 3] = [Page::Devices, Page::ThisPc, Page::Activity];
    pub fn title(self) -> &'static str {
        match self {
            Page::Devices => "Devices",
            Page::ThisPc => "This PC",
            Page::Activity => "Activity",
        }
    }
    /// Segoe Fluent Icons code point.
    pub fn glyph(self) -> &'static str {
        match self {
            Page::Devices => "\u{e772}",
            Page::ThisPc => "\u{e977}",
            Page::Activity => "\u{e81c}",
        }
    }
}
/// Widths, in DIPs, of the navigation pane and the device details pane.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shell {
    pub pane: f64,
    /// Narrow windows collapse the pane to an icon rail.
    pub rail: bool,
    pub details: f64,
}
pub fn shell(width: f64, selected: bool, stream: bool) -> Shell {
    if stream {
        return Shell {
            pane: 0.,
            rail: false,
            details: 0.,
        };
    }
    let rail = width < 760.;
    let pane = if rail {
        56.
    } else if width >= 1400. {
        280.
    } else {
        240.
    };
    // Details dock only when the grid keeps room for two tiles beside them.
    let details = if selected && width - pane - 320. >= 420. {
        320.
    } else {
        0.
    };
    Shell {
        pane,
        rail,
        details,
    }
}
/// "13 Dec 2026" (UTC) for a Unix time, as a tooltip or details value.
pub fn absolute_date(unix: f64) -> String {
    // Howard Hinnant's civil_from_days.
    let z = (unix / 86400.).floor() as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    format!("{day} {} {year}", MONTHS[(month - 1) as usize])
}
/// wParam of the tray's `SillOpenSettings` message that opens Pair a device instead.
pub const OPEN_PAIRING: usize = 100;
/// Settings › Streaming presets, as host values.
pub const FRAME_RATES: [u32; 3] = [30, 60, 120];
pub const QUALITIES: [(&str, u32); 3] = [("Low", 8_000_000), ("Standard", 15_000_000), ("High", 40_000_000)];
pub const SCALES: [(&str, f64); 3] = [("Half", 0.5), ("\u{be}", 0.75), ("Full", 1.)];
/// The preset nearest a host value, so a value set elsewhere still shows a choice.
pub fn nearest(values: &[f64], value: f64) -> usize {
    (0..values.len())
        .min_by(|a, b| {
            (values[*a] - value)
                .abs()
                .total_cmp(&(values[*b] - value).abs())
        })
        .unwrap_or(0)
}
/// The pairing dialog's countdown: its text, and whether time is short.
pub fn countdown(remaining_secs: u64) -> (String, bool) {
    let s = remaining_secs.min(5999);
    (format!("{}:{:02}", s / 60, s % 60), s < 60)
}
/// "123456789012" as "1234 5678 9012"; other lengths pass through.
pub fn group_code(code: &str) -> String {
    if code.len() == 12 && code.is_ascii() {
        format!("{} {} {}", &code[..4], &code[4..8], &code[8..])
    } else {
        code.into()
    }
}
/// Cubic ease-out over 0..=1; values outside clamp.
pub fn ease_out(t: f64) -> f64 {
    let t = t.clamp(0., 1.);
    1. - (1. - t).powi(3)
}
/// A stable colour slot for a device, so it keeps its colour across launches.
pub fn device_hue(key: &str, slots: usize) -> usize {
    let hash = key.bytes().fold(0xcbf29ce484222325u64, |h, b| {
        (h ^ b as u64).wrapping_mul(0x100000001b3)
    });
    (hash % slots.max(1) as u64) as usize
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RttColor {
    Unknown,
    Green,
    Amber,
    Red,
}
pub fn rtt_color(ms: Option<f64>) -> RttColor {
    match ms.filter(|ms| ms.is_finite() && *ms >= 0.) {
        None => RttColor::Unknown,
        Some(ms) if ms < 40. => RttColor::Green,
        Some(ms) if ms < 120. => RttColor::Amber,
        _ => RttColor::Red,
    }
}
/// Where a device stands, as the Devices grid shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presence {
    Nearby,
    NeedsPairing,
    /// Not seen on this network; days since the last connection, if any.
    Offline(Option<u64>),
}
pub fn presence(
    nearby: bool,
    needs_pairing: bool,
    last_connected: Option<f64>,
    now: f64,
) -> Presence {
    match (nearby, needs_pairing) {
        (true, true) => Presence::NeedsPairing,
        (true, false) => Presence::Nearby,
        (false, _) => {
            Presence::Offline(last_connected.map(|when| ((now - when).max(0.) / 86400.) as u64))
        }
    }
}
impl Presence {
    pub fn label(self) -> String {
        match self {
            Self::Nearby => "Nearby".into(),
            Self::NeedsPairing => "Needs pairing".into(),
            Self::Offline(None) => "Offline".into(),
            Self::Offline(Some(0)) => "Offline · today".into(),
            Self::Offline(Some(1)) => "Offline · yesterday".into(),
            Self::Offline(Some(n)) => format!("Offline · {n} days ago"),
        }
    }
}
pub fn toolbar_visible(
    connected: bool,
    animations: bool,
    near_top: bool,
    menu_open: bool,
    since_seen_ms: u128,
) -> bool {
    connected && (!animations || near_top || menu_open || since_seen_ms < 2000)
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    Desktop,
    Pc,
    Laptop,
    Phone,
    Tablet,
}
pub fn platform(os: Option<&str>, name: &str) -> Platform {
    let os = os.unwrap_or_default().to_ascii_lowercase();
    let name = name.to_ascii_lowercase();
    if os.contains("ipad") || os.contains("tablet") {
        Platform::Tablet
    } else if os.contains("iphone") || os.contains("ios") || os.contains("android") {
        Platform::Phone
    } else if os.contains("windows") {
        Platform::Pc
    } else if os.contains("laptop")
        || (os.contains("mac") && (name.contains("macbook") || name.contains("laptop")))
    {
        Platform::Laptop
    } else {
        Platform::Desktop
    }
}
/// Clamp saved DIP dimensions using the destination monitor, never the creation monitor.
pub fn restored_size(saved: [i32; 2], work: [i32; 2], dpi: u32, stream: bool) -> (i32, i32) {
    let minimum = if stream { [700., 420.] } else { [520., 380.] };
    let size = std::array::from_fn::<_, 2, _>(|i| {
        let min = px(minimum[i], dpi);
        px(saved[i] as f64, dpi).clamp(min, work[i].max(min))
    });
    (size[0], size[1])
}
#[derive(Debug, PartialEq, Eq)]
pub struct DialogRows {
    pub code_label: i32,
    pub code_field: i32,
    pub code_error: i32,
    pub footnote: i32,
    pub buttons: i32,
    pub client_height: i32,
}
pub fn dialog_rows(address_error: bool, code_error: bool) -> DialogRows {
    let address = if address_error { 30 } else { 0 };
    let code = if code_error { 36 } else { 0 };
    DialogRows {
        code_label: 140 + address,
        code_field: 172 + address,
        code_error: 202 + address,
        footnote: 206 + address + code,
        buttons: 260 + address + code,
        client_height: 336.max(300 + address + code),
    }
}
pub fn keyboard_context(x: i32, y: i32) -> bool {
    x == -1 && y == -1
}
pub fn release_inside(pressed: bool, x: i32, y: i32, width: i32, height: i32) -> bool {
    pressed && x >= 0 && y >= 0 && x < width && y < height
}
#[derive(Debug, PartialEq, Eq)]
pub enum LocalShortcut {
    Connect,
    Add,
    Close,
    Page(Page),
    Settings,
    NextDisplay,
    /// Ctrl+Shift+M mutes the host's sound; Ctrl+M alone still goes to the host.
    Mute,
    /// Ctrl+O in a stream window: the source picker.
    Sources,
    /// Ctrl+Shift+P in a stream window: the Password dialog, to type the Mac's password.
    Password,
    /// Ctrl+= / Ctrl+- / Ctrl+0 (or the number pad's) in a stream window, with the keyboard released:
    /// the window's own zoom. Captured, those keys are the host's, as on the Mac.
    ZoomIn,
    ZoomOut,
    ZoomFit,
}
pub fn local_shortcut(
    captured: bool,
    stream: bool,
    vk: u16,
    ctrl: bool,
    shift: bool,
    alt: bool,
) -> Option<LocalShortcut> {
    if captured {
        return None;
    }
    if (vk, ctrl, shift, alt) == (0x4d, true, true, false) && stream {
        return Some(LocalShortcut::Mute);
    }
    if (vk, ctrl, shift, alt) == (0x50, true, true, false) && stream {
        return Some(LocalShortcut::Password);
    }
    match (vk, ctrl, alt) {
        (0x4b, true, false) => Some(LocalShortcut::Connect),
        (0x4e, true, false) if !stream => Some(LocalShortcut::Add),
        (0x31..=0x33, true, false) if !stream => {
            Some(LocalShortcut::Page(Page::ALL[(vk - 0x31) as usize]))
        }
        (0xbc, true, false) if !stream => Some(LocalShortcut::Settings),
        (0x44, true, false) if stream => Some(LocalShortcut::NextDisplay),
        (0x4f, true, false) if stream => Some(LocalShortcut::Sources),
        (0xbb | 0x6b, true, false) if stream => Some(LocalShortcut::ZoomIn),
        (0xbd | 0x6d, true, false) if stream => Some(LocalShortcut::ZoomOut),
        (0x30 | 0x60, true, false) if stream => Some(LocalShortcut::ZoomFit),
        (0x57, true, false) | (0x73, false, true) => Some(LocalShortcut::Close),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn password_shortcut_only_in_a_released_stream() {
        assert_eq!(local_shortcut(false, true, 0x50, true, true, false), Some(LocalShortcut::Password));
        assert_eq!(local_shortcut(true, true, 0x50, true, true, false), None);
        assert_eq!(local_shortcut(false, false, 0x50, true, true, false), None);
        assert_eq!(local_shortcut(false, true, 0x50, true, false, false), None);
    }
    #[test]
    fn adaptive_columns_and_maximum_width() {
        for (width, columns) in [(520., 2), (640., 3), (700., 3), (820., 4), (1100., 5)] {
            assert_eq!(grid_columns(width), columns);
        }
        assert_eq!(grid_columns(180.), 1);
        assert!(tile_rect(0, 520, 96, 0).width <= 240);
    }
    #[test]
    fn grid_layout_flat_matches_tile_rect_and_headed_adds_bands() {
        let flat = grid_layout(&[5], false, 1000, 96, 0);
        assert_eq!(
            flat.tiles,
            (0..5)
                .map(|i| tile_rect(i, 1000, 96, 0))
                .collect::<Vec<_>>()
        );
        assert!(flat.headers.is_empty());
        assert_eq!(flat.bottom, tile_rect(4, 1000, 96, 0).y + 168);
        // 1000 px at 96 dpi: 4 columns.
        let g = grid_layout(&[2, 5], true, 1000, 96, 10);
        assert_eq!(g.headers.len(), 2);
        assert_eq!(g.headers[0].y, 90);
        assert_eq!(g.tiles[0].y, 126);
        assert_eq!(g.headers[1].y, 100 + 36 + 168 - 10);
        assert_eq!(g.tiles[2].y, g.headers[1].y + 36);
        assert_eq!(g.tiles[6].y, g.tiles[2].y + 168);
        assert_eq!(g.tiles[6].x, g.tiles[0].x);
        assert_eq!(g.bottom, 100 + 36 + 168 + 36 + 2 * 168);
        let hi = grid_layout(&[1], true, 2000, 192, 0);
        assert_eq!(hi.tiles[0].y, px(136., 192));
    }
    #[test]
    fn grid_step_moves_by_drawn_rows_across_sections() {
        let g = grid_layout(&[2, 5], true, 1000, 96, 0);
        assert_eq!(grid_step(&g.tiles, 1, Step::Down), 3);
        assert_eq!(grid_step(&g.tiles, 3, Step::Up), 1);
        assert_eq!(grid_step(&g.tiles, 5, Step::Down), 6);
        assert_eq!(grid_step(&g.tiles, 4, Step::Down), 6);
        assert_eq!(grid_step(&g.tiles, 0, Step::Up), 0);
        assert_eq!(grid_step(&g.tiles, 6, Step::Down), 6);
        assert_eq!(grid_step(&g.tiles, 6, Step::Right), 6);
        assert_eq!(grid_step(&g.tiles, 2, Step::Left), 1);
    }
    #[test]
    fn tile_rects_scale_and_scroll_at_96_144_192() {
        for dpi in [96, 144, 192] {
            let width = px(640., dpi);
            let a = tile_rect(0, width, dpi, 0);
            let b = tile_rect(1, width, dpi, 0);
            let c = tile_rect(3, width, dpi, px(20., dpi));
            assert_eq!(
                a,
                Rect {
                    x: px(28., dpi),
                    y: px(100., dpi),
                    width: px(560. / 3., dpi),
                    height: px(156., dpi)
                }
            );
            assert!(b.x >= a.x + a.width + px(11., dpi));
            assert_eq!(c.x, a.x);
            assert_eq!(c.y, px(248., dpi));
            assert!(tile_rect(2, width, dpi, 0).x + a.width <= width - px(28., dpi) + 1);
        }
    }
    #[test]
    fn latency_boundaries_and_invalid_samples() {
        for value in [None, Some(-1.), Some(f64::NAN)] {
            assert_eq!(rtt_color(value), RttColor::Unknown);
        }
        for (ms, color) in [
            (0., RttColor::Green),
            (39.9, RttColor::Green),
            (40., RttColor::Amber),
            (119.9, RttColor::Amber),
            (120., RttColor::Red),
        ] {
            assert_eq!(rtt_color(Some(ms)), color);
        }
    }
    #[test]
    fn shell_collapses_and_docks_details_by_width() {
        assert_eq!(shell(1200., true, true).pane, 0.);
        let narrow = shell(700., true, false);
        assert!(narrow.rail && narrow.pane == 56. && narrow.details == 0.);
        let default = shell(960., false, false);
        assert!(!default.rail && default.pane == 240. && default.details == 0.);
        assert_eq!(shell(960., true, false).details, 0.);
        assert_eq!(shell(1000., true, false).details, 320.);
        assert_eq!(shell(1600., true, false).pane, 280.);
    }
    #[test]
    fn settings_presets_pick_the_nearest() {
        let rates: Vec<f64> = FRAME_RATES.iter().map(|r| *r as f64).collect();
        assert_eq!(nearest(&rates, 60.), 1);
        assert_eq!(nearest(&rates, 100.), 2);
        let bitrates: Vec<f64> = QUALITIES.iter().map(|q| q.1 as f64).collect();
        assert_eq!(nearest(&bitrates, 15_000_000.), 1);
        assert_eq!(nearest(&bitrates, 1_000_000.), 0);
        assert_eq!(nearest(&[], 1.), 0);
    }
    #[test]
    fn pairing_countdown_and_code() {
        assert_eq!(countdown(300), ("5:00".into(), false));
        assert_eq!(countdown(60), ("1:00".into(), false));
        assert_eq!(countdown(59), ("0:59".into(), true));
        assert_eq!(countdown(0), ("0:00".into(), true));
        assert_eq!(group_code("123456789012"), "1234 5678 9012");
        assert_eq!(group_code("1234"), "1234");
    }
    #[test]
    fn pages_ease_and_hues() {
        assert_eq!(
            local_shortcut(false, false, 0x32, true, false, false),
            Some(LocalShortcut::Page(Page::ThisPc))
        );
        assert_eq!(local_shortcut(false, true, 0x32, true, false, false), None);
        assert_eq!(
            local_shortcut(false, false, 0xbc, true, false, false),
            Some(LocalShortcut::Settings)
        );
        assert_eq!(ease_out(0.), 0.);
        assert_eq!(ease_out(2.), 1.);
        assert!(ease_out(0.5) > 0.5);
        assert_eq!(device_hue("MacBook Pro", 8), device_hue("MacBook Pro", 8));
        assert!(device_hue("x", 8) < 8);
        assert_eq!(absolute_date(0.), "1 Jan 1970");
        assert_eq!(absolute_date(1_797_120_000.), "13 Dec 2026");
        assert_eq!(absolute_date(951_782_400.), "29 Feb 2000");
    }
    #[test]
    fn host_state_copy() {
        let line = |nearby, pairing, last, now| presence(nearby, pairing, last, now).label();
        assert_eq!(line(true, false, None, 0.), "Nearby");
        assert_eq!(line(true, true, Some(0.), 0.), "Needs pairing");
        assert_eq!(line(false, true, None, 0.), "Offline");
        assert_eq!(line(false, false, Some(100.), 0.), "Offline · today");
        assert_eq!(line(false, false, Some(0.), 86400.), "Offline · yesterday");
        assert_eq!(
            line(false, false, Some(0.), 172800.),
            "Offline · 2 days ago"
        );
    }
    #[test]
    fn toolbar_reveal_timeout_and_reduced_motion() {
        assert!(!toolbar_visible(false, false, true, true, 0));
        assert!(toolbar_visible(true, false, false, false, 99999));
        assert!(toolbar_visible(true, true, true, false, 99999));
        assert!(toolbar_visible(true, true, false, true, 99999));
        assert!(toolbar_visible(true, true, false, false, 1999));
        assert!(!toolbar_visible(true, true, false, false, 2000));
    }
    #[test]
    fn tolerant_platform_symbols() {
        assert_eq!(platform(Some("Windows 11"), "my-pc"), Platform::Pc);
        assert_eq!(platform(Some("macOS 15"), "MacBook Pro"), Platform::Laptop);
        assert_eq!(platform(Some("iPhone"), "phone"), Platform::Phone);
        assert_eq!(platform(Some("iPadOS"), "tablet"), Platform::Tablet);
        assert_eq!(platform(None, "my-pc"), Platform::Desktop);
    }
    #[test]
    fn restore_uses_destination_monitor_dpi_and_clamps() {
        for dpi in [96, 144, 192] {
            assert_eq!(
                restored_size([640, 460], [4000, 3000], dpi, false),
                (px(640., dpi), px(460., dpi))
            );
            assert_eq!(
                restored_size([1100, 720], [4000, 3000], dpi, true),
                (px(1100., dpi), px(720., dpi))
            );
            assert_eq!(
                restored_size([1, -1], [4000, 3000], dpi, true),
                (px(700., dpi), px(420., dpi))
            );
        }
        assert_eq!(
            restored_size([9999, 9999], [1920, 1080], 192, false),
            (1920, 1080)
        );
    }
    #[test]
    fn dialog_error_rows_never_overlap() {
        for address in [false, true] {
            for code in [false, true] {
                let r = dialog_rows(address, code);
                assert!(r.code_label >= if address { 166 } else { 140 });
                assert!(r.code_field >= r.code_label + 20);
                assert!(r.code_error >= r.code_field + 20);
                if code {
                    assert!(r.footnote >= r.code_error + 32);
                }
                assert!(r.buttons >= r.footnote + 38);
                assert!(r.buttons + 32 <= r.client_height - 8);
            }
        }
    }
    #[test]
    fn context_menu_keyboard_sentinel_requires_both_coordinates() {
        assert!(keyboard_context(-1, -1));
        assert!(!keyboard_context(-1, 200));
        assert!(!keyboard_context(200, -1));
    }
    #[test]
    fn toolbar_requires_same_button_press_and_inside_release() {
        assert!(!release_inside(false, 10, 10, 28, 28));
        assert!(release_inside(true, 0, 0, 28, 28));
        for (x, y) in [(-1, 10), (10, -1), (28, 10), (10, 28)] {
            assert!(!release_inside(true, x, y, 28, 28));
        }
    }
    #[test]
    fn viewer_shortcuts_require_released_capture() {
        for stream in [false, true] {
            for (vk, ctrl, alt, expected) in [
                (0x4b, true, false, Some(LocalShortcut::Connect)),
                (0x57, true, false, Some(LocalShortcut::Close)),
                (0x73, false, true, Some(LocalShortcut::Close)),
                (
                    0x4e,
                    true,
                    false,
                    if stream {
                        None
                    } else {
                        Some(LocalShortcut::Add)
                    },
                ),
                (
                    0x44,
                    true,
                    false,
                    stream.then_some(LocalShortcut::NextDisplay),
                ),
            ] {
                assert_eq!(local_shortcut(false, stream, vk, ctrl, false, alt), expected);
                assert_eq!(local_shortcut(true, stream, vk, ctrl, false, alt), None);
            }
        }
        assert_eq!(local_shortcut(false, false, 0x4b, true, false, true), None);
        assert_eq!(local_shortcut(false, true, 0x4d, true, true, false), Some(LocalShortcut::Mute));
        assert_eq!(local_shortcut(false, false, 0x4d, true, true, false), None);
        assert_eq!(local_shortcut(false, true, 0x4d, true, false, false), None);
        assert_eq!(local_shortcut(true, true, 0x4d, true, true, false), None);
        assert_eq!(
            local_shortcut(false, true, 0x4f, true, false, false),
            Some(LocalShortcut::Sources)
        );
        assert_eq!(local_shortcut(false, false, 0x4f, true, false, false), None);
        assert_eq!(local_shortcut(false, true, 0xbb, true, false, false), Some(LocalShortcut::ZoomIn));
        assert_eq!(local_shortcut(false, true, 0x6d, true, false, false), Some(LocalShortcut::ZoomOut));
        assert_eq!(local_shortcut(false, true, 0x30, true, false, false), Some(LocalShortcut::ZoomFit));
        assert_eq!(local_shortcut(true, true, 0x30, true, false, false), None, "captured, Ctrl+0 is the host's");
        assert_eq!(local_shortcut(false, false, 0xbb, true, false, false), None);
        assert_eq!(local_shortcut(false, true, 0x30, false, false, false), None);
        assert_eq!(local_shortcut(true, true, 0x4f, true, false, false), None);
    }
}
