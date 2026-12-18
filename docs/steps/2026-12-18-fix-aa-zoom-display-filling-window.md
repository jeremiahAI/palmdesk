**Aa zooms a window as wide as the virtual display: covering the display is not full screen (2026-12-18, branch `fix/aa-zoom-display-filling-window` from main at daa9b7c9).**

The report, after #33 merged: Text size still did nothing for Claude in one-app full screen on the Galaxy S25 Ultra.
The first reason was the Mac: the running host was build 2346 (2026-12-14), from before #33. With main installed,
Claude's main window zoomed (7 presses), but a Claude window with its side panes open kept a minimum as wide as
the display the host builds (1987 and 2271 points) and still did nothing. Sill.log, 18:02: "Claude keeps 1987×400 pt
(asked 294×184); asking 1987×1244 to keep the device's shape", streamed on a 1987×1274 display, and no "Zoom for Aa".

**Why.** PanelShape asks the device's shape at the size the window takes, and the display is built around that
window, so the window covers 98 % of the display. `zoomForTextScale` read `VirtualStage.windowStillFullScreen`
alone, whose 90 % coverage fallback is meant for a window the stage captured in a full-screen Space (the frame
AppKit reports mid-transition), and so took the window for full screen and asked no zoom.

**The fix.** `AppZoom.makesUp` (pure) holds the rule: AppKit's `AXFullScreen` always counts as full screen, coverage
counts only with the stage's own record that it captured a full-screen Space (`stage.fullScreen`); regular mode
still needs a fit on record. `VirtualStage` exposes `windowInFullScreenSpace` and `windowCoverage`, which
`windowStillFullScreen` is now built from, unchanged.

**Verified.** `Tests/checks/app-zoom`: 56 checks (9 new, the log's 1987×1244 on 1987×1274 first), 21 mutants (4 new)
caught; `stage-release` passes; `Scripts/make-app.sh` builds. On the S25 Ultra over adb, the host run from the
branch's build, Claude's 2271-point window: 1.25× pressed Zoom In 10 times, 0.75× took it to 4 (the window narrowed
to 717 points), 1.25× again to 9 (640 points), and the text on the phone grew and shrank with each.

**Untested for Noah.** The call site's wiring has no check (only the pure rule). `wantedStage` reads
`windowStillFullScreen` the same way, without `stage.fullScreen`, for the envelope; left as it was. The zoom still
waits until the streamed app is frontmost with the window focused: at 18:02 Slack was in front and nothing was
pressed until a tap on the stream.
