//! Reading the library at start, and what is done when it cannot be read.
//!
//! The rule: a library that is there and cannot be read is never written over. Nothing is
//! saved before the person has answered (see `app/damaged.rs`); the unreadable file is then
//! put aside under another name, never removed. A copy of the library is kept for each of
//! the last days Grassfield Notes was used, so that there is something to go back to.

use crate::model::{Library, Note};
use crate::safefs;
use std::path::{Path, PathBuf};

/// The days of use a copy is kept for.
pub const DAYS_KEPT: usize = 3;
/// Largest library read.
const MAX_LIBRARY: u64 = 1 << 30;

/// What reading the library gave.
pub enum Start {
    Library(Box<Library>),
    /// Nothing was ever saved here.
    Empty,
    /// The library is there and cannot be read, or it is gone while its copies are there.
    Damaged(Box<Damaged>),
}

/// A library that cannot be read, and what can be found again.
pub struct Damaged {
    /// what the system or the reader said
    pub why: String,
    /// the file is there (false: only its copies are)
    pub present: bool,
    /// the notes that can be read, from the file itself and from the last good copy
    pub found: Option<Library>,
    /// the day of the copy used ("2026-12-24")
    pub copy_of: Option<String>,
}

impl Damaged {
    pub fn count(&self) -> usize {
        self.found.as_ref().map_or(0, |l| l.notes.len())
    }
}

fn copies_dir() -> PathBuf {
    Library::data_dir().join("copies")
}

/// The copies kept, the latest first: their day and their file.
fn copies() -> Vec<(String, PathBuf)> {
    let mut all: Vec<(String, PathBuf)> = std::fs::read_dir(copies_dir())
        .map(|d| {
            d.flatten()
                .filter_map(|e| {
                    let name = e.file_name().to_string_lossy().to_string();
                    let day = name.strip_prefix("library-")?.strip_suffix(".json")?;
                    let dated = day.len() == 10 && day.bytes().all(|b| b.is_ascii_digit() || b == b'-');
                    dated.then(|| (day.to_string(), e.path()))
                })
                .collect()
        })
        .unwrap_or_default();
    all.sort_by(|a, b| b.0.cmp(&a.0));
    all
}

/// Keep `json`, a library as it was just read or saved, as today's copy — once a day, the
/// first time. A copy that cannot be made stops nothing.
pub fn keep_copy(json: &[u8]) {
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    let dir = copies_dir();
    let path = dir.join(format!("library-{today}.json"));
    if path.exists() {
        return;
    }
    if std::fs::create_dir_all(&dir).is_err() || !safefs::is_real_dir(&dir) {
        return;
    }
    #[cfg(unix)]
    let _ = std::fs::set_permissions(&dir, std::os::unix::fs::PermissionsExt::from_mode(0o700));
    if safefs::write_atomic(&path, json, 0o600).is_ok() {
        for (_, old) in copies().into_iter().skip(DAYS_KEPT) {
            let _ = std::fs::remove_file(old);
        }
    }
}

/// Read the library of this computer.
pub fn open() -> Start {
    let path = Library::data_path();
    let copy = || {
        copies().into_iter().find_map(|(day, p)| {
            let bytes = safefs::read_regular(&p, safefs::Links::Refuse, MAX_LIBRARY).ok()?;
            serde_json::from_slice::<Library>(&bytes).ok().map(|l| (day, l))
        })
    };
    let bytes = match safefs::read_regular(&path, safefs::Links::Follow, MAX_LIBRARY) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return match copy() {
                None => Start::Empty,
                Some((day, lib)) => Start::Damaged(Box::new(Damaged {
                    why: e.to_string(),
                    present: false,
                    found: Some(lib),
                    copy_of: Some(day),
                })),
            };
        }
        Err(e) => return Start::Damaged(Box::new(damaged(e.to_string(), None, copy()))),
    };
    match serde_json::from_slice::<Library>(&bytes) {
        Ok(lib) => {
            // (written anew: a token an older version kept in this file stays out of the copy)
            if let Ok(json) = serde_json::to_vec_pretty(&lib) {
                keep_copy(&json);
            }
            Start::Library(Box::new(lib))
        }
        Err(e) => Start::Damaged(Box::new(damaged(e.to_string(), Some(&bytes), copy()))),
    }
}

/// The library for a window that only shows it: nothing is made, moved or kept.
pub fn peek() -> Option<Library> {
    let bytes = safefs::read_regular(&Library::data_path(), safefs::Links::Follow, MAX_LIBRARY).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn damaged(why: String, bytes: Option<&[u8]>, copy: Option<(String, Library)>) -> Damaged {
    let in_file = bytes.and_then(readable);
    let (copy_of, copy) = copy.map_or((None, None), |(day, lib)| (Some(day), Some(lib)));
    let found = match (in_file, copy) {
        (Some(f), Some(c)) => Some(join(f, c)),
        (f, c) => f.or(c),
    };
    Damaged { why, present: true, found: found.filter(|l| !l.notes.is_empty()), copy_of }
}

/// The notes of both, the one changed last when a note is in both. The settings are the
/// file's when it had them.
fn join(file: Library, copy: Library) -> Library {
    let mut out = file;
    for n in copy.notes {
        match out.notes.iter_mut().find(|m| m.id == n.id) {
            Some(m) if n.modified > m.modified => *m = n,
            Some(_) => {}
            None => out.notes.push(n),
        }
    }
    if out.next_id == 0 {
        // (the end of the file was missing, its settings with it)
        out.settings = copy.settings;
        out.expanded_tags = copy.expanded_tags;
        out.synced_ids = copy.synced_ids;
    }
    out.next_id = out.notes.iter().map(|n| n.id).max().unwrap_or(0).max(out.next_id).max(copy.next_id);
    out
}

/// What can be read in a damaged library: everything when only some characters are wrong
/// (they show as "\u{fffd}"), else each note that is whole. A library cut short has no
/// settings: its `next_id` is 0.
pub fn readable(bytes: &[u8]) -> Option<Library> {
    let text = String::from_utf8_lossy(bytes);
    if let Ok(lib) = serde_json::from_str::<Library>(&text) {
        return Some(lib);
    }
    let mut rest = &text[text.find("\"notes\"")? + 7..];
    rest = &rest[rest.find('[')? + 1..];
    let mut lib = Library::default();
    // (a note begins with its id; what stands before the next one cannot be read)
    while let Some(at) = next_note(rest) {
        rest = &rest[at..];
        let mut notes = serde_json::Deserializer::from_str(rest).into_iter::<Note>();
        match notes.next() {
            Some(Ok(n)) => {
                rest = &rest[notes.byte_offset()..];
                if !lib.notes.iter().any(|m| m.id == n.id) {
                    lib.notes.push(n);
                }
            }
            _ => rest = &rest[1..],
        }
    }
    (!lib.notes.is_empty()).then_some(lib)
}

/// Where the next `{ "id": …` starts.
fn next_note(text: &str) -> Option<usize> {
    let mut from = 0;
    while let Some(i) = text[from..].find('{') {
        let at = from + i;
        if text[at + 1..].trim_start().starts_with("\"id\"") {
            return Some(at);
        }
        from = at + 1;
    }
    None
}

/// Put the unreadable library aside, under a name of its own in the same folder: it is
/// never removed and nothing is written over it. Gives its new place.
pub fn set_aside() -> std::io::Result<PathBuf> {
    let path = Library::data_path();
    let to = free_name(&path, "unreadable");
    std::fs::rename(&path, &to)?;
    Ok(to)
}

/// The person starts anew while a good copy is there: the copy gets a name that the daily
/// ones never replace.
pub fn hold_last_copy() -> Option<PathBuf> {
    let (_, last) = copies().into_iter().next()?;
    let to = free_name(&Library::data_path(), "copy");
    std::fs::rename(last, &to).ok()?;
    Some(to)
}

/// `library.WHAT-2026-12-25-101500.json` beside `path`, not taken.
fn free_name(path: &Path, what: &str) -> PathBuf {
    let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "library".into());
    let when = chrono::Local::now().format("%Y-%m-%d-%H%M%S");
    let mut to = path.with_file_name(format!("{stem}.{what}-{when}.json"));
    let mut k = 2;
    while std::fs::symlink_metadata(&to).is_ok() {
        to = path.with_file_name(format!("{stem}.{what}-{when}-{k}.json"));
        k += 1;
    }
    to
}

#[cfg(test)]
mod tests {
    use super::*;

    fn library(n: u64) -> Library {
        let mut lib = Library::default();
        lib.next_id = n;
        for id in 1..=n {
            lib.notes.push(Note {
                id,
                text: format!("# Note {id}\nÉté {{ \"id\": 9 }} \"notes\" [fin]"),
                created: 10,
                modified: 10,
                pinned: false,
                archived: false,
                trashed: false,
                attachments: vec![],
            });
        }
        lib.settings.font_size = 21.0;
        lib
    }

    #[test]
    fn one_wrong_byte_loses_no_note() {
        let mut bytes = serde_json::to_vec_pretty(&library(207)).unwrap();
        let at =
            bytes.windows(3).position(|w| w == "É".as_bytes().iter().chain(b"t").copied().collect::<Vec<_>>()).unwrap();
        bytes[at] = 0xff;
        assert!(serde_json::from_slice::<Library>(&bytes).is_err());
        let found = readable(&bytes).unwrap();
        assert_eq!((found.notes.len(), found.next_id, found.settings.font_size), (207, 207, 21.0));
        assert!(found.notes[0].text.contains('\u{fffd}') && found.notes[1].text.contains("Été"));
    }

    #[test]
    fn a_library_cut_short_gives_its_whole_notes() {
        for json in [serde_json::to_vec_pretty(&library(50)).unwrap(), serde_json::to_vec(&library(50)).unwrap()] {
            let half = readable(&json[..json.len() / 2]).unwrap();
            assert!((15..30).contains(&half.notes.len()), "{}", half.notes.len());
            assert_eq!((half.notes[14].id, half.next_id), (15, 0));
            // with the last good copy: every note, the latest text of each, the copy's settings
            let mut half = half;
            half.notes[2].text = "plus récent".into();
            half.notes[2].modified = 20;
            let all = join(half, library(50));
            assert_eq!((all.notes.len(), all.next_id, all.settings.font_size), (50, 50, 21.0));
            assert_eq!(all.notes.iter().find(|n| n.id == 3).unwrap().text, "plus récent");
        }
        assert!(readable(b"").is_none() && readable(b"\0\0\0\0").is_none() && readable(b"{\"notes\":[").is_none());
    }
}
