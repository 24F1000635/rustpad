// Hide the console window in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod markdown;
mod settings;

use eframe::egui;
use egui::text::{CCursor, CCursorRange};
use egui::text_edit::TextEditState;
use settings::{DEFAULT_FONT_SIZE, Settings};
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

    // "rustpad.exe notes.md" (or a file dropped on the exe) wins;
    // otherwise reopen the file from last time.
    let start_file = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .or_else(|| settings.last_file.clone().filter(|p| p.is_file()));

    eframe::run_native(
        "rustpad",
        options,
        Box::new(move |cc| {
            // Always dark, regardless of the Windows light/dark setting.
            cc.egui_ctx.set_theme(egui::Theme::Dark);
            let mut app = Rustpad::new(settings);
            if let Some(path) = start_file {
                app.load(path);
            }
            Ok(Box::new(app))
        }),
    )
}

/// What to do once the user has dealt with unsaved changes.
#[derive(Clone, Copy, PartialEq)]
enum Pending {
    New,
    Open,
    Exit,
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
}

fn is_markdown(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("md"))
}

fn md_dialog() -> rfd::FileDialog {
    rfd::FileDialog::new().add_filter("Markdown files", &["md"])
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
        }
    }

    fn file_name(&self) -> String {
        self.path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Untitled.md".to_owned())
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
        if !is_markdown(&path) {
            self.error = Some(format!(
                "rustpad only opens Markdown (.md) files.\n{} is not one.",
                path.display()
            ));
            return;
        }
        match std::fs::read(&path) {
            Ok(bytes) => {
                self.text = String::from_utf8_lossy(&bytes).replace("\r\n", "\n");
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
                // Whatever name was typed, the file is saved as .md.
                if !is_markdown(&path) {
                    let mut name = path.file_name().unwrap_or_default().to_os_string();
                    name.push(".md");
                    path.set_file_name(name);
                }
                self.write_to(path)
            }
            None => false,
        }
    }

    fn write_to(&mut self, path: PathBuf) -> bool {
        self.last_edit = None;
        // Save with Windows line endings, like classic Notepad.
        match std::fs::write(&path, self.text.replace('\n', "\r\n")) {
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

    /// Run an action, first asking about unsaved changes if needed.
    fn request(&mut self, action: Pending, ctx: &egui::Context) {
        if self.dirty {
            self.pending = Some(action);
        } else {
            self.perform(action, ctx);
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

    /// Wrap the selection in Markdown markers, e.g. `**` for bold.
    fn wrap_selection(&mut self, ctx: &egui::Context, before: &str, after: &str, now: f64) {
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
            self.wrap_selection(ctx, "**", "**", now);
        }
        if pressed(ctrl, Key::I) {
            self.wrap_selection(ctx, "*", "*", now);
        }
        if pressed(ctrl, Key::K) {
            self.wrap_selection(ctx, "[", "](https://)", now);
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
                    self.wrap_selection(ctx, "**", "**", now);
                }
                if item(ui, "Italic", "Ctrl+I") {
                    self.wrap_selection(ctx, "*", "*", now);
                }
                if item(ui, "Link", "Ctrl+K") {
                    self.wrap_selection(ctx, "[", "](https://)", now);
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
                ui.checkbox(&mut self.s.word_wrap, "Word wrap");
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

        let scroll = if wrap { egui::ScrollArea::vertical() } else { egui::ScrollArea::both() };
        scroll.auto_shrink([false, false]).show(ui, |ui| {
            let mut layouter = move |ui: &egui::Ui, buf: &dyn egui::TextBuffer, wrap_width: f32| {
                let text = buf.as_str();
                // Matches are computed from the text being laid out, so they always fit it.
                let matches = if find_open { markdown::find_all(text, &query, match_case) } else { Vec::new() };
                let current = current.as_ref().filter(|c| matches.contains(*c));
                let width = if wrap { wrap_width } else { f32::INFINITY };
                let job = markdown::layout(text, font_size, width, &matches, current);
                ui.ctx().fonts_mut(|f| f.layout_job(job))
            };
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
            if std::mem::take(&mut self.find.scroll) {
                if let Some(r) = &self.find.current {
                    let at = CCursor::new(byte_to_char(&self.text, r.start));
                    let rect = output.galley.pos_from_cursor(at).translate(output.galley_pos.to_vec2());
                    ui.scroll_to_rect(rect, Some(egui::Align::Center));
                }
            }
        });
    }

    // ---------- dialogs ----------

    fn unsaved_dialog(&mut self, ctx: &egui::Context) {
        let Some(action) = self.pending else { return };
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
                            self.perform(action, ctx);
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
            self.pending = Some(Pending::Exit);
        }

        // Open a file dropped onto the window.
        if let Some(path) = ctx.input(|i| i.raw.dropped_files.first().map(|f| f.path().to_path_buf())) {
            if self.dirty {
                self.error = Some("Save or discard your changes before opening another file.".into());
            } else {
                self.load(path);
            }
        }

        if self.pending.is_none() && self.error.is_none() {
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
        egui::CentralPanel::default().frame(text_frame).show(ui, |ui| self.editor(ui, now));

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

/// A small generated icon: dark rounded square with "text lines",
/// the first one blue like a Markdown heading.
fn app_icon() -> egui::IconData {
    const N: u32 = 64;
    let size = N as f32;
    let mut rgba = Vec::with_capacity((N * N * 4) as usize);
    for y in 0..N {
        for x in 0..N {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let radius = 14.0;
            let cx = fx.clamp(radius, size - radius);
            let cy = fy.clamp(radius, size - radius);
            let dist = ((fx - cx).powi(2) + (fy - cy).powi(2)).sqrt();
            let coverage = (radius - dist + 0.5).clamp(0.0, 1.0);

            let bar = |top: f32, right: f32| fy >= top && fy < top + 6.0 && (14.0..right).contains(&fx);
            let color = if bar(16.0, 50.0) {
                [97, 175, 239]
            } else if bar(29.0, 44.0) || bar(42.0, 50.0) {
                [220, 223, 228]
            } else {
                [40, 44, 52]
            };
            rgba.extend_from_slice(&[color[0], color[1], color[2], (coverage * 255.0) as u8]);
        }
    }
    egui::IconData { rgba, width: N, height: N }
}
