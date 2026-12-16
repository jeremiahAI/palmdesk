//! Opening pairing must never put its code, link or secret in anything the host writes. An app-launched host's
//! stdout can be `host.log` itself, so the child below runs the pairing paths with stdout and stderr uncaptured
//! and the log in a file, and the parent reads all three.
use std::{fs, process::Command};

const CHILD: &str = "SILL_PAIRLOG_CHILD";

#[test]
fn pairing_code_and_link_never_reach_the_log() {
    if let Ok(dir) = std::env::var(CHILD) {
        return child(dir.as_ref());
    }
    let dir = tempfile::tempdir().unwrap();
    let out = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "pairing_code_and_link_never_reach_the_log",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(CHILD, dir.path())
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "child failed:\n{stdout}\n{stderr}");
    let log = fs::read_to_string(dir.path().join("host.log")).unwrap();
    let shown = fs::read_to_string(dir.path().join("shown.txt")).unwrap();

    let codes: Vec<&str> = shown
        .lines()
        .filter_map(|l| l.strip_prefix("Code: "))
        .collect();
    let links: Vec<&str> = shown
        .lines()
        .filter(|l| l.starts_with("sill://pair?"))
        .collect();
    assert_eq!((codes.len(), links.len()), (2, 2), "{shown}");
    let mut secrets = vec![];
    for code in &codes {
        let digits: String = code.chars().filter(char::is_ascii_digit).collect();
        assert_eq!(digits.len(), 12, "{code}");
        secrets.push(("code", code.to_string()));
        secrets.push(("code digits", digits));
    }
    for link in &links {
        secrets.push(("link", link.to_string()));
        let s = link
            .split(['?', '&'])
            .find_map(|p| p.strip_prefix("s="))
            .expect("secret");
        secrets.push(("secret", s.to_string()));
    }

    assert_eq!(log.matches("pairing started").count(), 2, "{log}");
    for (name, text) in [
        ("host.log", &*log),
        ("stdout", &*stdout),
        ("stderr", &*stderr),
    ] {
        for (what, needle) in &secrets {
            assert!(
                !text.contains(needle.as_str()),
                "a pairing {what} reached {name}"
            );
        }
        assert!(
            !text.contains("sill://pair"),
            "a pairing link reached {name}"
        );
    }
}

fn child(dir: &std::path::Path) {
    let file = fs::File::create(dir.join("host.log")).unwrap();
    tracing_subscriber::fmt()
        .with_ansi(false)
        .with_env_filter("sill_windows=trace")
        .with_writer(std::sync::Mutex::new(file))
        .init();
    let identity = sill_windows::identity::load(dir).unwrap();
    let host = sill_windows::session::Host::new(identity, "test-pc".into());
    let mut shown = host.open_pairing(&["192.168.1.20".into()]).unwrap();
    shown.push_str(&sill_windows::session::write_pairing_response(&host).unwrap());
    // Only this file, which stands for the window a person reads, holds the codes and links.
    fs::write(dir.join("shown.txt"), shown).unwrap();
}
