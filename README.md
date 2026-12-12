# rustpad.md

A minimal Markdown-only notepad for Windows, written in Rust with [egui](https://github.com/emilk/egui).

## Features

- Opens and saves **`.md` files only** (any name you save under gets `.md` added)
- **Dark theme** with a **transparent window**: adjust it in *View → Background opacity*
- New / Open / Save / Save As, with a prompt before discarding unsaved changes
- Word wrap toggle, zoom, line/column status bar
- Drag a `.md` file onto the window or the `.exe` to open it

## Shortcuts

| Action | Keys |
|---|---|
| New | Ctrl+N |
| Open | Ctrl+O |
| Save | Ctrl+S |
| Save As | Ctrl+Shift+S |
| Zoom in / out / reset | Ctrl+Plus / Ctrl+Minus / Ctrl+0 |

## Build

Requires Rust and, on Windows, the Visual Studio C++ Build Tools.

```
cargo build --release
```

The app is at `target\release\rustpad.exe`.
