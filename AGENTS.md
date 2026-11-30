# SMP Launcher

All `.md` files and code comments in this repository must be written in English.

Launcher window on Rust/Tauri. Do not move server-side authentication,
the admin catalog, or game launch into it — the SMP service handles that via the protocol in
README. Do not log or store passwords. Do not add telemetry, CDN,
auto-update of the launcher, npm, or unverified dependencies. The one exception, decided by the
SMP owner: SMP versions are downloaded from the signed release index (README, "SMP Versions");
never run or keep a file that does not match it. Style should match the Absolute
RP site (`ui/style.css`): system fonts, custom SVGs. The service protocol changes only
with the version and with the SMP owner's approval. Before committing:
`cargo test` and `python -I bridge/test_smp_bridge.py`.
