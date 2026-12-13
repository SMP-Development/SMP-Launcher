//! Options of the game runtimes ("Engines" tab) and the NVIDIA shader heap.
//!
//! The options are a local file, `%LOCALAPPDATA%\SMP\engines.json`, which the SMP client reads
//! when it starts the game; the service protocol does not carry them. The client accepts the
//! same options and values in src/game/rust/settings.rs and ignores the rest.

use crate::i18n::{tr, trf};
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

const MEMORY: &[&str] = &["3072", "4096", "5120", "6144", "7168", "8192", "10240", "12288"];

const ON_OFF: &[&str] = &["1", "0"];
type Options = &'static [(&'static str, &'static [&'static str])];
/// Every runtime with its options and their values, in the order of the window.
/// An option without a stored value is left to the runtime.
macro_rules! larp_options {
    ($extra_upscaler:literal) => { &[
        // Memory
        ("streaming", &["1200", "1500", "1800", "2000", "2500", "3000"]),
        ("textures", &["0", "1", "2"]),
        ("memory", MEMORY),
        // Picture
        ("frame_rate", &["30", "40", "60"]),
        ("window", &["windowed", "borderless"]),
        ("upscaler", &["off", "dlss", "fsr", $extra_upscaler]),
        ("upscaler_scale", &["native", "ultra quality", "quality", "balanced", "performance", "ultra performance"]),
        ("sharpening", &["off", "0.25", "0.5", "0.75", "1"]),
        ("frame_generation", &["off", "2x", "3x", "4x"]),
        ("reflex", &["off", "on", "boost"]),
        ("hdr", ON_OFF),
        // Controls
        ("controls", &["auto", "mnk", "pad"]),
        ("mouse_sens", &["0.5", "0.75", "1.25", "1.5", "2.0"]),
        ("invert_y", ON_OFF),
        ("prompts", &["auto", "keys", "xbox", "playstation"]),
        ("keyboard_driving", ON_OFF),
        ("lmb_melee", ON_OFF),
        ("vehicle_camera", &["1", "auto", "0"]),
        // Performance and diagnostics
        ("shader_threads", &["low", "medium", "high", "max"]),
        ("audio_lock", ON_OFF),
        ("fps", ON_OFF),
        ("diagnostics", &["1"]),
    ] };
}
pub const OPTIONS: &[(&str, Options)] = &[
    ("vodka", larp_options!("xess")),
    ("larp", larp_options!("dittosr")),
    ("cool_fox", &[("memory", MEMORY)]),
];

/// Runtimes a player may replace with an own build, stored as the option `runtime`: the absolute
/// path of its executable. The client starts it instead of the bundled one.
pub const OWN_BUILDS: &[&str] = &["larp", "vodka", "cool_fox"];
pub const RUNTIME: &str = "runtime";
/// Strings only a build with SMP's patch has (SMP-Client `release/*.patch`): the host DLL loader
/// that starts ScriptHook VI, and the SMP layer over the frame. Without them the game starts with
/// no multiplayer. larp reads its settings as LARP_*, cool_fox (VIctory) as VICTORY_*, so the
/// player builds use distinct loader markers even for related runtimes.
const SMP_MARKS: &[(&str, &[&[u8]])] = &[
    ("larp", &[b"LARP_LOAD_DLLS", b"LARP_SMP_DIR"]),
    ("vodka", &[b"VODKA_LOAD_DLLS", b"VODKA_SMP_DIR"]),
    ("cool_fox", &[b"VICTORY_LOAD_DLLS", b"VICTORY_SMP_DIR"]),
];

/// The sources with SMP's patch, beside each bundled runtime in the SMP version folder.
pub fn sources(engine: &str) -> &'static str {
    match engine {
        "cool_fox" => "victory\\source.zip",
        "vodka" => "vodka\\source.zip",
        _ => "larp\\source.zip",
    }
}

/// A stored own-build path has the right shape; whether the file is there is the client's check.
fn own_build_path(engine: &str, value: &str) -> bool {
    let path = Path::new(value);
    OWN_BUILDS.contains(&engine)
        && path.is_absolute()
        && path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("exe"))
}

/// The runtime whose SMP settings a build reads, or None without SMP's patch.
fn family(content: &[u8]) -> Option<&'static str> {
    let has = |mark: &[u8]| content.windows(mark.len()).any(|window| window == mark);
    SMP_MARKS.iter().find(|(_, marks)| marks.iter().all(|mark| has(mark))).map(|(engine, _)| *engine)
}

/// Checks a player's own build before it is stored. Returns the runtime it is a build of, which
/// may differ from `engine` (the one open in the window), and its path as text.
pub fn check_own_build(engine: &str, exe: &Path) -> Result<(String, String), String> {
    let text = exe.to_str().ok_or(tr!("Путь к сборке содержит недопустимые символы.", "The build's path has invalid characters."))?;
    if !own_build_path(engine, text) {
        return Err(tr!("Выберите файл .exe своей сборки движка.", "Choose the .exe file of your engine build.").into());
    }
    let content = std::fs::read(exe).map_err(|e| trf!("Не удалось прочитать сборку: {e}", "Could not read the build: {e}"))?;
    let Some(found) = family(&content) else {
        let sources = sources(engine);
        return Err(trf!("Эта сборка собрана без патча SMP: с ней игра запустится без мультиплеера. Исходники {engine} с патчем — {sources} в папке версии SMP.",
                        "This build lacks SMP's patch: the game would start without multiplayer. The {engine} sources with the patch are {sources} in the SMP version folder."));
    };
    Ok((found.to_owned(), text.to_owned()))
}

fn values(engine: &str, option: &str) -> Option<&'static [&'static str]> {
    let (_, options) = OPTIONS.iter().find(|(name, _)| *name == engine)?;
    options.iter().find(|(name, _)| *name == option).map(|(_, values)| *values)
}

pub type Engines = BTreeMap<String, BTreeMap<String, String>>;

/// The stored options; a missing or damaged file means the defaults.
pub fn load(path: &Path) -> Engines {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let mut engines: Engines = serde_json::from_str(&text).unwrap_or_default();
    for (engine, options) in engines.iter_mut() {
        options.retain(|option, value| {
            values(engine, option).is_some_and(|known| known.contains(&value.as_str())) || option == RUNTIME && own_build_path(engine, value)
        });
    }
    engines.retain(|_, options| !options.is_empty());
    engines
}

/// Stores one option; an empty value returns it to the default (for `runtime`: the bundled build).
/// An own build's path must have passed `check_own_build`.
pub fn set(engines: &mut Engines, engine: &str, option: &str, value: &str) -> Result<(), String> {
    let known = values(engine, option).filter(|known| value.is_empty() || known.contains(&value));
    let own = option == RUNTIME && OWN_BUILDS.contains(&engine) && (value.is_empty() || own_build_path(engine, value));
    if known.is_none() && !own {
        return Err(tr!("Неизвестная настройка движка", "Unknown engine option").into());
    }
    if value.is_empty() {
        if let Some(options) = engines.get_mut(engine) {
            options.remove(option);
        }
        engines.retain(|_, options| !options.is_empty());
    } else {
        engines.entry(engine.into()).or_default().insert(option.into(), value.into());
    }
    Ok(())
}

pub fn save(path: &Path, engines: &Engines) -> Result<(), String> {
    let failed = |e: std::io::Error| trf!("Не удалось сохранить настройки движков: {e}", "Could not save the engine options: {e}");
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(failed)?;
    }
    let text = serde_json::to_string_pretty(engines).map_err(|e| e.to_string())?;
    let new = path.with_extension("json.new");
    std::fs::write(&new, text).map_err(failed)?;
    std::fs::rename(&new, path).map_err(failed)
}

/// The heap is a driver setting per file name; the tool covers its own name, larp.exe, by itself.
/// Not victory.exe (cool_fox): NVIDIA's own profile of another game (The Culling) holds that name,
/// and a heap written there stays after `--remove`.
/// 1024 MB suits cards with up to 8 GB, 2048 MB larger ones; 0 returns the driver's default.
const HEAPS: &[u32] = &[0, 1024, 2048];

/// State of the NVIDIA shader heap for the window.
#[derive(Serialize, Debug, PartialEq, Eq)]
pub struct ShaderHeap {
    /// False without an NVIDIA driver or an SMP version with larp.
    pub available: bool,
    /// The smallest heap among the runtimes in MB; 0: the driver's default for at least one of them.
    pub mb: u32,
}

/// Reads the report of `larp nv-profile`: one line per executable,
/// `larp.exe: profile "...", shader heap 1024 MiB (0x40000000)` or `... shader heap not set ...`.
fn parse_heap(report: &str) -> ShaderHeap {
    let heaps: Vec<u32> = report
        .lines()
        .filter_map(|line| line.split_once("shader heap "))
        .map(|(_, rest)| rest.split_once(" MiB").and_then(|(mb, _)| mb.parse().ok()).unwrap_or(0))
        .collect();
    ShaderHeap { available: !heaps.is_empty(), mb: heaps.into_iter().min().unwrap_or(0) }
}

fn arguments(mb: Option<u32>) -> Vec<String> {
    let mut args = vec!["nv-profile".to_owned()];
    match mb {
        Some(0) => args.push("--remove".into()),
        Some(mb) => args.extend(["--mb".into(), mb.to_string()]),
        None => {}
    }
    args
}

/// Reading needs no administrator rights.
pub fn shader_heap(tool: Option<PathBuf>) -> ShaderHeap {
    let Some(tool) = tool else { return parse_heap("") };
    let mut command = Command::new(&tool);
    command.args(arguments(None)).stdin(std::process::Stdio::null());
    if let Some(dir) = tool.parent() {
        command.current_dir(dir);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    match command.output() {
        Ok(out) if out.status.success() => parse_heap(&String::from_utf8_lossy(&out.stdout)),
        _ => parse_heap(""),
    }
}

/// Windows asks the player for administrator rights; the driver refuses the write without them.
pub fn set_shader_heap(tool: Option<PathBuf>, mb: u32) -> Result<ShaderHeap, String> {
    if !HEAPS.contains(&mb) {
        return Err(tr!("Неизвестный размер памяти шейдеров", "Unknown shader memory size").into());
    }
    let tool = tool.ok_or(tr!("В установленных версиях SMP нет larp.", "The installed SMP versions have no larp."))?;
    let code = run_as_administrator(&tool, &arguments(Some(mb)).join(" "))?;
    let heap = shader_heap(Some(tool));
    // A profile made by someone else keeps its own heap after the removal.
    if code != 0 || (mb != 0 && heap.mb != mb) {
        return Err(trf!("Драйвер NVIDIA не принял настройку (код {code}).", "The NVIDIA driver did not accept the setting (code {code})."));
    }
    Ok(heap)
}

#[cfg(windows)]
fn run_as_administrator(program: &Path, arguments: &str) -> Result<u32, String> {
    use std::ffi::{c_void, OsStr};
    use std::os::windows::ffi::OsStrExt;

    #[repr(C)]
    struct ShellExecuteInfo {
        size: u32,
        mask: u32,
        window: *mut c_void,
        verb: *const u16,
        file: *const u16,
        parameters: *const u16,
        directory: *const u16,
        show: i32,
        instance: *mut c_void,
        id_list: *mut c_void,
        class: *const u16,
        class_key: *mut c_void,
        hot_key: u32,
        icon: *mut c_void,
        process: *mut c_void,
    }
    #[link(name = "shell32")]
    extern "system" {
        fn ShellExecuteExW(info: *mut ShellExecuteInfo) -> i32;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn WaitForSingleObject(handle: *mut c_void, milliseconds: u32) -> u32;
        fn GetExitCodeProcess(process: *mut c_void, code: *mut u32) -> i32;
        fn CloseHandle(handle: *mut c_void) -> i32;
    }
    const NO_CLOSE_PROCESS: u32 = 0x40;
    const NO_ASYNC: u32 = 0x100;
    const CANCELLED: i32 = 1223;

    let wide = |text: &OsStr| text.encode_wide().chain([0]).collect::<Vec<u16>>();
    let verb = wide(OsStr::new("runas"));
    let file = wide(program.as_os_str());
    let parameters = wide(OsStr::new(arguments));
    let directory = wide(program.parent().unwrap_or(Path::new(".")).as_os_str());
    // SAFETY: the structure is plain data whose zero value is valid; the strings outlive the call.
    let mut info: ShellExecuteInfo = unsafe { std::mem::zeroed() };
    info.size = std::mem::size_of::<ShellExecuteInfo>() as u32;
    info.mask = NO_CLOSE_PROCESS | NO_ASYNC;
    info.verb = verb.as_ptr();
    info.file = file.as_ptr();
    info.parameters = parameters.as_ptr();
    info.directory = directory.as_ptr();
    // SAFETY: `info` is filled as ShellExecuteExW requires, and the process handle it returns
    // (SEE_MASK_NOCLOSEPROCESS) is closed once.
    unsafe {
        if ShellExecuteExW(&mut info) == 0 {
            let error = std::io::Error::last_os_error();
            return Err(match error.raw_os_error() {
                Some(CANCELLED) => tr!("Windows не получила разрешение администратора. Настройка не изменена.", "Windows did not get the administrator's permission. The setting is unchanged.").into(),
                _ => trf!("Не удалось запустить настройку драйвера: {error}", "Could not start the driver setup: {error}"),
            });
        }
        if info.process.is_null() {
            return Err(tr!("Не удалось запустить настройку драйвера.", "Could not start the driver setup.").into());
        }
        let mut code = u32::MAX;
        if WaitForSingleObject(info.process, 60_000) == 0 {
            GetExitCodeProcess(info.process, &mut code);
        }
        CloseHandle(info.process);
        Ok(code)
    }
}

#[cfg(not(windows))]
fn run_as_administrator(_: &Path, _: &str) -> Result<u32, String> {
    Err(tr!("Настройка драйвера доступна только в Windows.", "The driver setting is available on Windows only.").into())
}

#[cfg(test)]
mod tests {
    #[test]
    fn upscaler_choices_follow_the_selected_runtime() {
        let mut engines = Engines::new();
        for (engine, supported, other) in [("vodka", "xess", "dittosr"), ("larp", "dittosr", "xess")] {
            for name in ["off", "dlss", "fsr", supported] {
                set(&mut engines, engine, "upscaler", name).unwrap();
            }
            assert!(set(&mut engines, engine, "upscaler", other).is_err());
            assert_eq!(engines[engine]["upscaler"], supported);
            set(&mut engines, engine, "upscaler_scale", "performance").unwrap();
        }
        assert!(set(&mut engines, "cool_fox", "upscaler", "xess").is_err());
        assert!(set(&mut engines, "cool_fox", "upscaler_scale", "performance").is_err());
    }

    #[test]
    fn separate_vodka_settings_and_loader() {
        let mut engines = Engines::new();
        set(&mut engines, "larp", "frame_rate", "30").unwrap();
        set(&mut engines, "vodka", "frame_rate", "60").unwrap();
        assert_eq!(engines["larp"]["frame_rate"], "30");
        assert_eq!(engines["vodka"]["frame_rate"], "60");
        assert!(set(&mut engines, "vodka", "frame_rate", "0").is_err());
        assert_eq!(family(b"MZ VODKA_LOAD_DLLS VODKA_SMP_DIR"), Some("vodka"));
        assert_eq!(family(b"MZ VODKA_LOAD_DLLS LARP_SMP_DIR"), None);
        assert_eq!(sources("vodka"), "vodka\\source.zip");
    }

    use super::*;

    #[test]
    fn options_are_checked_and_survive_a_restart() {
        let dir = crate::versions::tests::temp_dir("engines");
        let path = dir.join("SMP/engines.json");
        let mut engines = load(&path);
        assert!(engines.is_empty());
        set(&mut engines, "larp", "streaming", "1800").unwrap();
        set(&mut engines, "larp", "window", "borderless").unwrap();
        set(&mut engines, "cool_fox", "memory", "6144").unwrap();
        for (engine, option, value) in [("larp", "streaming", "1"), ("cool_fox", "streaming", "1800"), ("darner", "memory", "6144"), ("x", "memory", "")] {
            assert!(set(&mut engines, engine, option, value).is_err(), "{engine} {option} {value}");
        }
        save(&path, &engines).unwrap();
        save(&path, &engines).unwrap(); // replaces the file
        assert_eq!(load(&path), engines);
        set(&mut engines, "cool_fox", "memory", "").unwrap();
        assert!(!engines.contains_key("cool_fox") && engines["larp"].len() == 2);
        std::fs::write(&path, r#"{"larp":{"streaming":"1800","fps":"7","old":"1"},"gone":{"memory":"4096"}}"#).unwrap();
        assert_eq!(serde_json::to_string(&load(&path)).unwrap(), r#"{"larp":{"streaming":"1800"}}"#);
        std::fs::write(&path, "{").unwrap();
        assert!(load(&path).is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn own_build_needs_the_smp_patch() {
        let dir = crate::versions::tests::temp_dir("own-build");
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("my-larp.exe");
        assert!(check_own_build("larp", &exe).is_err());
        std::fs::write(&exe, b"MZ larp LARP_DATA_DIR").unwrap();
        assert!(check_own_build("larp", &exe).is_err());
        std::fs::write(&exe, b"MZ larp LARP_LOAD_DLLS LARP_SMP_DIR").unwrap();
        assert!(check_own_build("larp", &dir.join("my-larp.dll")).is_err());
        assert!(check_own_build("x", &exe).is_err());
        // Picked under either runtime, a build counts as what its strings say.
        let (engine, stored) = check_own_build("cool_fox", &exe).unwrap();
        assert_eq!(engine, "larp");
        assert_eq!(check_own_build("larp", &exe).unwrap(), (engine, stored.clone()));
        let fox = dir.join("victory-fork.exe");
        std::fs::write(&fox, b"MZ victory VICTORY_LOAD_DLLS VICTORY_SMP_DIR").unwrap();
        let (fox_engine, fox_path) = check_own_build("larp", &fox).unwrap();
        assert_eq!(fox_engine, "cool_fox");
        let mut engines = Engines::new();
        set(&mut engines, "larp", RUNTIME, &stored).unwrap();
        set(&mut engines, "cool_fox", RUNTIME, &fox_path).unwrap();
        for (engine, value) in [("x", stored.as_str()), ("larp", "larp.exe"), ("larp", "C:/x/larp.txt")] {
            assert!(set(&mut engines, engine, RUNTIME, value).is_err(), "{engine} {value}");
        }
        let path = dir.join("engines.json");
        save(&path, &engines).unwrap();
        assert_eq!(load(&path)["larp"][RUNTIME], stored);
        assert_eq!(load(&path)["cool_fox"][RUNTIME], fox_path);
        std::fs::write(&path, r#"{"larp":{"runtime":"larp.exe"},"cool_fox":{"runtime":"victory.exe"},"x":{"runtime":"C:/x.exe"}}"#).unwrap();
        assert!(load(&path).is_empty());
        set(&mut engines, "larp", RUNTIME, "").unwrap();
        set(&mut engines, "cool_fox", RUNTIME, "").unwrap();
        assert!(engines.is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn shader_heap_report() {
        let set = "larp.exe: profile \"Larp (shader heap)\", shader heap 1024 MiB (0x40000000)\r\n";
        let unset = "larp.exe: in no profile, shader heap not set (the driver's 512 MiB)\r\n";
        assert_eq!(parse_heap(set), ShaderHeap { available: true, mb: 1024 });
        assert_eq!(parse_heap(&format!("{set}{unset}")), ShaderHeap { available: true, mb: 0 });
        assert_eq!(parse_heap(""), ShaderHeap { available: false, mb: 0 });
        assert_eq!(arguments(Some(1024)).join(" "), "nv-profile --mb 1024");
        assert_eq!(arguments(Some(0)).join(" "), "nv-profile --remove");
        assert!(set_shader_heap(Some("larp.exe".into()), 4096).is_err());
        assert!(set_shader_heap(None, 1024).is_err());
    }
}
