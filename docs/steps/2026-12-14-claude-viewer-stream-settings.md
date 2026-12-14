**Stream settings from the Mac viewer: a toolbar popover that changes the host's quality, resolution, frame rate, encoding speed, virtual display, Virtual Desktop and sound while streaming, as a phone's Settings panel does (2026-12-14, branch `claude/viewer-stream-settings` from main at ef3e5bb1, rebased onto ed55a176).**

What: the stream window's toolbar gains a Stream Settings button (slider.horizontal.3) after Sound;
its popover (`Sources/SillViewerKit/StreamSettingsPanel.swift`) shows Quality (a menu of the seven
presets, plus a hand-set bitrate as "Custom"), Resolution (Retina / Standard), Frame Rate
(60 / 120 fps), and switches for Prioritize Encoding Speed, Virtual Display, Virtual Desktop and
Open Apps (only from a host that reports them), and Send Audio (Beta) with this device's Mute,
which only works while Send Audio is on. A PC host gets its own choices (sill-windows'
`design::QUALITIES`, `SCALES`, `FRAME_RATES`: Low / Standard / High, Half / ¾ / Full,
30 / 60 / 120 fps), the ones its tray and the Windows viewer offer.
The Stream menu has "Stream Settings…" for the same popover.

Why nothing new on the wire: the phones' path already carries all of it. Kind 16 tells, kind 17
changes one field as an absolute value with a token, and `SettingsLedger` (rules 9–11) already
keeps picks pending until answered, refuses fields an older host did not report, and sends the
Virtual Desktop fields only to a session-paired host. `SillClient.State` now carries the ledger's
`displayed` settings, the pending fields and `settingsProblem`; the panel only draws them.

Decisions:
- Direct Wireless is left out: it is the phone's link, meaningless for a Mac viewer.
- A host that sends no kind 16 within 4 s of connecting is shown as one that doesn't take settings
  from here, instead of an endless spinner.
- The footer says every device streaming from that Mac gets the change, and that the stream
  restarts for a moment; when the host is not persistent, that it keeps them until it quits.
- The toolbar stays up while the popover is open.
- Capture Keyboard pauses while the popover is open, as it does for the source picker (one pause
  for both, `ViewerSession.overlayChanged`): its event tap would otherwise send the popover's keys
  to the host. Opening one closes the other.
- A Mac host that cannot make a virtual display while it is off (a SillHost started without
  `--virtual-display`) gets no Virtual Display row: its note names a command-line flag, nothing a
  viewer's user can do. A Windows host's row stays, disabled, with its driver note.

Verified: `swift build -c release`; `swift test` (10 new in `Tests/ViewerSettingsTests.swift`); `Tests/checks/run-all.sh`;
offscreen previews of the panel (`-SillRenderPreviews`: settings-panel, -pending, -limits,
-loading, -older, -pc-host); a headless round trip, `SillViewer test --set-at 2 --set fps=60,scale=2,
bitrate=15000000,speed=1` against a `--synthetic` test host on 127.0.0.1: the four fields go
pending, the host logs the change, the answer clears them, and the stream restarts at
1512×948@60 15 Mbps.

Untested for Noah: the popover in a live Sill.app window (installing a dev build drops TCC grants
and pairings), VoiceOver over the panel, and the Virtual Desktop switches against a paired host.
