**Quiet loading: the last picture stays while the next one comes (2026-12-21, branch `feat/quiet-loading` from main at 7327a7a).** 

Waits used to show black or a full-screen spinner. Now the last picture stays on screen, a small sign says something is coming, and the new picture fades in. The screen blocks only on a first connect, when there is no picture yet.

- Three levels:
  - **nothing** for short waits (the pill shows after 400 ms, the hairline after 300 ms, and once shown each stays at least 500 ms);
  - **quiet**: a top-centre pill or a 2 pt hairline, with the picture kept;
  - **blocking**: a "Connecting to <Mac>" card, only on a first connect.
- **Back from the background, or the link drops:**
  - the last picture stays, dimmed;
  - a "Reconnecting to <Mac>…" pill shows. Once the Mac looks asleep it reads "may be asleep", with **Disconnect** and **Try now**;
  - the stream screen stays until the reconnect stops trying. Before this, Android dropped to the connect screen after 15 s in the background.
- **Switching windows:**
  - the halo moves to the new window at once;
  - the target's thumbnail stands in, blurred and dimmed, until its first frame;
  - Desktop keeps the old picture sharp.
- **Aa, rotation, resizing:** the old picture stays sharp, with the hairline, until the first frame at the new size.
- **Fade-in:** a 220 ms crossfade starts at the first frame actually drawn on screen. The unlocking cover lifts on that frame, not on black.
- **Panels:**
  - the Menus panel uses the hairline instead of its spinner;
  - Settings row spinners wait 300 ms;
  - the Apps panel gets a hairline over its top edge, with no layout change.
- **Reduce Motion** (animator scale 0): cuts in place of fades and slides.
- The timing logic is pure: `client/QuietLoading.kt` on Android and `QuietLoading.swift` in SillClientCore. Both have tests.
- The way the reconnect keeps the stream screen changed. `ReconnectClock.showsStream` now stays true until the dials stop, where before it ended at the quiet point.
