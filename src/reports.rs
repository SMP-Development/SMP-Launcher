//! Crash reports: after the game crashes, the player may send the logs of the game and of the
//! launcher to the SMP site. Nothing is sent without the player's consent (a click, or the
//! "always send" setting the player turned on). Only the log files listed in `collect` go out.

use crate::i18n::{tr, trf};
use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Where reports go. The receiver keeps them for the SMP owners (`SMP-Web/admin/reports.py`).
pub const URL: &str = "https://6mp.pro/crash-report";
/// The end of each log is kept: a crash is described at the end.
const FILE_TAIL: u64 = 4 << 20;
/// The receiver refuses larger archives.
pub const ARCHIVE_LIMIT: usize = 16 << 20;
/// Crashes older than this are not offered any more.
const OFFER_FOR: Duration = Duration::from_secs(7 * 86400);
const NOTE_LIMIT: usize = 1000;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Crash {
    /// Unix seconds of the newest crash log.
    pub time: u64,
    /// Name of the runtime that crashed ("larp", ...).
    pub engine: String,
}

fn seconds(t: SystemTime) -> u64 {
    t.duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn modified(path: &Path) -> Option<u64> {
    fs::metadata(path).and_then(|m| m.modified()).ok().map(seconds)
}

/// Files in `dir` whose names start with `prefix` and end with `suffix`, newest first.
fn newest(dir: &Path, prefix: &str, suffix: &str) -> Vec<(u64, PathBuf)> {
    let mut found: Vec<(u64, PathBuf)> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().map(|t| t.is_file()).unwrap_or(false))
        .filter(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            name.starts_with(prefix) && name.ends_with(suffix)
        })
        .filter_map(|e| Some((modified(&e.path())?, e.path())))
        .collect();
    found.sort_by(|a, b| b.cmp(a));
    found
}

/// The newest crash the player has not answered yet, if it is recent.
pub fn pending(data: &Path, answered: u64, now: SystemTime) -> Option<Crash> {
    let (time, path) = newest(&data.join("session"), "crash-", ".log").into_iter().next()?;
    if time <= answered || time + OFFER_FOR.as_secs() < seconds(now) {
        return None;
    }
    let name = path.file_name()?.to_string_lossy().into_owned();
    let engine = name.trim_start_matches("crash-").trim_end_matches(".log").to_owned();
    Some(Crash { time, engine })
}

/// The newest crash log time, answered or not: a refusal marks everything up to it as answered.
pub fn newest_crash(data: &Path) -> u64 {
    newest(&data.join("session"), "crash-", ".log").first().map(|c| c.0).unwrap_or(0)
}

fn tail(path: &Path) -> Option<Vec<u8>> {
    let mut file = fs::File::open(path).ok()?;
    let size = file.metadata().ok()?.len();
    if size > FILE_TAIL {
        file.seek(SeekFrom::Start(size - FILE_TAIL)).ok()?;
    }
    let mut out = Vec::new();
    file.take(FILE_TAIL).read_to_end(&mut out).ok()?;
    Some(out)
}

/// The SMP plugin and ScriptHook log in the game folder, which `prepared-client.json` names.
fn plugin_log(data: &Path) -> Option<PathBuf> {
    let text = fs::read_to_string(data.join("prepared-client.json")).ok()?;
    let config: serde_json::Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()?;
    let log = Path::new(config.get("game_dir")?.as_str()?).join("shvi").join("shvi.log");
    log.is_file().then_some(log)
}

/// The logs that go into a report, as (name in the archive, file). Only logs and the runtime
/// options: no game saves, no settings database, no keys.
pub fn collect(data: &Path) -> Vec<(String, PathBuf)> {
    let session = data.join("session");
    let mut files = Vec::new();
    for (_, path) in newest(&session, "crash-", ".log").into_iter().take(3) {
        files.push(path);
    }
    for name in ["launcher-game.previous.log", "launcher-game.log"] {
        files.push(session.join(name));
    }
    // Written by the client when a launch fails before the game starts: one line with the step and
    // the reason. The game's own output (smp-native-game.log) stays on the player's computer.
    files.push(session.join("smp-start-failure.log"));
    files.push(data.join("launcher.log"));
    files.push(data.join("engines.json"));
    let mut out: Vec<(String, PathBuf)> = files
        .into_iter()
        .filter(|p| p.is_file())
        .map(|p| (p.strip_prefix(data).unwrap_or(&p).to_string_lossy().replace('\\', "/"), p))
        .collect();
    if let Some(log) = plugin_log(data) {
        out.push(("game/shvi.log".into(), log));
    }
    // The title's own crash notes, one folder per world profile.
    for world in fs::read_dir(&session).into_iter().flatten().flatten() {
        let name = world.file_name().to_string_lossy().into_owned();
        if !name.starts_with("smp-open-world-") || !world.path().is_dir() {
            continue;
        }
        for title in fs::read_dir(world.path()).into_iter().flatten().flatten() {
            let dir = title.path();
            let mut notes = vec![dir.join("crashes.log")];
            notes.extend(newest(&dir.join("temp"), "", ".crash.log").into_iter().take(2).map(|c| c.1));
            for note in notes.into_iter().filter(|p| p.is_file()) {
                let entry = note.strip_prefix(data).unwrap_or(&note).to_string_lossy().replace('\\', "/");
                out.push((entry, note));
            }
        }
    }
    out
}

/// A zip of the collected logs with `report.json` (launcher version, crash, the player's note).
pub fn archive(data: &Path, version: &str, crash: Option<&Crash>, note: &str) -> Result<Vec<u8>, String> {
    let files = collect(data);
    if files.is_empty() {
        return Err(tr!("Логи не найдены.", "No logs found.").into());
    }
    let note: String = note.trim().chars().take(NOTE_LIMIT).collect();
    let mut out = std::io::Cursor::new(Vec::new());
    let mut zip = zip::ZipWriter::new(&mut out);
    let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let mut names = Vec::new();
    for (name, path) in &files {
        let Some(bytes) = tail(path) else { continue };
        zip.start_file(name.as_str(), options).map_err(|e| e.to_string())?;
        zip.write_all(&bytes).map_err(|e| e.to_string())?;
        names.push(name.clone());
    }
    let info = serde_json::json!({
        "launcher": version,
        "crash": crash,
        "note": note,
        "files": names,
        "sent": seconds(SystemTime::now()),
    });
    zip.start_file("report.json", options).map_err(|e| e.to_string())?;
    zip.write_all(info.to_string().as_bytes()).map_err(|e| e.to_string())?;
    zip.finish().map_err(|e| e.to_string())?;
    let bytes = out.into_inner();
    if bytes.len() > ARCHIVE_LIMIT {
        return Err(tr!("Логи слишком большие для отправки.", "The logs are too large to send.").into());
    }
    Ok(bytes)
}

/// Sends the archive and returns the report number the receiver gave it.
pub fn send(archive: &[u8], version: &str) -> Result<String, String> {
    let failed = |e: String| trf!("Отчёт не отправлен: {e}", "The report was not sent: {e}");
    let response = crate::versions::agent()
        .post(URL)
        .header("Content-Type", "application/zip")
        .header("X-SMP-Launcher", version)
        .send(archive)
        .map_err(|e| failed(e.to_string()))?;
    let body = response.into_body().into_with_config().limit(4096).read_to_vec().map_err(|e| failed(e.to_string()))?;
    let answer: serde_json::Value = serde_json::from_slice(&body).map_err(|e| failed(e.to_string()))?;
    answer
        .get("id")
        .and_then(|v| v.as_str())
        .filter(|id| id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
        .map(str::to_owned)
        .ok_or_else(|| failed(tr!("сайт не вернул номер отчёта", "the site returned no report number").into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("smp-reports-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("session/smp-open-world-ab/7952987A/temp")).unwrap();
        dir
    }

    #[test]
    fn pending_and_collect() {
        let data = temp("collect");
        let now = SystemTime::now();
        assert_eq!(pending(&data, 0, now), None);
        fs::write(data.join("session/crash-larp.log"), b"boom").unwrap();
        fs::write(data.join("session/launcher-game.previous.log"), b"before").unwrap();
        fs::write(data.join("session/smp-open-world-ab/7952987A/crashes.log"), b"title").unwrap();
        fs::write(data.join("session/smp-open-world-ab/7952987A/temp/game-1.crash.log"), b"note").unwrap();
        fs::write(data.join("session/smp-open-world-ab/7952987A/save.dat"), b"secret").unwrap();
        fs::write(data.join("launcher.sqlite"), b"settings").unwrap();
        fs::create_dir_all(data.join("title/shvi")).unwrap();
        fs::write(data.join("title/shvi/shvi.log"), b"plugin").unwrap();
        let config = serde_json::json!({ "game_dir": data.join("title") });
        fs::write(data.join("prepared-client.json"), config.to_string()).unwrap();
        let crash = pending(&data, 0, now).unwrap();
        assert_eq!(crash.engine, "larp");
        assert_eq!(pending(&data, crash.time, now), None, "an answered crash is not offered again");
        assert_eq!(pending(&data, 0, now + OFFER_FOR + Duration::from_secs(60)), None, "an old crash is not offered");
        assert_eq!(newest_crash(&data), crash.time);
        let mut names: Vec<_> = collect(&data).into_iter().map(|f| f.0).collect();
        names.sort();
        assert_eq!(names, [
            "game/shvi.log",
            "session/crash-larp.log",
            "session/launcher-game.previous.log",
            "session/smp-open-world-ab/7952987A/crashes.log",
            "session/smp-open-world-ab/7952987A/temp/game-1.crash.log",
        ]);
        let bytes = archive(&data, "0.3.1", Some(&crash), " упало при входе ").unwrap();
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        let mut info = String::new();
        zip.by_name("report.json").unwrap().read_to_string(&mut info).unwrap();
        let info: serde_json::Value = serde_json::from_str(&info).unwrap();
        assert_eq!(info["note"], "упало при входе");
        assert_eq!(info["crash"]["engine"], "larp");
        assert_eq!(zip.len(), 6);
        let _ = fs::remove_dir_all(&data);
    }

    #[test]
    fn native_gpu_marker_is_reportable_without_native_output() {
        let data = temp("gpu-code");
        let session = data.join("session");
        let marker = b"SMP native GPU v1\nexit=0x887A0005\nreason=0x887A0006\n";
        fs::write(session.join("crash-vodka.log"), marker).unwrap();
        fs::write(session.join("smp-native-game.log"), b"private game output").unwrap();
        fs::write(session.join("smp-native-gpu.log"), b"previous session").unwrap();

        let now = SystemTime::now();
        let crash = pending(&data, 0, now).unwrap();
        assert_eq!(crash.engine, "vodka");
        assert_eq!(pending(&data, crash.time, now), None);
        let bytes = archive(&data, "0.3.1", Some(&crash), "").unwrap();
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        assert_eq!(zip.len(), 2);
        let mut summary = Vec::new();
        zip.by_name("session/crash-vodka.log").unwrap().read_to_end(&mut summary).unwrap();
        assert_eq!(summary.as_slice(), marker);
        assert!(zip.by_name("report.json").is_ok());
        let _ = fs::remove_dir_all(&data);
    }

    #[test]
    fn a_failed_start_sends_its_reason_without_the_game_output() {
        let data = temp("start-failure");
        let session = data.join("session");
        let reason = b"SMP start failed: profile: invalid SMP starting slot\n";
        fs::write(session.join("smp-start-failure.log"), reason).unwrap();
        fs::write(session.join("smp-native-game.log"), b"private game output").unwrap();
        assert_eq!(pending(&data, 0, SystemTime::now()), None, "nothing crashed");
        let bytes = archive(&data, "0.5.3", None, "").unwrap();
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        assert_eq!(zip.len(), 2);
        let mut sent = Vec::new();
        zip.by_name("session/smp-start-failure.log").unwrap().read_to_end(&mut sent).unwrap();
        assert_eq!(sent, reason);
        let _ = fs::remove_dir_all(&data);
    }

    #[test]
    fn long_logs_keep_their_end() {
        let data = temp("tail");
        let mut big = vec![b'a'; FILE_TAIL as usize + 10];
        big.extend_from_slice(b"END");
        fs::write(data.join("session/crash-larp.log"), &big).unwrap();
        let got = tail(&data.join("session/crash-larp.log")).unwrap();
        assert_eq!(got.len() as u64, FILE_TAIL);
        assert!(got.ends_with(b"END"));
        let _ = fs::remove_dir_all(&data);
    }
}
