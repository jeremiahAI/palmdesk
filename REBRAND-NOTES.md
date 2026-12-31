# Palmdesk rebrand notes

## Application identities

| Previous identifier | Palmdesk identifier | Where it is used |
|---|---|---|
| `me.saffer.sill.mac` | `dev.palmdesk.mac` | Mac host and viewer app bundle, TCC identity, defaults domain, cache path, download quarantine agent, and packaging checks |
| `9B2KKVM937.me.saffer.sill.mac` | `<profile team ID>.dev.palmdesk.mac` | Mac application identifier and keychain access group from the release provisioning profile |
| `me.saffer.sill.viewer.dev` | `dev.palmdesk.viewer.dev` | Standalone Mac viewer packaging |
| `me.saffer.sill` | `dev.palmdesk` | iOS app bundle and default signing, export, archive and simulator tools |
| `me.saffer.sill.pair` | `dev.palmdesk.pair` | iOS URL type registration name. The scheme remains `sill`. |
| `me.saffer.sill.android` | `dev.palmdesk.android` | Android application ID |
| `me.saffer.sill.device-key`, `me.saffer.sill.device-key.se` | `dev.palmdesk.device-key`, `dev.palmdesk.device-key.se` | Apple viewer identity keychain tags |
| `me.saffer.sill.remote`, `me.saffer.sill.remote.host-key` | `dev.palmdesk.remote`, `dev.palmdesk.remote.host-key` | Mac recognition key service and remote identity tag, including the local viewer’s host lookup |
| `me.saffer.sill.update`, `me.saffer.sill.update-signing` | `dev.palmdesk.update`, `dev.palmdesk.update-signing` | Update settings and the local release signing tool’s keychain service |
| `me.saffer.sill.clipboard` | `dev.palmdesk.clipboard` | Local Apple pasteboard origin and Android clipboard extras marker. Neither is part of a clipboard message sent to a peer. |

| `me.saffer.sill.macmenu[.<id>]` | `dev.palmdesk.macmenu[.<id>]` | Local iOS menu identifiers |
| `sill.hostMenus`, `sill.dynamic.<id>` | `dev.palmdesk.hostMenus`, `dev.palmdesk.dynamic.<id>` | Local Mac menu identifiers |
| `SillViewer.headless` | `dev.palmdesk.viewer.headless` | Mac debug viewer defaults suite |
| `me.saffer.sill.installed-apps`, `me.saffer.sill.speakers[.<UUID>]` | Same suffixes under `dev.palmdesk` | App catalog queue and local audio device identifiers |
| `sill.<label>` | `dev.palmdesk.<label>` | Swift dispatch queues in Apple apps and libraries |
| `me.saffer.sill.dmg`, `me.saffer.sill.update-signer` | `dev.palmdesk.dmg`, `dev.palmdesk.update-signer` | Signing identifiers for the disk image and offline update signing tool |
| `me.saffer.sill.privacyprobe`, `me.saffer.sill.restoreprobe`, `me.saffer.sill.probe.<UUID>` | Same suffixes under `dev.palmdesk` | Local privacy, restore and audio probes |
| `me.saffer.sill.test.*` | `dev.palmdesk.test.*` | Local lock notifications and pasteboards. See the separate protocol fixture exception below. |
| `me.saffer.sill.test`, `test-host`, `test-other`, `check`, `other`, `app`, `mac.helper`, `mac2` under that namespace | Same suffixes under `dev.palmdesk` | Code-signing and test-host check cases, including mixed-case versions |
| `Sill.NoAnswer`, `Sill.macProtectedDataUnavailable` | `Palmdesk.NoAnswer`, `Palmdesk.macProtectedDataUnavailable` | Local NSError domains |

The Mac app is downloaded in `Palmstation.dmg` and installs as `Palmstation.app`, with
executable `Palmdesk`. The update zip, `Palmdesk.zip`, still holds `Palmdesk.app`: the
updater in every installed copy accepts only that name. Nightly builds are
`Palmdesk-nightly-*`.
Mac support and watchdog state, logs (`~/Library/Logs/Palmdesk/Palmdesk.log`),
downloads, recordings, previews, and the temporary outbox use Palmdesk names.
The iOS target and its generated `Sill.app` path still serve the internal Xcode
build and release tools. Bundle display and metadata names are Palmdesk.

For both Apple viewers, the following preference namespaces changed from
`Sill.<key>` to `Palmdesk.<key>` in `Sources/SillClientCore` and `iOSClient`.

`arrowKeys`, `askBeforeReceiving`, `autoKeyboard`, `clipboardExpiry`,
`clipboardHandled`, `clipboardImages`, `connectionStyle`, `controlsHandle`,
`controlsHandleSpot`, `directWirelessMacs`, `followPointer`,
`fullScreenHints`, `hideThumbnailsWhileTyping`, `holdThenDrag`,
`holdToLockModifiers`, `keyboardHints`, `largerPicture`, `macGroups`,
`macKeyCommands`, `pasteRightAway`, `pencilBrushOutline`,
`pencilIgnoreFingers`, `pencilPressure`, `pencilSmoothing`, `photosAutoSave`,
`pictureInPicture`, `pinchZoomsMac`, `recordSound`, `reverseScroll`,
`rotateOnMac`, `savedMacs`, `settingsScreenCap`, `shakeToShowControls`,
`shareClipboard`, `soundMuted`, `soundMuted.`, `thumbnailHold`, `touchMode`,
`tourSeen`, `tourSkipped`, `tourVersion`, `trackpadGestures`,
`viewerTrackpadGestures`, `windowOrder.`.

The Android Gradle root project changed from `SillAndroid` to
`PalmdeskAndroid`, Logcat tag and clipboard label from `Sill` to `Palmdesk`,
and APK release names from `sill-android-*` to `palmdesk-android-*`. Android
preferences and AndroidKeyStore live under the new application ID.

For Windows, `SillWindows` became `PalmdeskWindows` in the application
manifest, Program Files and Local AppData paths, login registry value, firewall
rule, and namespace for host/viewer mutexes. `SillWindowsService` and
`SillWindowsSecure-*` became `PalmdeskWindowsService` and
`PalmdeskWindowsSecure-*` for the service and its local named pipes. The
legacy viewer directory was renamed from `SillViewer` to `PalmdeskViewer`
so Palmdesk cannot read an existing Sill viewer’s identity through migration.
The Start menu shortcut changed from `Sill.lnk` to `Palmdesk.lnk`. The exe
version resource identifies Palmdesk and uses version `0.1.0` from
`Cargo.toml`. This repo has no explicit Windows AppUserModelID setting or MSI
definition.

Windows local class, message and property names changed their `Sill` prefix
to `Palmdesk`: `Clipboard`, `ClipboardOrigin`, `Connect`, `DeferredSizeTest`,
`Flyout`, `MissingControlClass`, `OpenSettings`, `Pairing`, `Picker`,
`PickerScrim`, `SessionLock`, `Settings`, `SkipDoubleUp`, `StreamSettings`,
`Surface`, `SurfaceLifetimeTest`, `ToolbarPressed`, `Tray`, `Viewer`,
`ViewerDialog`, and the deliberate missing-class test. The interactive
harness task identifiers `SillViewerInput` and `SillViewerGui` became
`PalmdeskViewerInput` and `PalmdeskViewerGui`. Downloads and recordings
directories use Palmdesk.

## Deliberately retained identifiers and strings

- Bonjour `_sill._tcp` and its debug service, TXT keys, TLS names and ALPN
  identifiers (including `sill`, `sill/1` and `sill-pair/1`), `sill://pair`,
  signing and HKDF context strings, and all peer message kinds and payload keys
  retain their wire values. Protocol fixture files retain their original bytes.
- `me.saffer.sill.test.<name>` is the synthetic app ID sent by the virtual
  desktop protocol harness. `VirtualDesktopApps`, the harness launch guard,
  test commands and the virtual-desktop check keep that value.
- `me.saffer.sill.android` in Kotlin package declarations, imports, source
  paths, tests and Gradle `namespace` is the code namespace. The application
  ID isolates the install independently.
- `me.saffer.sill.mac`, `9B2KKVM937.me.saffer.sill.mac`, and `9B2KKVM937`
  in the dormant Mac release trust policy and its tests are upstream trust
  pins. The packaged app uses the Palmdesk identity. The offline signing
  helper still needs a Palmdesk trust configuration before it can sign an
  installable update.
- Swift modules, executable target names and files (including `SillHost`,
  `SillViewer`, `SillClientCore`, and `SillMenuBar`), Kotlin classes/themes,
  Rust crates and CLI executable names, debug switches (`SILL_*`, `-Sill…`),
  local build metadata fields (`SillCommit`, `SillChannel`), and private
  storage implementation symbols remain available for upstream merges.
- Update-signing format headers `Sill update 1`, `Sill stop 1`, `Sill nightly 1`
  and `Sill Windows update 1`, and the deterministic Mac test key seed, retain
  their bytes. The Windows updater bundle changed from `Sill-Windows.zip` to
  `Palmdesk-Windows.zip`, along with its matching manifest and signing-tool inputs.
  The exe retains its Cargo filename and uses a branded version resource.
- References to Sill as the upstream project, its author, and compatible apps
  remain, including existing test data, historical documentation, changelogs,
  license notices, the site, and asset filenames. Icon image bytes were left
  intact for the separate icon work.

## Updaters and open items

- **Mac** uses `UpdatePolicy.palmdeskUpdateChecksEnabled = false` to block
  manual, scheduled and nightly checks, cached offers and installs. Settings
  links to [Palmdesk releases](https://github.com/jeremiahAI/palmdesk/releases).
  The feed points to the fork. Both update key lists are empty, and the pinned
  signing policy pins Palmdesk’s Developer ID team `CXY2WY28N2`.
- **Windows** reads the fork’s GitHub releases and selects the highest stable
  `windows-v*` version on the first page that contains one, searching up to
  five pages of 30 releases. Feed, initial download and release-page URLs
  are restricted to the fork. GitHub’s release CDN
  redirects and signed manifest verification remain in use. The compiled
  production release key list is currently empty, so a production install
  needs a Palmdesk release key before accepting signed downloads.
- **iOS and Android** use the fork’s releases for viewer update links or
  downloads. iOS release signing uses the Palmdesk provisioning team set in
  `PALMDESK_TEAM_ID`. Palmdesk uses new installation identities and requires pairing again.
  The shared `sill://` scheme lets both clients scan existing pairing codes.
  The operating system chooses which client opens a tapped pairing link when
  both are installed.
- GUI installation, signed release packaging, live pairing with Sill, and the
  Windows build require separate verification. The artwork is a separate
  release dependency.

