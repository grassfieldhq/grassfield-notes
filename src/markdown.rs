//! Live Markdown styling for the editor: turns note text into a styled layout job.

use crate::inline::{next_index, parts, Fences, LineKind, LinkKind};
use crate::model::{image_ref, tag_spans, EditorFont};
use crate::theme::Theme;
use eframe::egui::text::{ByteIndex, LayoutJob, LayoutSection, TextFormat};
use eframe::egui::{Color32, FontFamily, FontId, Margin, Stroke};
use std::collections::HashMap;

#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
struct Flags {
    bold: bool,
    italic: bool,
    strike: bool,
    highlight: bool,
    code: bool,
    link: bool,
    tag: bool,
    marker: bool,
    accent_marker: bool,
    /// "- [ ]" or "- [x]", which the check box covers
    task: bool,
    heading: u8,
    quote: bool,
    done: bool,
    fence: bool,
    /// in a table: letters of one width, so that its columns stand in line
    table: bool,
    /// a table's bars and the line under its head
    bar: bool,
}

pub struct MdStyle {
    /// Height reserved for each inline picture (by file name).
    pub images: HashMap<String, f32>,
    /// Reading mode: hide the Markdown symbols (**, #, ~~, `…).
    pub hide_markup: bool,
    pub theme: Theme,
    pub size: f32,
    pub font: EditorFont,
    pub dim_markup: bool,
    pub spacing: f32,
    /// the width of a letter in a table (see `letter_width`)
    pub letter: f32,
    /// the height of a line of code, without the space between two lines (see `code_height`)
    pub code_height: f32,
}

/// The width of a letter of the fixed font at the size tables have, for a text of `size`.
pub fn letter_width(ctx: &eframe::egui::Context, size: f32) -> f32 {
    ctx.fonts_mut(|f| f.glyph_width(&code_font(size), '0'))
}

/// The height of the fixed font at the size code has, for a text of `size`.
pub fn code_height(ctx: &eframe::egui::Context, size: f32) -> f32 {
    ctx.fonts_mut(|f| f.row_height(&code_font(size)))
}

fn code_font(size: f32) -> FontId {
    FontId::new(size * CODE_SCALE, FontFamily::Monospace)
}

/// The size of the fixed font beside the text's.
const CODE_SCALE: f32 = 0.92;

pub fn body_family(font: EditorFont) -> FontFamily {
    match font {
        EditorFont::Sans => FontFamily::Proportional,
        EditorFont::Serif => FontFamily::Name("serif".into()),
        EditorFont::Mono => FontFamily::Monospace,
    }
}

fn heading_scale(level: u8) -> f32 {
    match level {
        1 => 1.75,
        2 => 1.4,
        3 => 1.2,
        4 => 1.08,
        _ => 1.0,
    }
}

impl MdStyle {
    fn format(&self, f: Flags) -> TextFormat {
        let t = &self.theme;
        let scale = if f.heading > 0 { heading_scale(f.heading) } else { 1.0 };
        let size = if f.task {
            self.size * 0.64
        } else if f.code || f.fence || f.table {
            self.size * CODE_SCALE * scale
        } else {
            self.size * scale
        };
        // (one width for "[ ]" and "[x]": ticking a task never moves its text)
        let family = if f.code || f.fence || f.task || f.table {
            FontFamily::Monospace
        } else if f.bold || f.heading > 0 {
            FontFamily::Name("bold".into())
        } else if f.italic || f.quote {
            if self.font == EditorFont::Mono {
                FontFamily::Monospace
            } else {
                FontFamily::Name("italic".into())
            }
        } else {
            body_family(self.font)
        };
        let mut color = if f.bar {
            t.faint
        } else if f.accent_marker {
            t.accent
        } else if f.marker {
            if self.dim_markup {
                t.faint
            } else {
                t.muted
            }
        } else if f.link || f.tag {
            t.accent_text
        } else if f.done || f.quote {
            t.muted
        } else {
            t.text
        };
        if f.heading > 0 && !f.marker {
            color = t.text;
        }
        let mut background = Color32::TRANSPARENT;
        if f.highlight {
            background = t.highlight_bg;
        } else if f.code || f.fence {
            background = t.code_bg;
        } else if f.tag {
            background = t.tag_bg;
        }
        let line_height = (self.size * scale * 1.55 * self.spacing).round();
        // the background of a word is as high as its font; that of a block of code goes from one line to the next
        let between = if f.fence { ((line_height - self.code_height) / 2.0).max(0.0).ceil() as i8 } else { 0 };
        let line_height = Some(line_height);
        if self.hide_markup && f.marker && !f.accent_marker {
            // practically invisible and zero-width, but still part of the text
            return TextFormat {
                font_id: FontId::new(0.5, family),
                color: Color32::TRANSPARENT,
                line_height,
                ..Default::default()
            };
        }
        TextFormat {
            font_id: FontId::new(size, family),
            color,
            background,
            background_margin: Margin::symmetric(0, between),
            line_height,
            italics: false,
            underline: if f.link && !f.marker { Stroke::new(1.0, t.accent.gamma_multiply(0.6)) } else { Stroke::NONE },
            strikethrough: if (f.strike || f.done) && !f.marker { Stroke::new(1.0, color) } else { Stroke::NONE },
            ..Default::default()
        }
    }
}

/// Byte length of a block prefix and the flags for the line content.
fn block_prefix(line: &str) -> (usize, Flags, Vec<(usize, usize, Flags)>) {
    let mut f = Flags::default();
    let mut marks: Vec<(usize, usize, Flags)> = Vec::new();
    let indent = line.len() - line.trim_start_matches([' ', '\t']).len();
    let rest = &line[indent..];
    let marker = Flags { marker: true, ..Default::default() };
    let accent = Flags { accent_marker: true, ..Default::default() };

    // headings
    let hashes = rest.chars().take_while(|c| *c == '#').count();
    if indent == 0 && (1..=6).contains(&hashes) && rest[hashes..].starts_with(' ') {
        f.heading = hashes as u8;
        let mut m = marker;
        m.heading = hashes as u8;
        marks.push((0, hashes + 1, m));
        return (hashes + 1, f, marks);
    }
    // todos
    for (p, done) in
        [("- [ ] ", false), ("* [ ] ", false), ("- [x] ", true), ("- [X] ", true), ("* [x] ", true), ("* [X] ", true)]
    {
        if rest.starts_with(p) {
            f.done = done;
            // "- [ ]" is drawn over by a check box in the editor; keep it plain and same-coloured.
            marks.push((indent, indent + 5, Flags { task: true, ..accent }));
            marks.push((indent + 5, indent + 6, Flags::default()));
            return (indent + 6, f, marks);
        }
    }
    if let Some(r) = rest.strip_prefix('>') {
        f.quote = true;
        let n = if r.starts_with(' ') { 2 } else { 1 };
        marks.push((indent, indent + n, accent));
        return (indent + n, f, marks);
    }
    for p in ["- ", "* ", "+ "] {
        if rest.starts_with(p) {
            marks.push((indent, indent + 1, accent));
            return (indent + 1, f, marks);
        }
    }
    // numbered lists
    let digits = rest.chars().take_while(|c| c.is_ascii_digit()).count();
    if digits > 0 && digits < 4 && rest[digits..].starts_with(". ") {
        marks.push((indent, indent + digits + 1, accent));
        return (indent + digits + 1, f, marks);
    }
    let tr = rest.trim_end();
    if tr == "---" || tr == "***" || tr == "___" {
        marks.push((indent, line.len(), marker));
        return (line.len(), f, marks);
    }
    (indent, f, marks)
}

/// Lines longer than this (in bytes) are styled up to here and shown plain after it.
pub const MAX_STYLED_LINE: usize = 20_000;
/// Texts larger than this (in bytes) are shown without any Markdown styling. With the line
/// cache, a keystroke in the worst text under this size (hostile lines up to the line cap)
/// costs a few tens of milliseconds.
pub const MAX_STYLED_TEXT: usize = 512 * 1024;

/// Mark inline styling for the chars of `content`. Returns per-char flags.
///
/// Runs in linear time: every forward search uses a precomputed "next match" table
/// instead of rescanning the rest of the line for each character.
fn inline_flags(content: &str, base: Flags) -> Vec<(usize, Flags)> {
    let chars: Vec<(usize, char)> = content.char_indices().collect();
    let n = chars.len();
    let mut flags = vec![base; n];
    let mut protected = vec![false; n];
    let byte_to_idx = |b: usize| chars.partition_point(|(bi, _)| *bi < b);

    // code spans and links
    let found = parts(content);
    for (s, e) in found.code {
        let (si, ei) = (byte_to_idx(s), byte_to_idx(e));
        for k in si..ei {
            flags[k].code = true;
            protected[k] = true;
        }
        flags[si].marker = true;
        flags[ei - 1].marker = true;
    }
    for l in found.links {
        let (si, ei) = (byte_to_idx(l.start), byte_to_idx(l.end));
        let (ts, te) = (byte_to_idx(l.text.0), byte_to_idx(l.text.1));
        for k in si..ei {
            flags[k].link = true;
            flags[k].marker = k < ts || k >= te;
            protected[k] = true;
        }
    }
    // tags
    for (s, e) in tag_spans(content) {
        let (si, ei) = (byte_to_idx(s), byte_to_idx(e));
        if si < n && !protected[si] {
            for k in si..ei {
                flags[k].tag = true;
                protected[k] = true;
            }
        }
    }
    // paired delimiters
    let pairs: [(&str, u8); 6] = [("**", 0), ("__", 0), ("~~", 1), ("==", 2), ("*", 3), ("_", 3)];
    for (delim, kind) in pairs {
        let d: Vec<char> = delim.chars().collect();
        let dl = d.len();
        // "_" inside a word (snake_case) is a letter like any other
        let in_word = |i: usize| d[0] == '_' && i < n && chars[i].1.is_alphanumeric();
        // Markers found during this pass sit behind the scan position, so the table of
        // closing positions computed from the state before the pass stays exact.
        let at = |i: usize, protected: &Vec<bool>, flags: &Vec<Flags>| -> bool {
            i + dl <= n && (0..dl).all(|k| chars[i + k].1 == d[k] && !protected[i + k] && !flags[i + k].marker)
        };
        let closes = next_index(n, |j| {
            j > 0
                && at(j, &protected, &flags)
                && !chars[j - 1].1.is_whitespace()
                && !in_word(j + dl)
                // for a single '*' or '_', skip if part of a longer run
                && !(dl == 1 && j + 1 < n && chars[j + 1].1 == d[0])
        });
        let mut i = 0;
        while i < n {
            if at(i, &protected, &flags) && i + dl < n && !chars[i + dl].1.is_whitespace() {
                let run = dl == 1 && ((i + 1 < n && chars[i + 1].1 == d[0]) || (i > 0 && chars[i - 1].1 == d[0]));
                if run || (i > 0 && in_word(i - 1)) {
                    i += 1;
                    continue;
                }
                let j = closes[(i + dl + 1).min(n)];
                if j < n {
                    for k in i..j + dl {
                        match kind {
                            0 => flags[k].bold = true,
                            1 => flags[k].strike = true,
                            2 => flags[k].highlight = true,
                            _ => flags[k].italic = true,
                        }
                    }
                    for k in 0..dl {
                        flags[i + k].marker = true;
                        flags[j + k].marker = true;
                        flags[i + k].highlight = false;
                        flags[j + k].highlight = false;
                    }
                    i = j + dl;
                    continue;
                }
            }
            i += 1;
        }
    }
    chars.iter().zip(flags).map(|((b, _), f)| (*b, f)).collect()
}

/// A piece of a line with one style, for the exports: the symbols are gone, what they
/// meant is kept. Read by the same code as the styling on screen.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Span {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub mark: bool,
    pub code: bool,
    /// where a link leads (not for `[[…]]`, which only means something inside the app)
    pub link: Option<String>,
}

pub fn spans(content: &str) -> Vec<Span> {
    let mut out: Vec<Span> = Vec::new();
    let mut last_link = usize::MAX;
    let links = parts(content).links;
    let mut at = 0;
    let flags = inline_flags(content, Flags::default());
    for (k, (b, f)) in flags.iter().enumerate() {
        while at < links.len() && links[at].end <= *b {
            at += 1;
        }
        let inside = at < links.len() && links[at].start <= *b;
        if inside && links[at].text.0 == links[at].text.1 && last_link != at {
            // a link or a picture without words: show where it leads
            last_link = at;
            let link = matches!(links[at].kind, LinkKind::Markdown).then(|| links[at].target.clone());
            out.push(Span { text: links[at].target.clone(), link, ..Default::default() });
        }
        if f.marker {
            continue;
        }
        let e = flags.get(k + 1).map(|x| x.0).unwrap_or(content.len());
        let link = if inside { at } else { usize::MAX };
        let target = match links.get(link).map(|l| l.kind) {
            Some(LinkKind::Markdown | LinkKind::Url) => Some(links[link].target.clone()),
            _ => None,
        };
        let s = Span {
            text: String::new(),
            bold: f.bold,
            italic: f.italic,
            strike: f.strike,
            mark: f.highlight,
            code: f.code,
            link: target,
        };
        match out.last_mut() {
            Some(p) if link == last_link && Span { text: String::new(), ..p.clone() } == s => {
                p.text.push_str(&content[*b..e])
            }
            _ => out.push(Span { text: content[*b..e].to_string(), ..s }),
        }
        last_link = link;
    }
    out
}

/// The words of a line without its symbols.
pub fn plain(content: &str) -> String {
    if !content.contains(['*', '_', '~', '=', '`', '[']) {
        return content.to_string();
    }
    spans(content).into_iter().map(|s| s.text).collect()
}

/// The whole text in the body style, with no Markdown styling (for very large texts).
pub fn plain_job(text: &str, style: &MdStyle, wrap_width: f32) -> LayoutJob {
    let mut job = LayoutJob { text: text.to_string(), ..Default::default() };
    job.wrap.max_width = wrap_width;
    job.sections.push(LayoutSection {
        leading_space: 0.0,
        wrap_indent: 0.0,
        byte_range: ByteIndex(0)..ByteIndex(text.len()),
        format: style.format(Flags::default()),
    });
    job
}

/// The largest char boundary of `s` at or below `max`.
fn floor_boundary(s: &str, max: usize) -> usize {
    let mut i = max.min(s.len());
    while !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

/// The inline styling of each line, kept from one layout to the next: while typing, only
/// the line that changed is styled again, so a keystroke never restyles the whole text.
/// (It holds styling runs, not formats, so a change of theme or size needs no reset.)
/// Runs of equal inline flags in one line: (start, end, flags), shared between layouts.
type Runs = std::rc::Rc<Vec<(usize, usize, Flags)>>;

#[derive(Default)]
pub struct LineCache {
    lines: HashMap<u64, Runs>,
}

impl LineCache {
    /// Runs of equal inline flags for one line's content, from the cache when possible.
    fn runs(&self, next: &mut HashMap<u64, Runs>, content: &str, base: Flags) -> Runs {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        content.hash(&mut h);
        base.hash(&mut h);
        let key = h.finish();
        if let Some(r) = next.get(&key).or_else(|| self.lines.get(&key)) {
            let r = r.clone();
            next.insert(key, r.clone());
            return r;
        }
        let mut runs: Vec<(usize, usize, Flags)> = Vec::new();
        let fl = inline_flags(content, base);
        for (idx, (b, f)) in fl.iter().enumerate() {
            let e = fl.get(idx + 1).map(|x| x.0).unwrap_or(content.len());
            match runs.last_mut() {
                Some(last) if last.1 == *b && last.2 == *f => last.1 = e,
                _ => runs.push((*b, e, *f)),
            }
        }
        let r = std::rc::Rc::new(runs);
        next.insert(key, r.clone());
        r
    }
}

/// One line of a table: (start, end, flags, room left before it), from its start to its end.
type Row = Vec<(usize, usize, Flags, f32)>;

/// The lines of a table, each with the room its cells need for the columns to stand in
/// line. The text itself is not touched.
fn table_rows(
    lines: &[&str],
    align: &[crate::table::Align],
    style: &MdStyle,
    cache: &LineCache,
    next: &mut HashMap<u64, Runs>,
) -> Vec<Row> {
    let base = Flags { table: true, ..Default::default() };
    let rail = Flags { bar: true, ..base };
    let cuts: Vec<_> = lines.iter().map(|l| crate::table::cut(l)).collect();
    // each cell's runs, and how many letters of it are seen
    let mut cells: Vec<Vec<(Runs, usize)>> = Vec::with_capacity(lines.len());
    for (n, (line, cut)) in lines.iter().zip(&cuts).enumerate() {
        let of = |c: &std::ops::Range<usize>, next: &mut HashMap<u64, Runs>| {
            let words = &line[c.clone()];
            let runs = cache.runs(next, words, if n == 1 { rail } else { base });
            let seen = |r: &&(usize, usize, Flags)| !(style.hide_markup && r.2.marker && !r.2.accent_marker);
            let letters = runs.iter().filter(seen).map(|r| words[r.0..r.1].chars().count()).sum();
            (runs, letters)
        };
        cells.push(cut.iter().flat_map(|c| &c.cells).map(|c| of(c, next)).collect());
    }
    let widest: Vec<usize> =
        (0..align.len()).map(|k| cells.iter().filter_map(|r| r.get(k)).map(|c| c.1).max().unwrap_or(0)).collect();
    let mut out = Vec::with_capacity(lines.len());
    for (cut, cells) in cuts.iter().zip(&cells) {
        let mut row: Row = Vec::new();
        let Some(cut) = cut else {
            out.push(row);
            continue;
        };
        let mut owed = 0.0;
        for (k, bar) in cut.bars.iter().enumerate() {
            row.push((bar.start, bar.end, rail, owed));
            owed = 0.0;
            let (Some(place), Some((runs, letters))) = (cut.cells.get(k), cells.get(k)) else { continue };
            let free = widest.get(k).map_or(0, |w| w - letters.min(w)) as f32 * style.letter;
            let mut before = match align.get(k) {
                Some(crate::table::Align::Center) => free / 2.0,
                Some(crate::table::Align::Right) => free,
                _ => 0.0,
            };
            owed = free - before;
            if runs.is_empty() {
                owed = free;
            }
            for (a, b, f) in runs.iter() {
                row.push((place.start + a, place.start + b, *f, std::mem::take(&mut before)));
            }
        }
        out.push(row);
    }
    out
}

/// `layout_job_cached` without a cache (the window always keeps one).
#[cfg(test)]
pub fn layout_job(text: &str, style: &MdStyle, wrap_width: f32) -> LayoutJob {
    layout_job_cached(text, style, wrap_width, &mut LineCache::default())
}

/// `layout_job`, reusing the styling of lines that did not change since the last call.
pub fn layout_job_cached(text: &str, style: &MdStyle, wrap_width: f32, cache: &mut LineCache) -> LayoutJob {
    if text.len() > MAX_STYLED_TEXT {
        return plain_job(text, style, wrap_width);
    }
    let mut job = LayoutJob { text: text.to_string(), ..Default::default() };
    job.wrap.max_width = wrap_width;
    let mut next_lines = HashMap::new();
    // each distinct set of flags gets its format once, and equal formats share one index,
    // so sections merge by comparing indices instead of whole formats
    let mut flag_set: Vec<(Flags, usize)> = Vec::new();
    let mut formats: Vec<TextFormat> = Vec::new();
    // (number of sections, format index) after the last push: a section added elsewhere
    // (a picture row) changes the count, so it is never extended by mistake
    let mut last_push = (usize::MAX, usize::MAX);

    let mut push = |job: &mut LayoutJob, start: usize, end: usize, f: Flags| {
        if start >= end {
            return;
        }
        let idx = match flag_set.iter().find(|x| x.0 == f) {
            Some(x) => x.1,
            None => {
                let format = style.format(f);
                let i = formats.iter().position(|x| *x == format).unwrap_or_else(|| {
                    formats.push(format);
                    formats.len() - 1
                });
                flag_set.push((f, i));
                i
            }
        };
        let n = job.sections.len();
        if let Some(last) = job.sections.last_mut() {
            if last.byte_range.end.0 == start && last_push == (n, idx) {
                last.byte_range.end = ByteIndex(end);
                return;
            }
        }
        job.sections.push(LayoutSection {
            leading_space: 0.0,
            wrap_indent: 0.0,
            byte_range: ByteIndex(start)..ByteIndex(end),
            format: formats[idx].clone(),
        });
        last_push = (n + 1, idx);
    };

    let mut offset = 0;
    let mut fences = Fences::default();
    let all: Vec<&str> = text.split_inclusive('\n').collect();
    let bare: Vec<&str> = all.iter().map(|l| l.strip_suffix('\n').unwrap_or(l)).collect();
    // the lines still in the table being styled, and the room to add in each of its cells
    let mut rows: std::vec::IntoIter<Row> = Vec::new().into_iter();
    for (k, raw) in all.iter().enumerate() {
        let line = bare[k];
        let nl = raw.len() - line.len();
        let kind = fences.feed(line);
        if rows.len() == 0 && kind == LineKind::Text {
            if let Some((table, n)) = crate::table::at(&bare, k) {
                rows = table_rows(&bare[k..k + n], &table.align, style, cache, &mut next_lines).into_iter();
            }
        }
        if let Some(row) = rows.next() {
            let mut at = 0;
            for (start, end, f, room) in row {
                if room > 0.0 && start < end {
                    job.sections.push(LayoutSection {
                        leading_space: room,
                        wrap_indent: 0.0,
                        byte_range: ByteIndex(offset + start)..ByteIndex(offset + end),
                        format: style.format(f),
                    });
                } else {
                    push(&mut job, offset + start, offset + end, f);
                }
                at = end;
            }
            push(&mut job, offset + at, offset + raw.len(), Flags { table: true, ..Default::default() });
            offset += raw.len();
            continue;
        }
        if kind == LineKind::Fence {
            push(&mut job, offset, offset + raw.len(), Flags { fence: true, marker: true, ..Default::default() });
            offset += raw.len();
            continue;
        }
        if kind == LineKind::Code {
            push(&mut job, offset, offset + raw.len(), Flags { fence: true, ..Default::default() });
            offset += raw.len();
            continue;
        }
        // a picture line keeps its text but gets a tall, empty-looking row the editor paints over
        if let Some(h) = image_ref(line).and_then(|n| style.images.get(n)) {
            let format = TextFormat {
                font_id: FontId::proportional(6.0),
                color: Color32::TRANSPARENT,
                line_height: Some(*h),
                ..Default::default()
            };
            job.sections.push(LayoutSection {
                leading_space: 0.0,
                wrap_indent: 0.0,
                byte_range: ByteIndex(offset)..ByteIndex(offset + raw.len()),
                format,
            });
            offset += raw.len();
            continue;
        }
        let (plen, base, marks) = block_prefix(line);
        let mut pos = 0;
        for (s, e, f) in marks {
            if s > pos {
                push(&mut job, offset + pos, offset + s, Flags::default());
            }
            push(&mut job, offset + s, offset + e, f);
            pos = e;
        }
        if plen > pos {
            push(&mut job, offset + pos, offset + plen, Flags::default());
        }
        let content = &line[plen..];
        // very long lines: style the start, show the rest plain
        let styled = floor_boundary(content, MAX_STYLED_LINE);
        for (b, e, f) in cache.runs(&mut next_lines, &content[..styled], base).iter() {
            push(&mut job, offset + plen + b, offset + plen + e, *f);
        }
        push(&mut job, offset + plen + styled, offset + line.len(), base);
        if nl > 0 {
            push(&mut job, offset + line.len(), offset + raw.len(), base);
        }
        offset += raw.len();
    }
    // lines no longer in the text are forgotten
    cache.lines = next_lines;
    if job.sections.is_empty() {
        // empty text still needs a format for the cursor height
        job.sections.push(LayoutSection {
            leading_space: 0.0,
            wrap_indent: 0.0,
            byte_range: ByteIndex(0)..ByteIndex(0),
            format: style.format(Flags::default()),
        });
    }
    job
}

#[cfg(test)]
mod tests {
    use super::*;

    fn style() -> MdStyle {
        MdStyle {
            images: Default::default(),
            hide_markup: false,
            theme: crate::theme::get(0),
            size: 16.0,
            font: EditorFont::Sans,
            dim_markup: true,
            spacing: 1.0,
            letter: 8.0,
            code_height: 17.0,
        }
    }

    /// The background of a block of code is one, whatever the space between the lines and the screen's scale.
    #[test]
    fn the_lines_of_a_block_of_code_share_one_background() {
        use eframe::egui::{epaint::text::*, Rect};
        for (scale, spacing, size) in [(1.0, 1.0, 16.0), (1.25, 1.0, 16.0), (1.5, 1.6, 15.0), (2.0, 0.85, 22.0)] {
            let mut fonts = Fonts::new(TextOptions::default(), FontDefinitions::default());
            let mut fonts = fonts.with_pixels_per_point(scale);
            let code_height = fonts.row_height(&code_font(size));
            let style = MdStyle { size, spacing, code_height, ..style() };
            let galley = fonts.layout_job(layout_job("```\nfn main() {\n    un();\n}\n```\n", &style, 600.0));
            let grounds: Vec<Rect> = (galley.rows.iter().filter(|r| !r.glyphs.is_empty()))
                .map(|r| {
                    let v = &r.visuals;
                    let mut ground = Rect::NOTHING;
                    v.mesh.vertices[..v.glyph_vertex_range.start].iter().for_each(|v| ground.extend_with(v.pos));
                    ground.translate(r.pos.to_vec2())
                })
                .collect();
            assert_eq!(grounds.len(), 5);
            for two in grounds.windows(2) {
                let gap = two[1].top() - two[0].bottom();
                assert!((-3.0..=0.0).contains(&gap), "{gap} between two lines at {scale}, {spacing}, {size}");
            }
        }
    }

    /// One line of about 1 MB built from openers that never close: the old styling
    /// rescanned the rest of the line for each of them (48 KB took 26 s).
    fn hostile_line() -> String {
        let mut s = String::new();
        s.push('`');
        while s.len() < 1024 * 1024 {
            s.push_str("[[x *y [z ~~w ==v __u **t ");
            s.push_str("#tag https://e.org/a [l](u ");
        }
        s
    }

    #[test]
    fn styling_a_one_megabyte_line_is_fast() {
        let line = hostile_line();
        // what the window does with such a line
        let t = std::time::Instant::now();
        let job = layout_job(&line, &style(), 600.0);
        let took = t.elapsed();
        assert!(took < std::time::Duration::from_millis(500), "styling took {took:?}");
        // and the inline styling itself, on the whole megabyte without the line cap:
        // linear time (the old code needed 26 s for 48 KB, so hours for 1 MB)
        let t = std::time::Instant::now();
        let flags = inline_flags(&line, Flags::default());
        let full = t.elapsed();
        assert_eq!(flags.len(), line.chars().count());
        eprintln!("1 MB line: layout {took:?}, full inline styling {full:?}");
        assert!(full < std::time::Duration::from_secs(3), "inline styling took {full:?}");
        let mut pos = 0;
        for s in &job.sections {
            assert_eq!(s.byte_range.start.0, pos);
            pos = s.byte_range.end.0;
        }
        assert_eq!(pos, line.len());
    }

    #[test]
    fn long_lines_and_huge_texts_fall_back_to_plain() {
        let st = style();
        let line = "**gras** ".repeat(MAX_STYLED_LINE / 4);
        let job = layout_job(&line, &st, 600.0);
        let last = job.sections.last().unwrap();
        assert_eq!(last.byte_range.end.0, line.len());
        assert_eq!(last.format, st.format(Flags::default()), "the end of a very long line is plain");
        let huge = "# titre\n".repeat(MAX_STYLED_TEXT / 8 + 1);
        let job = layout_job(&huge, &st, 600.0);
        assert_eq!(job.sections.len(), 1);
    }

    /// Just under the caps: about 26 different hostile lines of 19.8 KB (512 KiB). Styling
    /// it all once takes a while; a keystroke afterwards only restyles the line it changed.
    #[test]
    fn a_keystroke_only_restyles_its_line() {
        let st = style();
        let line: String = hostile_line().chars().take(19_790).collect();
        let mut text = String::new();
        let mut k = 0;
        // every line different, so nothing is shared between them
        while text.len() + line.len() + 12 < MAX_STYLED_TEXT {
            text.push_str(&format!("{k:06} {line}\n"));
            k += 1;
        }
        let mut cache = LineCache::default();
        let t = std::time::Instant::now();
        let cold = layout_job_cached(&text, &st, 600.0, &mut cache);
        let cold_t = t.elapsed();
        // type one letter in the middle of the text
        let mid = text.len() / 2;
        let mid = (mid..text.len()).find(|i| text.is_char_boundary(*i)).unwrap();
        text.insert(mid, 'x');
        let t = std::time::Instant::now();
        let warm = layout_job_cached(&text, &st, 600.0, &mut cache);
        let warm_t = t.elapsed();
        eprintln!("~512 KiB of hostile lines: first styling {cold_t:?}, keystroke {warm_t:?}");
        // Fast in absolute terms, or at least far cheaper than styling everything: on a loaded CI runner (or with
        // the other tests running in parallel) both timings stretch, the ratio stays.
        assert!(
            warm_t < std::time::Duration::from_millis(150) || warm_t * 4 < cold_t,
            "a keystroke took {warm_t:?} (first styling {cold_t:?})"
        );
        assert!(cold.sections.len() > 1000);
        // the same result as styling from scratch
        let fresh = layout_job(&text, &st, 600.0);
        assert_eq!(warm.sections.len(), fresh.sections.len());
        assert!(warm
            .sections
            .iter()
            .zip(&fresh.sections)
            .all(|(a, b)| a.byte_range == b.byte_range && a.format == b.format));
    }

    #[test]
    fn a_tables_columns_stand_in_line() {
        let text = "avant\n| Poste | Montant |\n|---|--:|\n| Loyer **cher** | 250 |\n| Eau |\naprès | non";
        let st = style();
        let job = layout_job(text, &st, 600.0);
        // the sections cover the text, in order
        let mut pos = 0;
        for s in &job.sections {
            assert_eq!(s.byte_range.start.0, pos);
            pos = s.byte_range.end.0;
        }
        assert_eq!(pos, text.len());
        // where each bar is, in letters: the same places on each line of the table
        let places = |line: &str| -> Vec<f32> {
            let from = text.find(line).unwrap();
            let mut x = 0.0;
            let mut found = Vec::new();
            for s in &job.sections {
                let (a, b) = (s.byte_range.start.0.max(from), s.byte_range.end.0.min(from + line.len()));
                if a >= b {
                    continue;
                }
                x += s.leading_space / st.letter;
                for c in text[a..b].chars() {
                    if c == '|' {
                        found.push(x);
                    }
                    x += 1.0;
                }
            }
            found
        };
        let head = places("| Poste | Montant |");
        assert_eq!((places("| Loyer **cher** | 250 |"), places("|---|--:|")), (head.clone(), head.clone()));
        assert_eq!(places("| Eau |"), head[..2]);
        // (a line after the table is an ordinary one, and a code block has no table)
        let plain = layout_job("après", &st, 600.0).sections[0].format.clone();
        assert_eq!(
            layout_job("```\n| a | b |\n|---|---|\n```", &st, 600.0)
                .sections
                .iter()
                .filter(|s| s.leading_space > 0.0)
                .count(),
            0
        );
        assert_eq!(plain.font_id.family, FontFamily::Proportional);
    }

    #[test]
    fn styling_still_finds_pairs() {
        let f = inline_flags("a **b** *c* ~~d~~ ==e== `f` [[g]] [h](i)", Flags::default());
        let at = |i: usize| f[i].1;
        assert!(at(4).bold && at(9).italic && at(14).strike && at(20).highlight && at(25).code);
        assert!(at(30).link && at(36).link);
    }

    #[test]
    fn underscores_style_words_but_not_names() {
        let sp = spans("un _mot_ et snake_case_name, __gras__ et a__b__c");
        let find = |t: &str| sp.iter().find(|s| s.text == t).unwrap_or_else(|| panic!("{t}: {sp:?}"));
        assert!(find("mot").italic && !find("mot").bold);
        assert!(find("gras").bold);
        assert_eq!(
            sp.iter().map(|s| s.text.as_str()).collect::<String>(),
            "un mot et snake_case_name, gras et a__b__c"
        );
    }

    #[test]
    fn plain_words_keep_symbols_that_style_nothing() {
        for s in [
            "E=mc2",
            "https://ex.org/?id=5&p=2",
            "~/Documents",
            "2*3 = 6",
            "a == b",
            "https://ex.org/un_nom_long*",
            "x ** y",
        ] {
            assert_eq!(plain(s), s);
        }
        assert_eq!(plain("**E=mc2** et ==ça== avec `a*b`"), "E=mc2 et ça avec a*b");
        assert_eq!(plain("[le site](https://ex.org) et [[Ma note]]"), "le site et Ma note");
    }

    #[test]
    fn spans_keep_styles_and_links() {
        let sp = spans("a **b** [c](https://x.org/_(y)) https://z.org ![](p.png)");
        assert_eq!(sp[1], Span { text: "b".into(), bold: true, ..Default::default() });
        assert_eq!(sp[3], Span { text: "c".into(), link: Some("https://x.org/_(y)".into()), ..Default::default() });
        assert!(sp.iter().any(|s| s.text == "https://z.org" && s.link.as_deref() == Some("https://z.org")));
        assert!(sp.iter().any(|s| s.text == "p.png" && s.link.is_none()));
    }
}
