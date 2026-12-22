**A phone's or tablet's microphone as this Mac's (2026-12-22, branch `feat/phone-microphone` from main at b450490).**
Upstream's draft (`microphone`, 5e218f4: the audio plug-in, the Mac's receiver, message kind 48, the iOS side) is
merged with its commits kept. Design: `docs/superpowers/specs/2026-12-22-phone-microphone-design.md`; plan:
`docs/superpowers/plans/2026-12-22-phone-microphone.md`.

- The device's side moved from `iOSClient/` to `Sources/SillClientCore/`, where the client lives here. Its capture is
  iOS alone: the Mac viewer sends no microphone. `MicrophoneLight` stays in `iOSClient/`.
