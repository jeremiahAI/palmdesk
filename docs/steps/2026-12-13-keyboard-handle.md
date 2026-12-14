**The auto keyboard comes back on every tap in a text field, and a controls handle in full screen (2026-12-13, branch `keyboard-handle` from the fork's main at f66632c; Android on `android-keyboard-handle` in jeremiahAI/sill-android).**

Jeremiah found the automatic keyboard unreliable. Tapping the Claude desktop composer a second time
did not bring the keyboard back. Android skipped the keyboard altogether in full screen. Full screen
also had no visible way back to its controls other than the left-edge swipe and shake.

Host (`TextFocusWatcher`, `TextFocusPolicy`, `StreamCoordinator`, `StreamServer`, `CursorShapeWatcher`):
- After every left-button release from a device, the host reads the text focus again about 0.15 s
  later. If no field was found, it reads once more at 0.5 s, for a click the host is still holding
  while the app comes forward. It sends the result to that device even when it has not changed
  (`sendTextFocus(force:)`).
  Before this, a repeat was deduplicated away, so tapping into a field the Mac already had in focus
  sent nothing, and a keyboard the user had closed stayed closed. A newer tap cancels the reads of
  an older one. The lock gate and the frontmost-app rule still apply.
- `AXManualAccessibility` is set once per pid when the watcher arms (`ManualAccessibilityLedger`).
  Chromium and Electron apps, the Claude desktop app among them, build their accessibility tree only
  after this. Without it, their text fields read as nothing. `AXEnhancedUserInterface` is never set,
  because it breaks window animations and positioning.
- When Accessibility has no answer (no focused element), the pointer's shape decides: an I-beam
  counts as a text field (`TextFocusPolicy.afterTap`, `CursorShapeWatcher.isIBeam`). When
  Accessibility does answer, it wins, even when its answer is "not editable".
- Point 4, the app coming forward on click: `raiseIfInteracting` already activates the app and makes
  its window key on left-down, so it is unchanged. The 0.5 s second read covers the delay.

Clients:
- Android now brings the keyboard up in full screen too. The picture moves up out of the keyboard's
  way with `imePadding`, as it does sideways. iOS was read and already acts on every kind-64 message
  in full screen, so its keyboard code is unchanged.
- Controls handle (`ControlsHandlePolicy` in SillClientCore and its Kotlin twin, `ControlsHandle` on
  each client):
  - A semi-transparent pill sits on the right edge at 35 % by default. Drag it and it snaps to the
    nearest edge, lying flat along top and bottom. It fades to 0.3 after 3 s idle.
  - It keeps clear of the home indicator, the gesture bar and the display cutout.
  - A tap opens a row: Keyboard, Apps, Zoom (shows the zoom, tap goes back to 1×), Exit (full screen),
    Settings. A tap anywhere else closes the row.
  - Its spot is saved on the device (`Sill.controlsHandleSpot` / pref `controlsHandleSpot`).
  - On Android, a touch that starts on the handle is not taken as the left-edge swipe. Shake and the
    edge swipe still work.
- Settings › Full Screen gets "Show Controls Handle in Full Screen", on by default. The "Show Keyboard
  in Text Fields" note now says it covers full screen too. No host setting was added.

Checks:
- `text-focus` gains 12 checks and 5 mutants: afterTap, sendsAfterTap, the read timing and the ledger.
- New `controls-handle` check with 25 checks and 10 mutants. Android has the same rules in
  `ControlsHandlePolicyTest`.

Verified:
- `swift build` passes. `text-focus` passes 92/92 with 16/16 mutants caught, and `controls-handle`
  passes 25/25 with 10/10 mutants caught. `run-all.sh` and repo-rules pass.
- The iOS app builds. In the iPhone 17 Simulator mock (`-SillFullScreen 1`):
  - The handle shows on the right.
  - A tap opens the row, and a tap elsewhere closes it.
  - Dragged to the bottom, it lies flat above the home indicator.
  - It fades.
  - Its spot is kept across a relaunch.
- Android `assembleDebug` and `testDebugUnitTest` pass. The APK is installed on the Galaxy S25 Ultra
  and the Tab S11 Ultra.

- Live, with host build 2343 on Jeremiah's Mac and the Galaxy S25 Ultra, windowed: tapping the
  Claude desktop composer logged "no answer from Accessibility; I-beam yes", then "editable (after a
  tap)", and the phone's keyboard came up. So even with `AXManualAccessibility` set, the Claude
  app's composer gives no focused element, and the I-beam fallback is what works there.

Untested for Noah:
- The live re-tap (closing the keyboard, then tapping the same field again) and the live full-screen
  handle. The devices were in use, so these were cut short.
- On a real iPhone or iPad, the handle has not been tried with a live Mac, and its Keyboard and Apps
  buttons have not been pressed there.

**The picture slides above the keyboard instead of the window being resized (2026-12-14).**

Jeremiah asked for full screen to work the way a phone does with its own fields. When the keyboard
opens, the page moves up just enough to keep the field in view, and nothing is resized. Resizing
also restarted capture every time the keyboard opened or closed. After a few rounds, ScreenCaptureKit
stopped answering, and the stream fell back to the desktop.

Wire (`TextFocus`, kind 64): two optional keys, `field` and `caret`. Each is `{x, y, w, h}`, in
fractions of the streamed picture with a top-left origin, rounded to 1/1000. `generation` stays 1:
the host sends kind 64 only to devices with `textFocus >= generation`, so bumping it would cut off
every client in use. A decoder that predates the keys ignores them. A malformed frame is dropped and
the focus kept. A field that isn't editable carries no frames.

Mac host (`TextFocusWatcher`):
- For an editable focus, reads the element's `AXPosition` and `AXSize`.
- Reads the caret from `AXSelectedTextRange` through `AXBoundsForRange`. Only a range and a rect are
  read, never the text.
- Maps both into `currentSourceRect()`, the rect that input maps into.
- A secure field sends its frame and no caret, since the caret would show how many characters it holds.
- Watches the focused field for `AXSelectedTextChanged` and `AXValueChanged`, so the frames follow
  typing. The 0.5 s poll covers apps that post neither.

Windows host (jeremiahAI/sill-windows, branch `keyboard-slide`):
- The field comes from UIA `CurrentBoundingRectangle`, or `GetWindowRect` for a classic edit.
- The caret comes from the system caret (`GUITHREADINFO.rcCaret`). Failing that, UIA
  `TextPattern2.GetCaretRange`, widened to its character when the range answers no rectangle.
- Mapped into `sizer::source_rect`. The process is per-monitor DPI-aware, so everything is in
  physical pixels.
- The same 120 ms settle as before. Only a change of field kind is logged.

Clients (`KeyboardSlide`, in SillClientCore and in Android's `ui/input`, the same rule):
- The anchor is the whole field when it fits above the keyboard. In a taller field it is the caret's
  line. Otherwise it is the line this device last pressed (`lastPress`, the last left-down it sent).
- The slide changes only when the anchor leaves the band between the top and the keyboard, and then
  by the least amount, with a 12 pt/dp margin. It never moves down past 0 and never moves more than
  the keyboard covers.
- Field positions go through the picture's zoom, so a zoomed picture slides correctly too.
- Android, in full screen and sideways: the panel keeps its size, with no `imePadding`. The picture,
  the touch layer and the pointer move together inside an offset box, so touches map unchanged. The
  input method's composing line stays in place.
  - Fit Window Above Keyboard is now off by default. It is only written when changed, so devices that
    never chose move to sliding.
- iOS, in full screen: the picture and its input views get `.offset(y:)` inside the clip. Before this,
  full screen ignored the keyboard's safe area, so the keyboard simply covered the bottom.

Checks: `text-focus` has 105 checks, and all 21 mutants are caught. `keyboard-slide` is new, with
16 checks and 8/8 mutants. Android's `KeyboardSlideTest` checks the same numbers.
