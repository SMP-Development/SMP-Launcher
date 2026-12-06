//! Launcher language: Russian when the Windows display language is Russian, English otherwise.
//! `SMP_LANG` (`ru` or `en`) overrides the detection. The launcher passes the chosen language to
//! the SMP service as `SMP_LANG`, so the game uses the same language as the launcher window.

use std::sync::atomic::{AtomicBool, Ordering};

static ENGLISH: AtomicBool = AtomicBool::new(false);

/// Picks the Russian or the English text of a literal.
macro_rules! tr {
    ($ru:literal, $en:literal $(,)?) => {
        if $crate::i18n::english() { $en } else { $ru }
    };
}

/// `format!` with a Russian and an English template that take the same arguments.
macro_rules! trf {
    ($ru:literal, $en:literal $(, $arg:expr)* $(,)?) => {
        if $crate::i18n::english() { format!($en $(, $arg)*) } else { format!($ru $(, $arg)*) }
    };
}

pub(crate) use {tr, trf};

pub fn english() -> bool {
    ENGLISH.load(Ordering::Relaxed)
}

pub fn set_english(on: bool) {
    ENGLISH.store(on, Ordering::Relaxed);
}

/// Language code handed to the window and to the SMP service.
pub fn code() -> &'static str {
    if english() { "en" } else { "ru" }
}

/// `true` for any language tag except Russian (`ru`, `ru-RU`, `RU_ru.UTF-8`).
pub fn english_tag(tag: &str) -> bool {
    !tag.trim().to_ascii_lowercase().starts_with("ru")
}

/// `true` unless the Windows LANGID's primary language is Russian (LANG_RUSSIAN = 0x19).
pub fn english_langid(id: u16) -> bool {
    id & 0x3ff != 0x19
}

/// The language for this run: `SMP_LANG` if set, else the system display language.
pub fn detect() -> bool {
    if let Some(tag) = std::env::var("SMP_LANG").ok().filter(|t| !t.trim().is_empty()) {
        return english_tag(&tag);
    }
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetUserDefaultUILanguage() -> u16;
        }
        // SAFETY: no arguments, no side effects; returns the user's display language.
        english_langid(unsafe { GetUserDefaultUILanguage() })
    }
    #[cfg(not(windows))]
    {
        let tag = ["LC_ALL", "LC_MESSAGES", "LANG"].iter().find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty()));
        tag.is_none_or(|t| english_tag(&t))
    }
}

#[cfg(test)]
mod tests {
    use super::{english_langid, english_tag};

    #[test]
    fn russian_is_detected_from_tags_and_langids() {
        for ru in ["ru", "ru-RU", "RU_ru.UTF-8", " ru-UA"] {
            assert!(!english_tag(ru), "{ru}");
        }
        for other in ["en", "en-US", "uk-UA", "de", "C"] {
            assert!(english_tag(other), "{other}");
        }
        assert!(!english_langid(0x0419)); // ru-RU
        assert!(!english_langid(0x0819)); // ru-MD
        assert!(english_langid(0x0409)); // en-US
        assert!(english_langid(0x0422)); // uk-UA
    }
}
