# rustpad

my own notepad for windows, made in rust. it opens any text file (.md, .tex, .txt, .py, .json, .csv, whatever), it's dark (or light if you want) and the window is see-through and it can stay always on top, so i can keep notes on top of a video or docs or whatever i'm working on.

it's one small `.exe` (around 7 MB). no installer, nothing else to install.

## which one do i get

every release has two exes, pick one:

| | opens | get it if |
|---|---|---|
| **`rustpad.exe`** | every kind of text file - .md and .tex with preview, anything else (.txt, .py, .js, .json, .csv, .html, .ini, .log...) as plain text | you want it as your everyday notepad |
| **`rustpad-md.exe`** | only .md files | you just want a markdown notes app and nothing else |

both are the same app with the same features for .md files, the md one just won't open anything else.

## install

easiest way: copy this into powershell (or windows terminal) and press enter. it downloads the latest exe into your Downloads folder and opens it

**full version (all text files):**

```powershell
$ProgressPreference='SilentlyContinue'; iwr https://github.com/24F1000635/rustpad/releases/latest/download/rustpad.exe -OutFile "$HOME\Downloads\rustpad.exe"; start "$HOME\Downloads\rustpad.exe"
```

**just .md:**

```powershell
$ProgressPreference='SilentlyContinue'; iwr https://github.com/24F1000635/rustpad/releases/latest/download/rustpad-md.exe -OutFile "$HOME\Downloads\rustpad-md.exe"; start "$HOME\Downloads\rustpad-md.exe"
```

using cmd instead? these just download it:

```bat
curl -L -o "%USERPROFILE%\Downloads\rustpad.exe" https://github.com/24F1000635/rustpad/releases/latest/download/rustpad.exe
```

```bat
curl -L -o "%USERPROFILE%\Downloads\rustpad-md.exe" https://github.com/24F1000635/rustpad/releases/latest/download/rustpad-md.exe
```

run the same command again any time to update to the newest version (close rustpad first).

or do it by hand:

1. go to [releases](https://github.com/24F1000635/rustpad/releases/latest) and download `rustpad.exe` or `rustpad-md.exe`
2. double-click it

windows might say "Windows protected your PC" because the exe isn't signed. click **More info → Run anyway**.

if you want a file type (like .md or .txt) to open in rustpad by default: right-click one → Open with → Choose another app → More apps → Look for another app on this PC → pick the rustpad exe → tick Always.

## what it can do

- **preview like github** - `Ctrl+Shift+V` shows the file rendered (tables, task lists, code blocks, `> [!NOTE]` alerts, footnotes, local images). `Ctrl+\` puts the editor and preview side by side. you can tick `- [ ]` boxes right in the preview, and clicking a link to another .md file opens it in rustpad. click any line in the preview and it jumps to that line in the editor (highlighted) so you don't have to go looking for it
- **latex math** in the preview - `$E = mc^2$` inline or `$$ ... $$` on its own line. fractions, roots, powers and subscripts, sums / integrals / limits, greek letters, ℝ ℕ etc, vectors and most common symbols. it uses the cambria math font that's already on windows so it doesn't make the exe bigger. it's not all of latex though, stuff like matrices and `\begin{...}` blocks just show up as the raw text
- **.tex files too** - open any .tex and the preview shows it like a document: title, sections, bold / italic, lists, tables, verbatim code, links and all the maths (`$...$`, `\[...\]`, `align`). the editor colours commands, maths and `%` comments. Ctrl+B / I / K put in `\textbf{}`, `\emph{}` and `\href{}`. it's a preview for notes and homework, not a full latex compiler, so custom macros and fancy packages won't show up right. for the real pdf you still need something like pdflatex
- **any text file** (full version) - .txt, code, configs, csv, logs etc open as plain text. it keeps the file the way it was: utf-8 / utf-16 and windows (CRLF) or linux (LF) line endings are saved back the same, and the status bar shows which one it is. no preview for these, that's only for .md and .tex. it won't open stuff that isn't text like images or exes
- **light mode** - View → Light mode. dark is still the default
- **folders like vs code** - open a folder (`Ctrl+Shift+O` or just drop it on the window) and your notes show up in a sidebar. **+ File** / **+ Folder** to make new ones, right-click for rename or show in file explorer. `Ctrl+Shift+E` hides the sidebar
- **highlighting** while you type - headings, bold, italic, code, links, quotes, lists, checkboxes
- **transparent window** - change it in View → Background opacity
- **always on top** - `Ctrl+T` (or View → Always on top) keeps rustpad above every other window, so with the see-through background you can type notes right over a video or a pdf. press it again to turn it off. the status bar says "On top" while it's on, and it stays on next time you open rustpad
- **focus mode** - `F11` hides everything except the text, `Esc` to get out
- **find and replace** - `Ctrl+F` / `Ctrl+H`
- **bold / italic / link** the selected text - `Ctrl+B` / `Ctrl+I` / `Ctrl+K`
- **autosave** - on by default. saves 2 seconds after you stop typing and when you switch files (once the file has a name). turn it off in the File menu
- **word, character and token count** in the status bar. tokens is a rough guess for LLMs (characters ÷ 4)
- remembers your settings, last folder and last file in `%APPDATA%\rustpad\settings.ini`

images in the preview only work for local png / jpg / gif files. images from the internet don't get downloaded.

## shortcuts

| what | keys |
|---|---|
| new / open / save / save as | `Ctrl+N` / `Ctrl+O` / `Ctrl+S` / `Ctrl+Shift+S` |
| open folder / show or hide sidebar | `Ctrl+Shift+O` / `Ctrl+Shift+E` |
| preview / editor + preview | `Ctrl+Shift+V` / `Ctrl+\` |
| find / replace | `Ctrl+F` / `Ctrl+H` |
| bold / italic / link | `Ctrl+B` / `Ctrl+I` / `Ctrl+K` |
| always on top | `Ctrl+T` |
| focus mode | `F11` |
| zoom in / out / reset | `Ctrl+Plus` / `Ctrl+Minus` / `Ctrl+0` |
| undo / redo | `Ctrl+Z` / `Ctrl+Y` |

## building it yourself

you need [rust](https://rustup.rs) and the visual studio c++ build tools.

```
cargo build --release
```

the exe ends up in `target\release\rustpad.exe`.

to make a new release i push a version tag (like `git tag v0.4.0 && git push origin v0.4.0`) and github actions builds the exe and puts it on the releases page.
