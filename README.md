# SMP Launcher

Absolute RP is now **Leonida RP**, at `SMP-Development/Leonida-RP`. Keep its checkout
folder named `absolute-rp` to preserve the game mode's save namespace. To include
the new HUD logo and menu in an existing Windows bundle, run
`powershell -ExecutionPolicy Bypass -File tools\refresh-player-ui.ps1 -Ui <path>\absolute-rp\ui`.
This changes bundled resources only; rebuild the launcher separately for its demo labels.

Send the player `dist/SMP.exe`. On Windows x64, choose a nickname and a server, click Connect, then select the GTA VI installation folder containing `game_scarlett_master.exe` (Xbox 1.0.2.1). SMP remembers the folder. The EXE includes the compatible CoolFox runtime, ScriptHook VI with ocean-clock support, the multiplayer adapter and the free-roam checkpoint. When needed, it installs WebView2 using Microsoft's online installer.

Choose Leonida RP in Hosted. The launcher checks the server version, starts the game and waits for the map to load locally. Only then does the game request a slot. Leonida RP shows its web registration or login form for the chosen nickname. The gamemode controls accounts, character creation and access. Account verification goes through TLS. The Hosted catalog and the selected game server are the launcher’s network endpoints.

SMP starts the game with a separate multiplayer save directory. It seeds its own slot on every connection. Story progress and autosaves stay in the player's single-player profile. On the first launch, the game may show the Rockstar terms.

The current Windows client is stored in [dist/SMP.exe](dist/SMP.exe) via Git LFS. From the prepared SMP workspace, run `.\SMP\Build-Release.ps1` to build the client and server. After both pass a clean-profile check, the command writes `outputs/SMP-Client.exe` and `outputs/SMP-Server.exe` and updates each repository’s `dist` copy. When only the gamemode panels changed, `toolsefresh-player-ui.ps1` rebuilds `dist/SMP.exe` with `../absolute-rp/ui` as its `server-ui` and keeps the rest of the bundle unchanged (needs only the .NET Framework 4 compiler that ships with Windows). The commands below launch the development UI.

SMP server browser in Rust ([Tauri 2](https://tauri.app)) styled after the site
Leonida RP: night on Ocean Drive, pink neon, turquoise, sunset over Vice City.
The window is HTML/CSS/JS from `ui/` without CDN or npm; everything else is a single `.exe`.

![SMP Launcher with the mock service](docs/screenshot.png)

The base is the previous Python/Tk launcher from
[SMP-Hosted](https://github.com/SMP-Development/SMP-Hosted) (`main`, 3cdabfb).
Everything it could do has been preserved: nickname, Hosted and Favorites tabs, add by
IP/port (IPv4 and IPv6), "SMP ban" status, support for previously configured closed
servers, login and registration form, error log, keyboard support, and scaling.
The favorites database uses the same SQLite schema, so the old database opens as is.

## Runtime selection

The project selector above Connect chooses the runtime for the next game session. The selection is saved on this PC. The portable client includes cool_fox (the default), VIctory-Hydra, Darner (formerly VIctory-NVIDIA), Kemerd's Broadside-RT (formerly VIctory-NVIDIA-RT) and Project Neptune VI. Select the game folder once. Each runtime uses the SMP save profile. Switching renderers keeps their shader caches separate. The bundled runtime directory contains the pinned upstream revision and the SMP changes in its notice and source archive.

## Game resolution

Use the game resolution selector above Connect. The launcher saves the selection on this PC. The profile option keeps the existing VIctory settings. The bundled CoolFox runtime supports 1280×720, 1664×936, 1920×1080, 2560×1440 and 3840×2160 output. The two lower presets render the scene at 640×360 or 960×540 and upscale to 1280×720 for display. Explicit native presets use full render scale. A change takes effect on the next game launch.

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
.\target\release\smp-launcher.exe --host python -I bridge\demo_host.py
```

Window without a build (for layout tweaks): open `ui/` with any static
server; without Tauri, `app.js` injects the same commands in memory.

```powershell
python -m http.server 8003 --bind 127.0.0.1 --directory ui
```

Tests:

```powershell
cargo test
python -I bridge\test_smp_bridge.py
```

`cargo test` also runs the full protocol through the real `bridge/demo_host.py`
process; without Python, this test is skipped.

## What the Launcher Does and What SMP Does

As before, the launcher is only the window. The Hosted catalog and bans, authentication,
password hashing, TLS, game launch, and account data remain in the closed
SMP. The launcher does not go online, does not store passwords, does not write telemetry, and does not
update itself.

Previously SMP imported the Python module `smp_launcher_ui` (version 1 contract).
Now the window is a separate program, so SMP runs as a **service**
(`--host`), and the launcher talks to it using JSON lines over stdin/stdout.

### For the SMP owner: connect in 3 lines

`bridge/smp_bridge.py` turns the existing version 1 backend into
such a service without changing it:

```python
# smp_host.py next to the SMP backend
import smp_bridge
smp_bridge.run(lambda: ProductionBackend())   # backend.listings(), backend.launch(...)
```

`run()` replaces the `smp_account_ui` module, so calling
`smp_account_ui.credentials(name, enroll)` inside the backend opens the login form
in the launcher window. Game shortcut: `smp-launcher.exe --host python -I smp_host.py`.

### Service Protocol, Version 1

The local launch request accepts an optional `resolution` field with the selected render size in ASCII, for example `640x360`. It is omitted in profile mode. The bundled service applies this setting only to the new game process. The game server receives no display preferences.

One line is one JSON object in UTF-8. The password goes only through the service stdin.

Launcher → service:

| Message | Response |
|---|---|
| `{"id":1,"op":"listings"}` | `{"id":1,"ok":{"hosted":[{"address":"IP:port","name":"…","smp":"0.3"}],"bans":[{"address":"IP:port"}]}}`; `smp` (optional) is the SMP line the server requires; `nicks` (optional, `"cyrillic"` by default, `"any"` for an English server) is the nickname rule |
| `{"id":3,"op":"probe","host":"1.2.3.4","port":7777}` | `{"id":3,"ok":{"smp":"0.3.1"}}`: the SMP version of a server outside the catalog (several versions, below) |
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

## Before Connecting

Every connection passes three windows before the usual login or registration form:

1. **Nickname.** A server with the default `"nicks":"cyrillic"` rule (and any server outside the
   catalog) takes only a Cyrillic first name and surname with one space, each from a capital
   letter, for example "Мэтью Болл". Another nickname opens a window with the rule, examples and
   an English note that the English server opens later; nothing connects. The launcher core
   (`cyrillic_nickname` in `src/main.rs`) checks the same rule again.
2. **Performance.** Low FPS comes from the emulators, not from SMP; update SMP Launcher often to get
   faster emulators. It asks players to send bugs to the forums: the links are `COMMUNITY_LINKS` in
   `ui/app.js` and show "ссылка появится позже" until they are filled in.
3. **Content creators.** Content about this multiplayer may get accounts blocked over Take-Two
   claims; it is made at the creator's own risk.

Cancel in either notice stops the connection.

## SMP Versions

Every server now requires a compatible SMP version, so the launcher keeps several SMP versions side
by side and starts the one each server needs. Developers of server modes are not forced to port
their code, and players can play on old and new servers.

- **A version** is a whole client bundle (service, game runtime, SHVI, adapter, panels) in
  `%LOCALAPPDATA%\SMP\versions\<major.minor.patch>\`. Its root holds `smp-version.json`:
  `{"version":"0.3.1","service":["python/SMP-Host.exe","catalog"]}`, the service command relative
  to the bundle. One service runs at a time, the one of the version in use.
- **Compatibility** is `major.minor`. A patch never changes the SDK API, so any patch of the line
  plays on the server. The launcher learns the line from the `smp` field of the catalog entry, or
  asks the service with `probe` for servers outside the catalog. If neither answers, it uses the
  newest installed version and says so.
- **Choosing a version**, as decided by the SMP owner: the installed patch of the line is still
  on the SMP site: play it. It was removed (for example after a vulnerability): download the
  newest newer patch of the same line and delete the removed one. There is no newer patch: play
  the installed one anyway, with a warning. Nothing of the line is installed: download its newest
  patch. If the site cannot be reached, the installed version plays.
- Open **Версии SMP** in the footer to see installed versions, add a release from the signed
  catalog, update a patch within its compatibility line, or remove a version. An update installs
  and validates its replacement before deleting the old patch. The manager allows changes while
  the game is closed. Without a configured or reachable release catalog, players can still see
  and remove installed versions. Removing the version supplied with the portable EXE is
  remembered for that build. Use **Вернуть SMP … из комплекта при перезапуске** and reopen the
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

## Structure

| Path | What it contains |
|---|---|
| `src/main.rs` | window, commands for `ui/`, nickname validation, and connection settings |
| `src/backend.rs` | mock and communication with the SMP service, one service per SMP version |
| `src/versions.rs` | SMP versions: signed release index, choosing, downloading and installing a version |
| `src/bin/smp-release.rs` | release tool for the SMP owner: pack, add, remove, sign |
| `src/address.rs` | IP and port parsing (like `addresses.py`) |
| `src/store.rs` | favorites and settings in SQLite |
| `ui/` | layout, styles, and window logic; `skyline.svg` is from the site |
| `bridge/` | bridge for the Python backend, mock service, and tests |
| `tools/make_icons.py` | draws `icons/` (Pillow required) |
| `tools/PortableLauncher.cs` | the `SMP.exe` wrapper: unpacks the bundled version and starts the launcher |
| `tools/refresh-player-ui.ps1` | rebuilds `dist/SMP.exe` with the current gamemode panels, launcher and version files |

Code rights for the previous launcher — [NOTICE-RU.md](NOTICE-RU.md): address parsing
was moved from `addresses.py` by request of the SMP owner.
