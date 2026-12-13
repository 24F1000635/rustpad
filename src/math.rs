//! A small LaTeX math renderer for the preview. It covers the math people
//! write in notes ($x^2$, fractions, roots, sums and integrals, Greek
//! letters, common symbols) rather than all of LaTeX: anything it doesn't
//! know is drawn as the raw TeX, dimmed. It draws with Cambria Math, which
//! comes with Windows, so no font is bundled in the exe.

use eframe::egui::{self, Color32, FontFamily, FontId, Pos2, Stroke, Vec2};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Set once Cambria Math is loaded; until then plain fonts are used.
static MATH_FONT: AtomicBool = AtomicBool::new(false);

/// Deeper nesting than this is shown as raw text (it keeps the stack safe).
const MAX_DEPTH: usize = 24;

/// The font family math is drawn with.
pub fn family() -> FontFamily {
    if MATH_FONT.load(Ordering::Relaxed) { FontFamily::Name("math".into()) } else { FontFamily::Proportional }
}

/// Load Cambria Math (face 1 of cambria.ttc) from the Windows fonts folder.
pub fn install_font(ctx: &egui::Context) {
    use egui::epaint::text::{FontInsert, FontPriority, InsertFontFamily};
    let windir = std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into());
    let path = std::path::Path::new(&windir).join("Fonts").join("cambria.ttc");
    let Ok(mut bytes) = std::fs::read(path) else { return };
    hide_bitmaps(&mut bytes, 1);
    let mut data = egui::FontData::from_owned(bytes);
    data.index = 1;
    let family = InsertFontFamily { family: FontFamily::Name("math".into()), priority: FontPriority::Highest };
    ctx.add_font(FontInsert::new("cambria-math", data, vec![family]));
    MATH_FONT.store(true, Ordering::Relaxed);
}

/// Cambria has tiny embedded bitmaps for ASCII (`EBDT`/`EBLC` tables). egui
/// draws bitmap glyphs as colour glyphs, ignoring the text colour, so `+`,
/// `=` and digits came out white in light mode. Renaming those two tables in
/// face `face`'s directory (in memory only) makes it use the outlines.
/// The new tags sort the same way, so the directory stays ordered.
fn hide_bitmaps(font: &mut [u8], face: usize) {
    let u32_at = |b: &[u8], at: usize| b.get(at..at + 4).map(|x| u32::from_be_bytes([x[0], x[1], x[2], x[3]]) as usize);
    let u16_at = |b: &[u8], at: usize| b.get(at..at + 2).map(|x| u16::from_be_bytes([x[0], x[1]]) as usize);
    // A .ttc starts with "ttcf" and a list of offsets to each face's directory.
    let dir = if font.starts_with(b"ttcf") { u32_at(font, 12 + 4 * face) } else { Some(0) };
    let Some(dir) = dir else { return };
    let Some(count) = u16_at(font, dir + 4) else { return };
    for i in 0..count {
        let at = dir + 12 + 16 * i;
        let Some(tag) = font.get_mut(at..at + 4) else { return };
        match &*tag {
            b"EBDT" => tag.copy_from_slice(b"EBDS"),
            b"EBLC" => tag.copy_from_slice(b"EBLB"),
            _ => {}
        }
    }
}

/// Draws `tex` into the preview: inline (`$...$`) or as a centred block (`$$...$$`).
pub fn show(ui: &mut egui::Ui, tex: &str, inline: bool) {
    let body = egui::TextStyle::Body.resolve(ui.style()).size;
    // Display maths a little larger than the text around it, like LaTeX.
    let size = if inline { body } else { body * 1.2 };
    let color = ui.visuals().text_color();
    let dim = ui.visuals().weak_text_color();
    let nodes = Parser::new(tex).row(0, End::Eof);

    let (math, text_desc) = ui.ctx().fonts_mut(|fonts| {
        let mut l = Layout { fonts, color, dim, display: !inline };
        let math = l.row(&nodes, size);
        // How far body text goes below its baseline, to line math up with it.
        let text = l.text("x", FontId::proportional(body), color);
        (math, text.desc_strut)
    });

    if inline {
        let desc = math.desc.max(text_desc);
        let (rect, _) = ui.allocate_exact_size(egui::vec2(math.w, math.asc + desc), egui::Sense::hover());
        math.paint(ui.painter(), egui::pos2(rect.left(), rect.top() + math.asc), color);
    } else {
        ui.end_row();
        let pad = size * 0.1;
        let width = ui.available_width().max(math.w);
        let (rect, _) = ui.allocate_exact_size(egui::vec2(width, math.asc + math.desc + 2.0 * pad), egui::Sense::hover());
        let left = rect.center().x - math.w / 2.0;
        math.paint(ui.painter(), egui::pos2(left, rect.top() + pad + math.asc), color);
    }
}

// ---------- parsing ----------

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    /// Letters, digits, most symbols.
    Ord,
    /// Binary operators (+, ×): a medium space each side.
    Bin,
    /// Relations (=, <, →): a wider space each side.
    Rel,
    /// Commas and the like: a thin space after.
    Punct,
    /// Upright operator names (sin, log): a thin space after.
    Func,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Alphabet {
    Italic,
    Upright,
    Bold,
    BoldItalic,
    DoubleStruck,
    Script,
    Fraktur,
    Sans,
    Mono,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Mark {
    Hat,
    Bar,
    Vec,
    Dot,
    DDot,
    Tilde,
    Under,
}

#[derive(Clone, Debug)]
enum Node {
    Glyphs(String, Kind),
    Group(Vec<Node>),
    Scripts { base: Box<Node>, sub: Option<Box<Node>>, sup: Option<Box<Node>> },
    Frac { num: Box<Node>, den: Box<Node>, bar: bool },
    Sqrt { body: Box<Node>, index: Option<Box<Node>> },
    /// A big operator (∑, ∫) or a named one with limits (lim, max).
    BigOp { sym: String, named: bool, limits: bool },
    Accent(Box<Node>, Mark),
    /// \left( ... \right) and \binom; "" means no delimiter.
    Fenced { left: String, body: Box<Node>, right: String },
    /// \big( and friends: a delimiter at a fixed scale.
    Sized(String, f32),
    /// Horizontal space in ems.
    Space(f32),
    /// Something we can't draw properly, shown as written.
    Raw(String),
}

#[derive(Clone, Copy, PartialEq)]
enum End {
    Eof,
    Brace,
    Bracket,
    Right,
}

struct Parser {
    chars: Vec<char>,
    i: usize,
    alphabet: Alphabet,
    /// Use the Unicode maths alphabets (only with a font that has them).
    unicode: bool,
}

impl Parser {
    fn new(tex: &str) -> Self {
        Self::with_unicode(tex, MATH_FONT.load(Ordering::Relaxed))
    }

    fn with_unicode(tex: &str, unicode: bool) -> Self {
        Self { chars: tex.chars().collect(), i: 0, alphabet: Alphabet::Italic, unicode }
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.i).copied()
    }

    fn skip_spaces(&mut self) {
        while self.peek().is_some_and(char::is_whitespace) {
            self.i += 1;
        }
    }

    /// The rest of the input, as written (used when giving up).
    fn rest(&mut self) -> String {
        let s: String = self.chars[self.i..].iter().collect();
        self.i = self.chars.len();
        s
    }

    /// A list of atoms up to `end` (which is consumed).
    fn row(&mut self, depth: usize, end: End) -> Vec<Node> {
        let mut out = Vec::new();
        if depth > MAX_DEPTH {
            out.push(Node::Raw(self.rest()));
            return out;
        }
        loop {
            self.skip_spaces();
            let Some(c) = self.peek() else { break };
            match (c, end) {
                ('}', End::Brace) | (']', End::Bracket) => {
                    self.i += 1;
                    break;
                }
                ('}', _) => {
                    self.i += 1;
                    out.push(Node::Raw("}".into()));
                    continue;
                }
                _ => {}
            }
            if end == End::Right && self.at_command("right") {
                break;
            }
            // ^ or _ with nothing before it (m$^2$, {}^{14}C): an empty base.
            if matches!(c, '^' | '_') {
                out.push(self.scripts(Node::Group(Vec::new()), depth));
                continue;
            }
            let Some(atom) = self.atom(depth) else { continue };
            let atom = self.scripts(atom, depth);
            out.push(atom);
        }
        out
    }

    fn at_command(&self, name: &str) -> bool {
        self.peek() == Some('\\')
            && self.chars[self.i + 1..].iter().take(name.len()).copied().eq(name.chars())
            && !self.chars.get(self.i + 1 + name.len()).is_some_and(|c| c.is_ascii_alphabetic())
    }

    /// Attaches any ^ and _ that follow `base`.
    fn scripts(&mut self, mut base: Node, depth: usize) -> Node {
        let (mut sub, mut sup) = (None, None);
        loop {
            self.skip_spaces();
            if self.at_command("limits") || self.at_command("nolimits") {
                let limits = self.at_command("limits");
                self.i += if limits { 7 } else { 9 };
                if let Node::BigOp { limits: l, .. } = &mut base {
                    *l = limits;
                }
                continue;
            }
            match self.peek() {
                Some(c @ ('^' | '_')) => {
                    self.i += 1;
                    self.skip_spaces();
                    let arg = match self.atom(depth + 1) {
                        Some(a) => a,
                        None => Node::Raw(c.to_string()),
                    };
                    let slot = if c == '^' { &mut sup } else { &mut sub };
                    *slot = Some(Box::new(arg));
                }
                _ => break,
            }
        }
        if sub.is_none() && sup.is_none() {
            base
        } else {
            Node::Scripts { base: Box::new(base), sub, sup }
        }
    }

    /// A braced group or a single token, as an argument to a command.
    fn arg(&mut self, depth: usize) -> Node {
        self.skip_spaces();
        self.atom(depth + 1).unwrap_or_else(|| Node::Group(Vec::new()))
    }

    /// The text of a braced group, without parsing it (for \text{...}).
    fn raw_group(&mut self) -> String {
        self.skip_spaces();
        if self.peek() != Some('{') {
            return self.peek().map(|c| {
                self.i += 1;
                c.to_string()
            }).unwrap_or_default();
        }
        self.i += 1;
        let mut depth = 1;
        let mut s = String::new();
        while let Some(c) = self.peek() {
            self.i += 1;
            match c {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                _ => {}
            }
            s.push(c);
        }
        s
    }

    fn with_alphabet(&mut self, alphabet: Alphabet, depth: usize) -> Node {
        let saved = std::mem::replace(&mut self.alphabet, alphabet);
        let node = self.arg(depth);
        self.alphabet = saved;
        node
    }

    /// One atom, or None for something that draws nothing.
    fn atom(&mut self, depth: usize) -> Option<Node> {
        let c = self.peek()?;
        self.i += 1;
        Some(match c {
            '{' => Node::Group(self.row(depth + 1, End::Brace)),
            '\\' => return self.command(depth),
            '}' => Node::Raw("}".into()),
            '&' => return None,
            '~' => Node::Space(0.25),
            // The ′ glyph already sits high, so it isn't raised like a superscript.
            '\'' => Node::Glyphs("′".into(), Kind::Ord),
            '+' => Node::Glyphs("+".into(), Kind::Bin),
            '-' => Node::Glyphs("−".into(), Kind::Bin),
            '*' => Node::Glyphs("∗".into(), Kind::Bin),
            '=' | '<' | '>' | ':' => Node::Glyphs(c.to_string(), Kind::Rel),
            ',' | ';' => Node::Glyphs(c.to_string(), Kind::Punct),
            c if c.is_ascii_alphabetic() => Node::Glyphs(styled(c, self.alphabet, self.unicode).to_string(), Kind::Ord),
            c if c.is_ascii_digit() => {
                let digit = if matches!(self.alphabet, Alphabet::Italic) { c } else { styled(c, self.alphabet, self.unicode) };
                Node::Glyphs(digit.to_string(), Kind::Ord)
            }
            c => Node::Glyphs(c.to_string(), Kind::Ord),
        })
    }

    /// A delimiter after \left, \right or \big: a character or a command.
    fn delimiter(&mut self) -> String {
        self.skip_spaces();
        match self.peek() {
            Some('\\') => {
                self.i += 1;
                let name = self.name();
                match name.as_str() {
                    "{" | "lbrace" => "{".into(),
                    "}" | "rbrace" => "}".into(),
                    "|" | "Vert" => "‖".into(),
                    "vert" => "|".into(),
                    "langle" => "⟨".into(),
                    "rangle" => "⟩".into(),
                    "lfloor" => "⌊".into(),
                    "rfloor" => "⌋".into(),
                    "lceil" => "⌈".into(),
                    "rceil" => "⌉".into(),
                    _ => String::new(),
                }
            }
            Some('.') => {
                self.i += 1;
                String::new()
            }
            Some(c) => {
                self.i += 1;
                c.to_string()
            }
            None => String::new(),
        }
    }

    /// A command name after the backslash: letters, or one other character.
    fn name(&mut self) -> String {
        let start = self.i;
        while self.peek().is_some_and(|c| c.is_ascii_alphabetic()) {
            self.i += 1;
        }
        if self.i == start && self.peek().is_some() {
            self.i += 1;
        }
        self.chars[start..self.i].iter().collect()
    }

    fn command(&mut self, depth: usize) -> Option<Node> {
        let name = self.name();
        if name.is_empty() {
            return Some(Node::Raw("\\".into()));
        }
        let glyphs = |s: &str, k| Some(Node::Glyphs(s.into(), k));
        if let Some((s, kind)) = symbol(&name) {
            let s = if self.alphabet == Alphabet::Italic && self.unicode { italic_greek(s) } else { s.to_string() };
            return Some(Node::Glyphs(s, kind));
        }
        let big = |sym: &str, limits| Some(Node::BigOp { sym: sym.into(), named: false, limits });
        let named = |sym: &str, limits| Some(Node::BigOp { sym: sym.into(), named: true, limits });
        match name.as_str() {
            "sum" => big("∑", true),
            "prod" => big("∏", true),
            "coprod" => big("∐", true),
            "bigcup" => big("⋃", true),
            "bigcap" => big("⋂", true),
            "bigoplus" => big("⨁", true),
            "bigotimes" => big("⨂", true),
            "int" => big("∫", false),
            "iint" => big("∬", false),
            "iiint" => big("∭", false),
            "oint" => big("∮", false),
            "lim" | "max" | "min" | "sup" | "inf" | "det" | "gcd" | "Pr" | "argmax" | "argmin" => named(&name, true),
            "limsup" => named("lim sup", true),
            "liminf" => named("lim inf", true),
            "sin" | "cos" | "tan" | "cot" | "sec" | "csc" | "sinh" | "cosh" | "tanh" | "coth" | "arcsin"
            | "arccos" | "arctan" | "log" | "ln" | "lg" | "exp" | "deg" | "dim" | "ker" | "hom" | "arg" | "mod"
            | "bmod" => glyphs(&name, Kind::Func),
            "operatorname" => Some(Node::Glyphs(self.raw_group(), Kind::Func)),
            "frac" | "dfrac" | "tfrac" | "cfrac" => {
                let num = self.arg(depth);
                let den = self.arg(depth);
                Some(Node::Frac { num: Box::new(num), den: Box::new(den), bar: true })
            }
            "binom" | "dbinom" | "tbinom" => {
                let num = self.arg(depth);
                let den = self.arg(depth);
                let frac = Node::Frac { num: Box::new(num), den: Box::new(den), bar: false };
                Some(Node::Fenced { left: "(".into(), body: Box::new(frac), right: ")".into() })
            }
            "sqrt" => {
                self.skip_spaces();
                let index = if self.peek() == Some('[') {
                    self.i += 1;
                    Some(Box::new(Node::Group(self.row(depth + 1, End::Bracket))))
                } else {
                    None
                };
                Some(Node::Sqrt { body: Box::new(self.arg(depth)), index })
            }
            "text" | "textrm" | "textup" | "mbox" | "textnormal" | "textit" | "textbf" => {
                Some(Node::Glyphs(self.raw_group(), Kind::Ord))
            }
            "mathrm" => Some(self.with_alphabet(Alphabet::Upright, depth)),
            "mathit" => Some(self.with_alphabet(Alphabet::Italic, depth)),
            "mathbf" => Some(self.with_alphabet(Alphabet::Bold, depth)),
            "boldsymbol" | "bm" => Some(self.with_alphabet(Alphabet::BoldItalic, depth)),
            "mathbb" => Some(self.with_alphabet(Alphabet::DoubleStruck, depth)),
            "mathcal" | "mathscr" => Some(self.with_alphabet(Alphabet::Script, depth)),
            "mathfrak" => Some(self.with_alphabet(Alphabet::Fraktur, depth)),
            "mathsf" => Some(self.with_alphabet(Alphabet::Sans, depth)),
            "mathtt" => Some(self.with_alphabet(Alphabet::Mono, depth)),
            "hat" | "widehat" => Some(Node::Accent(Box::new(self.arg(depth)), Mark::Hat)),
            "bar" | "overline" => Some(Node::Accent(Box::new(self.arg(depth)), Mark::Bar)),
            "vec" | "overrightarrow" => Some(Node::Accent(Box::new(self.arg(depth)), Mark::Vec)),
            "dot" => Some(Node::Accent(Box::new(self.arg(depth)), Mark::Dot)),
            "ddot" => Some(Node::Accent(Box::new(self.arg(depth)), Mark::DDot)),
            "tilde" | "widetilde" => Some(Node::Accent(Box::new(self.arg(depth)), Mark::Tilde)),
            "underline" => Some(Node::Accent(Box::new(self.arg(depth)), Mark::Under)),
            "boxed" | "cancel" | "displaystyle" | "textstyle" | "scriptstyle" => {
                if matches!(name.as_str(), "boxed" | "cancel") { Some(self.arg(depth)) } else { None }
            }
            "color" | "textcolor" => {
                // Colours aren't supported: drop the colour, keep the content.
                self.raw_group();
                None
            }
            "left" => {
                let left = self.delimiter();
                let body = self.row(depth + 1, End::Right);
                let right = if self.at_command("right") {
                    self.i += 6;
                    self.delimiter()
                } else {
                    String::new()
                };
                Some(Node::Fenced { left, body: Box::new(Node::Group(body)), right })
            }
            "right" => {
                // A \right without a \left.
                self.delimiter();
                None
            }
            "middle" => Some(Node::Sized(self.delimiter(), 1.2)),
            "big" | "bigl" | "bigr" | "bigm" => Some(Node::Sized(self.delimiter(), 1.2)),
            "Big" | "Bigl" | "Bigr" | "Bigm" => Some(Node::Sized(self.delimiter(), 1.6)),
            "bigg" | "biggl" | "biggr" | "biggm" => Some(Node::Sized(self.delimiter(), 2.1)),
            "Bigg" | "Biggl" | "Biggr" | "Biggm" => Some(Node::Sized(self.delimiter(), 2.6)),
            "," | "thinspace" => Some(Node::Space(0.17)),
            ":" | ">" | "medspace" => Some(Node::Space(0.22)),
            ";" | "thickspace" => Some(Node::Space(0.28)),
            "!" | "negthinspace" => Some(Node::Space(-0.17)),
            " " => Some(Node::Space(0.25)),
            "quad" => Some(Node::Space(1.0)),
            "qquad" => Some(Node::Space(2.0)),
            "\\" | "newline" => Some(Node::Space(1.0)),
            "{" | "}" | "%" | "$" | "&" | "#" | "_" => glyphs(&name, Kind::Ord),
            "|" => glyphs("‖", Kind::Ord),
            "begin" => {
                // Environments (matrix, cases, aligned...) aren't supported: show them as written.
                let env = self.raw_group();
                let mut raw = format!("\\begin{{{env}}}");
                let end = format!("\\end{{{env}}}");
                while self.i < self.chars.len() {
                    raw.push(self.chars[self.i]);
                    self.i += 1;
                    if raw.ends_with(&end) {
                        break;
                    }
                }
                Some(Node::Raw(raw))
            }
            _ => Some(Node::Raw(format!("\\{name}"))),
        }
    }
}

/// Named symbols: Greek letters, operators, relations, arrows, misc.
fn symbol(name: &str) -> Option<(&'static str, Kind)> {
    use Kind::*;
    Some(match name {
        "alpha" => ("α", Ord), "beta" => ("β", Ord), "gamma" => ("γ", Ord), "delta" => ("δ", Ord),
        "epsilon" => ("ϵ", Ord), "varepsilon" => ("ε", Ord), "zeta" => ("ζ", Ord), "eta" => ("η", Ord),
        "theta" => ("θ", Ord), "vartheta" => ("ϑ", Ord), "iota" => ("ι", Ord), "kappa" => ("κ", Ord),
        "lambda" => ("λ", Ord), "mu" => ("μ", Ord), "nu" => ("ν", Ord), "xi" => ("ξ", Ord),
        "omicron" => ("ο", Ord), "pi" => ("π", Ord), "varpi" => ("ϖ", Ord), "rho" => ("ρ", Ord),
        "varrho" => ("ϱ", Ord), "sigma" => ("σ", Ord), "varsigma" => ("ς", Ord), "tau" => ("τ", Ord),
        "upsilon" => ("υ", Ord), "phi" => ("ϕ", Ord), "varphi" => ("φ", Ord), "chi" => ("χ", Ord),
        "psi" => ("ψ", Ord), "omega" => ("ω", Ord),
        "Gamma" => ("Γ", Ord), "Delta" => ("Δ", Ord), "Theta" => ("Θ", Ord), "Lambda" => ("Λ", Ord),
        "Xi" => ("Ξ", Ord), "Pi" => ("Π", Ord), "Sigma" => ("Σ", Ord), "Upsilon" => ("Υ", Ord),
        "Phi" => ("Φ", Ord), "Psi" => ("Ψ", Ord), "Omega" => ("Ω", Ord),
        "pm" => ("±", Bin), "mp" => ("∓", Bin), "times" => ("×", Bin), "div" => ("÷", Bin),
        "cdot" => ("⋅", Bin), "ast" => ("∗", Bin), "star" => ("⋆", Bin), "circ" => ("∘", Bin),
        "bullet" => ("∙", Bin), "oplus" => ("⊕", Bin), "ominus" => ("⊖", Bin), "otimes" => ("⊗", Bin),
        "cup" => ("∪", Bin), "cap" => ("∩", Bin), "setminus" => ("∖", Bin), "wedge" | "land" => ("∧", Bin),
        "vee" | "lor" => ("∨", Bin),
        "le" | "leq" => ("≤", Rel), "ge" | "geq" => ("≥", Rel), "ne" | "neq" => ("≠", Rel),
        "lt" => ("<", Rel), "gt" => (">", Rel), "approx" => ("≈", Rel), "equiv" => ("≡", Rel),
        "sim" => ("∼", Rel), "simeq" => ("≃", Rel), "cong" => ("≅", Rel), "propto" => ("∝", Rel),
        "ll" => ("≪", Rel), "gg" => ("≫", Rel), "in" => ("∈", Rel), "notin" => ("∉", Rel),
        "ni" => ("∋", Rel), "subset" => ("⊂", Rel), "supset" => ("⊃", Rel), "subseteq" => ("⊆", Rel),
        "supseteq" => ("⊇", Rel), "perp" => ("⊥", Rel), "parallel" => ("∥", Rel), "mid" => ("∣", Rel),
        "to" | "rightarrow" => ("→", Rel), "gets" | "leftarrow" => ("←", Rel),
        "leftrightarrow" => ("↔", Rel), "Rightarrow" => ("⇒", Rel), "Leftarrow" => ("⇐", Rel),
        "Leftrightarrow" => ("⇔", Rel), "implies" => ("⟹", Rel), "impliedby" => ("⟸", Rel),
        "iff" => ("⟺", Rel), "mapsto" => ("↦", Rel), "uparrow" => ("↑", Rel), "downarrow" => ("↓", Rel),
        "longrightarrow" => ("⟶", Rel), "longleftarrow" => ("⟵", Rel),
        "infty" => ("∞", Ord), "partial" => ("∂", Ord), "nabla" => ("∇", Ord), "forall" => ("∀", Ord),
        "exists" => ("∃", Ord), "nexists" => ("∄", Ord), "emptyset" | "varnothing" => ("∅", Ord),
        "neg" | "lnot" => ("¬", Ord), "angle" => ("∠", Ord), "triangle" => ("△", Ord),
        "degree" => ("°", Ord), "prime" => ("′", Ord), "hbar" => ("ℏ", Ord), "ell" => ("ℓ", Ord),
        "Re" => ("ℜ", Ord), "Im" => ("ℑ", Ord), "aleph" => ("ℵ", Ord), "top" => ("⊤", Ord),
        "bot" => ("⊥", Ord), "dagger" => ("†", Ord), "therefore" => ("∴", Ord), "because" => ("∵", Ord),
        "ldots" | "dots" => ("…", Ord), "cdots" => ("⋯", Ord), "vdots" => ("⋮", Ord), "ddots" => ("⋱", Ord),
        "langle" => ("⟨", Ord), "rangle" => ("⟩", Ord), "lfloor" => ("⌊", Ord), "rfloor" => ("⌋", Ord),
        "lceil" => ("⌈", Ord), "rceil" => ("⌉", Ord), "lbrace" => ("{", Ord), "rbrace" => ("}", Ord),
        "vert" => ("|", Ord), "Vert" => ("‖", Ord), "backslash" => ("∖", Ord),
        _ => return None,
    })
}

/// Lowercase Greek in maths italic, like LaTeX; everything else unchanged.
fn italic_greek(s: &str) -> String {
    const GREEK: &str = "αβγδεζηθικλμνξοπρςστυφχψω";
    const VARIANTS: &str = "∂ϵϑϰϕϱϖ";
    s.chars()
        .map(|c| {
            let at = |set: &str, base: u32| set.chars().position(|g| g == c).and_then(|i| char::from_u32(base + i as u32));
            if c == '∂' { Some(c) } else { at(GREEK, 0x1D6FC).or_else(|| at(VARIANTS, 0x1D715)) }.unwrap_or(c)
        })
        .collect()
}

/// A letter or digit in one of the Unicode maths alphabets.
fn styled(c: char, alphabet: Alphabet, unicode: bool) -> char {
    if !unicode || !c.is_ascii_alphanumeric() {
        return c;
    }
    // Letters with a long-standing code point outside the maths block.
    let hole = match (alphabet, c) {
        (Alphabet::Italic, 'h') => Some('ℎ'),
        (Alphabet::DoubleStruck, 'C') => Some('ℂ'),
        (Alphabet::DoubleStruck, 'H') => Some('ℍ'),
        (Alphabet::DoubleStruck, 'N') => Some('ℕ'),
        (Alphabet::DoubleStruck, 'P') => Some('ℙ'),
        (Alphabet::DoubleStruck, 'Q') => Some('ℚ'),
        (Alphabet::DoubleStruck, 'R') => Some('ℝ'),
        (Alphabet::DoubleStruck, 'Z') => Some('ℤ'),
        (Alphabet::Script, 'B') => Some('ℬ'),
        (Alphabet::Script, 'E') => Some('ℰ'),
        (Alphabet::Script, 'F') => Some('ℱ'),
        (Alphabet::Script, 'H') => Some('ℋ'),
        (Alphabet::Script, 'I') => Some('ℐ'),
        (Alphabet::Script, 'L') => Some('ℒ'),
        (Alphabet::Script, 'M') => Some('ℳ'),
        (Alphabet::Script, 'R') => Some('ℛ'),
        (Alphabet::Script, 'e') => Some('ℯ'),
        (Alphabet::Script, 'g') => Some('ℊ'),
        (Alphabet::Script, 'o') => Some('ℴ'),
        (Alphabet::Fraktur, 'C') => Some('ℭ'),
        (Alphabet::Fraktur, 'H') => Some('ℌ'),
        (Alphabet::Fraktur, 'I') => Some('ℑ'),
        (Alphabet::Fraktur, 'R') => Some('ℜ'),
        (Alphabet::Fraktur, 'Z') => Some('ℨ'),
        _ => None,
    };
    if let Some(h) = hole {
        return h;
    }
    // (capital A, small a, digit 0) for each alphabet.
    let (upper, lower, digit) = match alphabet {
        Alphabet::Upright => return c,
        Alphabet::Italic => (0x1D434, 0x1D44E, None),
        Alphabet::Bold => (0x1D400, 0x1D41A, Some(0x1D7CE)),
        Alphabet::BoldItalic => (0x1D468, 0x1D482, Some(0x1D7CE)),
        Alphabet::DoubleStruck => (0x1D538, 0x1D552, Some(0x1D7D8)),
        Alphabet::Script => (0x1D49C, 0x1D4B6, None),
        Alphabet::Fraktur => (0x1D504, 0x1D51E, None),
        Alphabet::Sans => (0x1D5A0, 0x1D5BA, Some(0x1D7E2)),
        Alphabet::Mono => (0x1D670, 0x1D68A, Some(0x1D7F6)),
    };
    let code = match c {
        'A'..='Z' => Some(upper + (c as u32 - 'A' as u32)),
        'a'..='z' => Some(lower + (c as u32 - 'a' as u32)),
        _ => digit.map(|d| d + (c as u32 - '0' as u32)),
    };
    code.and_then(char::from_u32).unwrap_or(c)
}

// ---------- layout ----------

/// Something to draw, relative to a box's origin (its left edge, on the baseline).
#[derive(Clone)]
enum Item {
    Text { at: Vec2, galley: Arc<egui::Galley>, baseline: f32 },
    Line(Vec<Vec2>, f32),
    Dot(Vec2, f32),
}

/// A laid-out piece of maths: width, height above and depth below the baseline.
#[derive(Clone, Default)]
struct MathBox {
    w: f32,
    asc: f32,
    desc: f32,
    items: Vec<Item>,
}

impl MathBox {
    fn place(&mut self, other: MathBox, at: Vec2) {
        for item in other.items {
            self.items.push(match item {
                Item::Text { at: p, galley, baseline } => Item::Text { at: p + at, galley, baseline },
                Item::Line(points, w) => Item::Line(points.into_iter().map(|p| p + at).collect(), w),
                Item::Dot(p, r) => Item::Dot(p + at, r),
            });
        }
    }

    fn paint(&self, painter: &egui::Painter, origin: Pos2, color: Color32) {
        for item in &self.items {
            match item {
                Item::Text { at, galley, baseline } => {
                    let top_left = origin + *at - egui::vec2(0.0, *baseline);
                    painter.galley(top_left, galley.clone(), color);
                }
                Item::Line(points, w) => {
                    let points = points.iter().map(|p| origin + *p).collect();
                    painter.add(egui::Shape::line(points, Stroke::new(*w, color)));
                }
                Item::Dot(p, r) => {
                    painter.circle_filled(origin + *p, *r, color);
                }
            }
        }
    }
}

/// A run of text with its measurements.
struct Text {
    galley: Arc<egui::Galley>,
    /// Distance from the galley's top to its baseline.
    baseline: f32,
    /// Ink above / below the baseline.
    asc: f32,
    desc: f32,
    /// Font descent (not ink), for lining up with body text.
    desc_strut: f32,
}

struct Layout<'a, 'b> {
    fonts: &'a mut egui::epaint::FontsView<'b>,
    color: Color32,
    dim: Color32,
    display: bool,
}

impl Layout<'_, '_> {
    fn text(&mut self, s: &str, font: FontId, color: Color32) -> Text {
        let galley = self.fonts.layout_no_wrap(s.to_owned(), font, color);
        let baseline = galley
            .rows
            .first()
            .and_then(|r| r.row.glyphs.first().map(|g| r.pos.y + g.pos.y))
            .unwrap_or(galley.size().y * 0.8);
        let ink = galley.mesh_bounds;
        let (asc, desc) = if ink.is_finite() && ink.height() > 0.0 {
            (baseline - ink.top(), ink.bottom() - baseline)
        } else {
            (0.0, 0.0)
        };
        let desc_strut = (galley.size().y - baseline).max(0.0);
        Text { galley, baseline, asc, desc, desc_strut }
    }

    fn glyphs(&mut self, s: &str, size: f32, color: Color32) -> MathBox {
        if s.is_empty() {
            return MathBox::default();
        }
        let t = self.text(s, FontId::new(size.max(4.0), family()), color);
        MathBox {
            w: t.galley.size().x,
            // Keep a minimum height so x and 2 sit like full-height letters in fractions.
            asc: t.asc.max(size * 0.45),
            desc: t.desc.max(0.0),
            items: vec![Item::Text { at: Vec2::ZERO, galley: t.galley, baseline: t.baseline }],
        }
    }

    fn row(&mut self, nodes: &[Node], size: f32) -> MathBox {
        let mut out = MathBox::default();
        let mut prev: Option<Kind> = None;
        for (i, node) in nodes.iter().enumerate() {
            let kind = match node {
                Node::Glyphs(_, k) => Some(*k),
                Node::BigOp { named: true, .. } => Some(Kind::Func),
                Node::Scripts { base, .. } => match base.as_ref() {
                    Node::Glyphs(_, k) => Some(*k),
                    _ => Some(Kind::Ord),
                },
                Node::Space(_) => None,
                _ => Some(Kind::Ord),
            };
            // A + at the start, or after another operator, is a sign: no spaces.
            let kind = match (kind, prev) {
                (Some(Kind::Bin), None | Some(Kind::Bin | Kind::Rel | Kind::Punct)) => Some(Kind::Ord),
                (Some(Kind::Bin), _) if i + 1 == nodes.len() => Some(Kind::Ord),
                (k, _) => k,
            };
            let gap = |k: Option<Kind>| -> f32 { match k {
                Some(Kind::Bin) => 0.22,
                Some(Kind::Rel) => 0.28,
                _ => 0.0,
            } };
            let mut before = gap(kind);
            if matches!(prev, Some(Kind::Func)) && matches!(kind, Some(Kind::Ord)) {
                before = before.max(0.17);
            }
            if i > 0 {
                out.w += before * size;
            }
            let b = self.node(node, size);
            out.asc = out.asc.max(b.asc);
            out.desc = out.desc.max(b.desc);
            let at = egui::vec2(out.w, 0.0);
            out.w += b.w;
            out.place(b, at);
            if i + 1 < nodes.len() {
                out.w += match kind {
                    Some(Kind::Punct) => 0.17,
                    Some(Kind::Bin | Kind::Rel) => gap(kind),
                    _ => 0.0,
                } * size;
            }
            if kind.is_some() {
                prev = kind;
            }
        }
        out
    }

    fn node(&mut self, node: &Node, size: f32) -> MathBox {
        let axis = size * 0.25;
        let rule = (size * 0.055).max(1.0);
        match node {
            Node::Glyphs(s, _) => self.glyphs(s, size, self.color),
            Node::Raw(s) => {
                let t = self.text(s, FontId::monospace(size * 0.85), self.dim);
                MathBox {
                    w: t.galley.size().x,
                    asc: t.asc.max(size * 0.5),
                    desc: t.desc,
                    items: vec![Item::Text { at: Vec2::ZERO, galley: t.galley, baseline: t.baseline }],
                }
            }
            Node::Group(nodes) => self.row(nodes, size),
            Node::Space(em) => MathBox { w: em * size, ..Default::default() },
            Node::BigOp { sym, named, .. } => {
                if *named {
                    return self.glyphs(sym, size, self.color);
                }
                let scale = if self.display { 1.5 } else { 1.15 };
                let mut b = self.glyphs(sym, size * scale, self.color);
                // Centre the symbol on the maths axis.
                let shift = -axis - (b.desc - b.asc) / 2.0;
                let mut out = MathBox { w: b.w, asc: b.asc - shift, desc: b.desc + shift, items: Vec::new() };
                out.place(std::mem::take(&mut b), egui::vec2(0.0, shift));
                out
            }
            Node::Scripts { base, sub, sup } => self.scripts(base, sub.as_deref(), sup.as_deref(), size),
            Node::Frac { num, den, bar } => {
                let inner = if self.display { size } else { (size * 0.8).max(6.0) };
                let n = self.node(num, inner);
                let d = self.node(den, inner);
                let gap = size * 0.15;
                let pad = size * 0.12;
                let w = n.w.max(d.w) + 2.0 * pad;
                let half = rule / 2.0;
                let n_base = -(axis + half + gap + n.desc);
                let d_base = -axis + half + gap + d.asc;
                let mut out = MathBox { w, asc: -n_base + n.asc, desc: d_base + d.desc, items: Vec::new() };
                if *bar {
                    out.items.push(Item::Line(vec![egui::vec2(pad * 0.5, -axis), egui::vec2(w - pad * 0.5, -axis)], rule));
                }
                let (nw, dw) = (n.w, d.w);
                out.place(n, egui::vec2((w - nw) / 2.0, n_base));
                out.place(d, egui::vec2((w - dw) / 2.0, d_base));
                out
            }
            Node::Sqrt { body, index } => {
                let b = self.node(body, size);
                let gap = size * 0.12;
                let top = -(b.asc + gap + rule / 2.0);
                let bottom = b.desc;
                let h = bottom - top;
                let sign_w = size * 0.45 + h * 0.1;
                let idx = index.as_ref().map(|i| self.node(i, size * 0.55));
                // Make room on the left for an index like the 3 in ∛.
                let lead = idx.as_ref().map_or(0.0, |i| (i.w - sign_w * 0.45).max(0.0));
                let x = |f: f32| lead + f;
                let mut out = MathBox { w: lead + sign_w + b.w + size * 0.1, asc: -top + rule, desc: bottom, items: Vec::new() };
                out.items.push(Item::Line(
                    vec![
                        egui::vec2(x(0.0), bottom - h * 0.42),
                        egui::vec2(x(sign_w * 0.2), bottom - h * 0.5),
                        egui::vec2(x(sign_w * 0.5), bottom),
                        egui::vec2(x(sign_w), top),
                        egui::vec2(out.w, top),
                    ],
                    rule,
                ));
                if let Some(i) = idx {
                    let base = bottom - h * 0.55 - i.desc;
                    out.asc = out.asc.max(-base + i.asc);
                    let iw = i.w;
                    out.place(i, egui::vec2(x(sign_w * 0.45) - iw, base));
                }
                out.place(b, egui::vec2(lead + sign_w, 0.0));
                out
            }
            Node::Accent(body, mark) => {
                let b = self.node(body, size);
                let mut out = MathBox { w: b.w, asc: b.asc, desc: b.desc, items: Vec::new() };
                let gap = size * 0.08;
                let top = -(b.asc + gap);
                let cx = b.w / 2.0;
                let mark_w = b.w.clamp(size * 0.3, size * 0.6);
                let h = size * 0.14;
                let thin = rule * 0.9;
                match mark {
                    Mark::Bar => out.items.push(Item::Line(vec![egui::vec2(0.0, top), egui::vec2(b.w, top)], thin)),
                    Mark::Under => {
                        let y = b.desc + gap;
                        out.items.push(Item::Line(vec![egui::vec2(0.0, y), egui::vec2(b.w, y)], thin));
                        out.desc = y + thin;
                    }
                    Mark::Hat => out.items.push(Item::Line(
                        vec![egui::vec2(cx - mark_w / 2.0, top), egui::vec2(cx, top - h), egui::vec2(cx + mark_w / 2.0, top)],
                        thin,
                    )),
                    Mark::Tilde => {
                        let points = (0..=8)
                            .map(|k| {
                                let t = k as f32 / 8.0;
                                egui::vec2(cx - mark_w / 2.0 + t * mark_w, top - h / 2.0 - (t * std::f32::consts::TAU).sin() * h / 2.0)
                            })
                            .collect();
                        out.items.push(Item::Line(points, thin));
                    }
                    Mark::Vec => {
                        let (l, r) = (if b.w > size * 0.6 { 0.0 } else { cx - mark_w / 2.0 }, if b.w > size * 0.6 { b.w } else { cx + mark_w / 2.0 });
                        let y = top - h / 2.0;
                        out.items.push(Item::Line(vec![egui::vec2(l, y), egui::vec2(r, y)], thin));
                        out.items.push(Item::Line(vec![egui::vec2(r - h, y - h * 0.6), egui::vec2(r, y), egui::vec2(r - h, y + h * 0.6)], thin));
                    }
                    Mark::Dot => out.items.push(Item::Dot(egui::vec2(cx, top - h / 2.0), rule * 1.1)),
                    Mark::DDot => {
                        out.items.push(Item::Dot(egui::vec2(cx - size * 0.1, top - h / 2.0), rule * 1.1));
                        out.items.push(Item::Dot(egui::vec2(cx + size * 0.1, top - h / 2.0), rule * 1.1));
                    }
                }
                if *mark != Mark::Under {
                    out.asc = b.asc + gap + h + thin;
                }
                out.place(b, Vec2::ZERO);
                out
            }
            Node::Fenced { left, body, right } => {
                let b = self.node(body, size);
                // Tall enough to cover the body, centred on the axis.
                let reach = (b.asc - axis).max(b.desc + axis).max(size * 0.5);
                let l = self.delim(left, reach * 2.0 * 1.08, size);
                let r = self.delim(right, reach * 2.0 * 1.08, size);
                let mut out = MathBox {
                    w: l.w + b.w + r.w,
                    asc: b.asc.max(l.asc).max(r.asc),
                    desc: b.desc.max(l.desc).max(r.desc),
                    items: Vec::new(),
                };
                let (lw, bw) = (l.w, b.w);
                out.place(l, Vec2::ZERO);
                out.place(b, egui::vec2(lw, 0.0));
                out.place(r, egui::vec2(lw + bw, 0.0));
                out
            }
            Node::Sized(d, scale) => self.delim(d, size * scale, size),
        }
    }

    /// A delimiter about `height` tall, centred on the maths axis.
    fn delim(&mut self, d: &str, height: f32, size: f32) -> MathBox {
        if d.is_empty() {
            return MathBox { w: size * 0.1, ..Default::default() };
        }
        let probe = self.glyphs(d, size, self.color);
        let ink = (probe.asc + probe.desc).max(1.0);
        let font = (size * height / ink).clamp(size, size * 4.0);
        let mut b = if font > size * 1.01 { self.glyphs(d, font, self.color) } else { probe };
        let shift = -size * 0.25 - (b.desc - b.asc) / 2.0;
        let mut out = MathBox { w: b.w, asc: b.asc - shift, desc: b.desc + shift, items: Vec::new() };
        out.place(std::mem::take(&mut b), egui::vec2(0.0, shift));
        out
    }

    fn scripts(&mut self, base: &Node, sub: Option<&Node>, sup: Option<&Node>, size: f32) -> MathBox {
        let small = (size * 0.7).max(6.0);
        let b = self.node(base, size);
        let sub = sub.map(|n| self.node(n, small));
        let sup = sup.map(|n| self.node(n, small));
        let limits = matches!(base, Node::BigOp { limits: true, named, .. } if self.display || *named);

        let mut out = MathBox { w: b.w, asc: b.asc, desc: b.desc, items: Vec::new() };
        if limits {
            // Above and below, centred: ∑ with i=1 under it and n over it.
            let gap = size * 0.12;
            let w = b.w.max(sub.as_ref().map_or(0.0, |s| s.w)).max(sup.as_ref().map_or(0.0, |s| s.w));
            out.w = w;
            let bw = b.w;
            if let Some(s) = sup {
                let base_y = -(b.asc + gap + s.desc);
                out.asc = -base_y + s.asc;
                let sw = s.w;
                out.place(s, egui::vec2((w - sw) / 2.0, base_y));
            }
            if let Some(s) = sub {
                let base_y = b.desc + gap + s.asc;
                out.desc = base_y + s.desc;
                let sw = s.w;
                out.place(s, egui::vec2((w - sw) / 2.0, base_y));
            }
            out.place(b, egui::vec2((w - bw) / 2.0, 0.0));
            return out;
        }

        // To the right: up for ^, down for _.
        let mut up = (b.asc - small * 0.35).max(size * 0.38);
        let mut down = (b.desc + small * 0.1).max(size * 0.18);
        if let (Some(p), Some(s)) = (&sup, &sub) {
            let clearance = (up - p.desc) - (s.asc - down);
            if clearance < size * 0.12 {
                down += size * 0.12 - clearance;
            }
        }
        // An integral's limits sit further out.
        let lean = if matches!(base, Node::BigOp { named: false, .. }) { size * 0.1 } else { 0.0 };
        let x = b.w + size * 0.03;
        let mut extra: f32 = 0.0;
        if let Some(p) = sup {
            up = up.max(p.desc + size * 0.1);
            out.asc = out.asc.max(up + p.asc);
            extra = extra.max(p.w + lean);
            out.place(p, egui::vec2(x + lean, -up));
        }
        if let Some(s) = sub {
            out.desc = out.desc.max(down + s.desc);
            extra = extra.max(s.w);
            out.place(s, egui::vec2(x, down));
        }
        out.w = x + extra;
        out.place(b, Vec2::ZERO);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(tex: &str) -> Vec<Node> {
        Parser::with_unicode(tex, true).row(0, End::Eof)
    }

    fn raw_count(nodes: &[Node]) -> usize {
        fn count(n: &Node) -> usize {
            match n {
                Node::Raw(_) => 1,
                Node::Group(v) => v.iter().map(count).sum(),
                Node::Scripts { base, sub, sup } => {
                    count(base) + sub.as_deref().map_or(0, count) + sup.as_deref().map_or(0, count)
                }
                Node::Frac { num, den, .. } => count(num) + count(den),
                Node::Sqrt { body, index } => count(body) + index.as_deref().map_or(0, count),
                Node::Accent(b, _) | Node::Fenced { body: b, .. } => count(b),
                _ => 0,
            }
        }
        nodes.iter().map(count).sum()
    }

    #[test]
    fn common_note_maths_parses_without_leftovers() {
        for tex in [
            r"x^2 + y^2 = r^2",
            r"\frac{a}{b} \cdot \sqrt{x} + \sqrt[3]{y}",
            r"\sum_{i=1}^{n} i = \frac{n(n+1)}{2}",
            r"\int_0^\infty e^{-x^2}\,dx = \frac{\sqrt{\pi}}{2}",
            r"\lim_{x \to 0} \frac{\sin x}{x} = 1",
            r"\alpha, \beta, \Gamma \in \mathbb{R}",
            r"\left( \frac{1}{2} \right)^n \le \epsilon",
            r"\vec{v} \cdot \hat{n} = |v| \cos\theta",
            r"f'(x) = \lim_{h\to0}\frac{f(x+h)-f(x)}{h}",
            r"\binom{n}{k} = \frac{n!}{k!(n-k)!}",
            r"\text{if } x > 0",
            r"E = mc^2",
        ] {
            let nodes = parse(tex);
            assert_eq!(raw_count(&nodes), 0, "{tex} left raw parts: {nodes:?}");
        }
    }

    #[test]
    fn scripts_without_a_base_are_still_raised() {
        for tex in ["^2", "_i", "{}^{14}C", "^2_3"] {
            let nodes = parse(tex);
            assert!(matches!(nodes.first(), Some(Node::Scripts { .. })), "{tex}: {nodes:?}");
            assert_eq!(raw_count(&nodes), 0, "{tex}");
        }
    }

    #[test]
    fn unknown_and_broken_input_falls_back_to_raw_text() {
        assert_eq!(raw_count(&parse(r"\foo + 1")), 1);
        assert_eq!(raw_count(&parse(r"\begin{pmatrix} 1 & 2 \end{pmatrix}")), 1);
        assert_eq!(raw_count(&parse("a }")), 1);
    }

    #[test]
    fn nothing_panics_on_odd_input() {
        let ctx = egui::Context::default();
        let deep = "{".repeat(500) + &"\\frac{".repeat(200);
        let inputs = [
            "", " ", "^", "_", "x^", "x_", "^^__", "{", "}", "{{}", "\\", "\\\\", "\\left(", "\\right)",
            "\\left", "\\sqrt[", "\\sqrt[3", "\\frac", "\\frac{1}", "\\begin{matrix", "\\text{", "x''''",
            "é∑😀", "\\mathbb{}", "\\vec", "a_{b_{c_{d_{e}}}}", "\\big", "\\left.\\right.", deep.as_str(),
        ];
        for tex in inputs {
            let mut out = ctx.run_ui(Default::default(), |ui| {
                show(ui, tex, true);
                show(ui, tex, false);
            });
            out.textures_delta.clear();
        }
    }

    #[test]
    fn hiding_bitmaps_renames_only_those_tables() {
        // A one-face directory: sfnt version, 3 tables, then 16-byte records.
        let mut font = vec![0, 1, 0, 0, 0, 3, 0, 0, 0, 0, 0, 0];
        for tag in [b"EBDT", b"EBLC", b"GDEF"] {
            font.extend_from_slice(tag);
            font.extend_from_slice(&[0; 12]);
        }
        hide_bitmaps(&mut font, 0);
        assert_eq!(&font[12..16], b"EBDS");
        assert_eq!(&font[28..32], b"EBLB");
        assert_eq!(&font[44..48], b"GDEF");
        // Garbage or short input is left alone, without panicking.
        hide_bitmaps(&mut [0u8; 3], 0);
        hide_bitmaps(&mut b"ttcf".to_vec(), 5);
    }

    /// Cambria Math's digits and + = must take the text colour (they didn't,
    /// in light mode, while the font's bitmaps were in use).
    #[test]
    fn maths_glyphs_take_the_text_colour() {
        let ctx = egui::Context::default();
        install_font(&ctx);
        if !MATH_FONT.load(Ordering::Relaxed) {
            return; // no Cambria on this machine
        }
        let mut out = ctx.run_ui(Default::default(), |ui| show(ui, "n+1=2", true));
        out.textures_delta.clear();
        let mut seen = 0;
        for c in &out.shapes {
            if let egui::Shape::Text(t) = &c.shape {
                for g in t.galley.rows.iter().flat_map(|r| r.row.glyphs.iter()) {
                    assert!(!g.is_color, "{:?} would be drawn as a colour bitmap", g.chr);
                    seen += 1;
                }
            }
        }
        assert!(seen >= 5);
    }

    #[test]
    fn letters_and_greek_use_maths_italic_when_the_font_is_there() {
        assert_eq!(styled('x', Alphabet::Italic, true), '𝑥');
        assert_eq!(styled('h', Alphabet::Italic, true), 'ℎ');
        assert_eq!(styled('R', Alphabet::DoubleStruck, true), 'ℝ');
        assert_eq!(styled('A', Alphabet::Bold, true), '𝐀');
        assert_eq!(styled('L', Alphabet::Script, true), 'ℒ');
        assert_eq!(styled('x', Alphabet::Upright, true), 'x');
        assert_eq!(styled('x', Alphabet::Italic, false), 'x'); // no maths font: plain letters
        assert_eq!(italic_greek("α"), "𝛼");
        assert_eq!(italic_greek("Ω"), "Ω");
    }
}

