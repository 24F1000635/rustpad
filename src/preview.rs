//! Rendered (GitHub-style) Markdown preview, and what happens when a link in
//! it is clicked.

use eframe::egui;
use egui_commonmark::{Alert, AlertBundle, CommonMarkCache, CommonMarkViewer};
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

/// Renders `text`, letting task-list checkboxes be ticked. Returns whether
/// the text changed and the links clicked this frame.
pub fn show(
    ui: &mut egui::Ui,
    cache: &mut CommonMarkCache,
    text: &mut String,
    base_dir: Option<&Path>,
    zoom: f32,
) -> (bool, Vec<String>) {
    let mut changed = false;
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
                let mut viewer = CommonMarkViewer::new().alerts(github_dark_alerts());
                // Relative image paths are relative to the file, not to wherever rustpad was started.
                if let Some(dir) = base_dir {
                    viewer = viewer.default_implicit_uri_scheme(file_uri_prefix(dir));
                }
                changed = viewer.show_mut(ui, cache, text).response.changed();
            });
        });

    // Take over link clicks: rustpad opens .md links itself and only lets
    // web links out to the browser.
    let links = ui.ctx().output_mut(|o| {
        let mut links = Vec::new();
        o.commands.retain(|c| match c {
            egui::OutputCommand::OpenUrl(u) => {
                links.push(u.url.clone());
                false
            }
            _ => true,
        });
        links
    });
    (changed, links)
}

/// `> [!NOTE]` and friends, in GitHub's dark-theme colours (the crate's
/// defaults are hard to read on a dark background).
fn github_dark_alerts() -> AlertBundle {
    let alert = |rgb: [u8; 3], icon, id: &str, name: &str| Alert {
        accent_color: egui::Color32::from_rgb(rgb[0], rgb[1], rgb[2]),
        icon,
        identifier: id.to_owned(),
        identifier_rendered: name.to_owned(),
    };
    AlertBundle::from_alerts(vec![
        alert([68, 147, 248], 'ℹ', "NOTE", "Note"),
        alert([63, 185, 80], '💡', "TIP", "Tip"),
        alert([171, 125, 248], '💬', "IMPORTANT", "Important"),
        alert([210, 153, 34], '⚠', "WARNING", "Warning"),
        alert([248, 81, 73], '⛔', "CAUTION", "Caution"),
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
    } else if path.is_file() && crate::explorer::is_markdown(&path) {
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
