#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! SMP Launcher: server browser window. Login, catalog, and game launch logic
//! are handled by the SMP service (see backend.rs); this file contains only the
//! window, favorites, and settings.

mod address;
mod backend;
mod store;
mod versions;

use address::endpoint;
use backend::{Backend, Bridge, Catalog, Hooks, VersionAction, VersionInventory, Versions};
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use store::{Favorite, Store};
use tauri::{AppHandle, Emitter, Manager, State};

const NOTICE: &str = include_str!("../NOTICE-RU.md");
const TLS_FILES: [&str; 3] = ["ca.pem", "cert.pem", "key.pem"];
/// Ed25519 keys (64 hex characters, comma-separated) that sign the SMP release index, set at
/// build time by the SMP owner. Without a key the launcher never downloads a version.
const RELEASE_KEYS: Option<&str> = option_env!("SMP_RELEASE_KEYS");
/// Release index on the SMP site, set at build time; `--releases` overrides it.
const RELEASES_URL: Option<&str> = option_env!("SMP_RELEASES_URL");

/// What SMP service threads need: a window for events, pending login forms, a session.
#[derive(Default)]
struct Shared {
    app: OnceLock<AppHandle>,
    prompts: Mutex<HashMap<u64, mpsc::Sender<Option<(String, u8)>>>>,
    next_prompt: AtomicU64,
    activity: Mutex<Activity>,
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Activity { #[default] Idle, Game, ChangingVersions }

impl Shared {
    fn begin(&self, next: Activity) -> Result<(), String> {
        let mut current = self.activity.lock().unwrap();
        match *current {
            Activity::Game => Err("Дождитесь завершения игры.".into()),
            Activity::ChangingVersions => Err("Дождитесь завершения операции с версиями SMP.".into()),
            Activity::Idle => { *current = next; Ok(()) }
        }
    }

    fn finish(&self, activity: Activity) -> bool {
        let mut current = self.activity.lock().unwrap();
        if *current != activity { return false; }
        *current = Activity::Idle;
        true
    }
}

#[derive(Serialize, Clone)]
struct Prompt {
    id: u64,
    name: String,
    enroll: bool,
}

#[derive(Serialize, Clone)]
struct Progress {
    text: String,
}

#[derive(Serialize, Clone)]
struct Exited {
    code: i64,
    message: String,
}

fn log_path() -> PathBuf {
    data_dir().join("launcher.log")
}

fn data_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir())
        .join("SMP")
}

impl Shared {
    fn hooks(self: &Arc<Self>) -> Hooks {
        let (ask, exit) = (self.clone(), self.clone());
        Hooks {
            ask: Arc::new(move |name, enroll| {
                let app = ask.app.get()?;
                let id = ask.next_prompt.fetch_add(1, Ordering::SeqCst);
                let (tx, rx) = mpsc::channel();
                ask.prompts.lock().unwrap().insert(id, tx);
                if app.emit("credentials", Prompt { id, name: name.to_owned(), enroll }).is_err() {
                    ask.prompts.lock().unwrap().remove(&id);
                    return None;
                }
                rx.recv().ok().flatten()
            }),
            exit: Arc::new(move |code, error| {
                if !exit.finish(Activity::Game) {
                    return; // service restarted without an active session
                }
                let message = match (code, error) {
                    (_, Some(e)) => e,
                    (0, None) => "Сеанс завершён.".into(),
                    (c, None) => format!("Ошибка запуска ({c}). Журнал: {}", log_path().display()),
                };
                if let Some(app) = exit.app.get() {
                    let _ = app.emit("game-exited", Exited { code, message });
                }
            }),
        }
    }
}

struct Launcher {
    store: Mutex<Store>,
    backend: Arc<Backend>,
    shared: Arc<Shared>,
    catalog: Mutex<Option<Catalog>>,
    demo: bool,
}

#[derive(Serialize)]
struct Init {
    nickname: String,
    favorites: Vec<Favorite>,
    resolution: String,
    project: String,
    resolutions: &'static [&'static str],
    demo: bool,
    version: &'static str,
    /// Installed SMP versions, newest first.
    smp: Vec<String>,
}

#[tauri::command]
fn init(state: State<Launcher>) -> Result<Init, String> {
    let store = state.store.lock().unwrap();
    Ok(Init {
        nickname: store
            .setting("nickname")
            .unwrap_or_else(|| std::env::var("SMP_NICKNAME").unwrap_or_default()),
        favorites: store.favorites()?,
        resolution: store.setting("resolution").filter(|s| RESOLUTIONS.contains(&s.as_str())).unwrap_or_else(|| "profile".into()),
        project: store.setting("project").filter(|p| valid_project(p)).unwrap_or_else(|| "cool_fox".into()),
        resolutions: RESOLUTIONS,
        demo: state.demo,
        version: env!("CARGO_PKG_VERSION"),
        smp: state.backend.installed(),
    })
}

#[tauri::command]
async fn listings(state: State<'_, Launcher>) -> Result<Catalog, String> {
    let backend = state.backend.clone();
    let result = tauri::async_runtime::spawn_blocking(move || backend.listings())
        .await
        .map_err(|e| e.to_string())?;
    *state.catalog.lock().unwrap() = result.as_ref().ok().cloned();
    result
}

#[tauri::command]
async fn version_inventory(state: State<'_, Launcher>) -> Result<VersionInventory, String> {
    let backend = state.backend.clone();
    tauri::async_runtime::spawn_blocking(move || Ok(backend.versions()?.inventory()))
        .await.map_err(|e| e.to_string())?
}

#[tauri::command]
async fn change_version(state: State<'_, Launcher>, action: VersionAction, version: String) -> Result<String, String> {
    state.shared.begin(Activity::ChangingVersions)?;
    let backend = state.backend.clone();
    let shared = state.shared.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        backend.versions()?.change(action, &version, &|text| {
            if let Some(app) = shared.app.get() {
                let _ = app.emit("version-progress", Progress { text });
            }
        })
    }).await;
    state.shared.finish(Activity::ChangingVersions);
    result.map_err(|e| e.to_string())?
}

#[tauri::command]
fn add_favorite(state: State<Launcher>, text: String, name: Option<String>) -> Result<String, String> {
    let ep = endpoint(&text)?;
    let name = name.filter(|n| !n.trim().is_empty()).unwrap_or_else(|| ep.address.clone());
    state.store.lock().unwrap().add_favorite(&ep.address, &name)?;
    Ok(ep.address)
}

#[tauri::command]
fn remove_favorite(state: State<Launcher>, address: String) -> Result<(), String> {
    state.store.lock().unwrap().remove_favorite(&address)
}

#[tauri::command]
fn favorites(state: State<Launcher>) -> Result<Vec<Favorite>, String> {
    state.store.lock().unwrap().favorites()
}

#[tauri::command]
fn save_nickname(state: State<Launcher>, nickname: String) -> Result<(), String> {
    state.store.lock().unwrap().save("nickname", nickname.trim())
}

const RESOLUTIONS: &[&str] = &["profile", "640x360", "960x540", "1280x720", "1664x936", "1920x1080", "2560x1440", "3840x2160"];

fn valid_project(project: &str) -> bool {
    matches!(project, "cool_fox" | "hydra" | "darner" | "kemerd" | "neptune")
}

#[tauri::command]
fn save_project(state: State<Launcher>, project: String) -> Result<(), String> {
    if !valid_project(&project) { return Err("Неизвестный загрузчик".into()); }
    state.store.lock().unwrap().save("project", &project)
}

#[tauri::command]
fn save_resolution(state: State<Launcher>, resolution: String) -> Result<(), String> {
    if !RESOLUTIONS.contains(&resolution.as_str()) {
        return Err("Выберите разрешение из списка.".into());
    }
    state.store.lock().unwrap().save("resolution", &resolution)
}

#[tauri::command]
fn notice() -> &'static str {
    NOTICE
}

/// Ответ формы входа. `None` — игрок закрыл форму. Пароль только передаётся дальше.
#[tauri::command]
fn answer_credentials(state: State<Launcher>, id: u64, password: Option<String>, gender: u8) -> Result<(), String> {
    let tx = state.shared.prompts.lock().unwrap().remove(&id).ok_or("Форма входа уже закрыта")?;
    let _ = tx.send(password.map(|p| (p, gender)));
    Ok(())
}

pub fn valid_nickname(nick: &str) -> bool {
    (3..=24).contains(&nick.chars().count()) && nick.chars().all(|c| c.is_alphanumeric() || c == ' ' || c == '_')
}

/// The nickname on a Russian server: a first name and a surname in Cyrillic, one space between
/// them, each from a capital letter, no digits or symbols. For example "Мэтью Болл".
pub fn cyrillic_nickname(nick: &str) -> bool {
    let upper = |c: char| ('А'..='Я').contains(&c) || c == 'Ё';
    let lower = |c: char| ('а'..='я').contains(&c) || c == 'ё';
    let word = |w: &str| {
        let mut chars = w.chars();
        chars.next().is_some_and(upper) && w.chars().count() >= 2 && chars.all(lower)
    };
    let parts: Vec<&str> = nick.split(' ').collect();
    nick.chars().count() <= 24 && parts.len() == 2 && parts.iter().all(|w| word(w))
}

pub const CYRILLIC_NICK_ERROR: &str = "Ник — имя и фамилия кириллицей через пробел, например «Мэтью Болл». \
English-speaking players: please wait a little for the English server to open.";

fn has_tls(dir: &str) -> bool {
    TLS_FILES.iter().all(|f| Path::new(dir).join(f).is_file())
}

/// `Ok(None)` — игрок отменил выбор папки приглашения, ничего не запущено.
#[tauri::command]
async fn connect(state: State<'_, Launcher>, address: String, nickname: String, resolution: Option<String>, project: Option<String>) -> Result<Option<String>, String> {
    let ep = endpoint(&address)?;
    let nickname = nickname.trim().to_owned();
    if !valid_nickname(&nickname) {
        return Err("Введите ник из 3–24 букв, цифр, пробелов или знаков подчёркивания.".into());
    }
    if state.catalog.lock().unwrap().as_ref().is_none_or(|c| c.cyrillic_nicks(&ep.address)) && !cyrillic_nickname(&nickname) {
        return Err(CYRILLIC_NICK_ERROR.into());
    }
    match state.catalog.lock().unwrap().as_ref() {
        Some(catalog) if catalog.banned(&ep.address) => return Err("Этот сервер заблокирован в каталоге SMP.".into()),
        None if !ep.ip.is_loopback() => return Err("Каталог SMP недоступен, действующей копии нет. Можно подключиться к локальному серверу.".into()),
        _ => {}
    }
    let public = std::env::var("SMP_PUBLIC_ENDPOINT").as_deref() == Ok(ep.address.as_str());
    let credentials = if public || ep.ip.is_loopback() {
        None
    } else {
        std::env::var("SMP_CREDENTIALS").ok().filter(|dir| has_tls(dir)).or_else(|| {
            state.store.lock().unwrap().setting(&format!("tls/{}", ep.address)).filter(|dir| has_tls(dir))
        })
    };
    let project = project.or_else(|| state.store.lock().unwrap().setting("project")).unwrap_or_else(|| "cool_fox".into());
    if !valid_project(&project) { return Err("Неизвестный проект запуска".into()); }
    let resolution = {
        let store = state.store.lock().unwrap();
        let selected = resolution.or_else(|| store.setting("resolution")).unwrap_or_else(|| "profile".into());
        if !RESOLUTIONS.contains(&selected.as_str()) {
            return Err("Выберите разрешение из списка.".into());
        }
        store.save("nickname", &nickname)?;
        store.save("resolution", &selected)?;
        store.save("project", &project)?;
        selected
    };
    state.shared.begin(Activity::Game)?;
    let backend = state.backend.clone();
    let line = state.catalog.lock().unwrap().as_ref().and_then(|c| c.line(&ep.address));
    let shared = state.shared.clone();
    let progress = move |text: String| {
        if let Some(app) = shared.app.get() {
            let _ = app.emit("smp-progress", Progress { text });
        }
    };
    let (host, port, nick) = (ep.host.clone(), ep.port, nickname.clone());
    let launched = tauri::async_runtime::spawn_blocking(move || {
        backend.launch(&host, port, &nick, credentials.as_deref(), &resolution, &project, line, &progress)
    })
    .await
    .map_err(|e| e.to_string())
    .and_then(|r| r);
    match launched {
        Err(e) => {
            state.shared.finish(Activity::Game);
            Err(e)
        }
        Ok(Some(notice)) => Ok(Some(format!("Подключение к {} · {notice}", ep.address))),
        Ok(None) => Ok(Some(format!("Подключение к {}…", ep.address))),
    }
}

struct Options {
    host: Option<(String, Vec<String>)>,
    versions: Option<PathBuf>,
    releases: Option<String>,
    keys: Vec<String>,
    database: Option<PathBuf>,
}

const USAGE: &str = "smp-launcher [--database ПУТЬ] [--versions ПАПКА [--releases URL] [--release-key HEX]…]
             [--host ПРОГРАММА [АРГУМЕНТЫ…]]

Без --host и --versions открывается макет: серверы-образцы, без сети и игры.
--versions: папка установленных версий SMP; нужная серверу версия скачивается
  из подписанного каталога --releases (releases.json и releases.json.sig).
--host запускает одну службу SMP; всё после него — её команда.";

fn options() -> Result<Options, String> {
    let mut args = std::env::args().skip(1);
    let mut opts = Options { host: None, versions: None, releases: None, keys: Vec::new(), database: None };
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--database" => opts.database = Some(args.next().ok_or(USAGE)?.into()),
            "--versions" => opts.versions = Some(args.next().ok_or(USAGE)?.into()),
            "--releases" => opts.releases = Some(args.next().ok_or(USAGE)?),
            "--release-key" => opts.keys.push(args.next().ok_or(USAGE)?),
            "--host" => {
                let program = args.next().ok_or(USAGE)?;
                opts.host = Some((program, args.collect()));
                break;
            }
            _ => return Err(USAGE.into()),
        }
    }
    Ok(opts)
}

fn main() {
    let opts = options().unwrap_or_else(|usage| {
        rfd::MessageDialog::new().set_title("SMP Launcher").set_description(usage).show();
        std::process::exit(2)
    });
    let shared = Arc::new(Shared::default());
    let demo = opts.host.is_none() && opts.versions.is_none();
    // The portable EXE holds the same lock for its child's lifetime.
    let portable_store = std::env::var_os("SMP_BUNDLE_ROOT").map(PathBuf::from);
    let _store_lock = opts.versions.as_ref()
        .filter(|root| opts.host.is_none() && portable_store.as_ref() != Some(*root))
        .map(|root| {
            std::fs::create_dir_all(root)?;
            let mut options = std::fs::OpenOptions::new();
            #[cfg(windows)]
            {
                use std::os::windows::fs::OpenOptionsExt;
                options.share_mode(0);
            }
            let lock = options.read(true).write(true).create(true).open(root.with_added_extension("launcher-lock"))?;
            lock.try_lock().map_err(std::io::Error::from)?;
            Ok::<_, std::io::Error>(lock)
        }).transpose().unwrap_or_else(|e| {
            rfd::MessageDialog::new().set_title("SMP Launcher")
                .set_description(format!("Не удалось открыть хранилище версий. Закройте другие окна SMP и повторите. {e}")).show();
            std::process::exit(1)
        });
    let backend = match (opts.host, opts.versions) {
        (Some((program, args)), _) => Backend::Bridge(Bridge::new(program, args, shared.hooks())),
        (None, Some(root)) => {
            let keys = RELEASE_KEYS.unwrap_or("").split(',').map(str::to_owned).chain(opts.keys).filter(|k| !k.trim().is_empty());
            let keys = keys.map(|k| versions::key(&k).ok_or(format!("Неверный ключ подписи версий SMP: {k}"))).collect::<Result<Vec<_>, _>>();
            let keys = keys.unwrap_or_else(|e| {
                rfd::MessageDialog::new().set_title("SMP Launcher").set_description(&e).show();
                std::process::exit(2)
            });
            let url = opts.releases.or(RELEASES_URL.map(str::to_owned)).filter(|u| !u.is_empty());
            let source = url.map(|url| versions::Source { url, keys });
            let bundled = portable_store.as_ref() == Some(&root);
            let mut versions = Versions::new(root, source, shared.hooks());
            if bundled {
                if let (Ok(v), Ok(id)) = (std::env::var("SMP_BUNDLE_VERSION"), std::env::var("SMP_BUNDLE_ID")) {
                    versions = versions.with_bundle(&v, id);
                }
            }
            Backend::Versions(versions)
        }
        (None, None) => Backend::Demo(shared.hooks()),
    };
    // The mock does not touch the real database if no path is specified.
    let store = match (&opts.database, demo) {
        (Some(path), _) => Store::open(path),
        (None, true) => Store::memory(),
        (None, false) => Store::open(&data_dir().join("launcher.sqlite3")),
    };
    let store = store.unwrap_or_else(|e| {
        rfd::MessageDialog::new().set_title("SMP Launcher").set_description(&e).show();
        std::process::exit(1)
    });
    let launcher = Launcher {
        store: Mutex::new(store),
        backend: Arc::new(backend),
        shared: shared.clone(),
        catalog: Mutex::new(None),
        demo,
    };
    tauri::Builder::default()
        .manage(launcher)
        .setup(move |app| {
            let _ = shared.app.set(app.handle().clone());
            if demo {
                if let Some(w) = app.get_webview_window("main") {
                    let _ = w.set_title("SMP — макет интерфейса, без подключения");
                }
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            init, listings, add_favorite, remove_favorite, favorites, save_nickname, save_resolution, save_project, notice,
            answer_credentials, connect, version_inventory, change_version
        ])
        .run(tauri::generate_context!())
        .expect("не удалось открыть окно SMP Launcher");
}

#[cfg(test)]
mod tests {
    use super::{cyrillic_nickname, valid_nickname, Activity, Shared};

    #[test]
    fn version_changes_are_exclusive_with_game_sessions() {
        let shared = Shared::default();
        shared.begin(Activity::Game).unwrap();
        assert!(shared.begin(Activity::ChangingVersions).is_err());
        assert!(shared.finish(Activity::Game));
        shared.begin(Activity::ChangingVersions).unwrap();
        assert!(!shared.finish(Activity::Game));
        assert!(shared.begin(Activity::Game).is_err());
        assert!(shared.begin(Activity::ChangingVersions).is_err());
        assert!(shared.finish(Activity::ChangingVersions));
        shared.begin(Activity::Game).unwrap();
    }

    #[test]
    fn nicknames() {
        for ok in ["Тони", "Tony_Vercetti", "Игрок 42", "abc"] {
            assert!(valid_nickname(ok), "{ok}");
        }
        for bad in ["ab", "!", "Тони!", "a\tb", "x".repeat(25).as_str()] {
            assert!(!valid_nickname(bad), "{bad}");
        }
    }

    #[test]
    fn cyrillic_nicknames() {
        for ok in ["Мэтью Болл", "Анна Смирнова", "Карлос Мендес", "Ёжик Ёлкин"] {
            assert!(cyrillic_nickname(ok) && valid_nickname(ok), "{ok}");
        }
        let bad = ["Matthew Ball", "Мэтью", "мэтью болл", "Мэтью  Болл", " Мэтью Болл", "Мэтью Болл Третий",
            "Мэтью_Болл", "Мэтью Болл1", "Мэтью-Болл", "Мэтью Б", "Мэтью БОЛЛ", "Mэтью Болл", "Константинопольский Константинопольский"];
        for nick in bad {
            assert!(!cyrillic_nickname(nick), "{nick}");
        }
    }
}
