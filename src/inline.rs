//! What a line of Markdown is made of: code blocks, code spans and links. Shared by the
//! styling on screen, the tags, the links to follow and the exports, so that they all
//! read a text the same way.

/// What a line is with regard to code blocks.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LineKind {
    /// ordinary Markdown
    Text,
    /// the line that opens or closes a code block
    Fence,
    /// a line inside a code block, shown as it is
    Code,
}

/// Follows code blocks (``` or ~~~) from line to line.
#[derive(Clone, Copy, Default, Debug)]
pub struct Fences {
    open: Option<(char, usize)>,
}

impl Fences {
    /// Read the next line of the text.
    pub fn feed(&mut self, line: &str) -> LineKind {
        let t = line.trim();
        let c = t.chars().next().unwrap_or(' ');
        let run = if c == '`' || c == '~' { t.chars().take_while(|x| *x == c).count() } else { 0 };
        match self.open {
            None => {
                // "```code```" on one line is not a block
                if run >= 3 && !(c == '`' && t[run..].contains('`')) {
                    self.open = Some((c, run));
                    LineKind::Fence
                } else {
                    LineKind::Text
                }
            }
            Some((oc, olen)) => {
                if c == oc && run >= olen && t.len() == run {
                    self.open = None;
                    LineKind::Fence
                } else {
                    LineKind::Code
                }
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LinkKind {
    /// `[[Title]]`
    Wiki,
    /// `[text](target)`
    Markdown,
    /// `![caption](file)` in the middle of a line
    Picture,
    /// `https://…` written as it is
    Url,
}

/// A link in a line; positions are byte offsets.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Link {
    pub kind: LinkKind,
    pub start: usize,
    pub end: usize,
    /// the part shown to the reader
    pub text: (usize, usize),
    pub target: String,
}

/// The code spans and links of a line, in order.
#[derive(Clone, Default, Debug)]
pub struct Parts {
    /// code spans, backticks included
    pub code: Vec<(usize, usize)>,
    pub links: Vec<Link>,
}

/// For every index `i`, the first index `j >= i` where `hit(j)` holds (`n` when none).
/// Lets each search jump straight to its answer, so a line is read in linear time.
pub fn next_index(n: usize, hit: impl Fn(usize) -> bool) -> Vec<usize> {
    let mut next = vec![n; n + 1];
    for i in (0..n).rev() {
        next[i] = if hit(i) { i } else { next[i + 1] };
    }
    next
}

/// The address in `(…)`, without its angle brackets or title.
fn clean_target(s: &str) -> String {
    let s = s.trim();
    if let Some(inner) = s.strip_prefix('<') {
        if let Some(e) = inner.find('>') {
            return inner[..e].to_string();
        }
    }
    s.split(" \"").next().unwrap_or(s).trim().to_string()
}

/// Read a line, in linear time whatever it holds.
pub fn parts(line: &str) -> Parts {
    let mut out = Parts::default();
    let has_url = line.contains("://");
    if !line.contains('`') && !line.contains('[') && !has_url {
        return out;
    }
    let chars: Vec<(usize, char)> = line.char_indices().collect();
    let n = chars.len();
    let byte = |i: usize| if i < n { chars[i].0 } else { line.len() };
    let is = |i: usize, c: char| i < n && chars[i].1 == c;
    let mut taken = vec![false; n];

    // code spans
    let next_tick = next_index(n, |j| chars[j].1 == '`');
    let mut i = 0;
    while i < n {
        if chars[i].1 == '`' {
            let j = next_tick[i + 1];
            if j < n {
                taken[i..=j].fill(true);
                out.code.push((byte(i), byte(j + 1)));
                i = j + 1;
                continue;
            }
        }
        i += 1;
    }
    // [[Title]]
    let next_close = next_index(n, |j| is(j, ']') && is(j + 1, ']'));
    i = 0;
    while i + 1 < n {
        if !taken[i] && is(i, '[') && is(i + 1, '[') {
            let j = next_close[i + 2];
            if j + 1 < n {
                taken[i..=j + 1].fill(true);
                let text = (byte(i + 2), byte(j));
                out.links.push(Link {
                    kind: LinkKind::Wiki,
                    start: byte(i),
                    end: byte(j + 2),
                    text,
                    target: line[text.0..text.1].trim().to_string(),
                });
                i = j + 2;
                continue;
            }
        }
        i += 1;
    }
    // [text](target): the target may hold balanced parentheses
    let next_bracket = next_index(n, |j| chars[j].1 == ']');
    let next_paren = next_index(n, |j| chars[j].1 == ')');
    let next_angle = next_index(n, |j| chars[j].1 == '>' && is(j + 1, ')'));
    let mut partner = vec![n; n];
    let mut stack = Vec::new();
    for (k, (_, c)) in chars.iter().enumerate() {
        match c {
            '(' => stack.push(k),
            ')' => {
                if let Some(o) = stack.pop() {
                    partner[o] = k;
                }
            }
            _ => {}
        }
    }
    i = 0;
    while i < n {
        if !taken[i] && chars[i].1 == '[' {
            let j = next_bracket[i + 1];
            if is(j + 1, '(') {
                let k = if is(j + 2, '<') && next_angle[j + 2] < n {
                    next_angle[j + 2] + 1
                } else if partner[j + 1] < n {
                    partner[j + 1]
                } else {
                    next_paren[(j + 2).min(n)]
                };
                if k < n {
                    let picture = i > 0 && is(i - 1, '!') && !taken[i - 1];
                    let first = if picture { i - 1 } else { i };
                    taken[first..=k].fill(true);
                    out.links.push(Link {
                        kind: if picture { LinkKind::Picture } else { LinkKind::Markdown },
                        start: byte(first),
                        end: byte(k + 1),
                        text: (byte(i + 1), byte(j)),
                        target: clean_target(&line[byte(j + 2)..byte(k)]),
                    });
                    i = k + 1;
                    continue;
                }
            }
        }
        i += 1;
    }
    // addresses written as they are
    if has_url {
        for scheme in ["https://", "http://"] {
            let mut start = 0;
            while let Some(p) = line[start..].find(scheme) {
                let s = start + p;
                let e = url_end(line, s);
                let si = chars.partition_point(|(b, _)| *b < s);
                if si < n && !taken[si] {
                    let ei = chars.partition_point(|(b, _)| *b < e);
                    taken[si..ei].fill(true);
                    out.links.push(Link {
                        kind: LinkKind::Url,
                        start: s,
                        end: e,
                        text: (s, e),
                        target: line[s..e].to_string(),
                    });
                }
                start = e.max(s + scheme.len());
            }
        }
    }
    out.links.sort_by_key(|l| l.start);
    out
}

/// Where an address starting at `s` ends: at a space or a quote, without the punctuation
/// that follows it, and with a closing parenthesis only when it was opened inside.
fn url_end(line: &str, s: usize) -> usize {
    let rest = &line[s..];
    let stop = rest.find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '`')).unwrap_or(rest.len());
    let url = &rest[..stop];
    let mut open = url.matches('(').count() as i64 - url.matches(')').count() as i64;
    let mut end = url.len();
    while let Some(c) = url[..end].chars().next_back() {
        match c {
            '.' | ',' | ';' | ':' | '!' | '?' | '\'' | '*' | '’' | '»' | ']' => {}
            ')' if open < 0 => open += 1,
            _ => break,
        }
        end -= c.len_utf8();
    }
    s + end
}

/// The link under a byte offset of `text` (which may have many lines), and the kind of
/// line it is on is ordinary text (links in code blocks are not followed).
pub fn link_at(text: &str, at: usize) -> Option<Link> {
    let at = at.min(text.len());
    let start = text[..at].rfind('\n').map(|x| x + 1).unwrap_or(0);
    let end = text[at..].find('\n').map(|x| at + x).unwrap_or(text.len());
    let mut fences = Fences::default();
    for l in text[..start].lines() {
        fences.feed(l);
    }
    if fences.feed(&text[start..end]) != LineKind::Text {
        return None;
    }
    let off = at - start;
    parts(&text[start..end]).links.into_iter().find(|l| off >= l.start && off <= l.end)
}

/// Decode "%C3%A9" and "%20" in an address written in a document. Anything that is not a
/// valid escape, or does not decode to UTF-8, is left as it is.
pub fn percent_decode(s: &str) -> String {
    if !s.contains('%') {
        return s.to_string();
    }
    let b = s.as_bytes();
    let hex = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                out.push(h * 16 + l);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_string())
}

/// Write a file name as a link target: only what would break the link is escaped.
pub fn percent_encode(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for c in name.chars() {
        match c {
            ' ' | '%' | '(' | ')' | '<' | '>' | '#' | '"' => out.push_str(&format!("%{:02X}", c as u32)),
            _ => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn targets(line: &str) -> Vec<String> {
        parts(line).links.into_iter().map(|l| l.target).collect()
    }

    #[test]
    fn code_blocks_open_and_close() {
        use LineKind::*;
        let kinds = |t: &str| {
            let mut f = Fences::default();
            t.lines().map(|l| f.feed(l)).collect::<Vec<_>>()
        };
        assert_eq!(kinds("a\n```rust\nb\n```\nc"), [Text, Fence, Code, Fence, Text]);
        assert_eq!(kinds("~~~\n```\n~~~~\nc"), [Fence, Code, Fence, Text]);
        assert_eq!(kinds("```a```\nb"), [Text, Text]);
        assert_eq!(kinds("````\n```\n````\nb"), [Fence, Code, Fence, Text]);
    }

    #[test]
    fn links_are_read_whole() {
        assert_eq!(targets("voir [[Ma note]] et [ici](a.md)"), ["Ma note", "a.md"]);
        assert_eq!(
            targets("[w](https://fr.wikipedia.org/wiki/Foo_(bar)) fin"),
            ["https://fr.wikipedia.org/wiki/Foo_(bar)"]
        );
        assert_eq!(targets("(voir https://ex.org/a_(b))."), ["https://ex.org/a_(b)"]);
        assert_eq!(targets("(https://ex.org/a)"), ["https://ex.org/a"]);
        assert_eq!(targets("lien https://ex.org/a?b=1&c=2, puis"), ["https://ex.org/a?b=1&c=2"]);
        assert_eq!(targets("`https://ex.org` et `[[x]]`"), Vec::<String>::new());
        assert_eq!(targets("[a](<mon image (1.png>)"), ["mon image (1.png"]);
        assert_eq!(targets("[a](b.md \"titre\")"), ["b.md"]);
        assert_eq!(parts("texte ![p](x.png) fin").links[0].kind, LinkKind::Picture);
    }

    #[test]
    fn links_in_code_are_not_followed() {
        let t = "```\n[[Note]]\n```\n[[Autre]]";
        assert_eq!(link_at(t, 6), None);
        assert_eq!(link_at(t, 20).unwrap().target, "Autre");
    }

    #[test]
    fn escapes_go_both_ways() {
        assert_eq!(percent_decode("caf%C3%A9%20noir.md"), "café noir.md");
        assert_eq!(percent_decode("100%.md"), "100%.md");
        assert_eq!(percent_decode("%ZZ%4"), "%ZZ%4");
        assert_eq!(percent_decode("%FF"), "%FF");
        for name in ["photo (1).png", "café noir #2.md", "50% \"x\".png"] {
            assert_eq!(percent_decode(&percent_encode(name)), name);
        }
    }
}
