//! Lays a note out on pages and draws it as a PDF (embedded fonts) or as JPG images.

use super::{blocks, web_link, Block};
use crate::fonts::{
    doc_faces, Face, BOLD_FACE as BOLD, BOLD_ITALIC_FACE as BOLD_ITALIC, ITALIC_FACE as ITALIC, MONO_FACE as MONO,
    REGULAR_FACE as REGULAR,
};
use crate::markdown::Span;
use crate::table::{Align, Table};
use ab_glyph::{Font, OutlineCurve, PxScale, ScaleFont};
use std::collections::{BTreeMap, HashMap};
use std::io::Write;
use std::path::Path;

/// Letters that follow each other in the same font and style.
struct Run {
    x: f32,
    /// baseline, measured from the top of the page
    y: f32,
    size: f32,
    face: usize,
    text: String,
    width: f32,
    color: [u8; 3],
    strike: bool,
    underline: bool,
}

enum Deco {
    Box { x: f32, y: f32, size: f32, done: bool },
    Line { x1: f32, x2: f32, y: f32 },
    Fill { x: f32, y: f32, w: f32, h: f32, color: [u8; 3] },
    Image { x: f32, y: f32, w: f32, h: f32, idx: usize },
}

/// A web address and where it is on the page (x, y, width, height).
struct Link {
    area: [f32; 4],
    url: String,
}

#[derive(Default)]
struct Page {
    decos: Vec<Deco>,
    runs: Vec<Run>,
    links: Vec<Link>,
}

/// The fonts of the document, and which one draws each letter.
struct Fonts {
    faces: &'static [Face],
    chosen: HashMap<(char, usize), usize>,
}

impl Fonts {
    fn load() -> std::io::Result<Fonts> {
        let faces = doc_faces();
        if faces.len() <= MONO {
            return Err(std::io::Error::other(crate::i18n::tr("police introuvable pour l’export")));
        }
        Ok(Fonts { faces, chosen: HashMap::new() })
    }

    /// The first font that has this letter: the wanted one, then all the others.
    fn face_for(&mut self, c: char, wanted: usize) -> usize {
        let faces = self.faces;
        *self.chosen.entry((c, wanted)).or_insert_with(|| {
            let has = |i: &usize| faces[*i].font.glyph_id(c).0 != 0;
            // letters in the regular font rather than in an unrelated bold one
            [wanted, REGULAR].into_iter().chain(0..faces.len()).find(has).unwrap_or(wanted)
        })
    }

    /// Width of a letter when the font's em square is `size` units (how PDF sizes text).
    fn advance(&self, c: char, face: usize, size: f32) -> f32 {
        let f = &self.faces[face].font;
        f.h_advance_unscaled(f.glyph_id(c)) * size / f.units_per_em().unwrap_or(1000.0)
    }
}

/// Marks that only change how the letter before them looks: nothing to draw.
fn invisible(c: char) -> bool {
    matches!(c as u32, 0x200B..=0x200F | 0x2028..=0x202E | 0x2060..=0x2064 | 0xFE00..=0xFE0F | 0xFEFF | 0x1F3FB..=0x1F3FF | 0xE0000..=0xE01EF)
        || c.is_control()
}

/// Chinese, Japanese and Korean lines may be cut after any character.
fn cut_anywhere(c: char) -> bool {
    matches!(c as u32, 0x2E80..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF | 0xFF00..=0xFF60 | 0x20000..=0x3FFFF)
}

#[derive(Clone, Copy)]
struct Letter {
    c: char,
    face: usize,
    width: f32,
    /// which span it comes from
    span: usize,
}

fn letters(list: &[Span], bold: bool, italic: bool, size: f32, fonts: &mut Fonts) -> Vec<Letter> {
    let mut out = Vec::new();
    for (span, s) in list.iter().enumerate() {
        let wanted = match (s.code, s.bold || bold, s.italic || italic) {
            (true, ..) => MONO,
            (_, true, true) => BOLD_ITALIC,
            (_, true, _) => BOLD,
            (_, _, true) => ITALIC,
            _ => REGULAR,
        };
        for c in s.text.chars().filter(|c| !invisible(*c) || *c == '\t') {
            for _ in 0..if c == '\t' { 4 } else { 1 } {
                let c = if c == '\t' || c == '\u{A0}' { ' ' } else { c };
                let face = fonts.face_for(c, wanted);
                out.push(Letter { c, face, width: fonts.advance(c, face, size), span });
            }
        }
    }
    out
}

/// Cut letters in lines no wider than `room`: at spaces, or inside a word that is wider than
/// a whole line. `verbatim` keeps the spaces around the cuts (code).
fn wrap(l: &[Letter], room: f32, verbatim: bool) -> Vec<std::ops::Range<usize>> {
    let mut lines = Vec::new();
    let mut start = 0;
    while start < l.len() {
        let mut width = 0.0;
        let mut end = start;
        // where the next line would start if this one is cut at the last place that suits
        let mut cut = None;
        while end < l.len() && (end == start || width + l[end].width <= room || (l[end].c == ' ' && !verbatim)) {
            width += l[end].width;
            end += 1;
            if l[end - 1].c == ' ' || cut_anywhere(l[end - 1].c) {
                cut = Some(end);
            }
        }
        let next = if end == l.len() { end } else { cut.unwrap_or(end) };
        let mut stop = next;
        if !verbatim {
            while stop > start && l[stop - 1].c == ' ' {
                stop -= 1;
            }
        }
        lines.push(start..stop);
        start = next;
    }
    if lines.is_empty() {
        lines.push(0..0);
    }
    lines
}

/// Page geometry in the output's own units (points for PDF, pixels for JPG).
struct Geometry {
    width: f32,
    height: f32,
    margin: f32,
    base: f32,
    /// output units per image pixel
    px: f32,
    /// most pixels kept per output unit
    density: f32,
    max_picture: f32,
}

const BLACK: [u8; 3] = [0x22, 0x26, 0x22];
const GRAY: [u8; 3] = [0x77, 0x7c, 0x75];
const GREEN: [u8; 3] = [0x3b, 0x7f, 0x41];
const LINK: [u8; 3] = [0x2f, 0x6e, 0x35];
const PAPER: [u8; 3] = [0xf0, 0xf2, 0xec];
const MARK: [u8; 3] = [0xf4, 0xeb, 0xa5];

/// The widths of a table's columns: each as wide as its longest cell when all of them fit
/// in `room`; else the widest ones give way, none under what an even share gives.
fn column_widths(natural: &[f32], room: f32) -> Vec<f32> {
    let mut widths = natural.to_vec();
    let mut open: Vec<usize> = (0..widths.len()).collect();
    let mut left = room;
    while !open.is_empty() && open.iter().map(|k| natural[*k]).sum::<f32>() > left {
        let share = left / open.len() as f32;
        let (small, large): (Vec<usize>, Vec<usize>) = open.iter().partition(|k| natural[**k] <= share);
        if small.is_empty() {
            large.iter().for_each(|k| widths[*k] = share);
            break;
        }
        left -= small.iter().map(|k| natural[*k]).sum::<f32>();
        open = large;
    }
    widths
}

/// Draw a table from the height `y` down, on new pages when it needs them. Gives the height
/// where it ends.
fn table(t: &Table, g: &Geometry, fonts: &mut Fonts, pages: &mut Vec<Page>, mut y: f32) -> f32 {
    let (size, pad) = (g.base * 0.95, g.base * 0.45);
    let line_h = size * 1.4;
    let cells: Vec<Vec<(Vec<Span>, Vec<Letter>)>> = t
        .rows
        .iter()
        .enumerate()
        .map(|(n, row)| {
            let one = |c: &String| {
                let words = Table::spans(c);
                let l = letters(&words, n == 0, false, size, fonts);
                (words, l)
            };
            row.iter().map(one).collect()
        })
        .collect();
    let long = |l: &[Letter]| l.iter().map(|l| l.width).sum::<f32>();
    let natural: Vec<f32> =
        (0..t.align.len()).map(|k| cells.iter().map(|r| long(&r[k].1)).fold(0.0, f32::max) + 2.0 * pad + 0.5).collect();
    let widths = column_widths(&natural, g.width - 2.0 * g.margin);
    let right = g.margin + widths.iter().sum::<f32>();
    for row in &cells {
        let lines: Vec<_> = row.iter().zip(&widths).map(|((_, l), w)| wrap(l, w - 2.0 * pad, false)).collect();
        let h = lines.iter().map(Vec::len).max().unwrap_or(1) as f32 * line_h + pad;
        if y + h > g.height - g.margin && y > g.margin {
            pages.push(Page::default());
            y = g.margin;
        }
        let Some(page) = pages.last_mut() else { return y };
        let mut x = g.margin;
        for ((((words, l), lines), w), align) in row.iter().zip(&lines).zip(&widths).zip(&t.align) {
            for (i, line) in lines.iter().enumerate() {
                let l = &l[line.clone()];
                let free = (w - 2.0 * pad - long(l)).max(0.0);
                let shift = match align {
                    Align::Left => 0.0,
                    Align::Center => free / 2.0,
                    Align::Right => free,
                };
                put(page, l, words, x + pad + shift, y + pad * 0.5 + i as f32 * line_h, size, BLACK, false);
            }
            x += w;
        }
        y += h;
        page.decos.push(Deco::Line { x1: g.margin, x2: right, y });
    }
    y
}

/// `keep` receives the pictures one by one, already reduced to the size they are shown at.
fn layout(text: &str, g: &Geometry, fonts: &mut Fonts, dir: &Path, keep: &mut dyn FnMut(image::RgbImage)) -> Vec<Page> {
    let mut pages = vec![Page::default()];
    let mut y = g.margin;
    let usable = g.width - 2.0 * g.margin;
    let bottom = g.height - g.margin;
    let mut pictures = 0;

    for b in blocks(text) {
        if let Block::Image(name) = &b {
            // only pictures inside the note's own folder
            let picture = crate::safefs::confine(dir, name)
                .and_then(|p| crate::attach::load_picture(&p, crate::safefs::Links::Refuse));
            if let Some(img) = picture {
                let (iw, ih) = (img.width() as f32, img.height() as f32);
                let mut w = (iw * g.px).min(usable);
                let mut h = w * ih / iw;
                if h > g.max_picture {
                    h = g.max_picture;
                    w = h * iw / ih;
                }
                let mut img = crate::attach::on_white(&img);
                let (pw, ph) = ((w * g.density).max(1.0) as u32, (h * g.density).max(1.0) as u32);
                if pw < img.width() || ph < img.height() {
                    img = image::imageops::resize(&img, pw, ph, image::imageops::FilterType::Triangle);
                }
                keep(img);
                y += g.base * 0.4;
                if y + h > bottom {
                    pages.push(Page::default());
                    y = g.margin;
                }
                pages.last_mut().unwrap().decos.push(Deco::Image { x: g.margin, y, w, h, idx: pictures });
                pictures += 1;
                y += h + g.base * 0.6;
                continue;
            }
        }
        if let Block::Table(t) = &b {
            y = table(t, g, fonts, &mut pages, y + g.base * 0.3) + g.base * 0.7;
            continue;
        }
        let step = g.base * 1.7;
        let (size, indent, color, before, after) = match &b {
            Block::Heading(l, _) => {
                let k = match l {
                    1 => 1.8,
                    2 => 1.45,
                    3 => 1.2,
                    _ => 1.05,
                };
                (g.base * k, 0.0, BLACK, g.base * 0.9, g.base * 0.35)
            }
            Block::Bullet(d, _) | Block::Number(d, ..) | Block::Todo(d, false, _) => {
                (g.base, step * (*d).min(8) as f32 + step, BLACK, 0.0, g.base * 0.15)
            }
            Block::Todo(d, true, _) => (g.base, step * (*d).min(8) as f32 + step, GRAY, 0.0, g.base * 0.15),
            Block::Quote(_) => (g.base, g.base * 1.3, GRAY, g.base * 0.2, g.base * 0.3),
            Block::Code(_) => (g.base * 0.9, g.base * 0.8, [0x44, 0x44, 0x44], 0.0, 0.0),
            Block::Rule => (g.base, 0.0, GRAY, g.base * 0.5, g.base * 0.5),
            Block::Blank => (g.base, 0.0, BLACK, 0.0, 0.0),
            Block::Para(_) | Block::Table(_) => (g.base, 0.0, BLACK, 0.0, g.base * 0.35),
            Block::Image(_) => (g.base, 0.0, GRAY, 0.0, g.base * 0.35),
        };
        let line_h = size * 1.45;
        // the text of an item with a long number starts further to the right
        let number = match &b {
            Block::Number(_, n, _) => vec![Span { text: format!("{n}."), ..Default::default() }],
            _ => Vec::new(),
        };
        let number_l = letters(&number, false, false, size, fonts);
        let number_w: f32 = number_l.iter().map(|l| l.width).sum();
        let mark_x = g.margin + indent - step;
        let indent = indent.max(indent - step + number_w + g.base * 0.4);
        y += before;
        match &b {
            Block::Blank => {
                y += line_h * 0.5;
                continue;
            }
            Block::Rule => {
                if y + g.base > bottom {
                    pages.push(Page::default());
                    y = g.margin;
                }
                pages.last_mut().unwrap().decos.push(Deco::Line {
                    x1: g.margin,
                    x2: g.width - g.margin,
                    y: y + g.base * 0.5,
                });
                y += g.base + after;
                continue;
            }
            _ => {}
        }
        let alone;
        let list: &[Span] = match &b {
            Block::Heading(_, t) | Block::Para(t) | Block::Bullet(_, t) | Block::Quote(t) => t,
            Block::Number(_, _, t) | Block::Todo(_, _, t) => t,
            Block::Code(t) => {
                alone = [Span { text: t.clone(), code: true, ..Default::default() }];
                &alone
            }
            Block::Image(n) => {
                alone = [Span { text: super::image_placeholder(n), italic: true, ..Default::default() }];
                &alone
            }
            Block::Rule | Block::Blank | Block::Table(_) => &[],
        };
        let (is_code, is_heading) = (matches!(b, Block::Code(_)), matches!(b, Block::Heading(..)));
        let all = letters(list, is_heading, matches!(b, Block::Quote(_)), size, fonts);
        for (i, line) in wrap(&all, usable - indent, is_code).into_iter().enumerate() {
            // every line may start a new page; a title never stays alone at the bottom of one
            let need = if is_heading && i == 0 { line_h + g.base * 2.5 } else { line_h };
            if y + need > bottom && y > g.margin {
                pages.push(Page::default());
                y = g.margin;
            }
            let page = pages.last_mut().unwrap();
            let baseline = y + size * 1.1;
            match &b {
                Block::Bullet(..) if i == 0 => {
                    let mark = [Span { text: "•".into(), ..Default::default() }];
                    let l = letters(&mark, false, false, size, fonts);
                    put(page, &l, &mark, mark_x + g.base * 0.5, y, size, GREEN, false);
                }
                Block::Number(..) if i == 0 => put(page, &number_l, &number, mark_x, y, size, GREEN, false),
                Block::Todo(_, done, _) if i == 0 => {
                    page.decos.push(Deco::Box {
                        x: mark_x + g.base * 0.15,
                        y: baseline - size * 0.8,
                        size: size * 0.85,
                        done: *done,
                    });
                }
                Block::Quote(_) => {
                    let (x, w) = (g.margin + g.base * 0.3, g.base * 0.22);
                    page.decos.push(Deco::Fill { x, y, w, h: line_h, color: GREEN });
                }
                Block::Code(_) => {
                    page.decos.push(Deco::Fill { x: g.margin, y, w: usable, h: line_h, color: PAPER });
                }
                _ => {}
            }
            let struck = matches!(b, Block::Todo(_, true, _));
            put(page, &all[line], list, g.margin + indent, y, size, color, struck);
            y += line_h;
        }
        y += after;
    }
    pages
}

/// Place a line of letters on the page, its top at `y`.
#[allow(clippy::too_many_arguments)]
fn put(page: &mut Page, l: &[Letter], list: &[Span], mut x: f32, y: f32, size: f32, color: [u8; 3], struck: bool) {
    for part in l.chunk_by(|a, b| a.face == b.face && a.span == b.span) {
        let s = &list[part[0].span];
        let width: f32 = part.iter().map(|l| l.width).sum();
        let url = web_link(s);
        // code lines have their own background
        let back = if s.mark { Some(MARK) } else { (s.code && list.len() > 1).then_some(PAPER) };
        if let Some(color) = back {
            page.decos.push(Deco::Fill { x, y: y + size * 0.1, w: width, h: size * 1.3, color });
        }
        page.runs.push(Run {
            x,
            y: y + size * 1.1,
            size,
            face: part[0].face,
            text: part.iter().map(|l| l.c).collect(),
            width,
            color: if url.is_some() { LINK } else { color },
            strike: struck || s.strike,
            underline: url.is_some(),
        });
        if let Some(url) = url {
            page.links.push(Link { area: [x, y, width, size * 1.45], url: super::ascii_url(url) });
        }
        x += width;
    }
}

fn deflate(data: &[u8]) -> Vec<u8> {
    let mut e = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    let _ = e.write_all(data);
    e.finish().unwrap_or_default()
}

fn stream(dict: &str, data: &[u8]) -> Vec<u8> {
    let mut o = format!("<< {dict} /Length {} >>\nstream\n", data.len()).into_bytes();
    o.extend_from_slice(data);
    o.extend_from_slice(b"\nendstream");
    o
}

fn utf16_hex(s: &str) -> String {
    s.encode_utf16().map(|v| format!("{v:04X}")).collect()
}

/// The shape of a letter as PDF drawing commands, for fonts that cannot be embedded (font
/// collections, emoji and symbol fonts of which one letter is used).
fn shape(font: &impl Font, c: char, size: f32, x: f32, y: f32) -> String {
    let Some(outline) = font.outline(font.glyph_id(c)) else { return String::new() };
    let k = size / font.units_per_em().unwrap_or(1000.0);
    let p = |p: ab_glyph::Point| (x + p.x * k, y + p.y * k);
    let mut out = String::new();
    let mut at = None;
    for curve in outline.curves {
        let (start, end) = match &curve {
            OutlineCurve::Line(a, b) => (*a, *b),
            OutlineCurve::Quad(a, _, b) => (*a, *b),
            OutlineCurve::Cubic(a, _, _, b) => (*a, *b),
        };
        let (s, e) = (p(start), p(end));
        if at != Some(start) {
            out.push_str(&format!("{:.2} {:.2} m ", s.0, s.1));
        }
        at = Some(end);
        match curve {
            OutlineCurve::Line(..) => out.push_str(&format!("{:.2} {:.2} l\n", e.0, e.1)),
            OutlineCurve::Quad(_, c, _) => {
                let c = p(c);
                let third = |a: f32, c: f32| a + (c - a) * 2.0 / 3.0;
                out.push_str(&format!(
                    "{:.2} {:.2} {:.2} {:.2} {:.2} {:.2} c\n",
                    third(s.0, c.0),
                    third(s.1, c.1),
                    third(e.0, c.0),
                    third(e.1, c.1),
                    e.0,
                    e.1
                ));
            }
            OutlineCurve::Cubic(_, c, d, _) => {
                let (c, d) = (p(c), p(d));
                out.push_str(&format!("{:.2} {:.2} {:.2} {:.2} {:.2} {:.2} c\n", c.0, c.1, d.0, d.1, e.0, e.1));
            }
        }
    }
    out.push_str("f\n");
    out
}

/// A4 PDF with the note's fonts embedded (so accents and symbols print correctly).
pub fn pdf(title: &str, text: &str, dir: &Path) -> std::io::Result<Vec<u8>> {
    let mut fonts = Fonts::load()?;
    const H: f32 = 842.0;
    let g = Geometry {
        width: 595.0,
        height: H,
        margin: 56.0,
        base: 11.0,
        px: 0.5,
        density: 300.0 / 72.0,
        max_picture: (H - 112.0) * 0.6,
    };
    // pictures are kept as JPEG files: that is how the PDF holds them
    let mut images: Vec<(u32, u32, Vec<u8>)> = Vec::new();
    let pages = layout(text, &g, &mut fonts, dir, &mut |img| {
        let mut jpg = Vec::new();
        let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpg, 88);
        let _ = img.write_with_encoder(enc);
        images.push((img.width(), img.height(), jpg));
    });
    // glyphs used per font: gid -> (char, width/1000)
    let mut used: BTreeMap<usize, BTreeMap<u16, (char, i64)>> = BTreeMap::new();
    let rgb = |c: [u8; 3]| {
        let [r, g, b] = c.map(|v| v as f32 / 255.0);
        format!("{r:.3} {g:.3} {b:.3}")
    };
    let mut contents = Vec::new();
    for page in &pages {
        let mut c = String::new();
        for d in &page.decos {
            match d {
                Deco::Line { x1, x2, y } => {
                    let y = H - y;
                    c.push_str(&format!("0.8 0.8 0.8 RG 0.8 w {x1:.2} {y:.2} m {x2:.2} {y:.2} l S\n"));
                }
                Deco::Fill { x, y, w, h, color } => {
                    c.push_str(&format!("{} rg {x:.2} {:.2} {w:.2} {h:.2} re f\n", rgb(*color), H - y - h))
                }
                Deco::Image { x, y, w, h, idx } => {
                    c.push_str(&format!("q {w:.2} 0 0 {h:.2} {x:.2} {:.2} cm /Im{idx} Do Q\n", H - y - h))
                }
                Deco::Box { x, y, size, done } => {
                    let by = H - y - size;
                    if *done {
                        c.push_str(&format!("0.3 0.6 0.32 rg {x:.2} {by:.2} {size:.2} {size:.2} re f\n"));
                        c.push_str(&format!(
                            "1 1 1 RG 1.4 w {:.2} {:.2} m {:.2} {:.2} l {:.2} {:.2} l S\n",
                            x + size * 0.22,
                            by + size * 0.5,
                            x + size * 0.43,
                            by + size * 0.28,
                            x + size * 0.78,
                            by + size * 0.72
                        ));
                    } else {
                        c.push_str(&format!("0.3 0.6 0.32 RG 1 w {x:.2} {by:.2} {size:.2} {size:.2} re S\n"));
                    }
                }
            }
        }
        for r in &page.runs {
            let face = &fonts.faces[r.face];
            let (font, y) = (&face.font, H - r.y);
            if face.embed {
                let upem = font.units_per_em().unwrap_or(1000.0);
                let glyphs = used.entry(r.face).or_default();
                let mut hex = String::new();
                for ch in r.text.chars() {
                    let gid = font.glyph_id(ch);
                    let w = (font.h_advance_unscaled(gid) * 1000.0 / upem).round() as i64;
                    glyphs.entry(gid.0).or_insert((ch, w));
                    hex.push_str(&format!("{:04X}", gid.0));
                }
                c.push_str(&format!(
                    "BT /F{} {:.2} Tf {} rg 1 0 0 1 {:.2} {y:.2} Tm <{hex}> Tj ET\n",
                    r.face,
                    r.size,
                    rgb(r.color),
                    r.x,
                ));
            } else {
                // drawn, with the letters it stands for so that it can be searched and copied
                c.push_str(&format!("/Span << /ActualText <FEFF{}> >> BDC {} rg\n", utf16_hex(&r.text), rgb(r.color)));
                let mut x = r.x;
                for ch in r.text.chars() {
                    c.push_str(&shape(font, ch, r.size, x, y));
                    x += fonts.advance(ch, r.face, r.size);
                }
                c.push_str("EMC\n");
            }
            for (on, dy) in [(r.strike, 0.3), (r.underline, -0.12)] {
                if on {
                    let ly = y + r.size * dy;
                    c.push_str(&format!(
                        "{} RG 0.7 w {:.2} {ly:.2} m {:.2} {ly:.2} l S\n",
                        rgb(r.color),
                        r.x,
                        r.x + r.width
                    ));
                }
            }
        }
        contents.push(c);
    }

    // objects: 1 catalog, 2 pages, 3 title, then fonts, pictures, and pages with their content
    let mut objs: Vec<Vec<u8>> = Vec::new();
    const FIRST: usize = 4;
    let mut font_refs = String::new();
    for (fi, glyphs) in &used {
        let face = &fonts.faces[*fi];
        let font = &face.font;
        let k = 1000.0 / font.units_per_em().unwrap_or(1000.0);
        let asc = (font.ascent_unscaled() * k).round() as i64;
        let desc = (font.descent_unscaled() * k).round() as i64;
        let name = format!("GrassfieldFont{fi}");
        let base = FIRST + objs.len();
        // base: Type0, base+1: CIDFont, base+2: descriptor, base+3: font file, base+4: ToUnicode
        let mut w = String::new();
        for (gid, (_, wd)) in glyphs {
            w.push_str(&format!("{gid} [{wd}] "));
        }
        let mut cmap = String::from("/CIDInit /ProcSet findresource begin 12 dict begin begincmap /CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def /CMapName /Adobe-Identity-UCS def /CMapType 2 def 1 begincodespacerange <0000> <FFFF> endcodespacerange\n");
        let entries: Vec<_> = glyphs.iter().collect();
        for chunk in entries.chunks(100) {
            cmap.push_str(&format!("{} beginbfchar\n", chunk.len()));
            for (gid, (ch, _)) in chunk {
                cmap.push_str(&format!("<{gid:04X}> <{}>\n", utf16_hex(&ch.to_string())));
            }
            cmap.push_str("endbfchar\n");
        }
        cmap.push_str("endcmap CMapName currentdict /CMap defineresource pop end end\n");
        objs.push(format!("<< /Type /Font /Subtype /Type0 /BaseFont /{name} /Encoding /Identity-H /DescendantFonts [{} 0 R] /ToUnicode {} 0 R >>", base + 1, base + 4).into_bytes());
        objs.push(format!("<< /Type /Font /Subtype /CIDFontType2 /BaseFont /{name} /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /FontDescriptor {} 0 R /DW 500 /W [{w}] /CIDToGIDMap /Identity >>", base + 2).into_bytes());
        objs.push(format!("<< /Type /FontDescriptor /FontName /{name} /Flags 32 /FontBBox [-300 {desc} 1200 {asc}] /ItalicAngle 0 /Ascent {asc} /Descent {desc} /CapHeight {} /StemV 80 /FontFile2 {} 0 R >>", (asc as f32 * 0.7) as i64, base + 3).into_bytes());
        objs.push(stream(&format!("/Length1 {} /Filter /FlateDecode", face.bytes.len()), &deflate(face.bytes)));
        objs.push(stream("/Filter /FlateDecode", &deflate(cmap.as_bytes())));
        font_refs.push_str(&format!("/F{fi} {base} 0 R "));
    }
    let mut xobj = String::new();
    for (i, (w, h, jpg)) in images.iter().enumerate() {
        xobj.push_str(&format!("/Im{i} {} 0 R ", FIRST + objs.len()));
        objs.push(stream(&format!("/Type /XObject /Subtype /Image /Width {w} /Height {h} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode"), jpg));
    }
    let mut kids = Vec::new();
    for (page, c) in pages.iter().zip(&contents) {
        let page_id = FIRST + objs.len();
        kids.push(format!("{page_id} 0 R"));
        let links: String = page
            .links
            .iter()
            .map(|l| {
                let [x, y, w, h] = l.area;
                let url = l.url.replace('(', "%28").replace(')', "%29");
                format!("<< /Type /Annot /Subtype /Link /Border [0 0 0] /Rect [{x:.2} {:.2} {:.2} {:.2}] /A << /S /URI /URI ({url}) >> >> ", H - y - h, x + w, H - y)
            })
            .collect();
        objs.push(format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Resources << /Font << {font_refs}>> /XObject << {xobj}>> >> /Annots [{links}] /Contents {} 0 R >>", page_id + 1).into_bytes());
        objs.push(stream("/Filter /FlateDecode", &deflate(c.as_bytes())));
    }
    let mut all: Vec<Vec<u8>> = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        format!("<< /Type /Pages /Kids [{}] /Count {} >>", kids.join(" "), kids.len()).into_bytes(),
        format!("<< /Title <FEFF{}> /Creator (Grassfield Notes) >>", utf16_hex(title)).into_bytes(),
    ];
    all.extend(objs);

    let mut out = b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut offsets = Vec::new();
    for (i, o) in all.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
        out.extend_from_slice(o);
        out.extend_from_slice(b"\nendobj\n");
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", all.len() + 1).as_bytes());
    for off in offsets {
        out.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!("trailer\n<< /Size {} /Root 1 0 R /Info 3 0 R >>\nstartxref\n{xref}\n%%EOF\n", all.len() + 1)
            .as_bytes(),
    );
    Ok(out)
}

/// The whole note drawn as one tall JPG image. A JPG cannot be taller than 65,535 pixels,
/// and many programs refuse much less: a very long note gives several images. `write`
/// receives them in order.
pub fn jpg(
    text: &str,
    dir: &Path,
    write: &mut dyn FnMut(usize, Vec<u8>) -> std::io::Result<()>,
) -> std::io::Result<()> {
    let mut fonts = Fonts::load()?;
    let g = Geometry {
        width: 1200.0,
        height: 30_000.0,
        margin: 100.0,
        base: 26.0,
        px: 1.0,
        density: 1.0,
        max_picture: 900.0,
    };
    let mut images = Vec::new();
    let pages = layout(text, &g, &mut fonts, dir, &mut |img| images.push(img));
    for (k, page) in pages.iter().enumerate() {
        let img = draw(page, &g, &fonts, &images);
        let mut out = Vec::new();
        let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 88);
        img.write_with_encoder(enc).map_err(std::io::Error::other)?;
        write(k, out)?;
    }
    Ok(())
}

fn draw(page: &Page, g: &Geometry, fonts: &Fonts, images: &[image::RgbImage]) -> image::RgbImage {
    let low = |d: &Deco| match d {
        Deco::Image { y, h, .. } | Deco::Fill { y, h, .. } => y + h,
        Deco::Line { y, .. } => *y,
        Deco::Box { y, size, .. } => y + size,
    };
    let bottom = page.runs.iter().map(|r| r.y + r.size).chain(page.decos.iter().map(low)).fold(400.0f32, f32::max);
    let (w, h) = (g.width as u32, (bottom + g.margin) as u32);
    let mut img = image::RgbImage::from_pixel(w, h, image::Rgb([255, 255, 255]));
    let mut blend = |x: i32, y: i32, color: [u8; 3], a: f32| {
        if x < 0 || y < 0 || x >= w as i32 || y >= h as i32 || a <= 0.0 {
            return;
        }
        let p = img.get_pixel_mut(x as u32, y as u32);
        for i in 0..3 {
            p.0[i] = (p.0[i] as f32 * (1.0 - a) + color[i] as f32 * a).round() as u8;
        }
    };
    let green = [0x4c, 0x9a, 0x52];
    let rect = |blend: &mut dyn FnMut(i32, i32, [u8; 3], f32), x: f32, y: f32, rw: f32, rh: f32, c: [u8; 3]| {
        for yy in y as i32..(y + rh) as i32 {
            for xx in x as i32..(x + rw) as i32 {
                blend(xx, yy, c, 1.0);
            }
        }
    };
    for d in &page.decos {
        match d {
            Deco::Line { x1, x2, y } => rect(&mut blend, *x1, *y, x2 - x1, 2.0, [0xdd, 0xdd, 0xdd]),
            Deco::Fill { x, y, w, h, color } => rect(&mut blend, *x, *y, *w, *h, *color),
            Deco::Image { x, y, idx, .. } => {
                for (px, py, c) in images[*idx].enumerate_pixels() {
                    blend(*x as i32 + px as i32, *y as i32 + py as i32, c.0, 1.0);
                }
            }
            Deco::Box { x, y, size, done } => {
                if *done {
                    rect(&mut blend, *x, *y, *size, *size, green);
                    // check mark
                    let pts = [(0.22, 0.5), (0.43, 0.72), (0.78, 0.28)];
                    for seg in 0..2 {
                        let (ax, ay) = pts[seg];
                        let (bx, by) = pts[seg + 1];
                        for s in 0..60 {
                            let t = s as f32 / 59.0;
                            let px = x + size * (ax + (bx - ax) * t);
                            let py = y + size * (ay + (by - ay) * t);
                            rect(&mut blend, px - 1.5, py - 1.5, 3.0, 3.0, [255, 255, 255]);
                        }
                    }
                } else {
                    rect(&mut blend, *x, *y, *size, 2.5, green);
                    rect(&mut blend, *x, y + size - 2.5, *size, 2.5, green);
                    rect(&mut blend, *x, *y, 2.5, *size, green);
                    rect(&mut blend, x + size - 2.5, *y, 2.5, *size, green);
                }
            }
        }
    }
    for r in &page.runs {
        let font = &fonts.faces[r.face].font;
        // ab_glyph scales by line height; convert an em size to that
        let scale = PxScale::from(r.size * font.height_unscaled() / font.units_per_em().unwrap_or(1000.0));
        let sf = font.as_scaled(scale);
        let mut x = r.x;
        for ch in r.text.chars() {
            let glyph = sf.glyph_id(ch).with_scale_and_position(scale, ab_glyph::point(x, r.y));
            if let Some(outline) = font.outline_glyph(glyph) {
                let bb = outline.px_bounds();
                outline
                    .draw(|gx, gy, cov| blend(bb.min.x as i32 + gx as i32, bb.min.y as i32 + gy as i32, r.color, cov));
            }
            x += fonts.advance(ch, r.face, r.size);
        }
        if r.strike {
            rect(&mut blend, r.x, r.y - r.size * 0.3, r.width, 2.0, r.color);
        }
        if r.underline {
            rect(&mut blend, r.x, r.y + r.size * 0.1, r.width, 2.0, r.color);
        }
    }
    img
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paged(text: &str) -> Vec<Page> {
        let g = Geometry {
            width: 595.0,
            height: 842.0,
            margin: 56.0,
            base: 11.0,
            px: 0.5,
            density: 1.0,
            max_picture: 400.0,
        };
        let pages = layout(text, &g, &mut Fonts::load().unwrap(), Path::new("/nowhere"), &mut |_| {});
        for r in pages.iter().flat_map(|p| &p.runs) {
            assert!(r.y < 842.0 - 50.0, "below the page: {:?}", r.text);
            assert!(r.x + r.width <= 595.0 - 55.0 && r.x >= 55.0, "beside the page: {:?}", r.text);
        }
        pages
    }

    fn words(pages: &[Page]) -> String {
        pages.iter().flat_map(|p| &p.runs).map(|r| r.text.clone()).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn long_paragraphs_and_words_stay_on_the_pages() {
        let text: Vec<String> = (0..1500).map(|k| format!("mot{k}")).collect();
        let pages = paged(&format!("# Titre\n{}", text.join(" ")));
        assert!(pages.len() > 2);
        assert!(pages[0].runs.len() > 20, "the first page is used");
        let all = words(&pages);
        let all: std::collections::HashSet<&str> = all.split_whitespace().collect();
        assert!(text.iter().all(|m| all.contains(m.as_str())), "no word is lost");
        // an address wider than the page goes on on the next line
        let url = format!("https://ex.org/{}", "abcdef".repeat(60));
        assert_eq!(words(&paged(&url)).replace(' ', ""), url);
        // the deepest list and a long number still fit
        paged(&format!("{}- x\n123456789. y {}", " ".repeat(4), "z ".repeat(200)));
    }

    #[test]
    fn code_keeps_its_indentation_and_font() {
        let pages = paged("```\nfn a() {\n    b();\n}\n```\nHé **gras** 😀");
        let runs = &pages[0].runs;
        assert_eq!(runs[1].text, "    b();");
        assert_eq!(runs[1].face, MONO);
        assert!(runs.iter().any(|r| r.text == "gras" && r.face == BOLD));
        // an emoji is drawn with a font that has it (the text's own, DejaVu Sans, on some computers: no run of its own)
        let smile = runs.iter().find(|r| r.text.contains('😀')).expect("the emoji is there");
        assert_ne!(Fonts::load().unwrap().faces[smile.face].font.glyph_id('😀').0, 0);
    }

    #[test]
    fn a_very_long_note_gives_several_pictures() {
        let text = (0..1500).map(|k| format!("ligne {k}")).collect::<Vec<_>>().join("\n");
        let mut sizes = Vec::new();
        jpg(&text, Path::new("/nowhere"), &mut |k, bytes| {
            assert_eq!(k, sizes.len());
            sizes.push(crate::attach::measure(&bytes).unwrap());
            Ok(())
        })
        .unwrap();
        assert!(sizes.len() == 3 && sizes.iter().all(|(w, h, _)| *w == 1200 && *h <= 30_000), "{sizes:?}");
    }
}
