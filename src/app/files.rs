//! Standalone Markdown files: open any .md on the computer, read it, edit it in place.

use super::*;
use crate::i18n::{tr, trf, trn};
use crate::symbols::Symbol;
use std::path::Path;
use std::time::SystemTime;

pub(super) struct OpenFile {
    pub path: PathBuf,
    pub text: String,
    saved: String,
    disk_mtime: Option<SystemTime>,
    last_edit: f64,
    last_check: f64,
    /// the file changed on disk while there were unsaved edits here
    conflict: bool,
    read_only: bool,
    /// too large to style: shown as plain text (and read-only)
    plain: bool,
    /// the line endings of the file as last read or written
    endings: Endings,
    /// no file at that path any more
    missing: bool,
    /// a save failed: tried again from this time on
    retry_at: f64,
    error: Option<String>,
    pub cache: Option<(u64, egui::text::LayoutJob)>,
    /// styling of each line, so a keystroke only restyles its line
    lines: markdown::LineCache,
    uid: u64,
}

/// How the lines of a file end. Text is edited with plain newlines; each line that did not
/// change is written back with the ending it had, new ones with the most common one.
#[derive(Clone, Debug, Default, PartialEq)]
enum Endings {
    #[default]
    Unix,
    Windows,
    /// both in one file: every line with its ending (true: Windows)
    Mixed(Vec<(String, bool)>),
}

impl Endings {
    /// The endings of a file, and its text with plain newlines.
    fn read(text: &str) -> (Endings, String) {
        let windows = text.matches("\r\n").count();
        if windows == 0 {
            return (Endings::Unix, text.to_string());
        }
        let plain = text.replace("\r\n", "\n");
        if windows == text.matches('\n').count() {
            return (Endings::Windows, plain);
        }
        let line = |l: &str| match l.strip_suffix("\r\n") {
            Some(l) => (l.to_string(), true),
            None => (l.trim_end_matches('\n').to_string(), false),
        };
        (Endings::Mixed(text.split_inclusive('\n').map(line).collect()), plain)
    }

    fn write(&self, text: &str) -> String {
        let old = match self {
            Endings::Unix => return text.to_string(),
            Endings::Windows => return text.replace('\n', "\r\n"),
            Endings::Mixed(old) => old,
        };
        let lines: Vec<&str> = text.split_inclusive('\n').collect();
        let bare = |l: &&str| l.trim_end_matches('\n').to_string();
        let same = |(a, b): &(&&str, &(String, bool))| bare(a) == b.0;
        let head = lines.iter().zip(old).take_while(same).count();
        let room = lines.len().min(old.len()) - head;
        let tail = lines.iter().rev().zip(old.iter().rev()).take(room).take_while(same).count();
        let most = old.iter().filter(|(_, w)| *w).count() * 2 >= old.len();
        let mut out = String::with_capacity(text.len() + lines.len());
        for (k, l) in lines.iter().enumerate() {
            let windows = if k < head {
                old[k].1
            } else if k >= lines.len() - tail {
                old[old.len() - (lines.len() - k)].1
            } else {
                most
            };
            match l.strip_suffix('\n') {
                Some(l) if windows => {
                    out.push_str(l);
                    out.push_str("\r\n");
                }
                _ => out.push_str(l),
            }
        }
        out
    }
}

fn mtime(p: &Path) -> Option<SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

/// What to do once a save conflict is settled.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum AfterConflict {
    Stay,
    Close,
    Quit,
}

/// A file changed on disk while it had unsaved edits here, or could not be saved: the user
/// chooses what to keep.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct ConflictPrompt {
    pub uid: u64,
    pub then: AfterConflict,
    /// it could not be saved (otherwise: it changed on disk)
    pub failed: bool,
}

/// Save a Markdown file.
///
/// Links: the path was resolved once, when the file was opened (`canonicalize` follows
/// links there), and saving writes to that resolved file only. If a link has appeared at
/// that path since, saving is refused: a link is never written through, nor silently
/// replaced.
///
/// How (see `safefs::save_document`): normally a new file with the same mode, owner,
/// group, extended attributes and ACLs is flushed and renamed over the old one, so a crash
/// never leaves a half-written file (hard links keep the old text). When that cannot keep
/// the file as it was (a folder that is not writable, an owner that cannot be given to a
/// new file), the file is written in place after a private backup of its old content.
/// A deleted file is written anew.
fn write_file(path: &Path, bytes: &[u8]) -> Result<(), String> {
    match std::fs::symlink_metadata(path) {
        Ok(m) if m.file_type().is_symlink() => {
            return Err(tr("Le fichier a été remplacé par un lien : il n’a pas été enregistré.").to_string())
        }
        Ok(m) if !m.is_file() => {
            return Err(tr("Ce n’est plus un fichier ordinaire : il n’a pas été enregistré.").to_string())
        }
        _ => {}
    }
    crate::safefs::save_document(path, bytes, &Library::data_dir().join("backups"))
        .map(|_| ())
        .map_err(|e| crate::safefs::reason(&e))
}

pub(super) fn is_markdown(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .map(|e| matches!(e.to_lowercase().as_str(), "md" | "markdown" | "mdown" | "mkd" | "txt" | "text"))
        .unwrap_or(false)
}

/// Files larger than this open read-only and without Markdown styling: editing and
/// styling them would freeze the window.
pub(super) const MAX_EDIT_BYTES: usize = 1024 * 1024;
/// Files larger than this are not opened at all.
pub(super) const MAX_OPEN_BYTES: u64 = 32 * 1024 * 1024;

/// Read a text file the user asked to open: a regular file (never a named pipe or a
/// device, which would hang the window), of a bounded size, in UTF-8.
pub(super) fn read_text(path: &Path) -> Result<String, String> {
    let bytes = crate::safefs::read_regular(path, crate::safefs::Links::Follow, MAX_OPEN_BYTES)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    String::from_utf8(bytes).map_err(|_| trf("{name} n’est pas un fichier texte (UTF-8)", &[("name", &path.display())]))
}

impl OpenFile {
    pub fn open(path: &Path, uid: u64) -> Result<Self, String> {
        let path = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        let text = read_text(&path)?;
        let (endings, text) = Endings::read(&text);
        let plain = text.len() > MAX_EDIT_BYTES;
        let read_only = plain || std::fs::metadata(&path).map(|m| m.permissions().readonly()).unwrap_or(false);
        Ok(Self {
            disk_mtime: mtime(&path),
            saved: text.clone(),
            text,
            path,
            last_edit: 0.0,
            last_check: 0.0,
            conflict: false,
            read_only,
            plain,
            endings,
            missing: false,
            retry_at: 0.0,
            error: None,
            cache: None,
            lines: Default::default(),
            uid,
        })
    }

    pub fn uid(&self) -> u64 {
        self.uid
    }

    pub fn name(&self) -> String {
        self.path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()
    }

    pub fn dir(&self) -> PathBuf {
        self.path.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| PathBuf::from("."))
    }

    pub fn dirty(&self) -> bool {
        self.text != self.saved
    }

    /// The file as a note, for exports.
    pub fn as_note(&self) -> model::Note {
        model::Note {
            id: self.uid,
            text: self.text.clone(),
            created: now(),
            modified: now(),
            pinned: false,
            archived: false,
            trashed: false,
            state_modified: 0,
            attachments: vec![],
        }
    }

    fn disk_text(&self) -> String {
        self.endings.write(&self.text)
    }

    /// The file changed on disk since it was read or saved here.
    pub fn changed_on_disk(&self) -> bool {
        mtime(&self.path) != self.disk_mtime
    }

    /// Unsaved edits that would overwrite changes made by another program.
    pub fn in_conflict(&mut self) -> bool {
        if self.dirty() && !self.read_only && (self.conflict || self.changed_on_disk()) {
            self.conflict = true;
        }
        self.conflict && self.dirty()
    }

    /// Keep this window's text in a new file next to the original ("name (my version).md").
    pub fn save_copy(&self) -> Result<PathBuf, String> {
        self.save_copy_in(&self.dir())
    }

    /// The same in another folder.
    fn save_copy_in(&self, dir: &Path) -> Result<PathBuf, String> {
        let stem = self.path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        let ext = self.path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
        let mine = tr("ma version");
        let mut last = String::new();
        for k in 1..100 {
            let name = if k == 1 { format!("{stem} ({mine}){ext}") } else { format!("{stem} ({mine} {k}){ext}") };
            match crate::safefs::write_new(&dir.join(&name), self.disk_text().as_bytes(), 0o644) {
                Ok(()) => return Ok(dir.join(name)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => last = crate::safefs::reason(&e),
            }
        }
        Err(last)
    }

    /// Give up the unsaved edits: they are kept elsewhere, or not wanted.
    fn discard(&mut self) {
        self.text = self.saved.clone();
        self.conflict = false;
        self.error = None;
        self.cache = None;
        if mtime(&self.path).is_some() {
            self.reload();
        }
    }

    pub fn save(&mut self) -> Result<(), String> {
        if self.read_only {
            return Err(tr("Ce fichier est en lecture seule.").to_string());
        }
        if let Err(e) = write_file(&self.path, self.disk_text().as_bytes()) {
            // a save that failed half way puts the old text back, with a new date: that is
            // not a change made by another program
            if read_text(&self.path).is_ok_and(|t| t == self.endings.write(&self.saved)) {
                self.disk_mtime = mtime(&self.path);
            }
            return Err(e);
        }
        self.saved = self.text.clone();
        self.endings = Endings::read(&self.disk_text()).0;
        self.disk_mtime = mtime(&self.path);
        self.conflict = false;
        self.missing = false;
        self.error = None;
        Ok(())
    }

    fn reload(&mut self) {
        match read_text(&self.path) {
            Ok(t) => {
                let (endings, t) = Endings::read(&t);
                self.endings = endings;
                if t.len() > MAX_EDIT_BYTES {
                    self.plain = true;
                    self.read_only = true;
                }
                self.saved = t.clone();
                self.text = t;
                self.disk_mtime = mtime(&self.path);
                self.conflict = false;
                self.missing = false;
                self.error = None;
                self.cache = None;
            }
            Err(e) => self.error = Some(e),
        }
    }

    /// Follow changes made by other programs.
    fn check_disk(&mut self, now_t: f64) {
        if now_t - self.last_check < 1.5 {
            return;
        }
        self.last_check = now_t;
        let m = mtime(&self.path);
        self.missing = m.is_none();
        if self.missing {
            return;
        }
        if m != self.disk_mtime {
            if self.dirty() {
                self.conflict = true;
            } else {
                self.reload();
            }
        }
    }

    /// Resolve a picture or link target written in the file: only inside the file's own
    /// folder (no absolute path, no "..", no link leading out of it).
    pub fn resolve(&self, target: &str) -> Option<PathBuf> {
        crate::safefs::confine(&self.dir(), target)
    }
}

/// Where "Ajouter à mes notes" puts a file when another window owns the library.
pub(super) fn inbox_dir() -> PathBuf {
    Library::data_dir().join("inbox")
}

#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct InboxItem {
    pub text: String,
    pub base_dir: PathBuf,
}

impl GrassApp {
    pub(super) fn open_files(&mut self, ctx: &egui::Context, paths: Vec<PathBuf>) {
        for p in paths {
            let canon = p.canonicalize().unwrap_or_else(|_| p.clone());
            if let Some(i) = self.files.iter().position(|f| f.path == canon) {
                self.active_file = Some(i);
                continue;
            }
            self.file_seq += 1;
            match OpenFile::open(&p, self.file_seq) {
                Ok(f) => {
                    self.files.push(f);
                    self.active_file = Some(self.files.len() - 1);
                }
                Err(e) => self.notify(ctx, trf("Impossible d’ouvrir le fichier : {e}", &[("e", &e)])),
            }
        }
    }

    fn close_file(&mut self, i: usize) {
        if i >= self.files.len() {
            return;
        }
        // never save silently over a file another program changed, nor close one that
        // cannot be saved: ask first
        if let Some(p) = self.unsettled(i, AfterConflict::Close) {
            self.active_file = Some(i);
            self.conflict_prompt = Some(p);
            return;
        }
        self.files.remove(i);
        // the file on screen stays on screen when another one is closed
        self.active_file = match self.active_file {
            _ if self.files.is_empty() => None,
            Some(a) if a > i => Some(a - 1),
            Some(a) => Some(a.min(self.files.len() - 1)),
            None => None,
        };
    }

    /// Save a file, or say what the user has to choose about it.
    fn unsettled(&mut self, i: usize, then: AfterConflict) -> Option<ConflictPrompt> {
        let f = &mut self.files[i];
        if f.in_conflict() {
            return Some(ConflictPrompt { uid: f.uid, then, failed: false });
        }
        if f.dirty() {
            if let Err(e) = f.save() {
                f.error = Some(e);
                return Some(ConflictPrompt { uid: f.uid, then, failed: true });
            }
        }
        None
    }

    /// The first file that needs a choice before the window closes.
    fn next_unsettled(&mut self) -> bool {
        for i in 0..self.files.len() {
            if let Some(p) = self.unsettled(i, AfterConflict::Quit) {
                self.show_settings = false;
                self.active_file = Some(i);
                self.conflict_prompt = Some(p);
                return true;
            }
        }
        false
    }

    /// Export an open file, at `at` (chosen in a Save panel) or in the default export folder.
    pub(super) fn write_file_export(&mut self, ctx: &egui::Context, i: usize, fmt: Format, at: Option<PathBuf>) {
        let f = &self.files[i];
        let note = f.as_note();
        let res = match at {
            Some(p) => export::export_note_at(&note, fmt, &p, &f.dir()),
            None => export::export_note_with(&note, fmt, &Self::export_dir(), &f.dir()),
        };
        let msg = match res {
            Ok(p) => trf("Exporté : {0}", &[("0", &p.display())]),
            Err(e) => trf("Export impossible : {e}", &[("e", &e)]),
        };
        self.notify(ctx, msg);
    }

    /// Before the window closes: notes that could not be saved, a drawing in progress and
    /// files with unsaved changes are settled with the user.
    pub(super) fn check_quit(&mut self, ctx: &egui::Context) {
        if !ctx.input(|i| i.viewport().close_requested()) || self.screenshot.is_some() {
            return;
        }
        if self.dirty {
            self.save_now();
        }
        let changed_sketch = self.sketcher.as_ref().is_some_and(|s| s.changed());
        let changed_crop = self.image_editor.as_ref().is_some_and(|e| e.changed());
        let ask = if changed_sketch {
            Some(Confirm::LeaveSketch)
        } else if changed_crop {
            Some(Confirm::LeaveCrop)
        } else if self.dirty && self.save_error.is_some() {
            Some(Confirm::QuitUnsaved)
        } else {
            None
        };
        if let Some(c) = ask {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.confirm = Some(c);
        } else if self.next_unsettled() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
    }

    /// The "Keep mine / Keep theirs / Save as" question for a file in conflict.
    pub(super) fn conflict_window(&mut self, ctx: &egui::Context) {
        let Some(prompt) = self.conflict_prompt else { return };
        let Some(i) = self.files.iter().position(|f| f.uid == prompt.uid) else {
            self.conflict_prompt = None;
            return;
        };
        let t = self.theme();
        let name = self.files[i].name();
        #[derive(PartialEq)]
        enum Choice {
            Mine,
            Theirs,
            SaveAs,
            Cancel,
        }
        let mut choice = None;
        dialog(ctx, "file-conflict").show(ctx, |ui| {
            ui.set_max_width(480.0);
            let failed = prompt.failed;
            let title = if failed {
                trf("« {name} » n’a pas pu être enregistré", &[("name", &name)])
            } else {
                trf("« {name} » a été modifié par un autre programme pendant que vous le modifiiez ici.", &[("name", &name)])
            };
            let what = if failed {
                trf(
                    "{e}\nVos changements n’existent que dans cette fenêtre. « Enregistrer sous… » les garde dans un autre fichier.",
                    &[("e", &self.files[i].error.clone().unwrap_or_default())],
                )
            } else {
                tr("Quelle version garder ? « Enregistrer sous… » garde les deux : votre version va dans un nouveau fichier.").to_string()
            };
            ui.label(egui::RichText::new(title).font(FontId::new(16.0, FontFamily::Name("bold".into()))).color(t.text));
            ui.add_space(4.0);
            ui.label(egui::RichText::new(what).color(t.muted));
            ui.add_space(10.0);
            ui.horizontal_wrapped(|ui| {
                if ui.button(if failed { tr("Réessayer") } else { tr("Garder ma version") }).clicked() {
                    choice = Some(Choice::Mine);
                }
                if ui.button(tr("Enregistrer sous…")).clicked() {
                    choice = Some(Choice::SaveAs);
                }
                if ui.button(if failed { tr("Abandonner mes changements") } else { tr("Garder la leur") }).clicked() {
                    choice = Some(Choice::Theirs);
                }
                if ui.button(tr("Annuler")).clicked() || escape(ui.ctx()) {
                    choice = Some(Choice::Cancel);
                }
            });
        });
        let Some(choice) = choice else { return };
        self.conflict_prompt = None;
        let settled = match choice {
            Choice::Mine => match self.files[i].save() {
                Ok(()) => true,
                Err(e) => {
                    // the question comes back with the new reason
                    self.files[i].error = Some(e);
                    self.conflict_prompt = Some(ConflictPrompt { failed: true, ..prompt });
                    false
                }
            },
            Choice::Theirs => {
                self.files[i].discard();
                true
            }
            Choice::SaveAs if self.screenshot.is_none() && crate::portal::available() => {
                let f = &self.files[i];
                let rx = crate::portal::ask(
                    ctx,
                    tr("Enregistrer sous…").to_string(),
                    crate::portal::Ask::Save { name: f.name() },
                    Some(f.dir()),
                );
                self.save_as_panel = Some((prompt, rx));
                false
            }
            Choice::SaveAs => match self.save_file_copy(i) {
                Ok(p) => {
                    self.notify(ctx, trf("Votre version est enregistrée dans {0}", &[("0", &p.display())]));
                    self.files[i].discard();
                    true
                }
                Err(e) => {
                    self.notify(ctx, trf("Fichier non enregistré : {e}", &[("e", &e)]));
                    false
                }
            },
            Choice::Cancel => false,
        };
        if settled {
            self.after_conflict(ctx, i, prompt.then);
        }
    }

    /// The answer of the Save panel opened by "Save as…" in a conflict.
    pub(super) fn poll_save_as(&mut self, ctx: &egui::Context) {
        let Some((_, rx)) = &self.save_as_panel else { return };
        let answer = match rx.try_recv() {
            Ok(a) => a,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => crate::portal::Answer::Unavailable,
        };
        let Some((prompt, _)) = self.save_as_panel.take() else { return };
        let Some(i) = self.files.iter().position(|f| f.uid == prompt.uid) else { return };
        let saved = match answer {
            crate::portal::Answer::Files(p) if !p.is_empty() => {
                let text = self.files[i].disk_text();
                crate::safefs::write_atomic(&p[0], text.as_bytes(), 0o644)
                    .map(|_| p[0].clone())
                    .map_err(|e| crate::safefs::reason(&e))
            }
            crate::portal::Answer::Unavailable => self.save_file_copy(i),
            // cancelled: the question comes back
            _ => {
                self.conflict_prompt = Some(prompt);
                return;
            }
        };
        match saved {
            Ok(p) => {
                self.notify(ctx, trf("Votre version est enregistrée dans {0}", &[("0", &p.display())]));
                self.files[i].discard();
                self.after_conflict(ctx, i, prompt.then);
            }
            Err(e) => {
                self.notify(ctx, trf("Fichier non enregistré : {e}", &[("e", &e)]));
                self.conflict_prompt = Some(prompt);
            }
        }
    }

    fn after_conflict(&mut self, ctx: &egui::Context, i: usize, then: AfterConflict) {
        match then {
            AfterConflict::Stay => {}
            AfterConflict::Close => self.close_file(i),
            AfterConflict::Quit => {
                if !self.next_unsettled() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
    }

    /// Keep this window's version of a file in a new one: next to it, or with the exports
    /// when that folder cannot be written.
    fn save_file_copy(&self, i: usize) -> Result<PathBuf, String> {
        let f = &self.files[i];
        f.save_copy().or_else(|e| {
            let dir = Self::export_dir();
            std::fs::create_dir_all(&dir).map_err(|_| e.clone())?;
            f.save_copy_in(&dir).map_err(|_| e)
        })
    }

    /// Last chance when the app ends without a chance to ask (logout, a signal):
    /// edits in conflict are kept in a copy next to the file, never written over it.
    pub(super) fn save_files_on_exit(&mut self) {
        for f in &mut self.files {
            if !f.dirty() {
                continue;
            }
            if !f.in_conflict() && f.save().is_ok() {
                continue;
            }
            if f.save_copy().is_err() {
                let dir = Library::data_dir().join("recovered");
                let _ = std::fs::create_dir_all(&dir);
                let _ = f.save_copy_in(&dir);
            }
        }
    }

    /// Save edited files a moment after typing stops, and follow outside changes.
    pub(super) fn tick_files(&mut self, ctx: &egui::Context) {
        let now_t = ctx.input(|i| i.time);
        let mut errors = Vec::new();
        for f in &mut self.files {
            f.check_disk(now_t);
            if f.dirty() && !f.conflict && !f.read_only && now_t - f.last_edit > 1.0 && now_t >= f.retry_at {
                // changed on disk since the last check: never write over it unasked
                if f.in_conflict() {
                    continue;
                }
                if let Err(e) = f.save() {
                    // (said once; the banner stays while it is tried again)
                    if f.error.as_ref() != Some(&e) {
                        errors.push(e.clone());
                    }
                    f.error = Some(e);
                    f.retry_at = now_t + 10.0;
                }
            }
        }
        if !self.files.is_empty() {
            ctx.request_repaint_after(std::time::Duration::from_millis(1500));
        }
        for e in errors {
            self.notify(ctx, trf("Fichier non enregistré : {e}", &[("e", &e)]));
        }
    }

    /// Copy a file into the library as a note (pictures next to it become attachments).
    pub(super) fn add_text_to_library(&mut self, ctx: &egui::Context, text: &str, base_dir: &Path) -> Option<u64> {
        let id = self.lib.new_note(String::new());
        let mut out = String::with_capacity(text.len());
        for line in text.split_inclusive('\n') {
            if let Some(name) = crate::model::image_ref(line) {
                // only pictures inside the file's own folder come along: the library is
                // synced, so a path to any other file on the computer is never copied in
                let picture = crate::safefs::confine(base_dir, name).filter(|p| {
                    attach::kind_of(p, crate::safefs::Links::Refuse).map(|k| k.is_picture()).unwrap_or(false)
                });
                if let Some(p) = picture {
                    if let Ok(a) = attach::store(id, &p) {
                        let nl = if line.ends_with('\n') { "\n" } else { "" };
                        out.push_str(&crate::model::image_line(&a.name));
                        out.push_str(nl);
                        if let Some(n) = self.lib.get_mut(id) {
                            n.attachments.push(a);
                        }
                        continue;
                    }
                }
            }
            out.push_str(line);
        }
        if let Some(n) = self.lib.get_mut(id) {
            n.text = out;
        }
        self.mark_dirty(ctx);
        Some(id)
    }

    fn add_file_to_library(&mut self, ctx: &egui::Context, i: usize) {
        let (text, dir, name) = {
            let f = &self.files[i];
            (f.text.clone(), f.dir(), f.name())
        };
        if self.persist {
            if let Some(id) = self.add_text_to_library(ctx, &text, &dir) {
                self.filter = Filter::All;
                self.selected = Some(id);
                self.notify(ctx, trf("« {name} » ajouté à vos notes", &[("name", &name)]));
            }
        } else if self.other_instance {
            // the window that owns the library picks it up within a few seconds
            let item = InboxItem { text, base_dir: dir };
            let path = inbox_dir().join(format!("{}.json", chrono::Local::now().format("%Y%m%d-%H%M%S%3f")));
            let ok = std::fs::create_dir_all(inbox_dir()).is_ok()
                && serde_json::to_vec(&item)
                    .ok()
                    .is_some_and(|s| crate::safefs::write_atomic(&path, &s, 0o600).is_ok());
            let msg = if ok {
                trf("« {name} » envoyé à vos notes dans l’autre fenêtre", &[("name", &name)])
            } else {
                tr("Impossible d’ajouter le fichier à vos notes").to_string()
            };
            self.notify(ctx, msg);
        }
    }

    /// Bring in files added from other windows.
    pub(super) fn poll_inbox(&mut self, ctx: &egui::Context) {
        if !self.persist {
            return;
        }
        let t = ctx.input(|i| i.time);
        if t - self.last_inbox_check < 3.0 {
            return;
        }
        self.last_inbox_check = t;
        // an item only goes away once the note made from it is saved
        if !self.inbox_taken.is_empty() {
            if self.dirty {
                self.save_now();
            }
            if self.dirty {
                return;
            }
            for p in std::mem::take(&mut self.inbox_taken) {
                let _ = std::fs::remove_file(p);
            }
        }
        let Ok(rd) = std::fs::read_dir(inbox_dir()) else { return };
        let mut added = 0;
        let mut unreadable = 0;
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().and_then(|x| x.to_str()) != Some("json") {
                continue;
            }
            let item = crate::safefs::read_regular(&p, crate::safefs::Links::Refuse, 4 * MAX_OPEN_BYTES)
                .ok()
                .and_then(|b| serde_json::from_slice::<InboxItem>(&b).ok());
            match item {
                Some(item) => {
                    if self.add_text_to_library(ctx, &item.text, &item.base_dir).is_some() {
                        added += 1;
                    }
                    self.inbox_taken.push(p);
                }
                None => {
                    // kept under another name, so it is neither lost nor read again and again
                    let _ = std::fs::rename(&p, p.with_extension("json.unreadable"));
                    unreadable += 1;
                }
            }
        }
        if added > 0 {
            self.save_now();
            self.notify(ctx, trn(added, "{n} fichier ajouté à vos notes", "{n} fichiers ajoutés à vos notes", &[]));
        }
        if unreadable > 0 {
            self.notify(
                ctx,
                trf(
                    "Un fichier envoyé à vos notes est illisible. Il est gardé dans {0}",
                    &[("0", &inbox_dir().display())],
                ),
            );
        }
    }

    fn file_texture(&mut self, ctx: &egui::Context, p: &Path) -> Option<egui::TextureHandle> {
        let m = mtime(p);
        if let Some((when, tex)) = self.file_thumbs.get(p) {
            if *when == m {
                return tex.clone();
            }
        }
        let tex = attach::load_picture(p, crate::safefs::Links::Refuse).map(|img| {
            let small = img.thumbnail(1000, 1000).to_rgba8();
            let ci = egui::ColorImage::from_rgba_unmultiplied(
                [small.width() as usize, small.height() as usize],
                small.as_raw(),
            );
            ctx.load_texture(format!("file-pic-{}", p.display()), ci, egui::TextureOptions::LINEAR)
        });
        self.file_thumbs.insert(p.to_path_buf(), (m, tex.clone()));
        tex
    }

    /// Insert pictures dropped on an open file: copied next to it, referenced relatively.
    pub(super) fn add_pictures_to_file(&mut self, ctx: &egui::Context, i: usize, pics: Vec<PathBuf>) {
        // a picture added to a file that cannot be saved would be lost with it
        if self.files[i].read_only || self.files[i].error.is_some() {
            self.notify(ctx, tr("Ce fichier ne peut pas être modifié : l’image n’a pas été ajoutée."));
            return;
        }
        let dir = self.files[i].dir();
        for p in pics {
            let target = if p.parent() == Some(dir.as_path()) {
                p.clone()
            } else {
                let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                let mut dst = dir.join(&name);
                let mut k = 2;
                while dst.exists() {
                    dst = dir.join(format!("{k}-{name}"));
                    k += 1;
                }
                if let Err(e) = std::fs::copy(&p, &dst) {
                    self.notify(ctx, trf("Impossible de joindre {0} : {e}", &[("0", &p.display()), ("e", &e)]));
                    continue;
                }
                dst
            };
            let rel =
                target.file_name().map(|n| crate::inline::percent_encode(&n.to_string_lossy())).unwrap_or_default();
            let f = &mut self.files[i];
            if !f.text.ends_with('\n') && !f.text.is_empty() {
                f.text.push('\n');
            }
            f.text.push_str(&format!("![]({rel})\n"));
            f.last_edit = ctx.input(|x| x.time);
            f.cache = None;
        }
    }

    pub(super) fn file_view(&mut self, ui: &mut egui::Ui) {
        let t = self.theme();
        let ctx = ui.ctx().clone();
        let Some(i) = self.active_file.filter(|i| *i < self.files.len()) else {
            self.active_file = None;
            return;
        };
        // keyboard: save, close, reading/editing
        let covered = self.modal_open();
        let (save_now, close_now) = ctx.input_mut(|inp| {
            if covered {
                return (false, false);
            }
            (
                inp.consume_shortcut(&KeyboardShortcut::new(Modifiers::COMMAND, Key::S)),
                inp.consume_shortcut(&KeyboardShortcut::new(Modifiers::COMMAND, Key::W)),
            )
        });
        if save_now {
            match self.unsettled(i, AfterConflict::Stay) {
                Some(p) => self.conflict_prompt = Some(p),
                None => self.notify(&ctx, tr("Fichier enregistré")),
            }
        }
        if close_now {
            self.close_file(i);
            return;
        }

        let mut close_tab: Option<usize> = None;
        let mut action_add = false;
        let mut export_fmt: Option<Format> = None;
        let mut toggle_reading = false;
        egui::Panel::top("file-top")
            .frame(egui::Frame::new().fill(t.list_bg).inner_margin(Margin { left: 0, right: 0, top: 0, bottom: 8 }))
            .show(ui, |ui| {
                let room = chrome::bar(ui, &t, chrome::Column { first: true, last: true, margin: 0.0 });
                let mut bar = ui.new_child(
                    egui::UiBuilder::new().max_rect(room).layout(Layout::left_to_right(Align::Center)).id_salt("tabs"),
                );
                {
                    let ui = &mut bar;
                    let back = tr("Revenir à la bibliothèque (les fichiers restent ouverts)");
                    let ways = [
                        chrome::Tool::new(Symbol::ChevronLeft, back),
                        chrome::Tool::new(Symbol::Plus, tr("Ouvrir un fichier Markdown (Ctrl+O)")),
                    ];
                    let answers = chrome::group(ui, &t, &ways);
                    if answers[0].clicked() {
                        self.active_file = None;
                    }
                    if answers[1].clicked() {
                        self.actions.push(Action::PickFiles(Purpose::OpenFile));
                    }
                    // the open files: many of them scroll sideways, the bar keeps its height
                    egui::ScrollArea::horizontal()
                        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                        .show(ui, |ui| {
                            for (k, f) in self.files.iter().enumerate() {
                                let mut label = f.name();
                                if f.dirty() {
                                    label.push_str(" •");
                                }
                                let sel = k == i;
                                egui::Frame::new()
                                    .fill(if sel { t.text.gamma_multiply(0.08) } else { Color32::TRANSPARENT })
                                    .corner_radius(13.0)
                                    .inner_margin(Margin { left: 12, right: 2, top: 1, bottom: 1 })
                                    .show(ui, |ui| {
                                        ui.spacing_mut().item_spacing.x = 4.0;
                                        ui.set_max_height(24.0);
                                        let ink = if sel { t.text } else { t.muted };
                                        let name = egui::Label::new(egui::RichText::new(label).color(ink));
                                        let r = ui.add(name.selectable(false).sense(Sense::click()));
                                        if r.on_hover_text(f.path.display().to_string()).clicked() {
                                            self.active_file = Some(k);
                                        }
                                        if chrome::small(ui, &t, Symbol::CloseGlyph, tr("Fermer (Ctrl+W)")).clicked() {
                                            close_tab = Some(k);
                                        }
                                    });
                            }
                        });
                }
                let (path_s, dir, ro, dirty) = {
                    let f = &self.files[i];
                    (f.path.display().to_string(), f.dir(), f.read_only, f.dirty().then_some(f.error.is_some()))
                };
                ui.horizontal(|ui| {
                    ui.add_space(16.0);
                    let status = if ro {
                        tr("Lecture seule")
                    } else if dirty == Some(true) {
                        tr("Non enregistré")
                    } else if dirty.is_some() {
                        tr("Enregistrement…")
                    } else {
                        tr("Enregistré")
                    };
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.add_space(16.0);
                        let (symbol, label, tip) = if self.file_reading {
                            (Symbol::Pencil, tr("Modifier"), tr("Passer en mode édition"))
                        } else {
                            (Symbol::Book, tr("Lecture"), tr("Masquer les symboles Markdown et lire tranquillement"))
                        };
                        ui.add_enabled_ui(!ro || !self.file_reading, |ui| {
                            if chrome::button(ui, &t, Some(symbol), label, true).on_hover_text(tip).clicked() {
                                toggle_reading = true;
                            }
                        });
                        ui.add_enabled_ui(self.persist || self.other_instance, |ui| {
                            let tip = tr("Copier ce fichier dans Grassfield Notes, avec ses images");
                            let add = chrome::button(ui, &t, Some(Symbol::Download), tr("Ajouter à mes notes"), false);
                            action_add = add.on_hover_text(tip).clicked();
                        });
                        let folder = chrome::button(ui, &t, Some(Symbol::Folder), tr("Dossier"), false);
                        if folder.on_hover_text(tr("Ouvrir le dossier du fichier")).clicked() {
                            let _ = crate::platform::open_path(&dir);
                        }
                        let out = chrome::button(ui, &t, Some(Symbol::Export), tr("Exporter"), false);
                        egui::Popup::menu(&out).show(|ui| {
                            for fmt in export::ALL {
                                if ui.button(fmt.label()).clicked() {
                                    export_fmt = Some(fmt);
                                    ui.close();
                                }
                            }
                        });
                        // the path takes what is left, its end shortened
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            let line = egui::RichText::new(format!("{path_s} · {status}")).size(12.0).color(t.muted);
                            ui.add(egui::Label::new(line).truncate());
                        });
                    });
                });
            });
        if toggle_reading {
            self.file_reading = !self.file_reading;
            self.files[i].cache = None;
        }
        if let Some(k) = close_tab {
            self.close_file(k);
            return;
        }
        if action_add {
            self.add_file_to_library(&ctx, i);
        }
        if let Some(fmt) = export_fmt {
            if self.export_panel.is_some() {
                self.notify(&ctx, tr("Un export attend déjà que vous choisissiez où l’enregistrer."));
            } else if self.screenshot.is_none() && crate::portal::available() {
                let name = export::file_name(&self.files[i].as_note(), fmt);
                let rx = crate::portal::ask(
                    &ctx,
                    tr("Exporter").to_string(),
                    crate::portal::Ask::Save { name },
                    Some(Self::export_dir()),
                );
                self.export_panel = Some((ExportTarget::File(self.files[i].uid), fmt, rx));
            } else {
                self.write_file_export(&ctx, i, fmt, None);
            }
        }

        // banners
        let (conflict, mut err, read_only) = {
            let f = &self.files[i];
            let gone = f.missing.then(|| tr("Le fichier a été déplacé ou supprimé.").to_string());
            (f.conflict, gone.or_else(|| f.error.clone()), f.read_only)
        };
        if err.is_none() && self.files[i].plain {
            err = Some(tr("Ce fichier est trop volumineux pour être modifié ici : il s’ouvre en lecture seule, sans mise en forme.").to_string());
        }
        if conflict || err.is_some() {
            egui::Frame::new().fill(t.highlight_bg.gamma_multiply(0.6)).inner_margin(Margin::symmetric(16, 8)).show(
                ui,
                |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        if conflict {
                            ui.label(
                                egui::RichText::new(tr("Le fichier a été modifié par un autre programme."))
                                    .color(t.text),
                            );
                            if ui.button(tr("Recharger le fichier")).clicked() {
                                self.files[i].reload();
                            }
                            if ui.button(tr("Garder ma version")).clicked() {
                                if let Err(e) = self.files[i].save() {
                                    self.files[i].error = Some(e);
                                }
                            }
                        } else if let Some(e) = &err {
                            ui.label(egui::RichText::new(e).color(t.text));
                        }
                    });
                },
            );
        }

        // pictures referenced by the file
        let refs: Vec<String> = self.files[i]
            .text
            .lines()
            .filter_map(|l| crate::model::image_ref(l).map(|s| s.to_string()))
            .filter(|n| !n.starts_with("http://") && !n.starts_with("https://"))
            .collect();
        let mut pics: Vec<(String, egui::TextureHandle, bool)> = Vec::new();
        for name in refs {
            let Some(p) = self.files[i].resolve(&name) else { continue };
            if let Some(tex) = self.file_texture(&ctx, &p) {
                pics.push((name, tex, false));
            }
        }

        let settings = self.lib.settings.clone();
        let reading = self.file_reading || read_only;
        let mut style = MdStyle {
            images: Default::default(),
            hide_markup: reading,
            theme: t,
            size: settings.font_size,
            font: settings.editor_font,
            dim_markup: settings.dim_markup,
            spacing: settings.line_spacing,
            letter: markdown::letter_width(&ctx, settings.font_size),
            code_height: markdown::code_height(&ctx, settings.font_size),
        };
        let mut open_pic: Option<String> = None;
        let mut clicked_box: Option<usize> = None;
        let mut link_at: Option<usize> = None;
        let mut edited = false;
        let f = &mut self.files[i];
        let editor_id = Id::unique(("file-editor", f.uid));
        // Tab goes from cell to cell in a table
        if !reading {
            if let Some((at, _)) = textedit::saved_selection(&ctx, editor_id) {
                if textedit::table_tab(&ctx, editor_id, &mut f.text, at).is_some() {
                    edited = true;
                }
            }
        }
        let view = ui.available_height();
        egui::ScrollArea::vertical().id_salt(("file-scroll", f.uid)).auto_shrink([false, false]).show(ui, |ui| {
            let blank = ui.interact(ui.clip_rect(), editor_id.with("blank"), Sense::CLICK);
            let avail = ui.available_width();
            let pad = if avail < 520.0 { 16.0 } else { 40.0 };
            let w = settings.line_width.min(avail - 2.0 * pad).max(120.0);
            let side = ((avail - w) / 2.0).max(pad.min(avail / 2.0));
            ui.add_space(28.0);
            let mut img_key = 0u64;
            for (name, tex, _) in &pics {
                let h = overlay::pic_size(tex, w).y + 16.0;
                style.images.insert(name.clone(), h);
                img_key = img_key.wrapping_mul(31).wrapping_add(h.to_bits() as u64 ^ name.len() as u64);
            }
            let style_key = (
                t.editor_bg,
                t.accent,
                settings.font_size.to_bits(),
                settings.editor_font as u8,
                settings.dim_markup,
                settings.line_spacing.to_bits(),
                reading,
                img_key,
            );
            ui.horizontal(|ui| {
                ui.add_space(side);
                let plain = f.plain;
                let cache = &mut f.cache;
                let lines = &mut f.lines;
                let mut layouter = |ui: &egui::Ui, buf: &dyn egui::TextBuffer, wrap: f32| {
                    use std::hash::{Hash, Hasher};
                    let mut h = std::collections::hash_map::DefaultHasher::new();
                    buf.as_str().hash(&mut h);
                    wrap.to_bits().hash(&mut h);
                    style_key.hash(&mut h);
                    let key = h.finish();
                    let job = match cache {
                        Some((k, job)) if *k == key => job.clone(),
                        _ => {
                            let job = if plain {
                                markdown::plain_job(buf.as_str(), &style, wrap)
                            } else {
                                markdown::layout_job_cached(buf.as_str(), &style, wrap, lines)
                            };
                            *cache = Some((key, job.clone()));
                            job
                        }
                    };
                    ui.fonts_mut(|fo| fo.layout_job(job))
                };
                // (what the margins and the spacing leave: a short note does not scroll)
                let min_h = (view - 28.0 - 40.0 - 16.0).max(200.0);
                let selection_before = textedit::saved_selection(ui.ctx(), editor_id);
                let out = if reading {
                    // selectable but not editable
                    let mut ro: &str = f.text.as_str();
                    egui::TextEdit::multiline(&mut ro)
                        .id(editor_id)
                        .frame(egui::Frame::NONE)
                        .desired_width(w)
                        .min_size(Vec2::new(w, min_h))
                        .layouter(&mut layouter)
                        .show(ui)
                } else {
                    egui::TextEdit::multiline(&mut f.text)
                        .id(editor_id)
                        .frame(egui::Frame::NONE)
                        .desired_width(w)
                        .min_size(Vec2::new(w, min_h))
                        .lock_focus(true)
                        .hint_text(tr("Commencez à écrire…"))
                        .layouter(&mut layouter)
                        .show(ui)
                };
                let resp = out.response.response.clone();
                textedit::name_field(ui.ctx(), editor_id, tr("Texte du fichier"));
                if resp.changed() {
                    edited = true;
                }
                if !reading {
                    textedit::click_in_the_blank(ui.ctx(), &blank, editor_id, &out);
                }
                let selection = textedit::keep_selection_on_right_click(ui.ctx(), editor_id, selection_before, &out)
                    .or_else(|| out.cursor_range.map(|r| r.as_sorted_char_range()).map(|r| (r.start.0, r.end.0)))
                    .or(selection_before);
                textedit::context_menu(&resp, editor_id, !reading, selection, &f.text);
                let galley = out.galley.clone();
                let ov = overlay::paint(
                    ui,
                    &overlay::Input {
                        text: &f.text,
                        galley: &galley,
                        gpos: out.galley_pos,
                        resp: &resp,
                        width: w,
                        font_size: settings.font_size,
                        theme: &t,
                        pics: &pics,
                        editable: !reading,
                    },
                );
                clicked_box = ov.clicked_box;
                open_pic = ov.open_pic.map(|p| p.0);
                // links: a plain click while reading, Ctrl+click while editing
                let cmd = ui.input(|x| x.modifiers.command);
                if resp.clicked() && (reading || cmd) {
                    if let Some(p) = resp.interact_pointer_pos() {
                        let c = galley.cursor_from_pos(p - out.galley_pos);
                        link_at = Some(f.text.char_indices().nth(c.index.0).map(|(b, _)| b).unwrap_or(f.text.len()));
                    }
                }
            });
            ui.add_space(40.0);
        });
        let now_t = ctx.input(|x| x.time);
        if let Some(line_start) = clicked_box {
            if Self::toggle_todo_at_line(&mut f.text, line_start) {
                edited = true;
            }
        }
        if edited {
            f.last_edit = now_t;
        }
        if let Some(p) = open_pic.and_then(|name| f.resolve(&name)) {
            if attach::opens_safely(&p, crate::safefs::Links::Refuse) {
                let _ = crate::platform::open_path(&p);
            } else {
                self.pending_open = Some(OpenRequest::File(p));
            }
        }
        if let Some(target) = link_at.and_then(|b| link_target(&f.text, b)) {
            let base = f.dir();
            match link_action(&base, &target) {
                LinkAction::OpenHere(p) => self.open_files(&ctx, vec![p]),
                LinkAction::OpenPicture(p) => {
                    let _ = crate::platform::open_path(&p);
                }
                LinkAction::Ask(req) => self.pending_open = Some(req),
                LinkAction::Unsupported => {
                    self.notify(&ctx, trf("Ce type de lien n’est pas pris en charge : {0}", &[("0", &target)]))
                }
                LinkAction::Nothing => {}
            }
        }
    }
}

/// What a click on a link in a Markdown file does.
#[derive(Debug, PartialEq)]
enum LinkAction {
    /// a Markdown file inside the file's folder: opened in this window
    OpenHere(PathBuf),
    /// a picture inside the file's folder: opened with the default app
    OpenPicture(PathBuf),
    /// a web address, or a file elsewhere or of another type: shown to the user first
    Ask(OpenRequest),
    /// another scheme (ftp:, smb:, javascript:…)
    Unsupported,
    /// a missing file or an anchor in the same file
    Nothing,
}

fn link_action(base: &Path, target: &str) -> LinkAction {
    if crate::platform::is_web_link(target) {
        return LinkAction::Ask(OpenRequest::Link(target.to_string()));
    }
    if target.starts_with('#') {
        return LinkAction::Nothing;
    }
    if crate::platform::has_scheme(target) {
        return LinkAction::Unsupported;
    }
    let path_part = target.split('#').next().unwrap_or("");
    let decoded = crate::inline::percent_decode(path_part);
    if crate::platform::names_a_computer(&decoded) {
        return LinkAction::Unsupported;
    }
    if let Some(p) = crate::safefs::confine(base, path_part) {
        if is_markdown(&p) && p.is_file() {
            return LinkAction::OpenHere(p);
        }
        if attach::opens_safely(&p, crate::safefs::Links::Refuse) {
            return LinkAction::OpenPicture(p);
        }
    }
    // anything else (absolute, "..", another type) is named to the user before it opens
    let p = if Path::new(&decoded).is_absolute() { PathBuf::from(&decoded) } else { base.join(&decoded) };
    if p.exists() {
        LinkAction::Ask(OpenRequest::File(p))
    } else {
        LinkAction::Nothing
    }
}

/// The target of a Markdown link `[text](target)`, `<url>`, bare URL or `[[name]]` under the byte offset.
fn link_target(text: &str, byte: usize) -> Option<String> {
    let link = crate::inline::link_at(text, byte)?;
    Some(match link.kind {
        // [[name]] -> name.md next to the file
        crate::inline::LinkKind::Wiki => format!("{}.md", link.target),
        _ => link.target,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_files_open_save_and_link() {
        let dir = std::env::temp_dir().join(format!("gf-mdfile-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("Lisez-moi.md");
        std::fs::write(&p, "# Titre\r\n\r\nVoir [l'autre](Autre%20page.md) et ![plan](img/plan.png \"Plan\")\r\n")
            .unwrap();
        std::fs::write(dir.join("Autre page.md"), "# Autre\n").unwrap();
        let mut f = OpenFile::open(&p, 1).unwrap();
        assert!(!f.text.contains('\r'), "Windows line endings are normalised");
        assert_eq!(crate::model::image_ref("![plan](img/plan.png \"Plan\")"), Some("img/plan.png"));
        assert_eq!(crate::model::image_ref("![a](<mon image.png>)"), Some("mon image.png"));
        assert_eq!(f.resolve("Autre%20page.md"), Some(dir.canonicalize().unwrap().join("Autre page.md")));
        // nothing outside the file's folder
        assert_eq!(f.resolve("/etc/passwd"), None);
        assert_eq!(f.resolve("../Lisez-moi.md"), None);
        f.text.push_str("Ajout\n");
        f.save().unwrap();
        // the file came with Windows line endings and keeps them
        assert!(std::fs::read_to_string(&p).unwrap().ends_with("Ajout\r\n"));
        let text = "Voir [l'autre](Autre%20page.md) ici";
        assert_eq!(link_target(text, 8).as_deref(), Some("Autre%20page.md"));
        assert_eq!(link_target("lien https://example.org fin", 10).as_deref(), Some("https://example.org"));
        assert_eq!(link_target("voir [[Notes]]", 9).as_deref(), Some("Notes.md"));
        // accents written as the web does, and a file that went away and came back
        std::fs::write(dir.join("café.md"), "x").unwrap();
        assert_eq!(
            link_action(&dir, "caf%C3%A9.md"),
            LinkAction::OpenHere(dir.canonicalize().unwrap().join("café.md"))
        );
        std::fs::rename(&p, dir.join("ailleurs")).unwrap();
        f.check_disk(10.0);
        assert!(f.missing);
        std::fs::rename(dir.join("ailleurs"), &p).unwrap();
        f.check_disk(20.0);
        assert!(!f.missing && f.error.is_none());
    }

    #[test]
    fn mixed_line_endings_stay_as_they_were() {
        let (e, text) = Endings::read("a\r\nb\nc\r\nd");
        assert_eq!(text, "a\nb\nc\nd");
        assert_eq!(e.write(&text), "a\r\nb\nc\r\nd");
        // only the changed line takes the most common ending
        assert_eq!(e.write("a\nb\nneuf\nc\nd"), "a\r\nb\nneuf\r\nc\r\nd");
        assert_eq!(e.write("b\nc\nd"), "b\nc\r\nd");
        assert_eq!(e.write(""), "");
        assert_eq!(Endings::read("a\nb\n").0, Endings::Unix);
        assert_eq!(Endings::read("a\r\nb\r\n").0.write("x\ny\n"), "x\r\ny\r\n");
    }

    #[cfg(unix)]
    #[test]
    fn saving_is_atomic_keeps_the_mode_and_never_follows_links() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("gf-save-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("note.md");
        std::fs::write(&p, "v1").unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o640)).unwrap();
        let mut f = OpenFile::open(&p, 1).unwrap();
        f.text = "v2".into();
        f.save().unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "v2");
        assert_eq!(std::fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o640, "mode kept");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "no temporary file left");
        // a link appears where the file was: refused, the link's target untouched
        let target = dir.join("target.md");
        std::fs::write(&target, "cible").unwrap();
        std::fs::remove_file(&p).unwrap();
        std::os::unix::fs::symlink(&target, &p).unwrap();
        f.text = "v3".into();
        assert!(f.save().is_err());
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "cible");
        assert!(std::fs::symlink_metadata(&p).unwrap().file_type().is_symlink());
    }

    /// A folder that is not writable: the file is written in place (same inode), after a
    /// backup that is removed once the text is on disk. Extended attributes are kept by a
    /// normal save.
    #[cfg(target_os = "linux")]
    #[test]
    fn saving_keeps_attributes_and_works_in_a_read_only_folder() {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let _guard = crate::tests::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let base = std::env::temp_dir().join(format!("gf-save-inplace-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::env::set_var("GRASSFIELD_DATA", base.join("data").join("library.json"));
        let dir = base.join("doc");
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("note.md");
        std::fs::write(&p, "v1").unwrap();
        // an extended attribute (where the file system supports them)
        let name = std::ffi::CString::new("user.grassfield.test").unwrap();
        let cpath = std::ffi::CString::new(p.to_str().unwrap()).unwrap();
        let has_xattr =
            unsafe { libc::setxattr(cpath.as_ptr(), name.as_ptr(), b"kept".as_ptr() as *const libc::c_void, 4, 0) }
                == 0;
        let mut f = OpenFile::open(&p, 1).unwrap();
        f.text = "v2".into();
        f.save().unwrap();
        if has_xattr {
            let mut buf = [0u8; 16];
            let n = unsafe {
                libc::getxattr(cpath.as_ptr(), name.as_ptr(), buf.as_mut_ptr() as *mut libc::c_void, buf.len())
            };
            assert_eq!(&buf[..n.max(0) as usize], b"kept", "extended attribute lost");
        }
        // now the folder cannot be written: the save goes in place
        let ino = std::fs::metadata(&p).unwrap().ino();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).unwrap();
        f.text = "v3, longer than before".into();
        let res = f.save();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        res.unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "v3, longer than before");
        assert_eq!(std::fs::metadata(&p).unwrap().ino(), ino, "written in place");
        let backups = base.join("data").join("backups");
        assert_eq!(
            std::fs::read_dir(&backups).map(|r| r.count()).unwrap_or(0),
            0,
            "the backup is removed after a good save"
        );
        f.text = "v4".into();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).unwrap();
        let res = f.save();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        res.unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "v4", "a shorter text leaves nothing behind");
        std::env::remove_var("GRASSFIELD_DATA");
    }

    #[test]
    fn a_conflict_is_never_saved_silently() {
        let dir = std::env::temp_dir().join(format!("gf-conflict-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("note.md");
        std::fs::write(&p, "v1").unwrap();
        let mut f = OpenFile::open(&p, 1).unwrap();
        f.text = "mine".into();
        // another program writes the file (with a clearly different modification time)
        std::fs::write(&p, "theirs").unwrap();
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
        std::fs::File::options().write(true).open(&p).unwrap().set_modified(later).unwrap();
        assert!(f.in_conflict());
        let copy = f.save_copy().unwrap();
        assert_eq!(copy.file_name().unwrap().to_string_lossy(), "note (ma version).md");
        assert_eq!(std::fs::read_to_string(&copy).unwrap(), "mine");
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "theirs", "the other program's change is kept");
        // a second copy never overwrites the first
        let copy2 = f.save_copy().unwrap();
        assert_ne!(copy, copy2);
    }

    #[test]
    fn links_only_open_unasked_inside_the_folder() {
        let dir = std::env::temp_dir().join(format!("gf-links-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sous")).unwrap();
        std::fs::write(dir.join("autre.md"), "# a").unwrap();
        std::fs::write(dir.join("sous/photo.png"), b"\x89PNG\r\n\x1a\n....").unwrap();
        std::fs::write(dir.join("faux.png"), b"#!/bin/sh\necho pwned\n").unwrap();
        std::fs::write(dir.join("photo.desktop"), b"\x89PNG\r\n\x1a\n....").unwrap();
        std::fs::write(dir.join("script.sh"), b"#!/bin/sh\n").unwrap();
        let base = dir.canonicalize().unwrap();
        assert_eq!(link_action(&base, "autre.md"), LinkAction::OpenHere(base.join("autre.md")));
        assert_eq!(link_action(&base, "sous/photo.png"), LinkAction::OpenPicture(base.join("sous/photo.png")));
        assert_eq!(
            link_action(&base, "https://example.org/x"),
            LinkAction::Ask(OpenRequest::Link("https://example.org/x".into()))
        );
        assert_eq!(link_action(&base, "mailto:a@b.c"), LinkAction::Ask(OpenRequest::Link("mailto:a@b.c".into())));
        assert_eq!(link_action(&base, "javascript:alert(1)"), LinkAction::Unsupported);
        assert_eq!(link_action(&base, "file:///etc/passwd"), LinkAction::Unsupported);
        for l in crate::tests::ODD_LINKS {
            assert!(matches!(link_action(&base, l), LinkAction::Unsupported | LinkAction::Nothing), "{l:?}");
        }
        for l in ["//ex.org/a.md", "\\\\ex\\a.md", "/\\ex/a", "%2F%2Fex/a", "%5C%5Cex/a"] {
            assert_eq!(link_action(&base, l), LinkAction::Unsupported, "{l:?}");
        }
        assert_eq!(link_action(&base, "#titre"), LinkAction::Nothing);
        assert_eq!(link_action(&base, "absent.md"), LinkAction::Nothing);
        // a picture name with other content, a picture content with another name, a script
        for name in ["faux.png", "photo.desktop", "script.sh"] {
            assert_eq!(link_action(&base, name), LinkAction::Ask(OpenRequest::File(base.join(name))), "{name}");
        }
        // anything outside the folder is named first, even Markdown
        let outside = link_action(&base.join("sous"), "../autre.md");
        assert_eq!(outside, LinkAction::Ask(OpenRequest::File(base.join("sous").join("../autre.md"))));
        assert!(matches!(link_action(&base, "/etc/hostname"), LinkAction::Ask(_) | LinkAction::Nothing));
    }

    #[test]
    fn big_files_open_read_only_and_plain() {
        let dir = std::env::temp_dir().join(format!("gf-bigfile-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("gros.md");
        std::fs::write(&p, "*a ".repeat(MAX_EDIT_BYTES / 3 + 10)).unwrap();
        let f = OpenFile::open(&p, 1).unwrap();
        assert!(f.plain && f.read_only);
        let small = dir.join("petit.md");
        std::fs::write(&small, "# ok\n").unwrap();
        let f = OpenFile::open(&small, 2).unwrap();
        assert!(!f.plain && !f.read_only);
    }

    #[cfg(unix)]
    #[test]
    fn a_named_pipe_never_hangs_the_window() {
        let dir = std::env::temp_dir().join(format!("gf-fifo-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("piege.md");
        let _ = std::fs::remove_file(&p);
        assert!(std::process::Command::new("mkfifo").arg(&p).status().unwrap().success());
        // returns at once with an error instead of waiting for a writer
        assert!(OpenFile::open(&p, 1).is_err());
    }
}
