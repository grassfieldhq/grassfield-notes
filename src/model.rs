//! Notes, tags, filters and saving to disk.

use crate::inline::{self, Fences, LineKind};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

pub fn now() -> i64 {
    chrono::Local::now().timestamp()
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Note {
    pub id: u64,
    pub text: String,
    pub created: i64,
    pub modified: i64,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub archived: bool,
    #[serde(default)]
    pub trashed: bool,
    /// When the note was last pinned, archived, thrown away or restored (0: never). Kept
    /// apart from `modified`, so these changes travel without looking like an edit.
    #[serde(default)]
    pub state_modified: i64,
    /// Scanned documents, images and PDFs attached to the note.
    #[serde(default)]
    pub attachments: Vec<Attachment>,
}

/// A file stored next to the library, with the text read from it (for search).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Attachment {
    /// File name inside the note's attachment folder.
    pub name: String,
    /// Text read from the image (OCR) or the PDF.
    #[serde(default)]
    pub text: String,
    /// True once text reading has finished (even if nothing was found).
    #[serde(default)]
    pub read: bool,
}

impl Attachment {
    pub fn is_image(&self) -> bool {
        let n = self.name.to_lowercase();
        [".png", ".jpg", ".jpeg", ".webp", ".bmp", ".tif", ".tiff", ".gif"].iter().any(|e| n.ends_with(e))
    }
    pub fn is_pdf(&self) -> bool {
        self.name.to_lowercase().ends_with(".pdf")
    }
}

impl Note {
    pub fn title(&self) -> String {
        note_title(&self.text)
    }

    pub fn tags(&self) -> BTreeSet<String> {
        parse_tags(&self.text)
    }

    /// Pin, archive, throw away or restore: the change is dated so that a sync carries it.
    pub fn set_state(&mut self, change: impl FnOnce(&mut Note)) {
        change(self);
        self.state_modified = now().max(self.state_modified + 1);
    }

    /// (done, total)
    pub fn todo_counts(&self) -> (usize, usize) {
        self.todos().fold((0, 0), |(d, t), done| (d + done as usize, t + 1))
    }

    /// Every to-do of the note (true when done); lines of code are not to-dos.
    fn todos(&self) -> impl Iterator<Item = bool> + '_ {
        let mut fences = Fences::default();
        self.text.lines().filter(move |l| fences.feed(l) == LineKind::Text).filter_map(todo_state)
    }

    /// Plain text preview of the body (everything after the title line).
    pub fn preview(&self) -> String {
        let mut lines = self.text.lines();
        // skip until title line found
        for l in lines.by_ref() {
            if !l.trim().is_empty() {
                break;
            }
        }
        let mut out = String::new();
        let mut fences = Fences::default();
        for l in lines {
            let p = match fences.feed(l) {
                // (a table's line: its words, not its bars)
                LineKind::Text => crate::table::words(l).unwrap_or_else(|| strip_markdown_line(l)),
                LineKind::Fence => continue,
                LineKind::Code => l.trim().to_string(),
            };
            if p.is_empty() {
                continue;
            }
            if !out.is_empty() {
                out.push(' ');
            }
            out.push_str(&p);
            if out.len() > 400 {
                break;
            }
        }
        out
    }
}

pub fn note_title(text: &str) -> String {
    for l in text.lines() {
        let t = l.trim();
        if t.is_empty() {
            continue;
        }
        let s = strip_markdown_line(t);
        if s.is_empty() {
            continue;
        }
        return s;
    }
    String::new()
}

/// Whether a line is a to-do, and whether it is done.
pub fn todo_state(line: &str) -> Option<bool> {
    let t = line.trim_start_matches([' ', '\t']);
    let rest = t.strip_prefix("- [").or_else(|| t.strip_prefix("* ["))?;
    if rest.starts_with(" ]") {
        Some(false)
    } else if rest.starts_with("x]") || rest.starts_with("X]") {
        Some(true)
    } else {
        None
    }
}

/// The file name of a picture line `![caption](file)`, if the line is one.
pub fn image_ref(line: &str) -> Option<&str> {
    let t = line.trim();
    let rest = t.strip_prefix("![")?;
    let close = rest.find("](")?;
    let mut name = rest[close + 2..].strip_suffix(')')?.trim();
    // ![alt](<file with spaces>) holds any name; its brackets end it
    if let Some(inner) = name.strip_prefix('<') {
        let end = inner.find('>')?;
        let after = inner[end + 1..].trim();
        let ok = end > 0 && (after.is_empty() || (after.starts_with('"') && after.ends_with('"')));
        return ok.then_some(&inner[..end]);
    }
    // ![alt](file "title")
    if let Some(i) = name.find(" \"") {
        name = name[..i].trim_end();
    }
    // "photo (1).png" is a name; "a.png) and (b" is the end of one link and another text
    let mut depth = 0i32;
    for c in name.chars() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        if depth < 0 {
            return None;
        }
    }
    (!name.is_empty() && depth == 0).then_some(name)
}

/// The line that shows a picture file in a note: `![](name)`, or `![](<name>)` for a name
/// that would not be read back otherwise.
pub fn image_line(name: &str) -> String {
    let plain = format!("![]({name})");
    if image_ref(&plain) == Some(name) {
        plain
    } else {
        format!("![](<{name}>)")
    }
}

/// Change the lines that show the picture `old`: to `new`, or removed when None.
pub fn replace_image_lines(text: &str, old: &str, new: Option<&str>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut fences = Fences::default();
    for line in text.split_inclusive('\n') {
        if fences.feed(line) != LineKind::Text || image_ref(line) != Some(old) {
            out.push_str(line);
        } else if let Some(new) = new {
            out.push_str(&image_line(new));
            if line.ends_with('\n') {
                out.push('\n');
            }
        }
    }
    out
}

/// A line as plain words: no heading, list or style symbols. Only symbols that really
/// style something are removed, so "E=mc2", "2*3" or an address stay whole.
pub fn strip_markdown_line(line: &str) -> String {
    if image_ref(line).is_some() {
        return String::new();
    }
    let mut t = line.trim();
    // headings
    let hashes = t.chars().take_while(|c| *c == '#').count();
    if hashes > 0 && hashes <= 6 && (t[hashes..].starts_with(' ') || t.len() == hashes) {
        return crate::markdown::plain(t[hashes..].trim()).trim().to_string();
    }
    for p in ["- [ ] ", "- [x] ", "- [X] ", "* [ ] ", "* [x] ", "* [X] ", "> ", "- ", "* ", "+ "] {
        if let Some(rest) = t.strip_prefix(p) {
            t = rest;
            break;
        }
    }
    if t.starts_with("```") || t.starts_with("~~~") || t == "---" || t == "***" || t == "___" {
        return String::new();
    }
    crate::markdown::plain(t).trim().to_string()
}

/// A text as it is searched: neither capitals nor accents count ("Élodie" is found by
/// "elodie", and the other way round), nor how an accent is written (one letter, or a letter
/// and a mark). The Latin letters of the common languages; the other scripts keep theirs.
pub fn fold(s: &str) -> String {
    const PLAIN: [(&str, &str); 28] = [
        ("àáâãäåāăąǎạảấầẩẫậắằẳẵặ", "a"),
        ("çćĉċč", "c"),
        ("ďđ", "d"),
        ("èéêëēĕėęěẹẻẽếềểễệ", "e"),
        ("ĝğġģǧ", "g"),
        ("ĥħ", "h"),
        ("ìíîïĩīĭįıǐỉị", "i"),
        ("ĵ", "j"),
        ("ķ", "k"),
        ("ĺļľŀł", "l"),
        ("ñńņňŋ", "n"),
        ("òóôõöøōŏőǒơọỏốồổỗộớờởỡợ", "o"),
        ("ŕŗř", "r"),
        ("śŝşšș", "s"),
        ("ţťŧț", "t"),
        ("ùúûüũūŭůűųǔưụủứừửữự", "u"),
        ("ŵ", "w"),
        ("ýÿŷỳỵỷỹ", "y"),
        ("źżž", "z"),
        ("æ", "ae"),
        ("œ", "oe"),
        ("ß", "ss"),
        ("ɓ", "b"),
        ("ɗ", "d"),
        ("ɛ", "e"),
        ("ɔ", "o"),
        ("’ʼ", "'"),
        ("\u{a0}\u{202f}", " "),
    ];
    static MAP: std::sync::OnceLock<std::collections::HashMap<char, &'static str>> = std::sync::OnceLock::new();
    let map = MAP.get_or_init(|| PLAIN.iter().flat_map(|(from, to)| from.chars().map(move |c| (c, *to))).collect());
    let mut out = String::with_capacity(s.len());
    for c in s.chars().flat_map(char::to_lowercase) {
        match c {
            _ if c.is_ascii() => out.push(c),
            // (a mark written after its letter)
            '\u{300}'..='\u{36f}' => {}
            _ => match map.get(&c) {
                Some(plain) => out.push_str(plain),
                None => out.push(c),
            },
        }
    }
    out
}

fn is_tag_char(c: char) -> bool {
    c.is_alphanumeric() || c == '/' || c == '-' || c == '_'
}

/// Returns (byte_start, byte_end) of every `#tag` in a line of text. A `#` inside a code
/// span or a link (`[x](#section)`, `[[Note #2b]]`, an address) is not a tag.
pub fn tag_spans(line: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    if !line.contains('#') {
        return out;
    }
    let parts = inline::parts(line);
    let mut skip: Vec<(usize, usize)> = parts.code;
    skip.extend(parts.links.iter().map(|l| (l.start, l.end)));
    skip.sort_unstable();
    let mut skip = skip.into_iter().peekable();
    let chars: Vec<(usize, char)> = line.char_indices().collect();
    let mut i = 0;
    while i < chars.len() {
        let (bi, c) = chars[i];
        while skip.peek().is_some_and(|(_, e)| *e <= bi) {
            skip.next();
        }
        if skip.peek().is_some_and(|(s, _)| *s <= bi) || c != '#' {
            i += 1;
            continue;
        }
        let prev_ok = i == 0 || chars[i - 1].1.is_whitespace() || chars[i - 1].1 == '(';
        let mut j = i + 1;
        while j < chars.len() && is_tag_char(chars[j].1) {
            j += 1;
        }
        // trim trailing slashes / dashes
        while j > i + 1 && matches!(chars[j - 1].1, '/' | '-') {
            j -= 1;
        }
        let end = if j < chars.len() { chars[j].0 } else { line.len() };
        if prev_ok && valid_tag(&line[bi + 1..end]) {
            out.push((bi, end));
            i = j;
        } else {
            i += 1;
        }
    }
    out
}

/// Whether `#name` is read as a tag: letters, digits, "-", "_" and "/" between levels, not
/// only digits (`#1` is a number).
pub fn valid_tag(name: &str) -> bool {
    !name.is_empty()
        && name.chars().all(is_tag_char)
        && !name.starts_with(['/', '-'])
        && !name.ends_with(['/', '-'])
        && !name.chars().all(|c| c.is_ascii_digit())
}

/// A tag typed by hand, as it is written in notes: spaces become dashes. None when no such
/// tag can exist.
pub fn clean_tag(typed: &str) -> Option<String> {
    let t = typed.trim().trim_start_matches('#').to_lowercase();
    let t = t.split_whitespace().collect::<Vec<_>>().join("-");
    let t = t.split('/').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("/");
    valid_tag(&t).then_some(t)
}

pub fn parse_tags(text: &str) -> BTreeSet<String> {
    tag_spans_full(text).into_iter().map(|(s, e)| text[s + 1..e].to_lowercase()).collect()
}

/// Wiki links `[[Title]]` found in a text (not in its code).
pub fn wiki_links(text: &str) -> Vec<String> {
    let mut fences = Fences::default();
    text.lines()
        .filter(|l| fences.feed(l) == LineKind::Text && l.contains("[["))
        .flat_map(|l| inline::parts(l).links)
        .filter(|l| l.kind == inline::LinkKind::Wiki && !l.target.is_empty())
        .map(|l| l.target)
        .collect()
}

/// A title as compared by links: case, spaces and style symbols do not matter.
fn title_key(title: &str) -> String {
    crate::markdown::plain(title.trim()).split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum SortMode {
    Modified,
    Created,
    Title,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum EditorFont {
    Sans,
    Serif,
    Mono,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Settings {
    pub theme: usize,
    /// Follow the desktop: Grassfield's light or dark theme, with its accent. Libraries
    /// saved before this existed hold none: one still on the first theme, which was the
    /// default, follows; one whose theme was chosen keeps it.
    #[serde(default)]
    pub follow_system: Option<bool>,
    pub font_size: f32,
    pub line_width: f32,
    pub line_spacing: f32,
    pub sort: SortMode,
    pub show_previews: bool,
    pub editor_font: EditorFont,
    pub dim_markup: bool,
    pub sidebar_width: f32,
    #[serde(default = "default_list_width")]
    pub list_width: f32,
    /// the last theme used of the other kind (light or dark), for the light / dark button
    #[serde(default)]
    pub other_theme: Option<usize>,
    #[serde(default)]
    pub icon: usize,
    /// Interface language; None follows the computer's language.
    /// Libraries saved before languages existed were French, so they stay French.
    #[serde(default = "legacy_language")]
    pub language: Option<crate::i18n::Lang>,
    #[serde(default)]
    pub sync: SyncSettings,
}

fn default_list_width() -> f32 {
    320.0
}

/// Where and how notes are synced with a GitHub repository.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct SyncSettings {
    /// e.g. https://github.com/name/notes.git or git@github.com:name/notes.git
    #[serde(default)]
    pub repo_url: String,
    #[serde(default)]
    pub branch: String,
    /// Optional personal access token for HTTPS repositories, in memory only: it is kept
    /// in the system keyring. Version 1.0.0 saved it here in plain text; such a
    /// token is still read once, moved to the keyring and never written back.
    #[serde(default, skip_serializing)]
    pub token: String,
    /// A token is saved in the system keyring.
    #[serde(default)]
    pub token_in_keyring: bool,
    /// Sync on start and every few minutes after changes.
    #[serde(default)]
    pub auto: bool,
    #[serde(default)]
    pub last_sync: i64,
}

impl SyncSettings {
    /// The branch notes go to.
    pub fn branch(&self) -> &str {
        match self.branch.trim() {
            "" => "main",
            b => b,
        }
    }

    /// Repository and branch, written the same way however the address was typed.
    pub fn target(&self) -> String {
        let url = self.repo_url.trim().trim_end_matches('/');
        let url = url.strip_suffix(".git").unwrap_or(url);
        format!("{url} {}", self.branch())
    }
}

fn legacy_language() -> Option<crate::i18n::Lang> {
    Some(crate::i18n::Lang::Fr)
}

impl Settings {
    pub fn follows_system(&self) -> bool {
        self.follow_system.unwrap_or(self.theme == 0)
    }

    pub fn choose_theme(&mut self, theme: usize) {
        self.theme = theme;
        self.follow_system = Some(false);
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: 0,
            follow_system: Some(true),
            font_size: 16.0,
            line_width: 720.0,
            line_spacing: 1.0,
            sort: SortMode::Modified,
            show_previews: true,
            editor_font: EditorFont::Sans,
            dim_markup: true,
            sidebar_width: 230.0,
            list_width: default_list_width(),
            other_theme: None,
            icon: 0,
            language: None,
            sync: SyncSettings::default(),
        }
    }
}

/// A note as it was after a sync.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct SyncBase {
    /// fingerprint of its text
    pub text: u64,
    /// its documents, with the fingerprint of each file
    pub attachments: BTreeMap<String, u64>,
}

/// FNV-1a: the same on every computer and in every version of the app (it is saved).
pub fn fingerprint(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3))
}

/// Largest library read.
pub const MAX_LIBRARY: u64 = 1 << 30;

/// What was found where the notes are kept.
pub enum Loaded {
    Ready(Box<Library>),
    /// no library yet: a first start
    Missing,
    /// there is one, but it cannot be read (or it is gone while its copies are there):
    /// nothing is written before the person has answered
    Unreadable(Box<crate::rescue::Damaged>),
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Library {
    pub notes: Vec<Note>,
    pub next_id: u64,
    #[serde(default)]
    pub settings: Settings,
    #[serde(default)]
    pub expanded_tags: BTreeSet<String>,
    /// Notes that were present in the GitHub repository after the last sync.
    #[serde(default)]
    pub synced_ids: BTreeSet<u64>,
    /// The repository and branch `synced_ids` and `synced_base` are about: they mean
    /// nothing for another one.
    #[serde(default)]
    pub synced_with: String,
    /// What each note was after the last sync, to tell which side changed it since.
    #[serde(default)]
    pub synced_base: BTreeMap<u64, SyncBase>,
    /// Notes erased on another computer, kept here in the trash: they are not sent again
    /// unless they are restored.
    #[serde(default)]
    pub sync_erased: BTreeSet<u64>,
    /// Notes erased for good whose documents, or a daily copy, may still be there (see `save`).
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub erasing: BTreeSet<u64>,
    /// Empty pictures (and scanned PDFs) were read again since their reader is installed.
    #[serde(default)]
    pub read_images: bool,
    #[serde(default)]
    pub read_scans: bool,
    /// Tags and to-dos per note, refreshed once per frame so filters and counts don't
    /// read every text again.
    #[serde(skip)]
    index: std::collections::HashMap<u64, Indexed>,
}

/// What the lists need to know about a note's text.
#[derive(Clone, Debug)]
struct Indexed {
    modified: i64,
    len: usize,
    hash: u64,
    tags: std::rc::Rc<BTreeSet<String>>,
    /// (done, total)
    todos: (usize, usize),
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Filter {
    All,
    Pinned,
    Untagged,
    Todo,
    Today,
    Archive,
    Trash,
    Tag(String),
}

impl Filter {
    pub fn label(&self) -> String {
        match self {
            Filter::All => crate::i18n::tr("Notes").into(),
            Filter::Pinned => crate::i18n::tr("Épinglées").into(),
            Filter::Untagged => crate::i18n::tr("Sans tag").into(),
            Filter::Todo => crate::i18n::tr("À faire").into(),
            Filter::Today => crate::i18n::tr("Aujourd’hui").into(),
            Filter::Archive => crate::i18n::tr("Archives").into(),
            Filter::Trash => crate::i18n::tr("Corbeille").into(),
            Filter::Tag(t) => format!("#{t}"),
        }
    }
}

/// When `name` (a tag as written, any case) is the lowercase tag `tag` or one of its
/// children (`tag/...`), the byte length of the part of `name` that matches `tag`.
///
/// Works char by char on `name` itself: lowercasing can change byte lengths ("İ" is two
/// bytes, its lowercase "i̇" three), so an offset into the lowercase text is not an
/// offset into `name`.
pub fn tag_match_len(name: &str, tag: &str) -> Option<usize> {
    let mut lowered = String::with_capacity(tag.len());
    for (i, c) in name.char_indices() {
        if lowered == tag {
            return name[i..].starts_with('/').then_some(i);
        }
        if !tag.starts_with(lowered.as_str()) {
            return None;
        }
        lowered.extend(c.to_lowercase());
    }
    (lowered == tag).then_some(name.len())
}

pub fn tag_matches(note_tags: &BTreeSet<String>, tag: &str) -> bool {
    note_tags.iter().any(|t| t == tag || (t.starts_with(tag) && t[tag.len()..].starts_with('/')))
}

impl Library {
    pub fn data_path() -> PathBuf {
        if let Ok(p) = std::env::var("GRASSFIELD_DATA") {
            return PathBuf::from(p);
        }
        let base = dirs::data_dir().unwrap_or_else(|| PathBuf::from("."));
        base.join("grassfield-notes").join("library.json")
    }

    /// Folder holding the library, attachments and the sync copy.
    pub fn data_dir() -> PathBuf {
        Self::data_path().parent().map(|p| p.to_path_buf()).unwrap_or_else(|| PathBuf::from("."))
    }

    pub fn attachment_dir(note_id: u64) -> PathBuf {
        Self::data_dir().join("attachments").join(note_id.to_string())
    }

    /// Read the saved library. A file that is there but cannot be read (permissions, a
    /// damaged disk, a value written by a newer version) is reported, never replaced.
    pub fn load() -> Loaded {
        let bytes = match crate::safefs::read_regular(&Self::data_path(), crate::safefs::Links::Follow, MAX_LIBRARY) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return crate::rescue::gone(&e).map_or(Loaded::Missing, |d| Loaded::Unreadable(Box::new(d)));
            }
            Err(e) => return Loaded::Unreadable(Box::new(crate::rescue::damaged(crate::safefs::reason(&e), None))),
        };
        match Self::parse(&bytes) {
            Ok(lib) => Loaded::Ready(Box::new(lib)),
            Err(e) => Loaded::Unreadable(Box::new(crate::rescue::damaged(e.to_string(), Some(&bytes)))),
        }
    }

    /// The library written in `json`.
    pub fn parse(json: &[u8]) -> serde_json::Result<Library> {
        let mut lib: Library = serde_json::from_slice(json)?;
        // libraries saved before repositories were told apart: what they remember is about
        // the repository in their settings
        if lib.synced_with.is_empty() && !lib.synced_ids.is_empty() {
            lib.synced_with = lib.settings.sync.target();
        }
        Ok(lib)
    }

    /// Put an unreadable library aside under a dated name, so a new one can be started.
    /// Returns where it went.
    pub fn set_unreadable_aside() -> std::io::Result<PathBuf> {
        let to = free_name("bak").ok_or(std::io::ErrorKind::AlreadyExists)?;
        std::fs::rename(Self::data_path(), &to)?;
        Ok(to)
    }

    /// Delete the notes for good. Their documents go at the next save, once the library is
    /// written without them, and they leave the daily copies too.
    pub fn erase(&mut self, gone: impl Fn(&Note) -> bool) -> usize {
        let before = self.notes.len();
        let erasing = &mut self.erasing;
        self.notes.retain(|n| {
            if gone(n) {
                erasing.insert(n.id);
                return false;
            }
            true
        });
        let left: BTreeSet<u64> = self.notes.iter().map(|n| n.id).collect();
        self.sync_erased.retain(|id| left.contains(id));
        before - self.notes.len()
    }

    /// Copy a note, with its documents.
    pub fn duplicate(&mut self, id: u64) -> Option<u64> {
        let (text, attachments) = self.get(id).map(|n| (n.text.clone(), n.attachments.clone()))?;
        let new = self.new_note(text);
        let kept = copy_attachments(id, new, attachments);
        self.get_mut(new)?.attachments = kept;
        Some(new)
    }

    /// Create the data folder when it does not exist yet: private to its owner (0700).
    /// A folder that already exists is left as it is.
    fn ensure_data_dir() -> std::io::Result<()> {
        let dir = Self::data_dir();
        if dir.as_os_str().is_empty() || dir.exists() {
            return Ok(());
        }
        if let Some(parent) = dir.parent() {
            std::fs::create_dir_all(parent)?;
        }
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        match builder.create(&dir) {
            Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => Err(e),
            _ => Ok(()),
        }
    }

    /// The data folder holds private notes (and, in version 1.0.0, the sync token). At start:
    /// - a missing folder is created 0700;
    /// - the app's own default folder (version 1.0.0 created it 0755) is made 0700 when it
    ///   belongs to the user; a folder named by GRASSFIELD_DATA, which may be any folder,
    ///   is never re-permissioned;
    /// - the library file (and its .bak) are made readable by their owner only (0600).
    pub fn secure_data_dir() {
        let _ = Self::ensure_data_dir();
        #[cfg(unix)]
        {
            use std::os::unix::fs::{MetadataExt, PermissionsExt};
            let uid = unsafe { libc::geteuid() };
            let mine = |p: &std::path::Path, dir: bool| {
                std::fs::symlink_metadata(p)
                    .map(|m| m.uid() == uid && if dir { m.is_dir() } else { m.is_file() })
                    .unwrap_or(false)
            };
            let default = dirs::data_dir().map(|d| d.join("grassfield-notes"));
            let dir = Self::data_dir();
            if std::env::var_os("GRASSFIELD_DATA").is_none()
                && default.as_deref() == Some(dir.as_path())
                && mine(&dir, true)
            {
                let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
            }
            for f in [Self::data_path(), Self::data_path().with_extension("json.bak")] {
                // never change the mode of whatever a link points to
                if mine(&f, false) {
                    let _ = std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o600));
                }
            }
        }
    }

    /// Save the notes. Only then do the documents of those erased for good go, and do they
    /// leave the daily copies: a copy that cannot be written again (a full disk) stays as it
    /// is, and is tried at each save until it can.
    pub fn save(&mut self) -> std::io::Result<()> {
        // (a note erased here may have come back from another computer, where it was changed)
        let here: BTreeSet<u64> = self.notes.iter().map(|n| n.id).collect();
        self.erasing.retain(|id| !here.contains(id));
        self.write()?;
        for id in &self.erasing {
            let dir = Self::attachment_dir(*id);
            if crate::safefs::is_real_dir(&dir) {
                let _ = std::fs::remove_dir_all(dir);
            }
        }
        if !self.erasing.is_empty() && crate::rescue::forget(&self.erasing) {
            self.erasing.clear();
            // (the list alone changes: the next save would do as well)
            let _ = self.write();
        }
        Ok(())
    }

    fn write(&self) -> std::io::Result<()> {
        let p = Self::data_path();
        Self::ensure_data_dir()?;
        let s = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        crate::safefs::write_atomic(&p, s.as_bytes(), 0o600)?;
        crate::rescue::keep_copy(s.as_bytes());
        Ok(())
    }

    pub fn new_note(&mut self, text: String) -> u64 {
        // Ids are based on the clock so notes made on two synced computers don't clash.
        let clock = (chrono::Local::now().timestamp_millis().max(0) as u64).saturating_mul(16);
        // `next_id` can come from a synced note, so it may be as large as u64::MAX:
        // never overflow, and never hand out an id that is already taken.
        let mut id = self.next_id.checked_add(1).unwrap_or(clock).max(clock);
        while id == 0 || self.notes.iter().any(|n| n.id == id) {
            id = id.wrapping_add(1);
        }
        self.next_id = self.next_id.max(id);
        let t = now();
        self.notes.push(Note {
            id,
            text,
            created: t,
            modified: t,
            pinned: false,
            archived: false,
            trashed: false,
            state_modified: 0,
            attachments: Vec::new(),
        });
        id
    }

    pub fn get(&self, id: u64) -> Option<&Note> {
        self.notes.iter().find(|n| n.id == id)
    }

    pub fn get_mut(&mut self, id: u64) -> Option<&mut Note> {
        self.notes.iter_mut().find(|n| n.id == id)
    }

    pub fn find_by_title(&self, title: &str) -> Option<u64> {
        let key = title_key(title);
        self.notes.iter().filter(|n| !n.trashed).find(|n| title_key(&n.title()) == key).map(|n| n.id)
    }

    /// Read again only the notes whose text changed since the last call. A text changes with
    /// its `modified` date, which counts seconds: only notes edited just now need a look
    /// inside to be sure.
    pub fn refresh_index(&mut self) {
        let recent = now() - 2;
        let mut next = std::collections::HashMap::with_capacity(self.notes.len());
        for n in &self.notes {
            let old = self.index.get(&n.id).filter(|o| o.modified == n.modified && o.len == n.text.len());
            let entry = match old {
                Some(o) if n.modified < recent => o.clone(),
                _ => {
                    let hash = fingerprint(&n.text);
                    match self.index.get(&n.id).filter(|o| o.hash == hash) {
                        Some(o) => Indexed { modified: n.modified, len: n.text.len(), ..o.clone() },
                        None => Indexed {
                            modified: n.modified,
                            len: n.text.len(),
                            hash,
                            tags: std::rc::Rc::new(n.tags()),
                            todos: n.todo_counts(),
                        },
                    }
                }
            };
            next.insert(n.id, entry);
        }
        self.index = next;
    }

    /// Forget what is known about the texts (after a sync, which may change a text
    /// without changing its date).
    pub fn reset_index(&mut self) {
        self.index.clear();
    }

    /// Tags of a note, from the index when it is current.
    pub fn tags_of(&self, n: &Note) -> std::rc::Rc<BTreeSet<String>> {
        match self.index.get(&n.id) {
            Some(i) => i.tags.clone(),
            None => std::rc::Rc::new(n.tags()),
        }
    }

    /// (done, total) to-dos of a note, from the index when it is current.
    pub fn todos_of(&self, n: &Note) -> (usize, usize) {
        self.index.get(&n.id).map(|i| i.todos).unwrap_or_else(|| n.todo_counts())
    }

    pub fn matches(&self, n: &Note, filter: &Filter) -> bool {
        match filter {
            Filter::Trash => n.trashed,
            Filter::Archive => n.archived && !n.trashed,
            _ if n.trashed || n.archived => false,
            Filter::All => true,
            Filter::Pinned => n.pinned,
            Filter::Untagged => self.tags_of(n).is_empty(),
            Filter::Todo => {
                let (done, total) = self.todos_of(n);
                done < total
            }
            Filter::Today => {
                let today = chrono::Local::now().date_naive();
                let d = chrono::DateTime::from_timestamp(n.modified, 0)
                    .map(|d| d.with_timezone(&chrono::Local).date_naive());
                d == Some(today)
            }
            Filter::Tag(t) => tag_matches(&self.tags_of(n), t),
        }
    }

    pub fn count(&self, filter: &Filter) -> usize {
        self.notes.iter().filter(|n| self.matches(n, filter)).count()
    }

    /// Notes visible in the list for a filter and a search query, sorted.
    pub fn visible(&self, filter: &Filter, query: &str) -> Vec<u64> {
        let terms: Vec<String> = query.split_whitespace().map(fold).collect();
        let mut v: Vec<&Note> = self
            .notes
            .iter()
            .filter(|n| self.matches(n, filter))
            .filter(|n| {
                if terms.is_empty() {
                    return true;
                }
                let mut plain = fold(&n.text);
                for a in &n.attachments {
                    plain.push('\n');
                    plain.push_str(&fold(&a.name));
                    plain.push('\n');
                    plain.push_str(&fold(&a.text));
                }
                terms.iter().all(|t| {
                    if let Some(tag) = t.strip_prefix('#') {
                        let tags = self.tags_of(n).iter().map(|t| fold(t)).collect();
                        !tag.is_empty() && tag_matches(&tags, tag)
                    } else {
                        plain.contains(t.as_str())
                    }
                })
            })
            .collect();
        let sort = self.settings.sort;
        v.sort_by(|a, b| {
            b.pinned.cmp(&a.pinned).then_with(|| match sort {
                SortMode::Modified => b.modified.cmp(&a.modified),
                SortMode::Created => b.created.cmp(&a.created),
                SortMode::Title => fold(&a.title()).cmp(&fold(&b.title())),
            })
        });
        v.into_iter().map(|n| n.id).collect()
    }

    /// All tags of the notes shown in the lists (not thrown away nor archived), including
    /// parents of nested tags, each parent right before its children.
    pub fn all_tags(&self) -> Vec<String> {
        let mut set = BTreeSet::new();
        for n in self.notes.iter().filter(|n| !n.trashed && !n.archived) {
            for t in self.tags_of(n).iter() {
                let mut path: Vec<&str> = Vec::new();
                for part in t.split('/').filter(|p| !p.is_empty()) {
                    path.push(part);
                    set.insert(path.iter().map(|p| p.to_string()).collect::<Vec<_>>());
                }
            }
        }
        // compared level by level, "travail-perso" never comes between "travail" and "travail/projets"
        set.into_iter().map(|p| p.join("/")).collect()
    }

    /// How many notes hold a tag or one of its children, wherever they are.
    pub fn notes_with_tag(&self, tag: &str) -> usize {
        self.notes.iter().filter(|n| tag_matches(&self.tags_of(n), tag)).count()
    }

    /// Rename a tag (and its children) inside every note.
    pub fn rename_tag(&mut self, old: &str, new: &str) {
        let Some(new) = clean_tag(new) else { return };
        for n in self.notes.iter_mut() {
            let spans = tag_spans_full(&n.text);
            if spans.is_empty() {
                continue;
            }
            let mut out = String::with_capacity(n.text.len());
            let mut last = 0;
            let mut changed = false;
            for (s, e) in spans {
                let name = &n.text[s + 1..e];
                if let Some(len) = tag_match_len(name, old) {
                    out.push_str(&n.text[last..s]);
                    out.push('#');
                    out.push_str(&new);
                    out.push_str(&name[len..]);
                    last = e;
                    changed = true;
                }
            }
            if changed {
                out.push_str(&n.text[last..]);
                n.text = out;
                n.modified = now();
            }
        }
    }

    /// Remove a tag (and children) from every note.
    pub fn delete_tag(&mut self, tag: &str) {
        for n in self.notes.iter_mut() {
            let spans = tag_spans_full(&n.text);
            let mut out = String::with_capacity(n.text.len());
            let mut last = 0;
            let mut changed = false;
            for (s, e) in spans {
                if tag_match_len(&n.text[s + 1..e], tag).is_some() {
                    out.push_str(&n.text[last..s]);
                    last = e;
                    changed = true;
                }
            }
            if changed {
                out.push_str(&n.text[last..]);
                n.text = out;
                n.modified = now();
            }
        }
    }

    pub fn backlinks(&self, id: u64) -> Vec<u64> {
        let Some(note) = self.get(id) else { return vec![] };
        let title = title_key(&note.title());
        if title.is_empty() {
            return vec![];
        }
        self.notes
            .iter()
            .filter(|n| n.id != id && !n.trashed)
            .filter(|n| wiki_links(&n.text).iter().any(|l| title_key(l) == title))
            .map(|n| n.id)
            .collect()
    }

    pub fn sample() -> Self {
        let mut lib = Library { settings: Settings::default(), ..Default::default() };
        let t = now();
        let english = crate::i18n::lang() != crate::i18n::Lang::Fr;
        let samples = if english { SAMPLES_EN } else { SAMPLES_FR };
        for (text, age, pinned) in samples {
            let id = lib.new_note(text.to_string());
            let n = lib.get_mut(id).unwrap();
            n.created = t - age - 600;
            n.modified = t - age;
            n.pinned = pinned;
        }
        lib.expanded_tags.insert(if english { "work".into() } else { "travail".into() });
        lib
    }
}

/// A dated name beside the library that nothing has: "library.json.20261225-101500.bak".
pub fn free_name(end: &str) -> Option<PathBuf> {
    let p = Library::data_path();
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    (1..100)
        .map(|k| if k == 1 { format!("json.{stamp}.{end}") } else { format!("json.{stamp}-{k}.{end}") })
        .map(|ext| p.with_extension(ext))
        .find(|to| std::fs::symlink_metadata(to).is_err())
}

/// Copy the documents of a note to another one; returns those that made it.
pub fn copy_attachments(from: u64, to: u64, list: Vec<Attachment>) -> Vec<Attachment> {
    let (src, dst) = (Library::attachment_dir(from), Library::attachment_dir(to));
    if list.is_empty() || std::fs::create_dir_all(&dst).is_err() {
        return Vec::new();
    }
    let copy = |name: &str| {
        crate::safefs::copy_regular(&src.join(name), crate::safefs::Links::Refuse, &dst.join(name), 1 << 30, 0o600)
    };
    list.into_iter()
        .filter(|a| {
            // a sketch keeps its strokes
            let _ = copy(&crate::sketch::sidecar_name(&a.name));
            crate::sync::safe_file_name(&a.name).is_some() && copy(&a.name).is_ok()
        })
        .collect()
}

/// A text with plain apostrophes and spaces: the examples of earlier versions had those.
fn typed(s: &str) -> String {
    s.replace('’', "'").replace(['\u{a0}', '\u{202f}'], " ")
}

/// An example note nobody touched: never worth sending to a repository that has notes.
pub fn is_untouched_sample(n: &Note) -> bool {
    n.state_modified == 0
        && n.attachments.is_empty()
        && SAMPLES_EN.iter().chain(SAMPLES_FR.iter()).any(|(text, _, _)| typed(text) == typed(&n.text))
}

/// Tag spans across a whole multi-line text (byte offsets into the text).
pub fn tag_spans_full(text: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut offset = 0;
    let mut fences = Fences::default();
    for line in text.split_inclusive('\n') {
        if fences.feed(line) == LineKind::Text {
            for (s, e) in tag_spans(line) {
                out.push((offset + s, offset + e));
            }
        }
        offset += line.len();
    }
    out
}

pub fn word_count(text: &str) -> usize {
    text.split_whitespace().filter(|w| w.chars().any(|c| c.is_alphanumeric())).count()
}

pub fn format_date(ts: i64) -> String {
    let Some(dt) = chrono::DateTime::from_timestamp(ts, 0) else {
        return String::new();
    };
    let dt = dt.with_timezone(&chrono::Local);
    let today = chrono::Local::now().date_naive();
    let d = dt.date_naive();
    if d == today {
        clock_time(&dt)
    } else if Some(d) == today.pred_opt() {
        crate::i18n::tr("Hier").to_string()
    } else if (0..7).contains(&(today - d).num_days()) {
        let days = [
            crate::i18n::tr("lun."),
            crate::i18n::tr("mar."),
            crate::i18n::tr("mer."),
            crate::i18n::tr("jeu."),
            crate::i18n::tr("ven."),
            crate::i18n::tr("sam."),
            crate::i18n::tr("dim."),
        ];
        use chrono::Datelike;
        days[d.weekday().num_days_from_monday() as usize].to_string()
    } else {
        format_day(d)
    }
}

pub fn format_day(d: chrono::NaiveDate) -> String {
    d.format(crate::i18n::tr("%d/%m/%Y")).to_string()
}

/// "15:58", or "3:58 PM" where the rest of the screen writes the time so.
fn clock_time(dt: &chrono::DateTime<chrono::Local>) -> String {
    dt.format(if crate::system::twelve_hours() { "%-I:%M %p" } else { "%H:%M" }).to_string()
}

pub fn format_full_date(ts: i64) -> String {
    chrono::DateTime::from_timestamp(ts, 0)
        .map(|d| {
            let d = d.with_timezone(&chrono::Local);
            crate::i18n::trf("{day} à {time}", &[("day", &format_day(d.date_naive())), ("time", &clock_time(&d))])
        })
        .unwrap_or_default()
}

/// Example notes for every language other than French.
const SAMPLES_EN: [(&str, i64, bool); 6] = [
    (
        "# Welcome to Grassfield Notes\n\nA calm notebook for your ideas, written in **Markdown**. Everything you type is formatted as you go.\n\n## Getting started\n- [x] Open Grassfield Notes\n- [ ] Write a first note with **Ctrl+N**\n- [ ] Add a tag such as #ideas or #work/projects\n- [ ] Click a box to tick it\n\n## Formatting\nText in **bold**, *italic*, ~~strikethrough~~, ==highlighted== or `inline code`.\n\n> Quotes stand out with a green bar.\n\nLink notes together with [[Garden ideas]] (Ctrl+click to open it).\n\n#welcome",
        0,
        true,
    ),
    (
        "# Garden ideas\n\nThis spring, try a wildflower meadow at the back of the garden.\n\n- Sow clover and fescue\n- Leave an unmown strip for insects\n- Put a small bench near the walnut tree\n\n#home/garden #ideas",
        3600,
        false,
    ),
    (
        "# Product meeting — Monday\n\n## Agenda\n1. Review of version 1.2\n2. Priorities for the quarter\n3. Open questions\n\n## Actions\n- [ ] Send the minutes to the team\n- [ ] Prepare Friday's demo\n- [x] Book the room\n\n#work/meetings",
        7200,
        false,
    ),
    (
        "# Shopping list\n\n- [ ] Wholemeal bread\n- [ ] Heirloom tomatoes\n- [x] Coffee beans\n- [ ] Goat cheese\n- [ ] Fresh basil\n\n#home",
        86400,
        false,
    ),
    (
        "# Handy snippet\n\nTo count the lines of a file:\n\n```\nwc -l notes.md\n```\n\nRemember to add it to the team wiki.\n\n#work/projects #code",
        86400 * 2,
        false,
    ),
    (
        "# Summer reading\n\n- *The Botanist's Garden*\n- A light detective novel\n- An essay on walking in the woods\n\nGoal: one book every two weeks.\n\n#reading",
        86400 * 5,
        false,
    ),
];

/// Example notes in French.
const SAMPLES_FR: [(&str, i64, bool); 6] = [
    (
        "# Bienvenue dans Grassfield Notes\n\nUn carnet calme pour vos idées, écrit en **Markdown**. Tout ce que vous tapez est mis en forme en direct.\n\n## Pour commencer\n- [x] Ouvrir Grassfield Notes\n- [ ] Écrire une première note avec **Ctrl+N**\n- [ ] Ajouter un tag comme #idées ou #travail/projets\n- [ ] Cliquer sur une case pour la cocher\n\n## Mise en forme\nDu texte en **gras**, en *italique*, ~~barré~~, ==surligné== ou du `code en ligne`.\n\n> Les citations ressortent avec une barre verte.\n\nReliez vos notes entre elles avec [[Idées de jardin]] (Ctrl+clic pour l’ouvrir).\n\n#bienvenue",
        0,
        true,
    ),
    (
        "# Idées de jardin\n\nCe printemps, essayer une prairie fleurie au fond du terrain.\n\n- Semer du trèfle et de la fétuque\n- Laisser une bande non tondue pour les insectes\n- Installer un petit banc près du noyer\n\n#maison/jardin #idées",
        3600,
        false,
    ),
    (
        "# Réunion produit — lundi\n\n## Ordre du jour\n1. Retour sur la version 1.2\n2. Priorités du trimestre\n3. Questions ouvertes\n\n## Actions\n- [ ] Envoyer le compte rendu à l’équipe\n- [ ] Préparer la démo de vendredi\n- [x] Réserver la salle\n\n#travail/réunions",
        7200,
        false,
    ),
    (
        "# Liste de courses\n\n- [ ] Pain complet\n- [ ] Tomates anciennes\n- [x] Café en grains\n- [ ] Fromage de chèvre\n- [ ] Basilic frais\n\n#maison",
        86400,
        false,
    ),
    (
        "# Extrait de code utile\n\nPour compter les lignes d’un fichier :\n\n```\nwc -l notes.md\n```\n\nPenser à le noter dans le wiki de l’équipe.\n\n#travail/projets #code",
        86400 * 2,
        false,
    ),
    (
        "# Lectures de l’été\n\n- *Le Jardin des Plantes*\n- Un roman policier léger\n- Un essai sur la marche en forêt\n\nObjectif : un livre toutes les deux semaines.\n\n#lecture",
        86400 * 5,
        false,
    ),
];
