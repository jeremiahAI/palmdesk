**Disconnect one paired device from the Mac, and see who is connected and what they watch (2026-12-14, branch `claude/host-manage-devices-b984ae` from fork main at ef3e5bb1).**

What: the Devices list on the Mac ("Paired with this Mac") puts connected devices first. Each one has a green dot on its tile, says what it is watching ("Watching Safari", "Recording …", or
"Connected · nothing chosen yet"), and shows its frame rate, round trip and route in a caption that turns orange when the link is behind. A connected row has a Disconnect button, which shrinks to an icon at narrow
widths. Every row has a ⋯ menu and a context menu with Rename…, Disconnect and Remove, and a pencil appears on hover to rename. The header counts how many devices are connected. After a Disconnect or Remove, a footer line says what happened.

Why: the phones already let you manage one host at a time. The Mac could rename or remove a device, but it couldn't end one device's session without unpairing it.

Wire: the new goodbye reason is `disconnected` (`Goodbye.disconnected`). It always comes with a `message` ("<Mac> ended this session. Tap it to connect again.") and
`reconnect: false`. A device that doesn't know the reason treats it as a notice: it shows the message and doesn't reconnect. Every device from the first public
build does this, so no hello flag is needed (docs/COMPATIBILITY.md). The device stays paired.

Code:
- `RemoteAccess.disconnect(fingerprint:)` cuts the routes the way Remove does, through `onCutOff` and `closeSessions`, but leaves the pairing in place.
- `closeSessions` now takes `message` and `reconnect`.
- `HostStatusSnapshot.Device.fingerprint` (base64url) ties a connected session to its row in the paired list.
- Test hook `-SillDisconnectAfter <s>` (docs/BUILD-AND-RUN.md).
- The headless `SillViewer test` prints `status:` lines, so a run shows the goodbye's text.

Verified:
- `swift build -c release`, `swift test`, and `Tests/checks/run-all.sh`. The goodbye check covers the new reason.
- Previews at 520, 640 and 900 px, in light and dark.
- Live run: a bare `SillMenuBar --synthetic` on loopback paired a headless `SillViewer`. `-SillDisconnectAfter` closed it, and the viewer printed the Mac's message, went to connected false, and
  didn't reconnect. The row went from Disconnect / Watching Test Pattern to "Last connected just now".

Not verified: Disconnect clicked by hand in an installed Sill.app with a real iPhone. The iPhone's wording for the notice in its own UI.
