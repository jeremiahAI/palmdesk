# Phone Microphone Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Tap Mic on the phone and the Mac hears you in every app that follows the default microphone; tap again and the Mac's own mic is back.

**Architecture:** Merge upstream's draft (audio plug-in, host receiver, message kind 48) and sonnyyip's four prototype commits into Palmdesk. Change the shared rules so a short interruption is held for 10 seconds and the first word survives. Then add Android capture and move the iOS code over.

**Tech Stack:** Swift 6 / SwiftPM (host, shared protocol), C (Audio Server Plug-in), Kotlin + Compose + MediaCodec (Android), SwiftUI (iOS). No new dependencies in the apps; Android tests gain `androidx.test:runner`.

**Spec:** `2026-12-22-phone-microphone-design.md`, beside this file. Task 4 moves both to `docs/superpowers/{specs,plans}/` on the feature branch.

## Global Constraints

- The repo. Base `fork/main`. Never push to `origin` (upstream). One branch `feat/phone-microphone`, one PR to jeremiahAI/palmdesk; phases are commits.
- Keep upstream authors' commits and credit. No agent attribution in commits or the PR.
- Public repo: no pictures of real devices in the PR. They go to a private artifact.
- Everything a person reads says **Palmdesk Microphone**, never Sill. Copy sounds like a person talking.
- IDs: plug-in and mic `dev.palmdesk.microphone`, feed `dev.palmdesk.microphone.feed`, allowed writer `dev.palmdesk.mac`, defaults key `PalmdeskPreviousMicrophoneUID`.
- Additive wire only: new JSON keys optional, kind 48 sent only to a host whose window list says `microphone` ≥ 1.
- No Swift on real-time audio threads. Android minSdk 29.
- Hold: 10 s (`Host.grace`). Kept audio: 1.0 s. Kept audio sent: 0.6 s. Bitrate: 64,000 Call, 128,000 Clean. 48 kHz mono.
- Off at every launch. Only the mode is remembered; default Call.
- Paired devices only, refused while the Mac is locked, last phone to turn on wins.
- Swift checks: `Tests/checks/run-all.sh <names>`. Android: `cd android && ./gradlew testDebugUnitTest`. Host tests run with `SILL_TEST_REMOTE_DIR` and `SILL_TEST_LOOPBACK=1`, so no keychain prompts.
- Installing anything on a Mac is asked first, and its owner types the password.

## Review Focus

1. **The catch-up burst gets the phone refused.** The host refuses a device for 60 s above 1.5 s of sound per second over 2 s. A full second of kept audio reaches that limit exactly. Expected: normal start-up is never refused. (Task 8)
2. **Palmdesk mutes itself on Android.** `MacSound.checkCall()` treats any audio mode but normal as a phone call. Call mode sets one. Expected: the Mac's sound keeps playing. (Task 13)
3. **Phone A comes back after phone B took over.** Expected: B keeps the mic; A shows off and says why. (Task 8)
4. **Wi-Fi to cellular: the new connection arrives before the old one is seen to drop.** Expected: the mic stays on, and the old connection's late goodbye does not turn it off. (Task 8)
5. **Mic permission denied for good.** Expected: tapping Mic explains it and opens the app's settings page. (Task 14)

## File Map

| File | Job |
|---|---|
| `Sources/SillMicrophone/{SillMicrophone.c,Info.plist}` | The plug-in. Shows the mic only while Palmdesk runs |
| `Sources/StreamProtocol/{Microphone,MicrophonePolicy}.swift` | Messages, and both sides' rules |
| `Sources/StreamProtocol/PreRoll.swift` (new) | Last second of sound, in memory |
| `Sources/SillAudio/AudioPlayout.swift` | Start-up mode: play kept audio, trim the delay in pauses |
| `Sources/SillHost/Microphone*.swift`, `SillMicrophone*.swift` | Receive, install, switch the default input |
| `Sources/SillMenuBar/MicrophoneSettings.swift` | Mac settings |
| `android/…/protocol/{Microphone,MicrophonePolicy,PreRoll}.kt` (new) | The Swift rules, ported |
| `android/…/audio/{MicCapture,EldEncoder,MicSender}.kt` (new) | Record, encode, send |
| `android/…/client/MicController.kt` (new) | One owner of Mic state for the UI |
| `Sources/SillClientCore/{StreamClient+Microphone,MicrophoneCapture,MicrophoneSender}.swift` | iOS side, relocated |

`android/…` is `android/app/src/main/java/me/saffer/sill/android`; its tests are in the matching `src/test` folder.


## Phase 0: Proof (throwaway, branch `spike/phone-mic`)

### Task 1: The plug-in on a real Mac

**Files:** Create in worktree `.worktrees/phone-mic-spike` off `origin/microphone`: `Spike/MicProof/` (small signed Mac app). Modify: `Sources/SillMicrophone/{SillMicrophone.c,Info.plist}`.

**Interfaces:** Produces: a written verdict in `2026-12-22-phone-microphone-proof.md` (notes folder) that Task 7 reads: does the fallback work, and does macOS reselect the mic when it reappears.

- [ ] **Step 1:** Use proof-only IDs (`dev.palmdesk.microphone.proof`, writer `dev.palmdesk.micproof`), so nothing collides with an installed Palmdesk or with Sill.
- [ ] **Step 2:** In `SillMicrophone.c`, list the visible mic in `kAudioPlugInPropertyDeviceList` only while the feed has an allowed client. In `SM_AddDeviceClient` / `SM_RemoveDeviceClient`, call `gHost->PropertiesChanged` for that property when the count crosses 0↔1. The feed is always listed.
- [ ] **Step 3:** MicProof opens the feed, plays a 440 Hz tone, and has buttons to make the proof mic the default input and to restore it.
- [ ] **Step 4:** Say that all sound will stop for a moment. Get a yes first. Install with the draft's own script.
- [ ] **Step 5:** Record 10 s in QuickTime from the default input. Pass: a clean 440 Hz tone, no gaps.
- [ ] **Step 6:** Run each case three times and write down the default input at 0, 5 and 30 s, and after relaunch: `kill -9`, normal quit, quit and reopen, and `kill -9` with a USB or Bluetooth mic as the previous one. Pass: a real mic within 5 s of the kill.
- [ ] **Step 7:** Remove the proof plug-in, restore the input, and check that `/Library/Audio/Plug-Ins/HAL` is as it was.

**Gate:** if step 5 fails, stop and go back with approach B. If only step 6 fails, continue; Task 7 has the branch for it.

### Task 2: The Android test phone can encode what the Mac decodes

**Files:** Create in the spike worktree: `android/app/src/androidTest/java/me/saffer/sill/android/EldEncodeProof.kt`, `Spike/decode-eld.swift`.

**Interfaces:** Produces, in the same proof note: encoder name, frame size (480 or 512), priming frames, `csd-0` bytes, and the cookie form the Mac accepts.

- [ ] **Step 1:** Encode 5 s of a 440 Hz tone with a click each second through MediaCodec: `audio/mp4a-latm`, `KEY_AAC_PROFILE = AACObjectELD`, 48 kHz, mono, SBR off, at 64,000 and at 128,000. Write the packets and `csd-0` to a file. Run it on the Android test phone. The project has no device tests yet: add `testInstrumentationRunner` and `androidx.test:runner` (test only).
- [ ] **Step 2:** Decode on the Mac with `Sources/SillAudio`'s decoder. Try `csd-0` as it is, then wrapped in an ES_Descriptor.
- [ ] **Step 3:** Pass: five clicks one second apart (±1 ms), no decode errors, both bitrates.

**Gate:** if ELD fails, Tasks 11–12 use Opus instead: add `"opus"` to `MicrophoneCodec.hostTakes`, and decode it on the Mac with AudioToolbox (`kAudioFormatOpus`). Say so before building it.

---

## Phase 1: Mock

### Task 3: The Mic button and settings, for approval

- [ ] **Step 1:** Private artifact, high fidelity, dark and light, drawn from the app's own bars and colours: phone upright, phone sideways, full screen, tablet. Show off, asking permission, connecting, on, held ("Reconnecting…"), off because another phone took it, Mac not set up, permission denied.
- [ ] **Step 2:** Show the Call / Clean choice as a long-press menu and as a small chevron, with a recommendation. Aa keeps its place. A phone upright already has up to seven buttons, so show where Mic fits.
- [ ] **Step 3:** Show how "off" makes clear that a call may carry on with the Mac's own mic.
- [ ] **Step 4:** Show Palmdesk's Settings › Streaming on the Mac: off, install, installed, update, remove, and the warning about sound stopping for a moment.

**Gate:** Approved. Tasks 10, 14 and 15 build what was approved, including the exact words.

---

## Phase 2: Mac and Android

### Task 4: Merge the draft

**Files:** worktree `.worktrees/phone-microphone`, branch `feat/phone-microphone` off `fork/main`. 17 known conflicts, listed in the spec.

- [ ] **Step 1:** `git merge --no-ff origin/microphone`. Keep Palmdesk's side for `.github/FUNDING.yml`, README tips, plists' names and IDs. Take both sides for `HostStatus`, `StreamCoordinator`, `SettingsPanes`, `SessionLink`, `StreamClient`, `AudioOutput`.
- [ ] **Step 2:** Move `iOSClient/{MicrophoneCapture,MicrophoneSender,StreamClient+Microphone}.swift` into `Sources/SillClientCore/`, and fix the paths in `Tests/checks/mic-send/module.txt` and the Xcode project.
- [ ] **Step 3:** Copy the spec and this plan into `docs/superpowers/`. Run `Scripts/steps.sh new`.
- [ ] **Step 4:** `swift build -c release`, then `Tests/checks/run-all.sh` (in the background, with a log and a watchdog). Expected: every check that passes on `fork/main` passes, plus the five `mic*` checks.
- [ ] **Step 5:** Commit the merge.

### Task 5: Bring in the prototype

**Files:** as in the four commits, with `iOSClient/` paths relocated where Palmdesk moved them.

**Interfaces:** Produces: `MicrophoneSetup.InputRoute.update(_:at:) -> Bool?` and `finish(at:)`; `MicrophoneFormat.inputRequest: UUID?`; `MicrophoneState.inputRequest: UUID?`, `.defaultInput: Bool?`; `MicrophonePolicy.InputTap`; `Host.inputRequest`.

- [ ] **Step 1:** `git fetch https://github.com/sonnyyip/sill 5186685ee94c0ddb69dfe22a6956a62dddc4c825`, then `git cherry-pick -x` 6eaccc92, d5a4ea76, 0be6212b, 5186685e in that order. Authorship stays sonnyyip's.
- [ ] **Step 2:** Run `microphone mic-host mic-send mic-setup mic-plugin audio-playout device-idle fence compatibility`. Expected: all pass after each pick.

### Task 6: Rename, and a version of its own for the plug-in

**Files:** `SillMicrophone.c:34-40`, its `Info.plist`, `MicrophoneSetup.swift:20-26`, `SillMicrophoneDevice.swift` (defaults key), `Scripts/make-app.sh`. Test: `Tests/checks/mic-setup/main.swift`, `mic-plugin/main.c`.

- [ ] **Step 1: Failing tests**

```swift
check(MicrophoneSetup.microphoneUID == "dev.palmdesk.microphone")
check(MicrophoneSetup.feedUID == "dev.palmdesk.microphone.feed")
check(MicrophoneSetup.installedPath == "/Library/Audio/Plug-Ins/HAL/Palmdesk Microphone.driver")
check(MicrophoneSetup.requirement(team: "CXY2WY28N2").contains("identifier \"dev.palmdesk.microphone\""))
check(!allMicrophoneCopy.contains { $0.contains("Sill") })
```
  In `mic-plugin`: a feed client with bundle ID `dev.palmdesk.mac` may write; `me.saffer.sill.mac` may not.
- [ ] **Step 2:** Run both checks. Expected: FAIL on the old names.
- [ ] **Step 3:** Rename. In `make-app.sh`, stop setting the driver's `CFBundleVersion` from `$build_number`; it comes from `Sources/SillMicrophone/Info.plist`, starting at `1`.
- [ ] **Step 4:** Add to `mic-setup`: with `SillMicrophone.c` hashed into `Tests/checks/mic-setup/plugin.sha`, a changed source with the same `CFBundleVersion` fails and says "raise the plug-in's version".
- [ ] **Step 5:** Run both. Expected: PASS. Build twice with different app build numbers; the driver's version is `1` both times. Commit.

### Task 7: The Mac never stays on a silent mic after a crash

**Files:** `SillMicrophone.c`, `MicrophoneSetup.swift` (`InputRoute`), `SillMicrophoneDevice.swift`. Test: `mic-plugin/main.c`, `mic-setup/main.swift`.

**Interfaces:** Consumes: Task 1's verdict. Produces: `InputRoute.launched(current: String?, at: Double)`, called once at start before `update`.

- [ ] **Step 1: Failing tests.** `mic-plugin`: no allowed client → the list is `[feed]`; one → `[mic, feed]`, with one change notice each way; a second client adds no notice; removing one of two adds none.
  `mic-setup`, with previous = "desk" saved:

| At launch, and after the mic reappears | Expected |
|---|---|
| current is Palmdesk Microphone | "desk" selected, saved ID cleared |
| fell back to "builtin", then macOS reselects Palmdesk Microphone within 3 s | "desk" selected, saved ID cleared |
| current is "usb", macOS does not reselect | "usb" kept, saved ID cleared |
| "desk" is unplugged | nothing substituted, retried every 2 s, saved ID kept |

- [ ] **Step 2:** Run. Expected: FAIL (`launched` missing, mic always listed).
- [ ] **Step 3:** Port the device-list change from the spike and implement `launched`. If Task 1 found that macOS never reselects, row 3 changes: current equal to the built-in mic counts as macOS's fallback, so "desk" is selected; any other mic counts as the person's choice.
- [ ] **Step 4:** If the fallback failed in Task 1: skip the plug-in change, keep row 1, and write the limit into `docs/microphone-plan.md` and the Mac settings text.
- [ ] **Step 5:** Raise the plug-in's version to `2`. Run both checks. Expected: PASS. Commit.

### Task 8: Hold for 10 seconds, and keep the first word

**Files:** `MicrophonePolicy.swift`; create `PreRoll.swift`; `MicrophoneReceiver.swift`. Test: `Tests/checks/microphone/main.swift`, `mic-host/main.swift`.

**Interfaces — Produces:**

```swift
public struct PreRoll { public init(seconds: Double = 1.0)
    public mutating func push(_ mono: [Float], hostTime: Double)
    public mutating func drain(last seconds: Double = 0.6) -> (samples: [Float], hostTime: Double)?
    public mutating func clear() }
extension MicrophonePolicy {
    static func captures(_ d: Device, on: Bool) -> Bool        // the whole time Mic is on
    static func sends(_ d: Device, on: Bool) -> Bool           // captures, and the Mac wants it
}
public struct InputTap {
    public enum Why { case off, another, busy, macLocked, lost, notPaired }
    public enum Outcome { case keep, hold, stop(Why), failed }
    public mutating func update(_ d: Device, streaming: Bool, at now: Double) -> Outcome }
public struct Host.InputRequest { let key: String; var session: Int?; let token: UUID; var heldSince: Double? }
```
`DeviceLink.step(_:claimOwed:inputRequest:)` sends the same `inputRequest` on a new connection's first offer, without `claim`.

- [ ] **Step 1: Failing host tests**

| Event | `inputRequest` after |
|---|---|
| session left | kept, held; gone at 10.0 s, still there at 9.9 s |
| pause `background` | same |
| same key and token on a new session at 6 s | kept, no longer held |
| new session joins first, old one leaves 3 s later | kept, never held |
| pause `busy` or `unavailable` | gone at once |
| type 3 end, lock, switch off, removed from paired | gone at once |
| phone B claims | B's; A's later unclaimed renewal changes nothing, and A's state is `another` |

- [ ] **Step 2: Failing phone tests.** The same table through `InputTap.update`: `hold` until 10 s, then `stop(.lost)`; `busy` → `stop(.busy)`; another phone → `stop(.another)`; Mac locked → `stop(.macLocked)`. After any `stop`, nothing turns it on without a new tap.
- [ ] **Step 3: Failing pre-roll and limit tests.** 3 s pushed → `drain()` gives exactly 28,800 samples, the newest, with the right `hostTime`; a second `drain()` is nil. 0.6 s sent at once, then live sound in 100 ms messages with ±60 ms jitter for 10 s: `takesPackets` takes every one and counts no `mic.dropped.stale`.
- [ ] **Step 4:** Run `microphone mic-host`. Expected: FAIL.
- [ ] **Step 5:** Implement. The host's hold is `Host.grace`; add no second timer. Remove `InputButton`'s manual sharing. The kept audio is exempt from `maxUnsentSeconds`; live sound is not.
- [ ] **Step 6:** Extend the check's 3,000 random sessions with one invariant: no request outlives its session by more than 10 s. Run with `--mutants` once. Expected: PASS. Commit.

### Task 9: Play the kept audio, then catch up in the pauses

**Files:** `AudioPlayout.swift`, `MicrophoneReceiver.swift`. Test: `Tests/checks/audio-playout/main.swift`.

**Interfaces — Produces:** `AudioPlayout.startLag: Double` (seconds behind live, microphone mode only) and `mutating func heard(id: Int, quiet: Bool, now: Double) -> Output`, called after a packet is decoded and before it is scheduled. A packet is quiet below −50 dBFS RMS.

- [ ] **Step 1: Failing tests.** An epoch opens with 60 packets at once, then one each 10 ms:
  - all 60 are scheduled, end to end; `late == 0`, `jumps == 0`; `startLag` is about 0.6
  - loud packets only for 5 s: none dropped, `startLag` unchanged
  - quiet for 200 ms or more: each further quiet packet is dropped until `startLag == 0`; the first loud packet after it is always kept
  - an epoch that opens with live sound: `startLag == 0`, and every existing test gives the same result as before
  - `Mode.sound` is unchanged
- [ ] **Step 2:** Run `audio-playout`. Expected: FAIL.
- [ ] **Step 3:** Implement: in microphone mode the first message's floor is held as the baseline, and `heard` lowers it as it drops packets.
- [ ] **Step 4:** Run `audio-playout mic-host`. Expected: PASS. Commit.

### Task 10: Mac settings

**Files:** `MicrophoneSettings.swift`, `SettingsPanes.swift`, `MicrophoneSetup.swift` (`Copy`), `StreamCoordinator.swift`. Test: `mic-setup/main.swift`.

- [ ] **Step 1:** Failing tests: the approved mock's exact words for each `MicrophoneSetup.State`; the switch defaults to off; the text says once that apps set to a particular mic will keep using it.
- [ ] **Step 2:** Build the approved Settings › Streaming section: "Use phone and tablet microphones", Install, Update, Restart Sound, Remove. The warning about sound stopping comes before the password prompt.
- [ ] **Step 3:** Call `inputRoute.finish` on lock and on quit.
- [ ] **Step 4:** Run `mic-setup`, then `swift build -c release`. Compare a screenshot with the mock in both appearances. Commit.

### Task 11: Android protocol and rules

**Files:** Create `protocol/{Microphone,MicrophonePolicy,PreRoll}.kt`. Modify `protocol/Wire.kt` (`const val MICROPHONE = 48`), the window list's `microphone: Int?`, `HostSettingsState.microphone: MicrophoneState?`. Test: `MicrophoneTest.kt`, `MicrophonePolicyTest.kt`, `PreRollTest.kt`.

**Interfaces — Produces:** Kotlin twins of Task 8's names: `Device`, `captures`, `sends`, `InputTap`, `DeviceLink`, `PreRoll`; `sealed interface MicrophoneMessage { Format; Packets; End }` with `serialized(): ByteArray` and `parse(ByteArray): MicrophoneMessage?`. Packets reuse `AudioPackets`.

- [ ] **Step 1:** Have the Swift `microphone` check write `Tests/Fixtures/wire/microphone-{format,claim,pause,packets,end}.hex`. Failing Kotlin tests: each parses, and serializes back to the same bytes (JSON compared by value).
- [ ] **Step 2:** Failing tests for every row of Task 8's phone table and pre-roll cases, with the same names and numbers.
- [ ] **Step 3:** Failing tests: a window list without `microphone`, or with 0 → no kind 48 is ever sent; an unknown `state` word → treated as unavailable, no crash.
- [ ] **Step 4:** Run `./gradlew testDebugUnitTest --tests '*Microphone*' --tests '*PreRoll*'`. Expected: FAIL. Implement. Expected: PASS. Commit.

### Task 12: Android recording and encoding

**Files:** Create `audio/{EldEncoder,MicCapture,MicSender}.kt`. Modify `audio/EldConfig.kt`, `AndroidManifest.xml` (`RECORD_AUDIO`; microphone hardware not required). Test: `EldConfigTest.kt`, `MicSenderTest.kt`, instrumented `androidTest/…/EldEncoderTest.kt` (with Task 2's test setup in `build.gradle.kts`).

**Interfaces — Produces:**

```kotlin
enum class MicMode(val bitrate: Int) { CALL(64_000), CLEAN(128_000) }
interface MicEncoder { val framesPerPacket: Int; val primingFrames: Int; val cookie: ByteArray
    fun encode(mono: FloatArray): List<ByteArray>; fun release() }
class MicSender(private val encoder: (MicMode) -> MicEncoder?, private val send: (ByteArray, Double) -> Boolean) {
    fun captured(mono: FloatArray, atWallTime: Double); fun setSending(on: Boolean, mode: MicMode); fun stop() }
class MicCapture(context: Context, onBuffer: (FloatArray, Double) -> Unit, onLost: (Lost) -> Unit) {
    enum class Lost { BUSY, UNAVAILABLE }; fun start(mode: MicMode): Boolean; fun stop() }
fun EldConfig.esDescriptor(asc: ByteArray): ByteArray   // only if Task 2 found the Mac needs it
```

- [ ] **Step 1:** Failing `MicSender` tests with a fake encoder: not sending → nothing encoded and only 1 s kept; sending starts → a format with a new epoch, then 0.6 s of kept audio, then live, with `seq` unbroken; at most 40 packets in a message; stop and start → a new epoch, segment start set; `send` returning false → that message is skipped and `seq` still advances.
- [ ] **Step 2:** Failing `EldConfig` test: `audioSpecificConfig(esDescriptor(asc))` returns `asc`, using Task 2's bytes.
- [ ] **Step 3:** Implement. Call: `VOICE_COMMUNICATION` with `AcousticEchoCanceler` when available, on the headset's mic when one is connected (`setCommunicationDevice` from API 31, Bluetooth SCO before it). Clean: `UNPROCESSED` when `PROPERTY_SUPPORT_AUDIO_SOURCE_UNPROCESSED` is `"true"`, else `VOICE_RECOGNITION`, on the built-in mic via `setPreferredDevice`. Times come from `AudioRecord.getTimestamp`. `AudioRecordingConfiguration.isClientSilenced` gives `Lost.BUSY`.
- [ ] **Step 4:** Run unit tests, then the instrumented encoder test on the Android test phone. Expected: PASS. Commit.

### Task 13: The Mac's sound alongside the mic

**Files:** Modify `audio/{MacSound,SoundEngine}.kt`. Create `audio/MicRoute.kt`. Test: `MicRouteTest.kt`.

**Interfaces — Produces:** `MacSound.setMic(mode: MicMode?)` and a pure `object MicRoute { fun plays(mic: MicMode?, muted: Boolean, headphones: Boolean, audioMode: Int, ownsMode: Boolean): Boolean }`.

- [ ] **Step 1: Failing tests**

| Mic | Situation | Mac's sound plays |
|---|---|---|
| Call | Palmdesk itself set `MODE_IN_COMMUNICATION` | yes |
| Call | a real call, `MODE_IN_CALL` | no |
| off | another app's `MODE_IN_COMMUNICATION` | no, as today |
| Clean | phone speaker | no |
| Clean | headphones | yes |
| any | the person muted it | no |

- [ ] **Step 2:** Run. Expected: FAIL. Implement. In Call mode: `MODE_IN_COMMUNICATION`, playback as `USAGE_VOICE_COMMUNICATION`, loudspeaker unless a headset is connected. Turning Mic off puts the mode, usage and route back as they were, including after an error.
- [ ] **Step 3:** On the Android test phone: play sound from the Mac, turn Mic on and off five times in each mode; sound returns each time, at media volume. Record the Mac's input in Call mode with the phone on speaker; the Mac's own sound is not audible in it. Commit.

### Task 14: The Mic button on Android

**Files:** Create `client/MicController.kt`, `ui/MicButton.kt`. Modify `client/SillClient.kt`, `net/Session.kt`, `ui/{StreamScreen,FullScreenControls,ControlsHandle}.kt`. Test: `MicControllerTest.kt`.

**Interfaces — Produces:** `MicController.state: MicUi` (`Hidden, NotSetUp, Off(why), Asking, Connecting, On, Held, Denied`), `tap()`, `setMode(MicMode)`, `mode`.

- [ ] **Step 1:** Failing tests with a fake session and clock: old Mac → `Hidden`; `off` / `notReady` → `NotSetUp`; tap → `Asking` → `Connecting` → `On` only when the Mac confirms the same request with `defaultInput == true`; no confirmation in 5 s → `Off`; denied for good → `Denied`, and a tap opens the app's settings page; leaving the stream → `Off` at once; background → `Held`, back within 10 s → `On`, later → `Off`; a fresh launch is `Off`, with the last mode kept.
- [ ] **Step 2:** Implement, and build the approved mock on every stream screen: phone upright, sideways, full screen, tablet. A screen reader hears the state and the mode. The screen stays awake while Mic is on.
- [ ] **Step 3:** Run all unit tests, `./gradlew assembleDebug`, then emulator screenshots against the mock, in both themes. Commit.
- [ ] **Step 4:** Ask before installing the built Palmdesk and its plug-in on the Mac. Then try it with the Android test phone: Mic on, dictate, Mic off.

---

## Phase 3: iPhone and iPad

### Task 15: iOS to the same rules

**Files:** `Sources/SillClientCore/{StreamClient+Microphone,MicrophoneCapture,MicrophoneSender,AudioOutput}.swift`, `iOSClient/{StreamScreen,PortraitStreamScreen,FullScreen,HostSettingsPanel}.swift`, Info.plists. Test: `Tests/checks/mic-send/main.swift`.

**Interfaces — Consumes:** Task 8's `PreRoll`, `InputTap`, `captures`, `sends`. Produces: `enum MicrophoneMode: String { case call, clean }` with `bitrate`.

- [ ] **Step 1:** Failing `mic-send` tests: the same sender cases as Task 12 step 1, and 128,000 in Clean's format.
- [ ] **Step 2:** Implement: record the whole time Mic is on; hold and renew; Clean without voice processing, `.measurement` mode, built-in mic, Mac's sound muted on the speaker only. Remove the Share Microphone switch and `MicrophoneSwitch`'s stored setting.
- [ ] **Step 3:** The approved button on every stream screen, marked beta.
- [ ] **Step 4:** Run `mic-send microphone device-idle compatibility`; build for iPhone and iPad simulators; with the test tone, confirm the Mac receives it, that a 5 s background is held, and that a 12 s one ends it. Commit.

---

## Phase 4: Proof of use

### Task 16: Acceptance on the Android test phone, then the PR

- [ ] **Step 1:** Run the spec's acceptance list 1–8. Write each as PASS or FAIL, with a number where there is one: delay in ms, seconds to restore, seconds to recover. Listen to recordings with the `earshot` skill before judging them. Item 2 needs a second person or device.
- [ ] **Step 2:** Also check: a Bluetooth headset in Call and in Clean; a real incoming call; Mic on for 30 minutes with no drift or growing delay.
- [ ] **Step 3:** Full `Tests/checks/run-all.sh`, Android unit tests, release builds. All green.
- [ ] **Step 4:** Cross-review by the other executor, then `/code-review`. Fix what they find and rerun what it touches.
- [ ] **Step 5:** One PR to jeremiahAI/palmdesk. It credits upstream's draft and sonnyyip, lists the PASS lines, and says plainly that iPhone echo removal, sound quality and Bluetooth are untested on a real iPhone. Merging and releasing wait for a yes.
- [ ] **Step 6:** Remove both worktrees and the spike branch.

## Phase 5: iPhone, after release

Not part of this build. Once Palmdesk is on TestFlight, the acceptance list is run on an iPhone. When it passes, the beta label goes in a small follow-up PR.
