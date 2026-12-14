//! Lightweight Markdown syntax highlighting and text search.
//! No parser dependency: a line-by-line scanner that is good enough to
//! colour headings, emphasis, code, links, lists, quotes and checkboxes.

use eframe::egui::{
    Color32, FontId, Stroke,
    text::{LayoutJob, TextFormat},
};
use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};

/// Editor colours for one theme.
pub struct Palette {
    text: Color32,
    heading: Color32,
    bold: Color32,
    italic: Color32,
    code: Color32,
    link: Color32,
    marker: Color32,
    muted: Color32,
    code_bg: Color32,
    match_bg: Color32,
    current_bg: Color32,
}

/// One Dark-ish colours.
const DARK: Palette = Palette {
    text: Color32::from_rgb(220, 223, 228),
    heading: Color32::from_rgb(97, 175, 239),
    bold: Color32::from_rgb(229, 192, 123),
    italic: Color32::from_rgb(198, 120, 221),
    code: Color32::from_rgb(152, 195, 121),
    link: Color32::from_rgb(86, 182, 194),
    marker: Color32::from_rgb(224, 108, 117),
    muted: Color32::from_rgb(140, 146, 156),
    code_bg: Color32::from_rgba_premultiplied(18, 18, 18, 40),
    match_bg: Color32::from_rgba_premultiplied(90, 75, 20, 140),
    current_bg: Color32::from_rgba_premultiplied(150, 110, 0, 200),
};

/// One Light-ish colours, dark enough to read on white.
const LIGHT: Palette = Palette {
    text: Color32::from_rgb(36, 41, 47),
    heading: Color32::from_rgb(9, 105, 218),
    bold: Color32::from_rgb(154, 103, 0),
    italic: Color32::from_rgb(166, 38, 164),
    code: Color32::from_rgb(26, 127, 55),
    link: Color32::from_rgb(1, 132, 188),
    marker: Color32::from_rgb(207, 34, 46),
    muted: Color32::from_rgb(110, 119, 129),
    code_bg: Color32::from_rgba_premultiplied(0, 0, 0, 14),
    match_bg: Color32::from_rgba_premultiplied(200, 170, 40, 110),
    current_bg: Color32::from_rgba_premultiplied(230, 140, 0, 170),
};

static LIGHT_THEME: AtomicBool = AtomicBool::new(false);

/// Switch the editor colours to match the app's theme.
pub fn set_light(light: bool) {
    LIGHT_THEME.store(light, Ordering::Relaxed);
}

fn pal() -> &'static Palette {
    if LIGHT_THEME.load(Ordering::Relaxed) { &LIGHT } else { &DARK }
}

/// Build a coloured layout for `text`.
/// `matches` are byte ranges to highlight as search results (sorted, non-overlapping);
/// `current` is the byte range of the active search result, if any.
pub fn layout(
    text: &str,
    font_size: f32,
    wrap_width: f32,
    matches: &[Range<usize>],
    current: Option<&Range<usize>>,
    format: crate::formats::Format,
) -> LayoutJob {
    let base = TextFormat {
        font_id: FontId::monospace(font_size),
        color: pal().text,
        ..Default::default()
    };
    use crate::formats::Format;
    let spans = match format {
        Format::Markdown => highlight(text, &base),
        Format::Tex => highlight_tex(text, &base),
        Format::Plain => vec![(0..text.len(), base.clone())],
    };

    let mut job = LayoutJob::default();
    job.wrap.max_width = wrap_width;
    if text.is_empty() {
        job.append("", 0.0, base);
        return job;
    }

    // Split spans at search-match boundaries and give matches a background.
    let mut m = 0;
    for (range, format) in spans {
        let mut pos = range.start;
        while pos < range.end {
            while m < matches.len() && matches[m].end <= pos {
                m += 1;
            }
            let (end, fmt) = match matches.get(m) {
                Some(hit) if hit.start <= pos => {
                    let bg = if current == Some(hit) { pal().current_bg } else { pal().match_bg };
                    (hit.end.min(range.end), TextFormat { background: bg, ..format.clone() })
                }
                Some(hit) if hit.start < range.end => (hit.start, format.clone()),
                _ => (range.end, format.clone()),
            };
            job.append(&text[pos..end], 0.0, fmt);
            pos = end;
        }
    }
    job
}

/// LaTeX colours: \commands, section titles, \begin/\end, maths and % comments.
/// Like `highlight`, the ranges cover all of `text`.
fn highlight_tex(text: &str, base: &TextFormat) -> Vec<(Range<usize>, TextFormat)> {
    let with = |color: Color32| TextFormat { color, ..base.clone() };
    let mut out: Vec<(Range<usize>, TextFormat)> = Vec::new();
    let mut seg = |start: usize, end: usize, fmt: TextFormat| {
        if start < end {
            out.push((start..end, fmt));
        }
    };
    let b = text.as_bytes();
    // Only ASCII positions are ever cut at, so every range is on a char boundary.
    let group_end = |from: usize| {
        if b.get(from) != Some(&b'{') {
            return from;
        }
        let mut depth = 0;
        for (k, &c) in b.iter().enumerate().skip(from) {
            match c {
                b'{' => depth += 1,
                b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        return k + 1;
                    }
                }
                b'\n' if b.get(k + 1) == Some(&b'\n') => return k,
                _ => {}
            }
        }
        b.len()
    };
    let (mut i, mut plain) = (0, 0);
    let mut maths: Option<(&[u8], usize)> = None;
    while i < b.len() {
        if let Some((close, start)) = maths {
            if b[i..].starts_with(close) {
                i += close.len();
                seg(start, i, with(pal().code));
                plain = i;
                maths = None;
            } else {
                i += if b[i] == b'\\' && b.get(i + 1).is_some_and(u8::is_ascii) { 2 } else { 1 };
            }
            continue;
        }
        match b[i] {
            b'%' => {
                seg(plain, i, base.clone());
                let end = text[i..].find('\n').map_or(b.len(), |n| i + n);
                seg(i, end, TextFormat { color: pal().muted, italics: true, ..base.clone() });
                i = end;
                plain = i;
            }
            b'$' => {
                seg(plain, i, base.clone());
                let close: &[u8] = if b[i..].starts_with(b"$$") { b"$$" } else { b"$" };
                maths = Some((close, i));
                i += close.len();
            }
            b'\\' => {
                seg(plain, i, base.clone());
                let start = i;
                match b.get(i + 1) {
                    Some(b'[') => {
                        maths = Some((b"\\]", i));
                        i += 2;
                        continue;
                    }
                    Some(b'(') => {
                        maths = Some((b"\\)", i));
                        i += 2;
                        continue;
                    }
                    Some(c) if c.is_ascii_alphabetic() => {
                        i += 1;
                        while b.get(i).is_some_and(u8::is_ascii_alphabetic) {
                            i += 1;
                        }
                        if b.get(i) == Some(&b'*') {
                            i += 1;
                        }
                        let name = text[start + 1..i].trim_end_matches('*');
                        if matches!(name, "part" | "chapter" | "section" | "subsection" | "subsubsection" | "title") {
                            i = group_end(i);
                            let mut fmt = with(pal().heading);
                            fmt.font_id.size = base.font_id.size * if name == "subsubsection" { 1.0 } else { 1.12 };
                            seg(start, i, fmt);
                        } else if matches!(name, "begin" | "end") {
                            i = group_end(i);
                            seg(start, i, with(pal().marker));
                        } else {
                            seg(start, i, with(pal().link));
                        }
                    }
                    // An escaped character like \% or \\ (or a lone \ at the end).
                    Some(c) if c.is_ascii() => {
                        i += 2;
                        seg(start, i, with(pal().link));
                    }
                    _ => {
                        i += 1;
                        seg(start, i, base.clone());
                    }
                }
                plain = i;
            }
            b'{' | b'}' => {
                seg(plain, i, base.clone());
                seg(i, i + 1, with(pal().muted));
                i += 1;
                plain = i;
            }
            _ => i += 1,
        }
    }
    match maths {
        Some((_, start)) => seg(start, b.len(), with(pal().code)),
        None => seg(plain, b.len(), base.clone()),
    }
    out
}

/// Split `text` into contiguous, styled byte ranges covering all of it.
fn highlight(text: &str, base: &TextFormat) -> Vec<(Range<usize>, TextFormat)> {
    let with = |color: Color32| TextFormat { color, ..base.clone() };
    let mut out: Vec<(Range<usize>, TextFormat)> = Vec::new();
    let mut push = |start: usize, end: usize, fmt: TextFormat| {
        if start < end {
            out.push((start..end, fmt));
        }
    };

    let mut in_fence = false;
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        let line_start = offset;
        offset += line.len();
        let content = line.trim_end_matches(['\n', '\r']);
        let content_end = line_start + content.len();
        let trimmed = content.trim_start();
        let indent = content.len() - trimmed.len();

        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
            push(line_start, content_end, with(pal().muted));
        } else if in_fence {
            push(line_start, content_end, TextFormat { color: pal().code, background: pal().code_bg, ..base.clone() });
        } else if let Some(level) = heading_level(trimmed) {
            let scale = [1.45, 1.3, 1.15, 1.05, 1.0, 1.0][level - 1];
            let mut fmt = with(pal().heading);
            fmt.font_id.size = base.font_id.size * scale;
            push(line_start, content_end, fmt);
        } else if is_rule(trimmed) {
            push(line_start, content_end, with(pal().muted));
        } else {
            let mut pos = line_start + indent;
            push(line_start, pos, base.clone());
            let mut line_fmt = base.clone();

            if trimmed.starts_with('>') {
                push(pos, pos + 1, with(pal().marker));
                pos += 1;
                line_fmt = TextFormat { color: pal().muted, italics: true, ..base.clone() };
            }
            let rest = &text[pos..content_end];
            if let Some(len) = list_marker(rest) {
                push(pos, pos + len, with(pal().marker));
                pos += len;
                let rest = &text[pos..content_end];
                if ["[ ] ", "[x] ", "[X] "].iter().any(|b| rest.starts_with(b)) {
                    let done = !rest.starts_with("[ ]");
                    push(pos, pos + 3, with(if done { pal().code } else { pal().bold }));
                    pos += 3;
                    if done {
                        line_fmt.strikethrough = Stroke::new(1.0, pal().muted);
                        line_fmt.color = pal().muted;
                    }
                }
            }
            inline(text, pos, content_end, &line_fmt, &mut push);
        }
        // The line ending itself.
        push(content_end, offset, base.clone());
    }
    out
}

/// Style inline Markdown (`code`, **bold**, *italic*, ~~strike~~, [links](url)).
fn inline(
    text: &str,
    start: usize,
    end: usize,
    fmt: &TextFormat,
    push: &mut impl FnMut(usize, usize, TextFormat),
) {
    let s = &text[start..end];
    let mut i = 0;
    let mut plain = 0;
    while i < s.len() {
        let rest = &s[i..];
        let hit = if rest.starts_with('`') {
            rest[1..].find('`').map(|e| (e + 2, TextFormat { color: pal().code, background: pal().code_bg, ..fmt.clone() }))
        } else if rest.starts_with("**") || rest.starts_with("__") {
            let delim = &rest[..2];
            rest[2..].find(delim).filter(|&e| e > 0).map(|e| (e + 4, TextFormat { color: pal().bold, ..fmt.clone() }))
        } else if rest.starts_with("~~") {
            rest[2..].find("~~").filter(|&e| e > 0).map(|e| {
                (e + 4, TextFormat { color: pal().muted, strikethrough: Stroke::new(1.0, pal().muted), ..fmt.clone() })
            })
        } else if rest.starts_with('*') && !rest[1..].starts_with([' ', '*']) {
            rest[1..].find('*').filter(|&e| e > 0).map(|e| (e + 2, TextFormat { color: pal().italic, italics: true, ..fmt.clone() }))
        } else if rest.starts_with('[') {
            rest.find("](").and_then(|mid| {
                rest[mid + 2..].find(')').map(|close| {
                    (mid + 3 + close, TextFormat { color: pal().link, underline: Stroke::new(1.0, pal().link), ..fmt.clone() })
                })
            })
        } else {
            None
        };
        match hit {
            Some((len, span_fmt)) => {
                push(start + plain, start + i, fmt.clone());
                push(start + i, start + i + len, span_fmt);
                i += len;
                plain = i;
            }
            None => i += rest.chars().next().map_or(1, char::len_utf8),
        }
    }
    push(start + plain, end, fmt.clone());
}

fn heading_level(line: &str) -> Option<usize> {
    let hashes = line.bytes().take_while(|&b| b == b'#').count();
    let after = &line[hashes..];
    ((1..=6).contains(&hashes) && (after.is_empty() || after.starts_with(' '))).then_some(hashes)
}

fn is_rule(line: &str) -> bool {
    let chars: Vec<char> = line.chars().filter(|c| !c.is_whitespace()).collect();
    chars.len() >= 3 && ['-', '*', '_'].iter().any(|&m| chars.iter().all(|&c| c == m))
}

/// Byte length of a list marker such as "- ", "* ", "+ " or "12. ".
fn list_marker(s: &str) -> Option<usize> {
    if s.starts_with("- ") || s.starts_with("* ") || s.starts_with("+ ") {
        return Some(2);
    }
    let digits = s.bytes().take_while(u8::is_ascii_digit).count();
    let after = &s[digits..];
    (digits > 0 && (after.starts_with(". ") || after.starts_with(") "))).then_some(digits + 2)
}

/// All non-overlapping occurrences of `query` in `text`, as byte ranges.
pub fn find_all(text: &str, query: &str, match_case: bool) -> Vec<Range<usize>> {
    if query.is_empty() {
        return Vec::new();
    }
    if match_case {
        return text.match_indices(query).map(|(i, m)| i..i + m.len()).collect();
    }
    // Case-insensitive, compared char by char so byte offsets stay exact.
    let hay: Vec<(usize, char)> = text.char_indices().collect();
    let needle: Vec<char> = query.chars().collect();
    let same = |a: char, b: char| a == b || a.to_lowercase().eq(b.to_lowercase());
    let mut out = Vec::new();
    let mut i = 0;
    while i + needle.len() <= hay.len() {
        if needle.iter().enumerate().all(|(j, &c)| same(hay[i + j].1, c)) {
            let end = hay.get(i + needle.len()).map_or(text.len(), |&(b, _)| b);
            out.push(hay[i].0..end);
            i += needle.len();
        } else {
            i += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn find_is_case_insensitive_by_default() {
        let text = "Todo: one. TODO two. todo three.";
        assert_eq!(find_all(text, "todo", false).len(), 3);
        assert_eq!(find_all(text, "todo", true), vec![21..25]);
    }

    #[test]
    fn find_returns_exact_byte_ranges_with_unicode() {
        let text = "héllo wörld, HÉLLO";
        let hits = find_all(text, "héllo", false);
        assert_eq!(hits.len(), 2);
        for r in hits {
            assert_eq!(text[r].to_lowercase(), "héllo");
        }
    }

    #[test]
    fn find_empty_query_finds_nothing() {
        assert!(find_all("abc", "", false).is_empty());
    }

    #[test]
    fn layout_keeps_text_identical() {
        // Whatever the styling, the laid-out text must equal the input exactly,
        // or the cursor would land in the wrong place.
        let samples = [
            "",
            "plain",
            "# Head\n\n**b** *i* `c` ~~s~~ [l](u)\n> q\n- [x] done\n1. n\n---\n```\ncode\n```\n",
            "unclosed **bold and `code and [link\n* * *\n- \n",
            "ünïcödé **bøld** 日本語 `кот`\r\n",
            "\\section{Intro} % note\n\\textbf{b} $x^2$ $$y$$ \\[z\\] \\(w\\) \\% \\\\\n\\begin{itemize}\\item é\\end{itemize}",
            "unclosed $maths \\é {{{ \\section{never closed",
            "\\",
            "$",
            "%",
        ];
        for s in samples {
            let hits = find_all(s, "o", false);
            use crate::formats::Format;
            for format in [Format::Markdown, Format::Tex, Format::Plain] {
                let job = layout(s, 15.0, 400.0, &hits, hits.first(), format);
                assert_eq!(job.text, s);
            }
        }
    }

    #[test]
    fn markdown_helpers() {
        assert_eq!(heading_level("## Title"), Some(2));
        assert_eq!(heading_level("#hashtag"), None);
        assert!(is_rule("---") && is_rule("* * *"));
        assert!(!is_rule("- item"));
        assert_eq!(list_marker("- item"), Some(2));
        assert_eq!(list_marker("12. item"), Some(4));
        assert_eq!(list_marker("12.5 percent"), None);
    }
}
