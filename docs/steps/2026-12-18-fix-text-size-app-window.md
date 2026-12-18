**Text size does nothing for Claude on a phone: Aa made up with the app's own zoom (2026-12-18, branch `fix/text-size-app-window` from main at 79266e6f).**

The report: "Text size does nothing on full-screen mode in one-app window, at least for Claude" (a Galaxy S25 Ultra,
the Android app, the Virtual Display on). Sill.log of that morning: "Claude keeps 600×532 pt (asked 256×532); asking
600×1247 to keep the device's shape." Aa sizes the window to the panel (384×798) ÷ its scale; Claude takes no less
than 600 points wide, so 0.75×, 1×, 1.25× and 1.5× all streamed the same 600×1247 window and the same picture. Full
screen and one-app mode were by the way; any app with a minimum wider than the panel ÷ Aa does the same.

**The fix.** `AppZoom` (pure) works out how many presses of View › Zoom In (×1.2^0.5, Electron's and Claude's
`ZOOM_LEVEL_STEP` 0.5) make up the ratio of the window taken to the window asked; `AppZoomer` presses them through
Accessibility (AXPress on the menu item found by its ⌘ key) and takes them back when the window stops streaming, Aa
no longer needs them, or Sill quits (the app's Quit and the CLI's signals).
- Only Electron apps (Electron Framework.framework in the bundle): in a native app ⌘+ can be Bigger, a font change.
- Only while the app is frontmost with the streamed window focused: an Electron app zooms its focused window and
  does nothing in the background (tried on GitHub Desktop; Claude's menu code acts on `getFocusedWindow`). Presses
  wait; `settle` runs at each catalog poll and app activation, and the device's first tap brings the app forward.
- Only a window the host sized (a fit on record) or staged, not one in full screen: a window it could not size
  would otherwise read as the largest minimum.
- Taken back with ⌘0 where Actual Size was disabled before the first press (Claude enables it only off zoom 0), so
  presses past the app's largest zoom do not overshoot; otherwise Zoom Out as many times.
- Worked out when the ask changes, not at every poll, so an app that widened its minimum with the zoom would not
  climb to the cap.

**Costs.** The window's zoom changes on the Mac too; Claude keeps its zoom across launches, so a Sill that dies mid-
stream leaves it zoomed until View › Actual Size; a window that stops streaming while another app is in front is
zoomed back when next focused.

**Verified.** `swift build`; `Tests/checks/app-zoom` (the S25 sizes, 20,000 random panels and minimums through
PanelShape) with all its mutants; capture-scale, viewport-bounds, window-restore, stage-release, repo-rules. The press
mechanism on GitHub Desktop (frontmost: zoomed 100→110 % and back; background: nothing). **Not yet tried on the phone
with Claude**; that is the check to make.
