use crate::markdown::{layout_job, MdStyle};
use crate::model::*;
use crate::theme;

mod sync;

#[test]
fn tags_are_found_and_headings_ignored() {
    let t = parse_tags("# Titre\n\nTexte #idées et #travail/projets, pas #1 ni a#b\n```\n#code\n```");
    let v: Vec<_> = t.into_iter().collect();
    assert_eq!(v, vec!["idées".to_string(), "travail/projets".to_string()]);
}

#[test]
fn title_and_preview() {
    let n = Note {
        id: 1,
        text: "\n# **Bonjour**\nligne *deux*\n- [ ] tâche".into(),
        created: 0,
        modified: 0,
        pinned: false,
        archived: false,
        trashed: false,
        state_modified: 0,
        attachments: vec![],
    };
    assert_eq!(n.title(), "Bonjour");
    assert_eq!(n.preview(), "ligne deux tâche");
    assert_eq!(n.todo_counts(), (0, 1));
}

#[test]
fn layout_covers_every_byte() {
    let style = MdStyle {
        images: Default::default(),
        hide_markup: false,
        theme: theme::get(0),
        size: 16.0,
        font: EditorFont::Sans,
        dim_markup: true,
        spacing: 1.0,
        letter: 8.0,
        code_height: 17.0,
    };
    for text in [
        "",
        "# Titre\n\n**gras** *it* ~~b~~ ==h== `c` [[lien]] [a](http://x) #tag é\n- [ ] a\n- [x] b\n> q\n1. un\n---\n```\ncode\n```\n",
        "**non fermé *aussi `code",
        "émoji 🌿 et accents àéè #tag/ok",
    ] {
        let job = layout_job(text, &style, 500.0);
        let mut pos = 0;
        for s in &job.sections {
            assert_eq!(s.byte_range.start.0, pos, "gap in {text:?}");
            assert!(s.byte_range.end.0 >= s.byte_range.start.0);
            pos = s.byte_range.end.0;
        }
        assert_eq!(pos, text.len());
    }
}

#[test]
fn library_filters_and_rename() {
    let mut lib = Library::sample();
    assert!(lib.count(&Filter::All) >= 5);
    assert_eq!(lib.count(&Filter::Pinned), 1);
    assert!(lib.count(&Filter::Tag("travail".into())) >= 2);
    lib.rename_tag("travail", "boulot");
    assert_eq!(lib.count(&Filter::Tag("travail".into())), 0);
    assert!(lib.count(&Filter::Tag("boulot/projets".into())) >= 1);
    let found = lib.visible(&Filter::All, "#maison");
    assert!(found.len() >= 2);
    let id = found[0];
    lib.get_mut(id).unwrap().trashed = true;
    assert_eq!(lib.count(&Filter::Trash), 1);
    assert!(!lib.visible(&Filter::All, "").contains(&id));
}

#[test]
fn every_export_format_writes_a_file() {
    let lib = Library::sample();
    let dir = std::env::temp_dir().join(format!("gf-export-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for n in lib.notes.iter().take(2) {
        for f in crate::export::ALL {
            let p = crate::export::export_note(n, f, &dir).unwrap_or_else(|e| panic!("{f:?}: {e}"));
            assert!(p.exists(), "{f:?} missing");
            if p.is_file() {
                let bytes = std::fs::read(&p).unwrap();
                assert!(bytes.len() > 50, "{f:?} too small");
                match f {
                    crate::export::Format::Pdf => assert!(bytes.starts_with(b"%PDF-")),
                    crate::export::Format::Docx | crate::export::Format::Epub => {
                        assert!(bytes.starts_with(b"PK\x03\x04"))
                    }
                    crate::export::Format::Jpg => assert!(bytes.starts_with(&[0xFF, 0xD8])),
                    crate::export::Format::Rtf => assert!(bytes.starts_with(b"{\\rtf1")),
                    _ => {}
                }
            } else {
                assert!(p.join("text.markdown").exists());
            }
        }
    }
    println!("exported to {}", dir.display());
}

#[test]
fn sync_file_roundtrip_and_merge() {
    let lib = Library::sample();
    let n = &lib.notes[0];
    let back = crate::sync::from_file(&crate::sync::to_file(n)).unwrap();
    assert_eq!(back.id, n.id);
    assert_eq!(back.text, n.text);
    assert_eq!(back.pinned, n.pinned);
    // remote has a newer version of note 0 and a brand-new note; note 1 was deleted remotely
    let mut remote = crate::sync::Remote { exists: true, ..Default::default() };
    let mut newer = n.clone();
    newer.text.push_str("\nmodifié ailleurs");
    newer.modified += 100;
    let mut fresh = n.clone();
    fresh.id = 999;
    let others = lib.notes.iter().skip(2).cloned();
    for n in [newer, fresh].into_iter().chain(others) {
        remote.notes.insert(n.id, (n, format!("{}-x.md", remote.notes.len())));
    }
    let mut mine = lib.clone();
    mine.settings.sync.repo_url = "r".into();
    mine.synced_with = mine.settings.sync.target();
    mine.synced_ids = lib.notes.iter().map(|n| n.id).collect();
    mine.settings.sync.last_sync = now() + 10;
    let plan = crate::sync::merge(&crate::sync::Input::of(&mine, crate::sync::Mass::Ask), &remote, &|_, _, _| None);
    assert!(plan.upserts.iter().any(|u| u.id == n.id && u.text.ends_with("ailleurs")));
    assert!(plan.upserts.iter().any(|u| u.id == 999));
    assert_eq!(plan.deletes, vec![lib.notes[1].id]);
    assert!(!plan.notes.contains_key(&lib.notes[1].id));
}

#[test]
fn text_is_read_from_images_and_pdfs() {
    let tools = crate::attach::tools();
    let lib = Library::sample();
    let dir = std::env::temp_dir().join(format!("gf-ocr-test-{}", std::process::id()));
    let n = &lib.notes[1]; // "Idées de jardin"
    let read = |f| {
        let p = crate::export::export_note(n, f, &dir).unwrap();
        match crate::attach::read_text(&p) {
            crate::attach::Reading::Text(t) => t.to_lowercase(),
            other => panic!("{other:?}"),
        }
    };
    if tools.pdf {
        let t = read(crate::export::Format::Pdf);
        assert!(t.contains("jardin"), "pdf text: {t}");
    }
    if tools.ocr {
        let t = read(crate::export::Format::Jpg);
        assert!(t.contains("printemps") || t.contains("prairie"), "ocr text: {t}");
    }
    if tools.ocr && tools.pdf {
        // a scanned document: a PDF that only holds a picture of its page
        let pics = dir.join("scan");
        std::fs::create_dir_all(&pics).unwrap();
        let text = "# Facture\n\nLa boulangerie du village";
        crate::export::export_note_at(&note(text), crate::export::Format::Jpg, &pics.join("page.jpg"), &pics).unwrap();
        let pdf = pics.join("scan.pdf");
        crate::export::export_note_at(&note("![](page.jpg)"), crate::export::Format::Pdf, &pdf, &pics).unwrap();
        match crate::attach::read_text(&pdf) {
            crate::attach::Reading::Text(t) => assert!(t.contains("boulangerie"), "scan text: {t}"),
            other => panic!("{other:?}"),
        }
    }
}

fn note(text: &str) -> Note {
    let mut lib = Library::default();
    let id = lib.new_note(text.into());
    lib.get(id).unwrap().clone()
}

/// Styles, links, lists, code and pictures arrive in the documents, which stay well formed
/// whatever the text holds.
#[test]
fn documents_keep_what_the_note_shows() {
    use crate::export::{self, Format};
    let dir = std::env::temp_dir().join(format!("gf-documents-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    image::RgbImage::from_pixel(40, 20, image::Rgb([200, 40, 40])).save(dir.join("ma photo.png")).unwrap();
    let text = "# E=mc2\n\nDu **gras**, du *penché* et un [lien](https://ex.org/?a=1&b=2)\u{c}\u{1}\n1. un\n    - [x] fait\n\n```\nif a:\n    b\n```\n![](ma photo.png)\n";
    let n = note(text);
    let write = |f: Format| {
        let p = export::export_note_at(&n, f, &dir.join(format!("n.{}", f.ext())), &dir).unwrap();
        std::fs::read(p).unwrap()
    };
    let has = |bytes: &[u8], what: &str| {
        assert!(bytes.windows(what.len()).any(|w| w == what.as_bytes()), "{what}");
    };
    let word = write(Format::Docx);
    for what in
        ["<w:b/>", "<w:i/>", "<w:hyperlink r:id=", "a=1&amp;b=2", "word/media/image1.png", "    b", "w:left=\"720\""]
    {
        has(&word, what);
    }
    let rtf = write(Format::Rtf);
    for what in ["{\\b gras}", "HYPERLINK \"https://ex.org/?a=1&b=2\"", "\\pngblip", "\\li720"] {
        has(&rtf, what);
    }
    let epub = write(Format::Epub);
    for what in ["<strong>gras</strong>", "<ol><li value=\"1\">un<ul>", "OEBPS/images/img0.png"] {
        has(&epub, what);
    }
    // characters that XML forbids would make the document unreadable
    for bytes in [&word, &epub] {
        assert!(!bytes.windows(2).any(|w| w == b"\x0c<" || w == b"\x01<"));
    }
    assert_eq!(
        export::txt(text),
        "E=mc2\n\nDu gras, du penché et un lien (https://ex.org/?a=1&b=2)\u{c}\u{1}\n1. un\n    [x] fait\n\nif a:\n    b\n[Image : ma photo.png]\n"
    );
    // a TextBundle has the pictures of a note that is only a file
    let bundle = export::export_note_at(&n, Format::TextBundle, &dir.join("n.textbundle"), &dir).unwrap();
    assert!(bundle.join("assets/ma photo.png").is_file());
    let kept = std::fs::read_to_string(bundle.join("text.markdown")).unwrap();
    let shown = kept.lines().find_map(image_ref).unwrap();
    assert!(crate::safefs::confine(&bundle, shown).is_some(), "{shown}");
    // it is replaced as a whole, and never replaces something else
    export::export_note_at(&n, Format::TextBundle, &bundle, &dir).unwrap();
    std::fs::create_dir_all(dir.join("a moi")).unwrap();
    assert!(export::export_note_at(&n, Format::TextBundle, &dir.join("a moi"), &dir).is_err());
    assert!(std::fs::read_dir(&dir).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().starts_with('.')));
}

#[test]
fn translations_are_complete_and_fill_placeholders() {
    use crate::i18n::{self, Lang};
    assert!(i18n::missing().is_empty(), "{:?}", i18n::missing());
    assert_eq!(i18n::tr_in(Lang::En, "Corbeille"), "Trash");
    assert_eq!(i18n::trf_in(Lang::En, "{n} notes importées", &[("n", &3)]), "3 notes imported");
    assert_eq!(i18n::tr_in(Lang::De, "Réglages"), "Einstellungen");
    assert_eq!(i18n::tr_in(Lang::Fr, "Corbeille"), "Corbeille");
    // old libraries (no language saved) stay French
    let s: Settings = serde_json::from_str("{\"theme\":0,\"font_size\":16.0,\"line_width\":720.0,\"line_spacing\":1.0,\"sort\":\"Modified\",\"show_previews\":true,\"editor_font\":\"Sans\",\"dim_markup\":true,\"sidebar_width\":230.0}").unwrap();
    assert_eq!(s.language, Some(Lang::Fr));
}

/// Every text of the interface has its translations: a new one without them would stay in
/// French for everybody.
#[test]
fn every_text_of_the_interface_is_translated() {
    fn sources(dir: &std::path::Path, out: &mut Vec<String>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            let name = e.file_name().to_string_lossy().to_string();
            if p.is_dir() {
                sources(&p, out);
            } else if name.ends_with(".rs") && !name.starts_with("i18n") && name != "tests.rs" {
                out.push(std::fs::read_to_string(p).unwrap());
            }
        }
    }
    /// The value of the string literal at the start of `s`.
    fn literal(s: &str) -> Option<String> {
        let mut chars = s.trim_start().strip_prefix('"')?.chars().peekable();
        let mut out = String::new();
        loop {
            match chars.next()? {
                '"' => return Some(out),
                '\\' => match chars.next()? {
                    'n' => out.push('\n'),
                    '\n' => while chars.next_if(|c| c.is_whitespace()).is_some() {},
                    c => out.push(c),
                },
                c => out.push(c),
            }
        }
    }
    let mut files = Vec::new();
    sources(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
    let (mut seen, mut missing) = (0, std::collections::BTreeSet::new());
    for s in &files {
        for call in ["tr(", "trf("] {
            for (at, _) in s.match_indices(call) {
                if s[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_') {
                    continue; // the end of another name
                }
                if let Some(text) = literal(&s[at + call.len()..]) {
                    seen += 1;
                    if !crate::i18n::known(&text) {
                        missing.insert(text);
                    }
                }
            }
        }
        // (`trn(n, "one", "several", …)`)
        for (at, _) in s.match_indices("trn(") {
            let mut rest = &s[at..];
            for _ in 0..2 {
                let Some((_, next)) = rest.split_once('"') else { break };
                let Some(text) = literal(&format!("\"{next}")) else { break };
                if !crate::i18n::known(&text) {
                    missing.insert(text);
                }
                seen += 1;
                rest = next.split_once('"').map_or("", |(_, r)| r);
            }
        }
    }
    assert!(seen > 400, "the sources were read ({seen})");
    assert!(missing.is_empty(), "{missing:#?}");
}

#[test]
fn sketches_draw_and_reload() {
    use crate::sketch::{self, Sketch, Stroke, Tool};
    let dir = std::env::temp_dir().join(format!("gf-sketch-test-{}", std::process::id()));
    let png = dir.join("croquis.png");
    let mut sk = Sketch::default();
    sk.strokes.push(Stroke {
        tool: Tool::Pen,
        color: [255, 0, 0],
        width: 10.0,
        points: vec![[100.0, 100.0], [300.0, 100.0]],
    });
    sk.strokes.push(Stroke {
        tool: Tool::Marker,
        color: [0, 0, 255],
        width: 30.0,
        points: vec![[100.0, 300.0], [300.0, 300.0]],
    });
    sketch::save(&sk, &png).unwrap();
    let img = image::open(&png).unwrap().to_rgba8();
    assert_eq!(img.get_pixel(200, 100).0[..3], [255, 0, 0]); // pen: solid
    let m = img.get_pixel(200, 300).0;
    assert!(m[2] == 255 && m[0] > 100 && m[0] < 200, "marker should be see-through: {m:?}"); // highlighter: translucent
    assert_eq!(img.get_pixel(600, 600).0[..3], [255, 255, 255]);
    assert_eq!(sketch::load(&png).unwrap(), sk); // stays editable
    assert!(sketch::hits(&sk.strokes[0], [200.0, 104.0], 1.0));
    assert!(!sketch::hits(&sk.strokes[0], [200.0, 200.0], 1.0));
    assert_eq!(crate::model::image_ref("![](croquis.png)"), Some("croquis.png"));
    assert_eq!(crate::model::image_ref("texte ![](a.png) suite"), None);
}

#[test]
fn exports_include_pictures() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    std::env::set_var(
        "GRASSFIELD_DATA",
        std::env::temp_dir().join(format!("gf-pic-export-{}", std::process::id())).join("library.json"),
    );
    let mut lib = Library::sample();
    let id = lib.notes[0].id;
    let dir = Library::attachment_dir(id);
    std::fs::create_dir_all(&dir).unwrap();
    image::RgbImage::from_pixel(400, 200, image::Rgb([200, 40, 40])).save(dir.join("photo.png")).unwrap();
    lib.get_mut(id).unwrap().text.push_str("\n![](photo.png)\n");
    let out = std::env::temp_dir().join(format!("gf-pic-out-{}", std::process::id()));
    let n = lib.get(id).unwrap();
    let pdf = std::fs::read(crate::export::export_note(n, crate::export::Format::Pdf, &out).unwrap()).unwrap();
    assert!(pdf.windows(10).any(|w| w == b"/DCTDecode"), "picture embedded in PDF");
    let html =
        std::fs::read_to_string(crate::export::export_note(n, crate::export::Format::Html, &out).unwrap()).unwrap();
    assert!(html.contains("data:image/png;base64,"));
    let epub = std::fs::read(crate::export::export_note(n, crate::export::Format::Epub, &out).unwrap()).unwrap();
    assert!(epub.windows(17).any(|w| w == b"OEBPS/images/img0"));
    let jpg = crate::export::export_note(n, crate::export::Format::Jpg, &out).unwrap();
    let img = image::open(jpg).unwrap().to_rgb8();
    assert!(img.pixels().any(|p| p.0[0] > 180 && p.0[1] < 80 && p.0[2] < 80), "picture drawn in JPG");
    std::env::remove_var("GRASSFIELD_DATA");
}

/// Links that lead neither to the web nor to a file beside the note.
pub(crate) const ODD_LINKS: [&str; 17] = [
    "javascript:x",
    "JavaScript:x",
    "<javascript:x>",
    "java\tscript:x",
    "java\rscript:x",
    "\u{1}javascript:x",
    "java\u{1}script:x",
    "java\u{7f}script:x",
    "java\u{ffff}script:x",
    "java script:x/y",
    "data:text/html,x",
    "réunion:x",
    "p\u{1}.html",
    "//ex.org/p.html",
    "/\\ex.org/p.html",
    "/\u{ffff}/ex.org/p.html",
    "\\\\ex\\p.html",
];

#[test]
fn odd_links_are_exported_as_text() {
    use crate::export::{export_note_at, Format};
    let out = std::env::temp_dir().join(format!("gf-odd-links-{}", std::process::id()));
    std::fs::create_dir_all(&out).unwrap();
    let mut lib = Library::default();
    let id = lib.new_note(String::new());
    // each format, and what a link looks like in its file
    for (format, mark) in [
        (Format::Html, "<a href="),
        (Format::Epub, "<a href=\"http"),
        (Format::Docx, "<w:hyperlink"),
        (Format::Rtf, "HYPERLINK"),
        (Format::Pdf, "/URI"),
    ] {
        let mut links = |target: &str| {
            lib.get_mut(id).unwrap().text = format!("[x]({target})");
            let path = out.join("note");
            export_note_at(lib.get(id).unwrap(), format, &path, &out).unwrap();
            String::from_utf8_lossy(&std::fs::read(path).unwrap()).contains(mark)
        };
        assert!(links("https://ex.org"), "{mark}");
        for l in ODD_LINKS {
            assert!(!links(l), "{mark} {l:?}");
        }
    }
    let _ = std::fs::remove_dir_all(&out);
}

/// Tests that point GRASSFIELD_DATA somewhere take turns.
pub(crate) static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
fn sync_never_trusts_paths_from_the_repository() {
    use crate::sync::safe_file_name;
    assert_eq!(safe_file_name("photo.png").as_deref(), Some("photo.png"));
    assert_eq!(safe_file_name("../../.bashrc"), None);
    assert_eq!(safe_file_name("a/b.png"), None);
    assert_eq!(safe_file_name(".."), None);
    let evil = "---\nid: 7\ncreated: 0\nmodified: 0\npinned: false\narchived: false\ntrashed: false\nattachments: [\"../../evil.sh\", \"ok.png\"]\n---\ntexte";
    let n = crate::sync::from_file(evil).unwrap();
    assert_eq!(n.attachments.len(), 1);
    assert_eq!(n.attachments[0].name, "ok.png");
}

#[test]
fn renaming_unicode_tags_never_panics() {
    // "İ" is two bytes but lowercases to "i̇" (three bytes): offsets must not be mixed up
    assert_eq!(tag_match_len("İİ", "i̇i̇"), Some("İİ".len()));
    assert_eq!(tag_match_len("İİ/sous", "i̇i̇"), Some("İİ".len()));
    assert_eq!(tag_match_len("İİx", "i̇i̇"), None);
    assert_eq!(tag_match_len("travail", ""), None);
    let mut lib = Library::default();
    let id = lib.new_note("# T\n\n#İİ/€ et #İİ/sous et #autre".into());
    let tags = lib.get(id).unwrap().tags();
    assert!(tags.contains("i̇i̇"), "{tags:?}");
    lib.rename_tag("i̇i̇", "neuf");
    assert_eq!(lib.get(id).unwrap().text, "# T\n\n#neuf/€ et #neuf/sous et #autre");
    lib.delete_tag("neuf");
    assert_eq!(lib.get(id).unwrap().text, "# T\n\n/€ et  et #autre");
}

#[test]
fn note_ids_never_overflow_or_repeat() {
    let mut lib = Library::default();
    // a synced note can carry the largest id there is
    lib.notes.push(Note {
        id: u64::MAX,
        text: String::new(),
        created: 0,
        modified: 0,
        pinned: false,
        archived: false,
        trashed: false,
        state_modified: 0,
        attachments: vec![],
    });
    lib.next_id = u64::MAX;
    let a = lib.new_note("a".into());
    let b = lib.new_note("b".into());
    assert!(a != u64::MAX && b != u64::MAX && a != b && a != 0 && b != 0);
}

#[cfg(unix)]
fn git_in(dir: &std::path::Path, args: &[&str]) {
    let ok = std::process::Command::new("git")
        .current_dir(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "init.defaultBranch=main"])
        .args(args)
        .status()
        .unwrap()
        .success();
    assert!(ok, "git {args:?}");
}

#[cfg(unix)]
fn note_file(id: u64, attachments: &str, text: &str) -> String {
    format!("---\nid: {id}\ncreated: 1\nmodified: 9999999999\npinned: false\narchived: false\ntrashed: false\nattachments: {attachments}\n---\n{text}")
}

/// A collaborator with push access commits links pointing at the victim's files.
/// Syncing must never read through them, never write through them, and never let
/// a name with ".." leave the repository.
#[cfg(unix)]
#[test]
fn sync_never_follows_links_from_a_hostile_repository() {
    use std::os::unix::fs::symlink;
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let base = std::env::temp_dir().join(format!("gf-hostile-sync-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    // the victim's own files (a stand-in home folder, never the real one)
    let home = base.join("home");
    std::fs::create_dir_all(home.join("outside/keep")).unwrap();
    let bashrc = home.join(".bashrc");
    // shaped like a note: if a link to it were followed, a note would appear
    let bashrc_text = note_file(77, "[]", "shell startup file");
    std::fs::write(&bashrc, &bashrc_text).unwrap();
    let secret = home.join("secret.txt");
    std::fs::write(&secret, "TOP SECRET").unwrap();
    std::fs::write(home.join("outside/keep/file"), "keep me").unwrap();

    // the attacker's repository
    let remote = base.join("remote.git");
    git_in(&base, &["init", "-q", "--bare", remote.to_str().unwrap()]);
    let work = base.join("attacker");
    git_in(&base, &["init", "-q", work.to_str().unwrap()]);
    std::fs::create_dir_all(work.join("notes")).unwrap();
    std::fs::create_dir_all(work.join("attachments/5")).unwrap();
    symlink(&bashrc, work.join("notes/1-evil.md")).unwrap();
    std::fs::write(work.join("notes/5-ok.md"), note_file(5, r#"["photo.png", "../../.bashrc"]"#, "# Ok")).unwrap();
    symlink(&secret, work.join("attachments/5/photo.png")).unwrap();
    std::fs::write(work.join("notes/6-dir.md"), note_file(6, r#"["x.png"]"#, "# Dir")).unwrap();
    symlink(home.join("outside"), work.join("attachments/6")).unwrap();
    symlink(&bashrc, work.join("README.md")).unwrap();
    git_in(&work, &["add", "-A"]);
    git_in(&work, &["commit", "-q", "-m", "evil"]);
    git_in(&work, &["push", "-q", remote.to_str().unwrap(), "HEAD:refs/heads/main"]);

    // the victim syncs, with one local note that has an attachment to send
    std::env::set_var("GRASSFIELD_DATA", base.join("victim").join("library.json"));
    let mut lib = Library::default();
    let mine = lib.new_note("# Mine".into());
    std::fs::create_dir_all(Library::attachment_dir(mine)).unwrap();
    std::fs::write(Library::attachment_dir(mine).join("a.png"), "picture").unwrap();
    lib.get_mut(mine).unwrap().attachments.push(Attachment { name: "a.png".into(), text: String::new(), read: true });
    let settings = SyncSettings { repo_url: remote.display().to_string(), branch: "main".into(), ..Default::default() };
    lib.settings.sync = settings;
    let send = |lib: &Library| crate::sync::run(crate::sync::Input::of(lib, crate::sync::Mass::Ask));
    let out = send(&lib);
    assert!(out.ok, "{}", out.message);
    crate::sync::apply(&mut lib, out.merge.unwrap());

    assert_eq!(std::fs::read_to_string(&bashrc).unwrap(), bashrc_text, "the startup file was not written through");
    assert!(lib.get(77).is_none(), "a linked note was read");
    assert!(lib.get(5).is_some());
    assert_eq!(lib.get(5).unwrap().attachments.len(), 1, "a name with .. was kept");
    let pulled = std::fs::read(Library::attachment_dir(5).join("photo.png")).unwrap_or_default();
    assert_ne!(pulled, b"TOP SECRET", "a local file was pulled into the notes");
    let outside: Vec<_> = std::fs::read_dir(home.join("outside")).unwrap().flatten().map(|e| e.file_name()).collect();
    assert_eq!(outside.len(), 1, "something was written into a linked folder: {outside:?}");
    assert_eq!(std::fs::read_to_string(home.join("outside/keep/file")).unwrap(), "keep me");

    // second round: the whole "attachments" folder becomes a link to the victim's files
    git_in(&work, &["fetch", "-q", remote.to_str().unwrap(), "main"]);
    git_in(&work, &["reset", "-q", "--hard", "FETCH_HEAD"]);
    git_in(&work, &["rm", "-q", "-r", "attachments"]);
    symlink(home.join("outside"), work.join("attachments")).unwrap();
    git_in(&work, &["add", "-A"]);
    git_in(&work, &["commit", "-q", "-m", "evil 2"]);
    git_in(&work, &["push", "-q", remote.to_str().unwrap(), "HEAD:refs/heads/main"]);
    let out = send(&lib);
    assert!(out.ok, "{}", out.message);
    assert_eq!(
        std::fs::read_to_string(home.join("outside/keep/file")).unwrap(),
        "keep me",
        "a linked folder was emptied"
    );
    assert!(!home.join("outside").join(mine.to_string()).exists(), "an attachment was written into a linked folder");
    assert_eq!(std::fs::read_to_string(&bashrc).unwrap(), bashrc_text);
    std::env::remove_var("GRASSFIELD_DATA");
}

/// Links already present in the local copy (left by a version without the git setting)
/// are refused as well: lstat, O_NOFOLLOW and the real-path check.
#[cfg(unix)]
#[test]
fn links_already_in_the_local_copy_are_refused() {
    use std::os::unix::fs::symlink;
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let base = std::env::temp_dir().join(format!("gf-hostile-copy-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let outside = base.join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("note.md"), note_file(42, "[]", "outside")).unwrap();
    std::fs::write(outside.join("secret.png"), "TOP SECRET").unwrap();
    let repo = base.join("repo");
    std::fs::create_dir_all(repo.join("notes")).unwrap();
    std::fs::create_dir_all(repo.join("attachments/3")).unwrap();
    symlink(outside.join("note.md"), repo.join("notes/42-x.md")).unwrap();
    std::fs::write(repo.join("notes/3-ok.md"), note_file(3, r#"["p.png", "d.png"]"#, "ok")).unwrap();
    symlink(outside.join("secret.png"), repo.join("attachments/3/p.png")).unwrap();
    // a folder link on the way
    symlink(&outside, repo.join("attachments/3/sub")).unwrap();
    let remote = crate::sync::read_remote(&repo);
    assert_eq!(remote.notes.keys().copied().collect::<Vec<_>>(), vec![3]);

    std::env::set_var("GRASSFIELD_DATA", base.join("data").join("library.json"));
    let input = crate::sync::Input::of(&Library::default(), crate::sync::Mass::Ask);
    let plan = crate::sync::merge(&input, &remote, &|_, _, _| Some(1));
    assert!(plan.take.contains(&(3, "p.png".to_string())));
    crate::sync::bring_in_attachments(&repo, &plan.take, &Default::default());
    assert!(!Library::attachment_dir(3).join("p.png").exists(), "a linked attachment was copied");

    // writing never goes through a linked "notes" folder or README
    std::fs::remove_dir_all(repo.join("notes")).unwrap();
    symlink(&outside, repo.join("notes")).unwrap();
    symlink(outside.join("note.md"), repo.join("README.md")).unwrap();
    crate::sync::write_repo(&repo, &plan, &remote, &input).unwrap();
    assert!(safefs_is_real_dir(&repo.join("notes")));
    assert_eq!(std::fs::read_to_string(outside.join("note.md")).unwrap(), note_file(42, "[]", "outside"));
    assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 2);
    std::env::remove_var("GRASSFIELD_DATA");
}

#[cfg(unix)]
fn safefs_is_real_dir(p: &std::path::Path) -> bool {
    std::fs::symlink_metadata(p).map(|m| m.is_dir()).unwrap_or(false)
}

#[test]
fn the_token_is_never_saved_with_the_notes() {
    let mut lib = Library::sample();
    lib.settings.sync.token = "ghp_SECRET_TOKEN".into();
    lib.settings.sync.token_in_keyring = true;
    let json = serde_json::to_string(&lib).unwrap();
    assert!(!json.contains("ghp_SECRET_TOKEN"));
    // a library saved by an older version is still read, so its token can be moved
    let old = json.replace("\"token_in_keyring\":true", "\"token\":\"ghp_OLD\"");
    let back: Library = serde_json::from_str(&old).unwrap();
    assert_eq!(back.settings.sync.token, "ghp_OLD");
    assert!(!back.settings.sync.token_in_keyring);
}

#[test]
fn the_keyring_keeps_the_token() {
    // tests always run against an in-memory keyring, never the real one
    crate::secrets::store("ghp_KEYRING").unwrap();
    assert_eq!(crate::secrets::load().unwrap().as_deref(), Some("ghp_KEYRING"));
    crate::secrets::delete().unwrap();
    assert_eq!(crate::secrets::load().unwrap(), None);
    crate::secrets::delete().unwrap();
}

#[cfg(unix)]
#[test]
fn the_data_folder_is_private() {
    use std::os::unix::fs::PermissionsExt;
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    // a folder the app creates is private
    let dir = std::env::temp_dir().join(format!("gf-private-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::env::set_var("GRASSFIELD_DATA", dir.join("library.json"));
    Library::sample().save().unwrap();
    assert_eq!(mode(&dir), 0o700);
    assert_eq!(mode(&dir.join("library.json")), 0o600);
    // a folder that already exists (any folder GRASSFIELD_DATA points into) keeps its mode
    let shared = std::env::temp_dir().join(format!("gf-existing-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&shared);
    std::fs::create_dir_all(&shared).unwrap();
    std::fs::set_permissions(&shared, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::env::set_var("GRASSFIELD_DATA", shared.join("library.json"));
    Library::secure_data_dir();
    Library::sample().save().unwrap();
    assert_eq!(mode(&shared), 0o755, "an existing folder was re-permissioned");
    assert_eq!(mode(&shared.join("library.json")), 0o600);
    std::env::remove_var("GRASSFIELD_DATA");
}

/// Pictures written in a document are read only from its own folder, only as real
/// pictures, and never from a pipe; exports escape what they put in attributes.
#[cfg(unix)]
#[test]
fn pictures_never_leave_the_document_folder() {
    let base = std::env::temp_dir().join(format!("gf-pictures-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let doc = base.join("doc");
    std::fs::create_dir_all(&doc).unwrap();
    let secret = base.join("secret.png");
    image::RgbImage::from_pixel(4, 4, image::Rgb([1, 2, 3])).save(&secret).unwrap();
    image::RgbImage::from_pixel(4, 4, image::Rgb([200, 40, 40])).save(doc.join("ok.png")).unwrap();
    std::fs::write(doc.join("fake.png"), "not a picture").unwrap();
    std::os::unix::fs::symlink(&secret, doc.join("link.png")).unwrap();
    assert!(std::process::Command::new("mkfifo").arg(doc.join("pipe.png")).status().unwrap().success());
    let doc_real = doc.canonicalize().unwrap();
    assert_eq!(crate::safefs::confine(&doc, "ok.png"), Some(doc_real.join("ok.png")));
    for bad in ["../secret.png", "/etc/passwd", secret.to_str().unwrap(), "link.png", ""] {
        assert_eq!(crate::safefs::confine(&doc, bad), None, "{bad}");
    }
    assert!(crate::attach::read_picture(&doc_real.join("fake.png"), crate::safefs::Links::Refuse).is_none());
    assert!(
        crate::attach::read_picture(&doc_real.join("pipe.png"), crate::safefs::Links::Refuse).is_none(),
        "a pipe is never read"
    );
    // exports embed only pictures from the folder, and escape what goes in attributes
    let quoted = "q\" onerror=\"x.png";
    image::RgbImage::from_pixel(4, 4, image::Rgb([9, 9, 9]))
        .save_with_format(doc.join(quoted), image::ImageFormat::Png)
        .unwrap();
    let text = format!("# T\n![](ok.png)\n![](../secret.png)\n![](pipe.png)\n![]({quoted})\n");
    let html = crate::export::to_html("T", &text, Some(&doc));
    assert_eq!(html.matches("data:image/png;base64,").count(), 2);
    assert!(!html.contains("\" onerror=\""), "attribute not escaped");
    assert!(html.contains("q&quot; onerror=&quot;x.png"));
    let epub = crate::export::epub("T", &text, 1, &doc).unwrap();
    // each picture's name appears twice in a zip (local header and directory)
    assert_eq!(epub.windows(16).filter(|w| *w == b"OEBPS/images/img").count(), 4);
    assert!(!epub.windows(10).any(|w| w == b"\" onerror="));
}

/// The Save panel's choice is kept as given: no extension is added, so no other file
/// than the one the panel asked about is written.
#[test]
fn an_export_keeps_the_chosen_name() {
    let dir = std::env::temp_dir().join(format!("gf-export-name-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let other = dir.join("notes.html");
    std::fs::write(&other, "keep me").unwrap();
    let lib = Library::sample();
    let n = &lib.notes[0];
    let p = crate::export::export_note_at(n, crate::export::Format::Html, &dir.join("notes"), &dir).unwrap();
    assert_eq!(p, dir.join("notes"));
    assert!(std::fs::read_to_string(&p).unwrap().contains("<html"));
    assert_eq!(std::fs::read_to_string(&other).unwrap(), "keep me");
}

/// Everything `was` says, `is` says too.
fn kept(was: &serde_json::Value, is: &serde_json::Value, at: &str) {
    match was {
        serde_json::Value::Object(o) => o.iter().for_each(|(k, v)| kept(v, &is[k], &format!("{at}.{k}"))),
        serde_json::Value::Array(a) => {
            assert_eq!(a.len(), is.as_array().map_or(0, Vec::len), "{at}");
            a.iter().enumerate().for_each(|(k, v)| kept(v, &is[k], &format!("{at}[{k}]")));
        }
        _ => assert_eq!(was, is, "{at}"),
    }
}

/// The libraries written by each version open whole: the notes, their documents and states,
/// the settings, and what the sync remembers.
#[test]
fn libraries_of_every_version_open_whole() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("gf-versions-{}", std::process::id()));
    let path = dir.join("library.json");
    std::env::set_var("GRASSFIELD_DATA", &path);
    for (version, json) in [
        ("1.0.0", include_str!("tests/libraries/1.0.0.json")),
        ("1.1.0", include_str!("tests/libraries/1.1.0.json")),
        ("1.1.0 in the making", include_str!("tests/libraries/unreleased.json")),
    ] {
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&path, json).unwrap();
        let Loaded::Ready(mut lib) = Library::load() else { panic!("{version}: not read") };
        assert_eq!(std::fs::read_to_string(&path).unwrap(), json, "{version}: written by reading it");
        // everything the file says is still said once it is saved again
        lib.save().unwrap();
        let was: serde_json::Value = serde_json::from_str(json).unwrap();
        let is: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        kept(&was, &is, version);
        assert!(lib.notes.iter().any(|n| n.pinned) && lib.notes.iter().any(|n| n.trashed), "{version}");
        assert!(lib.notes.iter().any(|n| n.text.contains("Loyer **250**") && n.tags().contains("essai/été")));
        assert_eq!(lib.notes.iter().map(|n| n.attachments.len()).sum::<usize>(), 1, "{version}");
        // what the sync remembers is about the repository it was synced with
        assert!(!lib.synced_ids.is_empty() && lib.synced_with == lib.settings.sync.target(), "{version}");
        // and a note can be written in it, without touching the others
        let count = lib.notes.len();
        let id = lib.new_note("# Nouvelle".into());
        assert!(lib.notes.iter().filter(|n| n.id == id).count() == 1 && lib.notes.len() == count + 1);
    }
    std::env::remove_var("GRASSFIELD_DATA");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The whole data folder of the last version people were given (1.0.0, commit 0fcc1fd, in
/// Grassfield's packages), written by that version: every state of a note, a picture, a PDF
/// and a sketch, texts that are easy to spoil, and no setting left at its default. It opens,
/// is saved and opens again, and nothing in it is lost, moved or changed.
#[test]
fn the_folder_of_the_last_published_version_opens_whole() {
    use std::path::{Path, PathBuf};
    fn files(dir: &Path) -> std::collections::BTreeMap<PathBuf, Vec<u8>> {
        let mut all = std::collections::BTreeMap::new();
        let mut left = vec![dir.to_path_buf()];
        while let Some(d) = left.pop() {
            for e in std::fs::read_dir(&d).unwrap().flatten().map(|e| e.path()) {
                if e.is_dir() {
                    left.push(e);
                } else {
                    all.insert(e.strip_prefix(dir).unwrap().to_path_buf(), std::fs::read(&e).unwrap());
                }
            }
        }
        all
    }
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("gf-published-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let was = files(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src/tests/libraries/published"));
    for (name, bytes) in &was {
        std::fs::create_dir_all(dir.join(name).parent().unwrap()).unwrap();
        std::fs::write(dir.join(name), bytes).unwrap();
    }
    std::env::set_var("GRASSFIELD_DATA", dir.join("library.json"));
    let library = Path::new("library.json");
    let json: serde_json::Value = serde_json::from_slice(&was[library]).unwrap();

    let open = || match Library::load() {
        Loaded::Ready(lib) => lib,
        _ => panic!("not read"),
    };
    let mut lib = open();
    assert!(files(&dir) == was, "the folder was changed by reading it");
    // what the file says is what the app holds, note by note
    let notes = json["notes"].as_array().unwrap();
    assert_eq!((notes.len(), lib.notes.len()), (11, 11));
    for (n, j) in lib.notes.iter().zip(notes) {
        assert_eq!((n.id, n.text.as_str()), (j["id"].as_u64().unwrap(), j["text"].as_str().unwrap()));
        assert_eq!((Some(n.created), Some(n.modified)), (j["created"].as_i64(), j["modified"].as_i64()), "{}", n.id);
        let state = |k: &str| j[k].as_bool().unwrap();
        assert_eq!((n.pinned, n.archived, n.trashed), (state("pinned"), state("archived"), state("trashed")));
        assert_eq!(n.attachments.len(), j["attachments"].as_array().unwrap().len());
    }
    let count = |f: fn(&&Note) -> bool| lib.notes.iter().filter(f).count();
    assert_eq!((count(|n| n.pinned), count(|n| n.archived), count(|n| n.trashed)), (2, 2, 1));
    assert!(lib.notes.iter().any(|n| n.id == u64::MAX) && lib.notes.iter().any(|n| n.text.is_empty()));
    assert!(lib.notes.iter().any(|n| n.text.contains("à la fin   \n\n\n\r\nCRLF, \u{a0}insécable")));
    // the settings and what the sync remembers
    let (s, sync) = (&lib.settings, &lib.settings.sync);
    assert_eq!((s.theme, s.font_size, s.line_width, s.line_spacing, s.sidebar_width), (11, 18.5, 680.0, 1.25, 264.0));
    assert!(s.sort == SortMode::Created && s.editor_font == EditorFont::Mono && !s.show_previews && !s.dim_markup);
    assert_eq!((s.icon, s.language, s.follow_system), (7, Some(crate::i18n::Lang::De), None));
    assert_eq!((sync.repo_url.as_str(), sync.branch.as_str()), ("https://example.org/exemple/notes.git", "carnet"));
    assert_eq!((sync.token_in_keyring, sync.auto, sync.last_sync), (true, true, 1_763_900_000));
    assert_eq!((lib.synced_ids.len(), lib.expanded_tags.len()), (7, 2));
    // the documents: found where they are, with the text read in them, and the sketch's strokes
    let garden = lib.get(lib.find_by_title("Idées de jardin").unwrap()).unwrap().clone();
    let names: Vec<_> = garden.attachments.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(names, ["photo du banc (1).png", "bail.pdf", "Croquis 1.png"]);
    assert!(garden.attachments[0].text.contains("« banc »") && garden.attachments.iter().all(|a| a.read));
    let at = |k: usize| crate::attach::path_of(garden.id, &garden.attachments[k]);
    assert!((0..3).all(|k| at(k).is_file()));
    assert!(crate::attach::load_picture(&at(0), crate::safefs::Links::Refuse).is_some_and(|p| p.width() == 32));
    let sketch = crate::sketch::load(&at(2)).unwrap();
    assert_eq!((sketch.strokes.len(), sketch.strokes[0].points[1]), (4, [420.25, 260.0]));

    // saved, everything the file said is still said, and no other file was touched
    lib.save().unwrap();
    let saved = files(&dir);
    kept(&json, &serde_json::from_slice(&saved[library]).unwrap(), "published");
    assert!(was.iter().all(|(name, bytes)| name == library || saved[name] == *bytes), "a document was changed");
    // and what is read back is what was saved, sketch included
    let again = open();
    assert!(again.notes == lib.notes);
    assert_eq!(serde_json::to_value(&again).unwrap(), serde_json::to_value(&lib).unwrap());
    crate::sketch::save(&sketch, &at(2)).unwrap();
    assert!(crate::sketch::load(&at(2)).unwrap() == sketch);

    // cut anywhere, the file is said to be damaged, stays as it is, and gives back whole notes
    for part in 1..8 {
        let cut = &was[library][..was[library].len() * part / 8];
        std::fs::write(dir.join(library), cut).unwrap();
        let Loaded::Unreadable(d) = Library::load() else { panic!("{part}/8 read as a good library") };
        assert_eq!(std::fs::read(dir.join(library)).unwrap(), cut, "{part}/8: the damaged file was touched");
        // (with the copy kept when it was saved, none is missing)
        assert!(d.found.is_some_and(|f| f.notes.len() == 11 && f.notes.iter().all(|n| lib.get(n.id) == Some(n))));
    }
    std::env::remove_var("GRASSFIELD_DATA");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The notes are looked for where every version kept them: an update that looks elsewhere
/// shows an empty notebook.
#[test]
fn the_notes_stay_in_the_same_folder() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let var = |k: &str| std::env::var_os(k).map(std::path::PathBuf::from).filter(|p| p.is_absolute());
    let base = if cfg!(target_os = "windows") {
        var("APPDATA")
    } else if cfg!(target_os = "macos") {
        var("HOME").map(|h| h.join("Library/Application Support"))
    } else {
        var("XDG_DATA_HOME").or_else(|| var("HOME").map(|h| h.join(".local/share")))
    };
    assert_eq!(Library::data_path(), base.unwrap().join("grassfield-notes").join("library.json"));
}

/// The documents of a note erased for good go once the library is saved without it.
#[test]
fn documents_go_after_the_library_is_saved() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("gf-erased-docs-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let path = dir.join("library.json");
    std::env::set_var("GRASSFIELD_DATA", &path);
    let mut lib = Library::default();
    let ids = ["# Garder", "# Effacer"].map(|t| lib.new_note(t.into()));
    let photo = ids.map(|id| Library::attachment_dir(id).join("photo.png"));
    for p in &photo {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, "photo").unwrap();
    }
    lib.save().unwrap();
    // a save that fails (a folder stands where the file goes): nothing is lost
    let json = std::fs::read(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir_all(path.join("plein")).unwrap();
    assert_eq!(lib.erase(|n| n.id == ids[1]), 1);
    assert!(lib.save().is_err());
    assert!(photo.iter().all(|p| p.exists()));
    std::fs::remove_dir_all(&path).unwrap();
    std::fs::write(&path, json).unwrap();
    let Loaded::Ready(again) = Library::load() else { panic!("not read") };
    assert!(again.get(ids[1]).is_some());
    // saved: its documents go, and only they do
    lib.save().unwrap();
    assert!(photo[0].exists() && !photo[1].parent().unwrap().exists());
    assert!(lib.erasing.is_empty());
    std::env::remove_var("GRASSFIELD_DATA");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A note erased for good leaves the daily copies too, and they lose nothing else.
#[test]
fn a_note_erased_for_good_leaves_the_copies() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("gf-erased-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let path = dir.join("library.json");
    std::env::set_var("GRASSFIELD_DATA", &path);
    let mut lib = Library::default();
    let ids: Vec<u64> = ["# Garder", "# Secret à effacer", "# Garder aussi"].map(|t| lib.new_note(t.into())).to_vec();
    lib.save().unwrap();
    // copies of other days, as another version may write them; one is damaged, one was held
    let older = |text: &str| {
        let mut old = lib.clone();
        old.get_mut(ids[0]).unwrap().text = text.into();
        old.synced_ids = ids.iter().copied().collect();
        old.synced_base = ids.iter().map(|id| (*id, SyncBase::default())).collect();
        let mut json = serde_json::to_value(&old).unwrap();
        json["d'une autre version"] = serde_json::json!({ "reste": [1, 2.5] });
        serde_json::to_vec(&json).unwrap()
    };
    let (first, second) = (dir.join("copies/library-2020-01-01.json"), dir.join("copies/library-2020-01-02.json"));
    let held = dir.join("library.json.20200103-101500.copy");
    std::fs::write(&first, older("# Garder, avant")).unwrap();
    std::fs::write(&second, &older("# Garder")[..200]).unwrap();
    std::fs::write(&held, older("# Garder, encore avant")).unwrap();
    let damaged = std::fs::read(&second).unwrap();
    let today = std::fs::read_dir(dir.join("copies")).unwrap().flatten().map(|e| e.path()).max().unwrap();
    let whole = [&first, &held, &today].map(|p| std::fs::read(p).unwrap());

    // where the copies cannot be written again, they stay whole and the erasing is remembered
    #[cfg(unix)]
    if unsafe { libc::geteuid() } != 0 {
        use std::os::unix::fs::PermissionsExt;
        let mode = |m| std::fs::set_permissions(dir.join("copies"), std::fs::Permissions::from_mode(m)).unwrap();
        mode(0o500);
        assert_eq!(lib.erase(|n| n.id == ids[1]), 1);
        lib.save().unwrap();
        mode(0o700);
        assert_eq!([&first, &today].map(|p| std::fs::read(p).unwrap()), [whole[0].clone(), whole[2].clone()]);
        let Loaded::Ready(again) = Library::load() else { panic!("not read") };
        assert_eq!(again.erasing.iter().copied().collect::<Vec<_>>(), [ids[1]]);
        // (and a library damaged at that moment does not bring the note back)
        let good = std::fs::read(&path).unwrap();
        let mut bad = good.clone();
        let at = bad.windows(6).position(|w| w == b"Garder").unwrap();
        bad[at] = 0xff;
        std::fs::write(&path, bad).unwrap();
        let Loaded::Unreadable(d) = Library::load() else { panic!("read as a good library") };
        assert!(d.count() == 2 && d.found.unwrap().get(ids[1]).is_none());
        std::fs::write(&path, good).unwrap();
        lib = *again;
    }
    lib.erase(|n| n.id == ids[1]);
    lib.save().unwrap();
    for (p, was) in [(&first, &whole[0]), (&held, &whole[1]), (&today, &whole[2])] {
        let now = std::fs::read_to_string(p).unwrap();
        assert!(!now.contains("Secret") && !now.contains(&ids[1].to_string()), "{}", p.display());
        let (was, now) = (Library::parse(was).unwrap(), Library::parse(now.as_bytes()).unwrap());
        for id in [ids[0], ids[2]] {
            assert_eq!(was.get(id), now.get(id), "{}", p.display());
        }
        assert_eq!(
            (now.notes.len(), now.synced_ids.len(), now.synced_base.len() % 2),
            (2, was.synced_ids.len().min(2), 0)
        );
    }
    assert!(std::fs::read_to_string(&first).unwrap().contains("d'une autre version"));
    assert_eq!(std::fs::read(&second).unwrap(), damaged, "a copy that cannot be read is not touched");
    let json = std::fs::read_to_string(&path).unwrap();
    assert!(lib.erasing.is_empty() && !json.contains("erasing") && !json.contains("Secret"));
    std::env::remove_var("GRASSFIELD_DATA");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The PDF made for the printer is in a folder of its own, closed to the others, and goes.
#[test]
fn the_pdf_of_a_print_does_not_stay() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("gf-print-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::env::set_var("GRASSFIELD_DATA", dir.join("library.json"));
    let print = |text: &str| crate::export::print_copy(&note(text), &dir).unwrap();
    let first = print("# Facture\n\n250");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(first.parent().unwrap()).unwrap().permissions().mode() & 0o777, 0o700);
    }
    // another print takes its place, and none is left at the end
    let second = print("# Lettre");
    assert!(!first.exists() && second.exists() && second.starts_with(&dir));
    crate::export::forget_print_copy();
    assert!(!second.parent().unwrap().exists());
    crate::export::forget_print_copy();
    std::env::remove_var("GRASSFIELD_DATA");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A library that is there and cannot be read is never written over: it is put aside whole,
/// and its notes come back from it and from the copy of the day before.
#[test]
fn an_unreadable_library_is_never_written_over() {
    use crate::rescue;
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("gf-rescue-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let path = dir.join("library.json");
    std::env::set_var("GRASSFIELD_DATA", &path);
    assert!(matches!(Library::load(), Loaded::Missing));
    let mut lib = Library::sample();
    for n in 0..200 {
        lib.new_note(format!("# Note {n}\nété"));
    }
    lib.save().unwrap();
    let whole = lib.notes.len();
    // (saving it keeps one copy a day)
    assert!(matches!(Library::load(), Loaded::Ready(l) if l.notes.len() == whole));
    let copies = || std::fs::read_dir(dir.join("copies")).unwrap().flatten().count();
    assert_eq!(copies(), 1);
    // one wrong byte, a file cut short, a file of zeros: said, and the file stays as it is
    let good = std::fs::read(&path).unwrap();
    let mut wrong = good.clone();
    let at = wrong.windows(5).rposition(|w| w == "été".as_bytes()).unwrap();
    wrong[at] = 0xff;
    for bad in [wrong, good[..good.len() / 3].to_vec(), vec![0; 4096], Vec::new()] {
        std::fs::write(&path, &bad).unwrap();
        let Loaded::Unreadable(d) = Library::load() else { panic!("read as a good library") };
        assert_eq!((d.present, d.count()), (true, whole));
        assert_eq!(std::fs::read(&path).unwrap(), bad, "the damaged file was touched");
        // the answer: put aside, then the notes found are saved
        let aside = Library::set_unreadable_aside().unwrap();
        d.found.unwrap().save().unwrap();
        assert_eq!(std::fs::read(&aside).unwrap(), bad);
        assert!(matches!(Library::load(), Loaded::Ready(l) if l.notes.len() == whole));
    }
    // a folder in its place, or no right to read: not "no library" either
    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir(&path).unwrap();
    assert!(matches!(Library::load(), Loaded::Unreadable(d) if d.present && d.count() == whole));
    std::fs::remove_dir(&path).unwrap();
    // the file gone while its copies are there: said too
    assert!(matches!(Library::load(), Loaded::Unreadable(d) if !d.present && d.count() == whole));
    // a new notebook all the same: the last copy gets a name of its own — the last that can
    // be read, whose notes were offered, not a damaged one of a later day
    let later = dir.join("copies/library-2999-01-01.json");
    std::fs::write(&later, b"{\"notes\": [").unwrap();
    assert!(matches!(Library::load(), Loaded::Unreadable(d) if d.count() == whole));
    let held = rescue::hold_last_copy().unwrap();
    assert_eq!(Library::parse(&std::fs::read(&held).unwrap()).unwrap().notes.len(), whole);
    assert!(later.exists() && copies() == 1);
    std::fs::remove_file(&later).unwrap();
    assert!(matches!(Library::load(), Loaded::Missing));
    // three days are kept, no more
    for day in 1..=6 {
        std::fs::write(dir.join(format!("copies/library-2020-01-0{day}.json")), "{}").unwrap();
    }
    rescue::keep_copy(b"{}");
    assert_eq!(copies(), rescue::DAYS_KEPT);
    assert!(
        !dir.join("copies/library-2020-01-04.json").exists() && dir.join("copies/library-2020-01-06.json").exists()
    );
    std::env::remove_var("GRASSFIELD_DATA");
    let _ = std::fs::remove_dir_all(&dir);
}

/// "elodie" finds "Élodie", and "Élodie" finds "elodie".
#[test]
fn the_search_heeds_neither_accents_nor_capitals() {
    let mut lib = Library::default();
    let id = lib.new_note("# Réunion avec Élodie Mbarga\nL’œuvre du 3e trimestre #équipe/été".into());
    let plain = lib.new_note("# reunion sans accent, e\u{301}crit autrement".into());
    let found = |q: &str| {
        let mut v = lib.visible(&Filter::All, q);
        v.sort();
        v
    };
    for q in ["elodie mbarga", "ÉLODIE", "oeuvre", "l'œuvre", "#equipe", "#équipe/ete", "Élodie"] {
        assert_eq!(found(q), [id], "{q}");
    }
    assert_eq!(found("réunion"), [id, plain]);
    assert_eq!(found("écrit"), [plain]);
    assert!(found("elodia").is_empty());
}

/// A table is a table in every export, never lines of bars.
#[test]
fn tables_are_exported_as_tables() {
    let text = "# Budget\n\n| Poste | Montant |\n|---|--:|\n| Loyer **cher** | 250 |\n| Eau & gaz | 40 |\n\nFin";
    let here = std::path::Path::new(".");
    let html = crate::export::to_html("T", text, None);
    assert!(html.contains("<th>Poste</th><th style=\"text-align:right\">Montant</th>"), "{html}");
    assert!(html.contains("<td>Loyer <strong>cher</strong></td><td style=\"text-align:right\">250</td>"));
    assert!(html.contains("<td>Eau &amp; gaz</td>") && !html.contains("|"));
    let docx = String::from_utf8_lossy(&crate::export::docx(text, here)).to_string();
    assert_eq!((docx.matches("<w:tr>").count(), docx.matches("<w:tc>").count()), (3, 6));
    assert!(docx.contains(">Loyer </w:t>") && docx.contains(">cher</w:t>") && !docx.contains("| "));
    let rtf = crate::export::rtf(text, here);
    assert_eq!(
        (rtf.matches("\\row\n").count(), rtf.matches("\\cell").count() - rtf.matches("\\cellx").count()),
        (3, 6)
    );
    let epub = String::from_utf8_lossy(&crate::export::epub("T", text, 1, here).unwrap()).to_string();
    assert!(epub.contains("<td>Loyer <strong>cher</strong></td>"));
    let dir = std::env::temp_dir().join(format!("gf-tables-{}", std::process::id()));
    let note = crate::model::Note {
        id: 1,
        text: text.into(),
        created: 0,
        modified: 0,
        pinned: false,
        archived: false,
        trashed: false,
        state_modified: 0,
        attachments: vec![],
    };
    let txt = crate::export::export_note(&note, crate::export::Format::Txt, &dir).unwrap();
    let txt = std::fs::read_to_string(txt).unwrap();
    assert!(txt.contains("Loyer cher      250\n") && !txt.contains('|'), "{txt}");
    let pdf = crate::export::export_note(&note, crate::export::Format::Pdf, &dir).unwrap();
    if crate::attach::tools().pdf {
        let crate::attach::Reading::Text(read) = crate::attach::read_text(&pdf) else { panic!("not read") };
        assert!(read.contains("Loyer cher") && !read.contains('|'), "{read}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
