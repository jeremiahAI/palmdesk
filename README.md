# Palmstation

Palmstation is an unofficial remote desktop for small screens that connects to Mac and Windows hosts from iPhone, iPad, Android, Mac and Windows viewers. It also works with Sill.

Palmstation is an unofficial project built on Sill's open protocol. It is not made, endorsed or reviewed by Sill's author.

> **This repository** holds every platform in one place:
>
> | Folder | What it is |
> |---|---|
> | the root (`Sources/`, `iOSClient/`, `Package.swift`) | The Mac host and viewer, and the iOS app |
> | [`android/`](android/) | The Android client (formerly jeremiahAI/sill-android) |
> | [`windows/`](windows/) | The Windows host and viewer (formerly jeremiahAI/sill-windows) |
>
> Android and Windows came in with `git subtree`, so their full history is kept. Android releases are tagged `android-v*`.

[Palmstation downloads](https://github.com/jeremiahAI/palmdesk/releases) · [Support](https://github.com/jeremiahAI/palmdesk/issues)

View a window or the whole desktop on a phone, tablet, Mac or Windows PC.
Pair directly over your local network or use Remote Access with your own VPN.
Mac and iOS also support wired and direct wireless connections.

## Requirements

- A host computer: a Mac with Apple silicon or an Intel processor, on macOS 14 or later, or a PC running Windows 10 or 11.
- A client: an iPhone or iPad with iOS 17 or iPadOS 17 or later, an Android device (Android 10 or later), a Mac, or a Windows PC.
- On your Mac, Palmstation asks for Screen Recording, to show your windows, and
  Accessibility, to click, scroll and type for you and to move and size the
  window it shows. On macOS 15 or later, also allow Local Network. macOS may
  also ask once about removable volumes, so the Apps list can show the apps on
  your Mac's other disks, and Silence this Mac's speakers too asks for System
  Audio Recording. On your
  iPhone or iPad, Palmstation asks for Local Network, to find your computer, and for the
  camera when you scan your computer's pairing code (you can type the code
  instead). A phone or tablet asks for its microphone the first time you tap Mic.
- Your computer and your device on the same network. Mac and iOS can also connect over USB or
  with Direct Wireless Connection. Away from home, your own VPN,
  such as Tailscale, with Remote Access on.

## How it works

- **Palmstation for Mac** lives in the menu bar. When your device picks a window, or
  the whole desktop, Palmstation captures it with ScreenCaptureKit and encodes it as
  HEVC with VideoToolbox, on the hardware video encoder in your Mac (or, while
  that is busy, in software). It captures nothing while no device is connected.
- **The picture** goes over an encrypted connection (TLS 1.3) straight to the
  Palmstation client, which decodes and shows it. When the
  encoder or the link falls behind, Palmstation drops frames rather than queue them,
  so the picture stays current.
- **Your input** goes back the same way: taps and clicks, scrolls with
  momentum, the on-screen trackpad, keys and typed text, and Apple Pencil as
  the pointer. Palmstation for Mac turns it into mouse and keyboard events, which
  needs Accessibility. A keyboard attached to your device types on your Mac as
  soon as the picture shows, Esc included, and a trackpad or a mouse scrolls
  the window under its pointer. Chinese, Japanese, Korean and other languages
  whose input methods compose text are typed with the keyboards you set up on
  your device: you compose and choose there, and what you choose is typed on
  your Mac. Dictation types on your Mac too. Reverse Scrolling, in Settings,
  turns a finger's scroll and the on-screen trackpad's the other way.
  A finger held a moment on the picture and then moved drags what's under it,
  a window, a slider or a selection, and one lifted without moving right-clicks;
  with Hold, Then Drag off, in Settings, a hold right-clicks at once.
  Three fingers swipe and pinch as on a Mac's trackpad: Mission Control, App
  Exposé, the Spaces, Apps and Show Desktop, through the keyboard shortcuts
  your Mac has for them.
  Pinch the picture to zoom it, up to 5×, around the point between your
  fingers; two fingers move a zoomed picture, and a pinch all the way out
  shows the whole picture again. Touch Mode, in Settings, makes the
  whole picture your Mac's trackpad instead: drag to move the pointer, tap to
  click, tap with two fingers to right-click, and drag two fingers to scroll;
  Apple Pencil still clicks where it touches. Pinch, in Settings, can send a
  pinch to the app under your fingers on your Mac instead of zooming the
  picture. On iPad, with Pencil Pressure and Tilt on, Apple Pencil reaches your
  Mac as a tablet pen, with its pressure and tilt, for drawing apps that read
  them. Hold to Lock Modifiers keeps ctrl, opt, cmd or shift on after you hold
  it a second, and on iPhone, Arrow Keys adds the arrows to the key row. Each
  is off unless you turn it on, and the pinch and the Pencil's pressure need
  Palmstation for Mac 0.7.0 or later.
- **On iPhone**, held upright, the picture is on top with buttons, keys and a
  trackpad below. Larger Picture, in Settings, gives a window's
  picture the room of the window thumbnails, down to where the keyboard comes
  up; the Desktop keeps the usual layout. With the virtual display (on unless
  you turn it off in Palmstation for Mac), your Mac makes a window fill the taller
  picture; with it off, once you set the window's text size with Aa.
  With Follow the Pointer on, in Settings, moving the pointer with
  the trackpad near an edge of a zoomed picture moves the picture to keep it in
  view, and zooming in slows the trackpad’s pointer movement in proportion, for
  finer control.
- **Your phone or tablet as your Mac's microphone.** Tap Mic on the stream
  screen and every app on your Mac that uses the default microphone hears your
  device: calls, dictation, recordings. Tap it again and your Mac goes back to
  the microphone it had. Hold Mic to choose Call, which removes echo, or Clean,
  for recording. If the connection drops, or you leave the app, your Mac waits
  10 seconds for you and then goes back by itself. Set it up once, in Palmstation
  for Mac › Settings › Streaming, which installs Palmdesk Microphone and asks
  for an administrator's password. It works with paired devices only. On iPhone
  and iPad it is in beta. Windows hosts don't take a microphone yet.
- **The clipboard** goes both ways while Share Clipboard is on, in both apps:
  text you copy on your Mac is ready to paste on your device, and Paste in
  Palmstation pastes what you copied on your device where your Mac's cursor is (with
  Paste on … Right Away off, it only goes to your Mac's clipboard, where you
  press ⌘V). Images go too once you turn on Include Images under it on your
  device (Include images in Palmstation for Mac is on unless you turn it off). Palmstation
  never reads your device's clipboard by itself.
- **Sound from your Mac** is a beta, on by default; Send Audio (Beta) in the
  Palmstation menu or Palmstation's Settings on your Mac, or in Settings in Palmstation on
  your iPhone or iPad, turns it off and on. Palmstation for Mac captures the sound of
  the window's app, or of every app for the Desktop, and every connected device
  plays it a moment behind the picture, never ahead of it. Your Mac keeps
  playing it too, and Mute in a device's Settings silences it on that
  device alone.
- **On iPhone Duo**, Palmstation follows the hinge: open it flat and your Mac fills
  the inner display; half open, the picture is above the fold with a trackpad
  and keys below; closed, Palmstation runs on the cover display. Nothing you touch
  sits on the fold.
- **The Desktop** on a Mac with more than one screen: tap Desktop while it
  shows to step to the next screen, starting from your main one. The button
  shows which screen is up.
- **The Virtual Desktop** gives your device a desktop of its own, after your
  Mac's screens: turn on Add a desktop for your devices in Palmstation's Settings ›
  Displays on your Mac (off unless you turn it on), or Virtual Desktop in
  Settings on a device you paired, then tap Desktop to step to it. It takes
  your device's size and refresh rate, follows it as it turns, and goes 5
  seconds after no device shows it. An app you open from Apps while you're
  there opens on it, unless you turn off Open apps on the Virtual Desktop.
  A Mac with no working screen, such as a MacBook with its lid closed or a Mac
  mini with no monitor, gets a display of Palmstation's own when a device shows the
  Desktop, so even its login screen streams (Make a display when this Mac has
  no screen, in the same place, is on unless you turn it off).
- **Recording**: Start Recording, in Settings on your device, saves the
  picture your Mac sends as a video in Files › On My iPad (On My iPhone) ›
  Palmstation › Palmdesk Recordings, with its sound while Send Audio and Record Sound are
  on. Palmstation for Mac shows in its menu that a device is recording.
- **Files and photos** go from your device to your Mac: Send Files and Send
  Photos in Settings, or Palmstation in another app's share sheet. They land in
  Downloads, or a folder you choose, marked as downloaded so macOS
  checks them before they open, never while your Mac is locked. Share files
  with devices, in Palmstation's Settings › General on your Mac, is on unless you
  turn it off. Both apps need 0.7.0 or later.
- **Your Mac, kept private**: in Palmstation's Settings › Devices on your Mac, Darken
  this Mac's screen keeps every display black while a device uses it, and a
  key or click there locks it; Lock this Mac when the last device leaves locks
  it 30 seconds after your last device disconnects. Both are off unless you
  turn them on.
- **The menus** of the app you use reach your device too: in the iPad's own
  menu bar on iPadOS 26 or later, and behind the Menus button in Palmstation's bar.
  Palmstation for Mac reads each menu from the app as you open it and chooses the
  item you pick, through Accessibility. When someone moves the mouse at your
  Mac, your device shows the pointer where it is.
- **The connect screen** on iPhone and iPad shows each computer as a tile, a paired computer
  with its screen as your last session with it ended. The picture stays on
  your device until you remove it or forget the computer. The button beside
  "Connect to a computer" lists them instead, and Palmstation remembers which you chose.
- **A short tour** shows Palmstation's controls the first time your device shows a
  computer's picture, one part of the screen at a time; after an update, What's New
  shows once what it adds and where to turn it on. Take the Tour and What's New,
  at the end of Settings, show them again.
- **Nearby**, your device finds your computer on your local network.
  Over a USB cable, your Mac shows as Wired and the connection uses the cable.
  With no shared network, Direct Wireless Connection (off by default) connects
  over peer-to-peer Wi-Fi, the way AirDrop does.
- **Pairing**: you pair each device with your computer once. Open Pair a Device… in Palmstation
  on the computer, then scan its code or type its 12 digits. Between Mac and iOS, over
  a USB cable the device pairs by itself. From then on each end knows the
  other's key, and every connection, nearby or away, is pinned to those keys.
  In Palmstation's Settings on your Mac, Devices lists the devices you paired, and
  you can remove any of them there. If you use your Mac through Screen Sharing
  or another remote desktop app, as you would a Mac without a display, Palmstation's
  pairing window doesn't show there until you turn on Show the pairing window
  to screen sharing in the same place. It is off by default: while it is on,
  anyone who can see your Mac's screen remotely can read the code.
- **Away from home**, Remote Access (off by default) lets the devices you
  paired reach your computer through your own VPN or a port you forward on your
  router; a device learns how the next time it connects at home with Remote
  Access on. A device away from home gets a quality of its own, Low at Standard
  resolution until you pick another there or in Palmstation's settings, so a slow
  connection never starts at your home quality; your home quality comes back
  as soon as a device at home connects. A device that reaches your computer through
  a relay or tunnel running on the computer itself, such as a userspace Tailscale
  node or an SSH tunnel, counts as away too. When your device comes home and your
  network lists your computer, the session moves to your network by itself.
- **When the link can't keep up**, Palmstation for Mac notices that it is holding
  frames back and tells your device, which says so over the picture and, in
  its Settings, offers a quality the link can carry.
- **Text size**: Aa on your device resizes the window you stream, through
  Accessibility, so its text shows at the size you pick, and keeps it at that
  size while it streams, on the virtual display or, with that off, on your
  Mac's screen. The window goes back to its own size and place when Palmstation stops
  showing it: you pick another window or the Desktop, your last device
  disconnects, or you quit Palmstation. With the virtual display off, a window you
  moved on your Mac meanwhile keeps its new place, and Aa starts at Off, which
  leaves the window as it is: slide Aa back to Off and a window Palmstation resized
  goes back at once. Aa sizes a window, so it's dimmed while the Desktop shows.
- **The virtual display**, on unless you turn it off in the Palmstation menu or in
  Palmstation's Settings on your Mac, or in Settings in Palmstation on your iPhone
  or iPad, moves the window you stream onto a display of
  its own on your Mac, sized for your device, so it keeps updating when other
  windows cover it. The window leaves your Mac's screen while it streams and
  comes back where it was. The display uses a private macOS API, which is one
  reason Palmstation for Mac is distributed through GitHub releases; if
  a macOS update breaks it, Palmstation streams the window where it is.

Good to know: Palmstation shows one window, or the whole desktop, at a time, and it
plays your computer's sound on your device as a beta, on by default. While the
virtual display is on, the window your device shows isn't on your Mac's screen
until you stop. The clipboard carries text up to 256 KB and, with Include Images on, images up to
8 MB, 2 MB away from home (a bigger one is made smaller to fit), and only between apps that both
have it. Your computer needs to be awake, with Palmstation
open. Palmstation may not be able to wake it. After a restart Palmstation opens only once
someone logs in, with Launch at Login on.
Only the devices you paired can connect, unless you turn off Require
pairing in Settings › Devices; then any device on your network can, still
encrypted. Palmstation works with Sill hosts and viewers that support encrypted pairing.
Pair each device again when switching from Sill to Palmstation.

## Building from source

You need a Mac with Xcode (Palmstation is built with Xcode 27; the iPhone and iPad
app needs Xcode 27.1 or later, for the iPhone Duo's hinge and fold), selected
as the active developer directory, with its license accepted.

Palmstation for Mac, from the repository's folder:

```
Scripts/make-app.sh --install --open
```

This builds the app with SwiftPM, signs it with your Apple Development
identity if one is configured, then installs it as `/Applications/Palmstation.app` and
opens it.
Without `--install` it builds `.build/Palmdesk.app`. Grant Palmstation its own Screen
Recording and Accessibility permissions.

For work on the host itself, `swift run -c release SillHost` runs the same
host on the command line, with one difference: unless you add `--pairing`, its
home door is plain and open, with no pairing and no encryption, and any device
on your network can connect to it, so run it only while developing. Palmstation on iPhone and iPad requires pairing in release builds. A
Debug build can connect to the plain port ([docs/DEVELOPMENT.md](docs/DEVELOPMENT.md),
Pairing at home). With `--synthetic` it streams a test pattern with no Screen
Recording needed.

The iPhone and iPad app:

1. Open `iOSClient/Sill.xcodeproj`.
2. In the Sill target's Signing & Capabilities, pick your team, and change the
   bundle identifier `dev.palmdesk` to one of your own.
3. Run it on an iPhone or iPad on the same network as your Mac, and tap your
   Mac. The first time, a Palmstation for Mac built from this repository asks you to
   pair: scan the code it shows, or connect the device with a USB cable.

[docs/DEVELOPMENT.md](docs/DEVELOPMENT.md) has the rest: every command-line
flag, the test tools and the simulator harness, permissions and how to reset
them, Remote Access, troubleshooting and releases.

## Contributing

Issues are welcome: bug reports, questions and ideas. For a pull request, keep
to the conventions and decisions in [CLAUDE.md](CLAUDE.md): Swift and Apple
frameworks only, no third-party dependencies, nothing that needs a server, and
latency before picture quality. Open an issue before starting anything large.
Before a pull request, `Tests/checks/run-all.sh` runs the same pure checks as
CI, in about five minutes and with no device.
Contributions are accepted under the project's license. Please report security
issues privately as described in [SECURITY.md](SECURITY.md).

## Credits

Palmstation is based on [Sill](https://github.com/Saffsanity/sill) by Noah Saffer,
copyright 2026, licensed under the [Apache License 2.0](LICENSE). The [Android
client](android/) credits Omar Marei and the [Windows port](windows/) credits
its upstream dependencies.

## License

Palmstation is distributed under the [Apache License 2.0](LICENSE). See [NOTICE](NOTICE).
