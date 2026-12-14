**Host menus in the Mac viewer: the streamed app's menus from the toolbar and the menu bar (2026-12-14, branch `claude/viewer-host-menus` from main at 7327a7a).**

What: the Mac viewer shows the host's menus, as the phones do (kinds 27, 24, 25; no protocol change).
- The stream toolbar gets a pull-down after Source, named for the host's app (`filemenu.and.selection`). It
  lists the app's top-level menus; each fills when opened ("Loading…" first), sections between separators,
  marks as checkmarks, shortcuts as right-aligned grey text (never key equivalents: the viewer's own keys
  stay the viewer's). Choosing an item presses it on the host.
- The menu bar gets the same menus as one menu named for the app, after Stream, for the key stream window.
- No button and no bar menu when the host sends no menus (Sill frontmost on a Mac, a PC's Desktop, an older
  host). A host note (a PC window with no accessible menu) shows as one dimmed row.
- A refused press (stale tree) beeps and VoiceOver reads the host's line once, as on the phones.
- `HostMenus.swift` builds the NSMenus from `MacMenuState`; `SillClient` passes the fetch and press calls
  through, and `StreamClient.onMenuRefused` reports a refusal.
- The toolbar stays while the pull-down hangs from it, and opening it closes the picker and Settings.
- While any menu is open Capture Keyboard lets the keys go to the menu (arrows, Return, Escape), and keys held
  down are released on the host first.
- Each submenu keeps its own source and counts its openings: an answer for a menu that has since closed, or
  opened again, changes nothing. No dynamic menu has a key equivalent, so a keystroke never fills them or asks
  the host for its menus.

Verified: a synthetic loopback host serving `Scripts/menufixture.swift`'s menus: the pull-down lists
menufixture, File, Edit, Probe; Probe fills with marks and shortcuts; Probe › Set Label A sets the fixture's
label to A; the menu bar has a "menufixture" menu after Stream. Harness: `-SillViewerAfter` steps
`source TITLE`, `menus S`, `menu TITLE S`, `choose TOP/ITEM` (docs/BUILD-AND-RUN.md).
Live against a PC host: the button is named for the streamed window's app; Probe filled with its items, the
shortcut drawn as Ctrl+Shift+A; the Desktop shows no button. The choice was not pressed on the PC (the test
window was not the PC's front window). The PC host listed Probe but not File, whose only item is Close Window.
Gates: `swift build -c release`, `Tests/checks/run-all.sh` all passed.

Code review (high): one tab stop per menu, so shortcuts line up whatever a title's width (seen on the loopback
fixture's Probe); the Menus button lit while its pull-down is open (from `hostMenusOpen`); the menu bar's host
menu title shortened past 24 characters. Not fixed here: `MacMenuState` sends back the cleaned title (at most 100
characters, trimmed) in kinds 27 and 25, which a PC host, comparing exactly, refuses for a longer title; shared with
the phones, so it is its own change (the Windows viewer keeps the host's title since its PR 24).

