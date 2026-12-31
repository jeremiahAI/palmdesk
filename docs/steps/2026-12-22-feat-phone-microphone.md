**A phone's or tablet's microphone as this Mac's (2026-12-22, branch `feat/phone-microphone` from main at b450490).**
Upstream's draft (`microphone`, 5e218f4: the audio plug-in, the Mac's receiver, message kind 48, the iOS side) is
merged with its commits kept. Design: `docs/superpowers/specs/2026-12-22-phone-microphone-design.md`; plan:
`docs/superpowers/plans/2026-12-22-phone-microphone.md`.

- The device's side moved from `iOSClient/` to `Sources/SillClientCore/`, where the client lives here. Its capture is
  iOS alone: the Mac viewer sends no microphone.
- The host switches the Mac's default input while a device is on, and puts it back: at once when it is turned off,
  10 s after the device goes quiet. 60 recordings a minute, not 6: turning it on and off for each phrase is normal use.
- Android: `MicController` holds the rules and `PhoneMic` the phone. The recorder's clock jumps when the phone is busy,
  so `MicClock` believes a jump only once it lasts.
- iPhone and iPad (beta until tried on real ones): the same Mic button as Android's on every stream screen, in place
  of the Share Microphone switch, the Desktop Mic button and `MicrophoneLight`. `MicController` holds the rules. The
  upright phone's row 1 sits 6 pt apart with Mic in it; the top and window bars draw together (`BarFit`).
