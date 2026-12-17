//! SMP versions. Each SMP version is a whole client bundle (service, game runtime, adapter,
//! panels) installed side by side in `versions/<major.minor.patch>/`. A server requires a
//! compatibility line `major.minor`; patches never change the SDK API, so any patch of the line
//! plays. Versions are downloaded from the release index on the SMP site: `releases.json` plus a
//! detached Ed25519 signature `releases.json.sig`. The launcher trusts only the keys built into
//! it and checks every archive against the size and SHA-256 in the signed index.
//!
//! Choosing a version (`plan`), as agreed with the SMP owner:
//! 1. the installed patch of the line is still in the index: play it;
//! 2. it was removed (for example a vulnerability): download the newest newer patch of the same
//!    line and delete the removed one;
//! 3. no newer patch: play the installed one anyway and warn;
//! 4. nothing installed for the line: download its newest patch.

use crate::i18n::{tr, trf};
use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fmt;
use std::fs;
use std::io::{self, Cursor, Read, Seek, Write};
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

/// File in the root of every version bundle.
pub const MANIFEST: &str = "smp-version.json";
pub const INDEX_LIMIT: u64 = 1 << 20;
pub const SIGNATURE_LIMIT: u64 = 1024;
const MAX_ARCHIVE: u64 = 16 << 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
}

fn number(part: Option<&str>) -> Option<u32> {
    part.filter(|p| !p.is_empty() && p.len() <= 6 && p.bytes().all(|b| b.is_ascii_digit()))?.parse().ok()
}

impl Version {
    /// Exactly `major.minor.patch` in decimal digits.
    pub fn parse(text: &str) -> Option<Version> {
        let mut parts = text.split('.');
        let v = Version { major: number(parts.next())?, minor: number(parts.next())?, patch: number(parts.next())? };
        parts.next().is_none().then_some(v)
    }

    pub fn line(self) -> Line {
        Line { major: self.major, minor: self.minor }
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// Compatibility line `major.minor` that a server requires.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Line {
    pub major: u32,
    pub minor: u32,
}

impl Line {
    /// `0.3` or a full version `0.3.1` (its patch is ignored).
    pub fn parse(text: &str) -> Option<Line> {
        let text = text.trim();
        if let Some(v) = Version::parse(text) {
            return Some(v.line());
        }
        let mut parts = text.split('.');
        let line = Line { major: number(parts.next())?, minor: number(parts.next())? };
        parts.next().is_none().then_some(line)
    }

    pub fn holds(self, v: Version) -> bool {
        v.line() == self
    }
}

impl fmt::Display for Line {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}.{}", self.major, self.minor)
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
pub struct Release {
    pub version: String,
    pub url: String,
    pub sha256: String,
    pub size: u64,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct IndexFile {
    pub format: u32,
    pub releases: Vec<Release>,
}

/// Releases that the SMP site offers now, newest first.
#[derive(Debug, Clone, Default)]
pub struct Index {
    pub releases: Vec<(Version, Release)>,
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn unhex(text: &str) -> Option<Vec<u8>> {
    let text = text.trim();
    if !text.len().is_multiple_of(2) || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(&text[i..i + 2], 16).ok()).collect()
}

/// Public key as 64 hex characters.
pub fn key(text: &str) -> Option<VerifyingKey> {
    let bytes: [u8; 32] = unhex(text)?.try_into().ok()?;
    VerifyingKey::from_bytes(&bytes).ok()
}

/// Archives come over HTTPS; plain HTTP only from this computer (tests, a local mirror).
pub fn allowed_url(url: &str) -> bool {
    url.starts_with("https://") || url.starts_with("http://127.0.0.1:") || url.starts_with("http://localhost:")
}

impl Index {
    /// Checks `json` against the detached signature (128 hex characters) with one of `keys`,
    /// then reads it. Nothing unsigned is ever parsed.
    pub fn verify(json: &[u8], signature: &str, keys: &[VerifyingKey]) -> Result<Index, String> {
        let sig: [u8; 64] = unhex(signature)
            .and_then(|b| b.try_into().ok())
            .ok_or(tr!("Подпись каталога версий SMP повреждена.", "The SMP version catalog signature is damaged."))?;
        let sig = Signature::from_bytes(&sig);
        if keys.is_empty() {
            return Err(tr!("В лаунчер не встроен ключ подписи версий SMP: загрузка версий отключена.", "This launcher has no SMP release signing key: version downloads are off.").into());
        }
        if !keys.iter().any(|k| k.verify(json, &sig).is_ok()) {
            return Err(tr!("Каталог версий SMP не прошёл проверку подписи.", "The SMP version catalog failed the signature check.").into());
        }
        Index::parse(json)
    }

    /// Entries with a bad version, URL, hash or size are skipped; duplicates keep the first.
    pub fn parse(json: &[u8]) -> Result<Index, String> {
        let file: IndexFile = serde_json::from_slice(json).map_err(|_| tr!("Каталог версий SMP повреждён.", "The SMP version catalog is damaged.").to_string())?;
        if file.format != 1 {
            return Err(tr!("Каталог версий SMP новее этого лаунчера: обновите SMP Launcher.", "The SMP version catalog is newer than this launcher: update SMP Launcher.").into());
        }
        let mut releases: Vec<(Version, Release)> = Vec::new();
        for r in file.releases {
            let Some(v) = Version::parse(&r.version) else { continue };
            let hash_ok = r.sha256.len() == 64 && r.sha256.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
            if !hash_ok || r.size == 0 || r.size > MAX_ARCHIVE || !allowed_url(&r.url) || releases.iter().any(|(x, _)| *x == v) {
                continue;
            }
            releases.push((v, r));
        }
        releases.sort_by_key(|(v, _)| std::cmp::Reverse(*v));
        Ok(Index { releases })
    }

    pub fn get(&self, v: Version) -> Option<&Release> {
        self.releases.iter().find(|(x, _)| *x == v).map(|(_, r)| r)
    }

    pub fn newest(&self, line: Line, above: Option<Version>) -> Option<Version> {
        self.releases.iter().map(|(v, _)| *v).filter(|v| line.holds(*v) && above.is_none_or(|a| *v > a)).max()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Plan {
    /// Installed and still offered.
    Use(Version),
    /// Installed, removed from the index, and no newer patch exists: play it anyway.
    UseRevoked(Version),
    /// The index could not be read: play what is installed.
    UseOffline(Version),
    /// Download `release`; afterwards delete `replace` (a removed patch).
    Install { release: Version, replace: Option<Version> },
    /// Not installed and not offered (or offline).
    Missing,
}

pub fn plan(line: Line, installed: &[Version], index: Option<&Index>) -> Plan {
    let have = installed.iter().copied().filter(|v| line.holds(*v)).max();
    let Some(index) = index else {
        return have.map_or(Plan::Missing, Plan::UseOffline);
    };
    match have {
        Some(v) if index.get(v).is_some() => Plan::Use(v),
        Some(v) => match index.newest(line, Some(v)) {
            Some(next) => Plan::Install { release: next, replace: Some(v) },
            None => Plan::UseRevoked(v),
        },
        None => index.newest(line, None).map_or(Plan::Missing, |r| Plan::Install { release: r, replace: None }),
    }
}

/// `smp-version.json`: the version and the SMP service command relative to the bundle.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
pub struct Manifest {
    pub version: String,
    pub service: Vec<String>,
}

/// A path inside the bundle: relative, no `..`, no drive.
fn inside(root: &Path, relative: &str) -> Option<PathBuf> {
    let p = Path::new(relative);
    p.components().all(|c| matches!(c, Component::Normal(_))).then(|| root.join(p))
}

pub struct Service {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub dir: PathBuf,
}

/// Installed versions under one folder.
pub struct Store {
    root: PathBuf,
}

impl Store {
    pub fn new(root: PathBuf) -> Store {
        Store { root }
    }

    pub fn dir(&self, v: Version) -> PathBuf {
        self.root.join(v.to_string())
    }

    pub fn restore_bundle_on_restart(&self, id: &str) -> Result<(), String> {
        let marker = self.root.join(format!(".omit-bundle-{id}"));
        match fs::remove_file(marker) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(trf!("Не удалось запланировать восстановление: {e}", "Could not schedule the restore: {e}")),
        }
    }

    pub fn omitted_bundle(&self, id: &str) -> bool {
        self.root.join(format!(".omit-bundle-{id}")).is_file()
    }

    fn manifest(dir: &Path) -> Option<Manifest> {
        serde_json::from_slice(&fs::read(dir.join(MANIFEST)).ok()?).ok()
    }

    /// Valid bundles only: the folder name, the manifest version and the service file agree.
    pub fn installed(&self) -> Vec<Version> {
        let mut out: Vec<Version> = fs::read_dir(&self.root)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let v = Version::parse(e.file_name().to_str()?)?;
                if self.marker(v).exists() {
                    return None; // being deleted
                }
                self.service(v).ok().map(|_| v)
            })
            .collect();
        out.sort_by(|a, b| b.cmp(a));
        out
    }

    pub fn service(&self, v: Version) -> Result<Service, String> {
        Self::service_in(self.dir(v), v)
    }

    fn service_in(dir: PathBuf, v: Version) -> Result<Service, String> {
        let broken = || trf!("Версия SMP {v} установлена не полностью.", "SMP {v} is not fully installed.");
        let m = Self::manifest(&dir).ok_or_else(broken)?;
        if Version::parse(&m.version) != Some(v) {
            return Err(broken());
        }
        let (program, args) = m.service.split_first().ok_or_else(broken)?;
        let program = inside(&dir, program).filter(|p| p.is_file()).ok_or_else(broken)?;
        Ok(Service { program, args: args.to_vec(), dir })
    }

    /// Streams the archive to disk while hashing it, checks size and SHA-256 against the signed
    /// index entry, unpacks it next to the other versions and only then makes it visible.
    pub fn install(&self, v: Version, release: &Release, mut archive: impl Read, progress: &mut dyn FnMut(u64, u64)) -> Result<(), String> {
        if self.marker(v).exists() {
            return Err(trf!("SMP {v} ожидает удаления. Перезапустите лаунчер и повторите установку.", "SMP {v} is waiting to be removed. Restart the launcher and install it again."));
        }
        fs::create_dir_all(&self.root).map_err(|e| trf!("Нет доступа к папке версий SMP: {e}", "No access to the SMP versions folder: {e}"))?;
        let zip_path = self.root.join(format!(".download-{v}.zip"));
        let staging = self.root.join(format!(".staging-{v}"));
        let result = (|| {
            let mut file = fs::File::create(&zip_path).map_err(|e| trf!("Не удалось сохранить SMP {v}: {e}", "Could not save SMP {v}: {e}"))?;
            let mut hash = Sha256::new();
            let mut buf = vec![0u8; 1 << 16];
            let mut done = 0u64;
            loop {
                let n = archive.read(&mut buf).map_err(|e| trf!("Загрузка SMP {v} прервалась: {e}", "The SMP {v} download was interrupted: {e}"))?;
                if n == 0 {
                    break;
                }
                done += n as u64;
                if done > release.size {
                    return Err(trf!("Архив SMP {v} больше заявленного в каталоге.", "The SMP {v} archive is larger than the catalog says."));
                }
                hash.update(&buf[..n]);
                file.write_all(&buf[..n]).map_err(|e| trf!("Не удалось сохранить SMP {v}: {e}", "Could not save SMP {v}: {e}"))?;
                progress(done, release.size);
            }
            file.flush().map_err(|e| e.to_string())?;
            drop(file);
            if done != release.size || hex(&hash.finalize()) != release.sha256 {
                return Err(trf!("Архив SMP {v} не совпадает с каталогом версий: файл повреждён или подменён.", "The SMP {v} archive does not match the version catalog: the file is damaged or replaced."));
            }
            let _ = fs::remove_dir_all(&staging);
            let file = fs::File::open(&zip_path).map_err(|e| e.to_string())?;
            let zip = zip::ZipArchive::new(file).map_err(|e| trf!("Не удалось открыть архив SMP {v}: {e}", "Could not open the SMP {v} archive: {e}"))?;
            self.extract(v, zip, &staging, Archive::Release)
        })();
        let _ = fs::remove_file(&zip_path);
        let _ = fs::remove_dir_all(&staging);
        result
    }

    /// Only call after verifying the entire signed portable file. Its launcher
    /// version and the embedded client version have independent numbering.
    pub fn install_client(&self, line: Line, archive: &[u8]) -> Result<Version, String> {
        let invalid = || tr!("В комплекте SMP нет корректного манифеста клиента.",
            "The SMP bundle does not contain a valid client manifest.").to_owned();
        let mut zip = zip::ZipArchive::new(Cursor::new(archive)).map_err(|_| invalid())?;
        let manifest: Manifest = {
            let entry = zip.by_name(MANIFEST).map_err(|_| invalid())?;
            if entry.size() > INDEX_LIMIT { return Err(invalid()); }
            serde_json::from_reader(entry).map_err(|_| invalid())?
        };
        let v = Version::parse(&manifest.version).ok_or_else(invalid)?;
        if !line.holds(v) {
            return Err(trf!("Серверу нужна SMP {line}. На сайте доступен комплект с SMP {v}.",
                "The server needs SMP {line}. The site offers a bundle with SMP {v}."));
        }
        if self.marker(v).exists() || self.dir(v).exists() {
            return Err(trf!("Папка SMP {v} уже занята. Проверьте версии SMP в настройках.",
                "The SMP {v} directory is in use. Check SMP versions in settings."));
        }
        fs::create_dir_all(&self.root).map_err(|e| e.to_string())?;
        let staging = self.root.join(format!(".client-{v}-{}", std::process::id()));
        fs::create_dir(&staging).map_err(|e| e.to_string())?;
        let result = self.extract(v, zip, &staging, Archive::PortableClient);
        let _ = fs::remove_dir_all(&staging);
        result.map(|_| v)
    }

    fn extract<R: Read + Seek>(&self, v: Version, zip: zip::ZipArchive<R>, staging: &Path, kind: Archive) -> Result<(), String> {
        unpack(zip, staging, kind).map_err(|e| trf!("Не удалось распаковать SMP {v}: {e}", "Could not unpack SMP {v}: {e}"))?;
        let m = Self::manifest(staging).ok_or_else(|| trf!("В архиве SMP {v} нет {MANIFEST}.", "The SMP {v} archive has no {MANIFEST}."))?;
        if Version::parse(&m.version) != Some(v) {
            return Err(trf!("Архив SMP {v} содержит версию {}.", "The SMP {v} archive contains version {}.", m.version));
        }
        Self::service_in(staging.to_owned(), v)?;
        let target = self.dir(v);
        if kind == Archive::Release && target.exists() {
            fs::remove_dir_all(&target).map_err(|e| trf!("Старая копия SMP {v} занята: {e}", "The old copy of SMP {v} is in use: {e}"))?;
        }
        fs::rename(staging, &target).map_err(|e| trf!("Не удалось установить SMP {v}: {e}", "Could not install SMP {v}: {e}"))
    }

    fn marker(&self, v: Version) -> PathBuf {
        self.root.join(format!(".remove-{v}"))
    }

    /// Deletes a version. A service that was just stopped may hold its files for a moment, so it
    /// retries; if the folder is still busy, the version is marked: it no longer counts as
    /// installed and `cleanup` deletes it on the next start. `Ok(false)` means "marked".
    pub fn remove(&self, v: Version) -> Result<bool, String> {
        // The portable EXE should not reinstall a bundle the player removed or updated.
        if let Ok(id) = fs::read_to_string(self.dir(v).join(".bundle-id")) {
            let id = id.trim();
            if id.len() == 16 && id.bytes().all(|b| b.is_ascii_hexdigit()) {
                fs::write(self.root.join(format!(".omit-bundle-{id}")), b"")
                    .map_err(|e| trf!("Не удалось сохранить выбор версии: {e}", "Could not save the version choice: {e}"))?;
            }
        }
        for attempt in 0..10 {
            match fs::remove_dir_all(self.dir(v)) {
                Ok(()) => return Ok(true),
                Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(true),
                Err(_) if attempt < 9 => std::thread::sleep(Duration::from_millis(300)),
                Err(_) => {}
            }
        }
        fs::write(self.marker(v), b"").map_err(|e| trf!("Не удалось удалить SMP {v}: {e}", "Could not remove SMP {v}: {e}"))?;
        Ok(false)
    }

    /// Finishes deletions that were postponed because the folder was busy.
    pub fn cleanup(&self) {
        for entry in fs::read_dir(&self.root).into_iter().flatten().flatten() {
            let name = entry.file_name();
            let Some(v) = name.to_str().and_then(|n| n.strip_prefix(".remove-")).and_then(Version::parse) else { continue };
            let gone = match fs::remove_dir_all(self.dir(v)) {
                Ok(()) => true,
                Err(e) => e.kind() == io::ErrorKind::NotFound,
            };
            if gone {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Archive { Release, PortableClient }

fn unpack<R: Read + Seek>(mut zip: zip::ZipArchive<R>, to: &Path, kind: Archive) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(io::Error::other)?;
        // enclosed_name rejects absolute paths and `..`: nothing lands outside the folder.
        let name = entry.enclosed_name().ok_or_else(|| io::Error::other(tr!("недопустимый путь в архиве", "invalid path in the archive")))?;
        if kind == Archive::PortableClient {
            // These belong to the outer Windows player, never to its service.
            if !name.components().all(|c| matches!(c, Component::Normal(_))) {
                return Err(io::Error::other(tr!("Недопустимый путь клиента", "Invalid client path")));
            }
            let file = name.file_name().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
            if matches!(file.as_str(), "smp-launcher.exe" | "webview2loader.dll" | "microsoftedgewebview2setup.exe"
                | "releases-url.txt" | ".bundle-id") { continue; }
        }
        let path = to.join(name);
        if entry.is_dir() {
            fs::create_dir_all(&path)?;
            continue;
        }
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        io::copy(&mut entry, &mut fs::File::create_new(&path)?)?;
    }
    Ok(())
}

/// The release index on the SMP site and the keys it must be signed with.
#[derive(Clone)]
pub struct Source {
    pub url: String,
    pub keys: Vec<VerifyingKey>,
}

pub fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(10)))
        .timeout_recv_response(Some(Duration::from_secs(20)))
        .build()
        .new_agent()
}

/// HTTP library errors can include the request URI or a redirect with credentials.
pub fn request_error(error: ureq::Error) -> String {
    match error {
        ureq::Error::StatusCode(code) => format!("HTTP {code}"),
        ureq::Error::Timeout(_) => tr!("Время ожидания истекло.", "Request timed out.").into(),
        ureq::Error::HostNotFound => tr!("Сервер не найден.", "Server not found.").into(),
        ureq::Error::TooManyRedirects => tr!("Слишком много перенаправлений.", "Too many redirects.").into(),
        ureq::Error::BadUri(_) => tr!("Некорректный адрес.", "Invalid address.").into(),
        _ => tr!("Ошибка сетевого запроса.", "Network request failed.").into(),
    }
}

pub fn fetch(url: &str, limit: u64) -> Result<Vec<u8>, String> {
    let response = agent().get(url).call().map_err(request_error)?;
    response.into_body().into_with_config().limit(limit).read_to_vec().map_err(request_error)
}

impl Source {
    pub fn index(&self) -> Result<Index, String> {
        if self.keys.is_empty() {
            return Err(tr!("В лаунчер не встроен ключ подписи версий SMP: загрузка версий отключена.", "This launcher has no SMP release signing key: version downloads are off.").into());
        }
        if !allowed_url(&self.url) {
            return Err(tr!("Адрес каталога версий SMP должен начинаться с https://.", "The SMP version catalog address must start with https://.").into());
        }
        let unreachable = |e: String| trf!("Каталог версий SMP недоступен: {e}", "The SMP version catalog is unavailable: {e}");
        let json = fetch(&self.url, INDEX_LIMIT).map_err(unreachable)?;
        let sig = fetch(&format!("{}.sig", self.url), SIGNATURE_LIMIT).map_err(unreachable)?;
        Index::verify(&json, &String::from_utf8_lossy(&sig), &self.keys)
    }

    /// The archive body, read by `Store::install` (which enforces the size).
    pub fn download(&self, release: &Release) -> Result<impl Read + use<>, String> {
        let response = agent().get(&release.url).call().map_err(request_error)
            .map_err(|e| trf!("Не удалось скачать SMP {}: {e}", "Could not download SMP {}: {e}", release.version))?;
        Ok(response.into_body().into_with_config().limit(release.size + 1).reader())
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    fn v(text: &str) -> Version {
        Version::parse(text).unwrap()
    }

    pub fn signing_key() -> SigningKey {
        SigningKey::from_bytes(&[7u8; 32])
    }

    pub fn sign(json: &[u8]) -> String {
        hex(&signing_key().sign(json).to_bytes())
    }

    fn index(versions: &[&str]) -> Index {
        let releases = versions
            .iter()
            .map(|x| Release { version: x.to_string(), url: format!("https://smp.example/{x}.zip"), sha256: "0".repeat(64), size: 1 })
            .collect();
        let json = serde_json::to_vec(&IndexFile { format: 1, releases }).unwrap();
        Index::parse(&json).unwrap()
    }

    #[test]
    fn versions_and_lines() {
        assert_eq!(v("0.3.12"), Version { major: 0, minor: 3, patch: 12 });
        for bad in ["0.3", "0.3.1.2", "0.3.x", "", "0..1", "-1.0.0", "0.3.1 "] {
            assert!(Version::parse(bad).is_none(), "{bad}");
        }
        assert!(v("0.10.0") > v("0.9.9"));
        assert_eq!(Line::parse("0.3"), Some(Line { major: 0, minor: 3 }));
        assert_eq!(Line::parse("0.3.7"), Some(Line { major: 0, minor: 3 }));
        assert!(Line::parse("0").is_none() && Line::parse("a.b").is_none());
        assert_eq!(Line::parse("1.2").unwrap().to_string(), "1.2");
    }

    #[test]
    fn plan_follows_the_owner_rules() {
        let line = Line::parse("0.3").unwrap();
        let idx = index(&["0.3.1", "0.3.2", "0.4.0"]);
        // Installed and offered.
        assert_eq!(plan(line, &[v("0.3.1")], Some(&idx)), Plan::Use(v("0.3.1")));
        // The newest installed patch of the line is the one considered.
        assert_eq!(plan(line, &[v("0.3.1"), v("0.3.2"), v("0.4.0")], Some(&idx)), Plan::Use(v("0.3.2")));
        // Removed patch: the newer one replaces it.
        let fixed = index(&["0.3.2", "0.4.0"]);
        assert_eq!(plan(line, &[v("0.3.1")], Some(&fixed)), Plan::Install { release: v("0.3.2"), replace: Some(v("0.3.1")) });
        // Removed with no newer patch (an older one does not count): play it anyway.
        let none = index(&["0.3.0", "0.4.0"]);
        assert_eq!(plan(line, &[v("0.3.1")], Some(&none)), Plan::UseRevoked(v("0.3.1")));
        // Nothing installed: newest patch of the line.
        assert_eq!(plan(line, &[v("0.4.0")], Some(&idx)), Plan::Install { release: v("0.3.2"), replace: None });
        assert_eq!(plan(Line::parse("0.5").unwrap(), &[v("0.4.0")], Some(&idx)), Plan::Missing);
        // Offline.
        assert_eq!(plan(line, &[v("0.3.1")], None), Plan::UseOffline(v("0.3.1")));
        assert_eq!(plan(line, &[], None), Plan::Missing);
    }

    #[test]
    fn index_signature_and_entries() {
        let json = serde_json::json!({"format": 1, "releases": [
            {"version": "0.3.1", "url": "https://smp.example/a.zip", "sha256": "a".repeat(64), "size": 10},
            {"version": "0.3.2", "url": "http://evil.example/b.zip", "sha256": "a".repeat(64), "size": 10},
            {"version": "0.3.3", "url": "https://smp.example/c.zip", "sha256": "A".repeat(64), "size": 10},
            {"version": "bad", "url": "https://smp.example/d.zip", "sha256": "a".repeat(64), "size": 10},
            {"version": "0.3.1", "url": "https://smp.example/dup.zip", "sha256": "b".repeat(64), "size": 10},
            {"version": "0.2.9", "url": "http://127.0.0.1:8080/e.zip", "sha256": "c".repeat(64), "size": 10},
        ]})
        .to_string();
        let keys = [signing_key().verifying_key()];
        let idx = Index::verify(json.as_bytes(), &sign(json.as_bytes()), &keys).unwrap();
        let got: Vec<String> = idx.releases.iter().map(|(v, r)| format!("{v} {}", r.url)).collect();
        assert_eq!(got, ["0.3.1 https://smp.example/a.zip", "0.2.9 http://127.0.0.1:8080/e.zip"]);
        // Tampered body, wrong key, garbage signature, no keys.
        let tampered = json.replace("a.zip", "x.zip");
        assert!(Index::verify(tampered.as_bytes(), &sign(json.as_bytes()), &keys).unwrap_err().contains("подписи"));
        let other = SigningKey::from_bytes(&[9u8; 32]).verifying_key();
        assert!(Index::verify(json.as_bytes(), &sign(json.as_bytes()), &[other]).is_err());
        assert!(Index::verify(json.as_bytes(), "zz", &keys).unwrap_err().contains("повреждена"));
        assert!(Index::verify(json.as_bytes(), &sign(json.as_bytes()), &[]).unwrap_err().contains("ключ"));
        assert!(Index::parse(br#"{"format":2,"releases":[]}"#).unwrap_err().contains("новее"));
        assert_eq!(key(&hex(signing_key().verifying_key().as_bytes())), Some(keys[0]));
        assert!(key("12").is_none());
    }

    /// A bundle archive with a manifest and a service file.
    pub fn bundle(version: &str, extra: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = io::Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut out);
            let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
            let manifest = serde_json::json!({"version": version, "service": ["python/SMP-Host.exe", "catalog"]});
            zip.start_file(MANIFEST, opts).unwrap();
            zip.write_all(manifest.to_string().as_bytes()).unwrap();
            zip.start_file("python/SMP-Host.exe", opts).unwrap();
            zip.write_all(b"host").unwrap();
            for (name, data) in extra {
                zip.start_file(*name, opts).unwrap();
                zip.write_all(data).unwrap();
            }
            zip.finish().unwrap();
        }
        out.into_inner()
    }

    pub fn release_for(version: &str, data: &[u8], url: &str) -> Release {
        Release { version: version.into(), url: url.into(), sha256: hex(&Sha256::digest(data)), size: data.len() as u64 }
    }

    pub fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("smp-versions-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn install_checks_hash_manifest_and_paths() {
        let root = temp_dir("install");
        let store = Store::new(root.clone());
        assert!(store.installed().is_empty());
        let data = bundle("0.3.1", &[("server-ui/rp_admin/index.html", b"<html>")]);
        let rel = release_for("0.3.1", &data, "https://smp.example/0.3.1.zip");
        let mut seen = 0;
        store.install(v("0.3.1"), &rel, &data[..], &mut |done, total| {
            assert_eq!(total, data.len() as u64);
            seen = done;
        })
        .unwrap();
        assert_eq!(seen, data.len() as u64);
        assert_eq!(store.installed(), [v("0.3.1")]);
        let service = store.service(v("0.3.1")).unwrap();
        assert!(service.program.ends_with("python/SMP-Host.exe") && service.args == ["catalog"]);
        assert!(root.join("0.3.1/server-ui/rp_admin/index.html").is_file());

        // Corrupted download: nothing is installed and no temporary files stay.
        let mut bad = data.clone();
        bad[40] ^= 1;
        let err = store.install(v("0.3.2"), &release_for("0.3.2", &data, "https://x/"), &bad[..], &mut |_, _| {}).unwrap_err();
        assert!(err.contains("не совпадает"), "{err}");
        let longer = [data.clone(), vec![0]].concat();
        assert!(store.install(v("0.3.2"), &rel, &longer[..], &mut |_, _| {}).unwrap_err().contains("больше"));
        // The manifest must name the same version.
        let wrong = bundle("0.3.9", &[]);
        assert!(store.install(v("0.3.2"), &release_for("0.3.2", &wrong, "https://x/"), &wrong[..], &mut |_, _| {}).unwrap_err().contains("0.3.9"));
        // A path outside the bundle is refused.
        let escape = bundle("0.3.2", &[("../escape.txt", b"x")]);
        assert!(store.install(v("0.3.2"), &release_for("0.3.2", &escape, "https://x/"), &escape[..], &mut |_, _| {}).is_err());
        assert!(!root.join("escape.txt").exists() && !root.parent().unwrap().join("escape.txt").exists());
        // A service path that leaves the bundle makes the version invalid.
        fs::create_dir_all(root.join("0.4.0")).unwrap();
        fs::write(root.join("0.4.0").join(MANIFEST), r#"{"version":"0.4.0","service":["../0.3.1/python/SMP-Host.exe"]}"#).unwrap();
        assert_eq!(store.installed(), [v("0.3.1")]);
        let leftovers: Vec<_> = fs::read_dir(&root).unwrap().flatten().map(|e| e.file_name()).filter(|n| n.to_string_lossy().starts_with('.')).collect();
        assert!(leftovers.is_empty(), "{leftovers:?}");
        // A busy folder is marked, no longer installed, and deleted by the next cleanup.
        #[cfg(windows)]
        let busy = {
            use std::os::windows::fs::OpenOptionsExt;
            fs::OpenOptions::new().read(true).share_mode(0).open(root.join("0.3.1/python/SMP-Host.exe")).unwrap()
        };
        #[cfg(not(windows))]
        let busy = ();
        if cfg!(windows) {
            assert_eq!(store.remove(v("0.3.1")), Ok(false));
            assert!(store.installed().is_empty() && root.join("0.3.1").exists());
        }
        drop(busy);
        store.cleanup();
        assert!(!root.join("0.3.1").exists() && !root.join(".remove-0.3.1").exists());
        assert_eq!(store.remove(v("0.3.1")), Ok(true));
        let _ = fs::remove_dir_all(&root);
    }
}
