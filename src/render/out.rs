//! Skládání slov do řádků, odsazení a prázdné řádky.

use std::collections::HashSet;

use ratatui::style::{Color, Style};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};
use url::Url;

use super::{Ctx, Heading, Join, Line, Part, Picture, Span};

struct Prefix {
    /// Odrážka pro první řádek, má stejnou šířku jako `rest`.
    first: Option<String>,
    rest: String,
}

/// Skládá slova do řádků a hlídá odsazení a prázdné řádky.
pub(super) struct Out {
    pub(super) width: usize,
    pub(super) lines: Vec<Line>,
    cur: Line,
    cur_w: usize,
    word: Line,
    word_w: usize,
    space: Option<(Style, Option<usize>)>,
    prefixes: Vec<Prefix>,
    /// Hloubka odsazení, se kterou se má před dalším řádkem vložit mezera.
    pub(super) blank: Option<usize>,
    pub(super) anchors: Vec<(String, usize)>,
    pub(super) pictures: Vec<Picture>,
    pub(super) parts: Vec<Part>,
    pub(super) headings: Vec<Heading>,
    /// Jak rozepsaný řádek navazuje na předchozí.
    join: Join,
    /// Počet dosud vypsaných znaků.
    pub(super) emitted: usize,
    /// Prvky, které mají při zápisu řádku dostat rámeček.
    pub(super) boxed: HashSet<usize>,
}

pub(super) fn push_str(line: &mut Line, text: &str, style: Style, item: Option<usize>) {
    match line.last_mut() {
        Some(s) if s.style == style && s.item == item => s.text.push_str(text),
        _ => line.push(Span { text: text.to_string(), style, item }),
    }
}

impl Out {
    pub(super) fn new(width: usize) -> Self {
        Self {
            width,
            lines: Vec::new(),
            cur: Vec::new(),
            cur_w: 0,
            word: Vec::new(),
            word_w: 0,
            space: None,
            prefixes: Vec::new(),
            blank: None,
            anchors: Vec::new(),
            pictures: Vec::new(),
            parts: Vec::new(),
            headings: Vec::new(),
            join: Join::Nothing,
            emitted: 0,
            boxed: HashSet::new(),
        }
    }

    pub(super) fn avail(&self) -> usize {
        let used: usize = self.prefixes.iter().map(|p| p.rest.width()).sum();
        self.width.saturating_sub(used).max(1)
    }

    /// Sloupec, kde začíná obsah řádku.
    pub(super) fn indent(&self) -> usize {
        self.width - self.avail().min(self.width)
    }

    /// Převezme, co si o svých řádcích pamatuje samostatně vykreslený obsah, který na stránce leží od daného místa.
    pub(super) fn adopt(&mut self, inner: &mut Self, line: usize, col: usize) {
        self.anchors.extend(inner.anchors.drain(..).map(|(n, l)| (n, l + line)));
        self.pictures.extend(inner.pictures.drain(..).map(|p| Picture { line: p.line + line, col: p.col + col, ..p }));
        self.headings.extend(inner.headings.drain(..).map(|h| Heading { line: h.line + line, ..h }));
        self.parts.extend(inner.parts.drain(..).map(|p| Part { line: p.line + line, col: p.col + col, ..p }));
    }

    fn put_char(&mut self, c: char, style: Style, item: Option<usize>) {
        // Řídicí znaky, měkké dělení a přepínače směru textu se nevypisují.
        if c.is_control() || matches!(c, '\u{ad}' | '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}') {
            return;
        }
        let c = if c == '\u{a0}' { ' ' } else { c };
        push_str(&mut self.word, c.encode_utf8(&mut [0; 4]), style, item);
        self.word_w += c.width().unwrap_or(0);
        self.emitted += 1;
    }

    pub(super) fn text(&mut self, text: &str, ctx: Ctx) {
        for c in text.chars() {
            match c {
                '\n' if ctx.pre => self.newline(),
                '\t' if ctx.pre => (0..4).for_each(|_| self.put_char(' ', ctx.style, ctx.item)),
                ' ' | '\t' | '\n' | '\r' | '\x0c' if !ctx.pre => {
                    self.flush_word();
                    self.space.get_or_insert((ctx.style, ctx.item));
                }
                _ => self.put_char(c, ctx.style, ctx.item),
            }
        }
    }

    /// Text u pravého okraje současného řádku. Když se tam nevejde, pokračuje na dalším.
    pub(super) fn right(&mut self, text: &str, ctx: Ctx) {
        self.flush_word();
        self.space = None;
        if !self.cur.is_empty() && self.cur_w + 1 + text.width() > self.avail() {
            self.commit();
        }
        let gap = self.avail().saturating_sub(self.cur_w + text.width());
        push_str(&mut self.cur, &" ".repeat(gap), Style::default(), None);
        self.cur_w += gap;
        self.literal(text, ctx);
        self.flush_word();
    }

    /// Text, ve kterém se mezery zachovají a neláme se v nich.
    pub(super) fn literal(&mut self, text: &str, ctx: Ctx) {
        text.chars().for_each(|c| self.put_char(c, ctx.style, ctx.item));
    }

    pub(super) fn flush_word(&mut self) {
        if self.word.is_empty() {
            return;
        }
        let avail = self.avail();
        let word = std::mem::take(&mut self.word);
        let word_w = std::mem::take(&mut self.word_w);
        let space = self.space.take().filter(|_| !self.cur.is_empty());
        if !self.cur.is_empty() && self.cur_w + space.is_some() as usize + word_w > avail {
            self.commit();
            self.join = if space.is_some() { Join::Space } else { Join::Word };
        } else if let Some((style, item)) = space {
            // Mezera patří k odkazu, jen když jím pokračuje i následující slovo.
            let inside = item.is_some() && word[0].item == item && self.cur.last().is_some_and(|s| s.item == item);
            let (style, item) = if inside { (style, item) } else { (Style::default(), None) };
            push_str(&mut self.cur, " ", style, item);
            self.cur_w += 1;
        }
        if word_w <= avail {
            for s in word {
                push_str(&mut self.cur, &s.text, s.style, s.item);
            }
            self.cur_w += word_w;
            return;
        }
        for s in word {
            for c in s.text.chars() {
                let w = c.width().unwrap_or(0);
                if self.cur_w + w > avail && !self.cur.is_empty() {
                    self.commit();
                    self.join = Join::Word;
                }
                push_str(&mut self.cur, c.encode_utf8(&mut [0; 4]), s.style, s.item);
                self.cur_w += w;
            }
        }
    }

    fn commit(&mut self) {
        let content = std::mem::take(&mut self.cur);
        let content_w = std::mem::take(&mut self.cur_w);
        let join = std::mem::replace(&mut self.join, Join::Nothing);
        // Odrážka a číslo položky k textu patří, odsazení a svislá čára citace ne.
        let width = |prefixes: &[Prefix]| prefixes.iter().map(|p| p.rest.width()).sum::<usize>();
        let marker = self.prefixes.iter().position(|p| p.first.is_some()).unwrap_or(self.prefixes.len());
        let (col, marker_w) = (width(&self.prefixes[..marker]), width(&self.prefixes[marker..]));
        let line = self.push_line(content);
        if content_w > 0 {
            self.parts.push(Part { line, col, width: marker_w + content_w, join });
        }
    }

    /// Zapíše řádek a vrátí jeho pořadí.
    pub(super) fn push_line(&mut self, content: Line) -> usize {
        if let Some(depth) = self.blank.take() {
            self.push_blank(depth);
        }
        let edges = self.field_edges(&content);
        let dim = Style::new().fg(Color::DarkGray);
        let rest: String = self.prefixes.iter().map(|p| p.rest.as_str()).collect();
        let mut line = Line::new();
        for p in &mut self.prefixes {
            let text = p.first.take().unwrap_or_else(|| p.rest.clone());
            push_str(&mut line, &text, dim, None);
        }
        line.extend(content);
        let at = self.lines.len();
        let Some((top, bottom)) = edges else {
            self.lines.push(line);
            return at;
        };
        let edge = |content: Line| {
            let mut line = Line::new();
            push_str(&mut line, &rest, dim, None);
            line.extend(content);
            line
        };
        self.lines.extend([edge(top), line, edge(bottom)]);
        at + 1
    }

    /// Horní a dolní hrany rámečků kolem polí na řádku, pokud na něm nějaká jsou.
    fn field_edges(&self, content: &Line) -> Option<(Line, Line)> {
        let is_boxed = |s: &Span| s.item.is_some_and(|i| self.boxed.contains(&i));
        if self.boxed.is_empty() || !content.iter().any(is_boxed) {
            return None;
        }
        let (mut top, mut bottom) = (Line::new(), Line::new());
        for part in content.chunk_by(|a, b| a.item == b.item) {
            let width: usize = part.iter().map(|s| s.text.width()).sum();
            if is_boxed(&part[0]) {
                let rule = "─".repeat(width.saturating_sub(2));
                push_str(&mut top, &format!("╭{rule}╮"), part[0].style, part[0].item);
                push_str(&mut bottom, &format!("╰{rule}╯"), part[0].style, part[0].item);
            } else {
                push_str(&mut top, &" ".repeat(width), Style::default(), None);
                push_str(&mut bottom, &" ".repeat(width), Style::default(), None);
            }
        }
        Some((top, bottom))
    }

    fn push_blank(&mut self, depth: usize) {
        let blank = |l: &Line| l.iter().all(|s| s.item.is_none() && s.text.chars().all(|c| c == ' ' || c == '│'));
        let after_picture = self.pictures.last().is_some_and(|p| p.line + p.rows == self.lines.len());
        if !after_picture && self.lines.last().is_none_or(blank) {
            return;
        }
        let text: String = self.prefixes.iter().take(depth).map(|p| p.rest.as_str()).collect();
        let text = text.trim_end().to_string();
        self.lines.push(vec![Span { text, style: Style::new().fg(Color::DarkGray), item: None }]);
    }

    /// Vyhradí místo pro obrázek. Mezery nesou odkaz, takže na obrázek jde kliknout.
    pub(super) fn picture(&mut self, url: Url, cols: usize, rows: usize, item: Option<usize>) {
        self.flush();
        for row in 0..rows {
            let line = self.push_line(vec![Span { text: " ".repeat(cols), style: Style::default(), item }]);
            if row == 0 {
                let col = self.indent();
                self.pictures.push(Picture { url: url.clone(), line, col, cols, rows, item });
            }
        }
        self.emitted += 1;
    }

    /// Ukončí rozepsaný řádek, pokud na něm něco je.
    pub(super) fn flush(&mut self) {
        self.flush_word();
        self.space = None;
        if !self.cur.is_empty() {
            self.commit();
        }
        self.join = Join::Nothing;
    }

    /// Vynucený konec řádku, i prázdného.
    pub(super) fn newline(&mut self) {
        self.flush_word();
        self.space = None;
        self.commit();
        self.join = Join::Space;
    }

    pub(super) fn margin(&mut self) {
        self.flush();
        let depth = self.prefixes.len();
        self.blank = Some(self.blank.map_or(depth, |b| b.min(depth)));
    }

    pub(super) fn push_prefix(&mut self, first: Option<String>, rest: &str) {
        self.flush();
        let deep = self.avail() < rest.width() + 20;
        let rest = if deep { String::new() } else { rest.to_string() };
        let first = first.filter(|_| !deep);
        self.prefixes.push(Prefix { first, rest });
    }

    pub(super) fn pop_prefix(&mut self) {
        self.flush();
        self.prefixes.pop();
        self.blank = self.blank.map(|b| b.min(self.prefixes.len()));
    }

    pub(super) fn anchor(&mut self, name: &str) {
        let pending = self.cur.is_empty() && self.blank.is_some() && !self.lines.is_empty();
        self.anchors.push((name.to_string(), self.lines.len() + pending as usize));
    }
}
