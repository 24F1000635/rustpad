//! Settings remembered between runs, stored as a tiny `key = value` file in
//! %APPDATA%\rustpad\settings.ini (no serialization dependency needed).

use std::path::PathBuf;

/// What the main area shows.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum View {
    Edit,
    /// Rendered Markdown, like a README on GitHub.
    Preview,
    /// Editor on the left, preview on the right.
    Split,
}

impl View {
    fn as_str(self) -> &'static str {
        match self {
            View::Edit => "edit",
            View::Preview => "preview",
            View::Split => "split",
        }
    }
}

#[derive(Clone, PartialEq)]
pub struct Settings {
    /// Background opacity: 0.0 = fully see-through, 1.0 = solid.
    pub opacity: f32,
    pub font_size: f32,
    pub word_wrap: bool,
    pub always_on_top: bool,
    pub autosave: bool,
    pub last_file: Option<PathBuf>,
    pub last_folder: Option<PathBuf>,
    pub show_sidebar: bool,
    pub view: View,
    /// Light theme instead of the default dark one.
    pub light: bool,
}

pub const DEFAULT_FONT_SIZE: f32 = 15.0;

impl Default for Settings {
    fn default() -> Self {
        Self {
            opacity: 0.6,
            font_size: DEFAULT_FONT_SIZE,
            word_wrap: true,
            always_on_top: false,
            autosave: true,
            last_file: None,
            last_folder: None,
            show_sidebar: true,
            view: View::Edit,
            light: false,
        }
    }
}

fn settings_path() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|dir| PathBuf::from(dir).join("rustpad").join("settings.ini"))
}

impl Settings {
    pub fn load() -> Self {
        let mut s = Self::default();
        let Some(text) = settings_path().and_then(|p| std::fs::read_to_string(p).ok()) else {
            return s;
        };
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else { continue };
            let value = value.trim();
            let flag = value == "true";
            match key.trim() {
                "opacity" => s.opacity = value.parse().map_or(s.opacity, |v: f32| v.clamp(0.0, 1.0)),
                "font_size" => s.font_size = value.parse().map_or(s.font_size, |v: f32| v.clamp(8.0, 72.0)),
                "word_wrap" => s.word_wrap = flag,
                "always_on_top" => s.always_on_top = flag,
                "autosave" => s.autosave = flag,
                "last_file" if !value.is_empty() => s.last_file = Some(PathBuf::from(value)),
                "last_folder" if !value.is_empty() => s.last_folder = Some(PathBuf::from(value)),
                "show_sidebar" => s.show_sidebar = flag,
                "theme" => s.light = value == "light",
                "view" => {
                    s.view = match value {
                        "preview" => View::Preview,
                        "split" => View::Split,
                        _ => View::Edit,
                    }
                }
                _ => {}
            }
        }
        s
    }

    pub fn save(&self) {
        let Some(path) = settings_path() else { return };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let show = |p: &Option<PathBuf>| p.as_ref().map(|p| p.display().to_string()).unwrap_or_default();
        let text = format!(
            "opacity = {}\nfont_size = {}\nword_wrap = {}\nalways_on_top = {}\nautosave = {}\nlast_file = {}\nlast_folder = {}\nshow_sidebar = {}\nview = {}\ntheme = {}\n",
            self.opacity,
            self.font_size,
            self.word_wrap,
            self.always_on_top,
            self.autosave,
            show(&self.last_file),
            show(&self.last_folder),
            self.show_sidebar,
            self.view.as_str(),
            if self.light { "light" } else { "dark" },
        );
        let _ = std::fs::write(path, text);
    }
}
