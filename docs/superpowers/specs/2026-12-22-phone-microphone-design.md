# Phone microphone for Palmdesk: design

2026-12-22. Status: approved 2026-12-22. Nothing is built.
Repo: this one, remote `fork` = jeremiahAI/palmdesk (public), base `fork/main` (b450490e when written).
`origin` is upstream Saffsanity/sill: read only, never push there.
On approval this file moves to `docs/superpowers/specs/2026-12-22-phone-microphone-design.md` on the feature branch.

Labels: **[D]** decided. **[call]** proposed here, open to change. **[verify]** not proven yet.

## Intent

[D] Use the phone as the computer's microphone for "basically all audio uses": calls, dictation, recording.
[D] A person should not have to select Palmdesk as the microphone in every app.

What it should feel like: tap Mic on the phone, talk, and the Mac hears you. Tap again and the Mac's own mic is back.

## Goals

1. One Mic button on the phone. It shares the phone's mic and makes it the Mac's default input. [D]
2. Turning it off, leaving, or losing the connection gives the Mac its previous mic back. [D]
3. iPhone, iPad and Android phones and tablets → Mac.
4. Two sound modes: **Call** (echo removed) and **Clean** (voice left untouched, for recording). [call]

## Non-goals for this project

- **Windows as the receiving computer.** It is the next project, with its own design, using VB-CABLE. Unknown: Windows
  has no documented call for changing the default input, so automatic switching there may not be possible. [verify]
- A Mac or Windows *viewer* sending its microphone.
- Transcription, several phones mixed together, stereo, or live monitoring of your own voice.
- The mic working with Palmdesk in the background or the phone locked. [call] iOS and Android both need extra
  background-recording permissions for it, and upstream's draft stops there too. Revisit after real use.

## Anti-goals (failure even if it works)

- The Mac left on a silent microphone after the phone goes away.
- The phone recording when the person doesn't know it.
- Having to visit Mac settings for each call.

## Constraints

- Public repo, Apache 2.0. Keep upstream authors' commits and credit. No screenshots of real devices in the PR.
- Compatibility: new hosts keep serving old phones and the reverse. New JSON keys are optional.
- One feature branch and one PR for the repo; phases are commits.
- New UI needs a high-fidelity mock approved before it is built.
- Repo rule: no Swift on real-time audio threads; the plug-in is C.

## Approaches considered

| | Trade-off |
|---|---|
| **A. Reuse upstream's draft, add Android, Clean and auto-switching** | Built in, one install. We carry an audio plug-in and a merge. **Picked.** |
| B. Play into BlackHole / VB-CABLE | No plug-in of ours, but a separate install and someone else's device name. |
| C. Wait for upstream | Least work, no date, no Android. |

Injecting into the built-in mic's own stream was ruled out: macOS has no supported way. Switching the default
input gets the same result for apps that follow the default.

## What already exists

**Upstream draft** [Saffsanity/sill#415](https://github.com/Saffsanity/sill/pull/415), `origin/microphone` at 5e218f42.
Its plan is `docs/microphone-plan.md` on that branch; read it first. It has:

- `Sources/SillMicrophone/`: the plug-in. A visible input device plus a hidden feed only Sill.app may write to.
- `Sources/SillHost/Microphone{Receiver,Output,Setup}.swift`, `SillMicrophone{Device,Feed}.swift`: receiving, playout,
  install / remove / restart through macOS's password prompt.
- `Sources/StreamProtocol/Microphone{,Policy}.swift`: message kind 48 and both sides' rules. AAC-ELD, 48 kHz, mono,
  64 kbps, ten 10 ms packets per message, about 70 kbps in all.
- iPhone and iPad capture with voice processing, and a Share Microphone switch in Settings.

**Prototype** [Saffsanity/sill#560](https://github.com/Saffsanity/sill/issues/560) by sonnyyip, four commits on top of the draft:

| Commit | Adds |
|---|---|
| 6eaccc92 | phone stays awake while sending |
| d5a4ea76 | feed resumes after the Mac's audio setup changes |
| 0be6212b | recovery after a stalled connection |
| 5186685e | the Mic button and switching the Mac's default input |

The author reports testing on a MacBook Pro (macOS 27.3) and an iPhone Duo (iOS 27.3), over Wi-Fi and cellular through
Tailscale: Zoom's mic test and a dictation app worked, and the desk mic was restored. No two-person call was tested.
We have not reproduced any of this. The author invites reuse. The prototype has no Android, no Clean mode.

**Merging into Palmdesk.** A trial merge of #415 conflicts in 17 files. The real ones: `AudioOutput.swift`,
`SessionLink.swift`, `StreamClient.swift` (Palmdesk moved these to `Sources/SillClientCore/`), `HostStatus.swift`,
`StreamCoordinator.swift`, `SettingsPanes.swift`. The rest are docs, checks, plists and the Xcode project. The merge
also carries two unrelated upstream donation commits (`.github/FUNDING.yml`, README tips): keep Palmdesk's side.
The prototype's `iOSClient/` changes will need the same relocation.

Kind 48 is already held for the microphone in Palmdesk's `StreamMessage.swift`.

## Behaviour

### The Mic button

- Off → tap → asks for the phone's mic permission the first time → "Mic on" once the Mac confirms the switch.
- Tap again → off, and the Mac's previous mic is selected again.
- Turning it off does not mute a call: the app may carry on with the Mac's own mic. The mock must make this clear.
- It works on every stream screen, not only Desktop as in the prototype. [call] A person may be in a window when they need it.
- Its position is settled in the mock. It must not take over the Aa control. [call]
- Off every time Palmdesk is launched. What interruptions do to it is in the table below.
- If the Mac isn't set up, the button says so and points to Palmdesk on the Mac.
- The existing Share Microphone switch is removed: one button, one idea. [call]
- Mode (Call or Clean) is remembered; default Call. It lives with the button (long press or a small menu; the mock decides).

### When the phone records

[D] The whole time Mic is on, so the first word survives. The phone's recording indicator stays on until Mic is off.

- Sound leaves the phone only while an app on the Mac is using the microphone. Until then the phone keeps just the last
  second in memory and overwrites it; nothing is saved.
- When an app starts listening, the phone first sends what it kept, then carries on live. That start-up sound plays
  slightly late; the Mac's playout then trims the extra delay during pauses, never mid-word. The draft's playout drops
  late packets and jumps, so it needs a start-up mode for this. How much of the second to send is tuned in testing.
- Palmdesk must be in front, apart from the 10-second hold below. This replaces the draft's "record only while in use".

### Switching the Mac's default input

From the prototype's `InputRoute`:

- Save the current input's ID, switch, read back, then confirm to the phone.
- Restore when the interruption table says so.
- If the person picks another mic on the Mac meanwhile, leave that choice alone.
- If the old mic is unplugged, keep trying quietly; never pick a different one for them.
- Changes only the default input, never the output or the alert device.
- Apps pinned to a particular mic don't follow. Say so once, in the Mac's settings text.

**After a crash.** The prototype restores only when the app next starts, which leaves a silent mic until then. Proposed
fix [call, verify]: the plug-in shows Palmdesk Microphone only while Palmdesk is running (it learns when its client
goes away), so macOS falls back to a real mic by itself. A pass is: within 5 seconds of a crash the default input is *any* real
mic, and at the next launch the *previous* mic is selected, unless another one was chosen since. So the saved
mic must survive a fallback macOS made (the prototype forgets it), and Palmdesk must undo it if macOS reselects Palmdesk
Microphone when it reappears. Phase 0 tests crash, relaunch, and normal quit and reopen. If the fallback doesn't work, keep
restore-on-launch and state the limit in the docs.

**Interruptions.** [call] One rule: a short gap is held for 10 seconds with the Mac still on Palmdesk Microphone
(silent); after that the Mac's mic comes back and Mic is off until tapped again. It never turns itself back on.

| Event | Mac's input | Mic button |
|---|---|---|
| Connection lost, or Wi-Fi to cellular | held 10 s, then restored | resumes by itself within 10 s, else off |
| Control Center, notification shade, a system prompt | held 10 s, then restored | same |
| Switched to another app, or phone locked | held 10 s, then restored | same |
| Phone call, or another app takes the mic | restored at once | off |
| Mic tapped off, left the stream, disconnected | restored at once | off |
| Mac locked, or Palmdesk quits on the Mac | restored at once | off |
| Another phone turns Mic on | stays, now the other phone's | off, and says why |

The 10 seconds start when the Mac notices the connection is gone or the phone says it paused, whichever is first.
The draft already has a 10-second grace (`Host.grace`) for the phone's offer; extend it to the input switch rather than
adding a second timer. The prototype does the opposite today (it releases at once and ends the tap on a hand-over or
any pause), so the phone's `InputTap` and the host's `InputRoute` both change, and the phone renews the same request ID
after reconnecting. Same rules on iOS and Android.

### Sound modes

The mode applies the whole time Mic is on, since the phone is recording throughout.

| | Call | Clean |
|---|---|---|
| iPhone, iPad | voice processing, as the draft | no voice processing, measurement-style input |
| Android | `VOICE_COMMUNICATION` source with echo cancellation | `UNPROCESSED` if supported, else `VOICE_RECOGNITION` |
| Bitrate | 64 kbps | 128 kbps |
| Mac's sound on the phone | plays, and is removed from the mic | muted on the phone's speaker; plays on headphones |

Clean mutes the speaker because without echo removal the mic would record the Mac's own sound. [call]
Bitrate is inside kind 48's existing bounds, so the Mac needs no new field for the mode.
Bluetooth headsets: Call uses the headset's mic; Clean uses the phone's own mic. [call]

Expected delay is about 150 ms (the draft's figure, unmeasured here). Fine for calls and recording, not live monitoring.

### The Mac side

- Settings › Streaming: "Use phone and tablet microphones", off until turned on, with Install, Update, Restart Sound,
  Remove. Installing asks for the Mac password and interrupts all sound for a moment: say so before the click.
- Ordinary Palmdesk updates don't ask again. The draft stamps the plug-in with the app's build number, so every update
  would offer a reinstall; give the plug-in its own version, raised only when the plug-in itself changes. [call]
- Everything a person sees says **Palmdesk Microphone**, never Sill.
- Only paired devices. Refused while the Mac is locked. One phone at a time; the last to turn on wins.

## Technical work

1. **Merge and rename.** Merge `origin/microphone`, then the four prototype commits with authorship kept. New IDs:
   plug-in `dev.palmdesk.microphone`, feed `dev.palmdesk.microphone.feed`, allowed writer `dev.palmdesk.mac`, defaults
   key `PalmdeskPreviousMicrophoneUID`. The signature check uses Palmdesk's team. New IDs let it sit beside Sill's own.
2. **Host.** Crash fallback, 10-second hold, the plug-in's own version, wording.
3. **iOS.** Button on every stream screen, hold and renew, Clean mode, Share Microphone switch removed.
4. **Android (new).** Under `android/.../me/saffer/sill/android/`:
   - `RECORD_AUDIO` permission, asked only on tapping Mic.
   - `audio/`: AudioRecord capture, an AAC-ELD encoder on MediaCodec, packets in kind 48's layout. `EldConfig.kt`
     already reads the codec configuration the other way.
   - `protocol/`: kind 48, the window list's `microphone`, kind 16's microphone state, and a port of the device half of
     `MicrophonePolicy` with the same test cases as Swift.
   - `SoundEngine.kt` plays as media today. Call mode must play through a path Android's echo canceller can hear.
   - The button and its states in `ui/`.

**Biggest Android unknown [verify]:** whether MediaCodec encodes AAC-ELD mono at 48 kHz in 480- or 512-sample packets
that the Mac decodes. Kind 48 allows both sizes. If a device can't, the fallback is a second codec added to kind 16's
`codecs` list (Opus), not a bundled encoder library.

## Phases

[D] Android comes first; the iPhone is tested after the feature is released.

| | What | Done when |
|---|---|---|
| **0. Proof** | Throwaway. Plug-in, renamed, installed on the test Mac, with its owner's OK. Android encoder test on the Android test phone. | QuickTime records a test tone fed to it; an Android test phone clip decodes on the Mac; the crash fallback is known to work or not |
| **1. Mock** | Mic button states, mode choice and Mac settings, phone and tablet | Approved |
| **2. Mac + Android** | Merge, rename, host work, Android capture, protocol, UI | Works on the Android test phone |
| **3. iPhone/iPad code** | Move the draft's and prototype's iOS code over, hold, pre-roll, Clean | Builds, checks pass, simulator with the test tone. Marked beta |
| **4. Proof of use** | The acceptance list on the Android test phone, then one PR | All pass |
| **5. iPhone check** | After release, through TestFlight (no cable needed; depends on Palmdesk's Apple setup being finished) | The acceptance list passes on an iPhone, then the beta label goes |

Until phase 5, say plainly that iPhone echo removal, sound quality and Bluetooth are unproven on a real device by us.

If phase 0 fails on the plug-in, stop and come back: approach B is the fallback, and the phone side carries over.

## Acceptance

On the Android test phone before the PR; on the iPhone in phase 5. The call test needs a second person or a second device signed in as one:

1. With no app settings changed, tap Mic, then dictate on the Mac: the words are right, including the first.
2. A two-person call, phone on speaker: the other side hears no echo of themselves.
3. Clean mode: a 2-minute recording in QuickTime with no gaps.
4. The previous mic returns after: Mic off, leaving Palmdesk, locking the Mac, phone in airplane mode, quitting Palmdesk.
5. Force-quit Palmdesk on the Mac: result matches what phase 0 established.
6. Wi-Fi to cellular mid-call: sound comes back within 10 seconds without touching anything.
7. An older phone app with the new Mac, and the new phone app with an older Mac: no errors, no button.
8. Remove, then reinstall, from Settings.

The repo's own checks (`mic-plugin`, `mic-setup`, `mic-host`, `mic-send`, `microphone`, `compatibility`) pass, extended
for the 10-second hold and the rename. Android gets matching unit tests.

## Left to the builder

File layout, how to resolve each conflict, test structure, exact wording within the copy rules, commit split.

## Security

A paired phone can already type and click on the Mac, so a mic adds no new power. The feed accepts sound only from
Palmdesk's bundle ID; another local program could imitate that ID, but it would already be running as the user.
Sound goes only to the paired Mac and is never saved.
