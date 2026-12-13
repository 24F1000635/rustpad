//! Lightweight Markdown syntax highlighting and text search.
//! No parser dependency: a line-by-line scanner that is good enough to
//! colour headings, emphasis, code, links, lists, quotes and checkboxes.

use eframe::egui::{
    Color32, FontId, Stroke,
    text::{LayoutJob, TextFormat},
};
use std::ops::Range;

const TEXT: Color32 = Color32::from_rgb(220, 223, 228);
const HEADING: Color32 = Color32::from_rgb(97, 175, 239);
const BOLD: Color32 = Color32::from_rgb(229, 192, 123);
const ITALIC: Color32 = Color32::from_rgb(198, 120, 221);
const CODE: Color32 = Color32::from_rgb(152, 195, 121);
const LINK: Color32 = Color32::from_rgb(86, 182, 194);
const MARKER: Color32 = Color32::from_rgb(224, 108, 117);
const MUTED: Color32 = Color32::from_rgb(140, 146, 156);
const CODE_BG: Color32 = Color32::from_rgba_premultiplied(18, 18, 18, 40);
const MATCH_BG: Color32 = Color32::from_rgba_premultiplied(90, 75, 20, 140);
const CURRENT_BG: Color32 = Color32::from_rgba_premultiplied(150, 110, 0, 200);

/// Build a coloured layout for `text`.
/// `matches` are byte ranges to highlight as search results (sorted, non-overlapping);
/// `current` is the byte range of the active search result, if any.
pub fn layout(
    text: &str,
    font_size: f32,
    wrap_width: f32,
    matches: &[Range<usize>],
    current: Option<&Range<usize>>,
) -> LayoutJob {
    let base = TextFormat {
        font_id: FontId::monospace(font_size),
        color: TEXT,
        ..Default::default()
    };
    let spans = highlight(text, &base);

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
                    let bg = if current == Some(hit) { CURRENT_BG } else { MATCH_BG };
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
            push(line_start, content_end, with(MUTED));
        } else if in_fence {
            push(line_start, content_end, TextFormat { color: CODE, background: CODE_BG, ..base.clone() });
        } else if let Some(level) = heading_level(trimmed) {
            let scale = [1.45, 1.3, 1.15, 1.05, 1.0, 1.0][level - 1];
            let mut fmt = with(HEADING);
            fmt.font_id.size = base.font_id.size * scale;
            push(line_start, content_end, fmt);
        } else if is_rule(trimmed) {
            push(line_start, content_end, with(MUTED));
        } else {
            let mut pos = line_start + indent;
            push(line_start, pos, base.clone());
            let mut line_fmt = base.clone();

            if trimmed.starts_with('>') {
                push(pos, pos + 1, with(MARKER));
                pos += 1;
                line_fmt = TextFormat { color: MUTED, italics: true, ..base.clone() };
            }
            let rest = &text[pos..content_end];
            if let Some(len) = list_marker(rest) {
                push(pos, pos + len, with(MARKER));
                pos += len;
                let rest = &text[pos..content_end];
                if ["[ ] ", "[x] ", "[X] "].iter().any(|b| rest.starts_with(b)) {
                    let done = !rest.starts_with("[ ]");
                    push(pos, pos + 3, with(if done { CODE } else { BOLD }));
                    pos += 3;
                    if done {
                        line_fmt.strikethrough = Stroke::new(1.0, MUTED);
                        line_fmt.color = MUTED;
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
            rest[1..].find('`').map(|e| (e + 2, TextFormat { color: CODE, background: CODE_BG, ..fmt.clone() }))
        } else if rest.starts_with("**") || rest.starts_with("__") {
            let delim = &rest[..2];
            rest[2..].find(delim).filter(|&e| e > 0).map(|e| (e + 4, TextFormat { color: BOLD, ..fmt.clone() }))
        } else if rest.starts_with("~~") {
            rest[2..].find("~~").filter(|&e| e > 0).map(|e| {
                (e + 4, TextFormat { color: MUTED, strikethrough: Stroke::new(1.0, MUTED), ..fmt.clone() })
            })
        } else if rest.starts_with('*') && !rest[1..].starts_with([' ', '*']) {
            rest[1..].find('*').filter(|&e| e > 0).map(|e| (e + 2, TextFormat { color: ITALIC, italics: true, ..fmt.clone() }))
        } else if rest.starts_with('[') {
            rest.find("](").and_then(|mid| {
                rest[mid + 2..].find(')').map(|close| {
                    (mid + 3 + close, TextFormat { color: LINK, underline: Stroke::new(1.0, LINK), ..fmt.clone() })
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
        ];
        for s in samples {
            let hits = find_all(s, "o", false);
            let job = layout(s, 15.0, 400.0, &hits, hits.first());
            assert_eq!(job.text, s);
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
