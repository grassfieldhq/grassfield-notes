//! Reading the library at start, and what is done when it cannot be read.
//!
//! The rule: a library that is there and cannot be read is never written over. Nothing is
//! saved before the person has answered (see `app/damaged.rs`); the unreadable file is then
//! put aside under another name (`Library::set_unreadable_aside`), never removed. A copy of
//! the library is kept for each of the last days Grassfield Notes was used, so that there is
//! something to go back to.

use crate::model::{Library, Note, MAX_LIBRARY};
use crate::safefs;
use std::collections::BTreeSet;
use std::path::PathBuf;

/// The days of use a copy is kept for.
pub const DAYS_KEPT: usize = 3;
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

/// Keep `lib` as it was just read, as today's copy (written anew: a token an older version
/// kept in its file stays out of it).
pub fn keep_copy_of(lib: &Library) {
    if let Ok(json) = serde_json::to_vec_pretty(lib) {
        keep_copy(&json);
    }
}

/// Keep `json`, a library as it was just saved, as today's copy — once a day, the first
/// time. A copy that cannot be made stops nothing.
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

/// The copies that a new notebook left beside it (see `hold_last_copy`).
fn held_copies() -> Vec<PathBuf> {
    let stem = Library::data_path().file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let held = |p: &PathBuf| {
        let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        name.strip_prefix(&stem).is_some_and(|n| n.starts_with(".json.") && n.ends_with(".copy"))
    };
    let files = std::fs::read_dir(Library::data_dir()).map(|d| d.flatten().map(|e| e.path()).filter(held).collect());
    files.unwrap_or_default()
}

/// Notes erased for good leave the copies too: a copy that holds one of them is written again
/// with every other note, whole or not at all. False when one could not be: it is still as it
/// was. (A copy that cannot be read is not touched: it gives no note back either.)
pub fn forget(erased: &BTreeSet<u64>) -> bool {
    use serde_json::Value;
    let gone = |v: Option<&Value>| v.and_then(Value::as_u64).is_some_and(|id| erased.contains(&id));
    let mut done = true;
    for path in copies().into_iter().map(|(_, p)| p).chain(held_copies()) {
        let bytes = match safefs::read_regular(&path, safefs::Links::Refuse, MAX_LIBRARY) {
            Ok(b) => b,
            Err(_) => {
                done = false;
                continue;
            }
        };
        let Ok(old) = Library::parse(&bytes) else { continue };
        if !old.notes.iter().any(|n| erased.contains(&n.id)) {
            continue;
        }
        // (what this version does not know in the file stays in it)
        let Ok(mut json) = serde_json::from_slice::<Value>(&bytes) else { continue };
        if let Some(notes) = json.get_mut("notes").and_then(Value::as_array_mut) {
            notes.retain(|n| !gone(n.get("id")));
        }
        for list in ["synced_ids", "sync_erased"] {
            if let Some(ids) = json.get_mut(list).and_then(Value::as_array_mut) {
                ids.retain(|id| !gone(Some(id)));
            }
        }
        if let Some(base) = json.get_mut("synced_base").and_then(Value::as_object_mut) {
            base.retain(|id, _| !id.parse().is_ok_and(|id| erased.contains(&id)));
        }
        // it takes the place of the old one only once it is known to hold all the others
        let new = serde_json::to_vec_pretty(&json).unwrap_or_default();
        let others = old.notes.iter().filter(|n| !erased.contains(&n.id));
        let whole = Library::parse(&new).is_ok_and(|l| l.notes.iter().eq(others));
        done &= whole && safefs::write_atomic(&path, &new, 0o600).is_ok();
    }
    done
}

/// The latest copy that can be read: its day, its file and what is in it.
fn last_copy_file() -> Option<(String, PathBuf, Library)> {
    copies().into_iter().find_map(|(day, p)| {
        let bytes = safefs::read_regular(&p, safefs::Links::Refuse, MAX_LIBRARY).ok()?;
        Library::parse(&bytes).ok().map(|l| (day, p, l))
    })
}

/// The latest copy that can be read, and its day.
fn last_copy() -> Option<(String, Library)> {
    last_copy_file().map(|(day, _, lib)| (day, lib))
}

/// There is no library where it should be: said only when copies of one are there (else
/// nothing was ever saved on this computer).
pub fn gone(e: &std::io::Error) -> Option<Damaged> {
    let (day, lib) = last_copy()?;
    Some(Damaged { why: safefs::reason(e), present: false, found: Some(lib), copy_of: Some(day) })
}

/// The library is there and cannot be read (`bytes`: what is in the file, when even that
/// could be had).
pub fn damaged(why: String, bytes: Option<&[u8]>) -> Damaged {
    let in_file = bytes.and_then(readable);
    let (copy_of, copy) = last_copy().map_or((None, None), |(day, lib)| (Some(day), Some(lib)));
    let found = match (in_file, copy) {
        (Some(f), Some(c)) => Some(join(f, c)),
        (f, c) => f.or(c),
    };
    let found = found.filter(|l| !l.notes.is_empty()).map(|mut l| {
        // a note that could not be found was not erased by the person: what a sync remembers
        // of it goes, so that the repository gives it back instead of losing it too
        let here: BTreeSet<u64> = l.notes.iter().map(|n| n.id).collect();
        l.synced_ids.retain(|id| here.contains(id));
        l.synced_base.retain(|id, _| here.contains(id));
        l.sync_erased.retain(|id| here.contains(id));
        l
    });
    Damaged { why, present: true, found, copy_of }
}

/// The notes of both, the one changed last when a note is in both (with the same date, the
/// text that was read whole). The settings are the file's when it had them.
fn join(file: Library, copy: Library) -> Library {
    let unread = |text: &str| text.matches('\u{fffd}').count();
    let mut out = file;
    let file_erased = out.erasing.clone();
    // (a note erased for good may still be in a copy that could not be written again)
    for n in copy.notes.into_iter().filter(|n| !file_erased.contains(&n.id)) {
        match out.notes.iter_mut().find(|m| m.id == n.id) {
            Some(m) if n.modified > m.modified => *m = n,
            // the same text, but for what could not be read of it in the file
            Some(m) if n.modified == m.modified && unread(&m.text) > unread(&n.text) => m.text = n.text,
            Some(_) => {}
            None => out.notes.push(n),
        }
    }
    if out.next_id == 0 {
        // (the end of the file was missing, its settings with it)
        out.settings = copy.settings;
        out.expanded_tags = copy.expanded_tags;
        out.synced_ids = copy.synced_ids;
        out.synced_with = copy.synced_with;
        out.synced_base = copy.synced_base;
        out.sync_erased = copy.sync_erased;
    }
    out.next_id = out.notes.iter().map(|n| n.id).max().unwrap_or(0).max(out.next_id).max(copy.next_id);
    out
}

/// What can be read in a damaged library: everything when only some characters are wrong
/// (they show as "\u{fffd}"), else each note that is whole. A library cut short has no
/// settings: its `next_id` is 0.
pub fn readable(bytes: &[u8]) -> Option<Library> {
    let text = String::from_utf8_lossy(bytes);
    if let Ok(lib) = Library::parse(text.as_bytes()) {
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

/// The person starts anew while a good copy is there: the copy gets a name that the daily
/// ones never replace. The latest that can be read (the one whose notes were offered); with
/// none, the latest.
pub fn hold_last_copy() -> Option<PathBuf> {
    let last = last_copy_file().map(|(_, path, _)| path).or_else(|| Some(copies().into_iter().next()?.1))?;
    let to = crate::model::free_name("copy")?;
    std::fs::rename(last, &to).ok()?;
    Some(to)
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
                state_modified: 0,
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
        // the copy of the same day gives its text back; what changed since then stays
        let mut found = found;
        found.notes[0].set_state(|n| n.pinned = true);
        let all = join(found.clone(), library(207));
        assert!(all.notes[0].text == library(1).notes[0].text && all.notes[0].pinned);
        // a text written after the copy is not replaced by an older one
        found.notes[0].modified = 20;
        assert!(join(found, library(207)).notes[0].text.contains('\u{fffd}'));
        // nor one where the person wrote that character
        let mut own = library(1);
        own.notes[0].text = "\u{fffd} dans le fichier".into();
        let mut copy = library(1);
        copy.notes[0].text = "\u{fffd} dans la copie".into();
        assert_eq!(join(own, copy).notes[0].text, "\u{fffd} dans le fichier");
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
