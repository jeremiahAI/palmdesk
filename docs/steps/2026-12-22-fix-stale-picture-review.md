**Review fixes for the picture shown while the link catches up (2026-12-22, branch `fix/stale-picture-review` from the fork's main at e97ad0b2).** Android only; follows `2026-12-22-fix-stale-loading-picture.md`.

- **The tile fades again.** The first frame of a session dropped the last session's tile at once, so it cut to the stream instead of fading. `QuietPictures.live` now leaves the tile until `uncover`, or until the next wait begins.
- **The last picture survives a trip away from the connect screen.** `onResuming` dropped it with nothing streaming; it now does so only while streaming.
- **No tile from a locked computer.** `keepPicture` saves nothing while the lock cover is up, as `captureOldPicture` already did.
- **Verified.** `QuietPicturesTest` covers the tile's fade. The other two are guards read in the code, not run on a device.
