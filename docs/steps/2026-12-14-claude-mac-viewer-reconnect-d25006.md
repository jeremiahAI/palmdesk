**Mac viewer: a dropped stream reconnects by itself, and a saved host can be forgotten (2026-12-14, branch `claude/mac-viewer-reconnect-d25006` from `one-window` at 3f3172de).**

The phones reconnected after a drop; the Mac viewer stopped at "Connection ended" with Reconnect and Close, and had
no way to remove a saved host. Now:

- **Reconnect** (`ViewerReconnectPolicy`, `SillClient.Reconnect`). Whether a session's end reconnects is still
  GoodbyePolicy's (StreamClient sets its `reconnect` only when the outcome says so: never after Disconnect, a host
  that removed this device, one that asks for a new pairing, or an update without `reconnect:true`). How is still
  StreamClient's own engine: a nearby row at once and again after 5/10/20/30 s, a saved host's remote door after
  2/4/8/then every 10 s. The viewer adds two things: a host reached only by a typed address (no pairing, no Bonjour
  name) is dialed again at that address on the same 2/4/8/10 schedule, and the window gives up after
  `ViewerReconnectPolicy.cap` (120 s, `DiscoveryPolicy.redialWindow`, when the phones' remote dials stop too) with
  "Stopped trying to reach ‹Host›." on its ended screen. `ViewerSession.connect` now always starts browsing, so a
  saved host that turns up nearby is found by its row.
- **The overlay** (`ReconnectOverlay`, after a Fable design review): the last frame stays and dims (black 55%), one
  regular-material card says "Reconnecting to ‹Host›…" over a small progress indicator, the session end's own line
  between dials (13 pt, muted; `ViewerReconnectPolicy.line`, none while a dial is under way) in two reserved lines so the card keeps its height as the line clears, and Disconnect (large, Esc). It fades
  in over 200 ms ease-out with the card scaling from 0.97, out over 150 ms; Reduce Motion gets the fade alone. VoiceOver
  hears "Reconnecting to ‹Host›". The toolbar hides while it shows. Given up, the screen says "Can’t reach ‹Host›" with
  large Reconnect (Return) and Close (Esc); a deliberate end still says "Connection ended".
- **Forget** (`ViewerDevices.forget`): the saved pairing with its sightings and group (`StreamClient.forget`, as the
  phones'), the remembered address (`ViewerAddressHosts`), the tile's picture (`TilePictures.forget`) and the host's
  kind (`ViewerPlatform-<id>`). From the tile's and row's context menu (Forget…), the Inspector's foot (a neutral
  bordered "Forget This Device…" under a divider: the red is the confirmation's, as in a Mac inspector) and Edit › Forget “‹Name›”… on the bare Delete key, which is off while a text field
  types so the search keeps its Delete, and off unless the Devices window is key, so a stream window's Delete goes to
  the host. Each asks first: "Forget “‹Name›”?", "This Mac will remove its pairing and saved preview…", a red Forget
  Device and Cancel as the default (Return). A forgotten host's window left on its ended screen closes. Hidden for a device only
  seen nearby (nothing saved), disabled while a window streams it. A device still nearby stays, unsaved.

Test rig: the bare `SillMenuBar --synthetic` now keeps a test host's 127.0.0.1 after pairing (DebugHooks), so its
viewer can stream from `SillHost --synthetic --remote=<port>` with `SILL_TEST_REMOTE_DIR`, and that host can be
stopped and started again. Test runs no longer touch the login keychain (asked for on 2026-12-14: each rebuilt
binary raised "wants to sign using key … in your keychain"): `SILL_TEST_LOOPBACK=1 SILL_TEST_DEVICE_KEY=memory` gives
the viewer a throwaway in-memory device key (DeviceIdentity, the same lines as mac-viewer-sound-clipboard's, so the
two branches merge clean), and this branch adds that such a run skips `SillClient.keychainLocalHost`'s read of the
host's key, which hung a rebuilt binary at launch on the keychain's own prompt. Normal runs keep the Keychain. `SillViewer test` against a synthetic remote door now pairs
and connects in 150 ms (18.5 s before, most of it the keychain).

Verified: unit tests for the route after each goodbye, the back-off and the cap, forgetting address hosts and what
can be forgotten. Live on this Mac against a synthetic host's remote door: the host killed mid-stream → the overlay
over the last frame → the host started again → streaming again by itself within seconds; the host left off → after
120 s "Can’t reach MacBook Pro / Stopped trying to reach MacBook Pro."; Forget from the Delete key → the confirmation → the tile, its pairing
and its picture gone; Delete in the search field still deletes.

Untested for Noah: a real nearby host restarted or Wi-Fi dropped (the row redial), and a typed-address host without a
pairing coming back (unit-tested route only).

Code review (high) fixed: the bare Delete took a stream window's Delete when the Devices window behind it had a
forgettable selection; `pair(link:)` and `pairHome` now end a reconnect still running, whose 120 s give-up would
otherwise cancel the new pairing; the confirmation's default is Cancel; the overlay's line no longer matches English
status words.

