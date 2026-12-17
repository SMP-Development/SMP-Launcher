**English** | [Русский](README.ru.md)

# SMP Launcher

SMP is a multiplayer platform for GTA VI. This launcher lists the servers, keeps your nickname and favorites, installs the SMP version a server needs and starts the game through one of three engines. Accounts, characters and everything that happens in the city belong to the game server you join.

![The launcher's server list](docs/screenshots/en/servers.png)

*The screenshots show the window's sample mode: addresses and player counts are made up.*

## Download

Get `SMP-Setup.exe` from [6mp.pro](https://6mp.pro/download.html). The current version is 0.5.1 (16 December 2026, about 84 MB). The installer needs no administrator rights: it puts the launcher into `%LOCALAPPDATA%\Programs\SMP Launcher`, adds Start menu and desktop shortcuts and registers it under Installed apps. `SMP.exe` from the same page runs without installation.

You need Windows 10 or 11 (x64) and a GTA VI folder with `game_scarlett_master.exe` (Xbox build 1.0.2.1). The launcher installs Microsoft WebView2 if Windows lacks it.

## Playing

1. Type a nickname at the top of the window.
2. Pick a server in the Hosted tab, or add one by IP and port under Favorites.
3. Choose the game loader and resolution on the left, then press Connect.
4. On the first connection, point the launcher to the GTA VI folder. It remembers the folder.
5. The game loads the map first and only then asks the server for a slot. The server shows its own sign-in or registration form.

The first start of an engine builds shaders and can take 15 minutes or longer; a counter at the top of the game window shows the progress. Later starts take a few minutes. SMP keeps its own save profile, so your single-player progress and autosaves stay untouched.

## Character editor

The editor requires a matching launcher and SMP client from a release that includes it. Choose your loader and resolution, then press **Character editor** beside **Connect**. The game opens a local scene without joining a server. You can leave the nickname blank. Jason and Lucia are unavailable in the editor.

Under **Face & clothes**, choose a skin tone, then a face and an outfit. Clothing choices keep the selected face but may change the hairstyle. A single option is shown without arrows. Select **Face** above the tabs to see the front and sides. **Full body** restores the wide view. **Save** updates the profile on this computer and leaves the editor open. Wait for **Saved** before trying another look. **Exit** or Esc returns to the launcher and discards any changes since your last save. Compatible servers apply your saved appearance when you join.

## Servers

| Server | Address | Players | What it is |
|---|---|---|---|
| Leonida RP | 78.17.109.57:7777 | 150 | Russian-language roleplay city |
| Freeroam | 78.17.109.57:7779 | 64 | Free play without registration |

**Leonida RP** asks for a nickname written as a Cyrillic first name and surname, for example "Анна Смирнова". New residents arrive at the airport, where Anya meets them and explains how to find food and a first job. The server has:

- passports, medical and military records, licenses and a driving school at City Hall;
- jobs with levels and an hourly salary: taxi, quarry, deliveries and others, plus police, firefighters, the hospital and the Coast Guard with ranks;
- homes, garages and personal vehicles, fuel stations, Pay 'n' Spray, phones and a 24/7 kiosk;
- an inventory with drag and drop, weapons in the inventory, and an actions menu (`/anim`) with poses other players see;
- Moscow time, and weather taken every 15 minutes from Open-Meteo for central Moscow.

**Freeroam** lets you join straight away. `/cars` spawns any of 327 vehicles from 18 categories, `/skin` switches between 1,020 character models, `/tp` takes you to the map waypoint and `/clist` toggles your map color. Sixteen shared coupes wait by the runway. Near the spawn there are a basketball hoop, an eight-ball table with server physics for two players, a three-hole mini golf lane and a DZY 200 drone that one player flies while others watch. One player at a time can operate the Peregrine Bay drawbridge from its control desk.

## What SMP synchronizes

Every player in streaming range sees the same thing:

- walking, running, jumps, climbing and swimming;
- cars with the same body parts and paint on every screen, damage, broken glass and windows, horns, passengers, trailers, bicycles, boats and planes;
- shots, with the shooter's own hit deciding the damage, and fights, including rear holds;
- sitting and leaning, parachutes, fishing, the flashlight;
- drawbridges, the time of day and the weather.

The connection runs over GameNetworkingSockets (UDP). The game client checks each server's certificate against the SMP root key built into it, so another machine cannot pose as a listed server. A server that supports it receives poses in a packed binary form, several times smaller than JSON.

## Game loaders

| Loader | Notes |
|---|---|
| VODKA | Default. Offers DLSS, FSR and XeSS. |
| larp | Version 1.3.1. Offers DittoSR. |
| cool_fox | CoolFox; only the video memory limit is adjustable. |

The Engines tab holds each loader's options: texture memory, video memory limit, frame cap, window mode, upscaler, sharpening, frame generation, Reflex, HDR, controls and mouse settings, shader build threads and diagnostics. An option left at Default is decided by the engine. You can also point the launcher at your own build of an engine or add `LARP_*` flags from a file.

![Engines tab](docs/screenshots/en/engines.png)

## Updates and SMP versions

The launcher checks `6mp.pro` for a new version of itself. In Settings you choose whether it installs updates on its own, tells you about them (the default) or does not check. It accepts only a file signed with the SMP release key.

Each server names the SMP line it needs. The launcher keeps several SMP versions side by side and starts the right one, so old and new servers both work. SMP versions in the footer lists what is installed.

If a server needs a client you do not have, the launcher checks the signed version catalog. When the official Windows player has no catalog configured, it looks for that client in the latest signed bundle from 6mp.pro. It installs only a matching client and leaves your launcher and update settings unchanged. The Connect button shows Connecting while this runs and In game once the service confirms startup.

| Settings | SMP versions |
|---|---|
| ![Settings](docs/screenshots/en/settings.png) | ![SMP versions](docs/screenshots/en/versions.png) |

## Crash reports

After a game crash the launcher asks whether to send a report. A report holds the game and launcher logs and your note; it goes to `6mp.pro`, and the launcher shows the report number it gets back. You can tick "Send without asking" or send logs from Settings at any time. The launcher has no telemetry and stores no passwords: the password from the sign-in form goes only to the game server.

![Sign-in form](docs/screenshots/en/sign-in.png)

## Language

The window is in Russian when the Windows display language is Russian and in English otherwise. Set the environment variable `SMP_LANG=ru` or `SMP_LANG=en` to choose. The game interface follows the same language.

## For developers

Building, the service protocol, SMP version packaging and releasing are in [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md). The repository holds source only: builds are on 6mp.pro. Created by [Agenteec](https://github.com/Agenteec) and [PuffyWithEyes](https://github.com/PuffyWithEyes), with the same names on Fluxer. Code rights for the previous launcher are in [NOTICE-RU.md](NOTICE-RU.md).
