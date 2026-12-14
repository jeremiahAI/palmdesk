**The Mac viewer has Text size (Aa), as the phones do (2026-12-14, branch `viewer-textsize` from main at d33e75bc).**

What Aa is: not a system text setting. `TextScale` (StreamProtocol) is device points per host point, sent as the
Viewport's `scale` (kind 9); the host sizes the streamed window to panel ÷ scale, so its text reads larger or
smaller. The host puts the window back itself (WindowRestore on Off, when the stream moves on, or at the
session's end); a viewer sends nothing more. No protocol change.

**The control.** `TextSizeControl` (TextSizeControl.swift) in the stream toolbar after Keys: a menu of the
phones' steps, Off (where offered), 0.5×, 0.75×, 1×, 1.25×, 1.5× (`TextScale.detents`). The label is "Aa" at
Off and the scale once one is set, in the accent colour. Off is offered by the phones' rule
(`TextScale.offersOff`) and never for a Windows host, which sizes a window with no scale at 1× anyway.
- It applies only while a window streams (`TextScale.selectable`), not on the Desktop or in a locked view. Then
  the label is muted and the menu says why, with the phones' words ("Available for a window.", and the
  locked-view line), as Sound does when Send Audio is off. It is not `.disabled`: a disabled menu can't say why.
- The pick is kept on `ViewerSession.textScale` and sent at once with the window's next Viewport
  (`StreamView.textScale`); a new StreamView after a reconnect gets it again. A new window starts at Off, as the
  viewer did before (it sent `scale: nil`).
- `SillClient.State` gained `textScaleOffersOff`, `textScaleSelectable` and `textScaleUnavailableHint`.

**Test hooks.** `-SillViewerAfter '<s> textsize 1.25|off'` sets the pick as the menu does; `source desktop|TITLE` picks a source by title with no keys sent, and
`place away` moves the stream window to the screen corner farthest from the pointer (both for live checks
against a real host, where typing into the picker could reach the host's front window). Previews:
`toolbar-textsize-off`, `-125` and `-desktop` (`-SillRenderPreviews`).

**Verified.** `swift test` (ViewerTextSizeTests: the steps, the label and help, no Off for a PC host or a
virtual display, the dimmed state keeps its scale) and `Tests/checks/run-all.sh`, all passed; offscreen renders
of the three toolbar states. Live against a real PC host (clipboard off, a private pasteboard, no keys):
its sizer fitted a 1100×720 pt panel at 2× to 1760×1152 px at 1.25×, 2933×1920 at 0.75× and 2200×1440 (1×)
with no scale, and the window's text read larger and smaller on the viewer.

**Untested (for Noah).** VoiceOver over the menu. The Windows viewer's Aa (sill-windows, same branch name) was
checked live against this Mac's host: the host sized the window at 870×548 pt at 1.25× and 1449×913 at 0.75×.
After those sessions the host logged "Restored … to 640×452", but in more than half the runs, Off included,
the window kept the stream's width (WindowRestore's put-back pass did not run); not Aa's, but worth a look.
