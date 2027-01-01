//! Režim čtení: najde na stránce článek a určí, co z ní vynechat.
//!
//! Vychází z postupu, který používá Readability ve Firefoxu: odstavce přidělují body svým předkům
//! a vyhraje prvek s nejvíc body a nejmenším podílem odkazů.

use std::collections::{HashMap, HashSet};

use ego_tree::{NodeId, NodeRef};
use scraper::Node;

use crate::feed;
use crate::page::{Page, attr, clean, is_hidden, tag, text_of};

/// Kratší text za článek nepovažujeme.
const MIN_ARTICLE: usize = 250;
const MIN_PARAGRAPH: usize = 25;
/// Text přímo v `<div>` musí být delší, jinak jde spíš o popisek.
const MIN_LOOSE_TEXT: usize = 80;

/// Slova v `class` a `id`, která značí okolí článku.
const CLUTTER: &[&str] = &[
    "ad", "ads", "advert", "advertisement", "banner", "breadcrumb", "breadcrumbs", "comment", "comments", "consent",
    "cookie", "cookies", "disqus", "editsection", "footer", "menu", "modal", "nav", "navbar", "navbox", "navigation",
    "newsletter", "noprint", "outbrain", "pager", "pagination", "popup", "promo", "recommended", "related", "share",
    "sharing", "sidebar", "signup", "social", "sponsor", "sponsored", "subscribe", "taboola", "toc", "toolbar",
    "diskuse", "diskuze", "komentare", "reklama", "sdileni", "souvisejici",
];
const CONTENT: &[&str] = &["article", "blog", "body", "clanek", "content", "entry", "main", "post", "story", "text"];

/// Slova v `class`, která značí úvodní odstavec.
const LEAD: &[&str] = &["dek", "lead", "lede", "perex", "standfirst"];

pub struct Article {
    pub root: NodeId,
    /// Prvky uvnitř článku, které se nemají vypsat.
    pub skip: HashSet<NodeId>,
    /// Nadpis, pokud leží mimo článek.
    pub heading: Option<String>,
    /// Úvodní odstavec, pokud leží mimo článek.
    pub lead: Option<NodeId>,
}

#[derive(Clone, Copy, Default)]
struct Stats {
    text: usize,
    link_text: usize,
    links: usize,
    /// Délka textu v odstavcích.
    prose: usize,
    has_h1: bool,
}

impl Stats {
    fn link_density(&self) -> f32 {
        self.link_text as f32 / self.text.max(1) as f32
    }
}

type NodeStats = HashMap<NodeId, Stats>;

pub fn extract(page: &Page) -> Option<Article> {
    // Kanál je seznam článků, žádný z nich nemá zakrýt ostatní.
    if feed::is_feed(page) {
        return None;
    }
    let body = page.html.tree.root().descendants().find(|n| tag(*n) == "body")?;
    let mut nodes: Vec<NodeRef<Node>> = Vec::new();
    // Skryté bloky se nevypisují, takže nesmí soutěžit o to, co je článek. Prvky jsou v pořadí dokumentu.
    let mut concealed = HashSet::new();
    for node in body.descendants() {
        if is_hidden(node) || node.parent().is_some_and(|p| concealed.contains(&p.id())) {
            concealed.insert(node.id());
        } else {
            nodes.push(node);
        }
    }
    if nodes.is_empty() {
        return None;
    }

    let all = measure(&nodes, &HashSet::new());
    let mut skip = clutter(&nodes, &all, all[&body.id()].prose);
    let stats = measure(&nodes, &skip);

    let scores = score(&nodes, &skip);
    let rank = |n: &NodeRef<Node>| scores.get(&n.id()).map_or(0.0, |s| s * (1.0 - stats[&n.id()].link_density()));
    let best = nodes.iter().copied().max_by(|a, b| rank(a).total_cmp(&rank(b))).filter(|n| rank(n) > 0.0)?;

    let is_article = |n: &NodeRef<Node>| tag(*n) == "article" || attr(*n, "role") == Some("article");
    let path = || std::iter::once(best).chain(best.ancestors()).take_while(|n| stats.contains_key(&n.id()));
    let root = path().find(is_article).unwrap_or_else(|| {
        // Článek bývá rozdělený do sousedních bloků. Hledá se proto nejmenší, který drží většinu textu.
        let total = stats[&body.id()].prose;
        let root = path().find(|n| stats[&n.id()].prose * 10 >= total * 7).unwrap_or(best);
        let inside: HashSet<NodeId> = path().map(|n| n.id()).collect();
        for child in root.children().filter(|c| !inside.contains(&c.id()) && stats.contains_key(&c.id())) {
            let s = stats[&child.id()];
            let wrapper = matches!(tag(child), "div" | "section" | "header" | "span" | "a");
            let kept = |n: NodeRef<Node>| rich(tag(n)) || page.drawings.contains_key(&n.id());
            if wrapper && s.prose == 0 && !s.has_h1 && !child.descendants().any(kept) {
                skip.insert(child.id());
            }
        }
        root
    });
    if stats[&root.id()].prose < MIN_ARTICLE {
        return None;
    }

    let gone = |id: NodeId| skip.contains(&id) || concealed.contains(&id);
    let hidden = |n: NodeRef<Node>| gone(n.id()) || n.ancestors().any(|a| gone(a.id()));
    let title: Vec<String> = title_parts(&page.title).iter().map(|p| p.to_lowercase()).collect();
    let is_heading = |n: NodeRef<Node>| {
        let text = text_of(n).to_lowercase();
        !text.is_empty() && (tag(n) == "h1" || tag(n) == "h2" && title.contains(&clean(&text)))
    };
    let has_heading = root.descendants().any(|n| matches!(tag(n), "h1" | "h2") && is_heading(n) && !hidden(n));
    let heading = if has_heading { None } else { heading(page, &nodes) };
    // Nejbližší předchozí; z vnořených obalů ten nejvnitřnější, aby nepřibral okolí.
    let before = nodes.iter().take_while(|n| n.id() != root.id());
    let lead = before.copied().filter(|n| {
        let s = stats[&n.id()];
        let named = attr(*n, "class").is_some_and(|c| words(c).iter().any(|w| LEAD.contains(&w.as_str())));
        named && s.prose > 0 && !s.has_h1 && s.link_density() < 0.25 && !hidden(*n) && root.ancestors().all(|a| a.id() != n.id())
    });
    let lead = lead.last().map(|n| n.id());
    Some(Article { root: root.id(), skip, heading, lead })
}

/// Prvky, kvůli kterým má smysl nechat i blok bez odstavců.
fn rich(tag: &str) -> bool {
    matches!(tag, "h2" | "h3" | "h4" | "h5" | "h6" | "pre" | "table" | "img" | "ul" | "ol" | "dl" | "blockquote")
}

/// Sečte text v celém podstromu každého prvku. Uzly musí být v pořadí dokumentu.
fn measure(nodes: &[NodeRef<Node>], skip: &HashSet<NodeId>) -> NodeStats {
    let mut stats: NodeStats = nodes.iter().map(|n| (n.id(), Stats::default())).collect();
    // Odzadu je každý prvek hotový dřív než jeho rodič.
    for node in nodes.iter().rev() {
        if skip.contains(&node.id()) || matches!(tag(*node), "script" | "style" | "template" | "x-noscript" | "svg") {
            stats.insert(node.id(), Stats::default());
            continue;
        }
        let mut s = stats[&node.id()];
        if let Some(text) = node.value().as_text() {
            s.text = length(text);
        }
        match tag(*node) {
            "a" => {
                s.link_text = s.text;
                s.links = 1;
            }
            "h1" => s.has_h1 = s.text > 0,
            _ => {}
        }
        // Odstavec se započítá jednou, i když jsou v něm další.
        s.prose = s.prose.max(paragraph(*node, s.text));
        stats.insert(node.id(), s);
        if let Some(parent) = node.parent().and_then(|p| stats.get_mut(&p.id())) {
            parent.text += s.text;
            parent.link_text += s.link_text;
            parent.links += s.links;
            parent.prose += s.prose;
            parent.has_h1 |= s.has_h1;
        }
    }
    stats
}

fn length(text: &str) -> usize {
    text.split_whitespace().map(|w| w.chars().count() + 1).sum()
}

/// Délka odstavce, nebo 0, když prvek odstavcem není.
fn paragraph(node: NodeRef<Node>, text: usize) -> usize {
    match tag(node) {
        "p" | "pre" if text >= MIN_PARAGRAPH => text,
        "div" | "section" | "article" | "main" | "td" | "font" | "center" => {
            let own: usize = node.children().filter_map(|c| c.value().as_text().map(|t| length(t))).sum();
            if own >= MIN_LOOSE_TEXT { own } else { 0 }
        }
        _ => 0,
    }
}

fn clutter(nodes: &[NodeRef<Node>], stats: &NodeStats, total: usize) -> HashSet<NodeId> {
    let mut skip = HashSet::new();
    for &node in nodes {
        let name = tag(node);
        if matches!(name, "" | "html" | "body" | "main" | "article") {
            continue;
        }
        let s = stats[&node.id()];
        let control = matches!(name, "button" | "input" | "select" | "textarea" | "dialog");
        // Obal většiny textu může mít v názvu cokoliv, třeba „has-sidebar“, a pořád jde o obsah.
        let wraps_content = s.has_h1 || s.prose * 5 > total * 2 && s.prose > 0;
        let boring = matches!(name, "nav" | "aside" | "footer" | "form" | "menu")
            || matches!(attr(node, "role"), Some("navigation" | "complementary" | "contentinfo" | "search" | "dialog" | "menu"))
            || weight(node) < 0
            || link_list(node, s);
        if control || boring && !wraps_content {
            skip.insert(node.id());
        }
    }
    skip
}

/// Rozcestník z odkazů. Seznam pod nadpisem nebo odstavcem ale k článku patří.
fn link_list(node: NodeRef<Node>, s: Stats) -> bool {
    let introduced = || {
        let before = node.prev_siblings().find(|n| n.value().is_element());
        before.is_some_and(|n| matches!(tag(n), "p" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6") || heading_wrapper(n))
    };
    match tag(node) {
        "div" | "section" => s.links >= 3 && s.link_density() > 0.6 && s.prose == 0 && !introduced(),
        "ul" | "ol" => s.links >= 4 && s.link_density() > 0.8 && !introduced(),
        _ => false,
    }
}

/// Wikipedie a další weby balí nadpis do `<div>`.
fn heading_wrapper(node: NodeRef<Node>) -> bool {
    tag(node) == "div" && node.children().any(|c| matches!(tag(c), "h2" | "h3" | "h4" | "h5" | "h6"))
}

/// Odhad podle `class` a `id`: záporný u okolí článku, kladný u obsahu.
fn weight(node: NodeRef<Node>) -> i32 {
    let mut found = 0;
    for name in [attr(node, "class"), attr(node, "id")].into_iter().flatten() {
        for word in words(name) {
            if CLUTTER.contains(&word.as_str()) {
                return -1;
            }
            found |= CONTENT.contains(&word.as_str()) as i32;
        }
    }
    found
}

/// Rozdělí `shareButtons_x post-body` na jednotlivá slova.
fn words(name: &str) -> Vec<String> {
    let mut words = vec![String::new()];
    let mut lower = false;
    for c in name.chars() {
        if !c.is_alphanumeric() || c.is_uppercase() && lower {
            words.push(String::new());
        }
        if c.is_alphanumeric() {
            words.last_mut().expect("není prázdné").extend(c.to_lowercase());
        }
        lower = c.is_lowercase();
    }
    words.retain(|w| !w.is_empty());
    words
}

fn score(nodes: &[NodeRef<Node>], skip: &HashSet<NodeId>) -> HashMap<NodeId, f32> {
    let mut scores: HashMap<NodeId, f32> = HashMap::new();
    let mut hidden = HashSet::new();
    for &node in nodes {
        if skip.contains(&node.id()) || node.parent().is_some_and(|p| hidden.contains(&p.id())) {
            hidden.insert(node.id());
            continue;
        }
        if !matches!(tag(node), "p" | "pre" | "div" | "section" | "article" | "main" | "td" | "font" | "center") {
            continue;
        }
        let text = text_of(node);
        let size = paragraph(node, length(&text));
        if size == 0 {
            continue;
        }
        let commas = text.matches(',').count().min(size / 20);
        let points = 1.0 + commas as f32 + (size as f32 / 100.0).min(3.0);
        // Volný text boduje přímo pro svůj prvek, odstavec až pro rodiče.
        let own = !matches!(tag(node), "p" | "pre");
        let receivers = own.then_some(node).into_iter().chain(node.ancestors());
        for (level, n) in receivers.take(5).take_while(|n| !matches!(tag(*n), "" | "html")).enumerate() {
            let share = match level {
                0 => 1.0,
                1 => 0.5,
                _ => 1.0 / (level as f32 * 3.0),
            };
            *scores.entry(n.id()).or_insert_with(|| base(n)) += points * share;
        }
    }
    scores
}

fn base(node: NodeRef<Node>) -> f32 {
    let by_tag = match tag(node) {
        "article" | "main" => 10.0,
        "div" | "section" => 5.0,
        "td" | "blockquote" | "pre" => 3.0,
        "ul" | "ol" | "li" | "dl" | "dd" | "form" => -3.0,
        _ => 0.0,
    };
    by_tag + weight(node) as f32 * 25.0
}

/// Nadpis stránky: `<h1>`, který odpovídá titulku, jediný `<h1>`, nebo nejdelší část titulku.
fn heading(page: &Page, nodes: &[NodeRef<Node>]) -> Option<String> {
    let found: Vec<String> =
        nodes.iter().filter(|n| tag(**n) == "h1").map(|n| clean(&text_of(*n))).filter(|t| !t.is_empty()).collect();
    if let Some(h) = found.iter().find(|h| page.title.contains(h.as_str())) {
        return Some(h.clone());
    }
    if let [only] = found.as_slice() {
        return Some(only.clone());
    }
    let longest = title_parts(&page.title).into_iter().max_by_key(|p| p.chars().count());
    longest.filter(|p| !p.is_empty()).map(str::to_string)
}

/// Titulek bývá složený z názvu článku, rubriky a webu.
fn title_parts(title: &str) -> Vec<&str> {
    let mut parts = vec![title];
    for separator in [" | ", " – ", " — ", " - ", " :: ", " » "] {
        parts = parts.into_iter().flat_map(|p| p.split(separator)).collect();
    }
    parts.into_iter().map(str::trim).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::page::tests::page;
    use crate::render::{line_text, render};

    const TEXT: &str = "Tohle je odstavec článku, který je dost dlouhý, aby se počítal, a má i pár čárek navíc.";

    fn read(html: &str) -> Option<String> {
        let page = page(html);
        let article = extract(&page)?;
        let lines = render(&page, 200, None, false, Some(&article)).lines;
        Some(lines.iter().map(|l| line_text(l).trim_end().to_string()).collect::<Vec<_>>().join("\n"))
    }

    #[test]
    fn keeps_article_and_drops_surroundings() {
        let html = format!(
            "<title>Nadpis – Web</title><body class='has-sidebar'><header><nav><a href=/>Domů</a></nav></header>
            <div id=page><h1>Nadpis</h1><div class=post-body><p>{TEXT}</p><h2>Dál</h2><p>{TEXT}</p>
            <div class=shareButtons>Sdílet</div><p>{TEXT}</p><p>Odkazy:</p><ul><li><a href=1>a</a><li><a href=2>b</a>
            <li><a href=3>c</a><li><a href=4>d</a></ul><p>{TEXT}</p><form>E-mail <input name=e></form></div>
            <div class=links><a href=1>Jiný článek</a> <a href=2>Další článek</a> <a href=3>Třetí</a></div></div>
            <aside><p>{TEXT}</p></aside><div id=comments><p>{TEXT}</p></div><footer>Patička</footer>"
        );
        let expected = format!("Nadpis\n\n{TEXT}\n\nDál\n\n{TEXT}\n\n{TEXT}\n\nOdkazy:\n\n• a\n• b\n• c\n• d\n\n{TEXT}");
        assert_eq!(read(&html).unwrap(), expected);
    }

    #[test]
    fn joins_split_article() {
        let block = format!("<div><p>{TEXT}</p><p>{TEXT}</p></div>");
        let html = format!("<title>Dlouhý název | Web</title><div id=x>{block}<div>Reklama</div>{block}</div>");
        let expected = format!("Dlouhý název\n\n{}", [TEXT; 4].join("\n\n"));
        assert_eq!(read(&html).unwrap(), expected);
        // Sekce s vlastními obaly, žádná z nich sama většinu textu nedrží.
        let sections = format!("<section><h2>Část</h2><div><p>{TEXT}</p></div></section>").repeat(4);
        let html = format!("<main><header><h1>Celek</h1></header>{sections}</main>");
        assert_eq!(read(&html).unwrap().matches(TEXT).count(), 4);
        // Prvek <article> určuje rozsah i s vlastním nadpisem.
        let html = format!("<article><header><h1>Můj</h1></header><section>{block}</section><section><p>{TEXT}</p></section></article>");
        assert_eq!(read(&html).unwrap(), format!("Můj\n\n{}", [TEXT; 3].join("\n\n")));
    }

    #[test]
    fn finds_heading_and_lead_outside() {
        let body = format!("<p>{TEXT}</p>").repeat(4);
        let html = format!("<title>Nadpis – Web</title><div class=top-perex><h1>Nadpis</h1><i>Autor</i>
            <div class=article__perex>{TEXT} Úvod.</div></div><div class=content>{body}</div>");
        assert_eq!(read(&html).unwrap(), format!("Nadpis\n\n{TEXT} Úvod.\n\n{}", [TEXT; 4].join("\n\n")));
        // Kapitola s <h2> z titulku nepotřebuje navíc název webu.
        let html = format!("<title>Kapitola - Kniha</title><h1>Kniha</h1><main><h2>Kapitola</h2>{body}</main>");
        assert!(read(&html).unwrap().starts_with("Kapitola\n"));
        // Mezinadpis, který je jen kouskem titulku, nadpis nenahradí.
        let html = format!("<title>Nová kapitola a dál - Web</title><h1>Nová kapitola a dál</h1><main><h2>Kapitola</h2>{body}</main>");
        assert!(read(&html).unwrap().starts_with("Nová kapitola a dál\n\nKapitola\n"));
    }

    #[test]
    fn reads_old_markup() {
        let html = format!("<table><tr><td><a href=/>Menu</a><td><font>{}</font></table>", format!("{TEXT}<br><br>").repeat(5));
        assert_eq!(read(&html).unwrap().matches(TEXT).count(), 5);
    }

    #[test]
    fn ignores_hidden_blocks() {
        let hidden = format!("<p>SKRYTÉ {TEXT}</p>").repeat(9);
        let html = format!("<title>A</title><div hidden><h1>SKRYTÉ</h1>{hidden}</div><div style='display: none'>{hidden}</div>
            <div class=text>{}</div>", format!("<p>{TEXT}</p>").repeat(4));
        assert_eq!(read(&html).unwrap(), format!("A\n\n{}", [TEXT; 4].join("\n\n")));
        assert!(read(&format!("<body hidden>{hidden}")).is_none());
    }

    #[test]
    fn refuses_pages_without_article() {
        assert!(read("<h1>Hledání</h1><form><input name=q></form>").is_none());
        assert!(read(&format!("<p>{TEXT}</p>")).is_none());
        assert!(read("").is_none());
        let links = "<li><a href=1>Dlouhý titulek nějaké zprávy, který vede jinam</a>".repeat(30);
        assert!(read(&format!("<ul>{links}</ul>")).is_none());
    }

    #[test]
    fn splits_class_names() {
        assert_eq!(words("shareButtons_x Post-body2"), ["share", "buttons", "x", "post", "body2"]);
        assert_eq!(words("SVG"), ["svg"]);
    }

    #[test]
    fn deep_nesting_does_not_overflow() {
        let html = format!("{}{}", "<div>".repeat(2_000), format!("<p>{TEXT}</p>").repeat(4));
        assert!(read(&html).is_some());
    }
}
