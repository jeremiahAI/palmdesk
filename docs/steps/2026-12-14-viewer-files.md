**The Mac viewer sends files to the host and gets files from it (2026-12-14, branch `viewer-files` from main at ef3e5bb1).**

What was there: the viewer's `SillClient` wraps `StreamClient`, whose hello already says the device takes files,
and `StreamClient+Files` already carries the phones' whole transfer (DeviceFiles: offer, parts, acknowledgements,
the Get Files pick). Missing were a way in on the Mac, where files from a host go, and the chip.

**Send Files.**
- The stream toolbar's files menu (`FilesControl`, after Sound) and Stream > Send Files…: an Open panel as a sheet
  on the stream window, many files at once, button "Send". Disabled with the phones' footnote reason when the host
  is off, older or not paired (FilePolicy.deviceOffers); hidden where the host has no files at all.
- Files dragged onto the stream: a dashed outline and "Drop to send to ‹host›" (`FilesDropOverlay`), or the reason
  in orange when the host doesn't take them now.
- Folders are not sent (the phones' rule: "“x” is a folder. Sill sends files, not folders.").

**Get Files.**
- The same menu and Stream > Get Files…: the device's `pick`; the host shows its own Open panel and offers what was
  chosen with `asked`, which is taken at once.
- Files from a host go to ~/Downloads, as a browser's or AirDrop's do (`ViewerFiles.downloads`), staged first in
  Application Support/Sill/Viewer Incoming (never the host side's own staging: Sill.app is a host too) and moved in
  under a free name. `done` tells the host "Downloads". `DeviceInbox` gained `place` for this; the phones' words
  are unchanged.
- An offer the host makes unasked is asked about on the chip (Decline / Save), as the phones' Ask Before does.

**The chip** under the toolbar (`FilesChipView`, ViewerFiles.swift): the phones' words (DeviceFilesCopy) with
"Mac" for the device, a bar with the percentage while bytes move, Cancel while running, and Show in Finder once
files are in Downloads. A new transfer replaces the chip rather than animating into it (`id`).

**Headless.** `SillViewer test … --send-file PATH` (repeatable), `--get-files` and `--accept-files`, with
`SILL_TEST_DOWNLOADS=<scratch>` so a run never writes into the person's Downloads; it prints each chip line
(`files chip: …`) and waits for the transfers' end.

Verified: `ViewerFilesTests` (10), the toolbar previews (`-SillRenderPreviews`: files-offering, sending, sent,
folder, off, picking, asking, receiving, received, receive-lost), and a loopback run against a synthetic test host
(`SILL_TEST_FILES_DIR`, `SILL_TEST_FILES_PICK`): two files sent and saved, one 3 MB file got back byte for byte. Against a Windows host
(sill-windows design-pass-windows, over Tailscale): two files sent and saved byte for byte, and Get Files opened
the host's Open dialog, which closed when the viewer left.

Not verified for Noah: a drop from Finder by hand (the drop path is the same `sendFiles` call), VoiceOver on the
chip, a transfer across a real network to another Mac, choosing a file in a Windows host's Get Files dialog.
