//! VS Code–style folder sidebar: a tree of sub-folders and the files rustpad can open.
//! The sidebar only reports what the user clicked (an [`Action`]);
//! main.rs carries it out, so file handling stays in one place.

use eframe::egui;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

pub enum Action {
    Open(PathBuf),
    NewFile(PathBuf),
    NewFolder(PathBuf),
    Rename(PathBuf),
    Reveal(PathBuf),
    OpenFolder,
}

#[derive(Clone)]
struct Entry {
    path: PathBuf,
    name: String,
    is_dir: bool,
}

#[derive(Default)]
pub struct Explorer {
    pub root: Option<PathBuf>,
    expanded: HashSet<PathBuf>,
    /// Directory listings, re-read after `refresh()`.
    cache: HashMap<PathBuf, Vec<Entry>>,
}

/// Sub-folders and files rustpad can open in `dir`, folders first, sorted by name.
/// Hidden (dot) entries are skipped.
fn read_dir(dir: &Path) -> Vec<Entry> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut entries: Vec<Entry> = rd
        .flatten()
        .filter_map(|e| {
            let path = e.path();
            let name = e.file_name().to_string_lossy().into_owned();
            let is_dir = e.file_type().ok()?.is_dir();
            (!name.starts_with('.') && (is_dir || crate::formats::is_supported(&path))).then_some(Entry { path, name, is_dir })
        })
        .collect();
    entries.sort_by_key(|e| (!e.is_dir, e.name.to_lowercase()));
    entries
}

impl Explorer {
    pub fn open(&mut self, root: PathBuf) {
        self.root = Some(root);
        self.expanded.clear();
        self.refresh();
    }

    pub fn close(&mut self) {
        self.root = None;
        self.expanded.clear();
        self.refresh();
    }

    pub fn refresh(&mut self) {
        self.cache.clear();
    }

    pub fn expand(&mut self, dir: &Path) {
        self.expanded.insert(dir.to_path_buf());
    }

    fn entries(&mut self, dir: &Path) -> Vec<Entry> {
        self.cache.entry(dir.to_path_buf()).or_insert_with(|| read_dir(dir)).clone()
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, current: Option<&Path>) -> Option<Action> {
        let mut action = None;
        let Some(root) = self.root.clone() else {
            ui.add_space(12.0);
            ui.vertical_centered(|ui| {
                ui.weak("No folder open");
                ui.add_space(6.0);
                if ui.button("Open Folder...").clicked() {
                    action = Some(Action::OpenFolder);
                }
            });
            return action;
        };

        let title = root.file_name().map_or_else(|| root.display().to_string(), |n| n.to_string_lossy().into_owned());
        ui.horizontal(|ui| {
            ui.strong(title.to_uppercase()).on_hover_text(root.display().to_string());
        });
        ui.horizontal(|ui| {
            if ui.small_button("+ File").on_hover_text("New file (.md if you don't type an extension)").clicked() {
                action = Some(Action::NewFile(root.clone()));
            }
            if ui.small_button("+ Folder").on_hover_text("New folder").clicked() {
                action = Some(Action::NewFolder(root.clone()));
            }
            if ui.small_button("Refresh").clicked() {
                self.refresh();
            }
        });
        ui.separator();

        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            if self.entries(&root).is_empty() {
                ui.weak(if crate::formats::MD_ONLY { "No .md files here yet.\nUse + File to create one." } else { "No files here yet.\nUse + File to create one." });
            }
            self.tree(ui, &root, 0, current, &mut action);
            // Right-click on empty space below the tree.
            let rest = ui.allocate_response(ui.available_size().max(egui::vec2(1.0, 24.0)), egui::Sense::click());
            rest.context_menu(|ui| folder_menu(ui, &root, &mut action));
        });
        action
    }

    fn tree(&mut self, ui: &mut egui::Ui, dir: &Path, depth: usize, current: Option<&Path>, action: &mut Option<Action>) {
        for e in self.entries(dir) {
            let open = self.expanded.contains(&e.path);
            let label = if e.is_dir {
                format!("{} {}", if open { "v" } else { ">" }, e.name)
            } else {
                format!("   {}", e.name)
            };
            let selected = !e.is_dir && current == Some(e.path.as_path());
            let resp = ui
                .horizontal(|ui| {
                    ui.add_space(depth as f32 * 12.0);
                    ui.selectable_label(selected, label)
                })
                .inner
                .on_hover_text(e.path.display().to_string());

            if resp.clicked() {
                if e.is_dir {
                    if open {
                        self.expanded.remove(&e.path);
                    } else {
                        self.expanded.insert(e.path.clone());
                    }
                } else {
                    *action = Some(Action::Open(e.path.clone()));
                }
            }
            resp.context_menu(|ui| {
                if e.is_dir {
                    folder_menu(ui, &e.path, action);
                } else if ui.button("Open").clicked() {
                    *action = Some(Action::Open(e.path.clone()));
                }
                if ui.button("Rename...").clicked() {
                    *action = Some(Action::Rename(e.path.clone()));
                }
                if ui.button("Reveal in File Explorer").clicked() {
                    *action = Some(Action::Reveal(e.path.clone()));
                }
            });

            if e.is_dir && open {
                self.tree(ui, &e.path, depth + 1, current, action);
            }
        }
    }
}

fn folder_menu(ui: &mut egui::Ui, dir: &Path, action: &mut Option<Action>) {
    if ui.button("New File...").clicked() {
        *action = Some(Action::NewFile(dir.to_path_buf()));
    }
    if ui.button("New Folder...").clicked() {
        *action = Some(Action::NewFolder(dir.to_path_buf()));
    }
}
