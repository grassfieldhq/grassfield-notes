//! Attachments: copy scanned documents / images / PDFs next to the library, read their text
//! in the background (tesseract for images, pdftotext for PDFs) and show thumbnails.

use crate::model::{Attachment, Library};
use eframe::egui;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};

pub const IMAGE_EXT: &[&str] = &["png", "jpg", "jpeg", "webp", "bmp", "tif", "tiff", "gif"];
pub const DOC_EXT: &[&str] = &["pdf"];

pub fn is_attachable(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .map(|e| {
            let e = e.to_lowercase();
            IMAGE_EXT.contains(&e.as_str()) || DOC_EXT.contains(&e.as_str())
        })
        .unwrap_or(false)
}

/// Largest picture or document read, attached or embedded in an export.
pub const MAX_PICTURE_BYTES: u64 = 64 * 1024 * 1024;
/// Largest width or height of a picture that is decoded or stored.
pub const MAX_PICTURE_SIDE: u32 = 20_000;

/// Most memory a decoded picture may take.
const MAX_PICTURE_MEMORY: u64 = 512 * 1024 * 1024;

/// What a file really is, from its first bytes (its name may say anything).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Png,
    Jpeg,
    Gif,
    Webp,
    Bmp,
    Tiff,
    Pdf,
}

impl Kind {
    pub fn sniff(head: &[u8]) -> Option<Kind> {
        let starts = |m: &[u8]| head.starts_with(m);
        Some(if starts(b"\x89PNG\r\n\x1a\n") {
            Kind::Png
        } else if starts(&[0xFF, 0xD8, 0xFF]) {
            Kind::Jpeg
        } else if starts(b"GIF87a") || starts(b"GIF89a") {
            Kind::Gif
        } else if head.len() >= 12 && starts(b"RIFF") && &head[8..12] == b"WEBP" {
            Kind::Webp
        } else if starts(b"BM") {
            Kind::Bmp
        } else if starts(b"II*\0") || starts(b"MM\0*") {
            Kind::Tiff
        } else if starts(b"%PDF-") {
            Kind::Pdf
        } else {
            return None;
        })
    }
    pub fn is_picture(self) -> bool {
        self != Kind::Pdf
    }
    /// A fixed extension, never taken from a file name.
    pub fn ext(self) -> &'static str {
        match self {
            Kind::Png => "png",
            Kind::Jpeg => "jpg",
            Kind::Gif => "gif",
            Kind::Webp => "webp",
            Kind::Bmp => "bmp",
            Kind::Tiff => "tif",
            Kind::Pdf => "pdf",
        }
    }
    pub fn mime(self) -> &'static str {
        match self {
            Kind::Png => "image/png",
            Kind::Jpeg => "image/jpeg",
            Kind::Gif => "image/gif",
            Kind::Webp => "image/webp",
            Kind::Bmp => "image/bmp",
            Kind::Tiff => "image/tiff",
            Kind::Pdf => "application/pdf",
        }
    }
}

/// What a regular file really is (a link is refused when `links` says so).
pub fn kind_of(path: &Path, links: crate::safefs::Links) -> Option<Kind> {
    use std::io::Read;
    let f = crate::safefs::open_regular(path, links).ok()?;
    let mut head = Vec::with_capacity(16);
    f.take(16).read_to_end(&mut head).ok()?;
    Kind::sniff(&head)
}

#[cfg(unix)]
fn executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).map(|m| m.permissions().mode() & 0o111 != 0).unwrap_or(true)
}

#[cfg(not(unix))]
fn executable(_: &Path) -> bool {
    false
}

/// A file that may be handed to the computer's default app without asking: its name and
/// its content both say picture or PDF, and it is not executable. (The default app is
/// chosen from the name, so a picture named "x.desktop" must not open directly.)
pub fn opens_safely(path: &Path, links: crate::safefs::Links) -> bool {
    let Some(kind) = kind_of(path, links) else { return false };
    let ext = path.extension().and_then(|e| e.to_str()).map(|e| e.to_lowercase()).unwrap_or_default();
    let named_alike =
        if kind == Kind::Pdf { DOC_EXT.contains(&ext.as_str()) } else { IMAGE_EXT.contains(&ext.as_str()) };
    named_alike && !executable(path)
}

/// Read a picture file: a regular file of bounded size whose content is a picture.
pub fn read_picture(path: &Path, links: crate::safefs::Links) -> Option<(Vec<u8>, Kind)> {
    let bytes = crate::safefs::read_regular(path, links, MAX_PICTURE_BYTES).ok()?;
    let kind = Kind::sniff(&bytes).filter(|k| k.is_picture())?;
    Some((bytes, kind))
}

/// Decode a picture with bounded dimensions and memory (no decompression bombs).
pub fn decode_picture(bytes: &[u8]) -> Option<image::DynamicImage> {
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_PICTURE_SIDE);
    limits.max_image_height = Some(MAX_PICTURE_SIDE);
    limits.max_alloc = Some(MAX_PICTURE_MEMORY);
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?;
    reader.limits(limits);
    use image::ImageDecoder;
    let mut decoder = reader.into_decoder().ok()?;
    if decoder.total_bytes() > MAX_PICTURE_MEMORY {
        return None;
    }
    // phones store photos as the sensor sees them, with a note saying which side is up
    let upright = decoder.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut img = image::DynamicImage::from_decoder(decoder).ok()?;
    img.apply_orientation(upright);
    Some(img)
}

/// A picture's width and height in pixels, and whether it is stored upright. Only its first
/// bytes are read, not the picture itself.
pub fn measure(bytes: &[u8]) -> Option<(u32, u32, bool)> {
    use image::ImageDecoder;
    let reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?;
    let mut decoder = reader.into_decoder().ok()?;
    let (w, h) = decoder.dimensions();
    let upright = decoder.orientation().map(|o| o == image::metadata::Orientation::NoTransforms).unwrap_or(true);
    (w > 0 && h > 0).then_some((w, h, upright))
}

/// A picture on white paper: what is see-through in it shows white, not black.
pub fn on_white(img: &image::DynamicImage) -> image::RgbImage {
    if !img.color().has_alpha() {
        return img.to_rgb8();
    }
    let rgba = img.to_rgba8();
    image::RgbImage::from_fn(rgba.width(), rgba.height(), |x, y| {
        let [r, g, b, a] = rgba.get_pixel(x, y).0;
        let mix = |c: u8| ((c as u32 * a as u32 + 255 * (255 - a as u32) + 127) / 255) as u8;
        image::Rgb([mix(r), mix(g), mix(b)])
    })
}

/// Read and decode a picture file.
pub fn load_picture(path: &Path, links: crate::safefs::Links) -> Option<image::DynamicImage> {
    read_picture(path, links).and_then(|(b, _)| decode_picture(&b))
}

pub fn path_of(note_id: u64, a: &Attachment) -> PathBuf {
    Library::attachment_dir(note_id).join(&a.name)
}

/// Copy a file into the note's attachment folder; returns the stored attachment.
/// Only regular files of bounded size whose content is a picture or a PDF are accepted.
pub fn store(note_id: u64, src: &Path) -> std::io::Result<Attachment> {
    if kind_of(src, crate::safefs::Links::Follow).is_none() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            crate::i18n::tr("ce n’est ni une image ni un PDF"),
        ));
    }
    let dir = Library::attachment_dir(note_id);
    std::fs::create_dir_all(&dir)?;
    let file = src.file_name().and_then(|n| n.to_str()).unwrap_or("document").to_string();
    let (stem, ext) = match file.rsplit_once('.') {
        Some((s, e)) => (s.to_string(), format!(".{e}")),
        None => (file.clone(), String::new()),
    };
    let mut name = file.clone();
    let mut k = 2;
    while dir.join(&name).exists() {
        name = format!("{stem} {k}{ext}");
        k += 1;
    }
    crate::safefs::copy_regular(src, crate::safefs::Links::Follow, &dir.join(&name), MAX_PICTURE_BYTES, 0o600)?;
    Ok(Attachment { name, text: String::new(), read: false })
}

fn has_tool(name: &str) -> bool {
    crate::platform::command(name).arg("-v").output().is_ok()
        || crate::platform::command(name).arg("--version").output().is_ok()
}

/// Which text readers are installed on this computer.
#[derive(Clone, Copy)]
pub struct Tools {
    pub ocr: bool,
    pub pdf: bool,
}

pub fn tools() -> Tools {
    static T: std::sync::OnceLock<Tools> = std::sync::OnceLock::new();
    *T.get_or_init(|| Tools { ocr: has_tool("tesseract"), pdf: has_tool("pdftotext") })
}

fn ocr_lang() -> String {
    let out = crate::platform::command("tesseract").arg("--list-langs").output();
    let langs = out.map(|o| String::from_utf8_lossy(&o.stdout).to_string()).unwrap_or_default();
    let have = |l: &str| langs.lines().any(|x| x.trim() == l);
    // the interface language first, then English, then French
    let mut picked: Vec<&str> = Vec::new();
    for code in [crate::i18n::lang().ocr_code(), "eng", "fra"] {
        if have(code) && !picked.contains(&code) {
            picked.push(code);
        }
    }
    if picked.is_empty() {
        "eng".into()
    } else {
        picked.join("+")
    }
}

/// Text readers run at most this long per document.
const READ_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(90);
/// Memory a text reader may use (address space; not on macOS, which has no such limit).
#[cfg(all(unix, not(target_os = "macos")))]
const READ_MEMORY: u64 = 1536 * 1024 * 1024;
/// Most text kept from one document.
const MAX_TEXT_BYTES: u64 = 4 * 1024 * 1024;
/// Text readers running at the same time.
const MAX_READERS: usize = 2;

/// Limits for a text reader, applied in the child just before it starts.
#[cfg(unix)]
fn limit_child(cmd: &mut std::process::Command) {
    use std::os::unix::process::CommandExt;
    let cpu = READ_TIMEOUT.as_secs();
    // SAFETY: only setrlimit runs between fork and exec; it is async-signal-safe and
    // touches no memory shared with the parent.
    unsafe {
        cmd.pre_exec(move || {
            let set = |res, value: u64| {
                let lim = libc::rlimit { rlim_cur: value as libc::rlim_t, rlim_max: value as libc::rlim_t };
                if libc::setrlimit(res, &lim) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            };
            // macOS does not support an address-space limit (setrlimit fails), and failing here would stop every
            // reader from starting: there the CPU, file-size and core limits and the timeout still hold
            #[cfg(not(target_os = "macos"))]
            set(libc::RLIMIT_AS, READ_MEMORY)?;
            set(libc::RLIMIT_CPU, cpu)?;
            // the readers only write to a pipe: no file of any size
            set(libc::RLIMIT_FSIZE, 0)?;
            set(libc::RLIMIT_CORE, 0)?;
            Ok(())
        });
    }
}

#[cfg(not(unix))]
fn limit_child(_: &mut std::process::Command) {}

/// Run a text reader with limits: memory, CPU time, a wall-clock timeout (the reader is
/// killed past it) and a cap on the text kept (what is past it is dropped).
fn run_reader(cmd: std::process::Command) -> Option<String> {
    let out = run_limited(cmd, None, READ_TIMEOUT, MAX_TEXT_BYTES)?;
    Some(String::from_utf8_lossy(&out).to_string())
}

fn run_limited(
    mut cmd: std::process::Command,
    input: Option<Vec<u8>>,
    timeout: std::time::Duration,
    max: u64,
) -> Option<Vec<u8>> {
    use std::io::{Read, Write};
    use std::process::Stdio;
    // tesseract would start one thread per core for each document
    cmd.env("OMP_THREAD_LIMIT", "1").stdout(Stdio::piped()).stderr(Stdio::null());
    cmd.stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() });
    limit_child(&mut cmd);
    let mut child = cmd.spawn().ok()?;
    if let (Some(mut stdin), Some(bytes)) = (child.stdin.take(), input) {
        std::thread::spawn(move || {
            let _ = stdin.write_all(&bytes);
        });
    }
    let stdout = child.stdout.take()?;
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let mut out = Vec::new();
        let _ = stdout.take(max).read_to_end(&mut out);
        let _ = tx.send(out);
    });
    let start = std::time::Instant::now();
    let mut out = None;
    let ended = loop {
        if out.is_none() {
            out = rx.try_recv().ok();
        }
        // enough text: the rest of the document is not read
        if out.as_ref().is_some_and(|o: &Vec<u8>| o.len() as u64 >= max) {
            break None;
        }
        match child.try_wait() {
            Ok(Some(s)) => break Some(s.success()),
            Ok(None) if start.elapsed() < timeout => std::thread::sleep(std::time::Duration::from_millis(20)),
            _ => break Some(false),
        }
    };
    if ended != Some(true) {
        let _ = child.kill();
        let _ = child.wait();
    }
    // (a stray grandchild could keep the pipe open: never wait for it long)
    let out = out.or_else(|| rx.recv_timeout(std::time::Duration::from_secs(5)).ok())?;
    let full = out.len() as u64 >= max;
    (ended != Some(false) || full).then_some(out)
}

/// What came of reading a document.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Reading {
    /// its text, empty when there is none
    Text(String),
    /// the reader is not installed or did not succeed: to be tried again at another start
    Later,
}

/// Most pages of a scanned PDF that are read.
const MAX_SCANNED_PAGES: usize = 30;

fn ocr(input: Vec<u8>) -> Option<String> {
    let mut c = crate::platform::command("tesseract");
    c.arg("stdin").arg("stdout").arg("-l").arg(ocr_lang());
    let out = run_limited(c, Some(input), READ_TIMEOUT, MAX_TEXT_BYTES)?;
    Some(String::from_utf8_lossy(&out).to_string())
}

/// The text of a PDF made of pictures: each page is drawn, then read like a photo.
fn read_scanned(path: &Path) -> Option<String> {
    let mut text = String::new();
    for page in 1..=MAX_SCANNED_PAGES {
        let p = page.to_string();
        let mut c = crate::platform::command("pdftoppm");
        c.args(["-r", "200", "-gray", "-png", "-singlefile", "-f", &p, "-l", &p]).arg(path);
        // past the last page there is nothing to draw
        let png = run_limited(c, None, READ_TIMEOUT, MAX_PICTURE_BYTES).filter(|b| !b.is_empty());
        let Some(png) = png else { break };
        text.push_str(&ocr(png)?);
        text.push('\n');
        if text.len() as u64 >= MAX_TEXT_BYTES {
            break;
        }
    }
    Some(text)
}

/// Read the text of an image (OCR) or a PDF.
/// Only regular files whose content is a picture or a PDF are handed to the readers.
pub fn read_text(path: &Path) -> Reading {
    let nothing = Reading::Text(String::new());
    let Some(kind) = kind_of(path, crate::safefs::Links::Refuse) else { return nothing };
    if std::fs::metadata(path).map(|m| m.len() > MAX_PICTURE_BYTES).unwrap_or(true) {
        return nothing;
    }
    let have = tools();
    if !(if kind == Kind::Pdf { have.pdf } else { have.ocr }) {
        return Reading::Later;
    }
    // (attachment paths are absolute, so they are never read as options)
    let text = if kind == Kind::Pdf {
        let mut c = crate::platform::command("pdftotext");
        c.arg("-layout").arg(path).arg("-");
        match run_reader(c) {
            Some(t) if t.trim().is_empty() && have.ocr => read_scanned(path),
            t => t,
        }
    } else {
        let mut c = crate::platform::command("tesseract");
        c.arg(path).arg("stdout").arg("-l").arg(ocr_lang());
        run_reader(c)
    };
    let Some(t) = text else { return Reading::Later };
    // tidy: collapse runs of blank lines
    let mut lines: Vec<&str> = Vec::new();
    for l in t.lines() {
        let l = l.trim_end();
        if l.trim().is_empty() && lines.last().map(|x| x.trim().is_empty()).unwrap_or(true) {
            continue;
        }
        lines.push(l);
    }
    Reading::Text(lines.join("\n").trim().to_string())
}

/// Background text reading for attachments: a queue, read by at most `MAX_READERS`
/// documents at a time (attachments may arrive by the dozen from a sync).
pub struct Reader {
    tx: Sender<(u64, String, Reading)>,
    rx: Receiver<(u64, String, Reading)>,
    /// queued or being read
    pending: HashSet<(u64, String)>,
    queue: VecDeque<(u64, String, PathBuf)>,
    /// could not be read this time (no reader installed, or it failed)
    later: HashSet<(u64, String)>,
    running: usize,
}

impl Default for Reader {
    fn default() -> Self {
        let (tx, rx) = channel();
        Self { tx, rx, pending: HashSet::new(), queue: VecDeque::new(), later: HashSet::new(), running: 0 }
    }
}

impl Reader {
    pub fn is_reading(&self, note_id: u64, name: &str) -> bool {
        self.pending.contains(&(note_id, name.to_string()))
    }

    pub fn busy(&self) -> bool {
        !self.pending.is_empty()
    }

    /// Queue every attachment that hasn't been read yet, and start readers when free.
    pub fn queue_unread(&mut self, lib: &Library, ctx: &egui::Context) {
        for n in &lib.notes {
            for a in &n.attachments {
                if a.read {
                    continue;
                }
                let key = (n.id, a.name.clone());
                if !self.pending.contains(&key) && !self.later.contains(&key) {
                    self.pending.insert((n.id, a.name.clone()));
                    self.queue.push_back((n.id, a.name.clone(), path_of(n.id, a)));
                }
            }
        }
        while self.running < MAX_READERS {
            let Some((id, name, path)) = self.queue.pop_front() else { break };
            self.running += 1;
            let tx = self.tx.clone();
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                let text = read_text(&path);
                let _ = tx.send((id, name, text));
                ctx.request_repaint();
            });
        }
    }

    /// Documents marked as read without any text while their reader was not installed (or
    /// by a version that did not look at scanned PDFs) are read again once it is there.
    pub fn read_again(&mut self, lib: &mut Library) {
        let have = tools();
        let (images, pdfs) = (have.ocr && !lib.read_images, have.pdf && have.ocr && !lib.read_scans);
        if !images && !pdfs {
            return;
        }
        for a in lib.notes.iter_mut().flat_map(|n| &mut n.attachments) {
            // (a sketch has no text to look for)
            let image = a.is_image() && !a.name.ends_with(".png.sketch.json");
            if a.read && a.text.is_empty() && ((images && image) || (pdfs && a.is_pdf())) {
                a.read = false;
            }
        }
        lib.read_images |= images;
        lib.read_scans |= pdfs;
    }

    /// Store finished results; returns true when something changed.
    pub fn poll(&mut self, lib: &mut Library) -> bool {
        let mut changed = false;
        while let Ok((id, name, text)) = self.rx.try_recv() {
            self.running = self.running.saturating_sub(1);
            self.pending.remove(&(id, name.clone()));
            let Reading::Text(text) = text else {
                self.later.insert((id, name));
                continue;
            };
            if let Some(n) = lib.get_mut(id) {
                if let Some(a) = n.attachments.iter_mut().find(|a| a.name == name) {
                    a.text = text;
                    a.read = true;
                    changed = true;
                }
            }
        }
        changed
    }
}

/// Thumbnails of image attachments, loaded once.
#[derive(Default)]
pub struct Thumbs {
    map: HashMap<(u64, String), Option<egui::TextureHandle>>,
}

impl Thumbs {
    /// Forget a thumbnail after its file changed.
    pub fn invalidate(&mut self, note_id: u64, name: &str) {
        self.map.remove(&(note_id, name.to_string()));
    }

    pub fn get(&mut self, ctx: &egui::Context, note_id: u64, a: &Attachment) -> Option<egui::TextureHandle> {
        if !a.is_image() {
            return None;
        }
        let key = (note_id, a.name.clone());
        if let Some(t) = self.map.get(&key) {
            return t.clone();
        }
        let tex = load_picture(&path_of(note_id, a), crate::safefs::Links::Refuse).map(|img| {
            let small = img.thumbnail(1000, 1000).to_rgba8();
            let size = [small.width() as usize, small.height() as usize];
            let ci = egui::ColorImage::from_rgba_unmultiplied(size, small.as_raw());
            ctx.load_texture(
                format!(
                    "thumb-{note_id}-{}-{}",
                    a.name,
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_nanos())
                        .unwrap_or(0)
                ),
                ci,
                egui::TextureOptions::LINEAR,
            )
        });
        self.map.insert(key, tex.clone());
        tex
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_pictures_and_pdfs_open_by_themselves() {
        let dir = std::env::temp_dir().join(format!("gf-opens-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let opens = |name: &str, content: &[u8]| {
            let path = dir.join(name);
            std::fs::write(&path, content).unwrap();
            opens_safely(&path, crate::safefs::Links::Refuse)
        };
        let (pdf, png) = (b"%PDF-1.7\n%....\n1 0 obj".as_slice(), b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".as_slice());
        assert!(opens("Lettre.PDF", pdf) && opens("photo.png", png));
        for ext in [
            "exe", "scr", "com", "cpl", "lnk", "bat", "cmd", "vbs", "vbe", "wsf", "hta", "reg", "jnlp", "jar", "sh",
            "desktop", "autre", "",
        ] {
            assert!(!opens(&format!("facture.{ext}"), pdf) && !opens(&format!("facture.pdf.{ext}"), png), "{ext}");
        }
        assert!(!opens("facture.pdf", b"MZ\x90\0") && !opens("photo2.png", b"#!/bin/sh\n") && !opens("lettre", pdf));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn readers_only_read_pictures_and_pdfs() {
        let dir = std::env::temp_dir().join(format!("gf-reader-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // a PDF by name only: never handed to pdftotext
        let fake = dir.join("fake.pdf");
        std::fs::write(&fake, "#!/bin/sh\n").unwrap();
        assert_eq!(read_text(&fake), Reading::Text(String::new()));
        assert_eq!(kind_of(&fake, crate::safefs::Links::Refuse), None);
    }

    #[cfg(unix)]
    #[test]
    fn a_reader_is_stopped_and_limited() {
        // a reader that never ends is killed at the timeout (shortened here)
        let mut slow = std::process::Command::new("sh");
        slow.arg("-c").arg("sleep 60");
        let t = std::time::Instant::now();
        assert_eq!(run_limited(slow, None, std::time::Duration::from_millis(500), 1000), None);
        assert!(t.elapsed() < std::time::Duration::from_secs(10));
        // and it runs with CPU, memory and file-size limits
        let mut cmd = std::process::Command::new("sh");
        cmd.arg("-c").arg("ulimit -t; ulimit -v; ulimit -f");
        let out = run_reader(cmd).unwrap();
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines[0], READ_TIMEOUT.as_secs().to_string(), "CPU limit");
        #[cfg(not(target_os = "macos"))]
        assert_eq!(lines[1], (READ_MEMORY / 1024).to_string(), "memory limit");
        assert_eq!(lines[2], "0", "no file writes");
        // a document with too much text keeps its beginning
        let mut long = std::process::Command::new("sh");
        long.arg("-c").arg("yes texte");
        assert_eq!(run_limited(long, None, std::time::Duration::from_secs(20), 600).map(|o| o.len()), Some(600));
        // and what a reader is given on its input reaches it
        let mut copy = std::process::Command::new("cat");
        copy.arg("-");
        let given = vec![7u8; 300_000];
        assert_eq!(run_limited(copy, Some(given.clone()), READ_TIMEOUT, 1 << 20), Some(given));
    }

    #[test]
    fn pictures_open_upright_and_on_white() {
        // every format the chooser offers can be decoded
        let img = image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(6, 4, image::Rgb([10, 200, 30])));
        for f in [
            image::ImageFormat::Png,
            image::ImageFormat::Jpeg,
            image::ImageFormat::Gif,
            image::ImageFormat::WebP,
            image::ImageFormat::Bmp,
            image::ImageFormat::Tiff,
        ] {
            let mut out = std::io::Cursor::new(Vec::new());
            img.write_to(&mut out, f).unwrap();
            assert!(Kind::sniff(out.get_ref()).is_some(), "{f:?}");
            assert_eq!(decode_picture(out.get_ref()).map(|i| (i.width(), i.height())), Some((6, 4)), "{f:?}");
        }
        // a phone photo that says "turn me a quarter to the right" (EXIF orientation 6)
        let mut jpg = std::io::Cursor::new(Vec::new());
        img.write_to(&mut jpg, image::ImageFormat::Jpeg).unwrap();
        let exif = b"Exif\0\0MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0";
        let mut turned = jpg.get_ref()[..2].to_vec();
        turned.extend([0xFF, 0xE1, 0, exif.len() as u8 + 2]);
        turned.extend(exif);
        turned.extend(&jpg.get_ref()[2..]);
        assert_eq!(decode_picture(&turned).map(|i| (i.width(), i.height())), Some((4, 6)));
        // see-through parts are white
        let clear = image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(1, 1, image::Rgba([0, 0, 0, 0])));
        assert_eq!(on_white(&clear).get_pixel(0, 0).0, [255, 255, 255]);
    }

    #[test]
    fn at_most_two_readers_run_at_once() {
        let mut lib = Library::default();
        let id = lib.new_note("# docs".into());
        for k in 0..5 {
            lib.get_mut(id).unwrap().attachments.push(Attachment {
                name: format!("missing-{k}.png"),
                text: String::new(),
                read: false,
            });
        }
        let ctx = egui::Context::default();
        let mut r = Reader::default();
        r.queue_unread(&lib, &ctx);
        assert_eq!(r.running, MAX_READERS);
        assert_eq!(r.queue.len(), 5 - MAX_READERS);
        // as readers finish, the queue drains, never more than two at a time
        let start = std::time::Instant::now();
        while r.busy() && start.elapsed() < std::time::Duration::from_secs(20) {
            r.poll(&mut lib);
            r.queue_unread(&lib, &ctx);
            assert!(r.running <= MAX_READERS);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(!r.busy());
        assert!(lib.get(id).unwrap().attachments.iter().all(|a| a.read));
    }
}
