// Hide the console window in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod explorer;
mod formats;
mod icon;
mod markdown;
mod math;
mod preview;
mod settings;

use eframe::egui;
use egui::text::{CCursor, CCursorRange};
use egui::text_edit::TextEditState;
use explorer::Explorer;
use formats::{Encoding, Format, MD_ONLY, is_supported};
use settings::{DEFAULT_FONT_SIZE, Settings, View};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Seconds of no typing before an autosave.
const AUTOSAVE_DELAY: f64 = 2.0;

fn editor_id() -> egui::Id {
    egui::Id::unique("rustpad-editor")
}

fn main() -> eframe::Result {
    let settings = Settings::load();

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Untitled.md - rustpad")
        .with_transparent(true)
        .with_inner_size([900.0, 600.0])
        .with_min_inner_size([360.0, 220.0])
        .with_icon(app_icon());
    if settings.always_on_top {
        viewport = viewport.with_always_on_top();
    }
    let options = eframe::NativeOptions { viewport, ..Default::default() };

    // "rustpad.exe notes.md" / "rustpad.exe C:\notes" (or something dropped
    // on the exe) wins; otherwise reopen the folder and file from last time.
    let arg = std::env::args_os().nth(1).map(PathBuf::from);
    let start_folder = match &arg {
        Some(p) if p.is_dir() => Some(p.clone()),
        Some(_) => None,
        None => settings.last_folder.clone().filter(|p| p.is_dir()),
    };
    let start_file = match arg {
        Some(p) if p.is_dir() => None,
        Some(p) => Some(p),
        None => settings.last_file.clone().filter(|p| p.is_file()),
    };

    eframe::run_native(
        "rustpad",
        options,
        Box::new(move |cc| {
            // Dark unless light mode was picked (not following the Windows setting).
            apply_theme(&cc.egui_ctx, settings.light);
            // PNG/JPEG/GIF images in the Markdown preview.
            egui_extras::install_image_loaders(&cc.egui_ctx);
            add_symbol_font(&cc.egui_ctx);
            // Cambria Math for LaTeX in the preview (read from Windows, not bundled).
            math::install_font(&cc.egui_ctx);
            let mut app = Rustpad::new(settings);
            if let Some(folder) = start_folder {
                app.open_folder(folder);
            }
            if let Some(path) = start_file {
                app.load(path);
            }
            Ok(Box::new(app))
        }),
    )
}

/// What to do once the user has dealt with unsaved changes.
#[derive(Clone, PartialEq)]
enum Pending {
    New,
    Open,
    OpenPath(PathBuf),
    Exit,
}

/// The small "type a name" dialog for new files/folders and renames.
#[derive(Clone, Copy, PartialEq)]
enum PromptKind {
    NewFile,
    NewFolder,
    Rename,
}

struct NamePrompt {
    kind: PromptKind,
    /// The folder to create in, or the item being renamed.
    target: PathBuf,
    name: String,
    error: Option<String>,
    focus: bool,
}

#[derive(Default)]
struct Find {
    open: bool,
    replace: bool,
    query: String,
    replacement: String,
    match_case: bool,
    /// Give the search box keyboard focus on the next frame.
    focus: bool,
    /// Byte range of the active search result.
    current: Option<Range<usize>>,
    /// Scroll the editor to `current` on the next frame.
    scroll: bool,
}

struct Rustpad {
    text: String,
    path: Option<PathBuf>,
    /// How the open file is stored on disk, kept when saving.
    encoding: Encoding,
    dirty: bool,
    s: Settings,
    saved_settings: Settings,
    pending: Option<Pending>,
    allow_close: bool,
    error: Option<String>,
    cursor: (usize, usize),
    focus_mode: bool,
    focus_hint_until: f64,
    find: Find,
    last_edit: Option<f64>,
    words: usize,
    chars: usize,
    title: String,
    explorer: Explorer,
    prompt: Option<NamePrompt>,
    was_focused: bool,
    /// Parsed state for the rendered preview.
    md_cache: egui_commonmark::CommonMarkCache,
    /// A .tex file's preview: (hash of the source, the Markdown made from it).
    tex_md: (u64, String),
    /// Byte offset the editor should scroll to on its next frame.
    scroll_to: Option<usize>,
    /// Focus the editor when it's next drawn. (Focusing a widget that isn't
    /// on screen this frame, like the editor while previewing, gets dropped.)
    focus_editor: bool,
}

/// Rejects names Windows can't use for a file or folder.
fn check_name(name: &str) -> Result<(), String> {
    if name.is_empty() || name == "." || name == ".." {
        return Err("Please enter a name.".into());
    }
    if let Some(c) = name.chars().find(|c| r#"\/:*?"<>|"#.contains(*c)) {
        return Err(format!("A name can't contain {c}"));
    }
    Ok(())
}

/// Append ".md" to a name with no extension (in rustpad-md, to anything
/// that isn't .md).
fn with_md(name: &str) -> String {
    let has_ext = Path::new(name).extension().is_some();
    if (has_ext && !MD_ONLY) || (MD_ONLY && is_supported(Path::new(name))) {
        name.to_owned()
    } else {
        format!("{name}.md")
    }
}

fn md_dialog() -> rfd::FileDialog {
    let dialog = rfd::FileDialog::new().add_filter("Markdown", &["md", "markdown"]);
    if MD_ONLY {
        dialog
    } else {
        rfd::FileDialog::new()
            .add_filter("All files", &["*"])
            .add_filter("Markdown", &["md", "markdown"])
            .add_filter("LaTeX", &["tex"])
            .add_filter("Text", &["txt"])
    }
}

fn char_to_byte(s: &str, char_idx: usize) -> usize {
    s.char_indices().nth(char_idx).map_or(s.len(), |(b, _)| b)
}

fn byte_to_char(s: &str, byte_idx: usize) -> usize {
    s.get(..byte_idx).map_or(0, |p| p.chars().count())
}

impl Rustpad {
    fn new(s: Settings) -> Self {
        Self {
            text: String::new(),
            path: None,
            encoding: Encoding::default(),
            dirty: false,
            saved_settings: s.clone(),
            s,
            pending: None,
            allow_close: false,
            error: None,
            cursor: (1, 1),
            focus_mode: false,
            focus_hint_until: 0.0,
            find: Find::default(),
            last_edit: None,
            words: 0,
            chars: 0,
            title: String::new(),
            explorer: Explorer::default(),
            prompt: None,
            was_focused: true,
            md_cache: Default::default(),
            tex_md: Default::default(),
            scroll_to: None,
            focus_editor: false,
        }
    }

    fn file_name(&self) -> String {
        self.path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Untitled.md".to_owned())
    }

    fn format(&self) -> Format {
        Format::of(self.path.as_deref())
    }

    /// The view to draw: plain text files have no preview, so always the
    /// editor (the setting is kept for the next .md file).
    fn view(&self) -> View {
        if self.format().has_preview() { self.s.view } else { View::Edit }
    }

    fn refresh_stats(&mut self) {
        self.words = self.text.split_whitespace().count();
        self.chars = self.text.chars().count();
    }

    /// Call after every change to the text.
    fn edited(&mut self, now: f64) {
        self.dirty = true;
        self.last_edit = Some(now);
        self.find.current = None;
        self.refresh_stats();
    }

    // ---------- files ----------

    fn load(&mut self, path: PathBuf) {
        if !is_supported(&path) {
            self.error = Some(if MD_ONLY {
                format!("rustpad-md only opens Markdown (.md) files.\n{} is not one.\n\nThe full rustpad.exe opens any text file.", path.display())
            } else {
                format!("{} isn't a text file, so rustpad can't open it.", path.display())
            });
            return;
        }
        match std::fs::read(&path) {
            Ok(bytes) => {
                let (text, encoding) = match formats::decode(&bytes) {
                    Ok(decoded) => decoded,
                    Err(why) => {
                        self.error = Some(format!("Can't open {}:\n{why}.", path.display()));
                        return;
                    }
                };
                self.text = text;
                self.encoding = encoding;
                self.s.last_file = Some(path.clone());
                self.path = Some(path);
                self.dirty = false;
                self.last_edit = None;
                self.find.current = None;
                self.refresh_stats();
            }
            Err(e) => self.error = Some(format!("Could not open {}:\n{e}", path.display())),
        }
    }

    /// Returns true if the file was saved.
    fn save(&mut self) -> bool {
        match self.path.clone() {
            Some(path) => self.write_to(path),
            None => self.save_as(),
        }
    }

    fn save_as(&mut self) -> bool {
        match md_dialog().set_file_name(self.file_name()).save_file() {
            Some(mut path) => {
                // No extension typed (or, in rustpad-md, not .md): keep the current file's kind.
                if path.extension().is_none() || (MD_ONLY && !is_supported(&path)) {
                    let mut name = path.file_name().unwrap_or_default().to_os_string();
                    name.push(format!(".{}", self.format().extension()));
                    path.set_file_name(name);
                }
                self.write_to(path)
            }
            None => false,
        }
    }

    fn write_to(&mut self, path: PathBuf) -> bool {
        self.last_edit = None;
        // Same encoding and line endings as the file had (new files: UTF-8, CRLF).
        match std::fs::write(&path, formats::encode(&self.text, self.encoding)) {
            Ok(()) => {
                self.s.last_file = Some(path.clone());
                self.path = Some(path);
                self.dirty = false;
                true
            }
            Err(e) => {
                self.error = Some(format!("Could not save {}:\n{e}", path.display()));
                false
            }
        }
    }

    /// Run an action, first dealing with unsaved changes: with autosave on,
    /// a named file is simply saved (like VS Code); otherwise the user is asked.
    fn request(&mut self, action: Pending, ctx: &egui::Context) {
        if !self.dirty {
            self.perform(action, ctx);
        } else if self.s.autosave && self.path.is_some() {
            if self.save() {
                self.perform(action, ctx);
            }
        } else {
            self.pending = Some(action);
        }
    }

    fn perform(&mut self, action: Pending, ctx: &egui::Context) {
        match action {
            Pending::New => {
                self.text.clear();
                self.path = None;
                self.s.last_file = None;
                self.dirty = false;
                self.last_edit = None;
                self.find.current = None;
                self.refresh_stats();
            }
            Pending::Open => {
                if let Some(path) = md_dialog().pick_file() {
                    self.load(path);
                }
            }
            Pending::OpenPath(path) => self.load(path),
            Pending::Exit => {
                self.allow_close = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }

    // ---------- selection & formatting ----------

    /// Current selection in the editor, as a char range.
    fn selection(&self, ctx: &egui::Context) -> Option<Range<usize>> {
        let range = TextEditState::load(ctx, editor_id())?.cursor.char_range()?;
        let r = range.as_sorted_char_range();
        Some(r.start.0..r.end.0)
    }

    fn select(&self, ctx: &egui::Context, chars: Range<usize>, focus: bool) {
        let mut state = TextEditState::load(ctx, editor_id()).unwrap_or_default();
        state.cursor.set_char_range(Some(CCursorRange::two(
            CCursor::new(chars.start),
            CCursor::new(chars.end),
        )));
        state.store(ctx, editor_id());
        if focus {
            ctx.memory_mut(|m| m.request_focus(editor_id()));
        }
    }

    /// Wrap the selection in markers, e.g. `**` for bold (or `\textbf{` `}` in .tex).
    fn wrap_selection(&mut self, ctx: &egui::Context, markers: Option<(&str, &str)>, now: f64) {
        // Plain text files have no bold or links.
        let Some((before, after)) = markers else { return };
        self.leave_preview();
        let end_of_text = self.text.chars().count();
        let sel = self.selection(ctx).unwrap_or(end_of_text..end_of_text);
        let (a, b) = (char_to_byte(&self.text, sel.start), char_to_byte(&self.text, sel.end));
        self.text.insert_str(b, after);
        self.text.insert_str(a, before);
        let shift = before.chars().count();
        self.select(ctx, sel.start + shift..sel.end + shift, true);
        self.edited(now);
    }

    // ---------- find & replace ----------

    fn open_find(&mut self, ctx: &egui::Context, replace: bool) {
        self.leave_preview();
        // Pre-fill the search box with a short, single-line selection.
        if let Some(sel) = self.selection(ctx).filter(|r| !r.is_empty()) {
            let (a, b) = (char_to_byte(&self.text, sel.start), char_to_byte(&self.text, sel.end));
            let picked = &self.text[a..b];
            if !picked.contains('\n') && picked.len() <= 200 {
                self.find.query = picked.to_owned();
            }
        }
        self.find.open = true;
        self.find.replace = replace;
        self.find.focus = true;
    }

    fn close_find(&mut self, ctx: &egui::Context) {
        self.find.open = false;
        self.find.current = None;
        ctx.memory_mut(|m| m.request_focus(editor_id()));
    }

    fn find_next(&mut self, ctx: &egui::Context) {
        let matches = markdown::find_all(&self.text, &self.find.query, self.find.match_case);
        let Some(first) = matches.first() else {
            self.find.current = None;
            return;
        };
        let from = match &self.find.current {
            Some(r) => r.end,
            None => self.selection(ctx).map_or(0, |r| char_to_byte(&self.text, r.end)),
        };
        let hit = matches.iter().find(|m| m.start >= from).unwrap_or(first).clone();
        let chars = byte_to_char(&self.text, hit.start)..byte_to_char(&self.text, hit.end);
        self.select(ctx, chars, false);
        self.find.current = Some(hit);
        self.find.scroll = true;
    }

    fn replace_one(&mut self, ctx: &egui::Context, now: f64) {
        let current = self.find.current.clone().filter(|r| {
            self.text.get(r.clone()).is_some_and(|s| {
                markdown::find_all(s, &self.find.query, self.find.match_case).first() == Some(&(0..s.len()))
            })
        });
        if let Some(r) = current {
            self.text.replace_range(r.clone(), &self.find.replacement);
            self.edited(now);
            // Continue searching after the replacement.
            self.find.current = Some(r.start..r.start + self.find.replacement.len());
        }
        self.find_next(ctx);
    }

    fn replace_all(&mut self, now: f64) {
        let matches = markdown::find_all(&self.text, &self.find.query, self.find.match_case);
        if matches.is_empty() {
            return;
        }
        for r in matches.into_iter().rev() {
            self.text.replace_range(r, &self.find.replacement);
        }
        self.edited(now);
    }

    // ---------- view ----------

    fn set_always_on_top(&mut self, ctx: &egui::Context, on: bool) {
        self.s.always_on_top = on;
        ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(if on {
            egui::WindowLevel::AlwaysOnTop
        } else {
            egui::WindowLevel::Normal
        }));
    }

    fn set_view(&mut self, view: View) {
        self.s.view = view;
        self.focus_editor = view != View::Preview;
    }

    /// Editing commands need the editor on screen; switch back to it from the
    /// preview-only view.
    fn leave_preview(&mut self) {
        if self.s.view == View::Preview {
            self.set_view(View::Edit);
        }
    }

    fn toggle_focus_mode(&mut self, now: f64) {
        self.focus_mode = !self.focus_mode;
        self.focus_hint_until = if self.focus_mode { now + 2.5 } else { 0.0 };
    }

    fn zoom(&mut self, delta: f32) {
        self.s.font_size = (self.s.font_size + delta).clamp(8.0, 72.0);
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context, now: f64) {
        use egui::{Key, KeyboardShortcut, Modifiers};
        let pressed = |mods: Modifiers, key: Key| {
            ctx.input_mut(|i| i.consume_shortcut(&KeyboardShortcut::new(mods, key)))
        };
        let ctrl = Modifiers::COMMAND;
        let ctrl_shift = Modifiers::COMMAND | Modifiers::SHIFT;

        // Check Ctrl+Shift+S before Ctrl+S, which would otherwise match first.
        if pressed(ctrl_shift, Key::S) {
            self.save_as();
        }
        if pressed(ctrl, Key::S) {
            self.save();
        }
        if pressed(ctrl, Key::N) {
            self.request(Pending::New, ctx);
        }
        if pressed(ctrl_shift, Key::O) {
            self.pick_folder();
        }
        if pressed(ctrl_shift, Key::E) {
            self.s.show_sidebar = !self.s.show_sidebar;
        }
        if pressed(ctrl_shift, Key::V) && self.format().has_preview() {
            let view = if self.s.view == View::Preview { View::Edit } else { View::Preview };
            self.set_view(view);
        }
        if pressed(ctrl, Key::Backslash) && self.format().has_preview() {
            let view = if self.s.view == View::Split { View::Edit } else { View::Split };
            self.set_view(view);
        }
        if pressed(ctrl, Key::O) {
            self.request(Pending::Open, ctx);
        }
        if pressed(ctrl, Key::F) {
            self.open_find(ctx, false);
        }
        if pressed(ctrl, Key::H) {
            self.open_find(ctx, true);
        }
        if pressed(ctrl, Key::B) {
            self.wrap_selection(ctx, self.format().bold(), now);
        }
        if pressed(ctrl, Key::I) {
            self.wrap_selection(ctx, self.format().italic(), now);
        }
        if pressed(ctrl, Key::K) {
            self.wrap_selection(ctx, self.format().link(), now);
        }
        if pressed(ctrl, Key::T) {
            self.set_always_on_top(ctx, !self.s.always_on_top);
        }
        if pressed(Modifiers::NONE, Key::F11) {
            self.toggle_focus_mode(now);
        }
        if pressed(Modifiers::NONE, Key::Escape) {
            if self.find.open {
                self.close_find(ctx);
            } else if self.focus_mode {
                self.toggle_focus_mode(now);
            }
        }
        if pressed(ctrl, Key::Plus) || pressed(ctrl, Key::Equals) {
            self.zoom(1.0);
        }
        if pressed(ctrl, Key::Minus) {
            self.zoom(-1.0);
        }
        if pressed(ctrl, Key::Num0) {
            self.s.font_size = DEFAULT_FONT_SIZE;
        }
    }

    // ---------- panels ----------

    fn menu_bar(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, now: f64) {
        let item = |ui: &mut egui::Ui, label: &str, keys: &str| {
            ui.add(egui::Button::new(label).shortcut_text(keys)).clicked()
        };
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button("File", |ui| {
                if item(ui, "New", "Ctrl+N") {
                    self.request(Pending::New, ctx);
                }
                if item(ui, "Open...", "Ctrl+O") {
                    self.request(Pending::Open, ctx);
                }
                if item(ui, "Open Folder...", "Ctrl+Shift+O") {
                    self.pick_folder();
                }
                if self.explorer.root.is_some() && ui.button("Close Folder").clicked() {
                    self.close_folder();
                }
                if item(ui, "Save", "Ctrl+S") {
                    self.save();
                }
                if item(ui, "Save As...", "Ctrl+Shift+S") {
                    self.save_as();
                }
                ui.separator();
                ui.checkbox(&mut self.s.autosave, "Autosave")
                    .on_hover_text("Save automatically 2 seconds after you stop typing (once the file has a name)");
                ui.separator();
                if ui.button("Exit").clicked() {
                    self.request(Pending::Exit, ctx);
                }
            });
            ui.menu_button("Edit", |ui| {
                if item(ui, "Find", "Ctrl+F") {
                    self.open_find(ctx, false);
                }
                if item(ui, "Replace", "Ctrl+H") {
                    self.open_find(ctx, true);
                }
                ui.separator();
                if item(ui, "Bold", "Ctrl+B") {
                    self.wrap_selection(ctx, self.format().bold(), now);
                }
                if item(ui, "Italic", "Ctrl+I") {
                    self.wrap_selection(ctx, self.format().italic(), now);
                }
                if item(ui, "Link", "Ctrl+K") {
                    self.wrap_selection(ctx, self.format().link(), now);
                }
            });
            ui.menu_button("View", |ui| {
                let mut on_top = self.s.always_on_top;
                if ui.checkbox(&mut on_top, "Always on top   (Ctrl+T)").changed() {
                    self.set_always_on_top(ctx, on_top);
                }
                if item(ui, "Focus mode", "F11") {
                    self.toggle_focus_mode(now);
                }
                ui.checkbox(&mut self.s.show_sidebar, "Sidebar   (Ctrl+Shift+E)");
                ui.checkbox(&mut self.s.word_wrap, "Word wrap");
                if ui.checkbox(&mut self.s.light, "Light mode").changed() {
                    apply_theme(ctx, self.s.light);
                }
                ui.separator();
                for (view, label, keys) in [
                    (View::Edit, "Editor", ""),
                    (View::Preview, "Preview", "Ctrl+Shift+V"),
                    (View::Split, "Editor + Preview", "Ctrl+\\"),
                ] {
                    let button = egui::Button::selectable(self.view() == view, label).shortcut_text(keys);
                    let enabled = view == View::Edit || self.format().has_preview();
                    let response = ui.add_enabled(enabled, button).on_disabled_hover_text("Preview is for .md and .tex files");
                    if response.clicked() {
                        self.set_view(view);
                    }
                }
                ui.separator();
                if item(ui, "Zoom in", "Ctrl+Plus") {
                    self.zoom(1.0);
                }
                if item(ui, "Zoom out", "Ctrl+Minus") {
                    self.zoom(-1.0);
                }
                if item(ui, "Reset zoom", "Ctrl+0") {
                    self.s.font_size = DEFAULT_FONT_SIZE;
                }
                ui.separator();
                ui.label("Background opacity");
                ui.add(egui::Slider::new(&mut self.s.opacity, 0.0..=1.0).show_value(false));
            });
        });
    }

    fn find_bar(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, now: f64) {
        ui.horizontal(|ui| {
            let query = ui.add(
                egui::TextEdit::singleline(&mut self.find.query)
                    .hint_text("Find")
                    .desired_width(180.0),
            );
            if std::mem::take(&mut self.find.focus) {
                query.request_focus();
            }
            if query.changed() {
                self.find.current = None;
            }
            let enter = query.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if ui.button("Next").clicked() || enter {
                self.find_next(ctx);
                if enter {
                    query.request_focus();
                }
            }
            ui.toggle_value(&mut self.find.match_case, "Aa").on_hover_text("Match case");

            if self.find.replace {
                ui.add(
                    egui::TextEdit::singleline(&mut self.find.replacement)
                        .hint_text("Replace with")
                        .desired_width(150.0),
                );
                if ui.button("Replace").clicked() {
                    self.replace_one(ctx, now);
                }
                if ui.button("All").clicked() {
                    self.replace_all(now);
                }
            } else if ui.button("Replace...").clicked() {
                self.find.replace = true;
            }

            if !self.find.query.is_empty() {
                let n = markdown::find_all(&self.text, &self.find.query, self.find.match_case).len();
                ui.label(match n {
                    0 => "No matches".to_owned(),
                    1 => "1 match".to_owned(),
                    n => format!("{n} matches"),
                });
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("✕").on_hover_text("Close (Esc)").clicked() {
                    self.close_find(ctx);
                }
            });
        });
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(format!("Ln {}, Col {}", self.cursor.0, self.cursor.1));
            ui.separator();
            ui.label(format!("{} words", self.words));
            ui.separator();
            ui.label(format!("{} chars", self.chars));
            ui.separator();
            // ~4 characters per token is the usual rule of thumb for English text.
            ui.label(format!("~{} tokens", self.chars.div_ceil(4)))
                .on_hover_text("Rough LLM token estimate (characters ÷ 4)");
            ui.separator();
            ui.label(format!("{:.0}%", self.s.font_size / DEFAULT_FONT_SIZE * 100.0));
            if self.s.always_on_top {
                ui.separator();
                ui.label("On top");
            }
            if self.format() != Format::Markdown {
                ui.separator();
                ui.label(self.format().label());
            }
            if self.encoding != Encoding::default() {
                ui.separator();
                ui.label(self.encoding.label()).on_hover_text("Kept as it was when you save");
            }
            if self.view() != View::Edit {
                ui.separator();
                ui.label("Preview");
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let state = match (self.dirty, self.path.is_some(), self.s.autosave) {
                    (false, true, _) => "Saved",
                    (true, true, true) => "Autosaving...",
                    (true, _, _) => "Unsaved",
                    (false, false, _) => "New file",
                };
                ui.label(state);
            });
        });
    }

    fn editor(&mut self, ui: &mut egui::Ui, now: f64) {
        let wrap = self.s.word_wrap;
        let font_size = self.s.font_size;
        let find_open = self.find.open;
        let query = self.find.query.clone();
        let match_case = self.find.match_case;
        let current = self.find.current.clone();
        let format = self.format();

        let scroll = if wrap { egui::ScrollArea::vertical() } else { egui::ScrollArea::both() };
        scroll.auto_shrink([false, false]).show(ui, |ui| {
            let mut layouter = move |ui: &egui::Ui, buf: &dyn egui::TextBuffer, wrap_width: f32| {
                let text = buf.as_str();
                // Matches are computed from the text being laid out, so they always fit it.
                let matches = if find_open { markdown::find_all(text, &query, match_case) } else { Vec::new() };
                let current = current.as_ref().filter(|c| matches.contains(*c));
                let width = if wrap { wrap_width } else { f32::INFINITY };
                let job = markdown::layout(text, font_size, width, &matches, current, format);
                ui.ctx().fonts_mut(|f| f.layout_job(job))
            };
            if std::mem::take(&mut self.focus_editor) {
                ui.memory_mut(|m| m.request_focus(editor_id()));
            }
            let output = egui::TextEdit::multiline(&mut self.text)
                .id(editor_id())
                .font(egui::FontId::monospace(font_size))
                .frame(egui::Frame::NONE)
                .lock_focus(true)
                .desired_rows(1)
                .desired_width(f32::INFINITY)
                .min_size(ui.available_size())
                .layouter(&mut layouter)
                .show(ui);

            if output.response.changed() {
                self.edited(now);
            }
            if let Some(range) = output.cursor_range {
                let idx = range.primary.index.0;
                let before = &self.text[..char_to_byte(&self.text, idx)];
                let line = before.matches('\n').count() + 1;
                let col = before.rsplit('\n').next().map_or(0, |s| s.chars().count()) + 1;
                self.cursor = (line, col);
            }
            let mut target = self.scroll_to.take();
            if std::mem::take(&mut self.find.scroll) {
                target = target.or(self.find.current.as_ref().map(|r| r.start));
            }
            if let Some(byte) = target {
                let at = CCursor::new(byte_to_char(&self.text, byte));
                let rect = output.galley.pos_from_cursor(at).translate(output.galley_pos.to_vec2());
                ui.scroll_to_rect(rect, Some(egui::Align::Center));
            }
        });
    }

    // ---------- preview ----------

    fn preview(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, now: f64) {
        let dir = self.base_dir();
        let zoom = self.s.font_size / DEFAULT_FONT_SIZE;
        if self.format() == Format::Tex {
            // Preview the Markdown made from the .tex, re-made when it changes.
            let hash = egui::util::hash(&self.text);
            if self.tex_md.0 != hash || self.tex_md.1.is_empty() {
                self.tex_md = (hash, formats::tex_to_md(&self.text));
            }
            let out = preview::show(ui, &mut self.md_cache, &mut self.tex_md.1, dir.as_deref(), zoom);
            for url in out.links {
                self.follow_link(&url, dir.as_deref(), ctx);
            }
            if let Some(line) = out.clicked_line {
                let line = formats::source_line(&self.text, &self.tex_md.1, line);
                self.go_to_line(ctx, line);
            }
            return;
        }
        let out = preview::show(ui, &mut self.md_cache, &mut self.text, dir.as_deref(), zoom);
        if out.changed {
            // A task-list box was ticked.
            self.edited(now);
        }
        for url in out.links {
            self.follow_link(&url, dir.as_deref(), ctx);
        }
        if let Some(line) = out.clicked_line {
            self.go_to_line(ctx, line);
        }
    }

    /// Show the editor with `line` (0-based) selected and scrolled into view.
    fn go_to_line(&mut self, ctx: &egui::Context, line: usize) {
        let start = self.text.split_inclusive('\n').take(line).map(str::len).sum::<usize>();
        let rest = &self.text[start..];
        let end = start + rest.find('\n').map_or(rest.len(), |n| n);
        let end = if self.text[start..end].ends_with('\r') { end - 1 } else { end };
        self.leave_preview();
        let chars = byte_to_char(&self.text, start)..byte_to_char(&self.text, end);
        self.select(ctx, chars, false);
        self.scroll_to = Some(start);
        self.focus_editor = true;
    }

    /// The folder relative links and images are resolved against.
    fn base_dir(&self) -> Option<PathBuf> {
        match &self.path {
            Some(p) => p.parent().map(Path::to_path_buf),
            None => self.explorer.root.clone(),
        }
    }

    fn follow_link(&mut self, url: &str, dir: Option<&Path>, ctx: &egui::Context) {
        use preview::LinkTarget;
        match preview::resolve_link(url, dir) {
            // explorer.exe hands a URL to the default browser or mail app.
            LinkTarget::Web(url) => {
                let _ = std::process::Command::new("explorer").arg(url).spawn();
            }
            LinkTarget::Markdown(path) => {
                if self.path.as_deref() != Some(path.as_path()) {
                    self.request(Pending::OpenPath(path), ctx);
                }
            }
            LinkTarget::Other(path) if path.is_dir() => {
                let _ = std::process::Command::new("explorer").arg(path).spawn();
            }
            LinkTarget::Other(path) => self.sidebar_action(explorer::Action::Reveal(path), ctx),
            LinkTarget::Missing(path) => {
                self.error = Some(format!("This link points to a file that doesn't exist:\n{}", path.display()));
            }
            LinkTarget::Ignore => {}
        }
    }

    // ---------- folders ----------

    fn open_folder(&mut self, folder: PathBuf) {
        self.explorer.open(folder.clone());
        self.s.last_folder = Some(folder);
        self.s.show_sidebar = true;
    }

    fn pick_folder(&mut self) {
        if let Some(folder) = rfd::FileDialog::new().pick_folder() {
            self.open_folder(folder);
        }
    }

    fn close_folder(&mut self) {
        self.explorer.close();
        self.s.last_folder = None;
    }

    fn sidebar_action(&mut self, action: explorer::Action, ctx: &egui::Context) {
        use explorer::Action;
        let ask = |kind, target: PathBuf, name: String| NamePrompt { kind, target, name, error: None, focus: true };
        match action {
            Action::Open(path) => {
                if self.path.as_deref() != Some(path.as_path()) {
                    self.request(Pending::OpenPath(path), ctx);
                }
            }
            Action::NewFile(dir) => self.prompt = Some(ask(PromptKind::NewFile, dir, String::new())),
            Action::NewFolder(dir) => self.prompt = Some(ask(PromptKind::NewFolder, dir, String::new())),
            Action::Rename(path) => {
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                self.prompt = Some(ask(PromptKind::Rename, path, name));
            }
            Action::Reveal(path) => {
                use std::os::windows::process::CommandExt;
                let _ = std::process::Command::new("explorer")
                    .raw_arg(format!("/select,\"{}\"", path.display()))
                    .spawn();
            }
            Action::OpenFolder => self.pick_folder(),
        }
    }

    /// Carry out a confirmed name prompt. Errors are shown in the prompt.
    fn apply_prompt(&mut self, kind: PromptKind, target: &Path, name: &str, ctx: &egui::Context) -> Result<(), String> {
        let name = name.trim();
        check_name(name)?;
        let exists = |p: &Path| if p.exists() { Err(format!("\"{}\" already exists.", p.display())) } else { Ok(()) };
        match kind {
            PromptKind::NewFile => {
                let path = target.join(with_md(name));
                exists(&path)?;
                std::fs::write(&path, "").map_err(|e| e.to_string())?;
                self.explorer.expand(target);
                self.explorer.refresh();
                self.request(Pending::OpenPath(path), ctx);
            }
            PromptKind::NewFolder => {
                let path = target.join(name);
                exists(&path)?;
                std::fs::create_dir(&path).map_err(|e| e.to_string())?;
                self.explorer.expand(target);
                self.explorer.expand(&path);
                self.explorer.refresh();
            }
            PromptKind::Rename => {
                let new_name = if target.is_dir() { name.to_owned() } else { with_md(name) };
                let new_path = target.with_file_name(new_name);
                if new_path == target {
                    return Ok(());
                }
                // Allow changing only the letter case of a name.
                let case_only = new_path.to_string_lossy().to_lowercase() == target.to_string_lossy().to_lowercase();
                if !case_only {
                    exists(&new_path)?;
                }
                std::fs::rename(target, &new_path).map_err(|e| e.to_string())?;
                // Keep the open file pointing at its new location.
                if let Some(open) = &self.path {
                    if let Ok(rest) = open.strip_prefix(target) {
                        let moved = if rest.as_os_str().is_empty() { new_path.clone() } else { new_path.join(rest) };
                        self.s.last_file = Some(moved.clone());
                        self.path = Some(moved);
                    }
                }
                self.explorer.refresh();
            }
        }
        Ok(())
    }

    fn name_prompt(&mut self, ctx: &egui::Context) {
        let Some(mut p) = self.prompt.take() else { return };
        let title = match p.kind {
            PromptKind::NewFile => "New file",
            PromptKind::NewFolder => "New folder",
            PromptKind::Rename => "Rename",
        };
        let mut keep = true;
        let mut submit = false;
        egui::Window::new(title)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                let place = if p.kind == PromptKind::Rename { p.target.parent() } else { Some(p.target.as_path()) };
                if let Some(dir) = place {
                    ui.weak(format!("in {}", dir.display()));
                }
                let edit = ui.add(egui::TextEdit::singleline(&mut p.name).desired_width(280.0).hint_text(
                    if p.kind == PromptKind::NewFolder { "folder name" } else { "name (.md is added if there's no extension)" },
                ));
                if std::mem::take(&mut p.focus) {
                    edit.request_focus();
                }
                submit = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if let Some(err) = &p.error {
                    ui.colored_label(ui.visuals().error_fg_color, err);
                }
                ui.horizontal(|ui| {
                    submit |= ui.button("OK").clicked();
                    if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                        keep = false;
                    }
                });
            });
        if keep && submit {
            match self.apply_prompt(p.kind, &p.target.clone(), &p.name.clone(), ctx) {
                Ok(()) => keep = false,
                Err(e) => {
                    p.error = Some(e);
                    p.focus = true;
                }
            }
        }
        if keep {
            self.prompt = Some(p);
        }
    }

    // ---------- dialogs ----------

    fn unsaved_dialog(&mut self, ctx: &egui::Context) {
        let Some(action) = self.pending.clone() else { return };
        egui::Window::new("rustpad")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.label(format!("Do you want to save changes to {}?", self.file_name()));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Save").clicked() {
                        self.pending = None;
                        if self.save() {
                            self.perform(action.clone(), ctx);
                        }
                    }
                    if ui.button("Don't Save").clicked() {
                        self.pending = None;
                        self.dirty = false;
                        self.perform(action, ctx);
                    }
                    if ui.button("Cancel").clicked() {
                        self.pending = None;
                    }
                });
            });
    }

    fn error_dialog(&mut self, ctx: &egui::Context) {
        let Some(msg) = self.error.clone() else { return };
        egui::Window::new("Error")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.label(msg);
                if ui.button("OK").clicked() {
                    self.error = None;
                }
            });
    }
}

impl eframe::App for Rustpad {
    // Clear the window to fully transparent; panels then paint a
    // background with the chosen opacity on top.
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = &ui.ctx().clone();
        let now = ctx.input(|i| i.time);

        let base = ctx.global_style().visuals.panel_fill;
        let alpha = (self.s.opacity * 255.0).round() as u8;
        let bg = egui::Color32::from_rgba_unmultiplied(base.r(), base.g(), base.b(), alpha);
        let bar_frame = egui::Frame::new().fill(bg).inner_margin(egui::Margin::symmetric(8, 4));
        let text_frame = egui::Frame::new().fill(bg).inner_margin(egui::Margin::same(10));

        // Intercept the window's X button when there are unsaved changes.
        if ctx.input(|i| i.viewport().close_requested()) && !self.allow_close && self.dirty {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.request(Pending::Exit, ctx);
        }

        // Open a file or folder dropped onto the window.
        if let Some(path) = ctx.input(|i| i.raw.dropped_files.first().map(|f| f.path().to_path_buf())) {
            if path.is_dir() {
                self.open_folder(path);
            } else {
                self.request(Pending::OpenPath(path), ctx);
            }
        }

        // Pick up files changed outside rustpad when the window regains focus.
        let focused = ctx.input(|i| i.viewport().focused.unwrap_or(true));
        if focused && !self.was_focused {
            self.explorer.refresh();
        }
        self.was_focused = focused;

        if self.pending.is_none() && self.error.is_none() && self.prompt.is_none() {
            self.handle_shortcuts(ctx, now);
        }

        // Autosave a named file shortly after typing stops.
        if self.s.autosave && self.dirty && self.path.is_some() {
            if let Some(t) = self.last_edit {
                let due = t + AUTOSAVE_DELAY;
                if now >= due {
                    self.save();
                } else {
                    ctx.request_repaint_after(Duration::from_secs_f64(due - now));
                }
            }
        }

        if !self.focus_mode {
            egui::Panel::top("menu").frame(bar_frame).show(ui, |ui| self.menu_bar(ui, ctx, now));
        }
        if self.find.open {
            egui::Panel::top("find").frame(bar_frame).show(ui, |ui| self.find_bar(ui, ctx, now));
        }
        if !self.focus_mode {
            egui::Panel::bottom("status").frame(bar_frame).show(ui, |ui| self.status_bar(ui));
        }
        if self.s.show_sidebar && !self.focus_mode {
            let side_frame = egui::Frame::new().fill(bg).inner_margin(egui::Margin::symmetric(8, 6));
            let action = egui::Panel::left("sidebar")
                .frame(side_frame)
                .resizable(true)
                .default_size(220.0)
                .show(ui, |ui| self.explorer.ui(ui, self.path.as_deref()))
                .inner;
            if let Some(action) = action {
                self.sidebar_action(action, ctx);
            }
        }
        match self.view() {
            View::Edit => {
                egui::CentralPanel::default().frame(text_frame).show(ui, |ui| self.editor(ui, now));
            }
            View::Preview => {
                egui::CentralPanel::default().frame(text_frame).show(ui, |ui| self.preview(ui, ctx, now));
            }
            View::Split => {
                let half = ui.available_width() / 2.0;
                egui::Panel::right("preview-pane")
                    .frame(text_frame)
                    .resizable(true)
                    .default_size(half)
                    .show(ui, |ui| self.preview(ui, ctx, now));
                egui::CentralPanel::default().frame(text_frame).show(ui, |ui| self.editor(ui, now));
            }
        }

        if self.focus_mode && now < self.focus_hint_until {
            egui::Area::new(egui::Id::unique("focus-hint"))
                .anchor(egui::Align2::CENTER_BOTTOM, [0.0, -16.0])
                .show(ctx, |ui| {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        ui.label("Focus mode: press F11 or Esc to exit");
                    });
                });
            ctx.request_repaint_after(Duration::from_secs_f64(self.focus_hint_until - now));
        }

        self.name_prompt(ctx);
        self.unsaved_dialog(ctx);
        self.error_dialog(ctx);

        let title = format!("{}{} - rustpad", if self.dirty { "*" } else { "" }, self.file_name());
        if title != self.title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.title = title;
        }

        // Persist settings once they stop changing (not on every slider tick).
        if self.s != self.saved_settings && !ctx.input(|i| i.pointer.any_down()) {
            self.s.save();
            self.saved_settings = self.s.clone();
        }
    }
}

/// Switch egui and the editor highlighting between the dark and light themes.
fn apply_theme(ctx: &egui::Context, light: bool) {
    ctx.set_theme(if light { egui::Theme::Light } else { egui::Theme::Dark });
    markdown::set_light(light);
}

/// Segoe UI Symbol, read from Windows at startup (not bundled), as a last
/// fallback for symbols such as the preview's copy-code icon that the
/// emoji font lacks.
fn add_symbol_font(ctx: &egui::Context) {
    use egui::epaint::text::{FontInsert, FontPriority, InsertFontFamily};
    let windir = std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into());
    let Ok(bytes) = std::fs::read(Path::new(&windir).join("Fonts").join("seguisym.ttf")) else { return };
    let families = [egui::FontFamily::Proportional, egui::FontFamily::Monospace, egui::FontFamily::Name("math".into())]
        .into_iter()
        .map(|family| InsertFontFamily { family, priority: FontPriority::Lowest })
        .collect();
    ctx.add_font(FontInsert::new("segoe-ui-symbol", egui::FontData::from_owned(bytes), families));
}

/// The window icon: the same logo that build.rs embeds in the .exe.
fn app_icon() -> egui::IconData {
    const SIZE: u32 = 128;
    egui::IconData { rgba: icon::rgba(SIZE), width: SIZE, height: SIZE }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh, empty folder for one test.
    fn temp_folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rustpad-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Runs one frame of the preview (or the editor, once it has switched).
    fn preview_frame(ctx: &egui::Context, app: &mut Rustpad, events: Vec<egui::Event>) -> egui::FullOutput {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 3000.0))),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            let ctx = ui.ctx().clone();
            egui::CentralPanel::default().show(ui, |ui| match app.s.view {
                View::Preview => app.preview(ui, &ctx, 0.0),
                _ => app.editor(ui, 0.0),
            });
        });
        // No GPU here to upload font textures to.
        out.textures_delta.clear();
        out
    }

    /// Where `needle` was drawn on screen, if it was.
    fn find_text(shapes: &[egui::epaint::ClippedShape], needle: &str) -> Option<egui::Pos2> {
        fn walk(shape: &egui::Shape, needle: &str) -> Option<egui::Pos2> {
            match shape {
                egui::Shape::Vec(v) => v.iter().find_map(|s| walk(s, needle)),
                egui::Shape::Text(t) => {
                    let text = t.galley.text();
                    let byte = text.find(needle)?;
                    let chars = text[..byte].chars().count() + 1;
                    Some(t.pos + t.galley.pos_from_cursor(CCursor::new(chars)).center().to_vec2())
                }
                _ => None,
            }
        }
        shapes.iter().find_map(|c| walk(&c.shape, needle))
    }

    #[test]
    fn clicking_preview_text_selects_its_source_line() {
        let text = "# Project notes\n\nSome **bold** paragraph text here.\n\n> [!NOTE]\n> Alerts render like on GitHub.\n\n## Tasks\n\n- [x] Write the parser\n- [ ] Add preview mode\n- [ ] Ship it\n\n| Feature | Status |\n|---------|--------|\n| Tables  | done   |\n| Images  | later  |\n\n```rust\nfn main() {\n    println!(\"hello\");\n}\n```\n\n1. First\n2. Second\n\nLast paragraph.\n";
        let cases = [
            ("Project notes", 0), ("paragraph", 2), ("Alerts render", 5), ("Tasks", 7),
            ("Write the parser", 9), ("Add preview mode", 10), ("Ship it", 11),
            ("Feature", 13), ("Tables", 15), ("later", 16),
            ("main()", 19), ("println", 20), ("First", 24), ("Second", 25), ("Last paragraph", 27),
        ];
        let mut wrong = Vec::new();
        for (needle, want) in cases {
            let ctx = egui::Context::default();
            let mut app = Rustpad::new(Settings::default());
            app.text = text.to_owned();
            app.s.view = View::Preview;
            preview_frame(&ctx, &mut app, vec![]);
            let out = preview_frame(&ctx, &mut app, vec![]);
            let pos = find_text(&out.shapes, needle).unwrap_or_else(|| panic!("{needle:?} wasn't drawn"));

            let button = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };
            preview_frame(&ctx, &mut app, vec![egui::Event::PointerMoved(pos), button(true)]);
            preview_frame(&ctx, &mut app, vec![button(false)]);

            assert_eq!(app.s.view, View::Edit, "clicking {needle:?} should switch to the editor");
            let sel = app.selection(&ctx).expect("a selection");
            let (a, b) = (char_to_byte(&app.text, sel.start), char_to_byte(&app.text, sel.end));
            let got = app.text[..a].matches('\n').count();
            let line = text.lines().nth(want).unwrap();
            if got != want || &app.text[a..b] != line {
                wrong.push(format!("{needle:?}: want line {want} {line:?}, got line {got} {:?}", &app.text[a..b]));
            }
            // The editor takes focus once it's drawn.
            preview_frame(&ctx, &mut app, vec![]);
            assert!(ctx.memory(|m| m.has_focus(editor_id())), "editor focused after clicking {needle:?}");
        }
        assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
    }

    /// Renders `text` in the preview and returns what was drawn.
    fn render_preview(text: &str) -> (egui::Context, Rustpad, egui::FullOutput) {
        let ctx = egui::Context::default();
        let mut app = Rustpad::new(Settings::default());
        app.text = text.to_owned();
        app.s.view = View::Preview;
        preview_frame(&ctx, &mut app, vec![]);
        let out = preview_frame(&ctx, &mut app, vec![]);
        (ctx, app, out)
    }

    #[test]
    fn dollar_amounts_stay_plain_text() {
        let (_, _, out) = render_preview("It costs $5 and $10 today.\n");
        let drawn: String = out
            .shapes
            .iter()
            .filter_map(|c| match &c.shape {
                egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
                _ => None,
            })
            .collect();
        assert_eq!(drawn, "It costs $5 and $10 today.");
    }

    #[test]
    fn clicking_maths_jumps_to_its_lines() {
        let text = "# Maths\n\nInline $x^2$ here.\n\n$$\n\\frac{a}{b}\n$$\n\nAfter the block.\n";
        let (ctx, mut app, out) = render_preview(text);
        // The display formula is drawn: find its numerator ("a", or maths
        // italic "𝑎" once another test has loaded Cambria Math).
        let pos = out.shapes.iter().find_map(|c| match &c.shape {
            egui::Shape::Text(t) if matches!(t.galley.text(), "a" | "𝑎") => Some(t.pos + t.galley.rect.center().to_vec2()),
            _ => None,
        });
        let pos = pos.expect("numerator drawn");
        let button = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        preview_frame(&ctx, &mut app, vec![egui::Event::PointerMoved(pos), button(true)]);
        preview_frame(&ctx, &mut app, vec![button(false)]);
        assert_eq!(app.s.view, View::Edit);
        let sel = app.selection(&ctx).unwrap();
        let line = app.text[..char_to_byte(&app.text, sel.start)].matches('\n').count();
        assert!((4..=6).contains(&line), "clicked the formula, got line {line}");
    }

    #[test]
    fn clicking_a_link_or_checkbox_does_not_jump() {
        let ctx = egui::Context::default();
        let mut app = Rustpad::new(Settings::default());
        app.text = "See [the docs](https://example.com) now.\n".to_owned();
        app.s.view = View::Preview;
        preview_frame(&ctx, &mut app, vec![]);
        let out = preview_frame(&ctx, &mut app, vec![]);
        let pos = find_text(&out.shapes, "the docs").expect("link drawn");
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        preview_frame(&ctx, &mut app, vec![egui::Event::PointerMoved(pos), button(true)]);
        preview_frame(&ctx, &mut app, vec![button(false)]);
        assert_eq!(app.s.view, View::Preview);
    }

    #[test]
    fn names_are_checked_and_get_md() {
        assert!(check_name("notes").is_ok());
        assert!(check_name("").is_err());
        assert!(check_name("a/b").is_err());
        assert!(check_name("what?").is_err());
        assert_eq!(with_md("notes"), "notes.md");
        assert_eq!(with_md("Notes.MD"), "Notes.MD");
    }

    #[test]
    fn new_file_is_created_as_md_and_opened() {
        let dir = temp_folder("newfile");
        let ctx = egui::Context::default();
        let mut app = Rustpad::new(Settings::default());
        app.open_folder(dir.clone());

        app.apply_prompt(PromptKind::NewFile, &dir, "todo", &ctx).unwrap();
        let file = dir.join("todo.md");
        assert!(file.is_file());
        assert_eq!(app.path.as_deref(), Some(file.as_path()));

        // Creating it again is refused rather than overwriting.
        assert!(app.apply_prompt(PromptKind::NewFile, &dir, "todo.md", &ctx).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn switching_files_autosaves_the_current_one() {
        let dir = temp_folder("switch");
        let ctx = egui::Context::default();
        let mut app = Rustpad::new(Settings::default());
        std::fs::write(dir.join("a.md"), "").unwrap();
        std::fs::write(dir.join("b.md"), "").unwrap();

        app.load(dir.join("a.md"));
        app.text = "edited".into();
        app.edited(0.0);
        app.request(Pending::OpenPath(dir.join("b.md")), &ctx);

        assert_eq!(std::fs::read_to_string(dir.join("a.md")).unwrap(), "edited");
        assert_eq!(app.path.as_deref(), Some(dir.join("b.md").as_path()));
        assert!(app.pending.is_none());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn renaming_a_folder_keeps_the_open_file() {
        let dir = temp_folder("rename");
        let ctx = egui::Context::default();
        let mut app = Rustpad::new(Settings::default());
        app.apply_prompt(PromptKind::NewFolder, &dir, "study", &ctx).unwrap();
        app.apply_prompt(PromptKind::NewFile, &dir.join("study"), "week1", &ctx).unwrap();

        app.apply_prompt(PromptKind::Rename, &dir.join("study"), "exams", &ctx).unwrap();
        let moved = dir.join("exams").join("week1.md");
        assert!(moved.is_file());
        assert_eq!(app.path.as_deref(), Some(moved.as_path()));

        // Renaming a file keeps it a .md file.
        app.apply_prompt(PromptKind::Rename, &moved, "final", &ctx).unwrap();
        assert!(dir.join("exams").join("final.md").is_file());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
