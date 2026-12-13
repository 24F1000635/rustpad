//! Rendered (GitHub-style) Markdown preview, and what happens when a link in
//! it is clicked.

use eframe::egui;
use egui_commonmark::{Alert, AlertBundle, CommonMarkCache, CommonMarkViewer};
use std::ops::Range;
use std::path::{Path, PathBuf};

/// Widest the rendered text gets (at 100% zoom) before it is centred, like
/// the reading column on GitHub.
const MAX_WIDTH: f32 = 860.0;

/// Where a clicked link should go.
#[derive(Debug, PartialEq)]
pub enum LinkTarget {
    /// http(s) or mailto: hand it to the default browser / mail app.
    Web(String),
    /// A Markdown file that exists: open it in rustpad.
    Markdown(PathBuf),
    /// Any other file or folder that exists: show it in File Explorer.
    Other(PathBuf),
    /// A local path that doesn't exist.
    Missing(PathBuf),
    /// An in-page anchor (#heading) or a scheme we don't open (e.g. javascript:).
    Ignore,
}

/// What happened in the preview this frame.
#[derive(Default)]
pub struct Output {
    /// A task-list box was ticked, so the text changed.
    pub changed: bool,
    /// Links that were clicked.
    pub links: Vec<String>,
    /// The (0-based) source line under a click on plain preview text.
    pub clicked_line: Option<usize>,
}

/// Renders `text`, letting task-list checkboxes be ticked.
pub fn show(
    ui: &mut egui::Ui,
    cache: &mut CommonMarkCache,
    text: &mut String,
    base_dir: Option<&Path>,
    zoom: f32,
) -> Output {
    let mut out = Output::default();
    let mut click: Option<usize> = None;
    egui::ScrollArea::vertical()
        .id_salt("preview")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let style = ui.style_mut();
            for font in style.text_styles.values_mut() {
                font.size *= zoom;
            }
            style.url_in_tooltip = true;

            if text.trim().is_empty() {
                ui.weak("Nothing to preview yet. Press Ctrl+Shift+V to go back to editing.");
                return;
            }

            // Centre a readable column in wide windows.
            let full = ui.available_rect_before_wrap();
            let pad = ((full.width() - MAX_WIDTH * zoom) / 2.0).max(0.0);
            let column = full.shrink2(egui::vec2(pad, 0.0));
            ui.scope_builder(egui::UiBuilder::new().max_rect(column), |ui| {
                // $x^2$ and $$...$$ are drawn by our own small LaTeX renderer.
                let math: &egui_commonmark::RenderMathFn = &crate::math::show;
                let mut viewer = CommonMarkViewer::new().alerts(github_alerts(ui.visuals().dark_mode)).render_math_fn(Some(math));
                // Relative image paths are relative to the file, not to wherever rustpad was started.
                if let Some(dir) = base_dir {
                    viewer = viewer.default_implicit_uri_scheme(file_uri_prefix(dir));
                }
                // The viewer notes where each paragraph, heading and code
                // block lands (under its default id). Clear that every frame
                // so it's re-measured for the current text.
                let blocks_id = egui::Id::NULL;
                egui_commonmark_backend::misc::viewer_cache(cache, &blocks_id).split_points.clear();

                let response = viewer.show_mut(ui, cache, text).response;
                out.changed = response.changed();

                // A plain click (not a drag-select) on the rendered text, not
                // on a menu or dialog drawn above it.
                let rect = response.rect;
                let layer = ui.layer_id();
                let pos = ui.input(|i| i.pointer.primary_clicked().then(|| i.pointer.interact_pos()).flatten());
                if let Some(pos) = pos.filter(|p| rect.contains(*p) && ui.ctx().layer_id_at(*p) == Some(layer)) {
                    let points = &egui_commonmark_backend::misc::viewer_cache(cache, &blocks_id).split_points;
                    let anchors = anchors(text, points.iter().map(|p| (p.vstart.y, p.vend.y, p.src_span.clone())), rect.height());
                    let (guess, lines) = line_at(&anchors, &line_weights(text), pos.y - rect.top());
                    // Prefer the line that holds the words drawn under the click.
                    let clicked_text = text_at(ui.ctx(), layer, rect, pos);
                    click = Some(clicked_text.and_then(|t| find_line(text, &t, lines, guess)).unwrap_or(guess));
                }
            });
        });

    // Take over link clicks: rustpad opens .md links itself and only lets
    // web links out to the browser.
    let copied = ui.ctx().output_mut(|o| {
        o.commands.retain(|c| match c {
            egui::OutputCommand::OpenUrl(u) => {
                out.links.push(u.url.clone());
                false
            }
            _ => true,
        });
        o.commands.iter().any(|c| matches!(c, egui::OutputCommand::CopyText(_)))
    });
    // Clicks on links, checkboxes and the copy-code button do their own thing.
    if out.links.is_empty() && !out.changed && !copied {
        out.clicked_line = click;
    }
    out
}

/// Pairs of (height from the top of the preview, source line) for the start
/// and end of every measured block, plus the very top and bottom. Lists and
/// tables aren't measured; they fall between two pairs.
fn anchors(text: &str, blocks: impl Iterator<Item = (f32, f32, Range<usize>)>, height: f32) -> Vec<(f32, f32)> {
    let line_of = |byte: usize| text.get(..byte).map_or(0, |t| t.matches('\n').count()) as f32;
    let mut out = vec![(0.0, 0.0)];
    for (top, bottom, span) in blocks {
        let Some(src) = text.get(span.clone()) else { continue };
        let last_line = line_of(span.start + src.trim_end().len());
        out.push((top, line_of(span.start)));
        out.push((bottom, last_line + 1.0));
    }
    out.push((height, text.matches('\n').count() as f32 + 1.0));
    // Keep it increasing in both directions so interpolation is safe.
    let mut clean: Vec<(f32, f32)> = Vec::with_capacity(out.len());
    for (y, line) in out {
        if clean.last().is_none_or(|&(py, pl)| y >= py && line >= pl) {
            clean.push((y, line));
        }
    }
    clean
}

/// Roughly how much rendered height each source line takes: blank lines,
/// table `|---|` rows and code fences take little or none.
fn line_weights(text: &str) -> Vec<f32> {
    text.split('\n')
        .map(|line| {
            let t = line.trim();
            if t.is_empty() || (t.contains('-') && t.chars().all(|c| "|-: ".contains(c))) {
                0.0
            } else if t.starts_with("```") || t.starts_with("~~~") {
                0.5
            } else {
                1.0
            }
        })
        .collect()
}

/// A best guess at the source line at height `y`, and the lines between the
/// two anchors around `y` (the answer is certainly one of those). Between two
/// anchors the height is shared out over the lines by their weights.
fn line_at(anchors: &[(f32, f32)], weights: &[f32], y: f32) -> (usize, Range<usize>) {
    let mut prev = (0.0, 0.0);
    for &(ay, al) in anchors {
        if y < ay {
            let (first, end) = (prev.1 as usize, (al as usize).max(prev.1 as usize + 1));
            let w = |i: usize| weights.get(i).copied().unwrap_or(0.0);
            let total: f32 = (first..end).map(w).sum();
            if total <= 0.0 || ay <= prev.0 {
                return (first, first..end);
            }
            // Walk the lines until we pass the clicked height.
            let mut target = (y - prev.0) / (ay - prev.0) * total;
            for i in first..end {
                if w(i) > 0.0 && target < w(i) {
                    return (i, first..end);
                }
                target -= w(i);
            }
            let last = (first..end).rev().find(|&i| w(i) > 0.0).unwrap_or(first);
            return (last, first..end);
        }
        prev = (ay, al);
    }
    let last = (prev.1 as usize).saturating_sub(1);
    (last, last..last + 1)
}

/// The line of rendered text under `pos` (or, over blank space such as a
/// list bullet, the nearest text on the same row).
fn text_at(ctx: &egui::Context, layer: egui::LayerId, area: egui::Rect, pos: egui::Pos2) -> Option<String> {
    fn texts<'a>(shape: &'a egui::Shape, out: &mut Vec<&'a egui::epaint::TextShape>) {
        match shape {
            egui::Shape::Vec(v) => v.iter().for_each(|s| texts(s, out)),
            egui::Shape::Text(t) => out.push(t),
            _ => {}
        }
    }
    ctx.graphics(|g| {
        let mut shapes = Vec::new();
        for clipped in g.get(layer)?.all_entries() {
            texts(&clipped.shape, &mut shapes);
        }
        let rect_of = |t: &egui::epaint::TextShape| t.galley.rect.translate(t.pos.to_vec2());
        let on_row = shapes
            .into_iter()
            .filter(|t| area.contains(rect_of(t).center()) && (rect_of(t).y_range()).contains(pos.y));
        let t = on_row.min_by(|a, b| {
            let d = |t: &egui::epaint::TextShape| rect_of(t).distance_to_pos(pos);
            d(a).total_cmp(&d(b))
        })?;
        // A code block is one galley for many lines: take the clicked one.
        let index = t.galley.cursor_from_pos(pos - t.pos).index.0;
        let text = t.galley.text();
        let before = text.char_indices().nth(index).map_or(text.len(), |(b, _)| b);
        let start = text[..before].rfind('\n').map_or(0, |n| n + 1);
        let end = text[start..].find('\n').map_or(text.len(), |n| start + n);
        Some(text[start..end].trim().to_owned())
    })
}

/// Of `lines`, the one containing `needle` that's closest to `guess`.
fn find_line(text: &str, needle: &str, lines: Range<usize>, guess: usize) -> Option<usize> {
    // One or two characters (a list number, a variable in a formula) match
    // too many lines to be useful.
    if needle.chars().count() < 3 {
        return None;
    }
    text.split('\n')
        .enumerate()
        .skip(lines.start)
        .take(lines.len())
        .filter(|(_, line)| line.contains(needle))
        .map(|(i, _)| i)
        .min_by_key(|&i| i.abs_diff(guess))
}

/// `> [!NOTE]` and friends, in GitHub's colours for the current theme (the
/// crate's defaults are hard to read on a dark background).
fn github_alerts(dark: bool) -> AlertBundle {
    let alert = |rgb: [u8; 3], icon, id: &str, name: &str| Alert {
        accent_color: egui::Color32::from_rgb(rgb[0], rgb[1], rgb[2]),
        icon,
        identifier: id.to_owned(),
        identifier_rendered: name.to_owned(),
    };
    // GitHub's (dark, light) colours.
    let pick = |d: [u8; 3], l: [u8; 3]| if dark { d } else { l };
    AlertBundle::from_alerts(vec![
        alert(pick([68, 147, 248], [9, 105, 218]), 'ℹ', "NOTE", "Note"),
        alert(pick([63, 185, 80], [26, 127, 55]), '💡', "TIP", "Tip"),
        alert(pick([171, 125, 248], [130, 80, 223]), '💬', "IMPORTANT", "Important"),
        alert(pick([210, 153, 34], [154, 103, 0]), '⚠', "WARNING", "Warning"),
        alert(pick([248, 81, 73], [207, 34, 46]), '⛔', "CAUTION", "Caution"),
    ])
}

/// `C:\notes` -> `file:///C:/notes/`, a prefix for relative image paths.
fn file_uri_prefix(dir: &Path) -> String {
    let dir = dir.display().to_string().replace('\\', "/");
    format!("file:///{}/", dir.trim_end_matches('/'))
}

/// Decides what a clicked link points at. Relative paths are resolved
/// against `base_dir` (the open file's folder).
pub fn resolve_link(url: &str, base_dir: Option<&Path>) -> LinkTarget {
    let url = url.trim();
    let lower = url.to_ascii_lowercase();
    if url.is_empty() || url.starts_with('#') {
        return LinkTarget::Ignore;
    }
    if lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("mailto:") {
        return LinkTarget::Web(url.to_owned());
    }

    let raw = if lower.starts_with("file://") {
        // file:///C:/x.md -> C:/x.md
        let rest = &url["file://".len()..];
        rest.strip_prefix('/').filter(|r| r.get(1..2) == Some(":")).unwrap_or(rest)
    } else if has_scheme(url) {
        return LinkTarget::Ignore;
    } else {
        url
    };
    // Drop "#section" and "?query" and decode %20 and friends.
    let raw = raw.split(['#', '?']).next().unwrap_or_default();
    if raw.is_empty() {
        return LinkTarget::Ignore;
    }
    let rel = PathBuf::from(percent_decode(raw));
    let path = match base_dir {
        Some(dir) => dir.join(rel),
        None => rel,
    };

    if !path.exists() {
        LinkTarget::Missing(path)
    } else if path.is_file() && crate::formats::is_supported(&path) {
        LinkTarget::Markdown(path)
    } else {
        LinkTarget::Other(path)
    }
}

/// `scheme:` with a scheme longer than one letter (so `C:\x` is a path).
fn has_scheme(url: &str) -> bool {
    url.split_once(':').is_some_and(|(scheme, _)| {
        scheme.len() > 1
            && scheme.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
            && scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c))
    })
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && let Some(h) = s.get(i + 1..i + 3).filter(|h| h.bytes().all(|c| c.is_ascii_hexdigit()))
            && let Ok(v) = u8::from_str_radix(h, 16)
        {
            out.push(v);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn click_height_maps_to_source_line() {
        // line 0: heading, 1: blank, 2-4: a list (not measured), 5: blank, 6-7: paragraph
        let text = "# Title\n\n- a\n- b\n- c\n\npara one\npara two\n";
        let heading = 0..7;
        let para = text.find("para").unwrap()..text.len();
        let a = anchors(text, [(0.0, 30.0, heading), (100.0, 140.0, para)].into_iter(), 150.0);
        let w = line_weights(text);
        let at = |y| line_at(&a, &w, y).0;
        assert_eq!(at(10.0), 0); // heading
        assert_eq!(at(29.0), 0);
        // The list fills 30..100; blank lines take no height, so each item gets a third.
        assert_eq!(at(35.0), 2);
        assert_eq!(at(65.0), 3);
        assert_eq!(at(95.0), 4);
        assert_eq!(line_at(&a, &w, 65.0).1, 1..6); // somewhere between the heading and the paragraph
        assert_eq!(at(105.0), 6); // first paragraph line
        assert_eq!(at(135.0), 7); // second paragraph line
        assert_eq!(at(500.0), 8); // past the end: last line
    }

    #[test]
    fn finds_the_clicked_words_near_the_guess() {
        let text = "| a | done |\n| b | done |\n| c | later |";
        assert_eq!(find_line(text, "done", 0..3, 0), Some(0));
        assert_eq!(find_line(text, "done", 0..3, 2), Some(1));
        assert_eq!(find_line(text, "later", 0..3, 0), Some(2));
        assert_eq!(find_line(text, "missing", 0..3, 0), None);
        assert_eq!(find_line(text, "later", 0..2, 0), None); // outside the range
        assert_eq!(find_line(text, "c", 0..3, 0), None); // too short to trust
    }

    #[test]
    fn table_rule_and_blank_lines_have_no_height() {
        assert_eq!(line_weights("a\n\n| x |\n|---|:--:|\n```rust"), vec![1.0, 0.0, 1.0, 0.0, 0.5]);
        // A plain "- item" is a list line, not a table rule.
        assert_eq!(line_weights("- item"), vec![1.0]);
    }

    #[test]
    fn decodes_percent_escapes() {
        assert_eq!(percent_decode("my%20notes.md"), "my notes.md");
        assert_eq!(percent_decode("100%"), "100%");
        assert_eq!(percent_decode("a%zzb"), "a%zzb");
        assert_eq!(percent_decode("caf%C3%A9"), "café");
    }

    #[test]
    fn file_uri_prefix_uses_forward_slashes() {
        assert_eq!(file_uri_prefix(Path::new(r"C:\notes\")), "file:///C:/notes/");
    }

    #[test]
    fn resolves_links() {
        let dir = std::env::temp_dir().join(format!("rustpad-links-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("sub").join("my notes.md"), "").unwrap();
        std::fs::write(dir.join("pic.png"), "").unwrap();
        let base = Some(dir.as_path());

        assert_eq!(resolve_link("https://github.com", base), LinkTarget::Web("https://github.com".into()));
        assert_eq!(resolve_link("mailto:a@b.c", base), LinkTarget::Web("mailto:a@b.c".into()));
        assert_eq!(resolve_link("#install", base), LinkTarget::Ignore);
        assert_eq!(resolve_link("javascript:alert(1)", base), LinkTarget::Ignore);
        assert_eq!(resolve_link("ms-settings:display", base), LinkTarget::Ignore);
        assert_eq!(
            resolve_link("sub/my%20notes.md#part-2", base),
            LinkTarget::Markdown(dir.join("sub/my notes.md"))
        );
        assert_eq!(resolve_link("pic.png", base), LinkTarget::Other(dir.join("pic.png")));
        assert_eq!(resolve_link("sub", base), LinkTarget::Other(dir.join("sub")));
        assert_eq!(resolve_link("gone.md", base), LinkTarget::Missing(dir.join("gone.md")));
        let abs = dir.join("sub").join("my notes.md");
        let uri = format!("file:///{}", abs.display().to_string().replace('\\', "/").replace(' ', "%20"));
        // Windows paths compare by component, so / and \ separators are equal.
        assert_eq!(resolve_link(&uri, None), LinkTarget::Markdown(abs));

        std::fs::remove_dir_all(&dir).unwrap();
    }
}
