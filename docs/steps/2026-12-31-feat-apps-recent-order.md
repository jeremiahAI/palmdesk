**The Apps list shows what you used last next to the search field (2026-12-31, branch `feat/apps-recent-order` from the fork's main at fcc4c487).** Android and iOS.

- **Why.** Open now used the host's window order, which is the order the host first saw the windows, never the order of use. The oldest window sat nearest the thumb.
- **What.** Each device remembers the last 64 windows it streamed from each computer (`RecentWindows`, the same rules in Swift and Kotlin). Open now puts the latest nearest the field, then windows never streamed here, the newest opened first. Search still ranks by the best match.
- **On iOS** apps are ordered by their latest used window; an app's own windows keep the host's order, which a repeated tap steps through.
- **Left on purpose.** It is this device's use, not what was used at the computer itself. Window numbers can be reused after the computer restarts, so the order can be a little off until the windows are used again.
- **Verified.** Unit tests for the order, the limit and saving. An earlier build ran on a tablet.
- **Untested.** iOS beyond compiling.
