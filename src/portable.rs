//! A portable 6mp.pro player can supply a missing SMP client when the build
//! has no release index. The signed executable stays in memory and is never run.
use crate::i18n::{tr, trf};
use crate::updates::{verified_copy, Feed, Updater};
use crate::versions::{agent, key, Line, Store, Version};
use std::io::Read;

pub const URL: &str = "https://6mp.pro/updates/launcher.json";
// Official launcher update verification key distributed with SMP Setup 0.3.7.
// CLI keys for development feeds must never authorize this channel.
const PUBLIC_KEY: &str = "71b58ea184280a105824b080b301041be0e69869c69b6684431bcafbcb309497";
const MAX_PORTABLE: u64 = 256 << 20;

pub fn install(store: &Store, line: Line, progress: &dyn Fn(String)) -> Result<Version, String> {
    let official = Updater {
        url: URL.into(),
        keys: vec![key(PUBLIC_KEY).expect("official update key")],
        player: None,
    };
    progress(trf!("Поиск комплекта SMP {line}…", "Looking for the SMP {line} bundle…"));
    let feed = official.feed()?;
    if !feed.url.starts_with("https://6mp.pro/") || feed.size > MAX_PORTABLE {
        return Err(tr!("Адрес или размер комплекта SMP не поддерживается.",
            "The SMP bundle address or size is unsupported.").into());
    }
    let response = agent().get(&feed.url).call().map_err(crate::versions::request_error)
        .map_err(|e| trf!("Не удалось загрузить комплект SMP {line}: {e}", "Could not download the SMP {line} bundle: {e}"))?;
    let body = response.into_body().into_with_config().limit(feed.size + 1).reader();
    install_body(store, line, &feed, body, progress)
}

fn install_body(store: &Store, line: Line, feed: &Feed, body: impl Read, progress: &dyn Fn(String)) -> Result<Version, String> {
    let mut portable = Vec::new();
    portable.try_reserve_exact(feed.size as usize).map_err(|_| tr!("Недостаточно памяти для комплекта SMP.",
        "Not enough memory for the SMP bundle."))?;
    let file = crate::download::Package::Launcher.label(&feed.url, &feed.version, feed.size);
    let mut report = crate::download::progress(|percent| {
        progress(trf!("Загрузка комплекта SMP {line} · {file} · {percent}%",
            "Downloading the SMP {line} bundle · {file} · {percent}%"));
    });
    verified_copy(feed, body, &mut portable, &mut report)?;
    let zip = resource(&portable).ok_or(tr!("В проверенном файле нет архива клиента SMP.",
        "The verified file does not contain an SMP client archive."))?;
    progress(trf!("Проверка и установка SMP {line}…", "Checking and installing SMP {line}…"));
    store.install_client(line, zip)
}

/// PortableLauncher.cs embeds client.zip as the first managed resource. Its
/// little-endian length excludes the PE trailer and any nested ZIPs in the
/// player. Do not locate the end by searching for the first ZIP footer.
fn resource(player: &[u8]) -> Option<&[u8]> {
    if !player.starts_with(b"MZ") { return None; }
    let header = &player[..player.len().min(1 << 20)];
    let start = header.windows(4).position(|p| p == b"PK\x03\x04")?;
    let size = u32::from_le_bytes(player.get(start.checked_sub(4)?..start)?.try_into().ok()?) as usize;
    let zip = player.get(start..start.checked_add(size)?)?;
    let footer = zip.get(size.checked_sub(22)?..)?;
    (footer.starts_with(b"PK\x05\x06") && footer[20..] == [0, 0]).then_some(zip)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::versions::{hex, tests::{bundle, sign, signing_key, temp_dir}};
    use sha2::{Digest, Sha256};
    use std::fs;

    fn wrap(archive: &[u8]) -> Vec<u8> {
        let mut player = b"MZ managed player".to_vec();
        player.extend_from_slice(&(archive.len() as u32).to_le_bytes());
        player.extend_from_slice(archive);
        player.extend_from_slice(b"trailing metadata");
        player
    }

    fn signed(player: &[u8]) -> Feed {
        let data = serde_json::to_vec(&serde_json::json!({
            "format": 1, "kind": "smp-launcher", "version": "0.5.2",
            "url": "https://6mp.pro/downloads/test.exe", "size": player.len(),
            "sha256": hex(&Sha256::digest(player))
        })).unwrap();
        // A valid developer signature must not authorize the production feed.
        assert!(Feed::verify(&data, &sign(&data), &[key(PUBLIC_KEY).unwrap()]).is_err());
        Feed::verify(&data, &sign(&data), &[signing_key().verifying_key()]).unwrap()
    }

    #[test]
    fn only_a_matching_client_is_published() {
        let root = temp_dir("portable");
        let store = Store::new(root.clone());
        let player = wrap(&bundle("0.10.1", &[
            ("smp-launcher.exe", b"launcher"), ("WebView2Loader.dll", b"loader"),
            ("MicrosoftEdgeWebview2Setup.exe", b"setup"), ("releases-url.txt", b"unrelated"),
            ("server-ui/index.html", b"client"),
        ]));
        let feed = signed(&player);
        let line = Line::parse("0.10").unwrap();
        let run = |line, bytes: &[u8]| install_body(&store, line, &feed, bytes, &|_| {});
        let mut altered = player.clone();
        altered[1] ^= 1;
        assert!(run(line, &altered).is_err());
        assert!(run(line, &player[..player.len()-1]).is_err());
        altered.push(0);
        assert!(run(line, &altered).is_err());
        let wrong_line = run(Line::parse("0.9").unwrap(), &player).unwrap_err();
        assert!(wrong_line.contains("0.9") && wrong_line.contains("0.10.1"));
        assert!(!root.exists());
        let messages = std::cell::RefCell::new(Vec::new());
        let v = install_body(&store, line, &feed, player.as_slice(), &|s| messages.borrow_mut().push(s)).unwrap();
        let messages = messages.into_inner();
        assert!(messages[0].contains("test.exe") && messages[0].ends_with("0%"));
        assert!(messages.iter().any(|s| s.contains("test.exe") && s.ends_with("100%")));
        assert!(messages.iter().all(|s| !s.contains("https://")));
        assert_eq!(v.to_string(), "0.10.1");
        assert_eq!(store.installed(), [v]);
        let dir = store.dir(v);
        assert_eq!(fs::read(store.service(v).unwrap().program).unwrap(), b"host");
        assert_eq!(fs::read(dir.join("server-ui/index.html")).unwrap(), b"client");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 3);
        assert!(run(line, &player).is_err(), "never overwrite an existing client");
        assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn malformed_resources_do_not_leave_a_partial_version() {
        let root = temp_dir("portable-invalid");
        let store = Store::new(root.clone());
        let line = Line::parse("0.10").unwrap();
        let mut wrong_size = wrap(&bundle("0.10.0", &[]));
        let start = b"MZ managed player".len();
        wrong_size[start..start+4].copy_from_slice(&u32::MAX.to_le_bytes());
        for player in [wrong_size, b"MZPK\x03\x04".to_vec(), wrap(&bundle("invalid", &[])),
                       wrap(&bundle("0.10.0", &[("../unexpected", b"escape")]))] {
            assert!(install_body(&store, line, &signed(&player), player.as_slice(), &|_| {}).is_err());
            assert!(store.installed().is_empty());
        }
        assert_eq!(fs::read_dir(&root).unwrap().count(), 0);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    #[ignore = "requires a local official package and its signed launcher.json"]
    fn check_local_publication() {
        let root = temp_dir("portable-official");
        let store = Store::new(root.clone());
        let json = crate::versions::unhex(&std::env::var("SMP_TEST_FEED_HEX").unwrap()).unwrap();
        let signature = std::env::var("SMP_TEST_FEED_SIGNATURE").unwrap();
        let feed = Feed::verify(&json, &signature, &[key(PUBLIC_KEY).unwrap()]).unwrap();
        let file = fs::File::open(std::env::var_os("SMP_TEST_PORTABLE").unwrap()).unwrap();
        let line = Line::parse(&std::env::var("SMP_TEST_CLIENT_LINE").unwrap()).unwrap();
        let v = install_body(&store, line, &feed, file, &|_| {}).unwrap();
        assert_eq!(store.installed(), [v]);
        assert!(store.service(v).is_ok());
        assert!(!store.dir(v).join("smp-launcher.exe").exists());
        println!("Verified the signed launcher {} with SMP {v}", feed.version);
        fs::remove_dir_all(root).unwrap();
    }
}
