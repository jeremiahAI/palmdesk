//! Groups for saved hosts: the phones' rules (ConnectionList on iOS and Android), so a group reads the
//! same on every viewer. A group is a name per saved host ID, kept in `groups.json` beside the host
//! store. Home, Work and Personal are always offered; hosts with no group sit under Other once any
//! host has one, and with no groups at all the Devices grid has no headers.
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

pub const PRESETS: [&str; 3] = ["Home", "Work", "Personal"];
/// The section of the hosts with no group. Never a group's own name.
pub const OTHER: &str = "Other";
pub const MAX_LEN: usize = 32;

pub type Groups = BTreeMap<String, String>;

/// Whitespace collapsed to single spaces, at most `MAX_LEN` characters; a preset's name in any case is
/// the preset ("work" is Work); None when blank or Other in any case.
pub fn clean(raw: &str) -> Option<String> {
    let joined = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let name = joined.chars().take(MAX_LEN).collect::<String>();
    let name = name.trim();
    if name.is_empty() || name.to_lowercase() == OTHER.to_lowercase() {
        return None;
    }
    Some(
        PRESETS
            .iter()
            .find(|p| p.to_lowercase() == name.to_lowercase())
            .map_or_else(|| name.to_string(), |p| p.to_string()),
    )
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.chars().count() <= 128
}

/// Puts `id` in `group`, or in none for None, blank or Other. A name already in use in another case
/// is that group, so one name never makes two sections.
pub fn set(groups: &mut Groups, id: &str, group: Option<&str>) {
    if !valid_id(id) {
        return;
    }
    match group.and_then(clean) {
        Some(name) => {
            let lower = name.to_lowercase();
            let existing = groups
                .values()
                .filter(|g| g.to_lowercase() == lower)
                .min()
                .cloned();
            groups.insert(id.to_string(), existing.unwrap_or(name));
        }
        None => {
            groups.remove(id);
        }
    }
}

/// Keeps only the groups of hosts still saved.
pub fn prune<'a>(groups: &mut Groups, saved: impl IntoIterator<Item = &'a str>) -> bool {
    let keep: BTreeSet<&str> = saved.into_iter().collect();
    let before = groups.len();
    groups.retain(|id, _| keep.contains(id.as_str()));
    groups.len() != before
}

/// Finder's order: case-insensitive, with runs of digits compared as numbers ("Lab 2" before "Lab 10").
fn finder_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    fn runs(s: &str) -> Vec<(bool, String)> {
        let mut out: Vec<(bool, String)> = vec![];
        for c in s.chars() {
            let digit = c.is_ascii_digit();
            match out.last_mut() {
                Some((d, run)) if *d == digit => run.push(c),
                _ => out.push((digit, c.to_string())),
            }
        }
        out
    }
    let (x, y) = (runs(a), runs(b));
    for ((dx, rx), (dy, ry)) in x.iter().zip(y.iter()) {
        let order = if *dx && *dy {
            let (tx, ty) = (rx.trim_start_matches('0'), ry.trim_start_matches('0'));
            tx.len().cmp(&ty.len()).then_with(|| tx.cmp(ty))
        } else {
            rx.to_lowercase().cmp(&ry.to_lowercase())
        };
        if order.is_ne() {
            return order;
        }
    }
    x.len().cmp(&y.len()).then_with(|| a.cmp(b))
}

/// The order groups come in, in the Group menu and as sections: the presets in their order, then the
/// other names as Finder sorts them.
pub fn ordered(names: &BTreeSet<String>) -> Vec<String> {
    let mut out: Vec<String> = PRESETS
        .iter()
        .filter(|p| names.contains(**p))
        .map(|p| p.to_string())
        .collect();
    let mut rest: Vec<String> = names
        .iter()
        .filter(|n| !PRESETS.contains(&n.as_str()))
        .cloned()
        .collect();
    rest.sort_by(|a, b| finder_cmp(a, b));
    out.extend(rest);
    out
}

/// The Group menu's names: every preset, then the other names in use.
pub fn available(groups: &Groups) -> Vec<String> {
    let mut names: BTreeSet<String> = PRESETS.iter().map(|p| p.to_string()).collect();
    names.extend(groups.values().filter_map(|g| clean(g)));
    ordered(&names)
}

/// The group of a saved host, cleaned.
pub fn group_of(groups: &Groups, id: Option<&str>) -> Option<String> {
    id.and_then(|id| groups.get(id)).and_then(|g| clean(g))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    /// None when no host has a group: one section, drawn with no header.
    pub title: Option<String>,
    /// Indexes into the items, in their own order.
    pub items: Vec<usize>,
}

/// Splits items by group: the groups in `ordered`'s order, each keeping the items' own order, then
/// Other for the rest. `id` gives an item's saved host ID (None for a host that is not saved).
pub fn sections<T>(items: &[T], id: impl Fn(&T) -> Option<&str>, groups: &Groups) -> Vec<Section> {
    if items.is_empty() {
        return vec![];
    }
    let mut by_group: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    let mut other = vec![];
    for (i, item) in items.iter().enumerate() {
        match group_of(groups, id(item)) {
            Some(g) => by_group.entry(g).or_default().push(i),
            None => other.push(i),
        }
    }
    if by_group.is_empty() {
        return vec![Section {
            title: None,
            items: (0..items.len()).collect(),
        }];
    }
    let names: BTreeSet<String> = by_group.keys().cloned().collect();
    let mut out: Vec<Section> = ordered(&names)
        .into_iter()
        .map(|name| Section {
            items: by_group.remove(&name).unwrap_or_default(),
            title: Some(name),
        })
        .collect();
    if !other.is_empty() {
        out.push(Section {
            title: Some(OTHER.to_string()),
            items: other,
        });
    }
    out
}

/// `groups.json` beside `hosts.json`: {host ID: group name}. A missing or unreadable file is no groups.
#[derive(Clone)]
pub struct GroupStore {
    path: PathBuf,
}
impl GroupStore {
    pub fn new(directory: &Path) -> Self {
        Self {
            path: directory.join("groups.json"),
        }
    }
    pub fn load(&self) -> Groups {
        let Ok(bytes) = std::fs::read(&self.path) else {
            return Groups::new();
        };
        let raw: BTreeMap<String, String> = serde_json::from_slice(&bytes).unwrap_or_default();
        raw.into_iter()
            .filter(|(id, _)| valid_id(id))
            .filter_map(|(id, g)| clean(&g).map(|g| (id, g)))
            .collect()
    }
    pub fn save(&self, groups: &Groups) -> anyhow::Result<()> {
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        crate::identity::atomic_write(&self.path, &serde_json::to_vec_pretty(groups)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(pairs: &[(&str, &str)]) -> Groups {
        pairs
            .iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect()
    }

    #[test]
    fn clean_matches_the_phones() {
        assert_eq!(clean("  work "), Some("Work".into()));
        assert_eq!(clean("HOME"), Some("Home".into()));
        assert_eq!(clean("Studio\n  B"), Some("Studio B".into()));
        assert_eq!(clean("   "), None);
        assert_eq!(clean("other"), None);
        assert_eq!(clean("OTHER"), None);
        assert_eq!(clean(&"x".repeat(40)).unwrap().chars().count(), MAX_LEN);
        assert_eq!(
            clean(&format!("{} y", "x".repeat(31))),
            Some("x".repeat(31))
        );
    }

    #[test]
    fn set_reuses_a_name_in_another_case_and_clears() {
        let mut g = map(&[("a", "Home Office")]);
        set(&mut g, "b", Some("home office"));
        assert_eq!(g["b"], "Home Office");
        set(&mut g, "b", Some("Other"));
        assert!(!g.contains_key("b"));
        set(&mut g, "a", None);
        assert!(g.is_empty());
        set(&mut g, "", Some("Work"));
        assert!(g.is_empty());
    }

    #[test]
    fn ordered_puts_presets_first_then_finder_order() {
        let names: BTreeSet<String> = ["lab 10", "Lab 2", "Work", "Attic", "Home"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(
            ordered(&names),
            ["Home", "Work", "Attic", "Lab 2", "lab 10"]
        );
        assert_eq!(
            available(&map(&[("a", "Lab"), ("b", "work")])),
            ["Home", "Work", "Personal", "Lab"]
        );
    }

    #[test]
    fn sections_group_saved_hosts_then_other() {
        let items = [Some("a"), None, Some("b"), Some("c"), Some("d")];
        assert_eq!(
            sections(&items, |i| *i, &Groups::new()),
            [Section {
                title: None,
                items: vec![0, 1, 2, 3, 4]
            }]
        );
        let g = map(&[("a", "Lab"), ("c", "home"), ("d", "Lab"), ("zz", "Work")]);
        let s = sections(&items, |i| *i, &g);
        let titles: Vec<_> = s.iter().map(|s| s.title.clone().unwrap()).collect();
        assert_eq!(titles, ["Home", "Lab", "Other"]);
        assert_eq!(s[1].items, [0, 4]);
        assert_eq!(s[2].items, [1, 2]);
        assert!(sections::<Option<&str>>(&[], |i| *i, &g).is_empty());
    }

    #[test]
    fn prune_keeps_saved_hosts_only() {
        let mut g = map(&[("a", "Home"), ("b", "Work")]);
        assert!(prune(&mut g, ["a"]));
        assert_eq!(g.keys().collect::<Vec<_>>(), ["a"]);
        assert!(!prune(&mut g, ["a", "c"]));
    }

    #[test]
    fn store_round_trips_and_cleans() {
        let d = tempfile::tempdir().unwrap();
        let store = GroupStore::new(d.path());
        assert!(store.load().is_empty());
        std::fs::write(
            d.path().join("groups.json"),
            br#"{"a":" work ","b":"other","":"Home"}"#,
        )
        .unwrap();
        assert_eq!(store.load(), map(&[("a", "Work")]));
        store.save(&map(&[("c", "Lab")])).unwrap();
        assert_eq!(store.load(), map(&[("c", "Lab")]));
        std::fs::write(d.path().join("groups.json"), b"bad").unwrap();
        assert!(store.load().is_empty());
    }
}
