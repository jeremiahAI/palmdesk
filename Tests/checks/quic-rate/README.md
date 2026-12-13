# `quic-rate`

**Checks:** The section 6.1 exact 41-byte feedback vector and parser bounds; step 3's exact 33-byte
version 2 vector, its decoded set and bounds; random loss (no cut at 100 ‰ with a flat trend, runs
of 3 sent frames and a rising trend cut, lossy frames no delay groups, a profile C simulation) and the
additive increase's 0.5 s rtt clamp; steady, growing and
falling delay; arrival groups (libwebrtc's InterArrival bursts: clumped arrivals with no queue make no
trend, a growing queue under clumps still overuses, the 5 ms, propagation, 1 ms send and 100 ms rules); received-rate gating; report loss, duplicates and clock/sequence wraps; silence,
loss and rate bounds; the host's own loss count for parity (whole lost frames, partial frames,
completed frames never named, withheld frames, frames still in flight, report gaps, epochs, the u32 wrap); and the live-bitrate/frame-admission policy, spacing, floors, the measured-output frame rungs (frame cost, keyframes excluded), recovery
headroom and restoration. Times and reports are supplied by the check; no clocks, sockets or
video encoder are opened.

**Compiles:** The production `Sources/SillHost/QUICRate.swift` and this check's `main.swift`
directly with swiftc, using Foundation only.

Run `Tests/checks/run-all.sh quic-rate`. The full run-all.sh discovers this executable run.sh
automatically, like quic-datagrams.

`Scripts/encoder-check/run.sh encoder-rate` additionally compiles the real HEVCEncoder
against stand-in VideoToolbox to check live properties, actual frame admission, restoration,
and that admission drops do not provoke the encoder's slow-state replacement.
