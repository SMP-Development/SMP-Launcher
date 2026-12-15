# SMP Launcher

All `.md` files and code comments in this repository must be written in English.

Launcher window on Rust/Tauri. Do not move server-side authentication,
the admin catalog, or game launch into it — the SMP service handles that via the protocol in
README. Do not log or store passwords. Do not add telemetry (crash reports the player agrees to, README "Crash reports", are the one exception), CDN,
npm, or unverified dependencies. Files come from the network in two cases only: SMP versions from
the signed release index (README, "SMP Versions") and the launcher itself from the signed update
feed (README, "Installer and updates"); never run or keep a file that does not match them. The
player chooses in the settings whether launcher updates install themselves, are offered, or are off. Style should match the Leonida
RP site (`ui/style.css`): system fonts, custom SVGs. The service protocol changes only
with the version and with the SMP owner's approval. Before committing:
`cargo test` and `python -I tests/bridge/test_smp_bridge.py`.
