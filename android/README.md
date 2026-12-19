# Palmdesk for Android

Stream a Mac window or desktop to your Android phone, tablet or foldable. Palmdesk for Android works with Sill.

Palmdesk is an unofficial project built on Sill's open protocol. It is not made, endorsed or reviewed by Sill's author.

## Install

Download the APK from [Palmdesk releases](https://github.com/jeremiahAI/palmdesk/releases). Android releases use `android-v*` tags.

## Requirements

- A Mac running [Palmdesk for Mac](https://github.com/jeremiahAI/palmdesk/releases) or Sill for Mac 0.4.0 or later; 0.6.1 for everything below: copy and paste both
  ways, the Mac's sound (Send Audio, a beta), a locked Mac's cover, and key repeat.
- Android 10 or later. The device's HEVC decoder sets the largest picture it can show: many phones
  stop below a Retina capture, and the app then asks the Mac for Standard resolution by itself.
- Both on the same Wi-Fi, or your own VPN such as Tailscale with the host app's **Remote Access**
  on.

## Using it

1. Open Palmdesk or Sill on the Mac and Palmdesk on your Android device.
2. **At home:** the Mac is listed under **On this network**. Tap it, and the Mac shows a 12-digit
   code: scan it or type it. From then on the Mac's row reads **Wi-Fi** and a tap connects.
3. **Away, over Tailscale:** turn on Remote Access in the host app’s settings, choose
   **Pair iPhone or iPad…** in its menu, and in the app tap **Add a Mac** and scan the code or type
   the address and code. See [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md) for the details.

As in Sill for iPhone and iPad 0.6.1: copy and paste between the Mac and the device, the Mac's
sound, pinch to zoom, Larger Picture on phones, Reverse Scrolling, a hardware keyboard, mouse and
touchpad that work as soon as the picture shows, typing in Chinese, Japanese and Korean, your Macs
as tiles in groups, and a foldable's laptop pose with the keys above the keyboard.

Beyond the iPhone and iPad app: the keyboard comes up by itself when you click a text field on the
Mac, and goes away when you click elsewhere (Settings › **Show Keyboard in Text Fields**). It needs
a Palmdesk or Sill host that sends text focus.

Compared with the iPhone and iPad app there is no USB-cable pairing, no Direct Wireless Connection
and no first-run tour; `docs/DEVELOPMENT.md` lists the rest, and maps each Kotlin file to its Swift
counterpart.

## Building

A JDK 17 or later and the Android SDK with platform 37:

```
./gradlew assembleDebug           # app/build/outputs/apk/debug/app-debug.apk
./gradlew testDebugUnitTest
adb install -r app/build/outputs/apk/debug/app-debug.apk
```

`./gradlew assembleRelease` signs with the debug key unless `PALMDESK_ANDROID_RELEASE_KEYSTORE_FILE`,
`PALMDESK_ANDROID_RELEASE_KEYSTORE_PASSWORD`, `PALMDESK_ANDROID_RELEASE_KEY_ALIAS` and `PALMDESK_ANDROID_RELEASE_KEY_PASSWORD` are set, which is what the
[release workflow](../.github/workflows/android-release.yml) does from the repository's secrets. Pushing a tag
`android-vX.Y.Z` that matches `versionName` in `app/build.gradle.kts` publishes a release.

## Credits and license

- **Omar Marei** ([@omarei-omoto](https://github.com/omarei-omoto)) wrote the Android client.
  The code here is their work, from [Saffsanity/sill#89](https://github.com/Saffsanity/sill/pull/89).
- **Noah Saffer** ([@Saffsanity](https://github.com/Saffsanity)) made Sill, the protocol and
  Sill for Mac: [getsill.app](https://getsill.app).
Licensed under the [Apache License 2.0](LICENSE), as Sill is. See [NOTICE](NOTICE).
