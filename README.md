# SMP Launcher

Send the player `dist/SMP.exe`. On Windows x64, choose a nickname and a server, click Connect, then select the GTA VI installation folder containing `game_scarlett_master.exe` (Xbox 1.0.2.1). SMP remembers the folder. The EXE includes the compatible CoolFox runtime, ScriptHook VI with ocean-clock support, the multiplayer adapter and the free-roam checkpoint. When needed, it installs WebView2 using Microsoft's online installer.

For Absolute RP, no invitation is required. After the game starts, the server shows a web registration or login form for the chosen nickname. A password is required on every login. The gamemode determines the account, character creation, and access policy. Account verification goes through TLS. The Hosted catalog and the selected game server are the launcher’s network endpoints.

SMP starts the game with a separate multiplayer save directory. It seeds its own slot on every connection. Story progress and autosaves stay in the player's single-player profile. On the first launch, the game may show the Rockstar terms.

The current Windows client is stored in [dist/SMP.exe](dist/SMP.exe) via Git LFS. From the prepared SMP workspace, run `.\SMP\Build-Release.ps1` to build the client and server. After both pass a clean-profile check, the command writes `outputs/SMP-Client.exe` and `outputs/SMP-Server.exe` and updates each repository’s `dist` copy. When only the gamemode panels changed, `toolsefresh-player-ui.ps1` rebuilds `dist/SMP.exe` with `../Absolute-RP/ui` as its `server-ui` and keeps the rest of the bundle unchanged (needs only the .NET Framework 4 compiler that ships with Windows). The commands below launch the development UI.

SMP server browser in Rust ([Tauri 2](https://tauri.app)) styled after the site
Absolute RP: night on Ocean Drive, pink neon, turquoise, sunset over Vice City.
The window is HTML/CSS/JS from `ui/` without CDN or npm; everything else is a single `.exe`.

![SMP Launcher with the mock service](docs/screenshot.png)

The base is the previous Python/Tk launcher from
[SMP-Hosted](https://github.com/SMP-Development/SMP-Hosted) (`main`, 3cdabfb).
Everything it could do has been preserved: nickname, Hosted and Favorites tabs, add by
IP/port (IPv4 and IPv6), "SMP ban" status, support for previously configured closed
servers, login and registration form, error log, keyboard support, and scaling.
The favorites database uses the same SQLite schema, so the old database opens as is.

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
| `{"id":1,"op":"listings"}` | `{"id":1,"ok":{"hosted":[{"address":"IP:port","name":"…"}],"bans":[{"address":"IP:port"}]}}` |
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

## Structure

| Path | What it contains |
|---|---|
| `src/main.rs` | window, commands for `ui/`, nickname validation, and connection settings |
| `src/backend.rs` | mock and communication with the SMP service |
| `src/address.rs` | IP and port parsing (like `addresses.py`) |
| `src/store.rs` | favorites and settings in SQLite |
| `ui/` | layout, styles, and window logic; `skyline.svg` is from the site |
| `bridge/` | bridge for the Python backend, mock service, and tests |
| `tools/make_icons.py` | draws `icons/` (Pillow required) |
| `tools/PortableLauncher.cs` | the `SMP.exe` wrapper that unpacks the bundled `client.zip` |
| `tools/refresh-player-ui.ps1` | rebuilds `dist/SMP.exe` with the current gamemode panels |

Code rights for the previous launcher — [NOTICE-RU.md](NOTICE-RU.md): address parsing
was moved from `addresses.py` by request of the SMP owner.
