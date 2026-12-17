#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! SMP Launcher: server browser window. Login, catalog, and game launch logic
//! are handled by the SMP service (see backend.rs); this file contains only the
//! window, favorites, and settings.

mod address;
mod backend;
mod download;
mod engines;
mod flags;
mod i18n;
mod portable;
mod reports;
mod store;
mod updates;
mod versions;

use address::endpoint;
use i18n::{tr, trf};
use engines::{Engines, ShaderHeap};
use backend::{Backend, Bridge, Catalog, Hooks, Online, VersionAction, VersionInventory, Versions};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use store::{Favorite, Store};
use tauri::{AppHandle, Emitter, Manager, State};
use updates::{Feed, Notes, Updater};

const NOTICE: &str = include_str!("../NOTICE-RU.md");
const TLS_FILES: [&str; 3] = ["ca.pem", "cert.pem", "key.pem"];
/// Ed25519 keys (64 hex characters, comma-separated) that sign the SMP release index, set at
/// build time by the SMP owner. Without a key the launcher never downloads a version.
const RELEASE_KEYS: Option<&str> = option_env!("SMP_RELEASE_KEYS");
/// Release index on the SMP site, set at build time; `--releases` overrides it.
const RELEASES_URL: Option<&str> = option_env!("SMP_RELEASES_URL");
/// Keys (as above) that sign updates of the launcher itself, and the address of the update feed.
const UPDATE_KEYS: Option<&str> = option_env!("SMP_UPDATE_KEYS");
const UPDATE_URL: Option<&str> = option_env!("SMP_UPDATE_URL");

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
            Activity::Game => Err(tr!("Дождитесь завершения игры.", "Wait until the game ends.").into()),
            Activity::ChangingVersions => Err(tr!("Дождитесь завершения операции с версиями SMP.", "Wait until the SMP version change finishes.").into()),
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
                    (0, None) => tr!("Сеанс завершён.", "Session ended.").into(),
                    (c, None) => trf!("Ошибка запуска ({c}). Журнал: {}", "Launch failed ({c}). Log: {}", log_path().display()),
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
    engines: Mutex<Engines>,
    /// `None` in the mockup: nothing is written.
    engines_path: Option<PathBuf>,
    /// Folder of the runtimes' flags files; `None` in the mockup.
    flags_dir: Option<PathBuf>,
    updater: Updater,
    /// Version that already replaced SMP.exe in this run; it starts after a restart.
    updated: Mutex<Option<String>>,
    /// Held while an update downloads, so a second click cannot start another one.
    updating: Arc<Mutex<()>>,
}

/// What the window shows about updates.
#[derive(Serialize)]
struct UpdateStatus {
    /// A newer launcher than this one, not installed yet.
    available: Option<Available>,
    /// Already in place of SMP.exe, waiting for a restart.
    installed: Option<String>,
}

#[derive(Serialize)]
struct Available {
    version: String,
    notes: Notes,
    size: u64,
    /// This exact file was installed before and the launcher is still older: do not repeat it
    /// automatically (the published file does not contain the announced version).
    tried: bool,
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
    /// Interface language: "ru" or "en".
    lang: &'static str,
    /// One of UPDATE_MODES.
    update_mode: String,
    /// This build knows where its updates come from.
    updates: bool,
    /// Chosen options of the runtimes, and all the options there are.
    engines: Engines,
    engine_options: &'static [(&'static str, &'static [(&'static str, &'static [&'static str])])],
    /// The player's own flags of the runtimes that take them.
    engine_flags: BTreeMap<&'static str, flags::Flags>,
    /// The player chose to send crash reports without being asked.
    report_always: bool,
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
        project: preferred_project(store.setting("project")),
        resolutions: RESOLUTIONS,
        demo: state.demo,
        version: env!("CARGO_PKG_VERSION"),
        smp: state.backend.installed(),
        lang: i18n::code(),
        update_mode: update_mode(&store),
        updates: state.updater.configured(),
        engines: state.engines.lock().unwrap().clone(),
        engine_options: engines::OPTIONS,
        engine_flags: flags::ENGINES
            .iter()
            .map(|(engine, prefix)| {
                let stored = state.flags_dir.as_ref().map(|dir| flags::load(&flags::path(dir, engine), prefix));
                (*engine, stored.unwrap_or_default())
            })
            .collect(),
        report_always: store.setting("report_always").as_deref() == Some("1"),
    })
}

/// Unix seconds of the newest crash the player already sent or declined.
fn report_answered(store: &Store) -> u64 {
    store.setting("report_answered").and_then(|s| s.parse().ok()).unwrap_or(0)
}

/// A recent crash the player has not answered yet. The mockup never has one.
#[tauri::command]
fn crash_pending(state: State<Launcher>) -> Option<reports::Crash> {
    if state.demo {
        return None;
    }
    let answered = report_answered(&state.store.lock().unwrap());
    reports::pending(&data_dir(), answered, std::time::SystemTime::now())
}

/// The player declined: the crashes up to now are not offered again.
#[tauri::command]
fn dismiss_crash(state: State<Launcher>) -> Result<(), String> {
    state.store.lock().unwrap().save("report_answered", &reports::newest_crash(&data_dir()).to_string())
}

#[tauri::command]
fn save_report_always(state: State<Launcher>, always: bool) -> Result<(), String> {
    state.store.lock().unwrap().save("report_always", if always { "1" } else { "0" })
}

/// Sends the logs (after a crash or from the settings) and returns the report number.
#[tauri::command]
async fn send_report(state: State<'_, Launcher>, note: String) -> Result<String, String> {
    if state.demo {
        return Err(tr!("В макете отчёты не отправляются.", "The mockup sends no reports.").into());
    }
    let data = data_dir();
    let crash = reports::pending(&data, report_answered(&state.store.lock().unwrap()), std::time::SystemTime::now());
    let newest = reports::newest_crash(&data);
    let id = tauri::async_runtime::spawn_blocking(move || {
        let archive = reports::archive(&data, env!("CARGO_PKG_VERSION"), crash.as_ref(), &note)?;
        reports::send(&archive, env!("CARGO_PKG_VERSION"))
    })
    .await
    .map_err(|e| e.to_string())??;
    state.store.lock().unwrap().save("report_answered", &newest.to_string())?;
    Ok(id)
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

/// Players and slots of one server in the list; `None` when unknown. Banned servers are not asked.
#[tauri::command]
async fn online(state: State<'_, Launcher>, address: String) -> Result<Option<Online>, String> {
    let ep = endpoint(&address)?;
    if state.catalog.lock().unwrap().as_ref().is_some_and(|c| c.banned(&ep.address)) {
        return Ok(None);
    }
    let backend = state.backend.clone();
    tauri::async_runtime::spawn_blocking(move || backend.online(&ep.host, ep.port)).await.map_err(|e| e.to_string())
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

/// The runtime of a player who has not chosen one.
const DEFAULT_PROJECT: &str = "vodka";

fn preferred_project(saved: Option<String>) -> String {
    saved.filter(|p| valid_project(p)).unwrap_or_else(|| DEFAULT_PROJECT.into())
}

fn valid_project(project: &str) -> bool {
    matches!(project, "cool_fox" | "larp" | "vodka")
}

#[tauri::command]
fn save_project(state: State<Launcher>, project: String) -> Result<(), String> {
    if !valid_project(&project) { return Err(tr!("Неизвестный загрузчик", "Unknown game loader").into()); }
    state.store.lock().unwrap().save("project", &project)
}

#[tauri::command]
fn save_resolution(state: State<Launcher>, resolution: String) -> Result<(), String> {
    if !RESOLUTIONS.contains(&resolution.as_str()) {
        return Err(tr!("Выберите разрешение из списка.", "Choose a resolution from the list.").into());
    }
    state.store.lock().unwrap().save("resolution", &resolution)
}

/// An empty value returns the option to the runtime's own default. Applies to the next game start.
#[tauri::command]
fn save_engine_option(state: State<Launcher>, engine: String, option: String, value: String) -> Result<(), String> {
    let mut current = state.engines.lock().unwrap();
    let mut next = current.clone();
    engines::set(&mut next, &engine, &option, &value)?;
    if let Some(path) = &state.engines_path {
        engines::save(path, &next)?;
    }
    *current = next;
    Ok(())
}

/// An own build the player added, and the runtime it replaces.
#[derive(Serialize)]
struct OwnBuild {
    engine: String,
    path: String,
}

/// The player picks the executable of an own build in a Windows dialog. It is stored for the
/// runtime it is a build of (its strings say which), which may not be `engine`, the one open in
/// the window. Returns None when the dialog was closed. Applies to the next game start.
#[tauri::command]
async fn choose_own_build(window: tauri::Window, state: State<'_, Launcher>, engine: String) -> Result<Option<OwnBuild>, String> {
    let checked = tauri::async_runtime::spawn_blocking(move || {
        let picked = rfd::FileDialog::new()
            .set_parent(&window)
            .set_title(tr!("Своя сборка движка", "Your engine build"))
            .add_filter(tr!("Программа", "Program"), &["exe"])
            .pick_file();
        picked.map(|exe| engines::check_own_build(&engine, &exe)).transpose()
    })
    .await
    .map_err(|e| e.to_string())??;
    let Some((engine, path)) = checked else { return Ok(None) };
    let mut current = state.engines.lock().unwrap();
    let mut next = current.clone();
    engines::set(&mut next, &engine, engines::RUNTIME, &path)?;
    if let Some(file) = &state.engines_path {
        engines::save(file, &next)?;
    }
    *current = next;
    Ok(Some(OwnBuild { engine, path }))
}

/// Stores the player's flags of a runtime; returns what was kept. Applies to the next game start.
#[tauri::command]
fn save_engine_flags(state: State<Launcher>, engine: String, text: String) -> Result<flags::Flags, String> {
    flags::save(state.flags_dir.as_ref().map(|dir| flags::path(dir, &engine)).as_deref(), &engine, &text)
}

/// The player picks a file of flags in a Windows dialog; its accepted variables replace the stored
/// ones. Returns None when the dialog was closed.
#[tauri::command]
async fn import_engine_flags(window: tauri::Window, state: State<'_, Launcher>, engine: String) -> Result<Option<flags::Flags>, String> {
    flags::prefix(&engine).ok_or(tr!("У этого движка нет своих флагов.", "This engine has no flags of its own."))?;
    let text = tauri::async_runtime::spawn_blocking(move || {
        let picked = rfd::FileDialog::new()
            .set_parent(&window)
            .set_title(tr!("Файл с флагами движка", "Engine flags file"))
            .add_filter(tr!("Флаги и файлы запуска", "Flags and launch scripts"), &["txt", "env", "cmd", "bat", "ps1", "ini", "cfg", "conf"])
            .add_filter(tr!("Все файлы", "All files"), &["*"])
            .pick_file();
        picked.map(|file| flags::read(&file)).transpose()
    })
    .await
    .map_err(|e| e.to_string())??;
    let Some(text) = text else { return Ok(None) };
    save_engine_flags(state, engine, text).map(Some)
}

#[tauri::command]
async fn shader_heap(state: State<'_, Launcher>) -> Result<ShaderHeap, String> {
    let backend = state.backend.clone();
    tauri::async_runtime::spawn_blocking(move || engines::shader_heap(backend.larp())).await.map_err(|e| e.to_string())
}

/// Windows shows its own request for administrator rights.
#[tauri::command]
async fn set_shader_heap(state: State<'_, Launcher>, mb: u32) -> Result<ShaderHeap, String> {
    let backend = state.backend.clone();
    tauri::async_runtime::spawn_blocking(move || engines::set_shader_heap(backend.larp(), mb)).await.map_err(|e| e.to_string())?
}

/// auto: download and install in the background; notify: offer it; off: check only by hand.
const UPDATE_MODES: &[&str] = &["auto", "notify", "off"];

fn update_mode(store: &Store) -> String {
    store.setting("update_mode").filter(|m| UPDATE_MODES.contains(&m.as_str())).unwrap_or_else(|| "notify".into())
}

#[tauri::command]
fn save_update_mode(state: State<Launcher>, mode: String) -> Result<(), String> {
    if !UPDATE_MODES.contains(&mode.as_str()) {
        return Err(tr!("Неизвестный режим обновления", "Unknown update mode").into());
    }
    state.store.lock().unwrap().save("update_mode", &mode)
}

async fn newer_feed(state: &State<'_, Launcher>) -> Result<Option<Feed>, String> {
    let updater = state.updater.clone();
    let feed = tauri::async_runtime::spawn_blocking(move || updater.feed()).await.map_err(|e| e.to_string())??;
    let current = state.updated.lock().unwrap().clone().unwrap_or_else(|| env!("CARGO_PKG_VERSION").into());
    Ok(Some(feed).filter(|f| f.newer_than(&current)))
}

#[tauri::command]
async fn check_update(state: State<'_, Launcher>) -> Result<UpdateStatus, String> {
    let feed = newer_feed(&state).await?;
    let tried = state.store.lock().unwrap().setting("update_sha256");
    Ok(UpdateStatus {
        available: feed.map(|f| Available { tried: tried.as_deref() == Some(f.sha256.as_str()), version: f.version, notes: f.notes, size: f.size }),
        installed: state.updated.lock().unwrap().clone(),
    })
}

/// Downloads the newest launcher and puts it in place of SMP.exe. Returns its version.
#[tauri::command]
async fn install_update(app: AppHandle, state: State<'_, Launcher>) -> Result<String, String> {
    // The feed is read again: the window only asks, it cannot name a file.
    let feed = newer_feed(&state).await?.ok_or(tr!("Установлена последняя версия лаунчера.", "This is the latest launcher version."))?;
    let (updater, updating, wanted) = (state.updater.clone(), state.updating.clone(), feed.clone());
    tauri::async_runtime::spawn_blocking(move || {
        let _one = updating.try_lock().map_err(|_| tr!("Обновление уже загружается.", "The update is already downloading.").to_string())?;
        // The freshly verified feed can differ from the one shown at check time.
        // Keep the original numeric event for older windows.
        let text = download::Package::Launcher.label(&wanted.url, &wanted.version, wanted.size);
        let _ = app.emit("update-file", Progress { text });
        let mut report = download::progress(|percent| {
            let _ = app.emit("update-progress", percent);
        });
        updater.install(&wanted, &mut report)
    })
    .await
    .map_err(|e| e.to_string())??;
    *state.updated.lock().unwrap() = Some(feed.version.clone());
    let _ = state.store.lock().unwrap().save("update_sha256", &feed.sha256);
    Ok(feed.version)
}

/// Closes the window; SMP.exe sees the exit code and starts the updated file.
#[tauri::command]
fn restart_launcher(app: AppHandle, state: State<Launcher>) -> Result<(), String> {
    if state.updated.lock().unwrap().is_none() {
        return Err(tr!("Обновление ещё не установлено.", "No update is installed yet.").into());
    }
    // Never finished: no game or version change may start while the window closes.
    state.shared.begin(Activity::ChangingVersions)?;
    app.exit(updates::RESTART_CODE);
    Ok(())
}

#[tauri::command]
fn notice() -> &'static str {
    NOTICE
}

/// Answer to the sign-in form. `None` means the player closed it. The password is only passed on.
#[tauri::command]
fn answer_credentials(state: State<Launcher>, id: u64, password: Option<String>, gender: u8) -> Result<(), String> {
    let tx = state.shared.prompts.lock().unwrap().remove(&id).ok_or(tr!("Форма входа уже закрыта", "The sign-in form is already closed"))?;
    let _ = tx.send(password.map(|p| (p, gender)));
    Ok(())
}

pub fn valid_nickname(nick: &str) -> bool {
    (3..=24).contains(&nick.chars().count()) && nick.chars().all(|c| c.is_alphanumeric() || c == ' ' || c == '_')
}

fn has_tls(dir: &str) -> bool {
    TLS_FILES.iter().all(|f| Path::new(dir).join(f).is_file())
}

#[tauri::command]
async fn open_editor(state: State<'_, Launcher>, resolution: String, project: String) -> Result<Option<String>, String> {
    if !valid_project(&project) || !RESOLUTIONS.contains(&resolution.as_str()) {
        return Err(tr!("Проверьте параметры запуска.", "Check the launch settings.").into());
    }
    state.shared.begin(Activity::Game)?;
    if let Some(app) = state.shared.app.get() {
        let _ = app.emit("smp-progress", Progress {
            text: tr!("Запуск редактора персонажа…", "Opening the character editor…").to_owned(),
        });
    }
    let backend = state.backend.clone();
    let result = tauri::async_runtime::spawn_blocking(move || backend.open_editor(&resolution, &project))
        .await.map_err(|e| e.to_string()).and_then(|r| r);
    if result.is_err() { state.shared.finish(Activity::Game); }
    result.map(|_| Some(tr!("Настройте персонажа в окне игры.", "Customize your character in the game window.").to_owned()))
}

/// `Ok(None)`: the player cancelled the invitation folder choice and nothing was started.
#[tauri::command]
async fn connect(state: State<'_, Launcher>, address: String, nickname: String, resolution: Option<String>, project: Option<String>) -> Result<Option<String>, String> {
    let ep = endpoint(&address)?;
    let nickname = nickname.trim().to_owned();
    if !valid_nickname(&nickname) {
        return Err(tr!("Введите ник из 3–24 букв, цифр, пробелов или знаков подчёркивания.", "Enter a nickname of 3–24 letters, digits, spaces or underscores.").into());
    }
    match state.catalog.lock().unwrap().as_ref() {
        Some(catalog) if catalog.banned(&ep.address) => return Err(tr!("Этот сервер заблокирован в каталоге SMP.", "This server is banned in the SMP catalog.").into()),
        None if !ep.ip.is_loopback() => return Err(tr!("Каталог SMP недоступен, действующей копии нет. Можно подключиться к локальному серверу.", "The SMP catalog is unavailable and there is no valid copy. You can still join a local server.").into()),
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
    let project = project.unwrap_or_else(|| preferred_project(state.store.lock().unwrap().setting("project")));
    if !valid_project(&project) { return Err(tr!("Неизвестный проект запуска", "Unknown game loader").into()); }
    let resolution = {
        let store = state.store.lock().unwrap();
        let selected = resolution.or_else(|| store.setting("resolution")).unwrap_or_else(|| "profile".into());
        if !RESOLUTIONS.contains(&selected.as_str()) {
            return Err(tr!("Выберите разрешение из списка.", "Choose a resolution from the list.").into());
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
        Ok(Some(notice)) => Ok(Some(format!("{} · {notice}", ep.address))),
        Ok(None) => Ok(Some(ep.address)),
    }
}

struct Options {
    host: Option<(String, Vec<String>)>,
    versions: Option<PathBuf>,
    releases: Option<String>,
    keys: Vec<String>,
    database: Option<PathBuf>,
    updates: Option<String>,
    update_keys: Vec<String>,
}

const USAGE: &str = "smp-launcher [--database PATH] [--versions FOLDER [--releases URL] [--release-key HEX]...]
             [--updates URL] [--update-key HEX]... [--host PROGRAM [ARGUMENTS...]]

Without --host and --versions the launcher opens a mockup: sample servers, no network, no game.
--versions: folder of installed SMP versions; the version a server needs is downloaded
  from the signed index --releases (releases.json and releases.json.sig).
--updates: signed feed with the newest launcher (launcher.json and launcher.json.sig).
--host starts one SMP service; everything after it is its command line.";

fn options() -> Result<Options, String> {
    let mut args = std::env::args().skip(1);
    let mut opts = Options { host: None, versions: None, releases: None, keys: Vec::new(), database: None, updates: None, update_keys: Vec::new() };
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--database" => opts.database = Some(args.next().ok_or(USAGE)?.into()),
            "--versions" => opts.versions = Some(args.next().ok_or(USAGE)?.into()),
            "--releases" => opts.releases = Some(args.next().ok_or(USAGE)?),
            "--release-key" => opts.keys.push(args.next().ok_or(USAGE)?),
            "--updates" => opts.updates = Some(args.next().ok_or(USAGE)?),
            "--update-key" => opts.update_keys.push(args.next().ok_or(USAGE)?),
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

/// Ed25519 keys from the build (comma-separated) and the command line; a bad one stops the launcher.
fn signing_keys(built: Option<&str>, extra: Vec<String>) -> Vec<ed25519_dalek::VerifyingKey> {
    let keys = built.unwrap_or("").split(',').map(str::to_owned).chain(extra).filter(|k| !k.trim().is_empty());
    let keys = keys.map(|k| versions::key(&k).ok_or(trf!("Неверный ключ подписи версий SMP: {k}", "Invalid SMP release signing key: {k}"))).collect::<Result<Vec<_>, _>>();
    keys.unwrap_or_else(|e| {
        rfd::MessageDialog::new().set_title("SMP Launcher").set_description(&e).show();
        std::process::exit(2)
    })
}

fn main() {
    i18n::set_english(i18n::detect());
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
                .set_description(trf!("Не удалось открыть хранилище версий. Закройте другие окна SMP и повторите. {e}", "Could not open the SMP versions folder. Close other SMP windows and try again. {e}")).show();
            std::process::exit(1)
        });
    // The standard Windows player provides its own launcher and version store.
    // Independent builds and command-line test feeds must remain isolated.
    let official_player = cfg!(all(windows, feature = "custom-protocol", not(debug_assertions)))
        && opts.releases.is_none() && opts.keys.is_empty() && opts.updates.is_none() && opts.update_keys.is_empty()
        && RELEASES_URL.unwrap_or_default().is_empty()
        && UPDATE_URL.is_none_or(|url| url == portable::URL);
    let updater = Updater {
        url: opts.updates.or(UPDATE_URL.map(str::to_owned)).unwrap_or_default(),
        keys: signing_keys(UPDATE_KEYS, opts.update_keys),
        player: std::env::var_os("SMP_PLAYER_EXE").map(PathBuf::from),
    };
    let backend = match (opts.host, opts.versions) {
        (Some((program, args)), _) => Backend::Bridge(Bridge::new(program, args, shared.hooks())),
        (None, Some(root)) => {
            let keys = signing_keys(RELEASE_KEYS, opts.keys);
            let url = opts.releases.or(RELEASES_URL.map(str::to_owned)).filter(|u| !u.is_empty());
            let source = url.map(|url| versions::Source { url, keys });
            let bundled = portable_store.as_ref() == Some(&root);
            let mut versions = Versions::new(root, source, shared.hooks());
            if bundled {
                if let (Ok(v), Ok(id)) = (std::env::var("SMP_BUNDLE_VERSION"), std::env::var("SMP_BUNDLE_ID")) {
                    versions = versions.with_bundle(&v, id);
                    if official_player && updater.player.as_ref().is_some_and(|p| p.is_absolute() && p.is_file()) {
                        versions.enable_official_bundle();
                    }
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
    let engines_path = (!demo).then(|| data_dir().join("engines.json"));
    let flags_dir = (!demo).then(data_dir);
    let launcher = Launcher {
        engines: Mutex::new(engines_path.as_deref().map(engines::load).unwrap_or_default()),
        engines_path,
        flags_dir,
        store: Mutex::new(store),
        backend: Arc::new(backend),
        shared: shared.clone(),
        catalog: Mutex::new(None),
        demo,
        updater,
        updated: Mutex::new(None),
        updating: Arc::new(Mutex::new(())),
    };
    tauri::Builder::default()
        .manage(launcher)
        .setup(move |app| {
            let _ = shared.app.set(app.handle().clone());
            if let Some(w) = app.get_webview_window("main") {
                let title = match demo {
                    true => tr!("SMP — макет интерфейса, без подключения", "SMP — interface mockup, offline"),
                    false => tr!("SMP — серверы", "SMP — servers"),
                };
                let _ = w.set_title(title);
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            init, listings, online, add_favorite, remove_favorite, favorites, save_nickname, save_resolution, save_project, notice,
            answer_credentials, connect, open_editor, version_inventory, change_version,
            save_engine_option, choose_own_build, save_engine_flags, import_engine_flags, shader_heap, set_shader_heap,
            save_update_mode, check_update, install_update, restart_launcher,
            crash_pending, dismiss_crash, save_report_always, send_report
        ])
        .run(tauri::generate_context!())
        .expect(tr!("не удалось открыть окно SMP Launcher", "could not open the SMP Launcher window"));
}

#[cfg(test)]
mod tests {
    use super::{preferred_project, valid_nickname, Activity, Shared};

    #[test]
    fn vodka_is_the_default_and_existing_loader_choices_survive() {
        assert_eq!(preferred_project(None), "vodka");
        assert_eq!(preferred_project(Some("obsolete".into())), "vodka");
        for name in ["larp", "cool_fox", "vodka"] {
            assert_eq!(preferred_project(Some(name.into())), name);
        }
    }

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
}
