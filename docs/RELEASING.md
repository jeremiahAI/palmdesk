# Releasing Palmdesk

Owner checklist for `jeremiahAI/palmdesk`, Apple team **Corvant Technology Solutions Limited (CXY2WY28N2)**.

## Apple setup

- In Apple Developer → Certificates, Identifiers & Profiles, choose team CXY2WY28N2. Register explicit App IDs for `dev.palmdesk.mac` (Mac, Developer ID provisioning with the application identifier, team identifier and keychain access group `CXY2WY28N2.dev.palmdesk.mac` from `Packaging/SillRelease.entitlements`) and `dev.palmdesk` (iOS, automatic signing; the project has no custom signing entitlements). Enable the corresponding capabilities when configuring those identifiers.
- Other project identifiers are `dev.palmdesk.viewer.dev`, `dev.palmdesk.privacyprobe`, `dev.palmdesk.restoreprobe` and `dev.palmdesk.update-signer`. They are local development tools or the local ad hoc signer. Register them separately if team provisioning is needed, with the capabilities of their own targets. `dev.palmdesk.pair` is a URL type name.
- In App Store Connect, create the iOS app Palmdesk with bundle ID `dev.palmdesk`. Under Users and Access → Integrations, create a team API key authorized for TestFlight upload and cloud-managed distribution signing, and an API key authorized for notarization. Save the downloaded `.p8` files, key IDs and issuer IDs securely. Set up TestFlight internal tester groups; optionally set up an external beta group.
- Export the existing **Developer ID Application** certificate with its private key from Keychain Access as a password-protected `.p12`. In Certificates, Identifiers & Profiles, create/download a Developer ID provisioning profile for `dev.palmdesk.mac` using that certificate. Use `Packaging/embedded.provisionprofile` for local releases. Xcode obtains the iOS App Store profile automatically.
- Ensure GitHub Actions has access to the hosted `xcode-27` arm64 image. The Swift package requires Swift 5.9+, the Xcode project uses object version 60, and Icon Composer assets require Xcode 26+. The iOS source uses `onHingeChange`, `DeviceHingeContext` and `reservedRegions`, requiring Xcode 27.1. The existing select-xcode action selects Xcode 27 for Mac and 27.1 for iOS. GitHub lists this [hosted runner](https://blog.github.com/changelog/2026-10-15-xcode-27-runner-image-generally-available/) and its [installed toolchains](https://github.com/actions/runner-images/blob/main/images/macos/xcode-27-arm64-Readme.md). If the repository does not schedule that label, resolve runner access before cutting an Apple release.

## Update keys

Run on the owner's Mac with a private directory outside the checkout (preferably on an encrypted volume).

```bash
Scripts/new-update-keys.sh /path/to/private/palmdesk-keys
Scripts/new-update-keys.sh --windows /path/to/private/palmdesk-keys
```

The script creates Ed25519 private/public pairs, with mode 600, and prints the exact Swift and Rust public-key definitions. Paste the public values into `Sources/SillMenuBar/UpdateManifest.swift` (`releaseKeys`, `nightlyKeys`) and `windows/src/update/manifest.rs` (`RELEASE_KEYS`). Once the Mac trust keys are populated and ready, set `palmdeskUpdateChecksEnabled = true` in `Sources/SillMenuBar/UpdatePolicy.swift` and verify signed updates. Include these changes in the release tags.

Keep `release.key` offline for `Scripts/sign-update.sh --key-file`. The Mac release and nightly seed files contain base64 text. Windows `windows-update.key` is a raw 32-byte seed, so base64-encode it for its CI secret. The `.pub` files contain only public keys.

## GitHub Actions settings

Anyone who can push a release tag or run a workflow on another branch could otherwise reach the signing keys, so set these up before adding any secret:

- **Tag ruleset:** Settings › Rules › Rulesets, a tag ruleset on `v*`, `windows-v*` and `android-v*` that blocks creation, update and deletion for everyone but you (repository admin bypass).
- **Environments:** each with **Required reviewers** set to you and **Deployment branches and tags** set to "Selected", so a job waits for your approval and runs only from the named refs.
  - `release`: tags `v*`.
  - `windows-release`: tags `windows-v*`.
  - `android-release`: tags `android-v*`.
  - `nightly`: branch `main` only, with `main` protected (no direct pushes from others). No reviewer, so nights run unattended; that is why only `main` may use it.
- **Secrets:** every signing secret lives in its environment, none at repository level, so a workflow on another branch can't read them.

| Secret | Scope | Contents |
| --- | --- | --- |
| `PALMDESK_DEVELOPER_ID_P12` | release, nightly | Base64 of Developer ID Application certificate and private key `.p12` |
| `PALMDESK_DEVELOPER_ID_P12_PASSWORD` | release, nightly | P12 export password |
| `PALMDESK_NOTARY_KEY_ID` | release, nightly | Notarization API key ID |
| `PALMDESK_NOTARY_ISSUER_ID` | release, nightly | Notarization API issuer UUID |
| `PALMDESK_NOTARY_KEY_P8` | release, nightly | Base64 of notarization `.p8` |
| `PALMDESK_PROVISION_PROFILE` | release, nightly | Base64 of Developer ID provisioning profile |
| `PALMDESK_TESTFLIGHT_KEY_ID` | nightly | TestFlight API key ID |
| `PALMDESK_TESTFLIGHT_ISSUER_ID` | nightly | TestFlight API issuer UUID |
| `PALMDESK_TESTFLIGHT_KEY_P8` | nightly | Base64 of TestFlight `.p8` |
| `PALMDESK_NIGHTLY_UPDATE_KEY` | nightly | Contents of `nightly.key` |
| `PALMDESK_RELEASE_TOKEN` | release (optional) | Token with contents write access to an alternate release repository |
| `PALMDESK_ANDROID_RELEASE_KEYSTORE_BASE64` | android-release | Base64 of Android release JKS |
| `PALMDESK_ANDROID_RELEASE_KEYSTORE_PASSWORD` | android-release | Android keystore password |
| `PALMDESK_ANDROID_RELEASE_KEY_ALIAS` | android-release | Android signing key alias |
| `PALMDESK_ANDROID_RELEASE_KEY_PASSWORD` | android-release | Android signing key password |
| `PALMDESK_WINDOWS_UPDATE_KEY` | windows-release | Base64 of raw `windows-update.key` |
| `PALMDESK_WINDOWS_AUTHENTICODE_PFX` | windows-release (optional) | Base64 of exportable Authenticode code signing PFX |
| `PALMDESK_WINDOWS_AUTHENTICODE_PASSWORD` | windows-release (optional) | Authenticode PFX password |

Always pass `--env` with the environment from the table; never set a signing secret without it. For text secrets, put the value in a private file; for binary secrets, encode directly into the CLI.

```bash
gh secret set NAME --repo jeremiahAI/palmdesk --env ENVIRONMENT < file
base64 -i DeveloperID.p12 | gh secret set PALMDESK_DEVELOPER_ID_P12 --repo jeremiahAI/palmdesk --env release
gh secret set PALMDESK_NIGHTLY_UPDATE_KEY --repo jeremiahAI/palmdesk --env nightly < /path/to/private/palmdesk-keys/nightly.key
base64 -i /path/to/private/palmdesk-keys/windows-update.key | gh secret set PALMDESK_WINDOWS_UPDATE_KEY --repo jeremiahAI/palmdesk --env windows-release
```

The existing workflow controls are repository variables `SILL_SIGN_IN_CI=true` (signed Mac releases and nightlies), `SILL_NIGHTLY=true` (scheduled nightlies), `SILL_TESTFLIGHT_IN_CI=true` (TestFlight uploads from main), and optionally `SILL_NIGHTLY_PUBLIC_BETA=true` (external TestFlight). Set them when the respective secrets are ready. `PALMDESK_TEAM_ID` defaults to CXY2WY28N2. Leave `SILL_RELEASE_REPO` unset to publish to this repository.

## Cut a release

- **Mac** — set `CFBundleShortVersionString` in `Packaging/Info.plist`, run CI, then tag the release commit `vX.Y.Z` and push the tag. Approve the Release environment job. Once the notarized release is published, run `Scripts/sign-update.sh --install-signer` locally and then `Scripts/sign-update.sh vX.Y.Z --run RUN_ID --key-file /path/to/private/palmdesk-keys/release.key` to verify and sign the update manifest. Keep the release key offline.
- **Android** — set `versionName` in `android/app/build.gradle.kts`; the workflow uses its run number as versionCode. Tag and push `android-vX.Y.Z`. Verify the signed APK and the SHA-256 asset.
- **Windows** — set the package version in `windows/Cargo.toml` and refresh `Cargo.lock`. Tag and push `windows-vX.Y.Z`. The workflow sets the build number from its run number, builds with the pinned FFmpeg 8.1 LGPL shared SDK, optionally signs the executable, packages the executable and seven FFmpeg runtime/license files, signs and verifies the manifest using the compiled release key, then publishes `Palmdesk-Windows.zip` and `Palmdesk-Windows.zip.manifest`. Extract the zip and follow [INSTALL.md](../windows/docs/INSTALL.md) to test install/upgrade.
- **TestFlight** — update the iOS project marketing version, then dispatch Actions → TestFlight on main (or `gh workflow run testflight.yml --repo jeremiahAI/palmdesk --ref main`). The workflow computes the build number from the commit count, signs with Xcode and uploads when enabled. Check processing and test groups in App Store Connect.
- **Nightly** — dispatch Actions → Nightly or enable the scheduled variable. Verify the nightly manifest and TestFlight results before relying on automatic distribution.

For further details on the existing Mac release and notarization checks, see [release-checklist.md](release-checklist.md).
