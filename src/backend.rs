//! Connection to SMP. The launcher does not authorize the player, go to the network,
//! or start the game by itself: the SMP service does that (`--host`), and the launcher
//! talks to it with JSON lines over stdin/stdout (the protocol is described in README).
//! Without `--host`, a mock is used.

use crate::address::endpoint;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::Duration;

const MAX_NAME: usize = 64;
const LISTINGS_TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Listing {
    pub address: String,
    pub name: String,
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

    /// `{"hosted": [{"address", "name"}], "bans": [{"address"}]}` from protocol version 1.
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
            if seen.insert(ep.address.clone()) {
                hosted.push(Listing { address: ep.address, name });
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
}

impl Backend {
    pub fn listings(&self) -> Result<Catalog, String> {
        match self {
            Backend::Demo(_) => {
                thread::sleep(Duration::from_millis(250));
                Catalog::from_value(&json!({
                    "hosted": [
                        {"address": "127.0.0.1:7777", "name": "Absolute RP · макет"},
                        {"address": "127.0.0.1:7778", "name": "Тестовый сервер · макет"},
                        {"address": "127.0.0.1:7779", "name": "Закрытый сервер · макет"},
                    ],
                    "bans": [{"address": "127.0.0.1:7779"}],
                }))
            }
            Backend::Bridge(b) => Catalog::from_value(&b.request(json!({"op": "listings"}), Some(LISTINGS_TIMEOUT))?),
        }
    }

    /// Начать сеанс. Конец сеанса придёт через `Hooks::exit`.
    pub fn launch(&self, host: &str, port: u16, nickname: &str, credentials: Option<&str>, resolution: &str) -> Result<(), String> {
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
            Backend::Bridge(b) => {
                let mut request = json!({"op": "launch", "host": host, "port": port, "nickname": nickname, "credentials": credentials});
                if resolution != "profile" {
                    request["resolution"] = json!(resolution);
                }
                b.request(request, None).map(drop)
            }
        }
    }
}

type Pending = Arc<Mutex<HashMap<u64, mpsc::Sender<Result<Value, String>>>>>;

struct Conn {
    child: Child,
    stdin: Arc<Mutex<ChildStdin>>,
    alive: Arc<AtomicBool>,
}

pub struct Bridge {
    program: String,
    args: Vec<String>,
    hooks: Hooks,
    conn: Mutex<Option<Conn>>,
    pending: Pending,
    next: AtomicU64,
}

fn send(stdin: &Mutex<ChildStdin>, msg: &Value) -> Result<(), String> {
    let mut line = serde_json::to_vec(msg).map_err(|e| e.to_string())?;
    line.push(b'\n');
    let mut w = stdin.lock().unwrap();
    w.write_all(&line).and_then(|_| w.flush()).map_err(|_| "Служба SMP не принимает запросы".to_string())
}

impl Bridge {
    pub fn new(program: String, args: Vec<String>, hooks: Hooks) -> Self {
        Bridge { program, args, hooks, conn: Mutex::new(None), pending: Default::default(), next: AtomicU64::new(1) }
    }

    fn spawn(&self) -> Result<Conn, String> {
        let mut cmd = Command::new(&self.program);
        cmd.args(&self.args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW: no black console window
        }
        let mut child = cmd.spawn().map_err(|e| format!("Не удалось запустить службу SMP ({}): {e}", self.program))?;
        let stdin = Arc::new(Mutex::new(child.stdin.take().unwrap()));
        let stdout = child.stdout.take().unwrap();
        let alive = Arc::new(AtomicBool::new(true));
        let (pending, hooks, writer, flag) = (self.pending.clone(), self.hooks.clone(), stdin.clone(), alive.clone());
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                let Ok(msg) = serde_json::from_str::<Value>(&line) else { continue };
                dispatch(msg, &pending, &hooks, &writer);
            }
            flag.store(false, Ordering::SeqCst);
            for (_, tx) in pending.lock().unwrap().drain() {
                let _ = tx.send(Err("Служба SMP завершилась".into()));
            }
            (hooks.exit)(-1, Some("Служба SMP завершилась во время сеанса".into()));
        });
        Ok(Conn { child, stdin, alive })
    }

    pub fn request(&self, mut msg: Value, timeout: Option<Duration>) -> Result<Value, String> {
        let id = self.next.fetch_add(1, Ordering::SeqCst);
        msg["id"] = id.into();
        let (tx, rx) = mpsc::channel();
        {
            let mut conn = self.conn.lock().unwrap();
            if conn.as_ref().is_none_or(|c| !c.alive.load(Ordering::SeqCst)) {
                if let Some(mut old) = conn.take() {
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
            Some(t) => rx.recv_timeout(t).map_err(|_| "Служба SMP не ответила".to_string()),
            None => rx.recv().map_err(|_| "Служба SMP завершилась".to_string()),
        };
        self.pending.lock().unwrap().remove(&id);
        answer?
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        if let Some(mut c) = self.conn.lock().unwrap().take() {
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
                (_, Some(e)) => Err(e.as_str().unwrap_or("Ошибка службы SMP").to_owned()),
                _ => Err("Служба SMP прислала неверный ответ".into()),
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
                {"address": "10.0.0.1", "name": "  Vice   Beach  "},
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
                Listing { address: "10.0.0.1:7777".into(), name: "Vice Beach".into() },
                Listing { address: "10.0.0.2:8000".into(), name: "10.0.0.2:8000".into() },
            ]
        );
        assert!(c.banned("10.0.0.2:8000"));
        assert!(Catalog::from_value(&json!({"hosted": []})).is_err());
    }

    /// Весь протокол через настоящий процесс: bridge/smp_bridge.py с макетом SMP.
    #[test]
    fn python_bridge_round_trip() {
        let python = std::env::var("PYTHON").unwrap_or_else(|_| "python".into());
        if Command::new(&python).arg("--version").output().is_err() {
            eprintln!("python не найден, тест пропущен");
            return;
        }
        let script = concat!(env!("CARGO_MANIFEST_DIR"), "/bridge/demo_host.py");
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
        b.launch("127.0.0.1", 7777, "Тони", None, "640x360").unwrap();
        assert_eq!(rx.recv_timeout(Duration::from_secs(10)).unwrap(), (0, None));
        let Backend::Bridge(bridge) = &b else { unreachable!() };
        let err = bridge.request(json!({"op": "launch", "host": "127.0.0.1", "port": 7777, "nickname": "бан"}), None);
        assert_eq!(err.unwrap_err(), "Сервер заблокирован");
    }
}
