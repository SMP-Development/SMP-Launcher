//! Updates of the launcher itself. The player runs `SMP.exe` (tools/PortableLauncher.cs), which
//! carries this launcher and one SMP version; an update replaces that one file.
//!
//! The SMP site publishes `launcher.json` and a detached Ed25519 signature `launcher.json.sig`.
//! The launcher trusts only the update keys built into it, accepts only a version newer than its
//! own (an old signed feed cannot downgrade it), and checks the file against the signed size and
//! SHA-256 before it takes the place of `SMP.exe`. The running file is renamed, not overwritten:
//! the open window keeps working, and the next start (or "Restart") runs the new version.

use crate::i18n::{tr, trf};
use crate::versions::{allowed_url, agent, fetch, hex, unhex, Version, INDEX_LIMIT, SIGNATURE_LIMIT};
use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::ffi::OsString;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// Keeps an update feed and the release index from being taken for each other.
pub const KIND: &str = "smp-launcher";
/// Exit code that asks SMP.exe to start the (replaced) file again.
pub const RESTART_CODE: i32 = 75;
const MAX_PLAYER: u64 = 4 << 30;

#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq)]
pub struct Notes {
    #[serde(default)]
    pub ru: String,
    #[serde(default)]
    pub en: String,
}

/// `launcher.json`: the newest launcher.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
pub struct Feed {
    pub kind: String,
    pub format: u32,
    pub version: String,
    pub url: String,
    pub sha256: String,
    pub size: u64,
    #[serde(default)]
    pub notes: Notes,
}

impl Feed {
    /// Nothing is read from the JSON before its signature is checked with one of `keys`.
    pub fn verify(json: &[u8], signature: &str, keys: &[VerifyingKey]) -> Result<Feed, String> {
        let bad = || tr!("Сведения об обновлении не прошли проверку подписи.", "The update information failed the signature check.").to_string();
        let sig: [u8; 64] = unhex(signature).and_then(|b| b.try_into().ok()).ok_or_else(bad)?;
        let sig = Signature::from_bytes(&sig);
        if !keys.iter().any(|k| k.verify(json, &sig).is_ok()) {
            return Err(bad());
        }
        Feed::parse(json)
    }

    pub fn parse(json: &[u8]) -> Result<Feed, String> {
        let damaged = || tr!("Сведения об обновлении повреждены.", "The update information is damaged.").to_string();
        let feed: Feed = serde_json::from_slice(json).map_err(|_| damaged())?;
        let hash_ok = feed.sha256.len() == 64 && feed.sha256.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
        let ok = feed.kind == KIND && feed.format == 1 && Version::parse(&feed.version).is_some() && hash_ok
            && feed.size > 0 && feed.size <= MAX_PLAYER && allowed_url(&feed.url);
        ok.then_some(feed).ok_or_else(damaged)
    }

    /// The feed offers something newer than `current`.
    pub fn newer_than(&self, current: &str) -> bool {
        matches!((Version::parse(&self.version), Version::parse(current)), (Some(new), Some(old)) if new > old)
    }
}

fn beside(player: &Path, suffix: &str) -> PathBuf {
    let mut name: OsString = player.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

/// Consumers must discard the output on any error, before parsing or installing it.
pub fn verified_copy(feed: &Feed, mut body: impl Read, mut output: impl Write, progress: &mut dyn FnMut(u64, u64)) -> Result<(), String> {
    let (mut hash, mut done, mut buf) = (Sha256::new(), 0u64, vec![0u8; 256 * 1024]);
    loop {
        let n = body.read(&mut buf).map_err(|e| trf!("Загрузка прервалась: {e}", "The download was interrupted: {e}"))?;
        if n == 0 { break; }
        done += n as u64;
        if done > feed.size { break; }
        hash.update(&buf[..n]);
        output.write_all(&buf[..n]).map_err(|e| trf!("Не удалось сохранить файл: {e}", "Could not save the file: {e}"))?;
        progress(done, feed.size);
    }
    if done != feed.size || hex(&hash.finalize()) != feed.sha256 {
        return Err(tr!("Скачанный файл не совпадает с подписанными сведениями. Установка отменена.",
            "The downloaded file does not match the signed information. Installation was cancelled.").into());
    }
    Ok(())
}

/// Writes `body` next to `player`, checks it against the feed and swaps the files.
pub fn replace(player: &Path, feed: &Feed, body: impl Read, progress: &mut dyn FnMut(u64, u64)) -> Result<(), String> {
    let fresh = beside(player, ".new");
    let denied = |e: std::io::Error| trf!(
        "Нет доступа к папке лаунчера ({e}). Скачайте новую версию с сайта SMP.",
        "No access to the launcher folder ({e}). Download the new version from the SMP site.");
    let written = (|| {
        let mut file = fs::File::create(&fresh).map_err(denied)?;
        verified_copy(feed, body, &mut file, progress)?;
        file.sync_all().map_err(|e| trf!("Не удалось сохранить обновление: {e}", "Could not save the update: {e}"))
    })();
    let swapped = written.and_then(|_| {
        // A running executable can be renamed but not deleted; SMP.exe removes the old copies later.
        let old = (0..).map(|i| beside(player, &if i == 0 { ".old".to_string() } else { format!(".old{i}") }))
            .find(|p| fs::remove_file(p).is_ok() || !p.exists()).expect("a free name exists");
        fs::rename(player, &old).map_err(denied)?;
        fs::rename(&fresh, player).map_err(|e| {
            let _ = fs::rename(&old, player);
            denied(e)
        })
    });
    if swapped.is_err() {
        let _ = fs::remove_file(&fresh);
    }
    swapped
}

/// Where updates come from and the file they replace.
#[derive(Clone)]
pub struct Updater {
    pub url: String,
    pub keys: Vec<VerifyingKey>,
    /// `SMP.exe` that started this launcher (`SMP_PLAYER_EXE`); `None` in a development run.
    pub player: Option<PathBuf>,
}

impl Updater {
    pub fn configured(&self) -> bool {
        !self.url.is_empty() && !self.keys.is_empty()
    }

    pub fn feed(&self) -> Result<Feed, String> {
        if !self.configured() || !allowed_url(&self.url) {
            return Err(tr!("В этой сборке лаунчера обновления не настроены.", "Updates are not set up in this launcher build.").into());
        }
        let failed = |e: String| trf!("Не удалось проверить обновления: {e}", "Could not check for updates: {e}");
        let json = fetch(&self.url, INDEX_LIMIT).map_err(failed)?;
        let sig = fetch(&format!("{}.sig", self.url), SIGNATURE_LIMIT).map_err(failed)?;
        Feed::verify(&json, &String::from_utf8_lossy(&sig), &self.keys)
    }

    pub fn install(&self, feed: &Feed, progress: &mut dyn FnMut(u64, u64)) -> Result<(), String> {
        let player = self.player.as_deref().filter(|p| p.is_absolute() && p.is_file()).ok_or(tr!(
            "Лаунчер запущен не из SMP.exe: скачайте новую версию с сайта SMP.",
            "The launcher was not started from SMP.exe: download the new version from the SMP site."))?;
        let response = agent().get(&feed.url).call().map_err(crate::versions::request_error)
            .map_err(|e| trf!("Не удалось скачать обновление: {e}", "Could not download the update: {e}"))?;
        replace(player, feed, response.into_body().into_with_config().limit(feed.size + 1).reader(), progress)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    fn feed(version: &str, data: &[u8]) -> Feed {
        Feed { kind: KIND.into(), format: 1, version: version.into(), url: "https://example.org/SMP.exe".into(),
            sha256: hex(&Sha256::digest(data)), size: data.len() as u64, notes: Notes::default() }
    }

    fn player(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("smp-update-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("SMP.exe");
        fs::write(&exe, b"old player").unwrap();
        exe
    }

    #[test]
    fn only_a_signed_newer_feed_is_accepted() {
        let key = SigningKey::from_bytes(&[7; 32]);
        let json = serde_json::to_vec(&feed("0.3.0", b"x")).unwrap();
        let sig = hex(&key.sign(&json).to_bytes());
        let f = Feed::verify(&json, &sig, &[key.verifying_key()]).unwrap();
        assert!(f.newer_than("0.2.9") && !f.newer_than("0.3.0") && !f.newer_than("0.10.0"));
        let tampered = String::from_utf8(json.clone()).unwrap().replace("0.3.0", "9.3.0");
        assert!(Feed::verify(tampered.as_bytes(), &sig, &[key.verifying_key()]).is_err());
        assert!(Feed::verify(&json, &sig, &[SigningKey::from_bytes(&[8; 32]).verifying_key()]).is_err());
        assert!(Feed::verify(&json, &sig, &[]).is_err());
        assert!(Feed::verify(&json, "zz", &[key.verifying_key()]).is_err());
        // A signed release index is not an update feed.
        assert!(Feed::parse(br#"{"format":1,"releases":[]}"#).is_err());
        for bad in [Feed { url: "http://example.org/SMP.exe".into(), ..feed("0.3.0", b"x") }, Feed { kind: "other".into(), ..feed("0.3.0", b"x") },
            Feed { version: "0.3".into(), ..feed("0.3.0", b"x") }, Feed { size: 0, ..feed("0.3.0", b"x") }] {
            assert!(Feed::parse(&serde_json::to_vec(&bad).unwrap()).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_verified_file_replaces_the_player_and_a_wrong_one_does_not() {
        let exe = player("swap");
        let dir = exe.parent().unwrap().to_owned();
        let data = vec![5u8; 700_000];
        let f = feed("0.3.0", &data);
        for wrong in [&data[..600_000], &[6u8; 700_000][..], &[5u8; 700_001][..]] {
            assert!(replace(&exe, &f, wrong, &mut |_, _| {}).is_err());
            assert_eq!(fs::read(&exe).unwrap(), b"old player");
            assert_eq!(fs::read_dir(&dir).unwrap().count(), 1, "a refused update left files");
        }
        let mut last = 0;
        replace(&exe, &f, &data[..], &mut |done, total| { assert_eq!(total, 700_000); last = done; }).unwrap();
        assert_eq!(last, 700_000);
        assert_eq!(fs::read(&exe).unwrap(), data);
        assert_eq!(fs::read(dir.join("SMP.exe.old")).unwrap(), b"old player");
        // A second update in the same session, while the first old copy is still running.
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            let _running = fs::OpenOptions::new().read(true).share_mode(1).open(dir.join("SMP.exe.old")).unwrap();
            replace(&exe, &feed("0.4.0", b"newest"), &b"newest"[..], &mut |_, _| {}).unwrap();
            assert_eq!(fs::read(&exe).unwrap(), b"newest");
            assert!(dir.join("SMP.exe.old1").is_file());
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_updater_without_keys_or_player_refuses() {
        let updater = Updater { url: "https://example.org/launcher.json".into(), keys: vec![], player: None };
        assert!(!updater.configured() && updater.feed().is_err());
        assert!(updater.install(&feed("0.3.0", b"x"), &mut |_, _| {}).is_err());
    }
}
