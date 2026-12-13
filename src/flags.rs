//! Each engine has a separate local flags file. VODKA also reads LARP_* preferences.
//!
//! The player pastes the variables in the Engines tab or copies a file of them (a list, or a
//! launch script with `set`, `export` or `$env:`). The launcher keeps the variables it accepts as
//! `NAME=VALUE` lines and the comments; the SMP client reads the file when it starts the game
//! (`engine_flags` in its `prepared_game.py`, the same rules) and applies it before the options of
//! the tab, which win over it.

use crate::i18n::{tr, trf};
use serde::Serialize;
use std::path::{Path, PathBuf};

/// Runtimes that take a flags file, and the prefix of their variables.
pub const ENGINES: &[(&str, &str)] = &[("larp", "LARP_"), ("vodka", "LARP_")];
/// Names (without the prefix) a file cannot set: SMP sets them for the session, or they would end
/// it (PRELOAD exits before the game) or hand the game to another program (TRAINER, HOST_NAME).
/// The client also keeps every other variable SMP sets for the session.
const BLOCKED: &[&str] = &["LOAD_DLLS", "SMP_DIR", "SMP_SELECT_PLAYER", "DATA_DIR", "CACHE_DIR", "GAME_DIR",
                           "DISCORD", "HOST_NAME", "TRAINER", "PRELOAD"];
const VALUE_MAX: usize = 1024;
/// A larger file is not a list of flags.
const FILE_MAX: u64 = 256 * 1024;

/// The stored flags of one runtime, as the window shows them.
#[derive(Serialize, Debug, Default, PartialEq, Eq)]
pub struct Flags {
    /// What is stored: the accepted variables and the comments.
    pub text: String,
    /// Variables in it.
    pub count: usize,
    /// Why lines of the given text were left out, in order.
    pub skipped: Vec<String>,
}

enum Line {
    Blank,
    Comment(String),
    Flag(String, String),
    NotFlag,
    Blocked(String),
    BadValue(String),
}

pub fn prefix(engine: &str) -> Option<&'static str> {
    ENGINES.iter().find(|(name, _)| *name == engine).map(|(_, prefix)| *prefix)
}

pub fn path(dir: &Path, engine: &str) -> PathBuf {
    dir.join(format!("{engine}-flags.txt"))
}

fn strip_ci<'a>(text: &'a str, start: &str) -> Option<&'a str> {
    text.get(..start.len()).filter(|head| head.eq_ignore_ascii_case(start)).map(|_| &text[start.len()..])
}

fn unquote<'a>(text: &'a str, quotes: &[char]) -> &'a str {
    let mut chars = text.chars();
    match (chars.next(), chars.next_back()) {
        (Some(first), Some(last)) if first == last && quotes.contains(&first) => &text[1..text.len() - 1],
        _ => text,
    }
}

fn parse_line(line: &str, prefix: &str) -> Line {
    let text = line.trim();
    if text.is_empty() {
        return Line::Blank;
    }
    for marker in ["#", ";", "//", "::"] {
        if let Some(rest) = text.strip_prefix(marker) {
            return Line::Comment(rest.trim().to_owned());
        }
    }
    if text.eq_ignore_ascii_case("rem") {
        return Line::Comment(String::new());
    }
    if let Some(rest) = strip_ci(text, "rem ") {
        return Line::Comment(rest.trim().to_owned());
    }
    let mut text = text;
    if let Some(rest) = strip_ci(text, "set ") {
        text = unquote(rest.trim(), &['"']);
    } else if let Some(rest) = strip_ci(text, "export ") {
        text = rest.trim();
    }
    if let Some(rest) = strip_ci(text, "$env:") {
        text = rest;
    }
    let Some((name, value)) = text.split_once('=') else { return Line::NotFlag };
    let name = name.trim().to_ascii_uppercase();
    let mut chars = name.chars();
    let shaped = chars.next().is_some_and(|c| c.is_ascii_uppercase())
        && chars.all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
    if !shaped || !name.starts_with(prefix) {
        return Line::NotFlag;
    }
    let value = unquote(value.trim(), &['"', '\'']);
    if BLOCKED.contains(&&name[prefix.len()..]) {
        return Line::Blocked(name);
    }
    if value.chars().count() > VALUE_MAX || value.chars().any(|c| (c as u32) < 32) {
        return Line::BadValue(name);
    }
    Line::Flag(name, value.to_owned())
}

/// The flags of a text as they are stored, and what was left out of it.
pub fn normalize(text: &str, prefix: &str) -> Flags {
    let mut out: Vec<String> = Vec::new();
    let mut flags = Flags::default();
    for (index, line) in text.lines().enumerate() {
        let number = index + 1;
        match parse_line(line, prefix) {
            Line::Blank => {
                if out.last().is_some_and(|last| !last.is_empty()) {
                    out.push(String::new());
                }
            }
            Line::Comment(comment) => out.push(if comment.is_empty() { "#".into() } else { format!("# {comment}") }),
            Line::Flag(name, value) => {
                flags.count += 1;
                out.push(format!("{name}={value}"));
            }
            Line::NotFlag => flags.skipped.push(trf!("строка {number}: не {prefix}ИМЯ=значение", "line {number}: not {prefix}NAME=value")),
            Line::Blocked(name) => flags.skipped.push(trf!("{name}: в SMP не применяется", "{name}: not applied under SMP")),
            Line::BadValue(name) => flags.skipped.push(trf!("{name}: недопустимое значение", "{name}: invalid value")),
        }
    }
    while out.last().is_some_and(|last| last.is_empty()) {
        out.pop();
    }
    if !out.is_empty() {
        flags.text = out.join("\n") + "\n";
    }
    flags
}

/// A file's text: UTF-8 (with or without its mark) or UTF-16 with its mark, as Windows PowerShell writes.
fn decode(bytes: &[u8]) -> String {
    let wide = |big: bool| {
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|pair| if big { u16::from_be_bytes([pair[0], pair[1]]) } else { u16::from_le_bytes([pair[0], pair[1]]) })
            .collect();
        String::from_utf16_lossy(&units)
    };
    match bytes {
        [0xFF, 0xFE, ..] => wide(false),
        [0xFE, 0xFF, ..] => wide(true),
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}

/// Reads a file the player chose.
pub fn read(file: &Path) -> Result<String, String> {
    let failed = |e: std::io::Error| trf!("Не удалось прочитать файл: {e}", "Could not read the file: {e}");
    let size = std::fs::metadata(file).map_err(failed)?.len();
    if size > FILE_MAX {
        return Err(tr!("Файл слишком большой для списка флагов.", "The file is too large for a list of flags.").into());
    }
    Ok(decode(&std::fs::read(file).map_err(failed)?))
}

/// The stored flags; a missing file means none.
pub fn load(file: &Path, prefix: &str) -> Flags {
    let text = std::fs::read(file).map(|bytes| decode(&bytes)).unwrap_or_default();
    Flags { skipped: Vec::new(), ..normalize(&text, prefix) }
}

/// Stores the accepted part of `text`; nothing left removes the file. `file` is None in the mockup.
pub fn save(file: Option<&Path>, engine: &str, text: &str) -> Result<Flags, String> {
    let prefix = prefix(engine).ok_or(tr!("У этого движка нет своих флагов.", "This engine has no flags of its own."))?;
    let flags = normalize(text, prefix);
    let Some(file) = file else { return Ok(flags) };
    let failed = |e: std::io::Error| trf!("Не удалось сохранить флаги: {e}", "Could not save the flags: {e}");
    if flags.text.is_empty() {
        match std::fs::remove_file(file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(failed(e)),
            _ => return Ok(flags),
        }
    }
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(failed)?;
    }
    let new = file.with_extension("txt.new");
    std::fs::write(&new, &flags.text).map_err(failed)?;
    std::fs::rename(&new, file).map_err(failed)?;
    Ok(flags)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_of_lists_and_launch_scripts() {
        let text = "@echo off\r\nREM larp flags\r\n:: cmd\r\n\r\n\r\nset LARP_UPSCALER=dlss\r\nset \"LARP_SHARPENING=0.5\"\r\n\
                    $env:LARP_HDR = \"1\"\r\nexport LARP_REFLEX='boost'\r\nLARP_TRAINER=1\r\nlarp_data_dir=C:\\x\r\n\
                    lARP_mouse_sens=1.5\r\nVICTORY_THIN=1\r\nLARP_LOG=a\u{7}b\r\nLARP_DLSS_PATH = D:\\Larp\\dlss \r\n\r\n";
        let flags = normalize(text, "LARP_");
        assert_eq!(flags.text, "# larp flags\n# cmd\n\nLARP_UPSCALER=dlss\nLARP_SHARPENING=0.5\nLARP_HDR=1\nLARP_REFLEX=boost\n\
                               LARP_MOUSE_SENS=1.5\nLARP_DLSS_PATH=D:\\Larp\\dlss\n");
        assert_eq!(flags.count, 6);
        assert_eq!(flags.skipped.len(), 5, "{:?}", flags.skipped);
        assert!(flags.skipped[0].contains('1') && flags.skipped[1].contains("LARP_TRAINER") && flags.skipped[2].contains("LARP_DATA_DIR"));
        // Stored text reads back the same.
        assert_eq!(normalize(&flags.text, "LARP_"), Flags { skipped: vec![], ..flags });
        assert_eq!(normalize("", "LARP_"), Flags::default());
        assert_eq!(normalize(&format!("LARP_X={}", "1".repeat(1025)), "LARP_").count, 0);
    }

    #[test]
    fn files_in_other_encodings_and_saving() {
        let wide: Vec<u8> = [0xFF, 0xFE].into_iter().chain("LARP_HDR=1".encode_utf16().flat_map(u16::to_le_bytes)).collect();
        assert_eq!(decode(&wide), "LARP_HDR=1");
        assert_eq!(decode(b"\xEF\xBB\xBFLARP_HDR=1"), "LARP_HDR=1");
        let dir = crate::versions::tests::temp_dir("flags");
        let file = path(&dir.join("SMP"), "larp");
        assert_eq!(load(&file, "LARP_"), Flags::default());
        let saved = save(Some(&file), "larp", "set LARP_HDR=1\nnope").unwrap();
        assert_eq!((saved.count, saved.skipped.len()), (1, 1));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "LARP_HDR=1\n");
        assert_eq!(load(&file, "LARP_").count, 1);
        assert!(save(Some(&file), "cool_fox", "VICTORY_X=1").is_err());
        save(Some(&file), "larp", "nope").unwrap();
        assert!(!file.exists());
        save(Some(&file), "larp", "").unwrap();
        std::fs::write(&file, vec![b'#'; FILE_MAX as usize + 1]).unwrap();
        assert!(read(&file).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
