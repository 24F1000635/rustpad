# rustpad.md

A lightweight, Markdown-only notepad for Windows: dark, see-through and always ready to sit on top of whatever you're working on. Written in Rust with [egui](https://github.com/emilk/egui).

- **One ~6 MB portable `.exe`.** No installer and no runtimes to install.
- **Markdown only:** opens and saves `.md` files, with syntax highlighting as you type.
- **Folders like VS Code:** open a folder, browse its notes in a sidebar, and create files and folders.
- **Transparent and dark:** set the opacity, pin it on top and take notes over a video, docs or code.

## Install

1. Go to [**Releases**](https://github.com/24F1000635/rustpad.md/releases/latest) and download `rustpad.exe`.
2. Double-click it.

Windows may say **"Windows protected your PC"** because the app isn't code-signed. Click **More info → Run anyway**.

**To open `.md` files with rustpad by default:** right-click a `.md` file → **Open with** → **Choose another app** → **More apps** → **Look for another app on this PC** → pick `rustpad.exe` → tick **Always**.

## Features

| Feature | How |
|---|---|
| Open a folder in a sidebar | *File → Open Folder* (`Ctrl+Shift+O`), or drop a folder on the window |
| New file / new folder | **+ File** / **+ Folder** in the sidebar, or right-click a folder |
| Rename, Reveal in File Explorer | Right-click a file or folder |
| Show or hide the sidebar | `Ctrl+Shift+E` |
| Markdown highlighting | Headings, **bold**, *italic*, `code`, code blocks, links, quotes, lists, `- [ ]` checkboxes |
| Transparent window | *View → Background opacity* |
| Always on top | `Ctrl+T` |
| Focus mode (hides the menu and status bar) | `F11` (or `Esc` to exit) |
| Find / Replace | `Ctrl+F` / `Ctrl+H` |
| Bold / Italic / Link the selection | `Ctrl+B` / `Ctrl+I` / `Ctrl+K` |
| Autosave | On by default (*File → Autosave*): saves 2 s after you stop typing and when you switch files, once the file has a name |
| Word, character and **LLM token** counts | Status bar (tokens ≈ characters ÷ 4) |
| Remembers your settings, last folder and last file | Stored in `%APPDATA%\rustpad\settings.ini` |
| Open by drag and drop | Drop a `.md` file or a folder onto the window or the `.exe` |

### All shortcuts

| Action | Keys |
|---|---|
| New / Open / Save / Save As | `Ctrl+N` / `Ctrl+O` / `Ctrl+S` / `Ctrl+Shift+S` |
| Open folder / Toggle sidebar | `Ctrl+Shift+O` / `Ctrl+Shift+E` |
| Find / Replace | `Ctrl+F` / `Ctrl+H` |
| Bold / Italic / Link | `Ctrl+B` / `Ctrl+I` / `Ctrl+K` |
| Always on top | `Ctrl+T` |
| Focus mode | `F11` |
| Zoom in / out / reset | `Ctrl+Plus` / `Ctrl+Minus` / `Ctrl+0` |
| Undo / Redo | `Ctrl+Z` / `Ctrl+Y` |

## Build from source

Requires [Rust](https://rustup.rs) and, on Windows, the Visual Studio C++ Build Tools.

```
cargo build --release
```

The app is at `target\release\rustpad.exe`. To publish a new release, push a version tag (for example `git tag v0.3.0 && git push origin v0.3.0`). GitHub Actions then builds the `.exe` and attaches it to a release.
