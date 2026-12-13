//! The file types rustpad edits (.md and .tex), and turning .tex into
//! Markdown so the same preview can show it. The converter is a small
//! hand-written scanner (no dependencies): it covers what notes and
//! homework use, and passes anything else through as text.

use std::path::Path;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Format {
    Markdown,
    Tex,
}

impl Format {
    /// The format of `path` by extension; new, unnamed files are Markdown.
    pub fn of(path: Option<&Path>) -> Format {
        let ext = path
            .and_then(|p| p.extension())
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        match ext.as_str() {
            "tex" => Format::Tex,
            _ => Format::Markdown,
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Format::Markdown => "md",
            Format::Tex => "tex",
        }
    }

    /// What to put around a selection for bold, italic and a link.
    pub fn bold(self) -> (&'static str, &'static str) {
        match self {
            Format::Markdown => ("**", "**"),
            Format::Tex => ("\\textbf{", "}"),
        }
    }

    pub fn italic(self) -> (&'static str, &'static str) {
        match self {
            Format::Markdown => ("*", "*"),
            Format::Tex => ("\\emph{", "}"),
        }
    }

    pub fn link(self) -> (&'static str, &'static str) {
        match self {
            Format::Markdown => ("[", "](https://)"),
            Format::Tex => ("\\href{https://}{", "}"),
        }
    }
}

/// Extensions rustpad opens and saves.
pub const EXTENSIONS: [&str; 3] = ["md", "markdown", "tex"];

/// Can rustpad open this file?
pub fn is_supported(path: &Path) -> bool {
    path.extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .is_some_and(|e| EXTENSIONS.contains(&e.as_str()))
}

/// The line of `tex` that best matches line `md_line` of `md`, the
/// Markdown made from it: the one sharing the most words, nearest to the
/// same spot in the file on a tie.
pub fn source_line(tex: &str, md: &str, md_line: usize) -> usize {
    let tex_lines: Vec<String> = tex.lines().map(str::to_lowercase).collect();
    let md_count = md.lines().count();
    let last = tex_lines.len().saturating_sub(1);
    let expected = if md_count > 1 { (md_line * last / (md_count - 1)).min(last) } else { 0 };
    let words: Vec<String> = md
        .lines()
        .nth(md_line)
        .unwrap_or("")
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 2)
        .map(str::to_lowercase)
        .collect();
    let best = tex_lines
        .iter()
        .enumerate()
        .filter(|(_, line)| !line.trim_start().starts_with('%'))
        .map(|(i, line)| (words.iter().filter(|w| line.contains(w.as_str())).count(), i))
        .max_by_key(|&(score, i)| (score, std::cmp::Reverse(i.abs_diff(expected))));
    match best {
        Some((score, i)) if score > 0 => i,
        _ => expected,
    }
}

/// Escape characters that would mean something in Markdown (and `$`, which
/// would start maths), for plain text taken from .tex.
fn escape_md(text: &str, out: &mut String) {
    for c in text.chars() {
        if matches!(c, '*' | '_' | '`' | '[' | ']' | '<' | '>' | '#' | '$' | '|' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
}

/// Blank-out whitespace-only lines, drop the single stray space a line can
/// start with, squash runs of blank lines to one, and trim the ends.
fn tidy(md: &str) -> String {
    let mut out = String::with_capacity(md.len());
    let mut blank = true; // no blank lines at the start
    let mut in_code = false;
    for line in md.lines() {
        if line.starts_with("```") {
            in_code = !in_code;
        } else if in_code {
            // Code is kept exactly.
            out.push_str(line);
            out.push('\n');
            continue;
        }
        let line = if line.trim().is_empty() {
            ""
        } else if line.starts_with(' ') && !line.starts_with("  ") {
            &line[1..]
        } else {
            line
        };
        if line.is_empty() {
            if !blank {
                out.push('\n');
            }
            blank = true;
        } else {
            out.push_str(line);
            out.push('\n');
            blank = false;
        }
    }
    let trimmed = out.trim_end().len();
    out.truncate(trimmed);
    out.push('\n');
    out
}

// ---------- LaTeX ----------

struct Tex<'a> {
    src: &'a [char],
    i: usize,
    title: Option<String>,
    author: Option<String>,
    date: Option<String>,
    /// Open lists: true for numbered.
    lists: Vec<bool>,
}

/// Converts a LaTeX document (or fragment) to Markdown.
pub fn tex_to_md(src: &str) -> String {
    // Drop comments: % up to the end of the line, unless escaped as \%.
    let mut clean = String::with_capacity(src.len());
    for line in src.lines() {
        let mut prev = ' ';
        let mut cut = line.len();
        for (i, c) in line.char_indices() {
            if c == '%' && prev != '\\' {
                cut = i;
                break;
            }
            prev = if prev == '\\' && c == '\\' { ' ' } else { c };
        }
        clean.push_str(&line[..cut]);
        clean.push('\n');
    }
    let chars: Vec<char> = clean.chars().collect();
    let mut t = Tex { src: &chars, i: 0, title: None, author: None, date: None, lists: Vec::new() };

    // With \begin{document}, the preamble only matters for \title etc.
    let body_start = find(&chars, "\\begin{document}");
    if let Some(start) = body_start {
        t.i = 0;
        t.scan_preamble(start);
        t.i = start + "\\begin{document}".len();
    }
    let end = find(&chars, "\\end{document}").unwrap_or(chars.len());
    let mut out = String::new();
    t.convert(end, &mut out, 0);
    tidy(&out)
}

fn find(chars: &[char], needle: &str) -> Option<usize> {
    let n: Vec<char> = needle.chars().collect();
    chars.windows(n.len()).position(|w| w == n.as_slice())
}

impl Tex<'_> {
    fn peek(&self) -> Option<char> {
        self.src.get(self.i).copied()
    }

    fn starts_with(&self, s: &str) -> bool {
        let mut j = self.i;
        for c in s.chars() {
            if self.src.get(j) != Some(&c) {
                return false;
            }
            j += 1;
        }
        true
    }

    fn scan_preamble(&mut self, end: usize) {
        while self.i < end {
            if self.peek() == Some('\\') {
                self.i += 1;
                let name = self.name();
                match name.as_str() {
                    "title" => self.title = Some(self.arg_text()),
                    "author" => self.author = Some(self.arg_text()),
                    "date" => self.date = Some(self.arg_text()),
                    _ => {}
                }
            } else {
                self.i += 1;
            }
        }
    }

    fn name(&mut self) -> String {
        let start = self.i;
        while self.peek().is_some_and(|c| c.is_ascii_alphabetic()) {
            self.i += 1;
        }
        if self.i == start && self.peek().is_some() {
            self.i += 1;
        } else if self.peek() == Some('*') {
            self.i += 1; // \section* and friends
        }
        self.src[start..self.i].iter().collect()
    }

    fn skip_spaces(&mut self) {
        while self.peek().is_some_and(|c| c == ' ' || c == '\t') {
            self.i += 1;
        }
    }

    /// The raw text of the next {group} (or single character), unconverted.
    fn raw_arg(&mut self) -> String {
        self.skip_spaces();
        if self.peek() != Some('{') {
            return match self.peek() {
                Some(c) if c != '\n' => {
                    self.i += 1;
                    c.to_string()
                }
                _ => String::new(),
            };
        }
        self.i += 1;
        let start = self.i;
        let mut depth = 1;
        while let Some(c) = self.peek() {
            match c {
                '\\' => self.i += 1,
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        let s = self.src[start..self.i].iter().collect();
                        self.i += 1;
                        return s;
                    }
                }
                _ => {}
            }
            self.i += 1;
        }
        self.src[start..self.src.len().min(self.i)].iter().collect()
    }

    /// Skip an [optional] argument.
    fn skip_optional(&mut self) -> Option<String> {
        self.skip_spaces();
        if self.peek() != Some('[') {
            return None;
        }
        let start = self.i + 1;
        while let Some(c) = self.peek() {
            self.i += 1;
            if c == ']' {
                return Some(self.src[start..self.i - 1].iter().collect());
            }
        }
        None
    }

    /// The next {group}, converted to Markdown inline text.
    fn arg_text(&mut self) -> String {
        let raw = self.raw_arg();
        let chars: Vec<char> = raw.chars().collect();
        let mut inner = Tex { src: &chars, i: 0, title: None, author: None, date: None, lists: Vec::new() };
        let mut out = String::new();
        inner.convert(chars.len(), &mut out, 1);
        out.trim().to_owned()
    }

    /// Everything up to \end{env}, raw.
    fn until_end(&mut self, env: &str) -> String {
        let end = format!("\\end{{{env}}}");
        let start = self.i;
        while self.i < self.src.len() && !self.starts_with(&end) {
            self.i += 1;
        }
        let s = self.src[start..self.i].iter().collect();
        self.i = (self.i + end.chars().count()).min(self.src.len());
        s
    }

    /// Copy maths through untouched until `close`.
    fn maths(&mut self, close: &str) -> String {
        let start = self.i;
        while self.i < self.src.len() && !self.starts_with(close) {
            if self.peek() == Some('\\') {
                self.i += 1;
            }
            self.i += 1;
        }
        let end = self.i.min(self.src.len());
        let s = self.src[start..end].iter().collect::<String>();
        self.i = (self.i + close.chars().count()).min(self.src.len());
        s.trim().to_owned()
    }

    fn display(out: &mut String, maths: &str) {
        if !maths.trim().is_empty() {
            out.push_str("\n\n$$\n");
            out.push_str(maths.trim());
            out.push_str("\n$$\n\n");
        }
    }

    fn newline(&self, out: &mut String) {
        if !out.ends_with('\n') && !out.is_empty() {
            out.push('\n');
        }
    }

    fn convert(&mut self, end: usize, out: &mut String, depth: usize) {
        if depth > 32 {
            return;
        }
        while self.i < end.min(self.src.len()) {
            let c = self.src[self.i];
            match c {
                '$' => {
                    if self.starts_with("$$") {
                        self.i += 2;
                        let m = self.maths("$$");
                        Self::display(out, &m);
                    } else {
                        self.i += 1;
                        let m = self.maths("$");
                        out.push('$');
                        out.push_str(&m);
                        out.push('$');
                    }
                }
                '\\' => {
                    self.i += 1;
                    self.command(out, depth);
                }
                '{' | '}' => self.i += 1,
                '~' => {
                    out.push(' ');
                    self.i += 1;
                }
                '`' if self.starts_with("``") => {
                    out.push('“');
                    self.i += 2;
                }
                '\'' if self.starts_with("''") => {
                    out.push('”');
                    self.i += 2;
                }
                '-' if self.starts_with("---") => {
                    out.push('—');
                    self.i += 3;
                }
                '-' if self.starts_with("--") => {
                    out.push('–');
                    self.i += 2;
                }
                '\n' => {
                    // A blank line is a paragraph break; single newlines are spaces.
                    let mut j = self.i + 1;
                    while self.src.get(j).is_some_and(|c| *c == ' ' || *c == '\t') {
                        j += 1;
                    }
                    if self.src.get(j) == Some(&'\n') {
                        out.push_str("\n\n");
                        self.i = j + 1;
                    } else {
                        out.push(if self.lists.is_empty() { ' ' } else { '\n' });
                        self.i += 1;
                    }
                }
                ' ' | '\t' => {
                    if !out.ends_with(' ') && !out.ends_with('\n') {
                        out.push(' ');
                    }
                    self.i += 1;
                }
                c => {
                    escape_md(&c.to_string(), out);
                    self.i += 1;
                }
            }
        }
    }

    fn command(&mut self, out: &mut String, depth: usize) {
        let name = self.name();
        let heading = |level: usize, this: &mut Self, out: &mut String| {
            this.skip_optional();
            let text = this.arg_text();
            out.push_str("\n\n");
            out.push_str(&"#".repeat(level));
            out.push(' ');
            out.push_str(&text);
            out.push_str("\n\n");
        };
        match name.trim_end_matches('*') {
            "part" | "chapter" => heading(1, self, out),
            "section" => heading(2, self, out),
            "subsection" => heading(3, self, out),
            "subsubsection" => heading(4, self, out),
            "paragraph" | "subparagraph" => {
                let text = self.arg_text();
                out.push_str(&format!("\n\n**{text}** "));
            }
            "textbf" | "mathbf" => {
                let text = self.arg_text();
                out.push_str(&format!("**{text}**"));
            }
            "textit" | "emph" | "textsl" => {
                let text = self.arg_text();
                out.push_str(&format!("*{text}*"));
            }
            "texttt" | "verb" => {
                let text = self.raw_arg();
                out.push_str(&format!("`{text}`"));
            }
            "underline" | "textsc" | "textrm" | "textsf" | "textup" | "mbox" | "text" => {
                let text = self.arg_text();
                out.push_str(&text);
            }
            "textcolor" | "colorbox" => {
                self.raw_arg();
                let text = self.arg_text();
                out.push_str(&text);
            }
            "href" => {
                let url = self.raw_arg();
                let text = self.arg_text();
                out.push_str(&format!("[{text}]({url})"));
            }
            "url" => {
                let url = self.raw_arg();
                out.push_str(&format!("<{url}>"));
            }
            "includegraphics" => {
                self.skip_optional();
                let file = self.raw_arg();
                out.push_str(&format!("\n\n![]({file})\n\n"));
            }
            "caption" => {
                let text = self.arg_text();
                out.push_str(&format!("\n\n*{text}*\n\n"));
            }
            "footnote" => {
                let text = self.arg_text();
                out.push_str(&format!(" ({text})"));
            }
            "cite" | "ref" | "eqref" | "autoref" | "cref" => {
                self.skip_optional();
                let key = self.raw_arg();
                out.push_str(&format!("[{key}]"));
            }
            "maketitle" => {
                if let Some(title) = self.title.clone() {
                    out.push_str(&format!("\n\n# {title}\n\n"));
                }
                let by: Vec<String> = [self.author.clone(), self.date.clone()].into_iter().flatten().filter(|s| !s.is_empty()).collect();
                if !by.is_empty() {
                    out.push_str(&format!("*{}*\n\n", by.join(" · ")));
                }
            }
            "title" | "author" | "date" => {
                // Shown by \maketitle.
                let text = self.arg_text();
                match name.as_str() {
                    "title" => self.title = Some(text),
                    "author" => self.author = Some(text),
                    _ => self.date = Some(text),
                }
            }
            "item" => {
                let label = self.skip_optional();
                self.newline(out);
                let indent = "   ".repeat(self.lists.len().saturating_sub(1));
                let marker = if self.lists.last() == Some(&true) { "1. " } else { "- " };
                out.push_str(&indent);
                out.push_str(marker);
                if let Some(label) = label {
                    out.push_str(&format!("**{}** ", label.trim()));
                }
            }
            "begin" => {
                let env = self.raw_arg();
                self.environment(&env, out, depth);
            }
            "end" => {
                self.raw_arg();
            }
            "[" => {
                let m = self.maths("\\]");
                Self::display(out, &m);
            }
            "(" => {
                let m = self.maths("\\)");
                out.push_str(&format!("${m}$"));
            }
            "\\" | "newline" | "linebreak" => {
                self.skip_optional();
                out.push_str("  \n");
            }
            "par" => out.push_str("\n\n"),
            "%" | "&" | "#" | "{" | "}" | "_" | "$" => escape_md(&name, out),
            "," | ";" | " " | "quad" | "qquad" | "enspace" => out.push(' '),
            "ldots" | "dots" | "textellipsis" => out.push('…'),
            "LaTeX" => out.push_str("LaTeX"),
            "TeX" => out.push_str("TeX"),
            "today" => out.push_str("today"),
            "textbackslash" => out.push_str("\\\\"),
            "hline" | "noindent" | "centering" | "newpage" | "clearpage" | "tableofcontents" | "small"
            | "large" | "Large" | "LARGE" | "huge" | "Huge" | "normalsize" | "footnotesize" | "tiny"
            | "bfseries" | "itshape" | "ttfamily" | "raggedright" | "smallskip" | "medskip" | "bigskip"
            | "indent" | "selectfont" | "displaystyle" => {}
            // Commands whose arguments aren't content.
            "label" | "vspace" | "hspace" | "usepackage" | "documentclass" | "pagestyle" | "thispagestyle"
            | "bibliographystyle" | "bibliography" | "setlength" | "setcounter" | "geometry" | "color"
            | "newcommand" | "renewcommand" | "input" | "include" | "hypersetup" | "graphicspath" => {
                self.skip_optional();
                self.raw_arg();
                if matches!(name.as_str(), "setlength" | "setcounter" | "newcommand" | "renewcommand") {
                    self.skip_optional();
                    self.raw_arg();
                }
            }
            // Anything else: drop the command, keep the text of its arguments.
            _ => {}
        }
    }

    fn environment(&mut self, env: &str, out: &mut String, depth: usize) {
        let base = env.trim_end_matches('*');
        match base {
            "itemize" | "enumerate" | "description" => {
                self.lists.push(base == "enumerate");
                let end = self.end_of(env);
                out.push_str("\n\n");
                self.convert(end, out, depth + 1);
                self.i = (end + format!("\\end{{{env}}}").chars().count()).min(self.src.len());
                self.lists.pop();
                out.push_str("\n\n");
            }
            "equation" | "align" | "gather" | "multline" | "displaymath" | "eqnarray" | "flalign" | "math" => {
                let body = self.until_end(env);
                // One displayed line per \\ row; alignment marks and labels dropped.
                for row in body.split("\\\\") {
                    let row = strip_labels(&row.replace('&', " "));
                    Self::display(out, &row);
                }
            }
            "verbatim" | "lstlisting" | "minted" | "Verbatim" => {
                if base == "minted" {
                    self.raw_arg();
                } else {
                    self.skip_optional();
                }
                let code = self.until_end(env);
                out.push_str("\n\n```\n");
                out.push_str(code.trim_matches('\n'));
                out.push_str("\n```\n\n");
            }
            "quote" | "quotation" | "abstract" => {
                let end = self.end_of(env);
                let mut inner = String::new();
                self.convert(end, &mut inner, depth + 1);
                self.i = (end + format!("\\end{{{env}}}").chars().count()).min(self.src.len());
                out.push_str("\n\n");
                if base == "abstract" {
                    out.push_str("> **Abstract**\n>\n");
                }
                for line in tidy(&inner).lines() {
                    out.push_str("> ");
                    out.push_str(line);
                    out.push('\n');
                }
                out.push('\n');
            }
            "tabular" | "tabularx" | "array" => {
                if base == "tabularx" {
                    self.raw_arg();
                }
                self.raw_arg(); // column spec
                let body = self.until_end(env);
                out.push_str("\n\n");
                out.push_str(&tex_table(&body));
                out.push_str("\n\n");
            }
            "document" | "center" | "flushleft" | "flushright" | "figure" | "table" | "minipage" => {
                self.skip_optional();
                if base == "minipage" {
                    self.raw_arg();
                }
                // Contents are converted as normal text; \end is skipped when reached.
            }
            _ => {}
        }
    }

    /// Index of the matching \end{env} (nested envs of the same name allowed).
    fn end_of(&self, env: &str) -> usize {
        let begin = format!("\\begin{{{env}}}");
        let end = format!("\\end{{{env}}}");
        let mut depth = 1;
        let mut j = self.i;
        while j < self.src.len() {
            let at = |s: &str| s.chars().enumerate().all(|(k, c)| self.src.get(j + k) == Some(&c));
            if at(&begin) {
                depth += 1;
            } else if at(&end) {
                depth -= 1;
                if depth == 0 {
                    return j;
                }
            }
            j += 1;
        }
        self.src.len()
    }
}

fn strip_labels(maths: &str) -> String {
    let mut s = maths.replace("\\nonumber", "").replace("\\notag", "");
    while let Some(start) = s.find("\\label{") {
        let end = s[start..].find('}').map_or(s.len(), |e| start + e + 1);
        s.replace_range(start..end, "");
    }
    s.trim().to_owned()
}

/// A tabular body (cells split by &, rows by \\) as a Markdown table.
fn tex_table(body: &str) -> String {
    let rows: Vec<Vec<String>> = body
        .split("\\\\")
        .map(|row| row.replace("\\hline", "").replace("\\toprule", "").replace("\\midrule", "").replace("\\bottomrule", ""))
        .filter(|row| !row.trim().is_empty())
        .map(|row| row.split('&').map(|cell| tex_to_md(cell).trim().replace('\n', " ").replace('|', "\\|")).collect())
        .collect();
    md_table(&rows)
}

fn md_table(rows: &[Vec<String>]) -> String {
    let cols = rows.iter().map(Vec::len).max().unwrap_or(0);
    if cols == 0 {
        return String::new();
    }
    let line = |row: &[String]| {
        let mut s = String::from("|");
        for c in 0..cols {
            s.push(' ');
            s.push_str(row.get(c).map_or("", String::as_str));
            s.push_str(" |");
        }
        s
    };
    let mut out = line(&rows[0]);
    out.push_str("\n|");
    out.push_str(&"---|".repeat(cols));
    for row in &rows[1..] {
        out.push('\n');
        out.push_str(&line(row));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_come_from_the_extension() {
        assert_eq!(Format::of(Some(Path::new("a.TEX"))), Format::Tex);
        assert_eq!(Format::of(Some(Path::new("a.md"))), Format::Markdown);
        assert_eq!(Format::of(None), Format::Markdown);
        assert!(is_supported(Path::new("x.tex")));
        assert!(!is_supported(Path::new("x.html")));
        assert!(!is_supported(Path::new("x.txt")));
    }

    #[test]
    fn latex_document_becomes_markdown() {
        let tex = r"\documentclass{article}
\usepackage{amsmath}
\title{My Notes}
\author{Me}
\begin{document}
\maketitle
\section{Intro} % a comment
Some \textbf{bold} and \emph{italic} text, 50\% off, see \href{https://x.org}{this}.

\subsection*{Maths}
Inline $a^2 + b^2$ and display:
\[ E = mc^2 \]
\begin{align}
x &= 1 \\
y &= 2 \label{eq:y}
\end{align}
\begin{itemize}
  \item First
  \item Second
\end{itemize}
\begin{enumerate}
  \item One
\end{enumerate}
\begin{tabular}{|l|r|}
\hline
Name & Score \\
Ann & 9 \\
\end{tabular}
\begin{verbatim}
let x = 1;

 indented
\end{verbatim}
\end{document}
";
        let md = tex_to_md(tex);
        for want in [
            "# My Notes",
            "*Me*",
            "## Intro",
            "**bold**",
            "*italic*",
            "50% off",
            "[this](https://x.org)",
            "### Maths",
            "$a^2 + b^2$",
            "$$\nE = mc^2\n$$",
            "$$\nx  = 1\n$$",
            "$$\ny  = 2\n$$",
            "- First\n- Second",
            "1. One",
            "| Name | Score |\n|---|---|\n| Ann | 9 |",
            "```\nlet x = 1;\n\n indented\n```",
        ] {
            assert!(md.contains(want), "missing {want:?} in:\n{md}");
        }
        assert!(!md.contains("comment"));
        assert!(!md.contains("usepackage"));
        assert!(!md.contains("label"));
    }

    #[test]
    fn preview_lines_map_back_to_the_tex() {
        let tex = "\\documentclass{article}\n\\begin{document}\n\\section{Results}\nThe cat sat here.\n\n\\begin{itemize}\n  \\item apples\n  \\item pears\n\\end{itemize}\n\\end{document}\n";
        let md = tex_to_md(tex);
        let line_of = |needle: &str| md.lines().position(|l| l.contains(needle)).unwrap();
        assert_eq!(source_line(tex, &md, line_of("Results")), 2);
        assert_eq!(source_line(tex, &md, line_of("cat")), 3);
        assert_eq!(source_line(tex, &md, line_of("pears")), 7);
        // Out of range or wordless lines don't panic.
        source_line(tex, &md, 999);
        source_line("", "", 0);
    }

    #[test]
    fn broken_input_does_not_panic() {
        for s in [
            "", "\\", "{", "}", "$", "$$", "\\[", "\\(", "\\begin{itemize}\\item", "\\end{itemize}", "%",
            "\\section", "\\href{a}", "\\begin{tabular}", "\\begin{verbatim}", "é\\textbf{ü}😀", "\\item[",
            &"\\textbf{".repeat(100),
        ] {
            let _ = tex_to_md(s);
        }
    }
}
