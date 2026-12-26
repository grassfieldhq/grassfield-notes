//! Markdown tables: read from the lines of a note, moved in with the Tab key, laid out for
//! the exports and the editor.
//!
//! ```text
//! | Poste | Montant |
//! |-------|--------:|
//! | Loyer |     250 |
//! ```

use crate::inline::{Fences, LineKind};
use crate::markdown::{plain, spans, Span};
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

/// A table, its cells as written (their own Markdown kept). Every row has at least as many
/// cells as there are columns; the ones past them are in no column, and `at` leaves them out.
#[derive(Clone, Debug, PartialEq)]
pub struct Table {
    pub align: Vec<Align>,
    /// the head first
    pub rows: Vec<Vec<String>>,
}

/// The bars that part a line into cells, as places in it — an empty one at an end that has
/// no bar. None: no cell line. A `\|` and a bar inside `code` part nothing.
fn bars(line: &str) -> Option<Vec<Range<usize>>> {
    let end = line.trim_end().len();
    let start = line.len() - line.trim_start().len();
    let find = |heed_code: bool| {
        let (mut escaped, mut code) = (false, false);
        let mut found = Vec::new();
        for (i, c) in line[..end].char_indices() {
            match c {
                _ if escaped => escaped = false,
                '\\' => escaped = true,
                '`' if heed_code => code = !code,
                '|' if !code => found.push(i..i + 1),
                _ => {}
            }
        }
        (found, code)
    };
    // (a ` that never closes is a character like another)
    let mut bars = match find(true) {
        (_, true) => find(false).0,
        (found, _) => found,
    };
    if bars.first()?.start != start {
        bars.insert(0, start..start);
    }
    if bars.last()?.end != end {
        bars.push(end..end);
    }
    (bars.len() > 1).then_some(bars)
}

/// The cells of a line, as places in it, without the space around them.
pub fn cells(line: &str) -> Option<Vec<Range<usize>>> {
    let bars = bars(line)?;
    let cell = |w: &[Range<usize>]| {
        let (a, b) = (w[0].end, w[1].start);
        let s = &line[a..b];
        // (an empty cell is the place after its first space)
        if s.trim().is_empty() {
            let at = a + s.chars().next().map_or(0, char::len_utf8);
            return at..at;
        }
        let left = a + (s.len() - s.trim_start().len());
        left..left + s.trim().len()
    };
    Some(bars.windows(2).map(cell).collect())
}

/// The words of a line between bars, for a note's preview: "" for the line under a head,
/// None for a line that does not start with a bar.
pub fn words(line: &str) -> Option<String> {
    if !line.trim_start().starts_with('|') {
        return None;
    }
    if rule(line).is_some() {
        return Some(String::new());
    }
    let words: Vec<String> =
        cells(line)?.into_iter().map(|c| Table::words(&line[c])).filter(|w| !w.is_empty()).collect();
    Some(words.join(" · "))
}

/// A line cut for drawing: each bar, and each cell with the space around it, in order.
pub struct Cut {
    pub bars: Vec<Range<usize>>,
    pub cells: Vec<Range<usize>>,
}

pub fn cut(line: &str) -> Option<Cut> {
    let bars = bars(line)?;
    let cells = bars.windows(2).map(|w| w[0].end..w[1].start).collect();
    Some(Cut { bars, cells })
}

/// The line under the head: `|---|:--:|--:|`.
fn rule(line: &str) -> Option<Vec<Align>> {
    cells(line)?
        .into_iter()
        .map(|c| {
            let s = &line[c];
            let dashes = s.trim_start_matches(':').trim_end_matches(':');
            if dashes.is_empty() || !dashes.bytes().all(|b| b == b'-') || s.len() > dashes.len() + 2 {
                return None;
            }
            Some(match (s.starts_with(':'), s.ends_with(':')) {
                (true, true) => Align::Center,
                (false, true) => Align::Right,
                _ => Align::Left,
            })
        })
        .collect()
}

/// The table whose head is `lines[i]`, as it is shown, and how many lines it takes.
pub fn at(lines: &[&str], i: usize) -> Option<(Table, usize)> {
    let (mut table, n) = whole(lines, i)?;
    let columns = table.align.len();
    table.rows.iter_mut().for_each(|r| r.truncate(columns));
    Some((table, n))
}

/// The same with every cell that was written, the ones past the last column too: a table is
/// written again from this, or what stands there would be erased.
fn whole(lines: &[&str], i: usize) -> Option<(Table, usize)> {
    if !lines.get(i)?.contains('|') {
        return None;
    }
    let align = rule(lines.get(i + 1)?)?;
    let row = |l: &str| Some(cells(l)?.into_iter().map(|c| l[c].to_string()).collect::<Vec<_>>());
    let head = row(lines[i])?;
    if head.len() != align.len() {
        return None;
    }
    let mut rows = vec![head];
    for l in &lines[i + 2..] {
        if l.trim().is_empty() || Fences::default().feed(l) == LineKind::Fence {
            break;
        }
        let Some(mut r) = row(l) else { break };
        r.resize(r.len().max(align.len()), String::new());
        rows.push(r);
    }
    let n = rows.len() + 1;
    Some((Table { align, rows }, n))
}

fn width(s: &str) -> usize {
    s.chars().count()
}

impl Table {
    fn widths(&self) -> Vec<usize> {
        (0..self.align.len()).map(|k| self.rows.iter().map(|r| width(&r[k])).max().unwrap_or(0)).collect()
    }

    /// The table written with its columns in line.
    pub fn to_markdown(&self) -> String {
        let widths: Vec<usize> = self.widths().into_iter().map(|w| w.max(3)).collect();
        let mut out = String::new();
        for (n, row) in self.rows.iter().enumerate() {
            for ((cell, align), w) in row.iter().zip(&self.align).zip(&widths) {
                out.push_str("| ");
                out.push_str(&pad(cell, *align, *w));
                out.push(' ');
            }
            for cell in row.iter().skip(self.align.len()) {
                out.push_str(&format!("| {cell} "));
            }
            out.push_str("|\n");
            if n == 0 {
                for (align, w) in self.align.iter().zip(&widths) {
                    let (a, b) = match align {
                        Align::Left => ('-', '-'),
                        Align::Center => (':', ':'),
                        Align::Right => ('-', ':'),
                    };
                    out.push_str(&format!("|{a}{}{b}", "-".repeat(*w)));
                }
                out.push_str("|\n");
            }
        }
        out.pop();
        out
    }

    /// Plain text: columns set apart by spaces, a line under the head.
    pub fn to_text(&self) -> String {
        let clean = Table {
            align: self.align.clone(),
            rows: self.rows.iter().map(|r| r.iter().map(|c| Self::words(c)).collect()).collect(),
        };
        let widths = clean.widths();
        let line = |row: &[String]| {
            let cells: Vec<String> =
                row.iter().zip(&clean.align).zip(&widths).map(|((c, a), w)| pad(c, *a, *w)).collect();
            cells.join("  ").trim_end().to_string()
        };
        let mut out = vec![line(&clean.rows[0]), widths.iter().map(|w| "-".repeat(*w)).collect::<Vec<_>>().join("  ")];
        out.extend(clean.rows[1..].iter().map(|r| line(r)));
        out.join("\n")
    }

    /// The words of a cell, without its Markdown.
    pub fn words(cell: &str) -> String {
        plain(&cell.replace("\\|", "|"))
    }

    /// The words of a cell with their style.
    pub fn spans(cell: &str) -> Vec<Span> {
        spans(&cell.replace("\\|", "|"))
    }
}

fn pad(s: &str, align: Align, w: usize) -> String {
    let free = w.saturating_sub(width(s));
    let before = match align {
        Align::Left => 0,
        Align::Center => free / 2,
        Align::Right => free,
    };
    format!("{}{s}{}", " ".repeat(before), " ".repeat(free - before))
}

/// A change to the text: what is replaced, by what, and what is selected afterwards (in
/// characters of the new text).
#[derive(Debug, PartialEq)]
pub struct Edit {
    pub range: Range<usize>,
    pub insert: String,
    pub select: (usize, usize),
}

/// The table around the byte `at` of `text`: the bytes it takes, itself, and the row (0 is
/// the head) and column of that place.
fn around(text: &str, at: usize) -> Option<(Range<usize>, Table, usize, usize)> {
    let line_of = text[..at].matches('\n').count();
    let lines: Vec<&str> = text.split('\n').collect();
    let mut i = 0;
    let mut start = 0;
    let mut fences = Fences::default();
    while i <= line_of {
        let found = if fences.feed(lines[i]) == LineKind::Text { whole(&lines, i) } else { None };
        let n = found.as_ref().map_or(1, |(_, n)| *n);
        let bytes: usize = lines[i..i + n].iter().map(|l| l.len() + 1).sum();
        if let (Some((table, _)), true) = (found, line_of < i + n) {
            let row = line_of - i;
            let from = start + lines[i..line_of].iter().map(|l| l.len() + 1).sum::<usize>();
            let places = cells(lines[line_of])?;
            let here = at - from;
            let column = places.iter().rposition(|c| c.start <= here).unwrap_or(0).min(table.align.len() - 1);
            return Some((start..start + bytes - 1, table, row.saturating_sub(usize::from(row > 0)), column));
        }
        start += bytes;
        i += n;
    }
    None
}

/// The Tab key (`back`: with Shift) at the character `caret`: inside a table, its columns
/// are put in line and the next cell is selected; after the last one, a new row begins.
pub fn tab(text: &str, caret: usize, back: bool) -> Option<Edit> {
    let byte = text.char_indices().nth(caret).map_or(text.len(), |(b, _)| b);
    let (range, mut table, mut row, mut column) = around(text, byte)?;
    let columns = table.align.len();
    if back {
        if (row, column) == (0, 0) {
            return None;
        }
        (row, column) = if column == 0 { (row - 1, columns - 1) } else { (row, column - 1) };
    } else {
        (row, column) = if column + 1 == columns { (row + 1, 0) } else { (row, column + 1) };
        if row == table.rows.len() {
            table.rows.push(vec![String::new(); columns]);
        }
    }
    let insert = table.to_markdown();
    let select = place(&insert, row, column, text[..range.start].chars().count());
    Some(Edit { range, insert, select })
}

/// Where the cell of a written table is, in characters, `before` of them standing before it.
fn place(written: &str, row: usize, column: usize, before: usize) -> (usize, usize) {
    let nth = row + usize::from(row > 0);
    let from: usize = written.split('\n').take(nth).map(|l| l.len() + 1).sum();
    let line = written.split('\n').nth(nth).unwrap_or("");
    let cell = cells(line).and_then(|c| c.get(column).cloned()).unwrap_or(0..0);
    let chars = |to: usize| before + written[..from + to].chars().count();
    (chars(cell.start), chars(cell.end))
}

/// A new table put at the character `caret`, on lines of its own, its first head selected.
/// `heads`: the words of the head, one per column.
pub fn insert(text: &str, caret: usize, heads: &[&str]) -> Edit {
    let byte = text.char_indices().nth(caret).map_or(text.len(), |(b, _)| b);
    let mut rows = vec![heads.iter().map(|h| h.to_string()).collect::<Vec<_>>()];
    rows.resize(3, vec![String::new(); heads.len()]);
    let table = Table { align: vec![Align::Left; heads.len()], rows }.to_markdown();
    // (after the line of the caret, set apart from it by an empty line)
    let line_start = text[..byte].rfind('\n').map_or(0, |i| i + 1);
    let line_end = text[byte..].find('\n').map_or(text.len(), |i| byte + i);
    let (at, before) = if text[line_start..line_end].trim().is_empty() {
        let apart = text[..line_start].trim_end_matches(' ').ends_with("\n\n") || line_start == 0;
        (line_start..line_end, if apart { "" } else { "\n" })
    } else {
        (line_end..line_end, "\n\n")
    };
    let select = place(&table, 0, 0, text[..at.start].chars().count() + before.len());
    Edit { range: at, insert: format!("{before}{table}\n"), select }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RENT: &str = "| Poste | Montant |\n|---|--:|\n| Loyer | 250 |\n| Électricité \\| gaz | `1|2` |";

    fn read(text: &str) -> Option<(Table, usize)> {
        at(&text.lines().collect::<Vec<_>>(), 0)
    }

    #[test]
    fn tables_are_read_as_written() {
        let (t, n) = read(RENT).unwrap();
        assert_eq!((n, &t.align[..]), (4, &[Align::Left, Align::Right][..]));
        assert_eq!(t.rows[1], ["Loyer", "250"]);
        assert_eq!(t.rows[2], ["Électricité \\| gaz", "`1|2`"]);
        // without the outer bars, with too few cells, ended by an empty line
        let (t, n) = read("a | b\n-|-\n1 | 2 | 3\n| 4\n\n| no |").unwrap();
        assert_eq!((n, t.rows.len()), (4, 3));
        assert_eq!((&t.rows[1][..], &t.rows[2][..]), (&["1".into(), "2".into()][..], &["4".into(), String::new()][..]));
        // not tables
        for no in ["| a | b |\n| c | d |", "a\n---", "| a | b |\n|---|", "|a|b|\n|--x|--|", "a | b"] {
            assert_eq!(read(no), None, "{no}");
        }
    }

    #[test]
    fn a_preview_has_the_words_and_not_the_bars() {
        assert_eq!(words("| Loyer **cher** | 250 |").as_deref(), Some("Loyer cher · 250"));
        assert_eq!((words("|---|--:|").as_deref(), words("| | |").as_deref()), (Some(""), Some("")));
        assert_eq!((words("a | b"), words("texte")), (None, None));
    }

    #[test]
    fn columns_are_put_in_line() {
        let (t, _) = read(RENT).unwrap();
        assert_eq!(
            t.to_markdown(),
            "| Poste              | Montant |\n|--------------------|--------:|\n| Loyer              |     250 |\n| Électricité \\| gaz |   `1|2` |"
        );
        // written again, the same table
        assert_eq!(read(&t.to_markdown()).unwrap().0, t);
        let text = t.to_text();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[1], "-----------------  -------");
        assert_eq!((lines[2], lines[3]), ("Loyer                  250", "Électricité | gaz      1|2"));
    }

    #[test]
    fn the_tab_key_goes_from_cell_to_cell() {
        let text = format!("# É\n\n{RENT}\nfin");
        let caret = |t: &str, s: &str| t[..t.find(s).unwrap()].chars().count();
        let selected = |e: &Edit| {
            let mut t = text.clone();
            t.replace_range(e.range.clone(), &e.insert);
            (t.chars().skip(e.select.0).take(e.select.1 - e.select.0).collect::<String>(), t)
        };
        let e = tab(&text, caret(&text, "Poste"), false).unwrap();
        assert_eq!(selected(&e).0, "Montant");
        let e = tab(&text, caret(&text, "Montant"), false).unwrap();
        assert_eq!(selected(&e).0, "Loyer");
        let e = tab(&text, caret(&text, "Loyer"), true).unwrap();
        assert_eq!(selected(&e).0, "Montant");
        // after the last cell: a new row, and the text after the table is untouched
        let e = tab(&text, caret(&text, "`1|2`"), false).unwrap();
        let (cell, all) = selected(&e);
        assert_eq!((cell.as_str(), all.lines().count(), all.lines().last()), ("", 8, Some("fin")));
        assert!(tab(&text, 0, false).is_none() && tab(&text, caret(&text, "fin"), false).is_none());
        assert!(tab(&text, caret(&text, "Poste"), true).is_none());
        // in a code block, Tab is a tab
        for (open, close) in [("```", "```"), ("~~~", "~~~"), ("````md\n```", "````")] {
            let code = format!("{open}\n{RENT}\n{close}\n\n{RENT}");
            assert!(tab(&code, caret(&code, "Loyer"), false).is_none(), "{open}");
            let after = code[..code.rfind("Loyer").unwrap()].chars().count();
            assert!(tab(&code, after, false).is_some_and(|e| code[..e.range.start].ends_with("\n\n")), "{open}");
        }
    }

    /// Tab writes the whole table again: every word that was in its lines is still there,
    /// past the last column too, however often it is pressed.
    #[test]
    fn the_tab_key_erases_no_text() {
        let text =
            "| a | b |\n|---|---|\n| 1 | 2 | trois | `4|5` |\n| 6 |\n| 7 | 8 | | neuf\nun | mot | de plus\n\nfin";
        let rows = |t: &str| -> Vec<Vec<String>> {
            let lines: Vec<&str> = t.lines().collect();
            whole(&lines, 0).unwrap().0.rows
        };
        for back in [false, true] {
            let (mut now, mut at) = (text.to_string(), text.find('2').unwrap());
            for _ in 0..5 {
                let e = tab(&now, at, back).unwrap();
                now.replace_range(e.range, &e.insert);
                at = e.select.0;
                assert_eq!(rows(&now)[..5], rows(text)[..], "{now}");
                assert!(now.ends_with("|\n\nfin"), "{now}");
                if at == 2 {
                    break;
                }
            }
        }
        assert_eq!(rows(text)[1], ["1", "2", "trois", "`4|5`"]);
        assert_eq!(rows(text)[3], ["7", "8", "", "neuf"]);
        // on screen and in the exports, the columns are those of the head
        assert!(read(text).unwrap().0.rows.iter().all(|r| r.len() == 2));
        // from a cell past the last column too
        let e = tab(text, text.find("trois").unwrap(), false).unwrap();
        assert!(e.insert.contains("| 1   | 2   | trois | `4|5` |\n| 6   |     |\n"), "{}", e.insert);
    }

    #[test]
    fn a_new_table_stands_on_its_own_lines() {
        let e = insert("Titre", 2, &["Colonne 1", "Colonne 2"]);
        assert!(e.range == (5..5) && e.insert.starts_with("\n\n| Colonne 1 |"), "{e:?}");
        let mut text = "Titre".to_string();
        text.replace_range(e.range, &e.insert);
        assert_eq!(text.chars().skip(e.select.0).take(e.select.1 - e.select.0).collect::<String>(), "Colonne 1");
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(at(&lines, 2).unwrap().0.rows.len(), 3);
        assert_eq!(insert("a\n\n", 3, &["x"]).insert.lines().next(), Some("| x   |"));
    }
}
