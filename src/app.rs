//! The Grassfield Notes window: sidebar, note list, editor and info panel.

mod attachments;
mod chrome;
mod confirm;
mod damaged;
mod editor;
mod files;
mod imageedit;
mod list;
mod overlay;
mod panels;
mod settings;
mod sidebar;
mod sketcher;
mod textedit;

use crate::export::{self, Format};
use crate::filepicker::{FilePicker, Purpose};
use crate::markdown::{self, MdStyle};
use crate::model::{
    self, format_date, format_full_date, now, wiki_links, word_count, EditorFont, Filter, Library, Loaded, SortMode,
};
use crate::theme::{self, Theme};
use crate::{attach, icons, rescue, sync};
use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, FontFamily, FontId, Id, Key, KeyboardShortcut, Layout, Margin,
    Modifiers, Pos2, Rect, Sense, Stroke, Vec2,
};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Pages of the full-window settings screen.
#[derive(Clone, Copy, PartialEq, Eq)]
enum SettingsPage {
    Language,
    Appearance,
    Icon,
    Editor,
    Sync,
    Export,
    Data,
    Shortcuts,
}

/// Something outside the app the user asked to open: shown to them first.
#[derive(Clone, Debug, PartialEq)]
enum OpenRequest {
    /// a web or mail address, shown in full
    Link(String),
    /// a file outside the note's folder, or of a type that is never opened unasked
    File(PathBuf),
}

/// An export waiting for the user to choose where it goes (system Save panel).
enum ExportTarget {
    /// notes of the library
    Notes(Vec<u64>),
    /// a Markdown file opened on its own (by its id in `files`)
    File(u64),
}

/// A keyring call running in the background.
#[derive(Clone, Copy, PartialEq, Eq)]
enum SecretOp {
    Store,
    Forget,
}

/// A question asked before something that cannot be undone.
#[derive(Clone, Debug, PartialEq)]
enum Confirm {
    EmptyTrash,
    DeleteForever(u64),
    RemoveAttachment(u64, String),
    DeleteTag(String),
    /// rename a tag to one that already exists: (old, new)
    MergeTag(String, String),
    /// a sync would put this many notes in the trash
    SyncErase(usize),
    /// leave the sketch without keeping it
    LeaveSketch,
    /// leave the picture's crop without keeping it
    LeaveCrop,
    /// a cropped sketch becomes a plain picture
    CropSketch,
    /// the notes could not be saved and the window is closing
    QuitUnsaved,
}

enum Action {
    /// ask first
    Ask(Confirm),
    Select(u64),
    TogglePin(u64),
    ToggleArchive(u64),
    Trash(u64),
    Restore(u64),
    DeleteForever(u64),
    Duplicate(u64),
    Export(u64, Format),
    Print(u64),
    CopyText(u64),
    SetFilter(Filter),
    NewNote,
    OpenTitle(String),
    EmptyTrash,
    ToggleTagExpanded(String),
    StartRenameTag(String),
    DeleteTag(String),
    PickFiles(Purpose),
    /// choose documents for this note
    AttachTo(u64),
    RemoveAttachment(u64, String),
    InsertAttachmentText(u64, String),
    OpenAttachment(u64, String),
    SyncNow,
    NewSketch(u64),
    EditSketch(u64, String),
    EditImage(u64, String),
}

pub struct GrassApp {
    lib: Library,
    filter: Filter,
    query: String,
    selected: Option<u64>,
    dirty: bool,
    last_change: f64,
    /// this window owns the library: it saves what changes
    persist: bool,
    /// kept as long as this window owns the library
    lock: Option<instance_lock::Lock>,
    /// the saved notes could not be read: nothing is shown nor saved over them
    unreadable: Option<Box<rescue::Damaged>>,
    /// the last save failed: shown until one works
    save_error: Option<String>,
    last_save_try: f64,
    /// the library file as last read by a window that doesn't own it
    lib_seen: Option<std::time::SystemTime>,
    last_follow: f64,
    confirm: Option<Confirm>,
    /// a note just made here, with its first text: dropped if nothing is written in it
    fresh_note: Option<(u64, String)>,
    /// the note documents are being chosen for
    attach_to: Option<u64>,
    focus_mode: bool,
    show_info: bool,
    show_settings: bool,
    toast: Option<(String, f64)>,
    cursor: Option<(usize, usize)>,
    cursor_note: Option<u64>,
    layout_cache: Option<(u64, egui::text::LayoutJob)>,
    /// styling of each line of the open note, so a keystroke only restyles its line
    line_cache: markdown::LineCache,
    pending_cursor: Option<(usize, usize)>,
    focus_editor: bool,
    focus_search: bool,
    rename_tag: Option<(String, String)>,
    applied_theme: Option<(usize, bool, crate::system::Look)>,
    frame_no: u64,
    screenshot: Option<PathBuf>,
    shot_done: Arc<AtomicBool>,
    shot_requested: bool,
    actions: Vec<Action>,
    settings_page: SettingsPage,
    export_all_format: Format,
    picker: FilePicker,
    reader: attach::Reader,
    thumbs: attach::Thumbs,
    sync_job: Option<sync::Job>,
    sync_status: Option<(bool, String)>,
    /// the user asked for the running sync (its result is always shown)
    sync_asked: bool,
    /// how the last sync ended
    sync_status_before: Option<bool>,
    /// token typed in the settings, not yet handed to the keyring
    token_input: String,
    secret_job: Option<(SecretOp, std::sync::mpsc::Receiver<Result<(), String>>)>,
    secret_status: Option<(bool, String)>,
    last_auto_sync: f64,
    applied_icon: Option<usize>,
    icon_textures: Vec<egui::TextureHandle>,
    sketcher: Option<sketcher::SketchEditor>,
    image_editor: Option<imageedit::ImageEditor>,
    /// Markdown files opened on their own
    files: Vec<files::OpenFile>,
    active_file: Option<usize>,
    /// files open in reading mode (symbols hidden, not editable)
    file_reading: bool,
    file_thumbs: std::collections::HashMap<PathBuf, (Option<std::time::SystemTime>, Option<egui::TextureHandle>)>,
    file_seq: u64,
    /// another window owns the library: this one doesn't save notes
    other_instance: bool,
    /// "Save as…" for a file in conflict: the system's Save panel is open
    save_as_panel: Option<(files::ConflictPrompt, std::sync::mpsc::Receiver<crate::portal::Answer>)>,
    /// an export whose destination is being chosen in the system's Save panel
    export_panel: Option<(ExportTarget, Format, std::sync::mpsc::Receiver<crate::portal::Answer>)>,
    /// a note on its way to the system's Print panel
    print_panel: Option<std::sync::mpsc::Receiver<crate::portal::Printed>>,
    /// a link or file waiting for the user's go-ahead
    pending_open: Option<OpenRequest>,
    /// a file in conflict waits for the user's choice
    conflict_prompt: Option<files::ConflictPrompt>,
    /// files brought in from other windows, deleted once the notes are saved
    inbox_taken: Vec<PathBuf>,
    last_inbox_check: f64,
    started: std::time::Instant,
}

/// Escape was pressed. It closes one thing: whatever is under it does not see the key.
fn escape(ctx: &egui::Context) -> bool {
    ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
}

/// A question or a small form over the window.
fn dialog(ctx: &egui::Context, name: &'static str) -> egui::Modal {
    let frame = egui::Frame::popup(&ctx.global_style()).inner_margin(Margin::same(18));
    egui::Modal::new(Id::unique(name)).frame(frame)
}

impl GrassApp {
    pub fn new(_ctx: &egui::Context, screenshot: Option<PathBuf>, open: Vec<PathBuf>) -> Self {
        // Screenshots use the built-in sample notes and never touch the saved library.
        // When another window already has the library open, this one only reads it.
        let lock = if screenshot.is_some() { None } else { instance_lock::take() };
        let other_instance = screenshot.is_none() && lock.is_none();
        let mut persist = lock.is_some();
        if screenshot.is_none() {
            crate::system::follow(_ctx);
            crate::system::claim_titlebar();
            #[cfg(target_os = "linux")]
            crate::menubar::start(_ctx);
        }
        // pick the language before example notes are made
        crate::i18n::set(crate::i18n::system());
        if screenshot.is_some() {
            // the check picture stays in French unless a language is asked for
            crate::i18n::set(crate::i18n::Lang::Fr);
            if let Ok(states) = std::env::var("GRASSFIELD_SHOT_STATE") {
                for st in states.split(',') {
                    if let Some(l) = crate::i18n::ALL.iter().find(|l| l.code() == st.trim()) {
                        crate::i18n::set(*l);
                    }
                }
            }
        }
        let mut unreadable = None;
        let mut to_save = false;
        let lib_seen = library_time();
        let lib = if screenshot.is_some() {
            let mut l = Library::sample();
            l.settings.language = Some(crate::i18n::lang());
            l
        } else {
            Library::secure_data_dir();
            if lock.is_some() {
                // the PDF of a print that this program did not see end
                export::forget_print_copy();
            }
            match Library::load() {
                Loaded::Ready(l) => {
                    if persist {
                        rescue::keep_copy_of(&l);
                        // (notes erased for good that a copy still holds)
                        to_save = !l.erasing.is_empty();
                    }
                    *l
                }
                Loaded::Missing => {
                    // example notes are saved at once, so other windows and later starts see the same
                    to_save = persist;
                    Library::sample()
                }
                Loaded::Unreadable(d) => {
                    // an empty library that is never saved: the file stays as it is
                    persist = false;
                    let mut lib = Library::default();
                    if let Some(found) = &d.found {
                        lib.settings.language = found.settings.language;
                        lib.settings.theme = found.settings.theme;
                        lib.settings.follow_system = found.settings.follow_system;
                    }
                    unreadable = Some(d);
                    lib
                }
            }
        };
        if let Some(l) = lib.settings.language {
            crate::i18n::set(l);
        }
        let first = lib.visible(&Filter::All, "").first().copied();
        let mut app = Self {
            lib,
            filter: Filter::All,
            query: String::new(),
            selected: first,
            dirty: to_save,
            last_change: 0.0,
            persist,
            lock,
            unreadable,
            save_error: None,
            last_save_try: f64::NEG_INFINITY,
            lib_seen,
            last_follow: 0.0,
            confirm: None,
            fresh_note: None,
            attach_to: None,
            focus_mode: false,
            show_info: false,
            show_settings: false,
            toast: None,
            cursor: None,
            cursor_note: None,
            layout_cache: None,
            line_cache: Default::default(),
            pending_cursor: None,
            focus_editor: false,
            focus_search: false,
            rename_tag: None,
            applied_theme: None,
            frame_no: 0,
            screenshot,
            shot_done: Arc::new(AtomicBool::new(false)),
            shot_requested: false,
            actions: Vec::new(),
            settings_page: SettingsPage::Appearance,
            export_all_format: Format::Markdown,
            picker: FilePicker::default(),
            reader: attach::Reader::default(),
            thumbs: attach::Thumbs::default(),
            sync_job: None,
            sync_status: None,
            sync_asked: false,
            sync_status_before: None,
            token_input: String::new(),
            secret_job: None,
            secret_status: None,
            last_auto_sync: f64::NEG_INFINITY,
            applied_icon: None,
            icon_textures: Vec::new(),
            sketcher: None,
            image_editor: None,
            files: Vec::new(),
            active_file: None,
            file_reading: true,
            file_thumbs: Default::default(),
            file_seq: 0,
            other_instance,
            pending_open: None,
            export_panel: None,
            print_panel: None,
            save_as_panel: None,
            conflict_prompt: None,
            inbox_taken: Vec::new(),
            last_inbox_check: 0.0,
            started: std::time::Instant::now(),
        };
        if !open.is_empty() {
            app.open_files(_ctx, open);
        }
        // a token saved in plain text by an older version moves to the system keyring,
        // and the library is rewritten at once without it
        let legacy = app.lib.settings.sync.token.trim().to_string();
        if app.persist && !legacy.is_empty() {
            app.lib.settings.sync.token_in_keyring = false;
            app.start_secret(_ctx, SecretOp::Store, legacy);
            app.save_now();
        }
        // For checking the look in screenshots only: GRASSFIELD_SHOT_STATE=dark,info,settings,focus,trash,tag
        if app.screenshot.is_some() {
            if let Ok(states) = std::env::var("GRASSFIELD_SHOT_STATE") {
                for s in states.split(',') {
                    match s.trim() {
                        "dark" => app.lib.settings.choose_theme(theme::GRASSFIELD_DARK),
                        "night" => app.lib.settings.choose_theme(3),
                        "info" => app.show_info = true,
                        "settings" => app.show_settings = true,
                        "lang" => {
                            app.show_settings = true;
                            app.settings_page = SettingsPage::Language;
                        }
                        "en" => app.lib.settings.language = Some(crate::i18n::Lang::En),
                        "es" => app.lib.settings.language = Some(crate::i18n::Lang::Es),
                        "de" => app.lib.settings.language = Some(crate::i18n::Lang::De),
                        "it" => app.lib.settings.language = Some(crate::i18n::Lang::It),
                        "pt" => app.lib.settings.language = Some(crate::i18n::Lang::Pt),
                        "fr" => app.lib.settings.language = Some(crate::i18n::Lang::Fr),
                        "sync" => {
                            app.show_settings = true;
                            app.settings_page = SettingsPage::Sync;
                        }
                        "icons" => {
                            app.show_settings = true;
                            app.settings_page = SettingsPage::Icon;
                        }
                        "export" => {
                            app.show_settings = true;
                            app.settings_page = SettingsPage::Export;
                        }
                        "edit" => app.file_reading = false,
                        "picker" => app.picker.start_builtin(Purpose::Scan),
                        "sketch" => {
                            if let Some(id) = app.selected {
                                app.open_sketch(id, None);
                                if let Some(ed) = &mut app.sketcher {
                                    ed.demo();
                                }
                            }
                        }
                        "attach" => {
                            // attach a rendered page so the documents strip shows up
                            if let Some(id) = app.selected {
                                let tmp = std::env::temp_dir().join("grassfield-shot-docs");
                                let src = app.lib.notes.iter().find(|n| n.id != id).cloned();
                                if let Some(src) = src {
                                    if let Ok(p) = export::export_note(&src, Format::Jpg, &tmp) {
                                        if let Ok(mut a) = attach::store(id, &p) {
                                            a.text =
                                                crate::i18n::tr("Ce printemps, essayer une prairie fleurie").into();
                                            a.read = true;
                                            let name = a.name.clone();
                                            app.lib.get_mut(id).unwrap().attachments.push(a);
                                            // show it right after the first paragraph
                                            app.cursor_note = Some(id);
                                            app.cursor = Some((70, 70));
                                            app.insert_image_ref(id, &name);
                                            if states.contains("crop") {
                                                app.open_image_editor(_ctx, id, name);
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        "focus" => app.focus_mode = true,
                        "trash" => {
                            app.filter = Filter::Trash;
                            app.selected = None;
                        }
                        "tag" => {
                            app.filter = Filter::Tag(if crate::i18n::lang() == crate::i18n::Lang::Fr {
                                "travail".into()
                            } else {
                                "work".into()
                            })
                        }
                        _ => {}
                    }
                }
            }
        }
        app
    }

    fn theme(&self) -> Theme {
        if self.lib.settings.follows_system() {
            // (a picture for the documentation does not depend on the desktop it is taken on)
            let look = if self.screenshot.is_some() { Default::default() } else { crate::system::look() };
            theme::automatic(&look)
        } else {
            theme::get(self.lib.settings.theme)
        }
    }

    fn mark_dirty(&mut self, ctx: &egui::Context) {
        self.dirty = true;
        self.last_change = ctx.input(|i| i.time);
    }

    /// Save the library. When it fails, the changes stay marked as unsaved: a banner says so
    /// and saving is tried again until it works.
    fn save_now(&mut self) {
        if !self.persist {
            self.dirty = false;
            return;
        }
        match self.lib.save() {
            Ok(()) => {
                self.dirty = false;
                self.save_error = None;
            }
            Err(e) => {
                self.dirty = true;
                self.save_error = Some(crate::safefs::reason(&e));
            }
        }
    }

    /// Save a moment after the last change, and every few seconds after a failure.
    fn autosave(&mut self, ctx: &egui::Context) {
        if !self.dirty {
            return;
        }
        let now_t = ctx.input(|i| i.time);
        let wait = if self.save_error.is_some() {
            5.0 - (now_t - self.last_save_try)
        } else {
            1.0 - (now_t - self.last_change)
        };
        if wait <= 0.0 {
            self.last_save_try = now_t;
            self.save_now();
        }
        if self.dirty {
            let next = if self.save_error.is_some() { 5.0 } else { wait.max(0.0) + 0.05 };
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(next));
        }
    }

    /// Notes may be changed in this window (not in a second window, nor when the library
    /// could not be read).
    fn can_edit(&self) -> bool {
        self.persist || self.screenshot.is_some()
    }

    /// Notes are on screen, and nothing covers them.
    fn notes_shown(&self) -> bool {
        !self.show_settings && self.active_file.is_none() && self.unreadable.is_none()
    }

    /// A question, a chooser, a sketch or a crop is open over the window.
    fn modal_open(&self) -> bool {
        self.sketcher.is_some()
            || self.image_editor.is_some()
            || self.picker.busy()
            || self.rename_tag.is_some()
            || self.confirm.is_some()
            || self.pending_open.is_some()
            || self.conflict_prompt.is_some()
    }

    /// Put another library on screen (read again from the disk).
    fn show_library(&mut self, lib: Library) {
        self.lib = lib;
        self.lib.refresh_index();
        self.thumbs = attach::Thumbs::default();
        self.layout_cache = None;
        self.dirty = false;
        if !self.selected.is_some_and(|id| self.lib.get(id).is_some()) {
            self.selected = self.lib.visible(&self.filter, &self.query).first().copied();
            self.cursor = None;
        }
    }

    /// Read the library again after it could not be read.
    fn retry_load(&mut self, ctx: &egui::Context) {
        self.lib_seen = library_time();
        match Library::load() {
            Loaded::Ready(l) => {
                self.unreadable = None;
                self.persist = self.lock.is_some();
                if self.persist {
                    rescue::keep_copy_of(&l);
                }
                self.show_library(*l);
                self.dirty = self.persist && !self.lib.erasing.is_empty();
            }
            Loaded::Missing => {
                self.unreadable = None;
                self.persist = self.lock.is_some();
                self.show_library(Library::sample());
                self.dirty = self.persist;
            }
            Loaded::Unreadable(d) => self.unreadable = Some(d),
        }
        ctx.request_repaint();
    }

    /// A second window follows what the first one saves, and takes over once it is closed.
    fn follow_library(&mut self, ctx: &egui::Context) {
        if !self.other_instance {
            return;
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(1500));
        let t = ctx.input(|i| i.time);
        if t - self.last_follow < 1.4 {
            return;
        }
        self.last_follow = t;
        if let Some(lock) = instance_lock::take() {
            self.lock = Some(lock);
            self.other_instance = false;
            self.retry_load(ctx);
            if self.persist {
                self.notify(ctx, crate::i18n::tr("L’autre fenêtre est fermée : vous pouvez modifier vos notes ici."));
            }
        } else if library_time() != self.lib_seen {
            self.retry_load(ctx);
        }
    }

    /// A note made here and left without a word is dropped once another one is shown.
    fn drop_untouched_note(&mut self) {
        let Some((id, first)) = &self.fresh_note else { return };
        let id = *id;
        let untouched = self.lib.get(id).is_some_and(|n| n.text == *first && n.attachments.is_empty() && !n.pinned);
        if !untouched {
            self.fresh_note = None;
        } else if self.selected != Some(id) {
            self.fresh_note = None;
            self.lib.erase(|n| n.id == id);
            self.dirty = true;
        }
    }

    fn notify(&mut self, ctx: &egui::Context, msg: impl Into<String>) {
        self.toast = Some((msg.into(), ctx.input(|i| i.time)));
    }

    fn apply_theme(&mut self, ctx: &egui::Context) {
        let now = (self.lib.settings.theme, self.lib.settings.follows_system(), crate::system::look());
        if self.applied_theme == Some(now) {
            return;
        }
        // (the text of the open note is styled again in the new colours)
        self.layout_cache = None;
        self.line_cache = Default::default();
        for f in &mut self.files {
            f.cache = None;
        }
        let t = self.theme();
        // the last theme of the other kind, for the light / dark button
        if let Some((theme, follows, look)) = self.applied_theme.replace(now) {
            let old = match (follows, look.dark) {
                (false, _) => theme,
                (true, Some(true)) => theme::GRASSFIELD_DARK,
                (true, _) => theme::GRASSFIELD_LIGHT,
            };
            if theme::get(old).dark != t.dark {
                self.lib.settings.other_theme = Some(old);
            }
        }
        let mut v = if t.dark { egui::Visuals::dark() } else { egui::Visuals::light() };
        v.panel_fill = t.editor_bg;
        v.window_fill = t.editor_bg;
        v.extreme_bg_color = t.list_bg;
        v.faint_bg_color = t.code_bg;
        v.hyperlink_color = t.accent_text;
        v.selection.bg_fill = t.selection;
        v.selection.stroke = Stroke::new(1.0, t.accent);
        v.window_stroke = Stroke::new(1.0, t.border);
        v.window_corner_radius = CornerRadius::same(17); // radius.sheet
        v.menu_corner_radius = CornerRadius::same(12); // radius.menu
        v.text_cursor.stroke = Stroke::new(2.0, t.accent);
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, t.border);
        v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, t.text);
        v.widgets.inactive.fg_stroke = Stroke::new(1.0, t.text);
        // plain buttons get a soft fill and border so they read as buttons, not text
        v.widgets.inactive.weak_bg_fill = t.code_bg;
        v.widgets.inactive.bg_fill = t.code_bg;
        v.widgets.inactive.bg_stroke = Stroke::new(1.0, t.border);
        v.widgets.hovered.weak_bg_fill = t.list_selected;
        v.widgets.hovered.bg_fill = t.list_selected;
        v.widgets.hovered.bg_stroke = Stroke::NONE;
        v.widgets.hovered.fg_stroke = Stroke::new(1.0, t.text);
        v.widgets.active.weak_bg_fill = t.selection;
        v.widgets.active.bg_fill = t.selection;
        v.widgets.active.fg_stroke = Stroke::new(1.0, t.text);
        v.widgets.open.weak_bg_fill = t.list_selected;
        for w in [
            &mut v.widgets.noninteractive,
            &mut v.widgets.inactive,
            &mut v.widgets.hovered,
            &mut v.widgets.active,
            &mut v.widgets.open,
        ] {
            w.corner_radius = CornerRadius::same(6);
        }
        ctx.all_styles_mut(|s| {
            s.visuals = v.clone();
            s.spacing.item_spacing = Vec2::new(8.0, 6.0);
            s.spacing.button_padding = Vec2::new(12.0, 4.0);
            s.spacing.interact_size.y = 24.0;
            s.text_styles.insert(egui::TextStyle::Body, FontId::proportional(13.0));
            s.text_styles.insert(egui::TextStyle::Button, FontId::proportional(13.0));
            s.text_styles.insert(egui::TextStyle::Small, FontId::proportional(11.0));
            s.text_styles.insert(egui::TextStyle::Heading, FontId::new(19.0, FontFamily::Name("bold".into())));
        });
    }

    // ------------------------------------------------------------------ actions

    /// Whether an action changes the notes (refused in a window that only reads them).
    fn changes_notes(&self, a: &Action) -> bool {
        match a {
            Action::Select(_)
            | Action::Export(..)
            | Action::Print(_)
            | Action::CopyText(_)
            | Action::SetFilter(_)
            | Action::ToggleTagExpanded(_)
            | Action::OpenAttachment(..) => false,
            Action::PickFiles(p) => *p != Purpose::OpenFile,
            Action::OpenTitle(t) => self.lib.find_by_title(t).is_none(),
            _ => true,
        }
    }

    fn run_actions(&mut self, ctx: &egui::Context) {
        let actions = std::mem::take(&mut self.actions);
        for a in actions {
            if !self.can_edit() && self.changes_notes(&a) {
                let why = if self.unreadable.is_some() {
                    crate::i18n::tr("Vos notes n’ont pas pu être lues : rien ne peut être modifié pour l’instant.")
                } else {
                    crate::i18n::tr("Vos notes se modifient dans l’autre fenêtre.")
                };
                self.notify(ctx, why);
                continue;
            }
            match a {
                Action::Ask(c) => self.confirm = Some(c),
                Action::Select(id) => {
                    self.selected = Some(id);
                    self.cursor = None;
                }
                Action::TogglePin(id) => {
                    if let Some(n) = self.lib.get_mut(id) {
                        n.set_state(|n| n.pinned = !n.pinned);
                        let msg = if n.pinned {
                            crate::i18n::tr("Note épinglée")
                        } else {
                            crate::i18n::tr("Note désépinglée")
                        };
                        self.notify(ctx, msg);
                    }
                    self.mark_dirty(ctx);
                }
                Action::ToggleArchive(id) => {
                    if let Some(n) = self.lib.get_mut(id) {
                        n.set_state(|n| n.archived = !n.archived);
                        let msg = if n.archived {
                            crate::i18n::tr("Note archivée")
                        } else {
                            crate::i18n::tr("Note sortie des archives")
                        };
                        self.notify(ctx, msg);
                    }
                    self.reselect_if_hidden(id);
                    self.mark_dirty(ctx);
                }
                Action::Trash(id) => {
                    if let Some(n) = self.lib.get_mut(id) {
                        n.set_state(|n| {
                            n.trashed = true;
                            n.pinned = false;
                        });
                    }
                    self.notify(ctx, crate::i18n::tr("Note déplacée dans la corbeille"));
                    self.reselect_if_hidden(id);
                    self.mark_dirty(ctx);
                }
                Action::Restore(id) => {
                    if let Some(n) = self.lib.get_mut(id) {
                        n.set_state(|n| n.trashed = false);
                    }
                    self.lib.sync_erased.remove(&id);
                    self.notify(ctx, crate::i18n::tr("Note restaurée"));
                    self.reselect_if_hidden(id);
                    self.mark_dirty(ctx);
                }
                Action::DeleteForever(id) => {
                    self.lib.erase(|n| n.id == id);
                    self.notify(ctx, crate::i18n::tr("Note supprimée définitivement"));
                    self.reselect_if_hidden(id);
                    self.mark_dirty(ctx);
                }
                Action::Duplicate(id) => {
                    if let Some(nid) = self.lib.duplicate(id) {
                        self.selected = Some(nid);
                        if matches!(self.filter, Filter::Trash | Filter::Archive) {
                            self.filter = Filter::All;
                        }
                        self.notify(ctx, crate::i18n::tr("Note dupliquée"));
                        self.mark_dirty(ctx);
                    }
                }
                Action::Export(id, kind) => self.export(ctx, &[id], kind),
                Action::Print(id) => {
                    if let Some(n) = self.lib.get(id).cloned() {
                        self.print(ctx, n, Library::attachment_dir(id));
                    }
                }
                Action::CopyText(id) => {
                    if let Some(n) = self.lib.get(id) {
                        ctx.copy_text(n.text.clone());
                        self.notify(ctx, crate::i18n::tr("Texte copié dans le presse-papiers"));
                    }
                }
                Action::SetFilter(f) => {
                    self.filter = f;
                    let vis = self.lib.visible(&self.filter, &self.query);
                    if !self.selected.map(|s| vis.contains(&s)).unwrap_or(false) {
                        self.selected = vis.first().copied();
                    }
                }
                Action::NewNote => self.new_note(ctx),
                Action::OpenTitle(title) => {
                    let id = match self.lib.find_by_title(&title) {
                        Some(id) => id,
                        None => {
                            let id = self.lib.new_note(format!("# {title}\n\n"));
                            self.notify(
                                ctx,
                                crate::i18n::trf(
                                    "Nouvelle note « {title} » créée",
                                    &[("title", &title as &dyn std::fmt::Display)],
                                ),
                            );
                            self.mark_dirty(ctx);
                            id
                        }
                    };
                    let note = self.lib.get(id).unwrap();
                    if !self.lib.matches(note, &self.filter) {
                        self.filter = if note.archived { Filter::Archive } else { Filter::All };
                    }
                    self.query.clear();
                    self.selected = Some(id);
                }
                Action::EmptyTrash => {
                    let n = self.lib.erase(|n| n.trashed);
                    if self.filter == Filter::Trash {
                        self.selected = None;
                    }
                    self.notify(ctx, crate::i18n::trn(n, "{n} note supprimée", "{n} notes supprimées", &[]));
                    self.mark_dirty(ctx);
                }
                Action::ToggleTagExpanded(t) => {
                    if !self.lib.expanded_tags.remove(&t) {
                        self.lib.expanded_tags.insert(t);
                    }
                    self.mark_dirty(ctx);
                }
                Action::StartRenameTag(t) => self.rename_tag = Some((t.clone(), t)),
                Action::DeleteTag(t) => {
                    self.lib.delete_tag(&t);
                    if self.filter == Filter::Tag(t.clone()) {
                        self.filter = Filter::All;
                    }
                    self.notify(
                        ctx,
                        crate::i18n::trf("Tag #{t} retiré des notes", &[("t", &t as &dyn std::fmt::Display)]),
                    );
                    self.mark_dirty(ctx);
                }
                Action::PickFiles(purpose) => {
                    self.attach_to = None;
                    self.picker.start(ctx, purpose);
                }
                Action::AttachTo(id) => {
                    self.attach_to = Some(id);
                    self.picker.start(ctx, Purpose::Attach);
                }
                Action::RemoveAttachment(id, name) => {
                    if let Some(n) = self.lib.get_mut(id) {
                        n.attachments.retain(|a| a.name != name);
                        n.text = model::replace_image_lines(&n.text, &name, None);
                        n.modified = now();
                    }
                    sync::remove_document(id, &name);
                    self.thumbs.invalidate(id, &name);
                    self.layout_cache = None;
                    self.notify(
                        ctx,
                        crate::i18n::trf("« {name} » retiré de la note", &[("name", &name as &dyn std::fmt::Display)]),
                    );
                    self.mark_dirty(ctx);
                }
                Action::InsertAttachmentText(id, name) => {
                    if let Some(n) = self.lib.get_mut(id) {
                        if let Some(text) = n.attachments.iter().find(|a| a.name == name).map(|a| a.text.clone()) {
                            if !n.text.ends_with('\n') {
                                n.text.push('\n');
                            }
                            n.text.push_str(&crate::i18n::trf(
                                "\n> Texte de « {name} »\n\n{text}\n",
                                &[("name", &name as &dyn std::fmt::Display), ("text", &text as &dyn std::fmt::Display)],
                            ));
                            n.modified = now();
                        }
                    }
                    self.layout_cache = None;
                    self.mark_dirty(ctx);
                }
                Action::OpenAttachment(id, name) => {
                    // attachments may come from a synced repository: only pictures and PDFs
                    // (by name and by content) open directly; anything else is shown in its folder
                    let p = model::Library::attachment_dir(id).join(&name);
                    if attach::opens_safely(&p, crate::safefs::Links::Refuse) {
                        let _ = crate::platform::open_path(&p);
                    } else {
                        let _ = crate::platform::reveal(&p);
                    }
                }
                Action::SyncNow => {
                    self.sync_asked = true;
                    self.start_sync(ctx, sync::Mass::Ask);
                }
                Action::NewSketch(id) => self.open_sketch(id, None),
                Action::EditSketch(id, name) => self.open_sketch(id, Some(name)),
                Action::EditImage(id, name) => self.open_image_editor(ctx, id, name),
            }
        }
        self.drop_untouched_note();
    }

    fn reselect_if_hidden(&mut self, id: u64) {
        if self.selected != Some(id) {
            return;
        }
        let visible = self.lib.visible(&self.filter, &self.query);
        if visible.contains(&id) {
            return;
        }
        self.selected = visible.first().copied();
    }

    fn new_note(&mut self, ctx: &egui::Context) {
        let mut text = String::from("# ");
        if let Filter::Tag(t) = &self.filter {
            text = format!("# \n\n#{t}");
        }
        let id = self.lib.new_note(text.clone());
        self.fresh_note = Some((id, text));
        if matches!(self.filter, Filter::Trash | Filter::Archive | Filter::Untagged | Filter::Pinned | Filter::Todo) {
            self.filter = Filter::All;
        }
        self.query.clear();
        self.selected = Some(id);
        self.pending_cursor = Some((2, 2));
        self.focus_editor = true;
        self.mark_dirty(ctx);
    }

    fn export_dir() -> PathBuf {
        dirs::document_dir().or_else(dirs::home_dir).unwrap_or_else(|| PathBuf::from(".")).join("Grassfield Notes")
    }

    /// Export notes: the system's Save panel picks the file (or the folder, for several
    /// notes) when there is one; otherwise they go to the default export folder.
    fn export(&mut self, ctx: &egui::Context, ids: &[u64], format: Format) {
        if self.export_panel.is_some() {
            // never send this export somewhere the user did not choose
            self.notify(ctx, crate::i18n::tr("Un export attend déjà que vous choisissiez où l’enregistrer."));
            return;
        }
        if self.screenshot.is_none() && crate::portal::available() {
            let title = crate::i18n::tr("Exporter").to_string();
            let ask = match ids {
                [one] => match self.lib.get(*one) {
                    Some(n) => crate::portal::Ask::Save { name: export::file_name(n, format) },
                    None => return,
                },
                _ => crate::portal::Ask::Folder,
            };
            let rx = crate::portal::ask(ctx, title, ask, Some(Self::export_dir()));
            self.export_panel = Some((ExportTarget::Notes(ids.to_vec()), format, rx));
            return;
        }
        self.export_to_folder(ctx, ids, format, Self::export_dir());
    }

    /// The answer of the Save panel opened by an export.
    fn poll_export_panel(&mut self, ctx: &egui::Context) {
        let Some((_, _, rx)) = &self.export_panel else { return };
        let answer = match rx.try_recv() {
            Ok(a) => a,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => crate::portal::Answer::Unavailable,
        };
        let Some((target, format, _)) = self.export_panel.take() else { return };
        match (target, answer) {
            (_, crate::portal::Answer::Cancelled) => {}
            (ExportTarget::Notes(ids), crate::portal::Answer::Files(paths)) => {
                let Some(path) = paths.into_iter().next() else { return };
                if ids.len() == 1 {
                    let res = self
                        .lib
                        .get(ids[0])
                        .map(|n| export::export_note_at(n, format, &path, &Library::attachment_dir(n.id)));
                    match res {
                        Some(Ok(p)) => self.notify(
                            ctx,
                            crate::i18n::trf("Exporté : {0}", &[("0", &p.display() as &dyn std::fmt::Display)]),
                        ),
                        Some(Err(e)) => self.notify(
                            ctx,
                            crate::i18n::trf("Export impossible : {e}", &[("e", &e as &dyn std::fmt::Display)]),
                        ),
                        None => {}
                    }
                } else {
                    self.export_to_folder(ctx, &ids, format, path);
                }
            }
            (ExportTarget::Notes(ids), crate::portal::Answer::Unavailable) => {
                self.export_to_folder(ctx, &ids, format, Self::export_dir())
            }
            (ExportTarget::File(uid), answer) => {
                let Some(i) = self.files.iter().position(|f| f.uid() == uid) else { return };
                let at = match answer {
                    crate::portal::Answer::Files(p) => p.into_iter().next(),
                    _ => None,
                };
                self.write_file_export(ctx, i, format, at);
            }
        }
    }

    /// Print a note (or a file opened on its own): the PDF it would be exported as goes to
    /// the system's Print panel.
    pub(crate) fn print(&mut self, ctx: &egui::Context, note: model::Note, pics: PathBuf) {
        if self.print_panel.is_some() {
            self.notify(ctx, crate::i18n::tr("Une impression attend déjà votre réponse."));
            return;
        }
        let title = note.title();
        let title = if title.is_empty() { crate::i18n::tr("Nouvelle note").to_string() } else { title };
        self.print_panel = Some(crate::portal::print(ctx, title, move || export::print_copy(&note, &pics)));
    }

    fn poll_print(&mut self, ctx: &egui::Context) {
        use crate::portal::Printed;
        use std::sync::mpsc::TryRecvError;
        let answer = match self.print_panel.as_ref().map(|rx| rx.try_recv()) {
            None | Some(Err(TryRecvError::Empty)) => return,
            Some(Ok(answer)) => answer,
            Some(Err(TryRecvError::Disconnected)) => Printed::Cancelled,
        };
        self.print_panel = None;
        match answer {
            Printed::Cancelled => {}
            Printed::NotSent => self.notify(ctx, crate::i18n::tr("La note n’a pas été imprimée.")),
            Printed::Sent => self.notify(ctx, crate::i18n::tr("Envoyé à l’impression")),
            // (no Print panel here: the PDF opens, to be printed from there)
            Printed::NoPanel(pdf) => {
                let _ = crate::platform::open_path(&pdf);
                self.notify(ctx, crate::i18n::tr("La note s’ouvre en PDF : imprimez-la depuis cette fenêtre."));
            }
            Printed::Failed(e) => self.notify(ctx, crate::i18n::trf("Impression impossible : {e}", &[("e", &e)])),
        }
    }

    fn export_to_folder(&mut self, ctx: &egui::Context, ids: &[u64], format: Format, dir: PathBuf) {
        let mut count = 0;
        let mut failed: Vec<String> = Vec::new();
        let mut last_err = String::new();
        for id in ids {
            let Some(n) = self.lib.get(*id) else { continue };
            match export::export_note(n, format, &dir) {
                Ok(_) => count += 1,
                Err(e) => {
                    failed.push(format!("«\u{a0}{}\u{a0}»", n.title()));
                    last_err = crate::safefs::reason(&e);
                }
            }
        }
        if count == 0 && !failed.is_empty() {
            self.notify(ctx, crate::i18n::trf("Export impossible : {e}", &[("e", &last_err)]));
            return;
        }
        let mut msg = crate::i18n::trn(
            count,
            "{n} note exportée en {0} dans {1}",
            "{n} notes exportées en {0} dans {1}",
            &[("0", &format.ext().to_uppercase()), ("1", &dir.display())],
        );
        if !failed.is_empty() {
            let more = failed.len().saturating_sub(3);
            let mut names = failed[..failed.len() - more].join(", ");
            if more > 0 {
                names.push_str(&format!(" (+{more})"));
            }
            msg.push_str(&crate::i18n::trf(
                ". {n} en échec : {names} ({e})",
                &[("n", &failed.len()), ("names", &names), ("e", &last_err)],
            ));
        }
        self.notify(ctx, msg);
    }

    /// Add files: Markdown/text become notes, images and PDFs are attached (and their text read).
    fn add_files(&mut self, ctx: &egui::Context, files: Vec<PathBuf>, purpose: Purpose) {
        if purpose == Purpose::OpenFile {
            self.open_files(ctx, files);
            return;
        }
        if !self.can_edit() {
            self.notify(ctx, crate::i18n::tr("Vos notes se modifient dans l’autre fenêtre."));
            return;
        }
        let mut errors = Vec::new();
        let mut notes_made = 0;
        let mut attached = 0;
        let mut last = None;
        let (docs, texts): (Vec<PathBuf>, Vec<PathBuf>) = files.into_iter().partition(|p| attach::is_attachable(p));
        for p in texts {
            let ok = p
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| matches!(e.to_lowercase().as_str(), "md" | "txt" | "markdown" | "text"))
                .unwrap_or(false);
            if ok {
                match files::read_text(&p) {
                    Ok(t) => {
                        last = Some(self.lib.new_note(t.replace("\r\n", "\n")));
                        notes_made += 1;
                    }
                    Err(e) => errors.push(e),
                }
            }
        }
        if !docs.is_empty() {
            // scanning makes a new note; attaching uses the note it was asked for, or the
            // open one (or a new one)
            let asked = self.attach_to.take().or(self.selected);
            let target = match (purpose, asked.and_then(|id| self.lib.get(id)).filter(|n| !n.trashed)) {
                (Purpose::Attach, Some(n)) => n.id,
                _ => {
                    let date = format_full_date(now());
                    self.lib.new_note(crate::i18n::trf(
                        "# Document numérisé du {date}\n\n#documents\n",
                        &[("date", &date as &dyn std::fmt::Display)],
                    ))
                }
            };
            for p in docs {
                match attach::store(target, &p) {
                    Ok(a) => {
                        let inline = a.is_image().then(|| a.name.clone());
                        if let Some(n) = self.lib.get_mut(target) {
                            n.attachments.push(a);
                            n.modified = now();
                        }
                        if let Some(name) = inline {
                            self.insert_image_ref(target, &name);
                        }
                        attached += 1;
                    }
                    Err(e) => errors.push(crate::i18n::trf(
                        "Impossible de joindre {0} : {e}",
                        &[("0", &p.display() as &dyn std::fmt::Display), ("e", &e as &dyn std::fmt::Display)],
                    )),
                }
            }
            last = Some(target);
        }
        if notes_made + attached > 0 {
            if let Some(id) = last {
                let note = self.lib.get(id).unwrap();
                if !self.lib.matches(note, &self.filter) {
                    self.filter = Filter::All;
                }
                self.selected = Some(id);
            }
            self.mark_dirty(ctx);
            let tools = attach::tools();
            let notes = || crate::i18n::trn(notes_made, "{n} note importée", "{n} notes importées", &[]);
            let docs = || crate::i18n::trn(attached, "{n} document ajouté", "{n} documents ajoutés", &[]);
            let mut msg = match (notes_made, attached) {
                (_, 0) => notes(),
                (0, _) => docs(),
                _ => format!("{}, {}", notes(), docs()),
            };
            if attached > 0 {
                if tools.ocr || tools.pdf {
                    msg.push_str(crate::i18n::tr(" — lecture du texte en cours"));
                } else {
                    msg.push_str(crate::i18n::tr(" — installez tesseract et pdftotext pour chercher dans leur texte"));
                }
            }
            for e in &errors {
                msg.push('\n');
                msg.push_str(e);
            }
            self.notify(ctx, msg);
        } else if !errors.is_empty() {
            self.notify(ctx, errors.join("\n"));
        } else {
            self.notify(ctx, crate::i18n::tr("Formats acceptés : .md, .txt, images ou PDF"));
        }
    }

    fn import_dropped(&mut self, ctx: &egui::Context) {
        let files = ctx.input(|i| i.raw.dropped_files.clone());
        if files.is_empty() {
            return;
        }
        let paths: Vec<PathBuf> = files.iter().map(|f| f.path().to_path_buf()).collect();
        // Markdown files open on their own; pictures go into the open file or note
        let (md, rest): (Vec<PathBuf>, Vec<PathBuf>) = paths.into_iter().partition(|p| files::is_markdown(p));
        if !md.is_empty() {
            self.open_files(ctx, md);
        }
        if rest.is_empty() {
            return;
        }
        match self.active_file.filter(|_| !self.show_settings) {
            Some(i) => {
                let (pics, other): (Vec<PathBuf>, Vec<PathBuf>) = rest
                    .into_iter()
                    .partition(|p| attach::is_attachable(p) && !p.to_string_lossy().to_lowercase().ends_with(".pdf"));
                self.add_pictures_to_file(ctx, i, pics);
                if !other.is_empty() {
                    self.add_files(ctx, other, Purpose::Attach);
                }
            }
            None => self.add_files(ctx, rest, Purpose::Attach),
        }
    }

    fn start_sync(&mut self, ctx: &egui::Context, mass: sync::Mass) {
        if self.sync_job.is_some() || !self.persist {
            return;
        }
        if self.lib.settings.sync.repo_url.trim().is_empty() {
            self.sync_status = Some((false, crate::i18n::tr("Indiquez d’abord l’adresse du dépôt GitHub.").into()));
            return;
        }
        if self.dirty {
            self.save_now();
        }
        self.sync_status = Some((true, crate::i18n::tr("Synchronisation en cours…").into()));
        self.sync_job = Some(sync::start(sync::Input::of(&self.lib, mass), ctx.clone()));
        self.last_auto_sync = ctx.input(|i| i.time);
    }

    /// A sync has ended: show its result and bring its changes in.
    fn end_sync(&mut self, ctx: &egui::Context, out: sync::Outcome) {
        let asked = std::mem::take(&mut self.sync_asked);
        if let Some(t) = out.token {
            self.lib.settings.sync.token = t;
        }
        let mut changes = 0;
        if let Some(m) = out.merge {
            changes = sync::apply(&mut self.lib, m);
            self.lib.refresh_index();
            // pictures may have changed on the other computer
            self.thumbs = attach::Thumbs::default();
            self.layout_cache = None;
            if self.selected.is_some_and(|id| self.lib.get(id).is_none()) {
                self.selected = self.lib.visible(&self.filter, &self.query).first().copied();
            }
            self.mark_dirty(ctx);
            // what was exchanged is remembered with the notes: saved together, at once
            self.save_now();
        }
        let was_ok = !matches!(self.sync_status_before, Some(false));
        self.sync_status_before = Some(out.ok);
        // an automatic sync only speaks up when something changed or starts to fail
        if asked || changes > 0 || (!out.ok && was_ok) {
            self.notify(ctx, out.message.clone());
        }
        self.sync_status = Some((out.ok, out.message));
        if let Some(n) = out.ask {
            self.confirm = Some(Confirm::SyncErase(n));
        }
    }

    /// Store or forget the sync token in the system keyring, in the background.
    fn start_secret(&mut self, ctx: &egui::Context, op: SecretOp, token: String) {
        if !self.persist {
            return;
        }
        // usable right away, whatever the keyring answers
        let t = token.clone();
        self.lib.settings.sync.token = token;
        let rx = match op {
            SecretOp::Store => crate::secrets::spawn(ctx, move || crate::secrets::store(&t)),
            SecretOp::Forget => crate::secrets::spawn(ctx, crate::secrets::delete),
        };
        self.secret_job = Some((op, rx));
    }

    fn poll_secret(&mut self, ctx: &egui::Context) {
        let Some((op, rx)) = &self.secret_job else { return };
        let Ok(res) = rx.try_recv() else { return };
        let op = *op;
        self.secret_job = None;
        let s = &mut self.lib.settings.sync;
        self.secret_status = Some(match (op, res) {
            (SecretOp::Store, Ok(())) => {
                s.token_in_keyring = true;
                (true, crate::i18n::tr("Jeton enregistré dans le Coffre du système").to_string())
            }
            (SecretOp::Store, Err(e)) => {
                s.token_in_keyring = false;
                (false, crate::i18n::trf("Coffre du système indisponible ({e}) : le jeton n’est gardé que jusqu’à la fermeture de Grassfield Notes.", &[("e", &e)]))
            }
            (SecretOp::Forget, Ok(())) => {
                s.token_in_keyring = false;
                (true, crate::i18n::tr("Jeton retiré du Coffre du système").to_string())
            }
            (SecretOp::Forget, Err(e)) => {
                (false, crate::i18n::trf("Le jeton n’a pas pu être retiré du Coffre du système : {e}", &[("e", &e)]))
            }
        });
        self.mark_dirty(ctx);
    }

    fn poll_background(&mut self, ctx: &egui::Context) {
        self.poll_secret(ctx);
        self.poll_export_panel(ctx);
        self.poll_save_as(ctx);
        self.poll_print(ctx);
        if let Some(job) = &self.sync_job {
            if let Some(out) = job.poll() {
                self.sync_job = None;
                self.end_sync(ctx, out);
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(300));
            }
        }
        if self.persist {
            if self.frame_no == 3 {
                self.reader.read_again(&mut self.lib);
            }
            self.reader.queue_unread(&self.lib, ctx);
        }
        if self.reader.poll(&mut self.lib) {
            self.mark_dirty(ctx);
        }
        // automatic sync: shortly after start, then every 10 minutes
        let s = &self.lib.settings.sync;
        if self.persist && s.auto && !s.repo_url.trim().is_empty() && self.sync_job.is_none() {
            let t = ctx.input(|i| i.time);
            let due = if self.last_auto_sync.is_infinite() { 2.0 } else { self.last_auto_sync + 600.0 };
            // (never while a question waits: its answer may be about the last sync)
            if t >= due && self.confirm.is_none() {
                self.start_sync(ctx, sync::Mass::Ask);
            }
            ctx.request_repaint_after(std::time::Duration::from_secs_f64((due - t).clamp(0.2, 30.0)));
        }
    }

    fn apply_icon(&mut self, ctx: &egui::Context) {
        if self.icon_textures.is_empty() {
            self.icon_textures = (0..icons::ICONS.len())
                .map(|i| {
                    ctx.load_texture(format!("app-icon-{i}"), icons::color_image(i, 96), egui::TextureOptions::LINEAR)
                })
                .collect();
        }
        let i = self.lib.settings.icon % icons::ICONS.len();
        if self.applied_icon != Some(i) {
            self.applied_icon = Some(i);
            ctx.send_viewport_cmd(egui::ViewportCommand::Icon(Some(Arc::new(icons::icon_data(i)))));
        }
    }

    // ------------------------------------------------------------------ shortcuts

    /// What the desktop's menu bar shows, and what was chosen in it.
    #[cfg(target_os = "linux")]
    fn menu_commands(&mut self, ctx: &egui::Context) {
        use crate::menubar::{self, Command as C};
        let file = self.active_file.is_some();
        let note = self.selected.filter(|_| !file).and_then(|id| self.lib.get(id)).filter(|n| !n.trashed);
        let (pinned, archived) = note.map_or((false, false), |n| (n.pinned, n.archived));
        let note = note.map(|n| n.id);
        menubar::show(menubar::Look {
            note: note.is_some() && self.notes_shown(),
            pinned,
            archived,
            file,
            focus_mode: self.focus_mode,
            info: self.show_info,
            previews: self.lib.settings.show_previews,
            language: crate::i18n::lang() as usize,
        });
        // (what a key does goes through the same path as the key)
        let key =
            |key, modifiers| egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers };
        let cmd = Modifiers::COMMAND;
        for command in menubar::chosen() {
            // while a question, a sketch or a chooser is open, only what is about its text
            let text = matches!(command, C::Undo | C::Redo | C::Cut | C::Copy | C::Paste | C::SelectAll);
            if !text && self.modal_open() {
                continue;
            }
            let event = match command {
                C::Undo => key(Key::Z, cmd),
                C::Redo => key(Key::Z, cmd | Modifiers::SHIFT),
                C::Cut => egui::Event::Cut,
                C::Copy => egui::Event::Copy,
                C::SelectAll => key(Key::A, cmd),
                C::SaveFile => key(Key::S, cmd),
                C::CloseFile => key(Key::W, cmd),
                C::Paste => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                    continue;
                }
                C::NewNote => {
                    self.show_notes();
                    self.actions.push(Action::NewNote);
                    continue;
                }
                C::OpenFile => {
                    self.actions.push(Action::PickFiles(Purpose::OpenFile));
                    continue;
                }
                C::Import => {
                    self.actions.push(Action::PickFiles(Purpose::Import));
                    continue;
                }
                C::Scan => {
                    self.actions.push(Action::PickFiles(Purpose::Scan));
                    continue;
                }
                C::Attach => {
                    self.actions.push(note.map_or(Action::PickFiles(Purpose::Attach), Action::AttachTo));
                    continue;
                }
                C::Find => {
                    self.show_notes();
                    self.focus_search = true;
                    self.focus_mode = false;
                    continue;
                }
                C::Format(i) => {
                    if note.is_some() && self.notes_shown() && self.can_edit() {
                        self.apply_format(i);
                    }
                    continue;
                }
                C::FocusMode => {
                    self.focus_mode ^= self.notes_shown();
                    continue;
                }
                C::Info => {
                    self.show_info ^= self.notes_shown();
                    continue;
                }
                C::Previews => {
                    self.lib.settings.show_previews = !self.lib.settings.show_previews;
                    self.mark_dirty(ctx);
                    continue;
                }
                C::Settings => {
                    self.show_settings = !self.show_settings;
                    continue;
                }
                C::Print => {
                    self.print_shown(ctx);
                    continue;
                }
                C::Pin | C::Sketch | C::Duplicate | C::Archive | C::Trash | C::Export => {
                    if let Some(id) = note {
                        self.actions.push(match command {
                            C::Pin => Action::TogglePin(id),
                            C::Sketch => Action::NewSketch(id),
                            C::Duplicate => Action::Duplicate(id),
                            C::Archive => Action::ToggleArchive(id),
                            C::Trash => Action::Trash(id),
                            _ => Action::Export(id, Format::Markdown),
                        });
                    }
                    continue;
                }
            };
            ctx.input_mut(|i| i.events.push(event));
        }
    }

    /// Print what the window shows: the file in front, else the note.
    fn print_shown(&mut self, ctx: &egui::Context) {
        if self.show_settings {
            return;
        }
        match self.active_file.and_then(|i| self.files.get(i)) {
            Some(f) => {
                let (note, pics) = (f.as_note(), f.dir());
                self.print(ctx, note, pics);
            }
            None => self.actions.extend(self.selected.map(Action::Print)),
        }
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        // Shift+Insert, Ctrl+Insert and Shift+Delete: the clipboard keys GTK and Qt honour (and the Emoji panel sends)
        textedit::legacy_clipboard_keys(ctx);
        // while a question, a sketch or a chooser is open, keys belong to it
        if self.modal_open() || self.unreadable.is_some() {
            return;
        }
        let cmd = Modifiers::COMMAND;
        let cmd_shift = Modifiers::COMMAND | Modifiers::SHIFT;
        let typing = ctx.memory(|m| m.focused().is_some());
        let pressed = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_shortcut(&KeyboardShortcut::new(m, k)));
        // these work from any screen (a shortcut with more modifiers is tried first: egui
        // accepts extra ones)
        let shown = self.notes_shown();
        let focus = pressed(cmd_shift, Key::F) || pressed(Modifiers::NONE, Key::F11);
        if focus && shown {
            self.focus_mode = !self.focus_mode;
        }
        if pressed(cmd, Key::Comma) {
            self.show_settings = !self.show_settings;
        }
        if pressed(cmd, Key::O) {
            self.actions.push(Action::PickFiles(Purpose::OpenFile));
        }
        if pressed(cmd, Key::N) {
            self.show_notes();
            self.actions.push(Action::NewNote);
        }
        if pressed(cmd, Key::F) {
            self.show_notes();
            self.focus_search = true;
            self.focus_mode = false;
        }
        // (Ctrl+Shift+P pins, and is tried before Ctrl+P)
        let pin = pressed(cmd_shift, Key::P);
        if pressed(cmd, Key::P) {
            self.print_shown(ctx);
        }
        // the others are about the note on screen: never about one hidden behind the
        // settings or a file
        if !shown {
            return;
        }
        if pressed(cmd_shift, Key::I) {
            self.show_info = !self.show_info;
        }
        if let Some(id) = self.selected {
            if pin {
                self.actions.push(Action::TogglePin(id));
            }
            // Ctrl+Delete deletes a word while typing, so it only trashes the note when no text field is focused.
            let live = self.lib.get(id).is_some_and(|n| !n.trashed);
            if !typing && live && pressed(cmd, Key::Delete) {
                self.actions.push(Action::Trash(id));
            }
            if pressed(cmd_shift, Key::E) {
                self.actions.push(Action::Export(id, Format::Markdown));
            }
        }
        // Up / down in the note list when no text field has focus.
        if !typing {
            let (up, down) = ctx.input(|i| (i.key_pressed(Key::ArrowUp), i.key_pressed(Key::ArrowDown)));
            if up || down {
                let vis = self.lib.visible(&self.filter, &self.query);
                if !vis.is_empty() {
                    let pos = self.selected.and_then(|s| vis.iter().position(|v| *v == s));
                    let next = match (pos, up) {
                        (None, _) => 0,
                        (Some(p), true) => p.saturating_sub(1),
                        (Some(p), false) => (p + 1).min(vis.len() - 1),
                    };
                    self.selected = Some(vis[next]);
                }
            }
        }
    }

    /// Back to the notes from the settings or a file (files stay open).
    fn show_notes(&mut self) {
        self.show_settings = false;
        self.active_file = None;
    }
}

impl eframe::App for GrassApp {
    /// Runs even while the window is hidden (eframe then skips `ui`).
    /// In screenshot mode, keep painting so the picture is always taken, and never hang.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.screenshot.is_some() {
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaintWhileHidden);
            ctx.request_repaint();
            if self.started.elapsed() > std::time::Duration::from_secs(75) {
                eprintln!("screenshot: timed out");
                std::process::exit(1);
            }
        }
    }

    /// A picture for the documentation shows the window in use, whatever has the keyboard.
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw: &mut egui::RawInput) {
        if self.screenshot.is_some() {
            raw.focused = true;
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.frame_no += 1;
        self.lib.refresh_index();
        crate::i18n::set(self.lib.settings.language.unwrap_or_else(crate::i18n::system));
        self.follow_library(&ctx);
        self.apply_theme(&ctx);
        // (the window's name, for a screen reader)
        ctx.accesskit_node_builder(egui::accesskit_root_id(), |node| node.set_label("Grassfield Notes"));
        chrome::resize_edges(&ctx);
        #[cfg(target_os = "linux")]
        if self.unreadable.is_some() && self.active_file.is_none() {
            // (no command: there is no notebook yet)
            crate::menubar::chosen();
        } else {
            self.menu_commands(&ctx);
        }
        self.shortcuts(&ctx);
        self.import_dropped(&ctx);
        self.apply_icon(&ctx);
        self.poll_background(&ctx);
        self.tick_files(&ctx);
        self.poll_inbox(&ctx);
        let t = self.theme();

        self.banners(ui);
        if self.unreadable.is_some() && self.active_file.is_none() {
            self.unreadable_screen(ui);
        } else if self.show_settings {
            // Settings take the whole window, so it's always clear where you are.
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(t.editor_bg))
                .show(ui, |ui| self.settings_screen(ui));
        } else if self.active_file.is_some() {
            // a Markdown file opened on its own takes the whole window
            egui::CentralPanel::default().frame(egui::Frame::new().fill(t.editor_bg)).show(ui, |ui| self.file_view(ui));
        } else {
            // On narrow windows the tag sidebar steps aside so the editor keeps room to write.
            let narrow = ctx.content_rect().width() < 900.0;
            if !self.focus_mode && !narrow {
                let shown = egui::Panel::left("sidebar")
                    .frame(egui::Frame::new().fill(t.sidebar_bg).inner_margin(Margin::symmetric(8, 0)))
                    .default_size(self.lib.settings.sidebar_width)
                    .size_range(180.0..=340.0)
                    .show_separator_line(false)
                    .show(ui, |ui| self.sidebar(ui));
                self.keep_width(&ctx, shown.response.rect.width(), |s| &mut s.sidebar_width);
            }
            if !self.focus_mode {
                let shown = egui::Panel::left("notes")
                    .frame(egui::Frame::new().fill(t.list_bg))
                    .default_size(self.lib.settings.list_width)
                    .size_range(240.0..=520.0)
                    .show(ui, |ui| self.note_list(ui));
                self.keep_width(&ctx, shown.response.rect.width(), |s| &mut s.list_width);
            }
            if self.show_info {
                egui::Panel::right("info")
                    .frame(egui::Frame::new().fill(t.list_bg).inner_margin(Margin::symmetric(16, 0)))
                    .default_size(260.0)
                    .size_range(220.0..=380.0)
                    .show(ui, |ui| self.info_panel(ui));
            }
            egui::CentralPanel::default().frame(egui::Frame::new().fill(t.editor_bg)).show(ui, |ui| self.editor(ui));
        }

        self.sketch_window(&ctx);
        self.image_editor_window(&ctx);
        if let Some(files) = self.picker.show(&ctx, &t) {
            let purpose = self.picker.purpose;
            self.add_files(&ctx, files, purpose);
        }
        self.rename_window(&ctx);
        self.confirm_window(&ctx);
        self.open_window(&ctx);
        self.check_quit(&ctx);
        self.conflict_window(&ctx);
        self.toast(&ctx);
        self.run_actions(&ctx);

        self.autosave(&ctx);
        self.handle_screenshot(&ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // a new note left without a word is not kept
        self.selected = None;
        self.drop_untouched_note();
        if self.dirty {
            self.save_now();
        }
        self.save_files_on_exit();
        self.lock = None;
    }
}

/// When the library file was last written.
fn library_time() -> Option<std::time::SystemTime> {
    std::fs::metadata(Library::data_path()).and_then(|m| m.modified()).ok()
}

/// One window owns the library at a time; others only read it. The lock belongs to the
/// system: it goes away with its window, however that one ends.
mod instance_lock {
    use crate::model::Library;
    use std::fs::{File, TryLockError};
    use std::io::{Read, Seek, SeekFrom, Write};
    use std::time::{Duration, SystemTime};

    /// Held as long as this value lives.
    pub struct Lock {
        _file: Option<File>,
    }

    /// The lock, or None when another window has it.
    pub fn take() -> Option<Lock> {
        // where locks do not work (some network folders), or the folder cannot be written,
        // the window works as if it were alone: saving tells what is wrong
        let alone = Some(Lock { _file: None });
        if std::fs::create_dir_all(Library::data_dir()).is_err() {
            return alone;
        }
        let path = Library::data_dir().join("instance.lock");
        let Ok(mut f) = File::options().read(true).write(true).create(true).truncate(false).open(path) else {
            return alone;
        };
        match f.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return None,
            Err(TryLockError::Error(_)) => return alone,
        }
        // version 1.0 only wrote its process number there, again and again: one that did
        // so less than a minute ago is probably still open
        let mut old = String::new();
        let _ = f.read_to_string(&mut old);
        let fresh = f
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|m| SystemTime::now().duration_since(m).ok())
            .is_some_and(|age| age < Duration::from_secs(60));
        if fresh && old.trim().parse::<u32>().is_ok() {
            return None;
        }
        let _ = f.set_len(0);
        let _ = f.seek(SeekFrom::Start(0));
        let _ = writeln!(f, "locked by {}", std::process::id());
        Some(Lock { _file: Some(f) })
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn one_window_owns_the_library() {
            let _guard = crate::tests::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            let dir = std::env::temp_dir().join(format!("gf-lock-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::env::set_var("GRASSFIELD_DATA", dir.join("library.json"));
            let first = super::take().expect("nobody has it");
            assert!(super::take().is_none(), "two windows own the library");
            drop(first);
            let again = super::take().expect("free again as soon as the first window is gone");
            drop(again);
            // version 1.0 is open: it wrote its number a moment ago
            std::fs::write(dir.join("instance.lock"), "12345").unwrap();
            assert!(super::take().is_none());
            std::env::remove_var("GRASSFIELD_DATA");
        }
    }
}
