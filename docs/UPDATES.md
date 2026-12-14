# Sill for Windows Updates

Sill for Windows checks GitHub Releases for newer builds, verifies an Ed25519-signed manifest, installs through the LocalSystem service, restarts the host, and rolls back automatically if the new build fails to start.

## How it works

1. **Version and build identity.** Each release build compiles with `CARGO_PKG_VERSION` (SemVer `major.minor.patch`) and `SILL_BUILD` (1–9 decimal digits). Builds are ordered by `(version, build)` and only strictly newer builds are offered or installed. A build without `SILL_BUILD` is a development build: it never checks for updates, and Settings › General shows `"This build of Sill doesn't check for updates."`.
2. **Release check (unprivileged host).** When **Settings › General › Check for updates automatically** (`checkUpdates` in `%LOCALAPPDATA%\SillWindows\app.json`, default `true`) is enabled, the host waits at least 2 minutes after startup (or until the saved next check time), checks `https://api.github.com/repos/jeremiahAI/sill-windows/releases/latest` via WinHTTP (no cookies, no credentials, no proxy auth, manual redirects capped at 5, 30 s timeouts), and reschedules every 24 h + 0–30 min random jitter (or retries in 1 h after a failure). State is kept in `%LOCALAPPDATA%\SillWindows\update.json`.
   - Asset URLs must use HTTPS on `github.com`, and redirects may only go to HTTPS on `github.com`, `objects.githubusercontent.com`, or `release-assets.githubusercontent.com`.
   - When an offer is available, Settings › General shows `"Sill <version> is available."` with **Update Now** (if a trusted key is compiled in) and **Open Release Page…**, and the tray menu adds `"Sill <version> Is Available…"`.
   - If devices are connected, **Update Now** prompts: `"Installing it restarts Sill and disconnects <names>."`.
3. **Download and host-side verification.** **Update Now** downloads `Sill-Windows.zip.manifest` (≤ 16 KB) first, parses it strictly, verifies its Ed25519 signature against compiled-in trusted keys, and checks that `(version, build)` is strictly newer and `tag` matches the feed **before** downloading `Sill-Windows.zip`. It then downloads the zip to `%LOCALAPPDATA%\SillWindows\update\<build>\`, enforcing exact byte size and SHA-256, and sends `Request::Update { path }` to `SillWindowsService` over the named pipe.
4. **Privileged staging and re-verification (LocalSystem service).** The service authenticates the caller via `verify_client` (same installed executable, active console session, active console user), enforces one update at a time with a lock file, copies the manifest and zip from the user folder while refusing reparse points, and **re-verifies** the manifest signature against the keys compiled into the installed service binary, the strictly newer `(version, build)`, and the zip size and SHA-256. It extracts the archive with a strict zip reader (stored/deflate only, no zip64/encryption/directories/duplicates, 512 MB cap, per-file size/CRC-32/SHA-256 checked against the manifest) into secured `%ProgramFiles%\SillWindows\update\staged`, backs up the current installed payload into secured `update\previous` (verifying hashes after copy), and launches `update\staged\sill-windows.exe update-apply` detached in session 0.
5. **Apply, health check, and rollback (`update-apply`).** Refuses to run unless executing as `LocalSystem` from `%ProgramFiles%\SillWindows\update\staged\sill-windows.exe`. Logs to `update\apply.log`.
   - Runs the installer plan (`install::execute_from`) from `update\staged` (stops service and host cleanly via `stop.request`, swaps files, configures service/firewall/Run/Start menu, starts service).
   - Starts the new host in the active console session as the logged-in console user (`WTSGetActiveConsoleSessionId`, `WTSQueryUserToken`, `CreateEnvironmentBlock`, `CreateProcessAsUserW` on `winsta0\default`), skipping if no user is signed in.
   - Proves health within 60 s: `SillWindowsService` is `SERVICE_RUNNING` and answers `Request::Version` on the pipe, and (if started) the new host remains alive past 20 s and accepts a local TCP connection.
   - If any step fails, `update-apply` runs the same install plan from `update\previous` and starts the previous host.
   - Writes Users-readable `%ProgramFiles%\SillWindows\update\result.json` with a random token. On next startup, the host reads it once (recording the token in `update.json`) and shows `"Sill <to> was installed successfully."` or `"Sill <to> didn’t start, so <from> is back."` in Settings › General.

## Manifest format and signing

`Sill-Windows.zip.manifest` is plain ASCII (LF line endings only, no extra whitespace, ≤ 16 KB) with fields in exact order:

```text
Sill Windows update 1
tag v0.2.0
version 0.2.0
build 12
asset Sill-Windows.zip
size 5920002
sha256 <64 lowercase hex>
file <64 lowercase hex> <size> <name>
signed 2026-11-12T03:00:00Z
key <8 lowercase hex>
signature <base64 of 64-byte Ed25519 signature>
```

- `file` lines are sorted by filename (`[A-Za-z0-9._-]{1,64}`, no leading dot) and must include `sill-windows.exe`.
- `key` is the first 8 lowercase hex characters of SHA-256 of the raw 32-byte Ed25519 public key.
- `signature` signs every byte before the `signature ` line.

### Where the signing key lives

- **Private key seed (32 raw bytes):** kept offline by the release maintainer at a private path of his choosing, **never committed to GitHub or printed**. Create it once with:
  ```bash
  cargo run --bin sill-update-sign -- new-key /path/outside/repo/sill-windows-release.key
  ```
  The tool creates the file with `create_new` (`0600` on Unix) and prints only the base64 public key and 8-hex key ID.
- **Public key:** added to `RELEASE_KEYS` in [src/update/manifest.rs](../src/update/manifest.rs).

## Cutting a release

1. Build the Windows release binary with an explicit monotonic build number:
   ```powershell
   $env:SILL_BUILD = "12"
   .\scripts\build.ps1
   ```
2. Pack `sill-windows.exe` and the FFmpeg viewer runtime files from `target\release`:
   ```bash
   sill-update-sign pack target/release Sill-Windows.zip
   ```
3. Sign the archive (can be run on macOS or Windows using the offline private key):
   ```bash
   sill-update-sign sign /path/outside/repo/sill-windows-release.key Sill-Windows.zip --tag v0.2.0 --build 12
   ```
   This writes `Sill-Windows.zip.manifest` beside `Sill-Windows.zip`.
4. Verify before uploading:
   ```bash
   sill-update-sign verify Sill-Windows.zip Sill-Windows.zip.manifest <public-key-base64>
   ```
5. Publish a non-draft, non-prerelease GitHub Release tagged `v0.2.0` on `jeremiahAI/sill-windows` with both `Sill-Windows.zip` and `Sill-Windows.zip.manifest` attached.

## Testing with a local feed

Compile-time environment variables allow end-to-end testing without touching GitHub or `RELEASE_KEYS`:

- `SILL_BUILD`: build number (e.g. `11` for the installed "old" build, `12` for the packed "new" build).
- `SILL_UPDATE_TEST_KEY`: base64 32-byte test public key generated with `sill-update-sign new-key` (stored outside the repo).
- `SILL_UPDATE_TEST_FEED`: local feed URL (`http` or `https` on `127.0.0.1`, `localhost`, `[::1]`, or a `100.x.y.z` Tailscale IP only).
- `SILL_UPDATE_TEST_FAIL_START`: set when building a test build whose host refuses to start, to exercise rollback. Updating to it should end with `"Sill 0.1.0 (3) didn’t start, so 0.1.0 (1) is back."` and the previous build running again.

Example workflow:

1. Generate a throwaway test key outside the repo:
   ```bash
   cargo run --bin sill-update-sign -- new-key /tmp/sill-test.key
   ```
2. Build build `11` and build `12` on Windows with `SILL_UPDATE_TEST_KEY=<pubkey>` and `SILL_UPDATE_TEST_FEED=http://127.0.0.1:8787/releases/latest` (or `http://100.x.y.z:8787/releases/latest`).
3. Pack and sign build `12` into a staging folder:
   ```bash
   sill-update-sign pack /path/to/build-12 /tmp/feed/Sill-Windows.zip
   sill-update-sign sign /tmp/sill-test.key /tmp/feed/Sill-Windows.zip --tag v0.2.0 --build 12
   ```
4. Serve the local feed:
   ```bash
   python3 scripts/update-feed.py --dir /tmp/feed --bind 127.0.0.1:8787
   ```
   To test signature refusal, run with `--bad-signature`:
   ```bash
   python3 scripts/update-feed.py --dir /tmp/feed --bind 127.0.0.1:8787 --bad-signature
   ```
   In Settings › General, **Check Now** will offer `Sill 0.2.0`, and **Update Now** will refuse with `"Couldn’t update: its signature is not valid. Sill <running> is unchanged."`.

## Not done yet

- **No release key yet:** `RELEASE_KEYS` in `src/update/manifest.rs` is intentionally empty until the release maintainer generates and stores the offline release key. Without a compiled-in key, Settings still checks and offers **Open Release Page…**, but hides **Update Now**.
- **No published GitHub release yet:** checking against production GitHub will show `"Couldn’t check: GitHub has no release of Sill yet."` until the first release is published.
- **No automatic background install:** updates are only downloaded and installed when the user clicks **Update Now** in Settings › General.
