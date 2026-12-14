//! The stream window's source picker with made-up windows, painted to PNGs:
//! `source_picker_preview <out-dir>`.
#[cfg(windows)]
fn main() -> anyhow::Result<()> {
    let out = std::path::PathBuf::from(std::env::args().nth(1).unwrap_or_else(|| ".".into()));
    std::fs::create_dir_all(&out)?;
    for state in [
        "wide",
        "focus-moved",
        "filter",
        "no-match",
        "all-apps",
        "all-apps-end",
        "hide-apps",
        "locked",
        "no-windows",
        "small-window",
    ] {
        sill_viewer::gui::source_picker::render_preview(
            state,
            &out.join(format!("picker-{state}.png")),
        )?;
    }
    Ok(())
}
#[cfg(not(windows))]
fn main() {}
