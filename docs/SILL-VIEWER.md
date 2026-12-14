# Sill Viewer for macOS

Sill.app is both the Mac host and viewer. Build on macOS 14 or later with Xcode selected:

```sh
swift build -c release
swift test
Scripts/make-app.sh
```

Choose **Connect to a Device…** (⌘K) in Sill's menu to open **Connect**.
Nearby and saved identities share a card. **Add by Address…** opens a sheet for
an address or pairing link and an optional 12-digit code. Each connection has its own
window, with Source, Shortcuts/Exact, Capture keyboard, the host's sound, Full Screen and Disconnect
in the floating toolbar. Move the pointer near the top to reveal it; Reduce Motion
keeps it visible. Window frames are remembered per host. While Connect or a stream
window is open Sill has a Dock icon and a View menu; closing the last viewer window
returns it to the menu bar.

The existing Sill bundle identifier, entitlements and signing are unchanged.
The separate viewer bundle and `make-viewer-app.sh` have been removed;
`SillViewer` is now only the headless CLI. In restricted build environments,
set `CLANG_MODULE_CACHE_PATH` and `SWIFTPM_MODULECACHE_OVERRIDE` to a writable
folder and use `--disable-sandbox --build-system native` with SwiftPM, or set
`SILL_DISABLE_SANDBOX=1` when invoking `Scripts/make-app.sh`.

Nearby hosts use `_sill._tcp`; saved hosts retain the core's pinned connection and
pairing behavior. Select a host or choose **Add by Address…**. Paste a `sill:`
link or enter the host's address. Leave the pairing code empty for an already paired
device; if the host requests pairing, the sheet focuses the code field. Addresses with an
explicit non-7455 port try TLS first, then retry once as plain TCP if the peer
cannot complete TLS. Refusal and timeout do not trigger a plain retry. Port 7455
and addresses without a port use TLS.
Hosts discovered through Bonjour use their advertised door policy.
The app reads an existing local host identity and recognition key without creating
one or prompting, to hide its own host. `--allow-self` or `defaults write
me.saffer.sill.mac AllowSelf -bool YES` permits self-connections. A host key
in an inaccessible keychain cannot be recognized locally until access is available.

Click the source in the toolbar, or choose **Choose Source…** (⌃⌘K), to open the picker: the Desktop
(with Next Display) and every open window as a thumbnail, grouped by app, the one showing ringed. Type
to filter, move with the arrow keys, Home and End, pick with Return, close with Esc; **All Apps** opens
an app that has no window. Input is mapped to the drawn frame, excluding letterboxes.

A trackpad pinch zooms the stream window's own view of the remote screen, from fit
up to 5×, about the point under the fingers; nothing is sent to the host. While
zoomed in, two-finger scrolling pans the view instead of scrolling the host. The
view also follows the pointer: the mouse near an edge pans that way, and when the
host's own pointer moves out of sight the view glides after it. A
two-finger double tap, or View > Zoom to Fit, goes back to fit (View > Zoom In and
Zoom Out too, without shortcuts, which belong to the remote screen). Clicks map to
the remote pixel drawn under them at every zoom. Mac hosts receive the physical keys;
Windows hosts default to Mac shortcuts (Command becomes Control, Control becomes
GUI). **Exact keys** preserves physical modifiers. Both modes advertise
`platform: "macos", keys: "exact"`; the host never applies an additional alias.
The viewer never advertises or sets `textFocus`.

Without Capture Keyboard, ⌘K, ⌘W, ⌘Q and other menu shortcuts act on the viewer,
like Screen Sharing. Turn on **View > Capture Keyboard** to send them to the remote host.

**Capture keyboard** requests Accessibility access. While its stream window is key,
a session event tap captures system shortcuts. Press Control and Option together
to release capture. Without permission, a banner explains that only local events
are captured. Input methods and emoji use the macOS text input client. Audio uses
the core's SillAudio/AVAudioEngine playout.

## Sound and clipboard

The host's sound plays as on the phones. The speaker in the toolbar (and **Stream > Mute**, ⇧⌘M)
mutes one host; each host's Mute is kept across launches (`Sill.soundMuted.<host id>`), never the
phones' one device-wide switch. When the host's Send Audio is off the speaker shows a badge, and its
menu (or **Stream > Host Sends Audio**) turns it on, for every device. A host without sound shows no
speaker.

**Stream > Share Clipboard** (on unless turned off) and **Include Images** (off unless turned on)
are the phones' switches, for every host. While a stream window is key, this Mac's copy goes to its
host when the window comes to the front and whenever it changes (looked at once a second), never one a
password manager marks concealed or transient. A host's copy is written here only while its window
is key or within 2 s of leaving the front, and cleared after 10 minutes if nothing replaced it. The
host's own copy is never sent back. A note under the toolbar says "Sent to ‹Mac›’s clipboard. Press
⌘V there.", "Copied from ‹Mac›." or why not.

## Headless testing

No windows are created by the test entry point. Start a host separately, then run:

```sh
.build/release/SillViewer test --host 127.0.0.1:PORT --source desktop \
  --frames 60 --seconds 20 --png /tmp/sill-last.png --allow-self
.build/release/SillViewer test --host host.example:7455 --code '0000 0000 0000' \
  --source window:123 --frames 120 --script /tmp/input.json --seconds 30
```

An input script is a JSON array. Each `delay` is seconds after the preceding event
(or after connection for the first); each `event` is an exact InputEvent wire JSON
value. Script keys are already mapped: the test mode sends them as written.

Sound and clipboard: `--mute-at <s>` and `--unmute-at <s>` (seconds after connecting), `--copy TEXT`
(put on the viewer's pasteboard a second after connecting and sent as a key stream window sends it)
and `--stay` (all of `--seconds`, looking at the pasteboard once a second as the window does).
With `SILL_TEST_LOOPBACK=1`, `SILL_TEST_PASTEBOARD=<name>` gives the viewer a pasteboard of its own
(as a `--synthetic` host takes it), and `SILL_TEST_DEVICE_KEY=memory` (with it, in Sill.app's bare
binary too) pairs with a key kept in memory, so a rebuilt binary never asks the Keychain. Each run is then a new device: give
it a fresh host's code.

Recording: `--record-at <s>` starts one (the 3-2-1 count, then the light) that many seconds after connecting,
`--record-for <s>` (default 5) stops it that long after the light, and `--no-record-sound` leaves the host's
sound out. The console prints `recording: <phase> <light>`, the note and `recording movies: [...]`; the movie goes
to `SILL_TEST_RECORDINGS=<dir>` when set, else ~/Movies/Sill Recordings. Add `--stay` so the host logs the stop
before the session ends.

```sh
SILL_TEST_LOOPBACK=1 SILL_TEST_DEVICE_KEY=memory SILL_TEST_PASTEBOARD=me.saffer.sill.test.viewer \
  .build/debug/SillViewer test --host 127.0.0.1:PORT --code CODE --allow-self \
  --seconds 14 --stay --mute-at 4 --unmute-at 8 --copy "from the viewer"
```

`--picture <file.png>` also writes the session's last keyframe decoded on its own: the picture a
device tile keeps when a stream window's session ends (`TilePictures`, issue #116).

```json
[
  {"delay": 0.5, "event": {"pointer": {"_0": "move", "x": 0.5, "y": 0.5}}},
  {"delay": 0.1, "event": {"key": {"hidUsage": 6, "down": true, "modifiers": 1048576}}},
  {"delay": 0.1, "event": {"key": {"hidUsage": 6, "down": false, "modifiers": 0}}}
]
```

The test selects its source after connection, uses VTDecompressionSession, and
succeeds only after at least the requested frame count and a receipt ping following
the complete script.
`--seconds` is an overall deadline including pairing. After `--code` pairs, the test dials the
saved host, and it keeps a loopback address (a test host on 127.0.0.1) that release builds of the
apps drop when they save a host. It writes the last decoded
image when `--png` is supplied. Standard output contains one summary line:
`connected_ms`, `first_frame_ms`, `frames`, `fps`, `decode_ms_p50`,
`decode_ms_p95`, `rtt_ms` (a receipt ping after the script), and application wire `bytes`.
Diagnostics go to standard error. Failure exits 1, success exits 0.

## Transport contract

TCP is the only current transport. Logical lanes route by message kind:
control (all others), input (8, 26–28), video (0, 1, 44), audio (43), bulk (2–5).
Ordering is guaranteed only within a lane. Future QUIC generation 2 datagrams may
lose whole video/audio messages. The decoder waits for a keyframe after decode
trouble and requests kind 44 with the core's retry/backoff policy; source selection
is never used as recovery. Audio uses the existing loss-aware playout model.

## Known issues / follow-ups

- The IME candidate window anchors to the whole stream view instead of the text caret.
