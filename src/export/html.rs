//! Web page and ePub: the same content, written so that it is valid for both.

use super::{blocks, image_placeholder, picture, web_link, xml, Block, Picture, Zip};
use crate::attach::Kind;
use crate::markdown::Span;
use crate::table::{Align, Table};
use std::path::Path;

fn spans_html(list: &[Span], local_links: bool) -> String {
    let mut out = String::new();
    for s in list {
        let mut t = xml(&s.text);
        for (on, tag) in [(s.code, "code"), (s.mark, "mark"), (s.strike, "del"), (s.italic, "em"), (s.bold, "strong")] {
            if on {
                t = format!("<{tag}>{t}</{tag}>");
            }
        }
        // a web or mail address, or a file beside the page; anything else is written as text
        let local = s.link.as_deref().filter(|l| local_links && crate::platform::is_local_link(l));
        match web_link(s).or(local) {
            Some(l) => out.push_str(&format!("<a href=\"{}\">{t}</a>", xml(l))),
            None => out.push_str(&t),
        }
    }
    out
}

/// The lists open around the current item: "ul" or "ol", each with an open item.
#[derive(Default)]
struct Lists(Vec<&'static str>);

impl Lists {
    fn close_to(&mut self, len: usize, out: &mut String) {
        while self.0.len() > len {
            let tag = self.0.pop().unwrap_or("ul");
            out.push_str(&format!("</li></{tag}>\n"));
        }
    }

    /// Start an item at a depth (0 is the outer list).
    fn item(&mut self, depth: usize, tag: &'static str, attr: &str, out: &mut String) {
        self.close_to(depth + 1, out);
        if self.0.len() == depth + 1 {
            if self.0[depth] == tag {
                out.push_str("</li>\n");
            } else {
                self.close_to(depth, out);
            }
        }
        while self.0.len() < depth + 1 {
            out.push_str(&format!("<{tag}>"));
            self.0.push(tag);
            if self.0.len() < depth + 1 {
                out.push_str("<li>");
            }
        }
        out.push_str(&format!("<li{attr}>"));
    }
}

/// A table; `cell` writes the content of one of its cells.
fn table(t: &Table, cell: impl Fn(&str) -> String) -> String {
    let row = |n: usize, tag: &str| {
        let cells: String = t.rows[n]
            .iter()
            .zip(&t.align)
            .map(|(c, align)| {
                let side = match align {
                    Align::Left => "",
                    Align::Center => " style=\"text-align:center\"",
                    Align::Right => " style=\"text-align:right\"",
                };
                format!("<{tag}{side}>{}</{tag}>", cell(c))
            })
            .collect();
        format!("<tr>{cells}</tr>\n")
    };
    let body: String = (1..t.rows.len()).map(|n| row(n, "td")).collect();
    let body = if body.is_empty() { body } else { format!("<tbody>\n{body}</tbody>\n") };
    format!("<table>\n<thead>\n{}</thead>\n{body}</table>\n", row(0, "th"))
}

/// The content of a note, valid both in a web page and in an ePub. `show` writes a picture.
fn body(text: &str, local_links: bool, show: &mut dyn FnMut(&str) -> Option<String>) -> String {
    let mut out = String::new();
    let mut lists = Lists::default();
    let mut in_code = false;
    for b in blocks(text) {
        if in_code && !matches!(b, Block::Code(_)) {
            out.push_str("</code></pre>\n");
            in_code = false;
        }
        if !matches!(b, Block::Blank | Block::Bullet(..) | Block::Number(..) | Block::Todo(..)) {
            lists.close_to(0, &mut out);
        }
        let line = |s: &[Span]| spans_html(s, local_links);
        match b {
            Block::Blank => {}
            Block::Heading(l, t) => out.push_str(&format!("<h{l}>{}</h{l}>\n", line(&t))),
            Block::Para(t) => out.push_str(&format!("<p>{}</p>\n", line(&t))),
            Block::Bullet(d, t) => {
                lists.item(d, "ul", "", &mut out);
                out.push_str(&line(&t));
            }
            Block::Number(d, n, t) => {
                lists.item(d, "ol", &format!(" value=\"{n}\""), &mut out);
                out.push_str(&line(&t));
            }
            Block::Todo(d, done, t) => {
                lists.item(d, "ul", " class=\"todo\"", &mut out);
                let (mark, t) = if done { ("☑", format!("<del>{}</del>", line(&t))) } else { ("☐", line(&t)) };
                out.push_str(&format!("{mark} {t}"));
            }
            Block::Quote(t) => out.push_str(&format!("<blockquote><p>{}</p></blockquote>\n", line(&t))),
            Block::Rule => out.push_str("<hr/>\n"),
            Block::Table(t) => out.push_str(&table(&t, |c| line(&Table::spans(c)))),
            Block::Code(t) => {
                if !in_code {
                    out.push_str("<pre><code>");
                    in_code = true;
                }
                out.push_str(&xml(&t));
                out.push('\n');
            }
            Block::Image(n) => match show(&n) {
                Some(img) => out.push_str(&format!("<p>{img}</p>\n")),
                None => out.push_str(&format!("<p><em>{}</em></p>\n", xml(&image_placeholder(&n)))),
            },
        }
    }
    if in_code {
        out.push_str("</code></pre>\n");
    }
    lists.close_to(0, &mut out);
    out
}

const STYLE: &str = "body{font-family:sans-serif;max-width:720px;margin:40px auto;padding:0 16px;line-height:1.6;color:#2b2f2a}blockquote{border-left:3px solid #4c9a52;margin:0;padding-left:12px;color:#666}code{background:#f0f2ec;padding:1px 4px;border-radius:3px}pre{background:#f0f2ec;padding:12px;border-radius:6px;overflow-x:auto}pre code{padding:0}mark{background:#f4eba5}img{max-width:100%}a{color:#2f6e35}li.todo{list-style:none;margin-left:-1.2em}";

/// How a table looks in a page and in a book.
const TABLE_STYLE: &str = "table{border-collapse:collapse;margin:1em 0}th,td{border:1px solid #c8cec4;padding:4px 10px;text-align:left}th{background:#f0f2ec}";

fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len() * 4 / 3 + 4);
    for chunk in data.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = (b[0] as u32) << 16 | (b[1] as u32) << 8 | b[2] as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

/// A note as a simple web page of its own. `dir` is the note's attachment folder: pictures
/// are embedded in the page.
pub fn to_html(title: &str, text: &str, dir: Option<&Path>) -> String {
    let mut show = |name: &str| {
        let p = picture(dir?, name, &[Kind::Png, Kind::Jpeg, Kind::Gif, Kind::Webp])?;
        Some(format!("<img src=\"data:{};base64,{}\" alt=\"{}\"/>", p.kind.mime(), base64(&p.bytes), xml(name)))
    };
    let body = body(text, true, &mut show);
    format!(
        "<!DOCTYPE html>\n<html lang=\"{}\"><head><meta charset=\"utf-8\"/><meta name=\"viewport\" content=\"width=device-width\"/><title>{}</title>\n<style>{STYLE}{TABLE_STYLE}</style></head>\n<body>\n{body}</body></html>\n",
        crate::i18n::lang().code(),
        xml(title),
    )
}

pub fn epub(title: &str, text: &str, id: u64, pics: &Path) -> std::io::Result<Vec<u8>> {
    let mut images: Vec<(String, Picture)> = Vec::new();
    let mut show = |name: &str| {
        // the stored name and type come from the picture's content, never from the text
        let p = picture(pics, name, &[Kind::Png, Kind::Jpeg, Kind::Gif])?;
        let href = format!("images/img{}.{}", images.len(), p.kind.ext());
        let tag = format!("<img src=\"{href}\" alt=\"{}\"/>", xml(name));
        images.push((href, p));
        Some(tag)
    };
    let body = body(text, false, &mut show);
    let t = match title.trim() {
        "" => xml(crate::i18n::tr("Nouvelle note")), // a book must have a title
        t => xml(t),
    };
    let lang = crate::i18n::lang().code();
    // an empty chapter is not valid either
    let body = if body.trim().is_empty() { "<p></p>\n".to_string() } else { body };
    let chapter = format!("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!DOCTYPE html>\n<html xmlns=\"http://www.w3.org/1999/xhtml\" xml:lang=\"{lang}\"><head><title>{t}</title><style>pre{{white-space:pre-wrap}}img{{max-width:100%}}li.todo{{list-style:none}}{TABLE_STYLE}</style></head><body>\n{body}</body></html>\n");
    let nav = format!("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!DOCTYPE html>\n<html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\"><head><title>{t}</title></head><body><nav epub:type=\"toc\"><ol><li><a href=\"note.xhtml\">{t}</a></li></ol></nav></body></html>\n");
    let manifest_imgs: String = images
        .iter()
        .enumerate()
        .map(|(k, (href, p))| format!("<item id=\"img{k}\" href=\"{href}\" media-type=\"{}\"/>", p.kind.mime()))
        .collect();
    let modified = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ");
    let opf = format!("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<package xmlns=\"http://www.idpf.org/2007/opf\" version=\"3.0\" unique-identifier=\"uid\"><metadata xmlns:dc=\"http://purl.org/dc/elements/1.1/\"><dc:identifier id=\"uid\">grassfield-note-{id}</dc:identifier><dc:title>{t}</dc:title><dc:language>{lang}</dc:language><meta property=\"dcterms:modified\">{modified}</meta></metadata><manifest><item id=\"nav\" href=\"nav.xhtml\" media-type=\"application/xhtml+xml\" properties=\"nav\"/><item id=\"note\" href=\"note.xhtml\" media-type=\"application/xhtml+xml\"/>{manifest_imgs}</manifest><spine><itemref idref=\"note\"/></spine></package>\n");
    let mut z = Zip::new();
    z.add("mimetype", b"application/epub+zip");
    z.add("META-INF/container.xml", b"<?xml version=\"1.0\"?>\n<container version=\"1.0\" xmlns=\"urn:oasis:names:tc:opendocument:xmlns:container\"><rootfiles><rootfile full-path=\"OEBPS/content.opf\" media-type=\"application/oebps-package+xml\"/></rootfiles></container>");
    z.add("OEBPS/content.opf", opf.as_bytes());
    z.add("OEBPS/nav.xhtml", nav.as_bytes());
    z.add("OEBPS/note.xhtml", chapter.as_bytes());
    for (href, p) in &images {
        z.add(&format!("OEBPS/{href}"), &p.bytes);
    }
    Ok(z.finish())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_keep_lists_styles_and_links() {
        let text = "- a\n  1. un\n  2. deux\n- [x] fini\n\n- b\n\n```\n<x>\n  y\n```\n**g** [t](https://ex.org/?a=1&b=2) [[lien]] [f](javascript:x)";
        let h = body(text, true, &mut |_| None);
        assert_eq!(
            h,
            "<ul><li>a<ol><li value=\"1\">un</li>\n<li value=\"2\">deux</li></ol>\n</li>\n<li class=\"todo\">☑ <del>fini</del></li>\n<li>b</li></ul>\n<pre><code>&lt;x&gt;\n  y\n</code></pre>\n<p><strong>g</strong> <a href=\"https://ex.org/?a=1&amp;b=2\">t</a> lien f</p>\n"
        );
        // a deeper item after a blank line stays inside the open list
        let h = body("- a\n\n    - b\n\ntexte", true, &mut |_| None);
        assert_eq!(h, "<ul><li>a<ul><li>b</li></ul>\n</li></ul>\n<p>texte</p>\n");
    }

    #[test]
    fn a_link_of_a_page_leads_to_the_web_or_to_a_file_beside_it() {
        let page = |link: &str| body(&format!("[x]({link})"), true, &mut |_| None);
        for l in ["https://ex.org/a:b", "mailto:a@b.c", "p.html", "é t/10:30.html", "p?a:b", "#a:b", "a%3Ab"] {
            assert_eq!(page(l), format!("<p><a href=\"{l}\">x</a></p>\n"));
        }
        for l in crate::tests::ODD_LINKS {
            assert_eq!(page(l), "<p>x</p>\n", "{l:?}");
        }
    }
}
