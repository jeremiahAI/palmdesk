**The Mac viewer records the stream, as the phones do (2026-12-14, branch `claude/viewer-recording` from main at e3836241).**

What it is: the phones' recorder (docs/recording-plan.md: `StreamRecorder`, `RecordingPolicy`, `RecordingClock`,
`RecordedSound`, `StreamClient+Recording`) already lived in `SillClientCore` and built on macOS; the Mac viewer now
wires it up. The received HEVC is kept as is in a .mov (4 s fragments) with the host's sound decoded by the
recorder's own decoder (whatever Mute says) and written as AAC-LC 48 kHz stereo. The host is told the same way:
`ClientStats.recording` once a second, so its "being recorded" notice shows. No protocol change.

**Where and when.**
- Movies go to ~/Movies/Sill Recordings (`ViewerRecordings`), named as on the phones ("Sill 2026-12-14 at
  23.04.05.mov", then "(2)" for a part after new parameter sets). The space rule is the phones' (refuse under
  1.5 GB, warn under 3 GB or 5 min, stop under 1 GB), read from that folder's volume.
- It ends on Stop, the session's end or a disconnect (an auto-reconnect does not resume it), the window closing,
  the Mac going to sleep (`NSWorkspace.willSleepNotification`; the note says "when this Mac went to sleep"), space
  and a writer failure. Hiding Sill or switching apps does not end it.
- `RecordingPolicy.Copy.note` gained `place:` and `leftWhy:` with the phones' words as defaults.

**The control.** `RecordControl` (RecordControl.swift) in the stream toolbar after Files: a `record.circle` menu
(Start Recording, dimmed with the phones' reason when it can't; Record Sound, dimmed with "Turn on Send Audio…"
when the Mac sends none; Show Recordings in Finder). While it runs the same slot is the 3-2-1 count, then the
light: a red dot and "0:42 · 126 MB" in a dark capsule, orange "· 4 min left" when low, "Starting…" with a dimmed
dot; a click stops it (or cancels the count). The toolbar stays shown while a recording runs, so the light can't
hide. After it, `RecordingNoteChip` under the toolbar says where it went, with Show in Finder.
`SillClient` gained `startRecording()`, `stopRecording()` and `recordSound`; its State the recording status,
rows, note and the movies of the last one. `LinkChip` is `.fixedSize()` so the light can't squeeze it.

**Test hooks.** `SILL_TEST_RECORDINGS=<dir>` (the folder), `-SillViewerAfter '<s> record start|stop'`, the
headless `SillViewer test --record-at S --record-for S --no-record-sound`, previews `toolbar-record-idle`,
`-count`, `-starting`, `-on`, `-low` and `note-recording-saved`; `-SillRecordingSpace <bytes>` (DEBUG) as on iOS.

**Verified.** `swift test` (ViewerRecordingTests: the light's words, the dimmed hint, the Mac's notes, the folder)
and `Tests/checks/run-all.sh`. Live on loopback against `SillHost --synthetic --audio`: count 3/2/1, "Starting…",
the light to 0:08, the note; ffprobe of the movie: hevc (hvc1) 1512×948 and aac 48 kHz stereo; the host logged
"started recording the stream" and "stopped recording the stream". Untested for Noah: a long recording, a real
Mac's sleep mid-recording, a part split after a host's new parameter sets.
