//! What happened on this host, for the Sill window's Activity page: one JSON line per event in
//! `activity.jsonl` beside the host's other files. The host appends; the window reads the newest.
//! Entries carry counts, sizes and device names, never a file's name.
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::Path;

pub const FILE: &str = "activity.jsonl";
/// The file is cut back to `KEEP` entries once it holds twice that.
const KEEP: usize = 200;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// Seconds since 1970.
    pub at: u64,
    /// "files" (later: "connections", "pairing").
    pub kind: String,
    pub title: String,
    pub detail: String,
    pub ok: bool,
    /// From this PC to a device.
    #[serde(default)]
    pub outgoing: bool,
}
impl Entry {
    pub fn files(outgoing: bool, ok: bool, title: String, detail: String) -> Self {
        let at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        Self {
            at,
            kind: "files".into(),
            title,
            detail,
            ok,
            outgoing,
        }
    }
}

pub fn record(directory: &Path, entry: &Entry) -> std::io::Result<()> {
    let path = directory.join(FILE);
    let mut line = serde_json::to_vec(entry)?;
    line.push(b'\n');
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)?
        .write_all(&line)?;
    // Events are rare (a transfer each), so reading the whole file back is cheap.
    let all = read(directory, usize::MAX);
    if all.len() > 2 * KEEP {
        let mut text = Vec::new();
        for e in all[..KEEP].iter().rev() {
            text.extend(serde_json::to_vec(e)?);
            text.push(b'\n');
        }
        crate::identity::atomic_write(&path, &text).map_err(std::io::Error::other)?;
    }
    Ok(())
}

/// The newest `max` entries, newest first; unreadable lines are skipped.
pub fn read(directory: &Path, max: usize) -> Vec<Entry> {
    let Ok(text) = std::fs::read_to_string(directory.join(FILE)) else {
        return vec![];
    };
    text.lines()
        .rev()
        .filter_map(|l| serde_json::from_str(l).ok())
        .take(max)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn entries_read_back_newest_first_and_the_file_is_trimmed() {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..(2 * KEEP + 5) {
            record(
                dir.path(),
                &Entry {
                    at: i as u64,
                    kind: "files".into(),
                    title: format!("t{i}"),
                    detail: "d".into(),
                    ok: true,
                    outgoing: false,
                },
            )
            .unwrap();
        }
        let all = read(dir.path(), usize::MAX);
        assert!(all.len() <= 2 * KEEP);
        assert_eq!(all[0].at, (2 * KEEP + 4) as u64);
        assert!(all.windows(2).all(|w| w[0].at > w[1].at));
        std::fs::write(dir.path().join(FILE), "nonsense\n").unwrap();
        assert!(read(dir.path(), 10).is_empty());
    }
}
