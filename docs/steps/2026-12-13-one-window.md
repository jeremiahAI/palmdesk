**One window: Sill for Mac's Connect, Log, Permissions and Remote Access become one main window (2026-12-13, branch `one-window` from `full-app` at c58a516e).**

The design pass approved on the canvas (Devices, This Mac, the menu bar and status menu, Settings): Sill for Mac had
five places to look (Connect, the Log, Settings' six tabs, the status menu, a Remote Access window inside Settings),
each with paragraphs under its controls. Now:

- **Menu bar** (`MainMenu`): Sill (About, Check for Updates…, Settings… ⌘,, Services, Hide ⌘H, Hide Others,
  Show All, Quit), File (New Connection… ⌘N, Connect to Selected ⌘O, Connect To ▸, Pair a Device… ⇧⌘P, Close,
  Disconnect ⇧⌘W), Edit, View (Devices ⌘1, This Mac ⌘2, Activity ⌘3, as Icons / as List, Hide Sidebar ⌃⌘S,
  Show Inspector ⌥⌘I, Zoom In / Out / to Fit with no ⌘± keys, Full Screen), Stream (Source ▸, Exact Keys,
  Capture Keyboard, Disconnect: only with a stream window key), Hosting (Remote Access, Copy Address ▸, Send Audio,
  Direct Wireless Connection, Privacy & Security…), Window (NSApp.windowsMenu, Sill ⌘0) and Help. The three ▸
  submenus are filled by AppDelegate as NSMenuDelegate, by `MainMenu.Dynamic` tag.
- **Main window** (`MainWindow`): an NSSplitViewController, its sidebar Devices, This Mac and Activity over a hosting
  pill (green hosting, accent connected or streaming, orange attention; `HostingLook`). Made once and hidden on close.
  Devices is the viewer's (`ViewerWindows.devicesView(below:)`), made only when Devices first shows, since the viewer's
  identity is what a fresh ad hoc build's keychain asks about; with `presentsDevices` set, `showDevices()` opens it
  there, and `mainWindowOpen` counts toward the Dock icon as viewer windows do. The standalone SillViewer keeps its
  Connect window.
- **Devices**: a header (search, icons/list, inspector, Add Device), Nearby and Saved as tiles or rows with one status
  line and a dot, double-click or Return connects, an inspector, an empty state; under them the paired devices
  (`PairedDevicesSection`, from the old Settings › Devices). Tiles insert with opacity and scale 0.96 over 200 ms,
  opacity only with Reduce Motion.
- **This Mac** (`ThisMac`): the hosting hero and Connected now from the status item's own StatusPresentation, the
  readiness checklist (the old Permissions tab, "n of m" in its header) and the reachability card (the old Remote
  Access: the switch, addresses with copy buttons, the port, the VPN note, sleep). Two columns from 760 pt.
- **Activity** (`LogPane`, was `LogWindow`): the log, unchanged inside.
- **Settings**: General, Streaming, Displays, Privacy & Security (raw value `devices`, so a saved tab still opens it).
  Privacy & Security has the security switches; Allow connections from the internet (with the port forward's rows)
  moved here from Remote Access, shown while Remote Access is on. Turning it on, or Show the pairing window to screen
  sharing, asks first in a confirmation dialog (SwiftUI's, no modal loop), and each keeps a one-line consequence.
- **Copy**: one caption per control. `Footnote` shows a long footnote's first sentence and the whole behind ⓘ
  (`InfoButton`, a popover); the permission rows, Privacy & Security's switches and the reachability card put their
  explanations behind ⓘ.
- **Status menu** (`MenuBuilder`): the card, attention, an update, Connect To ▸ (the viewer's devices, once it is
  made), Quality, Frame Rate, Resolution, Send Audio, Open Sill ⌘0, Settings…, Quit. Virtual Display, the Virtual
  Desktop, Direct Wireless, Launch at Login, Permissions, Pair and Show Log went to the main window, the menu bar and
  Settings.

- **Colour and motion** (asked for on 2026-12-13: "I don't want the app to be a soulless grey. Make good use of color,
  spacing, responsiveness, even motion"): each section has its colour (Devices blue, This Mac indigo, Activity
  orange) on a `TintedSymbol` tile in the sidebar and its header, System Settings' look. Device tiles are tinted by
  kind (`ViewerDevices.tint`: Macs blue, PCs teal, iPhones and iPads pink), full colour when nearby or streaming and
  muted when only saved; they lift with a shadow on hover. This Mac's hero is a card in the status colour, its symbol
  on a lit tile; Readiness has a bar that turns from orange to green. The hosting pill is tinted in the status colour
  and its dot breathes while the Mac is live. Sections come in with a short rise and fade (200 ms), the inspector's
  device and the Connected now rows animate in and out. Every motion is a fade only, or none, under Reduce Motion.
- **Screenshot hooks** (bare binary only): `-SillShowMainAfter '<s> devices|thisMac|activity|settings:<tab>[; …]'`
  and `-SillAppearance light|dark`.
- **Tile pictures** (asked for on 2026-12-14, after the first PR draft): a device tile's band shows the host's
  screen at the end of its last session, cropped to fill, as phones and tablets do (issue #116); a tile without
  one keeps its colour and symbol. The Mac viewer never kept one: it does not run StreamClient, whose picture
  needs `sceneInFront`, which the Mac never set. Now `VideoDecoder` keeps the last keyframe, Disconnect asks the
  host for a fresh one and waits at most `ConnectionList.freshKeyframeWait` (300 ms), and `StreamView.stop`
  decodes it into `TilePictures` (a JPEG at most 640 pixels wide in this app's caches, `<id>.jpg`; a black decode
  never replaces one). `SillViewer test --picture <png>` writes the same decode; run against a synthetic host it
  gave the test pattern at 1512×948.
  After review: closing the stream window takes the fresh picture too (the closing window only lets go of input;
  the view stops once the picture is taken), the picture is kept under both the tile's ID and the host's Mac ID,
  and tiles redraw on a published revision instead of the image cache they fill while drawing.

Deep links: Permissions and Remote Access (onboarding, the attention row, the pairing window's Change port) open This
Mac; the keychain attention row opens Privacy & Security; Show Log opens Activity. Onboarding is dismissed when the
main window is closed with a permission missing, as Settings' close did. The words that named a tab ("Settings ›
Permissions", "Settings › Devices") now say "Sill › This Mac" and "Settings › Privacy & Security", and the checks that
hold them (tour, permission-rows, darken, pairing-sharing) follow; TourPolicy.macDevicesTab is "Privacy & Security".
SillHostCLI's lines are left as they were (its stdout stays byte-identical).

Left out, as behaviour changes for their own tickets: Pause Hosting (no host API), Disconnect for one device or all
(no host API), merging duplicate device records (needs macID in the Bonjour TXT record).

Verified (2026-12-13, this Mac): `swift build -c release`, `swift test` and `Tests/checks/run-all.sh` all pass (the
tour check's What's New word count is 82 now: "Privacy & Security" is two words longer than "Devices"). After shots of
Devices, This Mac and Activity (dark and light) and every Settings pane, from the bare `SillMenuBar --synthetic` build
with `-SillShowMainAfter` and `-SillAppearance`; the PR's Before | After table has them. No keychain prompt showed.
The status menu's After is `-SillRenderPreviews`' menu.txt: a bare build's status item can sit behind the notch.
