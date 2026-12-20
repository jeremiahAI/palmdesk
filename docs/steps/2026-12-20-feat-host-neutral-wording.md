**Name the host by its OS, not "Mac", and the clients as devices, not "iPhone or iPad" (2026-12-20, branch `feat/host-neutral-wording` from main at b8dc0e1e).**

Why: Palmdesk has a Windows host and an Android client, and much of the copy still assumed a Mac host and an Apple client.
The wording was approved on 2026-12-20 (artifact "Palmdesk: wording beyond the Mac").

Rules:
- Use the host's name where it's known.
- Otherwise say "Mac" or "PC" from the host's OS, and "computer" only while no host is known (the home screen, a typed address).
- A host that sends no `os` is a Mac. That covers every older Palmdesk host and upstream Sill.
- Mac-only keys and gestures (⌘, Spotlight, Mission Control) show only for macOS hosts.
- A Windows host gets ctrl and alt caps and its own gesture names (TrackpadGestures.menu). It gets no ⌘ cap, because its Exact keys mode sends Command as the Windows key.
- The Mac host's "Pair iPhone or iPad…" is now "Pair a Device…", the same as the Windows tray.

No wire change. The OS reaches clients in three places:
- the Bonjour TXT `os`;
- the signed MacInfo `os`;
- HostSettingsState.os, which only the Mac host sends.

Android now reads the first two and saves `os` on SavedMac. That field is optional, so old records still load.

Left out, because other branches own them:
- the password prompt copy (`feat/password-prompts`);
- the ⌘V clipboard lines (ClipboardPolicy);
- the Aa control copy (`fix/text-scale-claude-default`).

The iOS store text in docs/app-store-metadata.md comes in a later PR.

Verified:
- swift build;
- the checks darken, goodbye, home-device, home-model, menu-state, permission-rows, policy, privacy, remote-rules, tour and text-composition;
- the iOS simulator build;
- Android testDebugUnitTest and assembleDebug;
- Windows cargo test on terra.

Untested on a device: the pairing copy and the key and gesture rows against a real Windows host, on a phone.
