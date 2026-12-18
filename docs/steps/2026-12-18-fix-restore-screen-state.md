**Back from the background, the phone or tablet shows the window it left, in full screen if it was (2026-12-18, branch `fix/restore-screen-state` from fork/main at 79266e6f).**

**The report (Jeremiah).** Streaming one Mac app (Claude) full screen, he backgrounded the client and came back to
the Desktop in a smaller picture, controls shown, instead of the app.

**Why.** The state is lost on both sides, and the client never put it back:
- iOS suspends Sill in the background. The Mac takes no frame from it for `Backlog.deadAfter` (4 s at home) and
  drops it. With no device left the coordinator runs `select(.none)` (StreamCoordinator, `onClientCountChanged`):
  the stream stops and the fitted window goes home (WindowRestore). The host keeps nothing per device by design
  ("the next client picks afresh"). Android lets its session go itself after a 15 s grace (`onBackground`).
- On the return the client reconnects and gets a fresh session. `tearDown` had set `active = .none`, and the
  stream screen, whose `@State chrome` held full screen, was gone with `connected`. The new session's first list
  says nothing streams, so DiscoveryPolicy.autoDesktop asks for the Desktop, with the controls shown.
- macOS itself does not take the window out of full screen: Sill never fits a window that is in macOS full
  screen, and the stop leaves one as it is (Tests/checks/window-restore).
- The Windows viewer keeps its connection while minimized, so it was not affected.

**The fix.** `ScreenResume` (SillClientCore, pure; Android `client/ScreenResume.kt`, the same rules):
- At a session's end (`tearDown`; Android `endSessionState`) the client keeps what streamed: a window by its ID,
  app and title, or the Desktop, and whether the controls were hidden while something streamed. Kept in
  UserDefaults (Android SharedPreferences), so a relaunch finds it too. A Disconnect forgets it; 12 hours
  without a session forget it.
- On the next session's first list, to the same Mac (the saved ID when both know one, else the Mac's name), when
  nothing streams there: the same window, else the app's window with the same title (the app relaunched), else
  the app's only window, else the usual Desktop. It goes as the Desktop rule's own request, so the rule's next
  list in its 10 s spacing does not replace it, and its re-check brings the Desktop if the pick brings nothing.
  When another device already streams something, it is left as it is.
- The controls hide again once the remembered source streams (`fullScreenOwed`, read by StreamScreen's
  `restoreFullScreenIfOwed` when FullScreenPolicy allows a hide; Android's StreamScreen effect). Controls
  hidden because nothing streams are not counted as the person's choice.
- Review (2026-12-18): only a show the person made counts as leaving full screen. The controls FullScreenPolicy
  brings back itself (the Mac's cover, a pairing) leave the memory as it was; Android ignores a turn-off while
  the cover is up and waits for the cover to lift before it restores full screen. The memory is read from
  UserDefaults each time, not held per client, because the Mac viewer's windows share it. A session that ends
  with nothing, or a Disconnect, forgets only its own Mac's memory (`kept`, `forget`). An expired memory, which
  holds a window's title, is dropped when it is read and at launch.
- `-SillNoAutoDesktop 1` turns the resume off too, for tests that want the first list left alone.

**Not done.** Zoom and pan are not kept: the stream screen resets them on every source change. The Desktop's
display (kind 47's step) is not kept either.

**Verified.** `swift build`; `Tests/checks/run-all.sh screen-resume full-screen goodbye repo-rules window-restore`
and `screen-resume --mutants` (21 of 21 caught after the review); the iOS simulator build; Android `testDebugUnitTest`
(ScreenResumeTest, 7 tests). Not run on a device or against a live host: the background drop, reconnect and re-hide are
untested end to end.

**Main's iOS build.** On fork/main the iOS build fails in `SillClient.swift` (the Mac viewer's facade calls
`viewerWindowKey`, `sendViewerClipboard` and `recordingMovies`, which are macOS-only). PR #29 (the rebrand)
guards them; the iOS gate here ran with the same guards applied locally and not committed.
