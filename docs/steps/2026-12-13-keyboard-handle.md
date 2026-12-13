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
