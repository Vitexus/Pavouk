//! Převod DOM na řádky textu o dané šířce.

mod out;
mod table;

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use ego_tree::{NodeId, NodeRef};
use ratatui::style::{Color, Modifier, Style};
use scraper::Node;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};
use url::Url;

use self::out::{Out, push_str};
use crate::images::{Known, Sizes, too_small};
use crate::net::has_pdf_extension;
use crate::page::{Kind, Page, attr, clean, is_hidden, tag, text_of};
use crate::reader::Article;
use crate::texts::t;
use crate::youtube;

/// Šířka pro měření přirozené velikosti buněk tabulky.
const UNBOUNDED: usize = 10_000;
/// Hlouběji zanořené prvky se vypíší jako prostý text, aby nepřetekl zásobník.
const MAX_DEPTH: usize = 300;
/// V užším místě by rámeček sebral příliš mnoho textu.
const MIN_FRAME: usize = 24;
const MIN_FIELD_FRAME: usize = 10;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Media {
    Audio,
    Video,
    Document,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    Link(String),
    /// Obsah, který Pavouk sám nezobrazí a předá ho jinému programu.
    Media { src: String, kind: Media },
    Field(usize),
}

#[derive(Debug, Clone)]
pub struct Span {
    pub text: String,
    pub style: Style,
    pub item: Option<usize>,
}

pub type Line = Vec<Span>;

/// Místo vyhrazené pro obrázek.
#[derive(Debug, Clone, PartialEq)]
pub struct Picture {
    pub url: Url,
    pub line: usize,
    pub col: usize,
    pub cols: usize,
    pub rows: usize,
    pub item: Option<usize>,
}

/// Jak úsek textu navazuje na předchozí.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Join {
    /// Nenavazuje, začíná jím odstavec, buňka tabulky a podobně.
    Nothing,
    /// Řádek skončil v mezeře nebo značkou `br`.
    Space,
    /// Řádek se zalomil uprostřed slova.
    Word,
}

/// Souvislý úsek textu na jednom řádku. Nepatří do něj odsazení, rámečky ani sousední buňky tabulky.
#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    pub line: usize,
    pub col: usize,
    pub width: usize,
    pub join: Join,
}

/// Nadpis do osnovy stránky.
#[derive(Debug, Clone, PartialEq)]
pub struct Heading {
    pub line: usize,
    /// Úroveň od 1 do 6.
    pub level: u8,
    pub text: String,
}

pub struct Layout {
    pub lines: Vec<Line>,
    /// Text stránky v pořadí, v jakém se čte.
    pub parts: Vec<Part>,
    pub headings: Vec<Heading>,
    pub pictures: Vec<Picture>,
    /// Obrázky, které by se zobrazily, kdyby byly stažené.
    pub wanted: Vec<Url>,
    pub items: Vec<Item>,
    /// Řádek a sloupec, kde prvek začíná. `None`, pokud nemá viditelný text.
    pub positions: Vec<Option<(usize, usize)>>,
    pub anchors: HashMap<String, usize>,
    /// Řádek, kde začíná hlavní obsah.
    pub main: Option<usize>,
}

pub fn line_text(line: &Line) -> String {
    line.iter().map(|s| s.text.as_str()).collect()
}

fn line_width(line: &Line) -> usize {
    line.iter().map(|s| s.text.width()).sum()
}

/// Bez `images` se místo obrázků vypíšou popisky. S `frames` dostanou pole, tabulky a kód rámečky.
/// S `article` se vypíše jen článek.
pub fn render(page: &Page, width: usize, images: Option<&Sizes>, frames: bool, article: Option<&Article>) -> Layout {
    let mut r = Renderer {
        fields: page.fields.iter().enumerate().map(|(i, f)| (f.node, i)).collect(),
        page,
        images,
        frames,
        skip: article.map(|a| &a.skip),
        wanted: Vec::new(),
        out: Out::new(width.max(10)),
        items: Vec::new(),
        lists: Vec::new(),
    };
    if let Some(heading) = article.and_then(|a| a.heading.as_ref()) {
        let ctx = Ctx { style: heading_style(Style::default(), "h1"), ..Ctx::default() };
        r.heading(1, None, |r| r.out.text(heading, ctx));
    }
    if let Some(lead) = article.and_then(|a| page.html.tree.get(a.lead?)) {
        r.walk(lead, Ctx::default());
        r.out.margin();
    }
    let root = article.and_then(|a| page.html.tree.get(a.root)).unwrap_or(page.html.tree.root());
    r.walk(root, Ctx::default());
    r.out.flush();
    let Out { lines, parts, headings, anchors, pictures, .. } = r.out;
    let mut wanted = r.wanted;
    let mut seen = HashSet::new();
    wanted.retain(|u| seen.insert(u.clone()));

    let mut positions = vec![None; r.items.len()];
    for (y, line) in lines.iter().enumerate() {
        let mut x = 0;
        for span in line {
            if let Some(i) = span.item {
                positions[i].get_or_insert((y, x));
            }
            x += span.text.width();
        }
    }
    let mut map = HashMap::new();
    let mut main = None;
    for (name, line) in anchors {
        let line = line.min(lines.len().saturating_sub(1));
        if name == MAIN {
            main.get_or_insert(line);
        } else {
            map.entry(name).or_insert(line);
        }
    }
    Layout { lines, parts, headings, pictures, wanted, items: r.items, positions, anchors: map, main }
}

/// Umí terminál 24bitové barvy?
pub fn truecolor() -> bool {
    static SUPPORTED: LazyLock<bool> =
        // Konzole ve Windows je umějí všechny, jen to neoznamují.
        LazyLock::new(|| cfg!(windows) || std::env::var("COLORTERM").is_ok_and(|v| matches!(v.as_str(), "truecolor" | "24bit")));
    *SUPPORTED
}

fn heading_style(style: Style, name: &str) -> Style {
    let bold = style.add_modifier(Modifier::BOLD);
    match name {
        "h1" => bold.fg(Color::Magenta).add_modifier(Modifier::UNDERLINED),
        _ => bold.fg(heading_color(name, truecolor())),
    }
}

/// Barvy nadpisů h2 až h6 z palety Catppuccin Mocha a k nim nejbližší z 256 barev.
fn heading_color(name: &str, truecolor: bool) -> Color {
    let (rgb, indexed) = match name {
        "h2" => (0xfab387, 216), // peach
        "h3" => (0xf9e2af, 223), // yellow
        "h4" => (0xa6e3a1, 151), // green
        "h5" => (0x74c7ec, 117), // sapphire
        _ => (0xb4befe, 147),    // lavender
    };
    if truecolor { Color::from_u32(rgb) } else { Color::Indexed(indexed) }
}

/// V užším místě se místo obrázku vypíše popisek.
const MIN_PICTURE: usize = 6;

/// Vnitřní název kotvy hlavního obsahu; skutečné id nemůže obsahovat řídicí znak.
const MAIN: &str = "\0main";

#[derive(Clone, Copy, Default)]
struct Ctx {
    style: Style,
    item: Option<usize>,
    pre: bool,
    depth: usize,
}

struct Renderer<'a> {
    page: &'a Page,
    images: Option<&'a Sizes<'a>>,
    frames: bool,
    skip: Option<&'a HashSet<NodeId>>,
    wanted: Vec<Url>,
    fields: HashMap<NodeId, usize>,
    out: Out,
    items: Vec<Item>,
    /// Zásobník seznamů; `Some` je pořadové číslo číslovaného seznamu.
    lists: Vec<Option<i64>>,
}

#[derive(Default)]
struct Frame {
    title: String,
    /// Roztáhnout na celou dostupnou šířku, jinak jen podle obsahu.
    full: bool,
    /// Sloupce obsahu, kde na horní a dolní hranu navazuje svislá čára.
    top: Vec<usize>,
    bottom: Vec<usize>,
    /// Řádek obsahu s vodorovnou čárou přes celý rámeček.
    rule: Option<usize>,
}

impl<'a> Renderer<'a> {
    fn children(&mut self, node: NodeRef<'a, Node>, ctx: Ctx) {
        for child in node.children() {
            self.walk(child, ctx);
        }
    }

    fn item(&mut self, item: Item) -> Option<usize> {
        self.items.push(item);
        Some(self.items.len() - 1)
    }

    fn walk(&mut self, node: NodeRef<'a, Node>, mut ctx: Ctx) {
        if let Some(text) = node.value().as_text() {
            return self.out.text(text, ctx);
        }
        let Some(el) = node.value().as_element() else {
            return self.children(node, ctx);
        };
        if self.skip.is_some_and(|s| s.contains(&node.id())) {
            return;
        }
        let name = el.name();
        // Po načtení přes Firefox skripty proběhly, takže náhrada za ně na stránku nepatří.
        let replaced = name == "x-noscript" && self.page.request.js;
        if is_hidden(node)
            || replaced
            || matches!(name, "script" | "style" | "template" | "math" | "canvas" | "datalist" | "title" | "noframes" | "noembed")
        {
            return;
        }
        // <meta refresh> je bez JavaScriptu často jediná cesta dál. <noscript> v hlavičce ji podle pravidel HTML
        // předčasně ukončí, proto se <meta> i <title> mohou objevit také v těle stránky.
        if matches!(name, "head" | "meta") {
            return self.meta_refresh(node, ctx);
        }
        ctx.depth += 1;
        if ctx.depth > MAX_DEPTH {
            for n in node.descendants() {
                let visible = !n.parent().is_some_and(|p| matches!(tag(p), "script" | "style"));
                if let Some(t) = n.value().as_text().filter(|_| visible) {
                    self.out.text(t, ctx);
                }
            }
            return;
        }
        if let Some(id) = el.attr("id") {
            self.out.anchor(id);
        }
        if matches!(name, "main" | "article") || el.attr("role") == Some("main") {
            self.out.flush();
            self.out.anchor(MAIN);
        }

        let bold = ctx.style.add_modifier(Modifier::BOLD);
        match name {
            "b" | "strong" => self.children(node, Ctx { style: bold, ..ctx }),
            "i" | "em" | "cite" | "dfn" | "var" => {
                self.children(node, Ctx { style: ctx.style.add_modifier(Modifier::ITALIC), ..ctx })
            }
            "u" | "ins" => self.children(node, Ctx { style: ctx.style.add_modifier(Modifier::UNDERLINED), ..ctx }),
            "s" | "del" | "strike" => {
                self.children(node, Ctx { style: ctx.style.add_modifier(Modifier::CROSSED_OUT), ..ctx })
            }
            "mark" => self.children(node, Ctx { style: ctx.style.fg(Color::Yellow), ..ctx }),
            "code" | "kbd" | "samp" | "tt" if !ctx.pre => {
                self.children(node, Ctx { style: ctx.style.fg(Color::Green), ..ctx })
            }
            // Vlastní značka domovské stránky, z webu se vypíše jako běžný text.
            "x-right" if self.page.url.scheme() == "about" => {
                let style = Style::new().fg(Color::DarkGray).add_modifier(Modifier::ITALIC);
                self.out.right(&text_of(node), Ctx { style, ..ctx });
            }
            "br" => self.out.newline(),
            "a" => self.link(node, ctx),
            "img" => self.image(node, ctx),
            "svg" => self.drawing(node, ctx),
            "iframe" | "frame" | "video" | "audio" | "embed" => self.media(node, ctx),
            // Co Pavouk neumí zobrazit, za to stránka uvnitř značky nabízí náhradu.
            "object" if self.media_source(node).is_some_and(|src| self.is_pdf(node, src)) => self.media(node, ctx),
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                let ctx = Ctx { style: heading_style(ctx.style, name), ..ctx };
                self.heading(name.as_bytes()[1] - b'0', Some(node), |r| r.children(node, ctx));
            }
            "p" | "figure" | "form" => self.block(node, ctx),
            "fieldset" => self.fieldset(node, ctx),
            "pre" => self.framed_block(node, None, Ctx { style: ctx.style.fg(Color::Green), pre: true, ..ctx }),
            "blockquote" => {
                self.out.margin();
                self.out.push_prefix(None, "│ ");
                self.children(node, ctx);
                self.out.pop_prefix();
                self.out.margin();
            }
            "ul" | "ol" | "menu" => {
                let start = el.attr("start").and_then(|s| s.parse().ok()).unwrap_or(1);
                let nested = !self.lists.is_empty();
                if nested { self.out.flush() } else { self.out.margin() }
                self.lists.push((name == "ol").then_some(start));
                self.children(node, ctx);
                self.lists.pop();
                if nested { self.out.flush() } else { self.out.margin() }
            }
            "li" => {
                let marker = match self.lists.last_mut() {
                    Some(Some(n)) => {
                        *n = n.saturating_add(1);
                        format!("{:>2}. ", *n - 1)
                    }
                    _ => "• ".to_string(),
                };
                let rest = " ".repeat(marker.width());
                self.out.push_prefix(Some(marker), &rest);
                self.children(node, ctx);
                self.out.pop_prefix();
            }
            "dt" => {
                self.out.flush();
                self.children(node, Ctx { style: bold, ..ctx });
                self.out.flush();
            }
            "dd" => {
                self.out.push_prefix(None, "   ");
                self.children(node, ctx);
                self.out.pop_prefix();
            }
            "hr" => {
                self.out.flush();
                let w = if self.out.width >= UNBOUNDED { 3 } else { self.out.avail() };
                self.out.push_line(vec![Span { text: "─".repeat(w), style: Style::new().fg(Color::DarkGray), item: None }]);
            }
            "table" => self.table(node, ctx),
            "input" | "button" | "select" | "textarea" => self.field(node, ctx),
            "address" | "article" | "aside" | "body" | "caption" | "center" | "details" | "dialog" | "div" | "dl"
            | "figcaption" | "footer" | "header" | "hgroup" | "html" | "legend" | "main" | "nav" | "section"
            | "summary" | "tr" | "tbody" | "thead" | "tfoot" => {
                self.out.flush();
                self.children(node, ctx);
                self.out.flush();
            }
            _ => self.children(node, ctx),
        }
    }

    fn block(&mut self, node: NodeRef<'a, Node>, ctx: Ctx) {
        self.out.margin();
        self.children(node, ctx);
        self.out.margin();
    }

    /// Vypíše nadpis a zapíše ho do osnovy. Text pro ni se bere z hotových řádků, takže odpovídá tomu, co je vidět.
    fn heading(&mut self, level: u8, node: Option<NodeRef<'a, Node>>, draw: impl FnOnce(&mut Self)) {
        self.out.margin();
        let (first_part, first_picture, indent) = (self.out.parts.len(), self.out.pictures.len(), self.out.indent());
        draw(self);
        self.out.margin();

        // Kousky textu a odkazy, ke kterým patří.
        let mut pieces: Vec<(Option<usize>, String)> = Vec::new();
        let parts = &self.out.parts[first_part..];
        for part in parts {
            if let Some(last) = pieces.last_mut().filter(|_| part.join != Join::Word) {
                last.1.push(' ');
            }
            // Odrážka seznamu, ve kterém nadpis je, do osnovy nepatří.
            let shown = part.col.max(indent)..part.col + part.width;
            let (mut col, mut inside) = (0, false);
            for span in &self.out.lines[part.line] {
                for c in span.text.chars() {
                    let width = c.width().unwrap_or(0);
                    // Znaménko bez šířky patří k předchozímu písmenu.
                    inside = if width > 0 { shown.contains(&col) } else { inside };
                    col += width;
                    match pieces.last_mut() {
                        _ if !inside => {}
                        Some(last) if last.0 == span.item => last.1.push(c),
                        _ => pieces.push((span.item, c.into())),
                    }
                }
            }
        }
        // Dokumentace mívá u nadpisu odkaz na něj samotný: znak jako # a ¶, nebo jen popisek ikony v závorce.
        let is_mark = |item: Option<usize>, text: &str| {
            let to_place = item.is_some_and(|i| matches!(&self.items[i], Item::Link(href) if href.contains('#')));
            to_place && (text.starts_with('[') || !text.contains(char::is_alphanumeric))
        };
        let text: String = pieces.iter().filter(|(item, text)| !is_mark(*item, text)).map(|p| p.1.as_str()).collect();
        let mut text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let mut line = parts.first().map(|p| p.line);
        // Nadpis z jediného obrázku, typicky logo, zastoupí jeho popisek.
        if let Some(picture) = self.out.pictures.get(first_picture).filter(|_| text.is_empty()) {
            let alt = |n| attr(n, "alt").map(str::trim).filter(|alt| tag(n) == "img" && !alt.is_empty());
            text = node.and_then(|n| n.descendants().find_map(alt)).map(|alt| format!("[{}]", clean(alt))).unwrap_or_default();
            line = Some(picture.line);
        }
        if let Some(line) = line.filter(|_| !text.is_empty()) {
            self.out.headings.push(Heading { line, level, text });
        }
    }

    fn fieldset(&mut self, node: NodeRef<'a, Node>, ctx: Ctx) {
        // Popisek s vlastními prvky musí zůstat v obsahu, aby se daly vybrat.
        let plain = |n: &NodeRef<'a, Node>| {
            !n.descendants().any(|d| matches!(tag(d), "a" | "img" | "input" | "button" | "select" | "textarea"))
        };
        let legend = node.children().find(|n| tag(*n) == "legend").filter(plain);
        self.framed_block(node, legend, ctx);
    }

    /// Blok v rámečku. `title` je potomek, jehož text se místo do obsahu vypíše do horní hrany.
    fn framed_block(&mut self, node: NodeRef<'a, Node>, title: Option<NodeRef<'a, Node>>, ctx: Ctx) {
        if !self.can_frame() {
            return self.block(node, ctx);
        }
        self.out.margin();
        let outer = self.open_frame();
        for child in node.children().filter(|c| title.is_none_or(|t| t.id() != c.id())) {
            self.walk(child, ctx);
        }
        let text: String = title.iter().flat_map(|t| t.descendants()).filter_map(|n| n.value().as_text().map(|t| &**t)).collect();
        self.close_frame(outer, Frame { title: clean(&text.split_whitespace().collect::<Vec<_>>().join(" ")), full: true, ..Frame::default() });
        self.out.margin();
    }

    fn can_frame(&self) -> bool {
        self.frames && self.out.avail() >= MIN_FRAME
    }

    /// Další obsah půjde do rámečku. Vrací okolní výstup pro `close_frame`.
    fn open_frame(&mut self) -> Out {
        self.out.flush();
        let width = if self.out.width >= UNBOUNDED { UNBOUNDED } else { self.out.avail() - 4 };
        std::mem::replace(&mut self.out, Out::new(width))
    }

    fn close_frame(&mut self, outer: Out, frame: Frame) {
        self.out.flush();
        let mut inner = std::mem::replace(&mut self.out, outer);
        if inner.lines.is_empty() {
            let here = self.out.lines.len();
            self.out.anchors.extend(inner.anchors.into_iter().map(|(n, _)| (n, here)));
            return;
        }
        let dim = Style::new().fg(Color::DarkGray);
        let edge = |text: String| vec![Span { text, style: dim, item: None }];
        let full = frame.full && inner.width < UNBOUNDED;
        let title = fit(&frame.title, inner.width - 1);
        let content = inner.lines.iter().map(line_width).max().unwrap_or(0).max(title.1 + 1);
        let width = if full { inner.width } else { content };
        let rule = |ticks: &[usize], tick: char| -> String {
            (0..width + 2).map(|x| if x > 0 && ticks.contains(&(x - 1)) { tick } else { '─' }).collect()
        };

        if title.1 == 0 {
            self.out.push_line(edge(format!("╭{}╮", rule(&frame.top, '┬'))));
        } else {
            let mut line = edge("╭─┐".into());
            push_str(&mut line, &title.0, Style::new().add_modifier(Modifier::BOLD), None);
            push_str(&mut line, &format!("┌{}╮", "─".repeat(width - 1 - title.1)), dim, None);
            let line = self.out.push_line(line);
            self.out.parts.push(Part { line, col: self.out.indent() + 3, width: title.1, join: Join::Nothing });
        }
        self.out.adopt(&mut inner, self.out.lines.len(), self.out.indent() + 2);
        for (i, content) in inner.lines.into_iter().enumerate() {
            let (start, end, fill) = if frame.rule == Some(i) { ("├─", "─┤", "─") } else { ("│ ", " │", " ") };
            let missing = width.saturating_sub(line_width(&content));
            let mut line = edge(start.into());
            line.extend(content);
            push_str(&mut line, &format!("{}{end}", fill.repeat(missing)), dim, None);
            self.out.push_line(line);
        }
        self.out.push_line(edge(format!("╰{}╯", rule(&frame.bottom, '┴'))));
        self.out.emitted += inner.emitted;
    }

    fn link(&mut self, node: NodeRef<'a, Node>, ctx: Ctx) {
        if let Some(name) = attr(node, "name") {
            self.out.anchor(name);
        }
        let Some(href) = attr(node, "href") else {
            return self.children(node, ctx);
        };
        if href.trim_start().to_ascii_lowercase().starts_with("javascript:") {
            return self.children(node, ctx);
        }
        let item = self.item(Item::Link(href.to_string()));
        let ctx = Ctx { item, style: ctx.style.fg(Color::Blue).add_modifier(Modifier::UNDERLINED), ..ctx };
        let before = self.out.emitted;
        self.children(node, ctx);
        if self.out.emitted == before {
            // Odkaz jen s ikonou: zkusíme popisek pro čtečky.
            if let Some(label) = attr(node, "aria-label").or(attr(node, "title")).filter(|l| !l.trim().is_empty()) {
                self.out.text(&format!("[{}]", label.trim()), ctx);
            }
        }
    }

    fn image(&mut self, node: NodeRef<'a, Node>, ctx: Ctx) {
        let alt = attr(node, "alt").unwrap_or("").trim();
        let src = image_source(node);
        // Odkaz vzniká vždy, aby se číslování prvků po dotažení obrázků nezměnilo.
        let ctx = self.media_ctx(src, ctx);
        if self.picture(node, src, ctx) || alt.is_empty() {
            return;
        }
        self.out.text(&format!("[{alt}]"), ctx);
    }

    /// Kresba zapsaná přímo ve stránce. Ikony a ozdoby mezi `drawings` nejsou.
    fn drawing(&mut self, node: NodeRef<'a, Node>, ctx: Ctx) {
        let Some(drawing) = self.page.drawings.get(&node.id()) else { return };
        let ctx = self.media_ctx(None, ctx);
        if self.images.is_some() && self.out.avail() >= MIN_PICTURE && self.place(drawing.url.clone(), None, ctx) {
            return;
        }
        if !drawing.label.is_empty() {
            self.out.text(&format!("[{}]", drawing.label), ctx);
        }
    }

    /// Vloží obrázek, pokud už je stažený. Jinak ho případně zařadí ke stažení.
    fn picture(&mut self, node: NodeRef<'a, Node>, src: Option<&str>, ctx: Ctx) -> bool {
        let Some(src) = src.filter(|_| self.images.is_some()) else { return false };
        let pixels = |name| attr(node, name).and_then(|v| v.trim().trim_end_matches("px").parse::<u32>().ok());
        let declared = pixels("width").filter(|w| *w > 0);
        if too_small(declared, pixels("height").filter(|h| *h > 0)) || self.out.avail() < MIN_PICTURE {
            return false;
        }
        let Some(url) = self.page.resolve(src) else { return false };
        // Weby s odloženým načítáním mívají tentýž obrázek ještě jednou v <noscript>.
        let repeated = self.out.pictures.last().is_some_and(|p| p.url == url) || self.wanted.last() == Some(&url);
        if repeated && node.ancestors().any(|n| tag(n) == "x-noscript") {
            return true;
        }
        self.place(url, declared, ctx)
    }

    /// `declared` je šířka uvedená v HTML.
    fn place(&mut self, url: Url, declared: Option<u32>, ctx: Ctx) -> bool {
        let Some(images) = self.images else { return false };
        match (images.lookup)(&url) {
            Known::Unknown => self.wanted.push(url),
            Known::Missing => {}
            Known::Ready(w, h) => {
                let (cols, rows) = images.fit((w, h), declared, self.out.avail());
                self.out.picture(url, cols, rows, ctx.item);
                return true;
            }
        }
        false
    }

    fn media_source(&self, node: NodeRef<'a, Node>) -> Option<&'a str> {
        // Vnitřní ukázky smí nabídnout jen vnitřní stránka.
        let internal = self.page.url.scheme() == "about";
        attr(node, if tag(node) == "object" { "data" } else { "src" })
            .or_else(|| node.descendants().find(|n| tag(*n) == "source").and_then(|n| attr(n, "src")))
            .filter(|s| !s.is_empty() && (internal || !s.starts_with("about:")))
    }

    fn is_pdf(&self, node: NodeRef<Node>, src: &str) -> bool {
        let typed = attr(node, "type").is_some_and(|t| t.trim().eq_ignore_ascii_case("application/pdf"));
        typed || self.page.resolve(src).is_some_and(|u| has_pdf_extension(&u))
    }

    fn media(&mut self, node: NodeRef<'a, Node>, ctx: Ctx) {
        if let Some(src) = self.media_source(node) {
            // Rámy na rozdíl od ostatních poznáme spíš podle jména.
            let name = attr(node, "title").or_else(|| attr(node, "name").filter(|_| tag(node) == "frame"));
            let video = self.page.resolve(src).and_then(|u| youtube::video(&u));
            let name = name.or(video.is_some().then_some("YouTube"));
            let src = video.as_ref().map_or(src, Url::as_str);
            let title = name.map(|t| format!(": {t}")).unwrap_or_default();
            let (kind, label) = match tag(node) {
                "video" => (Some(Media::Video), t().content.video),
                "audio" => (Some(Media::Audio), t().content.audio),
                _ if video.is_some() => (Some(Media::Video), t().content.video),
                _ if self.is_pdf(node, src) => (Some(Media::Document), "PDF"),
                other => (None, other),
            };
            let label = format!("[{label}{title}]");
            self.out.flush();
            match kind.filter(|_| ctx.item.is_none()) {
                Some(kind) => {
                    let item = self.item(Item::Media { src: src.to_string(), kind });
                    self.out.text(&label, Ctx { item, style: ctx.style.fg(Color::Cyan), pre: false, ..ctx });
                }
                None => self.labelled_link(&label, Some(src), ctx),
            }
            self.out.flush();
        }
    }

    /// Popisek obrázku či videa. Uvnitř odkazu zůstává jeho součástí, jinak vede na zdroj.
    fn labelled_link(&mut self, label: &str, src: Option<&str>, ctx: Ctx) {
        let ctx = self.media_ctx(src, ctx);
        self.out.text(label, ctx);
    }

    fn media_ctx(&mut self, src: Option<&str>, ctx: Ctx) -> Ctx {
        let mut ctx = Ctx { pre: false, ..ctx };
        if ctx.item.is_none() {
            ctx.style = ctx.style.fg(Color::Cyan);
            if let Some(src) = src.filter(|s| !s.starts_with("data:") && !s.starts_with("about:")) {
                ctx.item = self.item(Item::Link(src.to_string()));
            }
        }
        ctx
    }

    fn meta_refresh(&mut self, node: NodeRef<'a, Node>, ctx: Ctx) {
        for n in node.descendants().filter(|n| tag(*n) == "meta") {
            if !attr(n, "http-equiv").is_some_and(|h| h.eq_ignore_ascii_case("refresh")) {
                continue;
            }
            let content = attr(n, "content").unwrap_or("");
            if let Some(at) = content.to_ascii_lowercase().find("url=") {
                let url = content[at + 4..].trim().trim_matches(['"', '\'']);
                self.labelled_link(&(t().content.redirect)(&url), Some(url), ctx);
                self.out.margin();
            }
        }
    }

    fn field(&mut self, node: NodeRef<'a, Node>, ctx: Ctx) {
        let dim = Ctx { style: Style::new().fg(Color::DarkGray), item: None, ..ctx };
        let Some(&idx) = self.fields.get(&node.id()) else {
            // Tlačítka ovládaná JavaScriptem a nahrávání souborů nic nedělají.
            match attr(node, "type") {
                Some("file") => self.out.literal(t().content.file_field, dim),
                _ if tag(node) == "button" => self.children(node, dim),
                _ => {}
            }
            return;
        };
        let page = self.page;
        let f = &page.fields[idx];
        if f.kind == Kind::Hidden {
            return;
        }
        let boxed = self.frames
            && !f.disabled
            && self.out.avail() >= MIN_FIELD_FRAME
            && !matches!(f.kind, Kind::Checkbox | Kind::Radio);
        let max = self.out.avail().saturating_sub(if boxed { 4 } else { 2 }).max(3);
        let text = match &f.kind {
            Kind::Checkbox => if f.checked { "[x]" } else { "[ ]" }.to_string(),
            Kind::Radio => if f.checked { "(•)" } else { "( )" }.to_string(),
            Kind::Submit if boxed => fit(&f.label, max).0,
            Kind::Submit => format!("[ {} ]", fit(&f.label, max.saturating_sub(2)).0),
            Kind::Select(options) => {
                let label = options.get(f.selected).map_or("", |o| o.1.as_str());
                let label = fit(label, max.saturating_sub(2)).0;
                if boxed { format!("{label} ▾") } else { format!("[{label} ▾]") }
            }
            _ => {
                let size = if f.kind == Kind::TextArea { 50 } else { f.size }.min(max);
                let shown = match f.kind {
                    Kind::Password => "•".repeat(f.value.chars().count()),
                    _ if f.value.is_empty() => f.label.clone(),
                    _ => f.value.replace('\n', "⏎"),
                };
                let (text, used) = fit(&clean(&shown), size);
                if boxed { text + &" ".repeat(size - used) } else { format!("[{text}{}]", "_".repeat(size - used)) }
            }
        };
        if f.disabled {
            return self.out.literal(&text, dim);
        }
        let color = if f.kind == Kind::Submit { Color::Yellow } else { Color::Cyan };
        let item = self.item(Item::Field(idx));
        let edge = Ctx { style: Style::new().fg(color), item, ..ctx };
        if !boxed {
            return self.out.literal(&text, edge);
        }
        let style = match f.kind {
            Kind::Submit => edge.style.add_modifier(Modifier::BOLD),
            Kind::Select(_) => Style::default(),
            _ if f.value.is_empty() => dim.style,
            _ => Style::default(),
        };
        // Rámeček se nesmí zalomit, proto je samostatným slovem.
        self.out.flush_word();
        self.out.boxed.extend(item);
        self.out.literal("│", edge);
        self.out.literal(&format!(" {text} "), Ctx { style, ..edge });
        self.out.literal("│", edge);
        self.out.flush_word();
    }
}

/// Začátek textu, který se vejde do dané šířky, a jeho skutečná šířka.
fn fit(s: &str, width: usize) -> (String, usize) {
    let mut out = String::new();
    let mut used = 0;
    for c in s.chars() {
        let w = c.width().unwrap_or(0);
        if used + w > width {
            break;
        }
        out.push(c);
        used += w;
    }
    (out, used)
}

/// Adresa obrázku, včetně běžných způsobů odloženého načítání.
fn image_source<'a>(node: NodeRef<'a, Node>) -> Option<&'a str> {
    let lazy = ["data-src", "data-lazy-src", "data-original"].into_iter().find_map(|name| attr(node, name));
    let first_of = |set: &'a str| set.split_whitespace().next().map(|s| s.trim_end_matches(','));
    lazy.into_iter()
        .chain(attr(node, "src"))
        .chain(attr(node, "srcset").or(attr(node, "data-srcset")).and_then(first_of))
        .find(|s| !s.trim().is_empty() && !s.starts_with("data:"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::page::tests::page;

    fn text(html: &str, width: usize) -> Vec<String> {
        render(&page(html), width, None, false, None).lines.iter().map(|l| line_text(l).trim_end().to_string()).collect()
    }

    fn framed(html: &str, width: usize) -> Vec<String> {
        let l = render(&page(html), width, None, true, None);
        assert!(l.lines.iter().all(|l| line_width(l) <= width));
        l.lines.iter().map(|l| line_text(l).trim_end().to_string()).collect()
    }

    #[test]
    fn frames_fields() {
        let html = "<form>Jméno <input name=a size=4 value=Jan> <input type=submit value=OK> <input type=checkbox name=c>";
        assert_eq!(
            framed(html, 40),
            ["      ╭──────╮ ╭────╮", "Jméno │ Jan  │ │ OK │ [ ]", "      ╰──────╯ ╰────╯"]
        );
        // Rámeček se zalomí celý a odrážka zůstane u textu.
        assert_eq!(
            framed("<ul><li>slovo slovo slovo<input name=a size=6 value=x></ul>", 26),
            ["• slovo slovo slovo", "  ╭────────╮", "  │ x      │", "  ╰────────╯"]
        );
        assert_eq!(framed("<ul><li><input name=a size=3 value=x></ul>", 30), ["  ╭─────╮", "• │ x   │", "  ╰─────╯"]);
        let l = render(&page(html), 40, None, true, None);
        assert_eq!(l.positions, [Some((0, 6)), Some((0, 15)), Some((1, 22))]);
    }

    #[test]
    fn frames_blocks() {
        let top = format!("╭{}╮", "─".repeat(24));
        let bottom = format!("╰{}╯", "─".repeat(24));
        assert_eq!(framed("<pre>a\n  b</pre>", 26), [&top, "│ a                      │", "│   b                    │", &bottom]);
        assert_eq!(
            framed("<fieldset><legend> Volba </legend>x</fieldset>", 26),
            ["╭─┐Volba┌────────────────╮", "│ x                      │", &bottom]
        );
        assert_eq!(framed("<pre></pre>x", 26), ["x"]);
        assert_eq!(framed("<pre>úzké</pre>", 20), ["úzké"]);
    }

    #[test]
    fn frames_tables() {
        let html = "<table><tr><th>A<th>B<tr><td>1<td>dva</table>";
        assert_eq!(framed(html, 40), ["╭───┬─────╮", "│ A │ B   │", "├───┼─────┤", "│ 1 │ dva │", "╰───┴─────╯"]);
        // Kód v buňce se měří bez omezení šířky a nesmí tabulku roztáhnout.
        let long = "slovo ".repeat(30);
        framed(&format!("<table><tr><th>A<th>B<tr><td>1<td><pre>{long}</pre><fieldset>{long}<hr></fieldset></table>"), 70);
    }

    #[test]
    fn frames_keep_places() {
        let sizes = Sizes { font: (10, 20), lookup: &|_| Known::Ready(100, 40) };
        let html = "<p>x</p><blockquote><fieldset><p id=k><a href=/z>z</a></p><img src=/a.png></fieldset></blockquote>";
        let l = render(&page(html), 60, Some(&sizes), true, None);
        assert_eq!(l.anchors["k"], 3);
        assert_eq!(l.positions[0], Some((3, 4)));
        assert_eq!((l.pictures[0].line, l.pictures[0].col), (5, 4));
        assert_eq!(l.items, render(&page(html), 60, None, false, None).items);
    }

    #[test]
    fn wraps_and_collapses() {
        assert_eq!(text("<p>jedna  dva\n tři <b>čty</b>ři</p><p>pět</p>", 14), ["jedna dva tři", "čtyři", "", "pět"]);
        assert_eq!(text("abcdefghijklmno", 10), ["abcdefghij", "klmno"]);
        assert_eq!(text("a<br><br>b", 10), ["a", "", "b"]);
    }

    #[test]
    fn lists_and_quotes() {
        let html = "<p>x</p><ol start=9><li>a<li>b<ul><li>c</ul></ol><blockquote><p>q</p><p>r</p></blockquote>y";
        assert_eq!(
            text(html, 40),
            ["x", "", " 9. a", "10. b", "    • c", "", "│ q", "│", "│ r", "", "y"]
        );
    }

    #[test]
    fn pre_keeps_layout() {
        assert_eq!(text("<pre>\na  b\n\n  <b>c</b></pre>", 40), ["a  b", "", "  c"]);
    }

    #[test]
    fn data_table() {
        let html = "<table><tr><th>A<th>B<tr><td rowspan=2>1<td>dva<tr><td>x</table>";
        assert_eq!(text(html, 40), ["A │ B", "──┼────", "1 │ dva", "  │ x"]);
    }

    #[test]
    fn table_fits_width_and_items_are_unique() {
        let long = "slovo ".repeat(40);
        let html = format!("<table><tr><td><a href=1>a</a><td>{long}<td><a href=2>{long}</a></table>");
        let l = render(&page(&html), 60, None, false, None);
        assert!(l.lines.iter().all(|l| line_width(l) <= 60));
        assert_eq!(l.items, [Item::Link("1".into()), Item::Link("2".into())]);
        assert!(l.positions.iter().all(Option::is_some));
    }

    #[test]
    fn hidden_and_unsafe_content() {
        assert_eq!(text("<script>x</script><p hidden>x<p style='display: none'>x<p>a\u{1b}[31m\u{202e}b", 40), ["a[31mb"]);
        assert_eq!(text("<noscript><p>bez js</p></noscript>", 40), ["bez js"]);
        assert_eq!(text("<a href='javascript:x()'>k</a>", 40), ["k"]);
    }

    #[test]
    fn noscript_in_head_keeps_page_intact() {
        let html = "<head><noscript><img src=/px width=1></noscript><title>Titulek</title><style>b{}</style></head><p>obsah</p>";
        assert_eq!(text(html, 40), ["obsah"]);
        assert_eq!(page(html).title, "Titulek");

        let html = "<head><title>T</title><noscript><meta http-equiv=refresh content='0;url=/cil'></noscript></head><p>obsah</p>";
        let mut p = page(html);
        let l = render(&p, 60, None, false, None);
        assert_eq!(line_text(&l.lines[0]), "Stránka přesměrovává na: /cil");
        assert_eq!(l.items, [Item::Link("/cil".into())]);
        // Přesměrování přímo v hlavičce se vypíše jen jednou.
        let direct = "<head><meta http-equiv=refresh content='0;url=/cil'></head><p>obsah</p>";
        assert_eq!(text(direct, 60), ["Stránka přesměrovává na: /cil", "", "obsah"]);

        p.request.js = true;
        assert!(render(&p, 60, None, false, None).items.is_empty());
    }

    #[test]
    fn links_and_anchors() {
        let l = render(&page("<p>úvod</p><h2 id=k>K</h2><p><a href=/x>dlouhý odkaz</a> <a href=/i aria-label=Ikona></a>"), 40, None, false, None);
        assert_eq!(l.anchors["k"], 2);
        assert_eq!(l.positions, [Some((4, 0)), Some((4, 13))]);
        assert_eq!(line_text(&l.lines[4]), "dlouhý odkaz [Ikona]");
    }

    #[test]
    fn pictures_reserve_space() {
        let lookup = |u: &Url| if u.path() == "/a.png" { Known::Ready(200, 60) } else { Known::Unknown };
        let sizes = Sizes { font: (10, 20), lookup: &lookup };
        let html = "<p>x</p><blockquote><a href=/z><img src=/a.png></a></blockquote>y
            <img src=/b.png alt=B><img src=/i.png width=16 alt=ikona><noscript><img src=/b.png alt=B></noscript>
            <table><tr><td>abc<td><img src=/a.png width=100></table>";
        let l = render(&page(html), 60, Some(&sizes), false, None);
        let at: Vec<_> = l.pictures.iter().map(|p| (p.line, p.col, p.cols, p.rows)).collect();
        assert_eq!(at, [(2, 2, 20, 3), (8, 5, 10, 2)]);
        assert_eq!(line_text(&l.lines[6]), "y [B][ikona]");
        assert_eq!(l.wanted, [Url::parse("https://example.com/b.png").unwrap()]);
        assert_eq!(l.items[l.pictures[0].item.unwrap()], Item::Link("/z".into()));
        // Číslování prvků nezávisí na tom, jestli jsou obrázky stažené.
        assert_eq!(l.items, render(&page(html), 60, None, false, None).items);
    }

    #[test]
    fn internal_picture_is_not_a_link() {
        let sizes = Sizes { font: (10, 20), lookup: &|_| Known::Ready(100, 40) };
        let l = render(&page("<img src='about:logo' alt=''><h1>x</h1>"), 60, Some(&sizes), false, None);
        assert!(l.items.is_empty());
        let text: Vec<_> = l.lines.iter().map(|l| line_text(l).trim_end().to_string()).collect();
        assert_eq!(text, ["", "", "", "x"]);
    }

    #[test]
    fn lazy_sources() {
        let p = page("<img src='data:image/gif;base64,x' data-src=/a><img srcset='/b 1x, /c 2x'><img src='data:x'>");
        let found: Vec<_> =
            p.html.tree.root().descendants().filter(|n| tag(*n) == "img").map(image_source).collect();
        assert_eq!(found, [Some("/a"), Some("/b"), None]);
    }

    #[test]
    fn media_are_playable() {
        let html = "<video title=V><source src=/v.mp4></video><audio src=about:ukazka.mp3></audio><iframe src=/i></iframe>
            <a href=/x><video src=/w.mp4></video></a><embed src='/d.PDF?x=1' title=D><embed src=/e type=application/pdf>
            <embed src=about:ukazka.pdf>";
        let media = |src: &str, kind| Item::Media { src: src.into(), kind };
        let l = render(&page(html), 40, None, false, None);
        let links = [Item::Link("/i".into()), Item::Link("/x".into())];
        assert_eq!(l.items[0], media("/v.mp4", Media::Video));
        assert_eq!(l.items[1..3], links);
        assert_eq!(l.items[3..], [media("/d.PDF?x=1", Media::Document), media("/e", Media::Document)]);
        assert_eq!(line_text(&l.lines[3]), "[PDF: D]");
        assert_eq!(line_text(&l.lines[0]), "[▶ video: V]");
    }

    #[test]
    fn embedded_youtube_is_playable() {
        let l = render(&page("<iframe src='//www.youtube.com/embed/jNQXAC9IVRw?rel=0'></iframe>"), 40, None, false, None);
        let src = "https://www.youtube.com/watch?v=jNQXAC9IVRw".into();
        assert_eq!(l.items, [Item::Media { src, kind: Media::Video }]);
        assert_eq!(line_text(&l.lines[0]), "[▶ video: YouTube]");
    }

    #[test]
    fn objects_offer_pdf_or_fallback() {
        let html = "<object data=/a.PDF title=A><a href=/a>stáhnout</a></object><object data=/b type=application/pdf></object>
            <object data=/c.swf><p>Náhrada, <a href=/c>odkaz</a></p></object><object data=about:ukazka.pdf>nic</object>";
        let l = render(&page(html), 40, None, false, None);
        let pdf = |src: &str| Item::Media { src: src.into(), kind: Media::Document };
        assert_eq!(l.items, [pdf("/a.PDF"), pdf("/b"), Item::Link("/c".into())]);
        assert_eq!(text(html, 40), ["[PDF: A]", "[PDF]", "", "Náhrada, odkaz", "", "nic"]);
    }

    #[test]
    fn embedded_drawings_are_pictures() {
        let html = "<p>a</p><svg width=100 height=40><title>Graf</title><text>x</text></svg><svg width=20 height=20><title>Ikona</title></svg>
            <a href=/x><svg width=100 height=40></svg></a>";
        let page = page(html);
        let draw = |known| {
            let lookup = move |_: &Url| known;
            render(&page, 40, Some(&Sizes { font: (10, 20), lookup: &lookup }), false, None)
        };
        assert_eq!(text(html, 40), ["a", "", "[Graf]"]);
        let waiting = draw(Known::Unknown);
        assert_eq!((waiting.wanted.len(), waiting.pictures.len()), (2, 0));
        assert!(waiting.wanted.iter().all(|u| u.scheme() == "svg"));
        let ready = draw(Known::Ready(100, 40));
        assert_eq!((ready.pictures.len(), ready.pictures[0].item, ready.pictures[1].item), (2, None, Some(0)));
        assert_eq!(waiting.items, ready.items);
    }

    #[test]
    fn frames_are_links() {
        let html = "<html><head><title>T</title></head><frameset cols='1,2'><frame src=/menu name=menu><frameset>
            <frame src=/obsah title=Obsah><frame></frameset><noframes><p>Neumí <b>rámy</b></p></noframes></frameset></html>";
        assert_eq!(text(html, 40), ["[frame: menu]", "[frame: Obsah]"]);
        let items = render(&page(html), 40, None, false, None).items;
        assert_eq!(items, [Item::Link("/menu".into()), Item::Link("/obsah".into())]);
        assert_eq!(text("<p>a</p><noembed><b>x</b></noembed>", 40), ["a"]);
    }

    #[test]
    fn headings_have_own_colors() {
        assert_eq!(heading_color("h2", true), Color::Rgb(0xfa, 0xb3, 0x87));
        assert_eq!(heading_color("h6", false), Color::Indexed(147));
        let html: String = (1..=6).map(|n| format!("<h{n}>x</h{n}>")).collect();
        let l = render(&page(&html), 40, None, true, None);
        let colors: Vec<_> = l.lines.iter().flatten().filter(|s| s.text == "x").filter_map(|s| s.style.fg).collect();
        assert_eq!(colors[0], Color::Magenta);
        assert_eq!(colors.iter().collect::<HashSet<_>>().len(), 6);
    }

    /// Úroveň, text a řádek nadpisů v osnově.
    fn headings(html: &str, width: usize, images: Option<&Sizes>) -> Vec<(u8, String, usize)> {
        let l = render(&page(html), width, images, true, None);
        l.headings.into_iter().map(|h| (h.level, h.text, h.line)).collect()
    }

    #[test]
    fn collects_headings() {
        let entry = |level, text: &str, line| (level, text.to_string(), line);
        let html = "<h1>Úvod</h1><p>text</p><h3>Dlouhý  nadpis <i>přes</i> řádky</h3><h2> </h2><h2 hidden>skrytý</h2><h2>C#</h2>";
        assert_eq!(headings(html, 80, None), [entry(1, "Úvod", 0), entry(3, "Dlouhý nadpis přes řádky", 4), entry(2, "C#", 6)]);
        assert_eq!(headings(html, 15, None), [entry(1, "Úvod", 0), entry(3, "Dlouhý nadpis přes řádky", 4), entry(2, "C#", 7)]);
        assert_eq!(headings("<h2>nejneobhospodařovávatelnějšímu\u{30a}</h2>", 12, None)[0].1, "nejneobhospodařovávatelnějšímu\u{30a}");
        // Odrážky, citace, rámečky a buňky.
        let nested = "<ul><li><h3>a b</h3></ul><blockquote><h3>c</h3></blockquote><fieldset><legend>x</legend><h4>d</h4></fieldset>
            <table><tr><th>A<th>B<tr><td>1<td><h5>e</h5></table>";
        assert_eq!(
            headings(nested, 60, None),
            [entry(3, "a b", 0), entry(3, "c", 2), entry(4, "d", 5), entry(5, "e", 11)]
        );
    }

    #[test]
    fn headings_leave_out_links_to_themselves() {
        let long = "<h2>Nadpis<a href=#k aria-label='Přímý odkaz na nadpis'></a></h2>";
        for html in ["<h2>Nadpis<a href='#k'>¶</a></h2>", "<h2><a href='/x#k'>#</a> Nadpis</h2>", "<h2><a href='#k'>Nadpis</a></h2>", long] {
            for width in [16, 60] {
                assert_eq!(headings(html, width, None), [(2, "Nadpis".to_string(), 0)], "{html}");
            }
        }
    }

    #[test]
    fn headings_name_pictures() {
        let sizes = Sizes { font: (10, 20), lookup: &|_| Known::Ready(100, 40) };
        let html = "<p>x</p><h1><a href=/><img src=/logo.png alt=' Logo '></a></h1><h2><img src=/a.png></h2>";
        // V osnově je totéž, ať už je obrázek stažený, nebo ne.
        for images in [None, Some(&sizes)] {
            assert_eq!(headings(html, 60, images), [(1, "[Logo]".to_string(), 2)]);
        }
    }

    #[test]
    fn style_page_shows_everything() {
        for choice in [1, 2] {
            crate::texts::choose(choice);
            let page = page(&crate::pages::static_page("style").unwrap());
            // Značky, se kterými `walk` zachází zvlášť. Nová sem i na ukázkovou stránku patří také.
            let tags = "a address audio b blockquote br button caption cite code dd del details dfn dl dt em embed fieldset
                figcaption figure form h1 h2 h3 h4 h5 h6 hr i iframe img input ins kbd legend li mark menu object ol p pre s samp select
                strike strong summary table tbody td textarea tfoot th thead tr tt u ul var video x-noscript";
            for name in tags.split_whitespace() {
                assert!(page.html.tree.root().descendants().any(|n| tag(n) == name), "chybí <{name}>");
            }
            let sizes = Sizes { font: (10, 20), lookup: &|_| Known::Ready(100, 40) };
            for width in [10, 24, 40, 80, 120] {
                let l = render(&page, width, Some(&sizes), true, None);
                assert!(l.positions.iter().all(Option::is_some));
                assert!(l.lines.iter().all(|l| line_width(l) <= width && !line_text(l).contains("CHYBA") && !line_text(l).contains("MISTAKE")), "{width}");
                // Každý vnitřní odkaz má kam vést.
                let targets = l.items.iter().filter_map(|i| if let Item::Link(h) = i { h.strip_prefix('#') } else { None });
                assert!(targets.into_iter().all(|t| l.anchors.contains_key(t)));
            }
        }
    }

    #[test]
    fn deep_nesting_does_not_overflow() {
        let html = format!("{}konec", "<div><i>".repeat(2_000));
        assert_eq!(text(&html, 40), ["konec"]);
    }
}
