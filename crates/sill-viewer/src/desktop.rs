//! Which of the host's displays the Desktop shows, from the window list's
//! `desktopDisplays`, `desktopDisplay` (1-based) and `desktopDisplayNames`.
//! Next display (kind 47) moves the Desktop to the host's next display.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Displays {
    /// 1-based.
    pub current: usize,
    pub count: usize,
    /// The host's name for the current display, if it sent one.
    pub name: Option<String>,
}
impl Displays {
    /// From a window list. `None` for a host with one display or none listed.
    pub fn from_catalog(catalog: &serde_json::Value) -> Option<Self> {
        let count = catalog["desktopDisplays"].as_u64()? as usize;
        if count < 2 {
            return None;
        }
        let current = (catalog["desktopDisplay"].as_u64().unwrap_or(1) as usize).clamp(1, count);
        let name = catalog["desktopDisplayNames"]
            .get(current - 1)
            .and_then(|n| n.as_str())
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .map(|n| n.chars().take(60).collect());
        Some(Self {
            current,
            count,
            name,
        })
    }
    /// The toolbar's short form.
    pub fn badge(&self) -> String {
        format!("{}/{}", self.current, self.count)
    }
    /// The Source menu's Desktop item.
    pub fn label(&self) -> String {
        format!("Desktop {} of {}", self.current, self.count)
    }
    /// The display the next press shows (1-based), wrapping.
    pub fn next(&self) -> usize {
        self.current % self.count + 1
    }
    pub fn tooltip(&self) -> String {
        let name = self
            .name
            .as_deref()
            .map(|n| format!(" ({n})"))
            .unwrap_or_default();
        format!(
            "Desktop {}{name}. Next display: {} (Ctrl+D)",
            self.current,
            self.next()
        )
    }
}

/// The window list says the Desktop streams.
pub fn desktop_active(catalog: &serde_json::Value) -> bool {
    catalog["active"].get("desktop").is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn one_display_or_an_old_host_shows_nothing() {
        assert_eq!(Displays::from_catalog(&json!({})), None);
        assert_eq!(
            Displays::from_catalog(&json!({"desktopDisplays": 1, "desktopDisplay": 1})),
            None
        );
    }

    #[test]
    fn two_of_three_with_its_name() {
        let d = Displays::from_catalog(&json!({
            "desktopDisplays": 3, "desktopDisplay": 2,
            "desktopDisplayNames": ["Built-in", " DELL U2720Q ", "TV"],
        }))
        .unwrap();
        assert_eq!(d.badge(), "2/3");
        assert_eq!(d.label(), "Desktop 2 of 3");
        assert_eq!(d.name.as_deref(), Some("DELL U2720Q"));
        assert_eq!(d.next(), 3);
        assert_eq!(
            d.tooltip(),
            "Desktop 2 (DELL U2720Q). Next display: 3 (Ctrl+D)"
        );
    }

    #[test]
    fn last_wraps_and_out_of_range_clamps() {
        let d =
            Displays::from_catalog(&json!({"desktopDisplays": 2, "desktopDisplay": 2})).unwrap();
        assert_eq!(d.next(), 1);
        assert_eq!(d.tooltip(), "Desktop 2. Next display: 1 (Ctrl+D)");
        let d =
            Displays::from_catalog(&json!({"desktopDisplays": 2, "desktopDisplay": 9})).unwrap();
        assert_eq!(d.current, 2);
    }

    #[test]
    fn active_source() {
        assert!(desktop_active(&json!({"active": {"desktop": {}}})));
        assert!(!desktop_active(&json!({"active": {"window": {"id": 4}}})));
        assert!(!desktop_active(&json!({})));
    }
}
