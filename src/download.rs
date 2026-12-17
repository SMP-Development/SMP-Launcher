//! Labels for downloads described by an already verified index or feed.
use crate::i18n::english;

pub enum Package {
    Client,
    Launcher,
}

impl Package {
    fn filename(&self, url: &str, version: &str) -> String {
        let (prefix, extension) = match self {
            Self::Client => ("SMP", "zip"),
            Self::Launcher => ("SMP-Launcher", "exe"),
        };
        // Never send the URL, credentials, query, fragment, or redirect target to the window.
        // Opaque download endpoints and encoded names get a label from the signed version.
        let parsed = tauri::Url::parse(url).ok().filter(|_| !url.contains(['\\', '\r', '\n', '\t']));
        let leaf = parsed.as_ref().and_then(|u| u.path_segments()?.next_back());
        match leaf {
            Some(name)
                if name.len() <= 64
                    && name.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
                    && name.bytes().all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
                    && name.rsplit_once('.').is_some_and(|(_, ext)| ext.eq_ignore_ascii_case(extension)) =>
            {
                name.to_owned()
            }
            _ => format!("{prefix}-{version}.{extension}"),
        }
    }

    pub fn label(&self, url: &str, version: &str, bytes: u64) -> String {
        let name = self.filename(url, version);
        format!("{name} · {}", size(bytes, english()))
    }
}

fn size(bytes: u64, en: bool) -> String {
    if bytes < 1024 {
        return format!("{bytes} {}", if en { "B" } else { "Б" });
    }
    let (unit, divisor) = if bytes < 1 << 20 {
        (if en { "KiB" } else { "КиБ" }, 1024.)
    } else {
        (if en { "MiB" } else { "МиБ" }, 1048576.)
    };
    let text = format!("{:.1} {unit}", bytes as f64 / divisor);
    if en { text } else { text.replace('.', ",") }
}

/// Show the file before waiting for its first byte, then only redraw on a new percentage.
pub fn progress(mut emit: impl FnMut(u64)) -> impl FnMut(u64, u64) {
    emit(0);
    let mut last = 0;
    move |done, total| {
        let percent = done * 100 / total.max(1);
        if percent != last {
            last = percent;
            emit(percent);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::versions::request_error;

    #[test]
    fn only_a_safe_package_name_reaches_the_window() {
        let url = "https://user:pass@example.org/secret/files/client-1.0.ZIP?token=x/y.exe#secret";
        assert_eq!(Package::Client.filename(url, "1.0.0"), "client-1.0.ZIP");
        for path in ["", "download?token=secret.exe", "name%2Fsecret.exe", "name%0A.exe", "x.zip", ".exe", "a;token=x.exe"] {
            let url = format!("https://example.org/{path}");
            assert_eq!(Package::Launcher.filename(&url, "1.2.3"), "SMP-Launcher-1.2.3.exe");
        }
        assert_eq!(size(90_177_536, true), "86.0 MiB");
        assert_eq!(size(90_177_536, false), "86,0 МиБ");
        assert_eq!(size(1536, false), "1,5 КиБ");
        assert_eq!(size(42, true), "42 B");
        assert_eq!(request_error(ureq::Error::StatusCode(404)), "HTTP 404");
        assert!(!request_error(ureq::Error::BadUri(url.into())).contains("token"));
    }

    #[test]
    fn progress_starts_at_zero_and_skips_duplicate_percentages() {
        let mut steps = Vec::new();
        {
            let mut tick = progress(|percent| steps.push(percent));
            for done in [1, 200, 201, 202, 1000] {
                tick(done, 1000);
            }
        }
        assert_eq!(steps, [0, 20, 100]);
    }
}
