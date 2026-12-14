**Mac viewer: the phones' link line, away quality and locked host's cover (2026-12-14, branch `claude/viewer-link-locked` from main at b70e37de, rebased on 643850dd after the viewer files merged).**

What: the Mac viewer (`SillViewerKit`) now shows two states the phones already had.
- Link and away. While the host says the link is behind (kind 16 `link`, "behind"), a line sits under the
  toolbar: "The link can’t keep up with Balanced. Lower it in Settings." when the popover has a pick to offer, else
  "The link to MacBook Pro can’t keep up." It follows the phones' `LinkLine`: it shows at once, lingers 2 s after
  the report clears, hides while the picker or the settings popover is open, and is announced once per spell. While
  the host counts this connection as away (kind 16 `away`), the round-trip chip carries an "Away" tag, and the
  popover shows the away line ("Away: Low · Standard", or "Home quality: … (a device at home is connected)"), the
  link callout with its "Use …" button, and the away footnote. The off-console view's line takes the link line's
  place, three lines tall.
- Locked host. The phones' `LockedMac.shade` rules: another user on the host covers the picture ("Another user
  started controlling this Mac." / "… this PC." for a Windows host), then "Unlocking…" until the next keyframe or
  4 s; a plain screen lock shows no cover, because the host streams its lock screen and the picker says it is locked.

Why: feature-parity audit batch 4 (the desktop viewers showed only an RTT chip and no lock state).

Decisions:
- Every word and rule is the phones' (`AwayCopy`, `LinkLine`, `LockedMac` in SillClientCore and StreamProtocol);
  `ViewerLinkStatus` (Sources/SillViewerKit/StreamStatus.swift) only picks them for the window. No protocol change.
- `SillClient.State` gained `lockShade` and `lockView`, copied from the client core like the phones read them.
- The cover's words say "this PC" for a Windows host (`LockShadeView.words`).
- The viewer's test steps gained `pair <host:port> <code>` and `settings` (docs/BUILD-AND-RUN.md), so a bare
  `SillMenuBar --synthetic` can pair with a test host and open the popover without the keychain.

Verified:
- `swift build -c release`; `swift test` (all passing), new `Tests/ViewerLinkStatusTests.swift` (5 tests).
- Previews (`-SillRenderPreviews`): toolbar-away, link-line-behind/lowest, settings-panel-away/-away-behind/
  -home-held/-behind-at-home, locked-other-user(-pc), locked-unlocking, locked-off-console-view.
- Live on loopback: a synthetic test host (`SILL_TEST_LOCKED_FILE`, `SILL_TEST_REMOTE_ORIGIN=vpn`) behind
  `Scripts/sillrelay.py --rate-mbps 2`. Headless `SillViewer` logged the away line from the start, the link line at
  10.9 s, the other-user cover, "Unlocking…" lifted on the keyframe 0.2 s later, and no cover for a plain lock.
  The real window was captured with the line, the cover, the crossfade and the popover.

Untested for Noah: VoiceOver reading the line and the cover in a real session; a real other-user switch on a real
Mac (only the test file's); a real slow link away from home.
