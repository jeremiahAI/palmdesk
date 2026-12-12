**The Mac viewer keeps a host it reached by address as a row in Connect (2026-12-12, branch `fix-save-address-host` from the fork's main at 4aa502c).**

- What was wrong: Add by Address to a host that already trusted this Mac's key (paired earlier by
  another build or the headless viewer) connected and streamed, but the host never appeared in the
  Connect window, so its row and its platform icon could not be seen. The core saves a host only
  after a pairing whose proof checked (`SavedMac`), and no pairing happened here. Away from home,
  Bonjour lists nothing either, so the window stayed at "No devices yet".
- The fix, all in `SillViewerKit`: a viewer-only list, `ViewerAddressHosts` in the defaults (JSON,
  newest first, one per host ID, at most 20), records a host reached by a typed address that has no
  pairing saved here. The Connect window shows it as a row ("By address · last connected …") with
  the platform the host reported, and a tap dials that address again. A host that is paired later
  drops out of the list: its saved row wins. Pairing records and the wire are unchanged.
- Verified: `swift build -c release`; `swift test` (new `ViewerPresentationTests` cases for the list
  and the merge).
- Untested for Noah: a host whose address changes keeps the old address in its row until it is
  added by address again.
