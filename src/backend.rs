//! Connection to SMP. The launcher does not authorize the player, go to the network,
//! or start the game by itself: the SMP service does that (`--host`), and the launcher
//! talks to it with JSON lines over stdin/stdout (the protocol is described in README).
//! Without `--host`, a mock is used. With `--versions`, every SMP version installed side by side
//! brings its own service, and the launcher starts the one the server needs (see versions.rs).

use crate::i18n::{tr, trf};
use crate::address::endpoint;
use crate::versions::{plan, Index, Line, Plan, Source, Store, Version};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::Duration;

const MAX_NAME: usize = 64;
const LISTINGS_TIMEOUT: Duration = Duration::from_secs(20);
const PROBE_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Listing {
    pub address: String,
    pub name: String,
    /// Full version or compatibility line announced by the server catalog.
    pub smp: Option<String>,
}

/// Players on a server now and the number of its slots.
#[derive(Debug, Clone, Copy, Serialize, PartialEq)]
pub struct Online {
    pub players: u32,
    pub max: u32,
}

impl Online {
    /// `players` and `max_players` of a `probe` answer. Services and servers that predate these
    /// fields leave them out.
    fn from_value(v: &Value) -> Option<Self> {
        let number = |key: &str| v.get(key)?.as_u64()?.try_into().ok();
        let online = Online { players: number("players")?, max: number("max_players")? };
        (online.players <= online.max && online.max <= 100_000).then_some(online)
    }
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Catalog {
    pub hosted: Vec<Listing>,
    pub bans: Vec<String>,
}

impl Catalog {
    pub fn banned(&self, address: &str) -> bool {
        self.bans.iter().any(|b| b == address)
    }

    pub fn line(&self, address: &str) -> Option<Line> {
        self.hosted.iter().find(|l| l.address == address)?.smp.as_deref().and_then(Line::parse)
    }

    /// `{"hosted": [{"address", "name", "smp"?}], "bans": [{"address"}]}` from protocol version 1;
    /// `smp` (`"0.3"` or `"0.3.1"`) is the SMP line the server requires.
    /// Invalid entries are skipped; addresses are normalized to canonical form.
    pub fn from_value(v: &Value) -> Result<Self, String> {
        let list = |key: &str| {
            v.get(key)
                .and_then(Value::as_array)
                .ok_or_else(|| format!("SMP service returned a catalog without the {key} field"))
        };
        let mut seen = HashSet::new();
        let mut hosted = Vec::new();
        for entry in list("hosted")? {
            let Some(address) = entry.get("address").and_then(Value::as_str) else { continue };
            let Ok(ep) = endpoint(address) else { continue };
            let name = entry
                .get("name")
                .and_then(Value::as_str)
                // Control characters are checked before whitespace collapsing; otherwise \n would become a space.
                .filter(|n| !n.chars().any(char::is_control))
                .map(|n| n.split_whitespace().collect::<Vec<_>>().join(" "))
                .filter(|n| !n.is_empty() && n.chars().count() <= MAX_NAME)
                .unwrap_or_else(|| ep.address.clone());
            let smp = entry.get("smp").and_then(Value::as_str).and_then(|text| {
                let text = text.trim();
                Version::parse(text).map(|v| v.to_string())
                    .or_else(|| Line::parse(text).map(|line| line.to_string()))
            });
            if seen.insert(ep.address.clone()) {
                hosted.push(Listing { address: ep.address, name, smp });
            }
        }
        let bans = list("bans")?
            .iter()
            .filter_map(|b| b.get("address").and_then(Value::as_str))
            .filter_map(|a| endpoint(a).ok())
            .map(|e| e.address)
            .collect();
        Ok(Catalog { hosted, bans })
    }
}

/// Password request to the player: character name, and whether this is registration. `None` means cancel.
pub type AskFn = dyn Fn(&str, bool) -> Option<(String, u8)> + Send + Sync;
/// Game ended: exit code and, if present, error text.
pub type ExitFn = dyn Fn(i64, Option<String>) + Send + Sync;

#[derive(Clone)]
pub struct Hooks {
    pub ask: Arc<AskFn>,
    pub exit: Arc<ExitFn>,
}

pub enum Backend {
    Demo(Hooks),
    Bridge(Bridge),
    Versions(Versions),
}

impl Backend {
    pub fn listings(&self) -> Result<Catalog, String> {
        match self {
            Backend::Demo(_) => {
                thread::sleep(Duration::from_millis(250));
                Catalog::from_value(&json!({
                    "hosted": [
                        {"address": "127.0.0.1:7777", "name": tr!("Leonida RP · макет", "Leonida RP · mockup")},
                        {"address": "127.0.0.1:7778", "name": tr!("Тестовый сервер · макет", "Test server · mockup")},
                        {"address": "127.0.0.1:7779", "name": tr!("Закрытый сервер · макет", "Closed server · mockup")},
                    ],
                    "bans": [{"address": "127.0.0.1:7779"}],
                }))
            }
            Backend::Bridge(b) => Catalog::from_value(&b.request(json!({"op": "listings"}), Some(LISTINGS_TIMEOUT))?),
            Backend::Versions(v) => {
                let _guard = v.installing.lock().unwrap();
                Catalog::from_value(&v.current()?.request(json!({"op": "listings"}), Some(LISTINGS_TIMEOUT))?)
            }
        }
    }

    /// The online of one server, asked through the SMP service. `None` when it is unknown: the
    /// server does not answer, needs an invitation or does not report its players.
    pub fn online(&self, host: &str, port: u16) -> Option<Online> {
        let probe = json!({"op": "probe", "host": host, "port": port});
        let answer = match self {
            Backend::Demo(_) => match port {
                7777 => json!({"players": 42, "max_players": 150}),
                7778 => json!({"players": 0, "max_players": 32}),
                _ => return None,
            },
            Backend::Bridge(b) => b.request(probe, Some(PROBE_TIMEOUT)).ok()?,
            Backend::Versions(v) => v.current().ok()?.request(probe, Some(PROBE_TIMEOUT)).ok()?,
        };
        Online::from_value(&answer)
    }

    /// Installed SMP versions, newest first (empty without `--versions`).
    pub fn installed(&self) -> Vec<String> {
        match self {
            Backend::Versions(v) => v.store.installed().iter().map(Version::to_string).collect(),
            _ => Vec::new(),
        }
    }

    /// larp of the newest installed SMP version that has it: its `nv-profile` command sets the
    /// NVIDIA shader heap.
    pub fn larp(&self) -> Option<PathBuf> {
        let Backend::Versions(v) = self else { return None };
        v.store.installed().into_iter().map(|version| v.store.dir(version).join("larp").join("larp.exe")).find(|exe| exe.is_file())
    }

    pub fn versions(&self) -> Result<&Versions, String> {
        match self {
            Backend::Versions(v) => Ok(v),
            Backend::Demo(_) => Err(tr!("В макете версии SMP не устанавливаются.", "The mockup does not install SMP versions.").into()),
            Backend::Bridge(_) => Err(tr!("Лаунчер запущен с внешней службой SMP. Папка версий не задана.", "The launcher runs with an external SMP service. No versions folder is set.").into()),
        }
    }

    /// Open the newest installed local scene. This never probes a server,
    /// follows the selected row, requests credentials or downloads software.
    pub fn open_editor(&self, resolution: &str, project: &str) -> Result<(), String> {
        let missing = || tr!("Установите свежую версию SMP с редактором персонажа.",
                            "Install a current SMP release with the character editor.").to_owned();
        let mut msg = json!({"op":"character_editor_v1", "project":project});
        if resolution != "profile" { msg["resolution"] = json!(resolution); }
        match self {
            Backend::Versions(v) => {
                let _guard = v.installing.lock().unwrap();
                let version = v.store.installed().into_iter().find(|&version| {
                    let dir = v.store.dir(version);
                    dir.join("character-editor/main.lua").is_file() && dir.join("gns/smp-server.exe").is_file()
                }).ok_or_else(missing)?;
                v.bridge(version)?.request(msg, None).map(drop)
            }
            Backend::Bridge(b) => b.request(msg, None).map(drop),
            Backend::Demo(_) => Err(missing()),
        }
    }

    /// Start a session. The end of the session arrives via `Hooks::exit`. With several SMP versions
    /// it first picks (and if needed downloads) the version for `line`; the returned text is a
    /// notice for the player (which version, and warnings).
    #[allow(clippy::too_many_arguments)]
    pub fn launch(
        &self,
        host: &str,
        port: u16,
        nickname: &str,
        credentials: Option<&str>,
        resolution: &str,
        project: &str,
        line: Option<Line>,
        progress: &dyn Fn(String),
    ) -> Result<Option<String>, String> {
        match self {
            Backend::Versions(v) => {
                let (bridge, notice) = v.prepare(host, port, line, progress)?;
                launch_on(&bridge, host, port, nickname, credentials, resolution, project).map(|_| Some(notice))
            }
            Backend::Bridge(b) => launch_on(b, host, port, nickname, credentials, resolution, project).map(|_| None),
            Backend::Demo(_) => self.demo_launch(nickname).map(|_| None),
        }
    }

    fn demo_launch(&self, nickname: &str) -> Result<(), String> {
        match self {
            Backend::Demo(hooks) => {
                // The mock asks for a password like the real SMP and immediately "ends" the session.
                // Entered values are not saved or printed anywhere.
                let hooks = hooks.clone();
                let name = nickname.to_owned();
                thread::spawn(move || match (hooks.ask)(&name, false) {
                    Some(_) => {
                        thread::sleep(Duration::from_millis(1500));
                        (hooks.exit)(0, None)
                    }
                        None => (hooks.exit)(1, Some("Login canceled".into())),
                });
                Ok(())
            }
            _ => unreachable!(),
        }
    }
}

fn launch_on(b: &Bridge, host: &str, port: u16, nickname: &str, credentials: Option<&str>, resolution: &str, project: &str) -> Result<(), String> {
    // The launcher can also open an older signed client that predates VODKA.
    if project == "vodka" && b.dir.as_ref().is_some_and(|dir| !dir.join("vodka/vodka.exe").is_file()) {
        return Err(tr!("В этой версии SMP нет VODKA. Выберите другой движок или обновите клиент.",
                       "This SMP version does not include VODKA. Choose another engine or update the client.").into());
    }
    let mut request = json!({"op": "launch", "host": host, "port": port, "nickname": nickname, "credentials": credentials});
    if project != "cool_fox" {
        request["op"] = json!(format!("launch_{project}"));
    }
    if resolution != "profile" {
        request["resolution"] = json!(resolution);
    }
    b.request(request, None).map(drop)
}

/// Several SMP versions; one service runs at a time, the one of the version in use.
pub struct Versions {
    store: Store,
    source: Option<Source>,
    bundle: Option<(Version, String)>,
    official_bundle: bool,
    hooks: Hooks,
    active: Mutex<Option<(Version, Arc<Bridge>)>>,
    installing: Mutex<()>,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VersionAction { Install, Update, Remove, Restore }

#[derive(Serialize)]
pub struct InstalledVersion {
    version: String,
    update: Option<String>,
}

#[derive(Serialize)]
pub struct VersionInventory {
    installed: Vec<InstalledVersion>,
    available: Vec<String>,
    catalog_error: Option<String>,
    bundled: Option<String>,
}

impl Versions {
    pub fn new(root: PathBuf, source: Option<Source>, hooks: Hooks) -> Self {
        let store = Store::new(root);
        store.cleanup();
        Versions { store, source, bundle: None, official_bundle: false, hooks, active: Mutex::new(None), installing: Mutex::new(()) }
    }

    pub fn enable_official_bundle(&mut self) {
        self.official_bundle = self.source.is_none() && self.bundle.is_some();
    }

    pub fn with_bundle(mut self, version: &str, id: String) -> Self {
        if id.len() == 16 && id.bytes().all(|b| b.is_ascii_hexdigit()) {
            self.bundle = Version::parse(version).map(|v| (v, id));
        }
        self
    }

    fn source(&self) -> Result<&Source, String> {
        self.source.as_ref().ok_or_else(|| tr!("Онлайн-каталог версий SMP не настроен.", "The online SMP version catalog is not configured.").to_owned())
    }

    pub fn inventory(&self) -> VersionInventory {
        let index = self.source().and_then(Source::index);
        let installed = self.store.installed();
        let bundled = self.bundle.as_ref()
            .filter(|(v, id)| !installed.contains(v) && self.store.omitted_bundle(id))
            .map(|(v, _)| v.to_string());
        let available = index.as_ref().ok().into_iter().flat_map(|i| &i.releases)
            .filter(|(v, _)| !installed.contains(v)).map(|(v, _)| v.to_string()).collect();
        let installed = installed.into_iter().map(|v| InstalledVersion {
            version: v.to_string(),
            update: index.as_ref().ok().and_then(|i| i.newest(v.line(), Some(v))).map(|next| next.to_string()),
        }).collect();
        VersionInventory { installed, available, catalog_error: index.err(), bundled }
    }

    fn install_release(&self, source: &Source, index: &Index, v: Version, progress: &dyn Fn(String)) -> Result<(), String> {
        let entry = index.get(v).ok_or_else(|| trf!("SMP {v} отсутствует в подписанном каталоге.", "SMP {v} is not in the signed catalog."))?;
        let file = crate::download::Package::Client.label(&entry.url, &entry.version, entry.size);
        let mut report = crate::download::progress(|percent| {
            progress(trf!("Загрузка SMP {v} · {file} · {percent}%", "Downloading SMP {v} · {file} · {percent}%"));
        });
        let body = source.download(entry)?;
        self.store.install(v, entry, body, &mut report)
    }

    fn remove(&self, v: Version) -> Result<String, String> {
        let mut active = self.active.lock().unwrap();
        if active.as_ref().is_some_and(|(version, _)| *version == v) {
            *active = None;
        }
        drop(active);
        match self.store.remove(v)? {
            true => Ok(trf!("SMP {v} удалена", "SMP {v} removed")),
            false => Ok(trf!("SMP {v} будет удалена при следующем запуске", "SMP {v} will be removed at the next start")),
        }
    }

    pub fn change(&self, action: VersionAction, version: &str, progress: &dyn Fn(String)) -> Result<String, String> {
        let _guard = self.installing.lock().unwrap();
        let v = Version::parse(version).ok_or(tr!("Некорректная версия SMP.", "Invalid SMP version."))?;
        let installed = self.store.installed();
        if matches!(action, VersionAction::Remove | VersionAction::Update) && !installed.contains(&v) {
            return Err(trf!("SMP {v} не установлена.", "SMP {v} is not installed."));
        }
        match action {
            VersionAction::Restore => {
                let (_, id) = self.bundle.as_ref().filter(|(bundled, _)| *bundled == v)
                    .ok_or(tr!("Этой версии нет в комплекте SMP.exe.", "SMP.exe does not bundle this version."))?;
                self.store.restore_bundle_on_restart(id)?;
                Ok(trf!("Закройте лаунчер и снова откройте SMP.exe, чтобы установить SMP {v} из комплекта.", "Close the launcher and open SMP.exe again to install the bundled SMP {v}."))
            }
            VersionAction::Remove => self.remove(v),
            VersionAction::Install if installed.contains(&v) => Ok(trf!("SMP {v} уже установлена.", "SMP {v} is already installed.")),
            VersionAction::Install | VersionAction::Update => {
                let source = self.source()?;
                let index = source.index()?;
                if matches!(action, VersionAction::Update) {
                    let next = index.newest(v.line(), Some(v)).ok_or_else(|| trf!("Для SMP {v} нет более новой версии в ветке {}.", "There is no newer version than SMP {v} in the {} line.", v.line()))?;
                    if !installed.contains(&next) {
                        self.install_release(source, &index, next, progress)?;
                    }
                    Ok(trf!("Установлена SMP {next}. {}", "Installed SMP {next}. {}", self.remove(v).unwrap_or_else(|e| e)))
                } else {
                    self.install_release(source, &index, v, progress)?;
                    Ok(trf!("Установлена SMP {v}.", "Installed SMP {v}."))
                }
            }
        }
    }

    /// The service of version `v`; switching versions stops the previous service.
    fn bridge(&self, v: Version) -> Result<Arc<Bridge>, String> {
        let mut active = self.active.lock().unwrap();
        if let Some((current, b)) = active.as_ref() {
            if *current == v {
                return Ok(b.clone());
            }
        }
        let service = self.store.service(v)?;
        let mut env = Vec::new();
        // Each bundle names the public SMP endpoint it was built for.
        if let Ok(text) = std::fs::read_to_string(service.dir.join("server-address.txt")) {
            env.push(("SMP_PUBLIC_ENDPOINT".to_string(), text.trim().to_string()));
        }
        let program = service.program.to_string_lossy().into_owned();
        let b = Arc::new(Bridge::new(program, service.args, self.hooks.clone()).in_dir(service.dir, env));
        *active = Some((v, b.clone()));
        Ok(b)
    }

    /// The service for the catalog: the version in use, else the newest installed.
    fn current(&self) -> Result<Arc<Bridge>, String> {
        if let Some((_, b)) = self.active.lock().unwrap().as_ref() {
            return Ok(b.clone());
        }
        let newest = *self.store.installed().first().ok_or(tr!("Не установлена ни одна версия SMP.", "No SMP version is installed."))?;
        self.bridge(newest)
    }

    /// The SMP line of a server outside the catalog, asked through the current service
    /// (`{"op":"probe"}` -> `{"smp":"0.3.1"}`). `None` when the service cannot tell.
    fn probe(&self, host: &str, port: u16) -> Option<Line> {
        let answer = self.current().ok()?.request(json!({"op": "probe", "host": host, "port": port}), Some(PROBE_TIMEOUT)).ok()?;
        answer.get("smp").and_then(Value::as_str).and_then(Line::parse)
    }

    fn prepare(&self, host: &str, port: u16, line: Option<Line>, progress: &dyn Fn(String)) -> Result<(Arc<Bridge>, String), String> {
        let _one = self.installing.lock().unwrap();
        progress(tr!("Проверка версии SMP…", "Checking the SMP version…").into());
        let installed = self.store.installed();
        let Some(line) = line.or_else(|| self.probe(host, port)) else {
            let newest = *installed.first().ok_or(tr!("Не установлена ни одна версия SMP.", "No SMP version is installed."))?;
            return Ok((self.bridge(newest)?, trf!("Сервер не сообщил версию SMP: запуск на SMP {newest}.", "The server did not report its SMP version: starting SMP {newest}.")));
        };
        // A configured index always wins, including errors and withdrawals.
        let index = self.source.as_ref().map(Source::index);
        let failed = index.as_ref().and_then(|r| r.as_ref().err()).cloned();
        let (version, notice) = match plan(line, &installed, index.as_ref().and_then(|r| r.as_ref().ok())) {
            Plan::Use(v) => (v, format!("SMP {v}")),
            Plan::UseRevoked(v) => (v, trf!("SMP {v} убрана с сайта SMP, а исправленной версии {line} ещё нет: игра на прежней версии.", "SMP {v} was withdrawn from the SMP site and no fixed {line} version exists yet: playing on the installed one.")),
            Plan::UseOffline(v) => (v, failed.map_or(format!("SMP {v}"), |e| format!("SMP {v} · {e}"))),
            Plan::Missing if self.source.is_none() && self.official_bundle => {
                let v = crate::portable::install(&self.store, line, progress)?;
                (v, trf!("Установлена SMP {v}.", "Installed SMP {v}."))
            }
            Plan::Missing => {
                return Err(match (failed, &self.source) {
                    (Some(e), _) => trf!("Серверу нужна SMP {line}, а скачать её не удалось: {e}", "The server needs SMP {line}, but the download failed: {e}"),
                    (None, Some(_)) => trf!("Серверу нужна SMP {line}, но её нет на сайте SMP.", "The server needs SMP {line}, but the SMP site does not offer it."),
                    (None, None) => trf!("Серверу нужна SMP {line}, а она не установлена.", "The server needs SMP {line}, which is not installed."),
                })
            }
            Plan::Install { release, replace } => {
                let source = self.source.as_ref().expect("an install plan needs an index");
                let index = index.and_then(Result::ok).expect("an install plan needs an index");
                self.install_release(source, &index, release, progress)?;
                let mut notice = trf!("Установлена SMP {release}", "Installed SMP {release}");
                if let Some(old) = replace {
                    notice += &format!(", {}", self.remove(old).unwrap_or_else(|e| e));
                }
                (release, notice + ".")
            }
        };
        Ok((self.bridge(version)?, notice))
    }
}

type Pending = Arc<Mutex<HashMap<u64, mpsc::Sender<Result<Value, String>>>>>;

struct Conn {
    child: Child,
    stdin: Arc<Mutex<ChildStdin>>,
    alive: Arc<AtomicBool>,
    /// Set before the launcher stops the service itself: that is not the end of a game.
    stopping: Arc<AtomicBool>,
}

pub struct Bridge {
    program: String,
    args: Vec<String>,
    dir: Option<PathBuf>,
    env: Vec<(String, String)>,
    hooks: Hooks,
    conn: Mutex<Option<Conn>>,
    pending: Pending,
    next: AtomicU64,
}

fn send(stdin: &Mutex<ChildStdin>, msg: &Value) -> Result<(), String> {
    let mut line = serde_json::to_vec(msg).map_err(|e| e.to_string())?;
    line.push(b'\n');
    let mut w = stdin.lock().unwrap();
    w.write_all(&line).and_then(|_| w.flush()).map_err(|_| tr!("Служба SMP не принимает запросы", "The SMP service does not accept requests").to_string())
}

impl Bridge {
    pub fn new(program: String, args: Vec<String>, hooks: Hooks) -> Self {
        Bridge { program, args, dir: None, env: Vec::new(), hooks, conn: Mutex::new(None), pending: Default::default(), next: AtomicU64::new(1) }
    }

    /// Working folder and extra environment of the service (a version bundle).
    pub fn in_dir(mut self, dir: PathBuf, env: Vec<(String, String)>) -> Self {
        self.dir = Some(dir);
        self.env = env;
        self
    }

    fn spawn(&self) -> Result<Conn, String> {
        let mut cmd = Command::new(&self.program);
        cmd.args(&self.args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        if let Some(dir) = &self.dir {
            cmd.current_dir(dir);
        }
        cmd.envs(self.env.iter().map(|(k, v)| (k, v)));
        // SMP versions that know SMP_LANG show the game interface in the launcher's language.
        cmd.env("SMP_LANG", crate::i18n::code());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW: no black console window
        }
        let mut child = cmd.spawn().map_err(|e| trf!("Не удалось запустить службу SMP ({}): {e}", "Could not start the SMP service ({}): {e}", self.program))?;
        let stdin = Arc::new(Mutex::new(child.stdin.take().unwrap()));
        let stdout = child.stdout.take().unwrap();
        let alive = Arc::new(AtomicBool::new(true));
        let stopping = Arc::new(AtomicBool::new(false));
        let (pending, hooks, writer, flag, quiet) =
            (self.pending.clone(), self.hooks.clone(), stdin.clone(), alive.clone(), stopping.clone());
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                let Ok(msg) = serde_json::from_str::<Value>(&line) else { continue };
                dispatch(msg, &pending, &hooks, &writer);
            }
            flag.store(false, Ordering::SeqCst);
            for (_, tx) in pending.lock().unwrap().drain() {
                let _ = tx.send(Err(tr!("Служба SMP завершилась", "The SMP service exited").into()));
            }
            if !quiet.load(Ordering::SeqCst) {
                (hooks.exit)(-1, Some(tr!("Служба SMP завершилась во время сеанса", "The SMP service exited during the session").into()));
            }
        });
        Ok(Conn { child, stdin, alive, stopping })
    }

    pub fn request(&self, mut msg: Value, timeout: Option<Duration>) -> Result<Value, String> {
        let id = self.next.fetch_add(1, Ordering::SeqCst);
        msg["id"] = id.into();
        let (tx, rx) = mpsc::channel();
        {
            let mut conn = self.conn.lock().unwrap();
            if conn.as_ref().is_none_or(|c| !c.alive.load(Ordering::SeqCst)) {
                if let Some(mut old) = conn.take() {
                    old.stopping.store(true, Ordering::SeqCst);
                    let _ = old.child.kill();
                    let _ = old.child.wait();
                }
                *conn = Some(self.spawn()?);
            }
            self.pending.lock().unwrap().insert(id, tx);
            if let Err(e) = send(&conn.as_ref().unwrap().stdin, &msg) {
                self.pending.lock().unwrap().remove(&id);
                return Err(e);
            }
        }
        let answer = match timeout {
            Some(t) => rx.recv_timeout(t).map_err(|_| tr!("Служба SMP не ответила", "The SMP service did not answer").to_string()),
            None => rx.recv().map_err(|_| tr!("Служба SMP завершилась", "The SMP service exited").to_string()),
        };
        self.pending.lock().unwrap().remove(&id);
        answer?
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        if let Some(mut c) = self.conn.lock().unwrap().take() {
            c.stopping.store(true, Ordering::SeqCst);
            let _ = c.child.kill();
            let _ = c.child.wait();
        }
    }
}

fn dispatch(msg: Value, pending: &Pending, hooks: &Hooks, writer: &Arc<Mutex<ChildStdin>>) {
    if let Some(id) = msg.get("id").and_then(Value::as_u64) {
        if let Some(tx) = pending.lock().unwrap().remove(&id) {
            let result = match (msg.get("ok"), msg.get("error")) {
                (Some(ok), _) => Ok(ok.clone()),
                (_, Some(e)) => Err(e.as_str().unwrap_or(tr!("Ошибка службы SMP", "SMP service error")).to_owned()),
                _ => Err(tr!("Служба SMP прислала неверный ответ", "The SMP service sent an invalid answer").into()),
            };
            let _ = tx.send(result);
        }
        return;
    }
    match msg.get("event").and_then(Value::as_str) {
        Some("credentials") => {
            let Some(req) = msg.get("req").and_then(Value::as_u64) else { return };
            let name = msg.get("name").and_then(Value::as_str).unwrap_or("").to_owned();
            let enroll = msg.get("enroll").and_then(Value::as_bool).unwrap_or(false);
            let (hooks, writer) = (hooks.clone(), writer.clone());
            // The response waits on the player, so it runs in a separate thread: service response reading does not block.
            thread::spawn(move || {
                let reply = match (hooks.ask)(&name, enroll) {
                    Some((password, gender)) => json!({"reply": req, "password": password, "gender": gender}),
                    None => json!({"reply": req, "cancel": true}),
                };
                let _ = send(&writer, &reply);
            });
        }
        Some("exited") => {
            let code = msg.get("code").and_then(Value::as_i64).unwrap_or(-1);
            let error = msg.get("error").and_then(Value::as_str).map(str::to_owned);
            (hooks.exit)(code, error);
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_is_canonical_and_tolerant() {
        let c = Catalog::from_value(&json!({
            "hosted": [
                {"address": "10.0.0.1", "name": "  Vice   Beach  ", "smp": "0.3.1"},
                {"address": "10.0.0.1:7777", "name": "дубль"},
                {"address": "не адрес", "name": "x"},
                {"address": "10.0.0.2:8000", "name": "плохое\nимя"},
                {"name": "без адреса"},
            ],
            "bans": [{"address": "[::ffff:10.0.0.2]:8000"}, {"address": 5}],
        }))
        .unwrap();
        assert_eq!(
            c.hosted,
            [
                Listing { address: "10.0.0.1:7777".into(), name: "Vice Beach".into(), smp: Some("0.3.1".into()) },
                Listing { address: "10.0.0.2:8000".into(), name: "10.0.0.2:8000".into(), smp: None },
            ]
        );
        assert!(c.banned("10.0.0.2:8000"));
        assert_eq!(c.line("10.0.0.1:7777"), Line::parse("0.3"));
        assert!(Catalog::from_value(&json!({"hosted": []})).is_err());
    }

    /// A minimal HTTP server for the release index and archives: path -> body.
    fn serve(files: HashMap<String, Vec<u8>>) -> String {
        use std::io::Read;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let mut head = Vec::new();
                let mut byte = [0u8; 1];
                while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).unwrap_or(0) == 1 {
                    head.push(byte[0]);
                }
                let line = String::from_utf8_lossy(&head).lines().next().unwrap_or("").to_owned();
                let path = line.split(' ').nth(1).unwrap_or("/");
                let reply = match files.get(path) {
                    Some(body) => [format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).into_bytes(), body.clone()].concat(),
                    None => b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
                };
                let _ = stream.write_all(&reply);
            }
        });
        base
    }

    #[test]
    fn official_client_is_a_portable_only_fallback_without_an_index() {
        let hooks = Hooks { ask: Arc::new(|_, _| None), exit: Arc::new(|_, _| ()) };
        let root = crate::versions::tests::temp_dir("bundle-policy");
        let mut versions = Versions::new(root.clone(), None, hooks.clone());
        versions.enable_official_bundle();
        assert!(!versions.official_bundle);
        let mut versions = versions.with_bundle("0.9.0", "0123456789abcdef".into());
        assert!(!versions.official_bundle);
        versions.enable_official_bundle();
        assert!(versions.official_bundle);
        let source = Source { url: "https://example.org/releases.json".into(), keys: vec![] };
        let mut independent = Versions::new(root, Some(source), hooks).with_bundle("0.9.0", "0123456789abcdef".into());
        independent.enable_official_bundle();
        assert!(!independent.official_bundle, "an unavailable index cannot trigger a fallback");
    }

    #[test]
    fn manual_install_update_and_offline_removal() {
        use crate::versions::tests::{bundle, release_for, sign, signing_key, temp_dir};
        use crate::versions::IndexFile;
        let root = temp_dir("manual");
        let hooks = Hooks { ask: Arc::new(|_, _| None), exit: Arc::new(|_, _| ()) };
        let releases = [("0.6.1", bundle("0.6.1", &[])), ("0.6.2", bundle("0.6.2", &[])), ("0.7.0", bundle("0.7.0", &[]))];
        let files = releases.iter().map(|(v, data)| (format!("/{v}.zip"), data.clone())).collect();
        let archives = serve(files);
        let mut entries: Vec<_> = releases.iter().map(|(v, data)| release_for(v, data, &format!("{archives}/{v}.zip"))).collect();
        entries.push(release_for("0.7.1", b"wrong bytes", &format!("{archives}/0.7.0.zip")));
        let json = serde_json::to_vec(&IndexFile { format: 1, releases: entries }).unwrap();
        let index = serve(HashMap::from([
            ("/index".into(), json.clone()), ("/index.sig".into(), sign(&json).into_bytes()),
            ("/forged".into(), json), ("/forged.sig".into(), sign(b"other").into_bytes()),
        ]));
        let source = |name| Some(Source { url: format!("{index}/{name}"), keys: vec![signing_key().verifying_key()] });
        let versions = Versions::new(root.clone(), source("index"), hooks.clone());
        assert!(versions.inventory().installed.is_empty());
        assert_eq!(versions.inventory().available, ["0.7.1", "0.7.0", "0.6.2", "0.6.1"]);
        let steps = Mutex::new(Vec::new());
        let progress = |t| steps.lock().unwrap().push(t);
        versions.change(VersionAction::Install, "0.6.1", &progress).unwrap();
        versions.change(VersionAction::Install, "0.7.0", &progress).unwrap();
        assert!(steps.lock().unwrap().iter().any(|s| s.contains("0.6.1.zip") && s.ends_with("100%")));
        assert!(steps.lock().unwrap().iter().all(|s| !s.contains("127.0.0.1")));
        assert_eq!(versions.inventory().installed[1].update.as_deref(), Some("0.6.2"));
        versions.change(VersionAction::Update, "0.6.1", &progress).unwrap();
        assert!(!root.join("0.6.1").exists());
        assert!(root.join("0.6.2").is_dir() && root.join("0.7.0").is_dir());
        assert!(versions.change(VersionAction::Update, "0.7.0", &progress).is_err());
        assert!(root.join("0.7.0").is_dir() && !root.join("0.7.1").exists());
        assert!(versions.change(VersionAction::Update, "0.6.2", &progress).is_err());
        assert!(versions.change(VersionAction::Install, "../0.6.2", &progress).is_err());
        assert!(versions.change(VersionAction::Install, "0.8.0", &progress).is_err());
        let forged = Versions::new(root.clone(), source("forged"), hooks.clone());
        assert!(forged.inventory().catalog_error.unwrap().contains("подписи"));
        assert!(forged.change(VersionAction::Install, "0.6.1", &progress).is_err());
        assert!(!root.join("0.6.1").exists());
        let id = "0123456789abcdef";
        std::fs::write(root.join("0.6.2/.bundle-id"), id).unwrap();
        let offline = Versions::new(root.clone(), None, hooks).with_bundle("0.6.2", id.into());
        assert!(offline.inventory().catalog_error.unwrap().contains("не настроен"));
        assert_eq!(offline.inventory().installed.len(), 2);
        assert!(offline.change(VersionAction::Install, "0.6.1", &progress).is_err());
        offline.change(VersionAction::Remove, "0.6.2", &progress).unwrap();
        assert_eq!(offline.inventory().bundled.as_deref(), Some("0.6.2"));
        assert!(offline.change(VersionAction::Restore, "0.8.0", &progress).is_err());
        offline.change(VersionAction::Restore, "0.6.2", &progress).unwrap();
        assert!(!root.join(format!(".omit-bundle-{id}")).exists());
        offline.change(VersionAction::Remove, "0.7.0", &progress).unwrap();
        assert!(offline.inventory().installed.is_empty());
        std::fs::remove_dir_all(root).unwrap();
    }

    /// A version bundle whose service answers the protocol and reports its own version as the
    /// error text of the `exited` event, so the test sees which version ran the game.
    fn service_bundle(version: &str) -> Vec<u8> {
        let host = r#"import json, sys
version = json.load(open("smp-version.json"))["version"]
for line in sys.stdin:
    msg = json.loads(line)
    if msg.get("op") == "listings":
        reply = {"id": msg["id"], "ok": {"hosted": [{"address": "127.0.0.1:7777", "name": "t", "smp": "0.3"}], "bans": []}}
    elif msg.get("op") == "character_editor_v1" and msg.get("project") == "vodka" and msg.get("resolution") == "1280x720" and len(msg) == 4:
        print(json.dumps({"id": msg["id"], "ok": {"session": 2}}), flush=True)
        reply = {"event": "exited", "session": 2, "code": 0, "error": "local"}
    elif msg.get("op") == "launch":
        reply = {"id": msg["id"], "ok": {"session": 1}}
        print(json.dumps(reply), flush=True)
        reply = {"event": "exited", "session": 1, "code": 0, "error": version}
    else:
        reply = {"id": msg.get("id"), "error": "unknown op"}
    print(json.dumps(reply), flush=True)
"#;
        let python = std::env::var("PYTHON").unwrap_or_else(|_| "python".into());
        let cmd = format!("@\"{python}\" -I \"%~dp0host.py\" %*\r\n");
        let mut zip = crate::versions::tests::bundle(version, &[("host.py", host.as_bytes()), ("service.cmd", cmd.as_bytes())]);
        // Point the manifest at service.cmd: rebuild the archive with that manifest.
        let manifest = json!({"version": version, "service": ["service.cmd"]}).to_string();
        zip = {
            let mut out = std::io::Cursor::new(Vec::new());
            let mut w = zip::ZipWriter::new(&mut out);
            let mut r = zip::ZipArchive::new(std::io::Cursor::new(zip)).unwrap();
            let opts = zip::write::SimpleFileOptions::default();
            for i in 0..r.len() {
                let mut f = r.by_index(i).unwrap();
                let name = f.name().unwrap().to_string();
                w.start_file(name.as_str(), opts).unwrap();
                if name == crate::versions::MANIFEST {
                    w.write_all(manifest.as_bytes()).unwrap();
                } else {
                    std::io::copy(&mut f, &mut w).unwrap();
                }
            }
            w.finish().unwrap();
            out.into_inner()
        };
        zip
    }

    #[cfg(windows)]
    #[test]
    fn versions_download_replace_and_launch() {
        use crate::versions::tests::{release_for, sign, signing_key, temp_dir};
        use crate::versions::{IndexFile, Source, Store};
        let python = std::env::var("PYTHON").unwrap_or_else(|_| "python".into());
        if Command::new(&python).arg("--version").output().is_err() {
            eprintln!("Skipping test because Python is unavailable");
            return;
        }
        let root = temp_dir("backend");
        let old = service_bundle("0.3.1");
        let new = service_bundle("0.3.2");
        // 0.3.1 is installed; the index no longer offers it (say, a vulnerability) but has 0.3.2.
        Store::new(root.clone()).install(Version::parse("0.3.1").unwrap(), &release_for("0.3.1", &old, "https://x/"), &old[..], &mut |_, _| {}).unwrap();
        let mut files = HashMap::new();
        files.insert("/0.3.2.zip".to_string(), new.clone());
        // The archive URL must be known before the index is signed: serve twice (archive first).
        let archive_base = serve(files.clone());
        let releases = vec![release_for("0.3.2", &new, &format!("{archive_base}/0.3.2.zip"))];
        let json = serde_json::to_vec(&IndexFile { format: 1, releases }).unwrap();
        files.insert("/releases.json".to_string(), json.clone());
        files.insert("/releases.json.sig".to_string(), sign(&json).into_bytes());
        files.insert("/bad.json".to_string(), json.clone());
        files.insert("/bad.json.sig".to_string(), sign(b"other").into_bytes());
        let base = serve(files);

        let (tx, rx) = mpsc::channel();
        let hooks = Hooks { ask: Arc::new(|_, _| None), exit: Arc::new(move |code, err| { let _ = tx.send((code, err)); }) };
        let keys = vec![signing_key().verifying_key()];
        let source = Source { url: format!("{base}/releases.json"), keys: keys.clone() };
        let b = Backend::Versions(Versions::new(root.clone(), Some(source), hooks.clone()));
        assert_eq!(b.installed(), ["0.3.1"]);
        let catalog = b.listings().unwrap();
        let line = catalog.line("127.0.0.1:7777");
        assert_eq!(line, Line::parse("0.3"));
        let steps = Mutex::new(Vec::new());
        let notice = b.launch("127.0.0.1", 7777, "Тони", None, "profile", "cool_fox", line, &|t| steps.lock().unwrap().push(t)).unwrap().unwrap();
        assert!(notice.contains("Установлена SMP 0.3.2") && notice.contains("SMP 0.3.1"), "{notice}");
        assert!(steps.lock().unwrap().iter().any(|s| s.ends_with("100%")), "{:?}", steps.lock().unwrap());
        // The game ran on the new version's service; switching services did not end a game.
        assert_eq!(rx.recv_timeout(Duration::from_secs(20)).unwrap(), (0, Some("0.3.2".into())));
        assert_eq!(b.installed(), ["0.3.2"]);
        let missing = b.launch("127.0.0.1", 7777, "Тони", None, "profile", "vodka", line, &|_| {}).unwrap_err();
        assert!(missing.contains("VODKA"));
        assert!(b.open_editor("profile", "vodka").is_err());
        let installed = Store::new(root.clone()).dir(Version::parse("0.3.2").unwrap());
        for path in ["character-editor/main.lua", "gns/smp-server.exe"] {
            let path = installed.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, b"fixture").unwrap();
        }
        b.open_editor("1280x720", "vodka").unwrap();
        assert_eq!(rx.recv_timeout(Duration::from_secs(20)).unwrap(), (0, Some("local".into())));
        // Same line again: installed and offered, no download.
        let notice = b.launch("127.0.0.1", 7777, "Тони", None, "profile", "cool_fox", line, &|_| {}).unwrap().unwrap();
        assert_eq!(notice, "SMP 0.3.2");
        assert_eq!(rx.recv_timeout(Duration::from_secs(20)).unwrap(), (0, Some("0.3.2".into())));
        // A line the site does not have.
        let err = b.launch("127.0.0.1", 7777, "Тони", None, "profile", "cool_fox", Line::parse("0.4"), &|_| {}).unwrap_err();
        assert!(err.contains("нет на сайте"), "{err}");
        drop(b);

        // A forged signature: nothing is downloaded, the installed version plays with a notice.
        let forged = Source { url: format!("{base}/bad.json"), keys };
        let b = Backend::Versions(Versions::new(root.clone(), Some(forged), hooks));
        let notice = b.launch("127.0.0.1", 7777, "Тони", None, "profile", "cool_fox", line, &|_| {}).unwrap().unwrap();
        assert!(notice.starts_with("SMP 0.3.2 · ") && notice.contains("подписи"), "{notice}");
        assert_eq!(rx.recv_timeout(Duration::from_secs(20)).unwrap(), (0, Some("0.3.2".into())));
        let err = b.launch("127.0.0.1", 7777, "Тони", None, "profile", "cool_fox", Line::parse("0.5"), &|_| {}).unwrap_err();
        assert!(err.contains("скачать её не удалось"), "{err}");
        drop(b);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Exercise the service protocol across a process boundary using the test backend.
    #[test]
    fn python_bridge_round_trip() {
        let python = std::env::var("PYTHON").unwrap_or_else(|_| "python".into());
        if Command::new(&python).arg("--version").output().is_err() {
            eprintln!("Skipping test because Python is unavailable");
            return;
        }
        let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/bridge/demo_host.py");
        let (tx, rx) = mpsc::channel();
        let hooks = Hooks {
            ask: Arc::new(|name, enroll| {
                assert_eq!((name, enroll), ("Тони", false));
                Some(("секрет-123".into(), 0))
            }),
            exit: Arc::new(move |code, err| {
                let _ = tx.send((code, err));
            }),
        };
        let b = Backend::Bridge(Bridge::new(python, vec!["-I".into(), script.into()], hooks));
        let catalog = b.listings().unwrap();
        assert_eq!(catalog.hosted[0].address, "127.0.0.1:7777");
        assert_eq!(b.online("127.0.0.1", 7777), Some(Online { players: 42, max: 150 }));
        // A server without these numbers, and one that does not answer.
        assert_eq!((b.online("127.0.0.1", 7778), b.online("127.0.0.1", 7779)), (None, None));
        assert_eq!(Online::from_value(&json!({"players": 5, "max_players": 4})), None);
        assert_eq!(Online::from_value(&json!({"players": -1, "max_players": 4})), None);
        b.launch("127.0.0.1", 7777, "Тони", None, "640x360", "cool_fox", None, &|_| {}).unwrap();
        assert_eq!(rx.recv_timeout(Duration::from_secs(10)).unwrap(), (0, None));
        let Backend::Bridge(bridge) = &b else { unreachable!() };
        let err = bridge.request(json!({"op": "launch", "host": "127.0.0.1", "port": 7777, "nickname": "бан"}), None);
        assert_eq!(err.unwrap_err(), "Сервер заблокирован");
    }
}
