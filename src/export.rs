//! Export notes to TXT, Markdown, TextBundle, RTF, PDF, JPG, HTML, DOCX and ePub.

use crate::attach::Kind;
use crate::inline::{Fences, LineKind};
use crate::markdown::{spans, Span};
use crate::model::{image_line, image_ref, todo_state, Library, Note};
use crate::safefs::{self, Links};
use crate::table::{self, Align, Table};
use std::path::{Path, PathBuf};

mod html;
mod render;

pub use html::{epub, to_html};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Format {
    Txt,
    Markdown,
    TextBundle,
    Rtf,
    Pdf,
    Jpg,
    Html,
    Docx,
    Epub,
}

pub const ALL: [Format; 9] = [
    Format::Txt,
    Format::Markdown,
    Format::TextBundle,
    Format::Rtf,
    Format::Pdf,
    Format::Jpg,
    Format::Html,
    Format::Docx,
    Format::Epub,
];

impl Format {
    pub fn label(self) -> &'static str {
        match self {
            Format::Txt => crate::i18n::tr("Texte brut (.txt)"),
            Format::Markdown => "Markdown (.md)",
            Format::TextBundle => "TextBundle (.textbundle)",
            Format::Rtf => crate::i18n::tr("Texte enrichi (.rtf)"),
            Format::Pdf => "PDF (.pdf)",
            Format::Jpg => crate::i18n::tr("Image (.jpg)"),
            Format::Html => crate::i18n::tr("Page web (.html)"),
            Format::Docx => "Word (.docx)",
            Format::Epub => crate::i18n::tr("Livre numérique (.epub)"),
        }
    }
    pub fn ext(self) -> &'static str {
        match self {
            Format::Txt => "txt",
            Format::Markdown => "md",
            Format::TextBundle => "textbundle",
            Format::Rtf => "rtf",
            Format::Pdf => "pdf",
            Format::Jpg => "jpg",
            Format::Html => "html",
            Format::Docx => "docx",
            Format::Epub => "epub",
        }
    }
}

/// A simple block view of a note, shared by the rich formats. The words keep their style.
#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Heading(u8, Vec<Span>),
    Para(Vec<Span>),
    /// list items: how deep they are nested (0 is the outer list), then their content
    Bullet(usize, Vec<Span>),
    Number(usize, String, Vec<Span>),
    Todo(usize, bool, Vec<Span>),
    Quote(Vec<Span>),
    /// a line of code, as written
    Code(String),
    Rule,
    Blank,
    /// a picture line `![](file)`
    Image(String),
    Table(Table),
}

pub fn blocks(text: &str) -> Vec<Block> {
    let mut out = Vec::new();
    let mut fences = Fences::default();
    // the indentation of the lists around the current line
    let mut open: Vec<usize> = Vec::new();
    let lines: Vec<&str> = text.lines().collect();
    let mut next = 0;
    while let Some(line) = lines.get(next) {
        next += 1;
        match fences.feed(line) {
            LineKind::Fence => {
                open.clear();
                continue;
            }
            LineKind::Code => {
                out.push(Block::Code(line.to_string()));
                continue;
            }
            LineKind::Text => {}
        }
        if let Some((table, n)) = table::at(&lines, next - 1) {
            open.clear();
            out.push(Block::Table(table));
            next += n - 1;
            continue;
        }
        let t = line.trim_start();
        if t.trim().is_empty() {
            out.push(Block::Blank);
            continue;
        }
        let indent: usize = line[..line.len() - t.len()].chars().map(|c| if c == '\t' { 4 } else { 1 }).sum();
        let digits = t.bytes().take_while(|b| b.is_ascii_digit()).count();
        let number = (1..=9).contains(&digits) && (t[digits..].starts_with(". ") || t[digits..].starts_with(") "));
        let bullet = ["- ", "* ", "+ "].iter().any(|p| t.starts_with(p)) && !t.trim_end().ends_with("- - -");
        if number || bullet || todo_state(t).is_some() {
            while open.last().is_some_and(|o| *o > indent) {
                open.pop();
            }
            if open.last().is_none_or(|o| *o < indent) {
                open.push(indent);
            }
            let depth = open.len() - 1;
            out.push(match todo_state(t) {
                Some(done) => Block::Todo(depth, done, spans(t[5..].trim())),
                None if number => Block::Number(depth, t[..digits].to_string(), spans(t[digits + 2..].trim())),
                None => Block::Bullet(depth, spans(t[2..].trim())),
            });
            continue;
        }
        open.clear();
        let hashes = t.bytes().take_while(|b| *b == b'#').count();
        out.push(if let Some(name) = image_ref(t) {
            Block::Image(name.to_string())
        } else if (1..=6).contains(&hashes) && t[hashes..].starts_with(' ') {
            Block::Heading(hashes as u8, spans(t[hashes + 1..].trim()))
        } else if let Some(r) = t.strip_prefix('>') {
            Block::Quote(spans(r.trim()))
        } else if matches!(t.trim_end(), "---" | "***" | "___") {
            Block::Rule
        } else {
            Block::Para(spans(t.trim_end()))
        });
    }
    out
}

/// The address of a span, when it means something outside the app: a web or mail address.
fn web_link(s: &Span) -> Option<&str> {
    s.link.as_deref().filter(|l| crate::platform::is_web_link(l))
}

/// A picture for a document, with its size in pixels: only from the note's own folder. It is
/// used as it is when its format is in `as_is` and it is upright, and written again otherwise
/// (as PNG when it is see-through, as JPEG when not).
struct Picture {
    bytes: Vec<u8>,
    kind: Kind,
    width: u32,
    height: u32,
}

fn picture(dir: &Path, name: &str, as_is: &[Kind]) -> Option<Picture> {
    let path = safefs::confine(dir, name)?;
    let (bytes, kind) = crate::attach::read_picture(&path, Links::Refuse)?;
    if as_is.contains(&kind) {
        if let Some((width, height, true)) = crate::attach::measure(&bytes) {
            return Some(Picture { bytes, kind, width, height });
        }
    }
    let img = crate::attach::decode_picture(&bytes)?;
    let mut out = std::io::Cursor::new(Vec::new());
    let kind = if img.color().has_alpha() {
        img.to_rgba8().write_to(&mut out, image::ImageFormat::Png).ok()?;
        Kind::Png
    } else {
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 90).encode_image(&img.to_rgb8()).ok()?;
        Kind::Jpeg
    };
    Some(Picture { bytes: out.into_inner(), kind, width: img.width(), height: img.height() })
}

pub fn image_placeholder(name: &str) -> String {
    crate::i18n::trf("[Image : {name}]", &[("name", &name)])
}

/// Escapes text and attribute values alike; characters XML forbids (a page break in the text
/// of a PDF, for example) are left out: one of them makes the whole document unreadable.
fn xml(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + s.len() / 16);
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            '\t' | '\n' | '\r' => out.push(c),
            c if (c as u32) < 0x20 || matches!(c as u32, 0xFFFE | 0xFFFF) => {}
            c => out.push(c),
        }
    }
    out
}

fn safe_name(title: &str, id: u64) -> String {
    let base: String = title
        .chars()
        .map(|c| if c.is_alphanumeric() || c == ' ' || c == '-' || c == '_' { c } else { '_' })
        .collect::<String>()
        .trim()
        .chars()
        .take(80)
        .collect();
    if base.is_empty() {
        format!("note-{id}")
    } else {
        base
    }
}

fn unique_path(dir: &Path, base: &str, ext: &str) -> PathBuf {
    let mut p = dir.join(format!("{base}.{ext}"));
    let mut k = 2;
    while p.exists() {
        p = dir.join(format!("{base} {k}.{ext}"));
        k += 1;
    }
    p
}

/// Write one note in the given format inside `dir`. Returns the path written.
pub fn export_note(note: &Note, format: Format, dir: &Path) -> std::io::Result<PathBuf> {
    export_note_with(note, format, dir, &Library::attachment_dir(note.id))
}

/// The file name an export gets by default ("Title.pdf").
pub fn file_name(note: &Note, format: Format) -> String {
    format!("{}.{}", safe_name(&note.title(), note.id), format.ext())
}

/// Same, with pictures looked up in `pics` (a Markdown file's own folder, for example).
pub fn export_note_with(note: &Note, format: Format, dir: &Path, pics: &Path) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let base = safe_name(&note.title(), note.id);
    let path = unique_path(dir, &base, format.ext());
    export_note_at(note, format, &path, pics)
}

/// Write one note at exactly `path`, the name chosen by the user in a Save panel. The name
/// is kept as given (no extension is added), so no other file than the one the panel
/// asked about is ever replaced. (A note too long for one JPG goes on in new files next to
/// it, "name 2.jpg" and so on.)
pub fn export_note_at(note: &Note, format: Format, path: &Path, pics: &Path) -> std::io::Result<PathBuf> {
    let title = note.title();
    let bytes = match format {
        Format::Txt => txt(&note.text).into_bytes(),
        Format::Markdown => note.text.clone().into_bytes(),
        Format::Html => to_html(&title, &note.text, Some(pics)).into_bytes(),
        Format::Rtf => rtf(&note.text, pics).into_bytes(),
        Format::TextBundle => {
            textbundle(note, path, pics)?;
            return Ok(path.to_path_buf());
        }
        Format::Docx => docx(&note.text, pics),
        Format::Epub => epub(&title, &note.text, note.id, pics)?,
        Format::Pdf => render::pdf(&title, &note.text, pics)?,
        Format::Jpg => {
            let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            let folder = path.parent().unwrap_or(Path::new("."));
            render::jpg(&note.text, pics, &mut |k, bytes| {
                if k == 0 {
                    write_out(path, &bytes)
                } else {
                    write_out(&unique_path(folder, &stem, "jpg"), &bytes)
                }
            })?;
            return Ok(path.to_path_buf());
        }
    };
    write_out(path, &bytes)?;
    Ok(path.to_path_buf())
}

/// Where the PDF of a print waits for the printer.
fn print_dir() -> PathBuf {
    Library::data_dir().join("print")
}

/// The PDF of a print is no longer needed: the Print panel has answered (it reads the file it
/// was given, not its name), or this program starts again.
pub fn forget_print_copy() {
    let _ = safefs::remove_any(&print_dir());
}

/// The PDF of a note, for the printer: in a private folder of this program, under the
/// note's name (a print queue shows it).
pub fn print_copy(note: &Note, pics: &Path) -> std::io::Result<PathBuf> {
    let dir = print_dir();
    // (the PDF of an earlier print, opened where there is no Print panel)
    safefs::remove_any(&dir)?;
    std::fs::create_dir_all(&dir)?;
    #[cfg(unix)]
    std::fs::set_permissions(&dir, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
    export_note_with(note, Format::Pdf, &dir, pics)
}

/// Write an export: whole or not at all, so an interruption never leaves half a document in
/// place of an older one. Where no other file may be created next to it (some shared or
/// sandboxed folders), it is written directly.
fn write_out(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    match safefs::write_atomic(path, bytes, 0o644) {
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => std::fs::write(path, bytes),
        done => done,
    }
}

/// The note as plain text: headings and styles lose their symbols, tables stand in columns;
/// lists, quotes, links and code stay readable as they are written.
pub fn txt(text: &str) -> String {
    let words = |s: Vec<Span>| -> String {
        let mut out = String::new();
        for s in s {
            out.push_str(&s.text);
            // a link whose words do not say where it leads
            if let Some(l) = s.link.filter(|l| *l != s.text) {
                out.push_str(&format!(" ({l})"));
            }
        }
        out
    };
    let mut fences = Fences::default();
    let mut out = String::with_capacity(text.len());
    let lines: Vec<&str> = text.lines().collect();
    let mut next = 0;
    while let Some(line) = lines.get(next) {
        next += 1;
        match fences.feed(line) {
            LineKind::Fence => continue,
            LineKind::Code => {
                out.push_str(line);
                out.push('\n');
                continue;
            }
            LineKind::Text => {}
        }
        if let Some((table, n)) = table::at(&lines, next - 1) {
            out.push_str(&table.to_text());
            out.push('\n');
            next += n - 1;
            continue;
        }
        let t = line.trim_start();
        let hashes = t.bytes().take_while(|b| *b == b'#').count();
        if let Some(name) = image_ref(t) {
            out.push_str(&image_placeholder(name));
        } else if (1..=6).contains(&hashes) && t[hashes..].starts_with(' ') {
            out.push_str(&words(spans(t[hashes + 1..].trim())));
        } else {
            // the mark of a list item or a quote is not part of what is styled
            let mark = match todo_state(t) {
                Some(_) => 5,
                None if ["- ", "* ", "+ ", "> "].iter().any(|p| t.starts_with(p)) => 2,
                None => 0,
            };
            out.push_str(&line[..line.len() - t.len()]);
            // "- [x] fait" reads "[x] fait"
            out.push_str(&t[if mark == 5 { 2 } else { 0 }..mark]);
            out.push_str(&words(spans(&t[mark..])));
        }
        out.push('\n');
    }
    out
}

/// A TextBundle: a folder with the text, and its pictures and documents in `assets`. It is
/// prepared next to its place and only then moved there.
fn textbundle(note: &Note, path: &Path, pics: &Path) -> std::io::Result<()> {
    let folder = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    // only another TextBundle is ever replaced
    let old = std::fs::symlink_metadata(path).is_ok();
    if old && !(safefs::is_real_dir(path) && path.join("info.json").is_file()) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            crate::i18n::tr("un autre dossier ou fichier porte déjà ce nom"),
        ));
    }
    let tmp = folder.join(format!(".{name}.{}.tmp", std::process::id()));
    let gone = folder.join(format!(".{name}.{}.old", std::process::id()));
    let done = (|| {
        write_textbundle(note, &tmp, pics)?;
        if old {
            std::fs::rename(path, &gone)?;
        }
        std::fs::rename(&tmp, path).inspect_err(|_| {
            if old {
                let _ = std::fs::rename(&gone, path);
            }
        })
    })();
    let _ = std::fs::remove_dir_all(&tmp);
    if done.is_ok() && old {
        let _ = std::fs::remove_dir_all(&gone);
    }
    done
}

fn write_textbundle(note: &Note, path: &Path, pics: &Path) -> std::io::Result<()> {
    let assets = path.join("assets");
    std::fs::create_dir_all(&assets)?;
    // file name written in the text -> name in the bundle
    let mut copied: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    let mut copy = |written: &str| -> Option<String> {
        if let Some(n) = copied.get(written) {
            return Some(n.clone());
        }
        let src = safefs::confine(pics, written)?;
        crate::attach::kind_of(&src, Links::Refuse)?; // pictures and PDFs only
        let file = crate::sync::safe_file_name(&src.file_name()?.to_string_lossy())?;
        let (stem, ext) = file.rsplit_once('.').unwrap_or((&file, "bin"));
        let dst = unique_path(&assets, stem, ext);
        safefs::copy_regular(&src, Links::Refuse, &dst, crate::attach::MAX_PICTURE_BYTES, 0o644).ok()?;
        let name = dst.file_name()?.to_string_lossy().to_string();
        copied.insert(written.to_string(), name.clone());
        Some(name)
    };
    let mut text = String::with_capacity(note.text.len());
    let mut fences = Fences::default();
    for line in note.text.split_inclusive('\n') {
        let name = image_ref(line).filter(|_| fences.feed(line) == LineKind::Text).and_then(&mut copy);
        match name {
            Some(n) => {
                text.push_str(&image_line(&format!("assets/{n}")));
                if line.ends_with('\n') {
                    text.push('\n');
                }
            }
            None => text.push_str(line),
        }
    }
    // documents that the text does not show
    let shown: Vec<&str> = note.text.lines().filter_map(image_ref).collect();
    for a in note.attachments.iter().filter(|a| !shown.contains(&a.name.as_str())) {
        if let Some(n) = copy(&a.name) {
            let line = image_line(&format!("assets/{n}"));
            // a PDF is linked, not shown
            let line = if a.is_pdf() { line.replacen("![]", &format!("[{n}]"), 1) } else { line };
            text.push_str(&format!("\n\n{line}"));
        }
    }
    std::fs::write(path.join("text.markdown"), text)?;
    std::fs::write(
        path.join("info.json"),
        "{\n  \"version\": 2,\n  \"type\": \"net.daringfireball.markdown\",\n  \"transient\": false,\n  \"creatorIdentifier\": \"app.grassfield.notes\"\n}\n",
    )
}

fn rtf_text(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '{' => out.push_str("\\{"),
            '}' => out.push_str("\\}"),
            c if (c as u32) < 128 => out.push(c),
            c => {
                let mut buf = [0u16; 2];
                for u in c.encode_utf16(&mut buf) {
                    out.push_str(&format!("\\u{}?", *u as i16));
                }
            }
        }
    }
    out
}

/// An address in plain ASCII, as document formats want it.
fn ascii_url(url: &str) -> String {
    let mut out = String::with_capacity(url.len());
    for b in url.bytes() {
        if b.is_ascii_graphic() && !matches!(b, b'"' | b'<' | b'>' | b'\\' | b'{' | b'}') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn rtf_spans(list: &[Span]) -> String {
    let mut out = String::new();
    for s in list {
        let mut style = String::new();
        for (on, code) in [
            (s.bold, "\\b"),
            (s.italic, "\\i"),
            (s.strike, "\\strike"),
            (s.mark, "\\highlight1\\cb1"),
            (s.code, "\\f1"),
            (s.link.is_some() && web_link(s).is_some(), "\\ul\\cf2"),
        ] {
            if on {
                style.push_str(code);
            }
        }
        let text = rtf_text(&s.text);
        let run = if style.is_empty() { text } else { format!("{{{style} {text}}}") };
        match web_link(s) {
            Some(l) => out.push_str(&format!(
                "{{\\field{{\\*\\fldinst{{HYPERLINK \"{}\"}}}}{{\\fldrslt{{{run}}}}}}}",
                ascii_url(l)
            )),
            None => out.push_str(&run),
        }
    }
    out
}

pub fn rtf(text: &str, pics: &Path) -> String {
    let mut out = String::from(
        "{\\rtf1\\ansi\\ansicpg1252\\deff0{\\fonttbl{\\f0\\fswiss Helvetica;}{\\f1\\fmodern Courier New;}}\n{\\colortbl;\\red244\\green235\\blue165;\\red47\\green110\\blue53;}\n\\paperw11906\\paperh16838\\margl1134\\margr1134\\margt1134\\margb1134\\fs24\n",
    );
    // a list item: its mark hangs in the margin of its text
    let item = |depth: usize, mark: &str, body: String| {
        let left = 360 * (depth + 1);
        format!("{{\\pard\\fi-360\\li{left}\\tx{left} {mark}\\tab {body}\\par}}")
    };
    for b in blocks(text) {
        let line = match b {
            Block::Heading(l, t) => {
                let size = match l {
                    1 => 40,
                    2 => 32,
                    3 => 28,
                    _ => 26,
                };
                format!("{{\\pard\\sb240\\sa120\\b\\fs{size} {}\\par}}", rtf_spans(&t))
            }
            Block::Para(t) => format!("{{\\pard {}\\par}}", rtf_spans(&t)),
            Block::Bullet(d, t) => item(d, "\\u8226?", rtf_spans(&t)),
            Block::Number(d, n, t) => item(d, &format!("{n}."), rtf_spans(&t)),
            Block::Todo(d, true, t) => item(d, "\\u9745?", format!("{{\\strike {}}}", rtf_spans(&t))),
            Block::Todo(d, false, t) => item(d, "\\u9744?", rtf_spans(&t)),
            Block::Quote(t) => format!("{{\\pard\\li360\\i {}\\par}}", rtf_spans(&t)),
            Block::Code(t) => format!("{{\\pard\\f1\\fs20 {}\\par}}", rtf_text(&t.replace('\t', "    "))),
            Block::Rule => "{\\pard\\brdrb\\brdrs\\brdrw10\\brsp20 \\par}".to_string(),
            Block::Blank => "{\\pard\\par}".to_string(),
            Block::Image(n) => match picture(pics, &n, &[Kind::Png, Kind::Jpeg]) {
                Some(p) => {
                    let kind = if p.kind == Kind::Png { "pngblip" } else { "jpegblip" };
                    // 15 twips per pixel, at most the width of the page
                    let (w, h) = fit(p.width as f64 * 15.0, p.height as f64 * 15.0, 9638.0, 13000.0);
                    let mut hex = String::with_capacity(p.bytes.len() * 2);
                    for b in &p.bytes {
                        use std::fmt::Write;
                        let _ = write!(hex, "{b:02x}");
                    }
                    format!(
                        "{{\\pard{{\\pict\\{kind}\\picw{}\\pich{}\\picwgoal{w:.0}\\pichgoal{h:.0}\n{hex}}}\\par}}",
                        p.width, p.height
                    )
                }
                None => format!("{{\\pard\\i {}\\par}}", rtf_text(&image_placeholder(&n))),
            },
            Block::Table(t) => rtf_table(&t),
        };
        out.push_str(&line);
        out.push('\n');
    }
    out.push('}');
    out
}

/// The width of a page's text (A4, margins of 1134), in twentieths of a point.
const TEXT_WIDTH: usize = 11906 - 2 * 1134;

fn rtf_table(t: &Table) -> String {
    let columns = t.align.len();
    let line = "\\brdrs\\brdrw10";
    let edges: String = (1..=columns)
        .map(|k| {
            format!("\\clbrdrt{line}\\clbrdrl{line}\\clbrdrb{line}\\clbrdrr{line}\\cellx{}", TEXT_WIDTH * k / columns)
        })
        .collect();
    let mut out = String::new();
    for (n, row) in t.rows.iter().enumerate() {
        out.push_str(&format!("\\trowd\\trgaph108{edges}\n"));
        for (cell, align) in row.iter().zip(&t.align) {
            let side = match align {
                Align::Left => "\\ql",
                Align::Center => "\\qc",
                Align::Right => "\\qr",
            };
            let words = rtf_spans(&Table::spans(cell));
            let words = if n == 0 { format!("{{\\b {words}}}") } else { words };
            out.push_str(&format!("\\pard\\intbl{side} {words}\\cell"));
        }
        out.push_str("\\row\n");
    }
    out.push_str("\\pard");
    out
}

/// A size reduced to fit in a box, with the same proportions.
fn fit(w: f64, h: f64, max_w: f64, max_h: f64) -> (f64, f64) {
    let k = (max_w / w).min(max_h / h).min(1.0);
    ((w * k).max(1.0), (h * k).max(1.0))
}

/// Minimal ZIP writer (files stored without compression), enough for DOCX and ePub.
pub struct Zip {
    data: Vec<u8>,
    central: Vec<u8>,
    count: u16,
}

impl Zip {
    pub fn new() -> Self {
        Self { data: Vec::new(), central: Vec::new(), count: 0 }
    }

    pub fn add(&mut self, name: &str, content: &[u8]) {
        let crc = crc32fast::hash(content);
        let offset = self.data.len() as u32;
        let size = content.len() as u32;
        let n = name.as_bytes();
        // local file header
        self.data.extend_from_slice(&0x04034b50u32.to_le_bytes());
        // version needed, flags, method (0 = stored), time, date (1980-01-01)
        self.data.extend_from_slice(&[20, 0, 0, 0, 0, 0, 0, 0, 0x21, 0]);
        self.data.extend_from_slice(&crc.to_le_bytes());
        self.data.extend_from_slice(&size.to_le_bytes());
        self.data.extend_from_slice(&size.to_le_bytes());
        self.data.extend_from_slice(&(n.len() as u16).to_le_bytes());
        self.data.extend_from_slice(&0u16.to_le_bytes());
        self.data.extend_from_slice(n);
        self.data.extend_from_slice(content);
        // central directory entry
        self.central.extend_from_slice(&0x02014b50u32.to_le_bytes());
        // made by, needed, flags, method, time, date
        self.central.extend_from_slice(&[20, 0, 20, 0, 0, 0, 0, 0, 0, 0, 0x21, 0]);
        self.central.extend_from_slice(&crc.to_le_bytes());
        self.central.extend_from_slice(&size.to_le_bytes());
        self.central.extend_from_slice(&size.to_le_bytes());
        self.central.extend_from_slice(&(n.len() as u16).to_le_bytes());
        self.central.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        self.central.extend_from_slice(&offset.to_le_bytes());
        self.central.extend_from_slice(n);
        self.count += 1;
    }

    pub fn finish(mut self) -> Vec<u8> {
        let cd_offset = self.data.len() as u32;
        let cd_size = self.central.len() as u32;
        self.data.extend_from_slice(&self.central);
        self.data.extend_from_slice(&0x06054b50u32.to_le_bytes());
        self.data.extend_from_slice(&[0, 0, 0, 0]);
        self.data.extend_from_slice(&self.count.to_le_bytes());
        self.data.extend_from_slice(&self.count.to_le_bytes());
        self.data.extend_from_slice(&cd_size.to_le_bytes());
        self.data.extend_from_slice(&cd_offset.to_le_bytes());
        self.data.extend_from_slice(&[0, 0]);
        self.data
    }
}

/// A piece of text in Word: `extra` adds to the style of the span (in the order Word wants).
#[derive(Clone, Copy, Default)]
struct DocxStyle {
    bold: bool,
    italic: bool,
    strike: bool,
    code: bool,
    color: Option<&'static str>,
    /// in half points
    size: Option<u32>,
}

fn docx_run(s: &Span, base: DocxStyle, link: bool) -> String {
    let mut p = String::new();
    if s.code || base.code {
        p.push_str("<w:rFonts w:ascii=\"Courier New\" w:hAnsi=\"Courier New\" w:cs=\"Courier New\"/>");
    }
    if s.bold || base.bold {
        p.push_str("<w:b/>");
    }
    if s.italic || base.italic {
        p.push_str("<w:i/>");
    }
    if s.strike || base.strike {
        p.push_str("<w:strike/>");
    }
    if let Some(c) = if link { Some("2F6E35") } else { base.color } {
        p.push_str(&format!("<w:color w:val=\"{c}\"/>"));
    }
    if let Some(size) = base.size {
        p.push_str(&format!("<w:sz w:val=\"{size}\"/>"));
    }
    if s.mark {
        p.push_str("<w:highlight w:val=\"yellow\"/>");
    }
    if link {
        p.push_str("<w:u w:val=\"single\"/>");
    }
    format!("<w:r><w:rPr>{p}</w:rPr><w:t xml:space=\"preserve\">{}</w:t></w:r>", xml(&s.text))
}

/// `words` writes the content of a cell, and is told which ones are the head.
fn docx_table(t: &Table, mut words: impl FnMut(&str, bool) -> String) -> String {
    let edge = |name: &str| format!("<w:{name} w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"BBBBBB\"/>");
    let edges: String = ["top", "left", "bottom", "right", "insideH", "insideV"].map(edge).concat();
    let width = TEXT_WIDTH / t.align.len();
    let grid = format!("<w:gridCol w:w=\"{width}\"/>").repeat(t.align.len());
    let mut out = format!(
        "<w:tbl><w:tblPr><w:tblW w:w=\"0\" w:type=\"auto\"/><w:tblBorders>{edges}</w:tblBorders></w:tblPr><w:tblGrid>{grid}</w:tblGrid>"
    );
    for (n, row) in t.rows.iter().enumerate() {
        out.push_str(if n == 0 { "<w:tr><w:trPr><w:tblHeader/></w:trPr>" } else { "<w:tr>" });
        for (cell, align) in row.iter().zip(&t.align) {
            let side = match align {
                Align::Left => "left",
                Align::Center => "center",
                Align::Right => "right",
            };
            let run = words(cell, n == 0);
            out.push_str(&format!("<w:tc><w:tcPr><w:tcW w:w=\"{width}\" w:type=\"dxa\"/></w:tcPr><w:p><w:pPr><w:jc w:val=\"{side}\"/></w:pPr>{run}</w:p></w:tc>"));
        }
        out.push_str("</w:tr>");
    }
    // (Word needs a paragraph after a table)
    out.push_str("</w:tbl><w:p/>");
    out
}

pub fn docx(text: &str, pics: &Path) -> Vec<u8> {
    // links and pictures are named in a separate part: (type, target, is a web address)
    let mut rels: Vec<(&str, String, bool)> = Vec::new();
    let mut media: Vec<(String, Vec<u8>)> = Vec::new();
    fn runs(list: &[Span], base: DocxStyle, rels: &mut Vec<(&str, String, bool)>) -> String {
        let mut out = String::new();
        for s in list {
            match web_link(s) {
                Some(l) => {
                    rels.push(("hyperlink", ascii_url(l), true));
                    out.push_str(&format!(
                        "<w:hyperlink r:id=\"rId{}\">{}</w:hyperlink>",
                        rels.len(),
                        docx_run(s, base, true)
                    ));
                }
                None => out.push_str(&docx_run(s, base, false)),
            }
        }
        out
    }
    let plain = |t: &str| Span { text: t.to_string(), ..Default::default() };
    let item = |depth: usize, mark: &str, body: String| {
        let left = 360 * (depth + 1);
        format!(
            "<w:p><w:pPr><w:tabs><w:tab w:val=\"left\" w:pos=\"{left}\"/></w:tabs><w:ind w:left=\"{left}\" w:hanging=\"360\"/></w:pPr><w:r><w:t>{mark}</w:t></w:r><w:r><w:tab/></w:r>{body}</w:p>"
        )
    };
    let none = DocxStyle::default();
    let mut body = String::new();
    for b in blocks(text) {
        let p = match b {
            Block::Heading(l, t) => {
                let size = match l {
                    1 => 40,
                    2 => 32,
                    3 => 28,
                    _ => 26,
                };
                let style = DocxStyle { bold: true, size: Some(size), ..none };
                format!(
                    "<w:p><w:pPr><w:keepNext/><w:spacing w:before=\"240\" w:after=\"120\"/><w:outlineLvl w:val=\"{}\"/></w:pPr>{}</w:p>",
                    l - 1,
                    runs(&t, style, &mut rels)
                )
            }
            Block::Para(t) => format!("<w:p>{}</w:p>", runs(&t, none, &mut rels)),
            Block::Bullet(d, t) => item(d, "•", runs(&t, none, &mut rels)),
            Block::Number(d, n, t) => item(d, &format!("{n}."), runs(&t, none, &mut rels)),
            Block::Todo(d, true, t) => {
                item(d, "☑", runs(&t, DocxStyle { strike: true, color: Some("777777"), ..none }, &mut rels))
            }
            Block::Todo(d, false, t) => item(d, "☐", runs(&t, none, &mut rels)),
            Block::Quote(t) => format!(
                "<w:p><w:pPr><w:ind w:left=\"540\"/></w:pPr>{}</w:p>",
                runs(&t, DocxStyle { italic: true, color: Some("666666"), ..none }, &mut rels)
            ),
            Block::Code(t) => format!(
                "<w:p>{}</w:p>",
                docx_run(&plain(&t.replace('\t', "    ")), DocxStyle { code: true, size: Some(20), ..none }, false)
            ),
            Block::Rule => "<w:p><w:pPr><w:pBdr><w:bottom w:val=\"single\" w:sz=\"6\" w:space=\"1\" w:color=\"CCCCCC\"/></w:pBdr></w:pPr></w:p>".to_string(),
            Block::Blank => "<w:p/>".to_string(),
            Block::Image(n) => match picture(pics, &n, &[Kind::Png, Kind::Jpeg]) {
                Some(p) => {
                    let k = media.len() + 1;
                    let file = format!("media/image{k}.{}", if p.kind == Kind::Png { "png" } else { "jpeg" });
                    rels.push(("image", file.clone(), false));
                    media.push((format!("word/{file}"), p.bytes));
                    // 9525 units per pixel, at most the width of the page
                    let (w, h) = fit(p.width as f64 * 9525.0, p.height as f64 * 9525.0, 6_120_000.0, 8_200_000.0);
                    let size = format!("cx=\"{w:.0}\" cy=\"{h:.0}\"");
                    let alt = xml(&n);
                    format!("<w:p><w:r><w:drawing><wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\"><wp:extent {size}/><wp:docPr id=\"{k}\" name=\"image{k}\" descr=\"{alt}\"/><a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><pic:pic><pic:nvPicPr><pic:cNvPr id=\"{k}\" name=\"image{k}\"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed=\"rId{}\"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext {size}/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>", rels.len())
                }
                None => format!(
                    "<w:p>{}</w:p>",
                    docx_run(
                        &plain(&image_placeholder(&n)),
                        DocxStyle { italic: true, color: Some("777777"), ..none },
                        false
                    )
                ),
            },
            Block::Table(t) => {
                let head = DocxStyle { bold: true, ..none };
                docx_table(&t, |cell, first| runs(&Table::spans(cell), if first { head } else { none }, &mut rels))
            }
        };
        body.push_str(&p);
    }
    let document = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><w:body>{body}<w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/><w:pgMar w:top=\"1134\" w:right=\"1134\" w:bottom=\"1134\" w:left=\"1134\" w:header=\"708\" w:footer=\"708\" w:gutter=\"0\"/></w:sectPr></w:body></w:document>"
    );
    const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let rels: String = rels
        .iter()
        .enumerate()
        .map(|(k, (kind, target, web))| {
            let mode = if *web { " TargetMode=\"External\"" } else { "" };
            format!("<Relationship Id=\"rId{}\" Type=\"{REL}/{kind}\" Target=\"{}\"{mode}/>", k + 1, xml(target))
        })
        .collect();
    let rels = format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{rels}</Relationships>");
    let mut z = Zip::new();
    z.add("[Content_Types].xml", b"<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Default Extension=\"png\" ContentType=\"image/png\"/><Default Extension=\"jpeg\" ContentType=\"image/jpeg\"/><Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/></Types>");
    z.add("_rels/.rels", b"<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"word/document.xml\"/></Relationships>");
    z.add("word/document.xml", document.as_bytes());
    z.add("word/_rels/document.xml.rels", rels.as_bytes());
    for (name, bytes) in &media {
        z.add(name, bytes);
    }
    z.finish()
}
