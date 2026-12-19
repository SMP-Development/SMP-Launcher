# SMP Launcher: development notes

[README](../README.md) describes the launcher for players. This file is for people who build, test or release it.

The launcher is an SMP server browser in Rust ([Tauri 2](https://tauri.app)) styled after the Leonida RP site.
The window is HTML/CSS/JS from `ui/` without CDN or npm; everything else is a single `.exe`.
It replaced the Python/Tk launcher of [SMP-Hosted](https://github.com/SMP-Development/SMP-Hosted) (`main`, 3cdabfb) and kept
everything it could do: nickname, Hosted and Favorites tabs, add by IP/port (IPv4 and IPv6), the "SMP ban" status, previously
configured closed servers, the sign-in and registration form, the error log, keyboard support and scaling. The favorites
database uses the same SQLite schema, so an old database opens as is.

Builds are not kept in this repository. `dist/` is a local, ignored folder: put the current bundle there as `dist/SMP.exe`
(download it from https://6mp.pro/download.html, or build it). The release tools read and write it; the SMP packager
(SMP-Client `release/`) downloads the bundle named by the 6mp.pro update feed when the file is missing. From the prepared SMP workspace,
`SMP\scripts\Build-Release.ps1` builds the client and the server. When only the gamemode panels changed,
`tools\refresh-player-ui.ps1 -Ui <path>\leonida-rp\ui` rebuilds `dist/SMP.exe` with those panels as its `server-ui` and
keeps the rest of the bundle (it needs only the .NET Framework 4 compiler that ships with Windows).

## Screenshots

`docs/screenshots/<language>/` holds the README pictures. They are the window in a plain browser, where `app.js` answers
with sample data. Serve `ui/` (`python -m http.server 8767 --bind 127.0.0.1 --directory ui`) and open it with these
parameters: `lang=ru|en`, `nick=NAME`, `quiet` (no sample update offer or crash prompt) and `open=ID,ID` (controls to click
after start, for example `tab-engines`, `show-settings`, `show-versions`, `connect`). The pictures were rendered with
headless Edge at 1000×720 and a device scale of 1.5:

```powershell
msedge --headless=new --hide-scrollbars --window-size=1000,720 --force-device-scale-factor=1.5 --virtual-time-budget=6000 --screenshot=servers.png "http://localhost:8767/?quiet&lang=en&nick=Tommy_Vercetti"
```

## Runtime selection

Select a runtime above Connect. SMP defaults to VODKA and keeps the player's saved choice on this PC. The native client recognizes LARP, cool_fox and [VODKA](https://github.com/skuza-oss/vodka/tree/ad61e45734ef790fe2de3f16e425eb566e48fc2d). VODKA requires a matching service and engine in the installed SMP version. Selecting it in the launcher alone does not upgrade older versions. The engines share the SMP save profile and keep separate shader caches. Each bundled engine includes a notice with the pinned revision and its patched source archive.

## Game resolution

Use the game resolution selector above Connect. The launcher saves the selection on this PC. The profile option keeps the existing VIctory settings. The bundled CoolFox runtime supports 1280×720, 1664×936, 1920×1080, 2560×1440 and 3840×2160 output. The two lower presets render the scene at 640×360 or 960×540 and upscale to 1280×720 for display. Explicit native presets use full render scale. A change takes effect on the next game launch.

## Engine options

The Engines tab holds the options of each runtime: the video memory limit and, for LARP and VODKA, grouped options for memory (texture memory and detail), picture (frame cap, window mode, upscaler and its quality, sharpening, frame generation, Reflex, HDR), controls (mode, mouse sensitivity and inversion, button icons, keyboard driving, punch with the left mouse button, vehicle camera) and performance (shader build threads, audio stutter guard, performance panel, crash diagnostics). Availability depends on the selected runtime, its version and the graphics hardware. An option left at "Default" is decided by the runtime.

The launcher stores separate entries such as `{"larp":{"streaming":"1800"},"vodka":{"streaming":"1500"}}` in `%LOCALAPPDATA%\SMP\engines.json`. The client reads this local file at launch. Keep `src/engines.rs` and the client’s `src/game/rust/settings.rs` in sync.

Select a trusted local executable under Engines to use a custom build. The launcher checks its pair of SMP loader and HUD markers. The Rust client checks again before starting the game. The prefixes are `LARP_`, `VODKA_` and `VICTORY_` respectively for LARP, VODKA and cool_fox. The checks establish compatibility only. The corresponding source archives live under `larp`, `vodka` and `victory` in the version folder.

LARP and VODKA use the upstream `LARP_*` environment options. Each engine has its own file under `%LOCALAPPDATA%\SMP`, either `larp-flags.txt` or `vodka-flags.txt`. A user can enter one assignment per line or import a launch script. The launcher parses the text without executing it. Explicit engine settings override the file. The client reserves session paths, loader variables, trainer and preload options.

The same tab sets the NVIDIA shader heap for larp to 1024 or 2048 MB. The default of 512 MB is a common cause of the error 0x887A0005. The launcher runs `larp.exe nv-profile` of the newest installed SMP version, and Windows asks for administrator rights. Returning to the driver's default removes the driver profile.

## Language

The launcher speaks Russian when the Windows display language is Russian and English otherwise.
Set `SMP_LANG=ru` or `SMP_LANG=en` to override the detection. The launcher starts the SMP service
with `SMP_LANG` set to the same language, so an SMP version that knows the variable shows its game
interface in that language too; older versions ignore it. The window strings are in `ui/i18n.js`,
the launcher's own messages are `tr!`/`trf!` pairs (`src/i18n.rs`).

## Build and Run

Rust 1.92+ (MSVC) and WebView2 (included in Windows 10/11) are required.

```powershell
cargo build --release
.\target\release\smp-launcher.exe
```

Without arguments the launcher opens the **mock mode**: sample servers, an in-memory database, no network, and no game. The "Connect" button shows the login form and immediately ends the session. The password never leaves the machine.

```text
smp-launcher [--database PATH] [--host PROGRAM [ARGUMENTS…]]
```

- `--host` — start the SMP service (see below); everything after it is its command.
- `--database` — path to the favorites database. By default with `--host` —
  `%LOCALAPPDATA%\SMP\launcher.sqlite3`.
- `SMP_NICKNAME` — default nickname, `SMP_CREDENTIALS` — TLS invitation folder
  for all servers (as before).

Full chain check with the Python mock service:

```powershell
.\target\release\smp-launcher.exe --host python -I tests\bridge\demo_host.py
```

Window without a build (for layout tweaks): open `ui/` with any static
server; without Tauri, `app.js` injects the same commands in memory.

```powershell
python -m http.server 8003 --bind 127.0.0.1 --directory ui
```

Tests:

```powershell
cargo test
python -I tests\bridge\test_smp_bridge.py
```

`cargo test` also runs the full protocol through the real `tests/bridge/demo_host.py`
process; without Python, this test is skipped.

## What the Launcher Does and What SMP Does

As before, the launcher is only the window. The Hosted catalog and bans, authentication,
password hashing, TLS, game launch, and account data remain in the closed
SMP. The launcher itself goes online only for signed files: SMP versions and its own updates. It does
not store passwords and does not write telemetry.

The launcher uses the native `smp-service.exe` from the installed version. For local development, supply the matching service with `--host`. Both ends use JSON lines over standard input and output. The service owns the multiplayer connection and routes the selected engine through the native game client. The old Tk interfaces are superseded by this window.

The process fixtures in `tests/bridge` exercise the version 1 contract in isolation. They are excluded from the player bundle.

### Service Protocol, Version 1

The local launch request accepts an optional `resolution` field with the selected render size in ASCII, for example `640x360`. It is omitted in profile mode. The bundled service applies this setting only to the new game process. The game server receives no display preferences.

One line is one JSON object in UTF-8. The password goes only through the service stdin.

Launcher → service:

| Message | Response |
|---|---|
| `{"id":1,"op":"listings"}` | `{"id":1,"ok":{"hosted":[{"address":"IP:port","name":"…","smp":"0.3"}],"bans":[{"address":"IP:port"}]}}`; `smp` (optional) is the SMP line the server requires |
| `{"id":3,"op":"probe","host":"1.2.3.4","port":7777}` | `{"id":3,"ok":{"smp":"0.3.1","players":42,"max_players":150}}`: the SMP version of a server outside the catalog (several versions, below) and its online for the server list; `players` and `max_players` are optional |
| `{"id":2,"op":"launch","host":"1.2.3.4","port":7777,"nickname":"…","credentials":"C:\\…" \| null}` | `{"id":2,"ok":{"session":1}}` |
| `{"reply":5,"password":"…","gender":0}` or `{"reply":5,"cancel":true}` | reply to `credentials` |

Any request error: `{"id":N,"error":"player-facing text"}`.

Service → launcher (events):

- `{"event":"credentials","req":5,"name":"…","enroll":false}` — login form needed
  (`enroll: true` — registration: password at least 8 characters twice and gender 1/2).
- `{"event":"exited","session":1,"code":0}` — the game closed; you can add
  `"error":"…"`. Non-zero code — the launcher shows the path to the log
  `%LOCALAPPDATA%\SMP\launcher.log`.

If the service exits, the launcher will restart it on the next request.
The catalog is still rechecked by the service before launch: the window check is
only a hint to the player.

## SMP Versions

Every server now requires a compatible SMP version, so the launcher keeps several SMP versions side
by side and starts the one each server needs. Developers of server modes are not forced to port
their code, and players can play on old and new servers.

- **A version** is a whole client bundle (service, game runtime, SHVI, adapter, panels) in
  `%LOCALAPPDATA%\SMP\versions\<major.minor.patch>\`. Its root holds `smp-version.json`:
  `{"version":"0.3.1","service":["smp-service.exe"]}`, the service command relative
  to the bundle. One service runs at a time, the one of the version in use.
  When setting a new version, the UI refresh tool requires `smp-service.exe` at
  the root of the finished bundle. Without `-Version` it leaves the existing
  manifest alone. Run `tests/native_bundle.ps1` on Windows to check packaging.
- **Compatibility** is `major.minor`. A patch never changes the SDK API, so any patch of the line
  plays on the server. The launcher learns the line from the `smp` field of the catalog entry, or
  asks the service with `probe` for servers outside the catalog. If neither answers, it uses the
  newest installed version and says so.
- **Choosing a version**, as decided by the SMP owner: the installed patch of the line is still
  on the SMP site: play it. It was removed (for example after a vulnerability): download the
  newest newer patch of the same line and delete the removed one. There is no newer patch: play
  the installed one anyway, with a warning. Nothing of the line is installed: download its newest
  patch. If the site cannot be reached, the installed version plays.
- Open **SMP Versions** in the footer to see installed versions, add a release from the signed
  catalog, update a patch within its compatibility line, or remove a version. An update installs
  and validates its replacement before deleting the old patch. The manager allows changes while
  the game is closed. Without a configured or reachable release catalog, players can still see
  and remove installed versions. Removing the version supplied with the portable EXE is
  remembered for that build. Use **Restore the bundled SMP … at the next start** and reopen the
  same EXE to reinstall it offline. Running the EXE with `--extract-only` also restores its bundle.
- **The SMP site** publishes `releases.json` and its signature `releases.json.sig`:

  ```json
  {"format": 1, "releases": [
    {"version": "0.3.2", "url": "https://…/smp-0.3.2.zip", "sha256": "<64 hex>", "size": 33345152}
  ]}
  ```

  The signature is Ed25519 over the exact bytes of `releases.json`, as 128 hex characters. The
  launcher accepts it only with a public key built into it (`SMP_RELEASE_KEYS` at build time,
  64 hex characters, comma-separated); without a key it downloads nothing. Each archive must
  match the size and SHA-256 from the signed index and contain `smp-version.json` with the same
  version; archive paths cannot leave the version folder. Archives come over HTTPS.
- **Releasing** is done with `smp-release` (`cargo build --release --bin smp-release`):

  ```powershell
  smp-release pack D:\build\smp-0.3.2 smp-0.3.2.zip
  smp-release add releases.json smp-0.3.2.zip https://…/smp-0.3.2.zip
  smp-release remove releases.json 0.3.1
  smp-release sign releases.json D:\keys\smp-release.seed
  smp-release key D:\keys\smp-release.seed
  ```

  The seed file holds 32 random bytes as 64 hex characters (`openssl rand -hex 32`); keep it off
  the web server and out of Git. `key` prints the public key for `SMP_RELEASE_KEYS`.
  Removing a version from `releases.json` (and signing again) is how a vulnerable patch is
  withdrawn: launchers that have it switch to a newer patch on the next connection.
- **SMP.exe** carries one bundled version and the launcher. On start it unpacks the bundle into
  `versions\<version>\` (bundles without `smp-version.json` are SMP 0.3.0), copies the launcher to
  `%LOCALAPPDATA%\SMP\launcher\` and runs it with `--versions` and, if the bundle has
  `releases-url.txt`, `--releases`. `tools/refresh-player-ui.ps1 -Launcher … -Version … -ReleasesUrl …`
  rebuilds `dist/SMP.exe` with these files.

Launcher options for this mode: `--versions FOLDER`, `--releases URL` (overrides
`SMP_RELEASES_URL` from the build), `--release-key HEX` (an extra key, for testing).

### Joining without a configured release index

The standard Windows release build with the `custom-protocol` feature enables a fallback only
when launched by the portable player with its bundle ID, version, executable and store. Debug
builds, direct `--versions` runs and custom command-line feeds stay isolated. A configured
release index remains authoritative even if it is unreachable, rejects a signature or withdraws
a version. A compatible installed patch needs no portable download.

When a server requests a missing line, the launcher verifies the exact bytes of
`https://6mp.pro/updates/launcher.json` against its detached signature with the official
Ed25519 public key distributed in SMP Setup 0.3.7. The key is pinned separately in
`src/portable.rs`. This client installation never uses command-line signing keys, changes
the user's launcher update mode or runs the downloaded executable.

The portable file must come from 6mp.pro over HTTPS and fit the 256 MiB in-memory limit.
The loader checks the signed size and SHA-256 before reading the length-prefixed
`client.zip` managed resource. Its uncompressed manifest must be at most 1 MiB and identify
the requested client line independently of the launcher version. The version store stages
the client, checks the service and publishes the directory atomically. Launcher binaries,
WebView setup and release configuration stay outside that directory. A missing line in
the published bundle produces an error showing both versions. Older lines still require
an installed copy or their release catalog.

For an offline publication check, provide the path to the downloaded file in
`SMP_TEST_PORTABLE`, exact hex-encoded feed bytes in `SMP_TEST_FEED_HEX`, its detached
signature in `SMP_TEST_FEED_SIGNATURE` and the expected line in `SMP_TEST_CLIENT_LINE`.
Run `cargo test --release --bin smp-launcher check_local_publication -- --ignored`.
This test extracts the client into a temporary store and never starts the service.
Run `node tests/connect.js` to check both languages, connection progress, start confirmation
and early exit without opening a WebView.

## Installer and updates

- **`SMP-Setup.exe`** (built locally into `dist/`, rebuild it with every `dist/SMP.exe`, published on 6mp.pro) is `SMP.exe` plus `tools/Installer.cs`, built with the .NET Framework compiler
  that ships with Windows. It copies `SMP.exe` to `%LOCALAPPDATA%\Programs\SMP Launcher\` (or a chosen
  folder), makes Start menu and desktop shortcuts and registers the program in "Installed apps". It
  needs no administrator rights. `/S` installs silently, `/D=FOLDER` sets the folder. `SMP.exe` alone
  still works without installation.
- **Removal** is `SMP.exe --uninstall` (`--quiet` without questions). It deletes the program, SMP
  versions and caches; game saves, favorites, settings and character keys stay unless the player
  agrees to delete them too.
- **Updates.** The launcher reads `https://6mp.pro/updates/launcher.json` and `launcher.json.sig`:

  ```json
  {"kind": "smp-launcher", "format": 1, "version": "0.2.1", "url": "https://…/SMP-Launcher-0.2.1.exe",
   "sha256": "<64 hex>", "size": 107566080, "notes": {"ru": "…", "en": "…"}}
  ```

  The signature is Ed25519 over the exact bytes, as 128 hex characters. The address and the public key
  are built in (`SMP_UPDATE_URL`, `SMP_UPDATE_KEYS` at build time); without them the launcher does not
  check. Only a version newer than its own is accepted, and the file must match the signed size and
  SHA-256. The running `SMP.exe` is renamed to `SMP.exe.old` and the new file takes its place, so the
  open window and a game keep working; the new version runs after "Restart" or at the next start, which
  also deletes the old copy.
- **Settings** (the button next to the nickname): install automatically, tell about a new version (the
  default), or do not check. If an installed update still reports an older version, it is offered again
  but not installed automatically, so a wrong release cannot loop.
- **Releasing a launcher.** Raise the version in `Cargo.toml` and `tauri.conf.json`, build
  `smp-launcher.exe` with both variables set, then:

  ```powershell
  tools\refresh-player-ui.ps1 -Launcher smp-launcher.exe   # dist\SMP.exe
  tools\build-installer.ps1                                # dist\SMP-Setup.exe
  smp-release launcher dist\SMP.exe 0.2.1 https://6mp.pro/downloads/SMP-Launcher-0.2.1.exe D:\keys\launcher-update.seed launcher.json notes.json
  ```

  Publish both files and the feed with `tools/publish_site.py --installer … --feed …` in SMP-Web. The
  seed signs code that runs on every player's computer: keep it off the web server and out of Git, and
  keep a backup. Without it, installed launchers accept no further updates.

## Crash reports

When the game crashes (a new `session\crash-*.log` in `%LOCALAPPDATA%\SMP`), the launcher asks whether to send a report,
also at its next start for a crash of the last 7 days. The player can tick "send without asking", turn that off in the
settings, or send the logs from the settings at any time. A report (`src/reports.rs`) is a zip of the newest crash logs,
`launcher-game(.previous).log`, `smp-start-failure.log` (why the last launch failed before the game started), `launcher.log`,
`engines.json` and the title's own crash notes, the last 4 MB of each, plus
`report.json` with the launcher version, the crash and the player's note. It goes to `https://6mp.pro/crash-report`
(`SMP-Web/admin/reports.py`), which answers with the report number. Nothing else is sent, and nothing is sent without
the player's consent.

## Structure

| Path | What it contains |
|---|---|
| `src/main.rs` | window, commands for `ui/`, nickname validation, and connection settings |
| `src/backend.rs` | mock and communication with the SMP service, one service per SMP version |
| `src/versions.rs` | SMP versions: signed release index, choosing, downloading and installing a version |
| `src/bin/smp-release.rs` | release tool for the SMP owner: pack, add, remove, sign |
| `src/i18n.rs` | interface language: detection, `SMP_LANG`, Russian and English message pairs |
| `src/address.rs` | IP and port parsing (like `addresses.py`) |
| `src/updates.rs` | updates of the launcher itself: signed feed, download, replacing `SMP.exe` |
| `src/store.rs` | favorites and settings in SQLite |
| `ui/` | layout, styles, and window logic (`i18n.js`: Russian and English strings); `skyline.svg` is from the site |
| `tests/bridge/` | Protocol tests and isolated mock service |
| `tools/make_icons.rs` | Run `cargo run --release --example make-icons` to draw `icons/`. Pass `-- OUTPUT_FOLDER` for a separate preview. |
| `tools/PortableLauncher.cs` | the `SMP.exe` wrapper: unpacks the bundled version, starts the launcher, restarts it after an update, uninstalls |
| `tools/Installer.cs`, `tools/build-installer.ps1` | `SMP-Setup.exe` |
| `tools/refresh-player-ui.ps1` | rebuilds `dist/SMP.exe` with the current gamemode panels, launcher and version files |

Code rights for the previous launcher — [NOTICE-RU.md](../NOTICE-RU.md): address parsing
was moved from `addresses.py` by request of the SMP owner.

## Local editor service extension

The upcoming combined launcher, client and C++ server release adds the optional operation `character_editor_v1` on the existing launcher pipe. Its only parameters are `project` and an optional `resolution`. Launcher UI command `open_editor` takes the same game lock as Connect. The normal session reply and exit event release that lock. The launcher selects the newest installed bundle with a local editor, without contacting the selected public server or requesting a nickname.

The service runs its own client with `--character-editor`. Only this client starts the packaged, single-slot, loopback-only C++ server and owns the temporary scene data. Save replaces `character-v1.json` next to the prepared settings file. Cancel, closing the window and an incomplete preview leave the previous selection unchanged. Game modes can decline a preference. Server discovery, diagnostics and the editor do not require a published user account. Always ship the matched package, including the dedicated local editor UI. Updating launcher assets alone is insufficient.
