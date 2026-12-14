**The Mac viewer's source picker: window thumbnails grouped by app (2026-12-14, branch `claude/viewer-window-thumbnails-464b2c` from `one-window` at d38fe0fe).**

What: the stream window's names-only Source menu becomes a picker panel under the toolbar, as the
phones have it (iOS `WindowStrip` and `AppDrawer`, Android `StreamScreen`). The toolbar's Source
button shows the shown app's icon and name and opens it; so does Stream › Choose Source… (⌃⌘K: ⌘K
belongs to the remote screen while keyboard capture is on).

- Nothing new on the wire. The host already broadcasts kind 3 thumbnails and kind 4 app icons to every
  client; `SillClient.State` now carries `thumbnails`, `icons`, the Desktop's display count and index,
  and why the Mac is locked, and `launchApp` sends kind 7.
- `SourcePickerModel` (pure, `Tests/SourcePickerTests.swift`): sections in host order with the shown
  window's app first; the Desktop first, a single tile with Next Display in its header; a filter that
  ignores case and accents and matches titles and app names; "Open an App" (closed apps) only with All
  Apps or a filter; a locked Mac gives only the Desktop; arrow moves by rows chunked per section, up and
  down keep the column, nothing wraps.
- `SourcePicker` (SwiftUI): material card, radius 14, 0.35 scrim that closes on click, 16:10 tiles
  aspect-fit with the app icon as fallback, an accent ring and checkmark on the shown source, the system
  focus ring for keyboard focus. Open: opacity and scale 0.97 from the top, 180 ms; close: fade 150 ms;
  Reduce Motion fades only. Keyboard capture is suspended while it is open and restored on close.
  VoiceOver reads "Mail window: Inbox, showing now".
- Design pass (Fable review): one Desktop tile instead of one per display; the review's "Show all N"
  collapse was not taken.

Verified: swift build, swift test (48, 7 new), Tests/checks/run-all.sh; `-SillRenderPreviews` writes
eight picker states (made-up windows); live against a loopback `SillHost --synthetic` with
TEST ONLY `-SillViewerAfter` (connect, open, arrows, Return switched to a real window and the
toolbar named it, filter with no match, Esc twice, a 700x450 window).

Untested for Noah: VoiceOver end to end, and a host with many displays.
