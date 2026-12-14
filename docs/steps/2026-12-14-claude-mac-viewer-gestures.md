**Gestures to the host from the Mac viewer: a Gestures menu and this Mac's trackpad (2026-12-14, branch `claude/mac-viewer-gestures` from main at e3836241).**

What: the Mac viewer sends kind 28, as the phones do (no protocol change; only to a host whose window list says `gestures` ≥ 1).
- Stream › Gestures and a toolbar pull-down (`hand.draw`, shown only for such a host): Mission Control, App Exposé,
  Previous/Next Space, Apps, Show Desktop; on a Windows host Task View, Previous/Next Desktop, Start, Show Desktop
  (`TrackpadGestures.menu`). Then "Send Trackpad Gestures", this Mac's switch (`Sill.viewerTrackpadGestures`, on
  unless turned off), which the menu and the keys don't follow.
- The trackpad: the stream view takes indirect touches (NSTouch) and feeds the phones' recognizer
  (`TrackpadGestures`) in the trackpad's points (`TrackpadCapture`, ViewerGestures.swift). A decided gesture goes
  while the window is key. While a silent stroke's fingers are down the view sends no scroll, and a scroll it cut
  ends on the host.
- The Mission Control and Launchpad keys (keyCode 160, 131) are unchanged.

What macOS allows: nothing public takes a stroke away from macOS while its system gesture is on (System Settings ›
Trackpad › More Gestures); the Dock takes its touches and the view sees them cancelled, so the stroke decides
nothing here and the viewer Mac does the action. A CGEvent tap on the Dock's gesture events needs undocumented
event types: ruled out. `swipe(with:)` comes only with "Swipe between pages" on three fingers and adds nothing.
So the menu is the way that always works; the trackpad sends what macOS leaves (a stroke turned off there, or
moved to the other finger count). The switch's tooltip says so.

Verified: a synthetic loopback host (SILL_TEST_INPUT_LOG): each of the six from the menu (`gesture NAME`) and from
a replayed three- or four-finger stroke (`stroke NAME`) logged on the host as its shortcut, "(not posted: a test
host)". `Tests/checks/gestures` checks the menu's items and when it is enabled.
Not verified: real trackpad touches (no public way to make an NSTouch); whether macOS cancels a stroke it takes
before or after the view sees it lift, and whether four fingers are free while the setting says three.

Code review (high), fixed: a touch whose end went elsewhere (the window resigned key mid-stroke) is cancelled
at the next touch event, and the capture resets when the window resigns key, so it never holds scroll off for
good; a mouse button pressed during a stroke (three-finger drag) abandons it, so a drag is never also a gesture;
a silent stroke's phased scroll still runs the began bookkeeping before it is dropped; "Not Connected" in the
greyed menu. Open: whether macOS cancels the touches of a stroke it takes for itself (else the host would do it
too), which needs a real trackpad.
