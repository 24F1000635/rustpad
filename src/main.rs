// Hide the console window in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eframe::egui;
use std::path::PathBuf;

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Untitled.md - rustpad")
            .with_transparent(true)
            .with_inner_size([900.0, 600.0])
            .with_min_inner_size([300.0, 200.0]),
        ..Default::default()
    };

    // Allow "notepad.exe somefile.txt" (and drag-a-file-onto-the-exe).
    let start_file = std::env::args().nth(1).map(PathBuf::from);

    eframe::run_native(
        "rustpad",
        options,
        Box::new(move |cc| {
            // Always dark, regardless of the Windows light/dark setting.
            cc.egui_ctx.set_theme(egui::Theme::Dark);
            let mut app = Notepad::default();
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

struct Notepad {
    text: String,
    path: Option<PathBuf>,
    dirty: bool,
    word_wrap: bool,
    font_size: f32,
    pending: Option<Pending>,
    allow_close: bool,
    error: Option<String>,
    cursor: (usize, usize),
    /// Background opacity: 0.0 = fully see-through, 1.0 = solid.
    opacity: f32,
}

fn is_markdown(path: &std::path::Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("md"))
}

fn md_dialog() -> rfd::FileDialog {
    rfd::FileDialog::new().add_filter("Markdown files", &["md"])
}

impl Default for Notepad {
    fn default() -> Self {
        Self {
            text: String::new(),
            path: None,
            dirty: false,
            word_wrap: true,
            font_size: 15.0,
            pending: None,
            allow_close: false,
            error: None,
            cursor: (1, 1),
            opacity: 0.6,
        }
    }
}

impl Notepad {
    fn file_name(&self) -> String {
        self.path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Untitled.md".to_owned())
    }

    fn title(&self) -> String {
        format!(
            "{}{} - rustpad",
            if self.dirty { "*" } else { "" },
            self.file_name()
        )
    }

    fn load(&mut self, path: PathBuf) {
        if !is_markdown(&path) {
            self.error = Some(format!(
                "This notepad only opens Markdown (.md) files.\n{} is not one.",
                path.display()
            ));
            return;
        }
        match std::fs::read(&path) {
            Ok(bytes) => {
                self.text = String::from_utf8_lossy(&bytes).replace("\r\n", "\n");
                self.path = Some(path);
                self.dirty = false;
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
        // Save with Windows line endings, like classic Notepad.
        let content = self.text.replace('\n', "\r\n");
        match std::fs::write(&path, content) {
            Ok(()) => {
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
                self.dirty = false;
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

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        use egui::{Key, KeyboardShortcut, Modifiers};
        let ctrl = |k| KeyboardShortcut::new(Modifiers::COMMAND, k);
        let ctrl_shift = |k| KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, k);

        // Check the more specific shortcut (Ctrl+Shift+S) before Ctrl+S.
        if ctx.input_mut(|i| i.consume_shortcut(&ctrl_shift(Key::S))) {
            self.save_as();
        }
        if ctx.input_mut(|i| i.consume_shortcut(&ctrl(Key::S))) {
            self.save();
        }
        if ctx.input_mut(|i| i.consume_shortcut(&ctrl(Key::N))) {
            self.request(Pending::New, ctx);
        }
        if ctx.input_mut(|i| i.consume_shortcut(&ctrl(Key::O))) {
            self.request(Pending::Open, ctx);
        }
        if ctx.input_mut(|i| i.consume_shortcut(&ctrl(Key::Plus)))
            || ctx.input_mut(|i| i.consume_shortcut(&ctrl(Key::Equals)))
        {
            self.font_size = (self.font_size + 1.0).min(72.0);
        }
        if ctx.input_mut(|i| i.consume_shortcut(&ctrl(Key::Minus))) {
            self.font_size = (self.font_size - 1.0).max(8.0);
        }
        if ctx.input_mut(|i| i.consume_shortcut(&ctrl(Key::Num0))) {
            self.font_size = 15.0;
        }
    }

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

impl eframe::App for Notepad {
    // Clear the window to fully transparent; panels then paint a
    // background with the chosen opacity on top.
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = &ui.ctx().clone();
        let base = ctx.global_style().visuals.panel_fill;
        let bg = egui::Color32::from_rgba_unmultiplied(
            base.r(),
            base.g(),
            base.b(),
            (self.opacity * 255.0).round() as u8,
        );
        let bar_frame = egui::Frame::new().fill(bg).inner_margin(egui::Margin::symmetric(8, 4));
        let text_frame = egui::Frame::new().fill(bg).inner_margin(egui::Margin::same(8));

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

        if self.pending.is_none() {
            self.handle_shortcuts(ctx);
        }

        egui::Panel::top("menu").frame(bar_frame).show(ui, |ui| {
            egui::MenuBar::new().ui(ui, |ui| {
                ui.menu_button("File", |ui| {
                    if ui.button("New            Ctrl+N").clicked() {
                        ui.close();
                        self.request(Pending::New, ctx);
                    }
                    if ui.button("Open...        Ctrl+O").clicked() {
                        ui.close();
                        self.request(Pending::Open, ctx);
                    }
                    if ui.button("Save           Ctrl+S").clicked() {
                        ui.close();
                        self.save();
                    }
                    if ui.button("Save As...  Ctrl+Shift+S").clicked() {
                        ui.close();
                        self.save_as();
                    }
                    ui.separator();
                    if ui.button("Exit").clicked() {
                        ui.close();
                        self.request(Pending::Exit, ctx);
                    }
                });
                ui.menu_button("Format", |ui| {
                    ui.checkbox(&mut self.word_wrap, "Word Wrap");
                });
                ui.menu_button("View", |ui| {
                    if ui.button("Zoom In       Ctrl+Plus").clicked() {
                        self.font_size = (self.font_size + 1.0).min(72.0);
                    }
                    if ui.button("Zoom Out      Ctrl+Minus").clicked() {
                        self.font_size = (self.font_size - 1.0).max(8.0);
                    }
                    if ui.button("Restore Zoom  Ctrl+0").clicked() {
                        self.font_size = 15.0;
                    }
                    ui.separator();
                    ui.label("Background opacity");
                    ui.add(egui::Slider::new(&mut self.opacity, 0.0..=1.0).show_value(false));
                });
            });
        });

        egui::Panel::bottom("status").frame(bar_frame).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(format!("Ln {}, Col {}", self.cursor.0, self.cursor.1));
                ui.separator();
                ui.label(format!("{} characters", self.text.chars().count()));
                ui.separator();
                ui.label(format!("{:.0}%", self.font_size / 15.0 * 100.0));
                ui.separator();
                ui.label("Markdown  ·  Windows (CRLF)  ·  UTF-8");
            });
        });

        egui::CentralPanel::default().frame(text_frame).show(ui, |ui| {
            let mut scroll = egui::ScrollArea::both().auto_shrink([false, false]);
            if self.word_wrap {
                scroll = egui::ScrollArea::vertical().auto_shrink([false, false]);
            }
            scroll.show(ui, |ui| {
                let font = egui::FontId::monospace(self.font_size);
                let wrap = self.word_wrap;
                let layout_font = font.clone();
                // Lay text out ourselves so word wrap can be switched off
                // (wrap width = infinity means "never wrap").
                let mut layouter = move |ui: &egui::Ui, text: &dyn egui::TextBuffer, wrap_width: f32| {
                    let job = egui::text::LayoutJob::simple(
                        text.as_str().to_owned(),
                        layout_font.clone(),
                        ui.visuals().text_color(),
                        if wrap { wrap_width } else { f32::INFINITY },
                    );
                    ui.ctx().fonts_mut(|f| f.layout_job(job))
                };
                let editor = egui::TextEdit::multiline(&mut self.text)
                    .font(font)
                    .frame(egui::Frame::NONE)
                    .lock_focus(true)
                    .desired_rows(1)
                    .desired_width(f32::INFINITY)
                    .min_size(ui.available_size())
                    .layouter(&mut layouter);
                let output = editor.show(ui);
                if output.response.changed() {
                    self.dirty = true;
                }
                if let Some(range) = output.cursor_range {
                    let idx: usize = range.primary.index.into();
                    let before: String = self.text.chars().take(idx).collect();
                    let line = before.matches('\n').count() + 1;
                    let col = before.rsplit('\n').next().map_or(0, |s| s.chars().count()) + 1;
                    self.cursor = (line, col);
                }
            });
        });

        self.unsaved_dialog(ctx);
        self.error_dialog(ctx);

        let title = self.title();
        ctx.send_viewport_cmd(egui::ViewportCommand::Title(title));
    }
}
