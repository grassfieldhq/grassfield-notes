//! Interface languages. Texts are written in French in the code; `tr` looks up the
//! translation for the chosen language (falling back to French when one is missing).

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::OnceLock;

#[path = "i18n_a.rs"]
mod table_a;
#[path = "i18n_b.rs"]
mod table_b;
#[path = "i18n_c.rs"]
mod table_c;
#[path = "i18n_d.rs"]
mod table_d;
#[path = "i18n_e.rs"]
mod table_e;
#[path = "i18n_f.rs"]
mod table_f;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang {
    Fr,
    En,
    Es,
    De,
    It,
    Pt,
}

pub const ALL: [Lang; 6] = [Lang::Fr, Lang::En, Lang::Es, Lang::De, Lang::It, Lang::Pt];

impl Lang {
    /// The language's own name, shown in the language picker.
    pub fn native_name(self) -> &'static str {
        match self {
            Lang::Fr => "Français",
            Lang::En => "English",
            Lang::Es => "Español",
            Lang::De => "Deutsch",
            Lang::It => "Italiano",
            Lang::Pt => "Português",
        }
    }
    pub fn code(self) -> &'static str {
        match self {
            Lang::Fr => "fr",
            Lang::En => "en",
            Lang::Es => "es",
            Lang::De => "de",
            Lang::It => "it",
            Lang::Pt => "pt",
        }
    }
    /// Tesseract language pack for reading text in images.
    pub fn ocr_code(self) -> &'static str {
        match self {
            Lang::Fr => "fra",
            Lang::En => "eng",
            Lang::Es => "spa",
            Lang::De => "deu",
            Lang::It => "ita",
            Lang::Pt => "por",
        }
    }
    fn index(self) -> usize {
        ALL.iter().position(|l| *l == self).unwrap_or(0)
    }
    fn from_index(i: u8) -> Lang {
        ALL.get(i as usize).copied().unwrap_or(Lang::Fr)
    }
}

static CURRENT: AtomicU8 = AtomicU8::new(0);

pub fn set(lang: Lang) {
    CURRENT.store(lang.index() as u8, Ordering::Relaxed);
}

pub fn lang() -> Lang {
    Lang::from_index(CURRENT.load(Ordering::Relaxed))
}

/// The computer's language, English when unsupported. Asked once: it is needed often.
pub fn system() -> Lang {
    static S: OnceLock<Lang> = OnceLock::new();
    *S.get_or_init(|| {
        for var in ["LC_ALL", "LC_MESSAGES", "LANG", "LANGUAGE"] {
            if let Some(l) = std::env::var(var).ok().and_then(|v| from_locale(&v)) {
                return l;
            }
        }
        system_locale().and_then(|v| from_locale(&v)).unwrap_or(Lang::En)
    })
}

/// The language of a name like "fr_FR.UTF-8" or "fr-CA": English when it is one the app
/// doesn't speak, None when the name says nothing ("C", "POSIX").
fn from_locale(name: &str) -> Option<Lang> {
    let v = name.trim().trim_matches(['"', '(', ')', ',']).to_lowercase();
    if v.is_empty() || v == "c" || v.starts_with("c.") || v == "posix" {
        return None;
    }
    let code = v.split(['_', '-', '.', '@', ':']).next().unwrap_or("");
    Some(ALL.into_iter().find(|l| l.code() == code).unwrap_or(Lang::En))
}

/// The interface language chosen in Windows.
#[cfg(target_os = "windows")]
fn system_locale() -> Option<String> {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetUserDefaultUILanguage() -> u16;
    }
    // SAFETY: takes nothing and returns a number
    let id = unsafe { GetUserDefaultUILanguage() };
    // the low ten bits are the language, the others the country
    let code = match id & 0x3FF {
        0x07 => "de",
        0x09 => "en",
        0x0A => "es",
        0x0C => "fr",
        0x10 => "it",
        0x16 => "pt",
        _ => return None,
    };
    Some(code.into())
}

/// The first of the preferred languages of macOS (apps opened from the Finder get no LANG).
#[cfg(target_os = "macos")]
fn system_locale() -> Option<String> {
    let out = std::process::Command::new("/usr/bin/defaults").args(["read", "-g", "AppleLanguages"]).output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    text.lines().map(|l| l.trim()).find(|l| !l.is_empty() && !l.starts_with(['(', ')'])).map(|l| l.to_string())
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn system_locale() -> Option<String> {
    None
}

type Row = [&'static str; 6];

fn table() -> &'static HashMap<&'static str, Row> {
    static T: OnceLock<HashMap<&'static str, Row>> = OnceLock::new();
    T.get_or_init(|| {
        let mut m = HashMap::new();
        for rows in [table_a::ROWS, table_b::ROWS, table_c::ROWS, table_d::ROWS, table_e::ROWS, table_f::ROWS] {
            m.extend(rows.iter().map(|row| (row[0], *row)));
        }
        m
    })
}

/// Translate a French interface text into the current language.
pub fn tr(fr: &'static str) -> &'static str {
    tr_in(lang(), fr)
}

/// Translate into a given language.
pub fn tr_in(l: Lang, fr: &'static str) -> &'static str {
    let s = if l == Lang::Fr {
        fr
    } else {
        match table().get(fr) {
            Some(row) if !row[l.index()].is_empty() => row[l.index()],
            _ => fr,
        }
    };
    for_platform(for_desktop(s))
}

/// In a Grassfield session the store of passwords has the name the system gives it.
fn for_desktop(s: &'static str) -> &'static str {
    if !crate::system::grassfield() {
        return s;
    }
    const NAMES: [(&str, &str); 3] =
        [("Coffre du système", "Coffre"), ("the system keyring", "your Vault"), ("System keyring", "Vault")];
    if !NAMES.iter().any(|(from, _)| s.contains(from)) {
        return s;
    }
    static CACHE: OnceLock<std::sync::Mutex<HashMap<&'static str, &'static str>>> = OnceLock::new();
    let mut map = CACHE.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    // (a few fixed texts: each is made once and kept)
    map.entry(s).or_insert_with(|| {
        let named = NAMES.iter().fold(s.to_string(), |s, (from, to)| s.replace(from, to));
        Box::leak(named.into_boxed_str())
    })
}

/// Shortcut names follow the system: "Ctrl+B" becomes "⌘B" on macOS.
fn for_platform(s: &'static str) -> &'static str {
    if !cfg!(target_os = "macos") || !(s.contains("Ctrl") || s.contains("Strg")) {
        return s;
    }
    static CACHE: OnceLock<std::sync::Mutex<HashMap<&'static str, &'static str>>> = OnceLock::new();
    let mut map = CACHE.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    // the set of interface texts is small and fixed, so each adapted text is made once and kept
    map.entry(s).or_insert_with(|| Box::leak(crate::platform::shortcut_label(s).into_owned().into_boxed_str()))
}

/// Translate a text with `{name}` placeholders, then fill them in.
pub fn trf(fr: &'static str, args: &[(&str, &dyn std::fmt::Display)]) -> String {
    trf_in(lang(), fr, args)
}

pub fn trf_in(l: Lang, fr: &'static str, args: &[(&str, &dyn std::fmt::Display)]) -> String {
    let mut s = tr_in(l, fr).to_string();
    for (name, value) in args {
        s = s.replace(&format!("{{{name}}}"), &value.to_string());
    }
    s
}

/// A text about `n` things, in its form for one or for several (`{n}` is filled in).
pub fn trn(n: usize, one: &'static str, several: &'static str, args: &[(&str, &dyn std::fmt::Display)]) -> String {
    let single = if lang() == Lang::Fr { n < 2 } else { n == 1 };
    let mut all: Vec<(&str, &dyn std::fmt::Display)> = vec![("n", &n)];
    all.extend_from_slice(args);
    trf(if single { one } else { several }, &all)
}

/// This French text has a row in the tables.
#[cfg(test)]
pub fn known(fr: &str) -> bool {
    table().contains_key(fr)
}

#[cfg(test)]
pub fn missing() -> Vec<(&'static str, Lang)> {
    let mut out = Vec::new();
    for row in table().values() {
        for l in &ALL[1..] {
            if row[l.index()].is_empty() {
                out.push((row[0], *l));
            }
        }
    }
    out
}
