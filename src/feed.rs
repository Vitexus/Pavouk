//! Kanály RSS a Atom: převod na stránku se seznamem článků a odkazy na kanály v hlavičkách stránek.

use ego_tree::iter::Edge;
use roxmltree::{Document, Error, Node};
use scraper::Html;
use url::Url;

use crate::history;
use crate::images::too_small;
use crate::net::mime_of;
use crate::page::{Page, attr, clean, tag};
use crate::pages::{escape, file_name};
use crate::texts::t;
use crate::youtube;

/// Nejvyšší délka úryvku ve znacích.
const MAX_EXCERPT: usize = 300;
/// Článek bez názvu se jmenuje podle začátku textu.
const MAX_TITLE: usize = 80;
/// Šířka náhledu v bodech.
const PREVIEW: u32 = 240;

/// Ikona RSS před názvem kanálu. Mají ji jen písma Nerd Fonts, v Unicode žádná není.
pub const ICON: &str = "\u{f09e} ";

/// Značka na `<body>`, podle které se pozná stránka vzniklá z kanálu.
/// Web si ji může přidat taky, získá tím ale jen ikonu v záhlaví a přijde o režim čtení.
const MARK: &str = "x-pavouk-feed";

// Jmenné prostory rozšíření. Některé weby je píšou bez koncového lomítka.
const CONTENT: &str = "http://purl.org/rss/1.0/modules/content";
const DUBLIN_CORE: &str = "http://purl.org/dc/elements/1.1";
const ITUNES: &str = "http://www.itunes.com/dtds/podcast-1.0.dtd";
const MEDIA: &str = "http://search.yahoo.com/mrss";

/// Kanál, na který stránka odkazuje ve své hlavičce.
#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    pub title: String,
    pub url: Url,
}

/// Vznikla stránka z kanálu?
pub fn is_feed(page: &Page) -> bool {
    let body = page.html.tree.root().descendants().find(|n| tag(*n) == "body");
    body.is_some_and(|n| attr(n, MARK).is_some())
}

pub fn links(page: &Page) -> Vec<Link> {
    let mut links: Vec<Link> = Vec::new();
    for node in page.html.tree.root().descendants().filter(|n| tag(*n) == "link") {
        let alternate = attr(node, "rel").is_some_and(|rel| rel.split_whitespace().any(|r| r.eq_ignore_ascii_case("alternate")));
        let mime = mime_of(attr(node, "type").unwrap_or(""));
        if !alternate || !matches!(mime.as_str(), "application/rss+xml" | "application/atom+xml" | "application/rdf+xml") {
            continue;
        }
        let Some(url) = attr(node, "href").filter(|href| !href.trim().is_empty()).and_then(|href| page.resolve(href)) else { continue };
        if links.iter().all(|l| l.url != url) {
            links.push(Link { title: clean(attr(node, "title").unwrap_or("").trim()), url });
        }
    }
    links
}

/// Stránka se seznamem článků. `None`, když `text` kanál není nebo ho nejde přečíst.
///
/// Rozhoduje obsah, protože servery kanály posílají jako cokoli od `text/html` po `application/xml`.
pub fn page(text: &str, url: &Url) -> Option<String> {
    let (name, _) = root(text)?;
    if !matches!(name.rsplit(':').next()?, "rss" | "RDF" | "feed") {
        return None;
    }
    if let Ok(document) = Document::parse(text) {
        return list(&document, url);
    }
    let mut text = repair(text);
    // Každý pokus doplní jeden chybějící jmenný prostor.
    for _ in 0..10 {
        let error = match Document::parse(&text) {
            Ok(document) => return list(&document, url),
            Err(e) => e,
        };
        let Error::UnknownNamespace(prefix, _) = error else { return None };
        let namespace = match prefix.as_str() {
            "content" => CONTENT,
            "dc" => DUBLIN_CORE,
            "itunes" => ITUNES,
            "media" => MEDIA,
            _ => "urn:unknown",
        };
        let (_, end) = root(&text)?;
        text.insert_str(end, &format!(" xmlns:{prefix}=\"{namespace}\""));
    }
    None
}

/// Jméno kořenového prvku i s předponou a místo, kde v textu končí.
fn root(text: &str) -> Option<(&str, usize)> {
    let mut rest = text.trim_start();
    loop {
        let end = match rest {
            r if r.starts_with("<?") => "?>",
            r if r.starts_with("<!--") => "-->",
            r if r.starts_with("<!") => ">",
            _ => break,
        };
        rest = rest[rest.find(end)? + end.len()..].trim_start();
    }
    let name = rest.strip_prefix('<')?;
    let name = &name[..name.find(|c: char| c.is_whitespace() || matches!(c, '>' | '/'))?];
    Some((name, text.len() - rest.len() + 1 + name.len()))
}

/// Opraví, na co XML není stavěné, ale v kanálech se to objevuje: samotné `&`, značky jako `&nbsp;` a řídicí znaky.
/// Vynechá i `<!DOCTYPE>`, protože definice v něm by mohly malý soubor rozbalit na obrovský.
fn repair(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 64);
    let mut rest = text;
    while let Some(at) = rest.find(['&', '<']) {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let after = |end: &str| rest.find(end).map_or(rest.len(), |at| at + end.len());
        let kept = if rest.starts_with("<![CDATA[") {
            after("]]>")
        } else if rest.starts_with("<!DOCTYPE") {
            rest = &rest[after(">")..];
            continue;
        } else {
            1
        };
        out.push_str(if rest.starts_with('&') && !is_reference(&rest[1..]) { "&amp;" } else { &rest[..kept] });
        rest = &rest[kept..];
    }
    out.push_str(rest);
    out.retain(allowed);
    out
}

/// Začíná text odkazem na znak, kterému XML rozumí i bez definic?
fn is_reference(text: &str) -> bool {
    let Some((name, _)) = text.split_once(';') else { return false };
    let code = match name.strip_prefix('#') {
        None => return matches!(name, "amp" | "lt" | "gt" | "quot" | "apos"),
        Some(number) => match number.strip_prefix('x') {
            Some(hex) => u32::from_str_radix(hex, 16),
            None => number.parse(),
        },
    };
    code.ok().and_then(char::from_u32).is_some_and(allowed)
}

/// Smí být znak v dokumentu XML?
fn allowed(c: char) -> bool {
    !matches!(c, '\0'..='\u{8}' | '\u{b}' | '\u{c}' | '\u{e}'..='\u{1f}' | '\u{fffe}' | '\u{ffff}')
}

fn list(document: &Document, url: &Url) -> Option<String> {
    let root = document.root_element();
    let atom = root.tag_name().name() == "feed";
    let channel = if atom { root } else { root.children().find(|n| n.tag_name().name() == "channel")? };
    let feed = Feed { atom, namespace: channel.tag_name().namespace(), url };
    if atom && !feed.namespace.is_some_and(|n| n.to_ascii_lowercase().contains("atom")) {
        return None;
    }

    let title = feed.text(channel, "title").map(|n| feed.title(n)).filter(|t| !t.is_empty());
    let title = title.or_else(|| Some(file_name(url)).filter(|n| !n.is_empty())).unwrap_or_else(|| url.host_str().unwrap_or("").into());
    let mut html = format!("<title>{title}</title><body {MARK}><h1>{title}</h1>", title = escape(&title));
    let about = feed.text(channel, if atom { "subtitle" } else { "description" }).map(|n| Content::of(&feed.html(n)).text);
    if let Some(about) = about.filter(|about| !about.is_empty() && *about != title) {
        html += &format!("<p>{}</p>", escape(&shorten(&about, MAX_EXCERPT)));
    }
    if let Some(web) = feed.link(channel) {
        let host = web.host_str().map_or(web.as_str(), |h| h.strip_prefix("www.").unwrap_or(h));
        html += &format!("<p><a href=\"{}\">{}</a></p>", escape(web.as_str()), escape(host));
    }

    let logo = feed.extension(channel, ITUNES, "image").and_then(|n| n.attribute("href"));
    // V RSS 1.0 jsou články až za kanálem.
    let holders = if atom { vec![root] } else { vec![channel, root] };
    let name = if atom { "entry" } else { "item" };
    let mut items = holders.iter().flat_map(|h| h.children()).filter(|n| feed.is(*n, name)).peekable();
    if items.peek().is_none() {
        html += &format!("<p>{}</p>", t().feeds.empty);
    }
    for item in items {
        html += &feed.article(item, &title, logo);
    }
    Some(html)
}

/// Čtený kanál. RSS i Atom mají pro totéž různá jména.
struct Feed<'a> {
    atom: bool,
    /// Jmenný prostor vlastních prvků kanálu, podle verze žádný nebo různý.
    namespace: Option<&'a str>,
    url: &'a Url,
}

impl<'a> Feed<'a> {
    fn is(&self, node: Node, name: &str) -> bool {
        node.is_element() && node.tag_name().name() == name && node.tag_name().namespace() == self.namespace
    }

    /// Neprázdný prvek kanálu.
    fn text<'d>(&self, parent: Node<'d, 'd>, name: &str) -> Option<Node<'d, 'd>> {
        parent.children().find(|n| self.is(*n, name) && !raw(*n).trim().is_empty())
    }

    fn extension<'d>(&self, parent: Node<'d, 'd>, namespace: &str, name: &str) -> Option<Node<'d, 'd>> {
        parent.children().find(|n| is_extension(*n, namespace, name))
    }

    /// Obsah prvku jako HTML. RSS typ neuvádí a prostý text v něm skoro vždy projde i jako HTML.
    fn html(&self, node: Node) -> String {
        let plain = self.atom || is_in(node, MEDIA);
        match node.attribute("type").unwrap_or(if plain { "text" } else { "html" }) {
            "html" | "text/html" => raw(node),
            // Zdrojový text i se značkami.
            "xhtml" => node.document().input_text()[node.range()].to_string(),
            _ if plain => escape(&raw(node)),
            _ => raw(node),
        }
    }

    /// Název jako prostý text. Ostré závorky v něm často nejsou značky, třeba `Vec<T>`.
    fn title(&self, node: Node) -> String {
        let html = self.html(node);
        let known = |name: &str| {
            let inline = matches!(name, "a" | "abbr" | "b" | "br" | "cite" | "code" | "del" | "em" | "i" | "img" | "mark" | "q" | "s" | "small");
            inline || matches!(name, "" | "html" | "div" | "p" | "span" | "strong" | "sub" | "sup" | "u")
        };
        let fragment = Html::parse_fragment(&html);
        let strange = !self.atom && fragment.tree.root().descendants().any(|n| !known(tag(n)));
        if strange { Content::of(&html.replace('<', "&lt;")).text } else { Content::from(fragment).text }
    }

    /// Adresa proti `xml:base` nadřazených prvků.
    fn resolve(&self, node: Node, href: &str) -> Option<Url> {
        let href = href.trim();
        if href.is_empty() {
            return None;
        }
        let bases: Vec<&str> = node.ancestors().filter_map(|n| n.attribute(("http://www.w3.org/XML/1998/namespace", "base"))).collect();
        let base = bases.iter().rev().fold(self.url.clone(), |url, base| url.join(base.trim()).unwrap_or(url));
        base.join(href).ok()
    }

    /// Odkaz kanálu nebo článku na web.
    fn link(&self, node: Node) -> Option<Url> {
        if self.atom {
            return self.links(node, "alternate").find_map(|n| self.resolve(n, n.attribute("href")?));
        }
        let link = node.children().filter(|n| self.is(*n, "link")).find_map(|n| self.resolve(n, &raw(n)));
        // Bez odkazu může stačit trvalý identifikátor, ale jen když je to opravdu adresa.
        link.or_else(|| {
            let id = self.text(node, "guid").filter(|n| n.attribute("isPermaLink") != Some("false"))?;
            Url::parse(raw(id).trim()).ok().filter(|u| matches!(u.scheme(), "http" | "https"))
        })
    }

    fn links<'d>(&self, node: Node<'d, 'd>, rel: &str) -> impl Iterator<Item = Node<'d, 'd>> {
        node.children().filter(move |n| self.is(*n, "link") && n.attribute("rel").unwrap_or("alternate") == rel)
    }

    fn author(&self, item: Node) -> Option<String> {
        let name = if self.atom {
            raw(self.text(self.text(item, "author")?, "name")?)
        } else if let Some(creator) = self.extension(item, DUBLIN_CORE, "creator") {
            raw(creator)
        } else {
            // RSS chce e-mail a jméno až v závorce za ním.
            let author = raw(self.text(item, "author")?);
            let name = author.split_once('(').map(|(_, name)| name.trim().trim_end_matches(')').to_string());
            name.filter(|n| !n.is_empty()).unwrap_or(author)
        };
        Some(Content::of(&if self.atom { escape(&name) } else { name }).text).filter(|name| !name.is_empty())
    }

    fn date(&self, item: Node) -> Option<String> {
        let names: &[&str] = if self.atom { &["published", "updated"] } else { &["pubDate"] };
        let node = names.iter().find_map(|name| self.text(item, name)).or_else(|| self.extension(item, DUBLIN_CORE, "date"))?;
        let text = raw(node);
        Some(match parse_date(&text) {
            Some((day, minute)) => {
                let clock = minute.map(|m| format!(", {}:{:02}", m / 60, m % 60));
                (t().history.date)(&history::date(day)) + &clock.unwrap_or_default()
            }
            None => shorten(text.trim(), MAX_TITLE),
        })
    }

    /// `feed` je název celého kanálu a `logo` jeho obrázek. U článku se neopakují.
    fn article(&self, item: Node, feed: &str, logo: Option<&str>) -> String {
        let link = self.link(item);

        // Zvuk, video, dokumenty a obrázky přiložené k článku.
        let (mut media, mut images) = (Vec::new(), Vec::new());
        let enclosures = item.children().filter(|n| self.is(*n, "enclosure"));
        let enclosures = enclosures.chain(self.links(item, "enclosure").filter(|_| self.atom));
        for node in enclosures {
            let address = node.attribute(if self.atom { "href" } else { "url" });
            let Some(url) = address.and_then(|a| self.resolve(node, a)) else { continue };
            match kind(node.attribute("type").unwrap_or(""), &url) {
                Some("img") => images.push(url),
                Some(kind) => media.push((kind, url)),
                None => {}
            }
        }
        let extended = item.descendants().filter(|n| is_in(*n, MEDIA));
        for node in extended {
            let Some(url) = node.attribute("url").and_then(|a| self.resolve(node, a)) else { continue };
            let mime = node.attribute("type").or(node.attribute("medium")).unwrap_or("");
            match node.tag_name().name() {
                // Zvláštní náhled má přednost před obrázkem v plné velikosti.
                "thumbnail" => images.insert(0, url),
                "content" => match kind(mime, &url) {
                    Some("img") => images.push(url),
                    // Totéž video tu bývá v několika velikostech.
                    Some(kind) if media.is_empty() => media.push((kind, url)),
                    _ => {}
                },
                _ => {}
            }
        }
        if let Some(video) = link.as_ref().filter(|_| media.is_empty()).and_then(youtube::video) {
            media.push(("iframe", video));
        }
        let own = self.extension(item, ITUNES, "image").and_then(|n| n.attribute("href")).filter(|href| Some(*href) != logo);
        images.extend(own.and_then(|href| self.resolve(item, href)));

        // Nejdřív stručný popis, teprve bez něj celý obsah.
        let sources = [
            self.text(item, if self.atom { "summary" } else { "description" }),
            if self.atom { self.text(item, "content") } else { self.extension(item, CONTENT, "encoded") },
            self.extension(item, ITUNES, "summary"),
            item.descendants().find(|n| is_extension(*n, MEDIA, "description")),
        ];
        let (mut text, mut picture) = (String::new(), None);
        for node in sources.into_iter().flatten() {
            if !text.is_empty() && (!images.is_empty() || picture.is_some()) {
                break;
            }
            let content = Content::of(&self.html(node));
            if text.is_empty() {
                text = content.text;
            }
            picture = picture.or_else(|| {
                let (src, alt) = content.picture?;
                let base = self.resolve(node, ".").filter(|_| link.is_none()).or(link.clone())?;
                Some((base.join(&src).ok()?, alt))
            });
        }
        if let Some((url, alt)) = picture {
            images.push(url);
            // Třeba komiks žádný jiný text nemá.
            if text.is_empty() {
                text = alt;
            }
        }

        let title = self.text(item, "title").map(|n| self.title(n)).filter(|t| !t.is_empty());
        // Popis často začíná zopakovaným názvem.
        if let Some(rest) = title.as_ref().and_then(|title| text.strip_prefix(title)).filter(|rest| !rest.starts_with(char::is_alphanumeric)) {
            text = rest.trim_start_matches([' ', '.', ':', '–', '-']).to_string();
        }
        let title = title.unwrap_or_else(|| {
            let title = shorten(&text, MAX_TITLE);
            if title == text {
                text.clear();
            }
            title
        });
        let title = if title.is_empty() { link.as_ref().map_or(t().screen.untitled, Url::as_str) } else { &title };

        // Náhled je v odkazu společně s názvem, aby se na článek klávesou Tab nestoupalo dvakrát.
        let mut heading = escape(title);
        if let Some(image) = images.iter().find(|u| matches!(u.scheme(), "http" | "https" | "file")) {
            heading += &format!("<img src=\"{}\" width={PREVIEW} alt=\"\">", escape(image.as_str()));
        }
        if let Some(link) = &link {
            heading = format!("<a href=\"{}\">{heading}</a>", escape(link.as_str()));
        }
        let mut html = format!("<h2>{heading}</h2><p>");
        // U kanálu jednoho autora by se pořád opakovalo totéž jméno.
        let author = self.author(item).filter(|author| author != feed);
        let origin: Vec<String> = [self.date(item), author].into_iter().flatten().collect();
        if !origin.is_empty() {
            html += &format!("<i>{}</i><br>", escape(&origin.join(" · ")));
        }
        html += &format!("{}</p>", escape(&shorten(&text, MAX_EXCERPT)));
        for (kind, url) in media {
            let typed = if kind == "embed" { " type='application/pdf'" } else { "" };
            html += &format!("<p><{kind} src=\"{}\"{typed}></{kind}></p>", escape(url.as_str()));
        }
        html
    }
}

/// Veškerý text uvnitř prvku.
fn raw(node: Node) -> String {
    node.descendants().filter(Node::is_text).filter_map(|n| n.text()).collect()
}

fn is_in(node: Node, namespace: &str) -> bool {
    node.is_element() && node.tag_name().namespace().is_some_and(|n| n.trim_end_matches('/') == namespace)
}

fn is_extension(node: Node, namespace: &str, name: &str) -> bool {
    is_in(node, namespace) && node.tag_name().name() == name
}

/// Značka HTML, kterou se příloha vloží do stránky. Když server typ neuvede, rozhodne přípona.
fn kind(mime: &str, url: &Url) -> Option<&'static str> {
    let mime = mime_of(mime);
    match mime.split('/').next()? {
        "audio" => return Some("audio"),
        "video" => return Some("video"),
        "image" => return Some("img"),
        _ if mime == "application/pdf" => return Some("embed"),
        _ if !matches!(mime.as_str(), "" | "application/octet-stream") => return None,
        _ => {}
    }
    match url.path().rsplit_once('.')?.1.to_ascii_lowercase().as_str() {
        "mp3" | "m4a" | "aac" | "ogg" | "oga" | "opus" | "flac" | "wav" => Some("audio"),
        "mp4" | "m4v" | "webm" | "mkv" | "mov" => Some("video"),
        "jpg" | "jpeg" | "png" | "gif" | "webp" => Some("img"),
        "pdf" => Some("embed"),
        _ => None,
    }
}

/// Co se z HTML v kanálu použije.
#[derive(Default)]
struct Content {
    text: String,
    /// Adresa a popisek prvního obrázku, který není jen ikona nebo počítadlo návštěv.
    picture: Option<(String, String)>,
}

impl Content {
    fn of(html: &str) -> Self {
        Self::from(Html::parse_fragment(html))
    }
}

impl From<Html> for Content {
    fn from(html: Html) -> Self {
        let mut content = Self::default();
        let mut text = String::new();
        let mut hidden = 0;
        for edge in html.tree.root().traverse() {
            let (node, opened) = match edge {
                Edge::Open(node) => (node, true),
                Edge::Close(node) => (node, false),
            };
            let name = tag(node);
            if matches!(name, "script" | "style" | "template") {
                hidden += if opened { 1 } else { -1 };
            } else if hidden > 0 {
                continue;
            }
            // Mezi odstavci v HTML mezera být nemusí.
            if matches!(
                name,
                "article" | "blockquote" | "br" | "dd" | "div" | "dt" | "figcaption" | "figure" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6"
                    | "hr" | "li" | "ol" | "p" | "pre" | "section" | "table" | "td" | "th" | "tr" | "ul"
            ) {
                text.push(' ');
            }
            if !opened {
                continue;
            }
            if let Some(part) = node.value().as_text() {
                text.push_str(part);
            }
            if name == "img" && content.picture.is_none() {
                let size = |name| attr(node, name).and_then(|v| v.trim().trim_end_matches("px").parse().ok());
                let src = attr(node, "src").filter(|src| !src.trim().is_empty() && !too_small(size("width"), size("height")));
                let alt = attr(node, "alt").unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ");
                content.picture = src.map(|src| (src.to_string(), alt));
            }
        }
        content.text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        content
    }
}

/// Zkrátí text na konci slova.
fn shorten(text: &str, limit: usize) -> String {
    let Some((end, _)) = text.char_indices().nth(limit) else { return text.to_string() };
    let end = text[..end].rfind(' ').unwrap_or(end);
    format!("{}…", text[..end].trim_end_matches([' ', ',', '.', ';', ':', '–', '-', '…']))
}

/// Kolikátý den od 1. 1. 1970 a kolikátá minuta dne to je v místním čase. Zná zápis z RSS
/// (`Fri, 01 Jan 2027 08:24:00 GMT`) i z Atomu (`2027-01-01T08:24:00Z`).
///
/// Přesná půlnoc znamená, že autor zná jen den. Ten se do místního času nepřevádí, aby se neposunul.
fn parse_date(text: &str) -> Option<(i64, Option<i64>)> {
    let text = text.trim();
    let mut iso = text.get(..10).unwrap_or("").split('-').map(|n| n.parse().ok());
    let (day, rest) = if let (Some(Some(year)), Some(Some(month)), Some(Some(day)), None) = (iso.next(), iso.next(), iso.next(), iso.next()) {
        (history::days(year, month, day)?, text[10..].trim_start_matches(['T', 't', ' ']).to_string())
    } else {
        let words: Vec<&str> = text.split([' ', ',', '\t', '\n', '-']).filter(|w| !w.is_empty()).collect();
        // Před číslem dne bývá ještě den v týdnu.
        let at = words.iter().position(|w| w.parse::<i64>().is_ok())?;
        let month = words.get(at + 1)?.get(..3)?.to_ascii_lowercase();
        let months = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
        let month = months.iter().position(|m| *m == month)? as i64 + 1;
        let year = match words.get(at + 2)?.parse().ok()? {
            year @ 0..70 => year + 2000,
            year @ 70..100 => year + 1900,
            year => year,
        };
        // Posun za hodinami se pomlčkou rozdělil, proto se hodiny berou z původního textu.
        let clock = text.find(':').map_or("", |colon| &text[text[..colon].rfind(char::is_whitespace).map_or(0, |s| s + 1)..]);
        (history::days(year, month, words[at].parse().ok()?)?, clock.to_string())
    };
    let Some(seconds) = clock(&rest).filter(|(seconds, _)| *seconds != 0) else { return Some((day, None)) };
    let (day, minute) = history::local(day * history::DAY + seconds.0 - seconds.1);
    Some((day, Some(minute).filter(|m| *m != 0)))
}

/// Sekundy od půlnoci a posun časového pásma v sekundách.
fn clock(text: &str) -> Option<(i64, i64)> {
    let end = text.find(|c: char| !c.is_ascii_digit() && !matches!(c, ':' | '.')).unwrap_or(text.len());
    let (time, zone) = (&text[..end], text[end..].trim());
    let mut parts = time.split([':', '.']).map(|n| n.parse::<i64>().ok());
    let (hour, minute, second) = (parts.next()??, parts.next()??, parts.next().flatten().unwrap_or(0));
    if hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    let hours = match zone.to_ascii_uppercase().as_str() {
        "EDT" => -4,
        "EST" | "CDT" => -5,
        "CST" | "MDT" => -6,
        "MST" | "PDT" => -7,
        "PST" => -8,
        "CET" => 1,
        "CEST" => 2,
        _ => 0,
    };
    let sign = if zone.starts_with('-') { -1 } else { 1 };
    let digits: String = zone.strip_prefix(['+', '-']).unwrap_or("").chars().filter(char::is_ascii_digit).take(4).collect();
    let number = digits.parse::<i64>().unwrap_or(0);
    let (h, m) = if digits.len() > 2 { (number / 100, number % 100) } else { (number, 0) };
    Some((hour * 3600 + minute * 60 + second, hours * 3600 + sign * (h * 3600 + m * 60)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::{Request, Response};
    use crate::reader;
    use crate::render::{Item, Layout, Media, line_text, render};

    fn load(feed: &str) -> Page {
        let url = Url::parse("https://a.cz/rss/vse.xml").unwrap();
        let html = super::page(feed, &url).unwrap_or_else(|| panic!("není kanál: {feed}"));
        Page::new(Request::get(url.clone()), Response { html, url, status: 200, pdf: None })
    }

    fn lay(feed: &str) -> Layout {
        render(&load(feed), 200, None, false, None)
    }

    /// Neprázdné řádky stránky.
    fn lines(feed: &str) -> Vec<String> {
        lay(feed).lines.iter().map(|l| line_text(l).trim_end().to_string()).filter(|l| !l.is_empty()).collect()
    }

    /// Řádky jediného článku v RSS.
    fn rss(item: &str) -> Vec<String> {
        lines(&format!("<rss version='2.0'><channel><title>K</title><item>{item}</item></channel></rss>"))[1..].to_vec()
    }

    fn previews(feed: &str) -> Vec<String> {
        let page = load(feed);
        let images = page.html.tree.root().descendants().filter(|n| tag(*n) == "img");
        images.map(|n| attr(n, "src").unwrap().to_string()).collect()
    }

    fn link(url: &str) -> Item {
        Item::Link(url.into())
    }

    #[test]
    fn shows_rss() {
        let feed = "<?xml version='1.0'?><!-- x --><rss version='2.0' xmlns:atom='http://www.w3.org/2005/Atom'><channel>
            <atom:link href='https://a.cz/rss' rel='self'/><title>Zprávy &amp; já</title><link>https://www.a.cz/</link>
            <description>O &lt;b&gt;všem&lt;/b&gt;</description>
            <item><title>První</title><link>https://a.cz/1?a=1&amp;b=2</link><pubDate>Fri, 01 Jan 2027 00:00:00 +0100</pubDate>
            <author>x@a.cz (Jan Novák)</author><description><![CDATA[<p>Jedna.</p><p>Dvě&nbsp;tři &amp; <script>x</script>čtyři</p>]]></description></item>
            <item><title>Druhý</title><guid>https://a.cz/2</guid></item>
            <item><title>Třetí</title><guid isPermaLink='false'>https://a.cz/3</guid></item></channel></rss>";
        assert_eq!(load(feed).title, "Zprávy & já");
        assert_eq!(
            lines(feed),
            ["Zprávy & já", "O všem", "a.cz", "První", "Pátek 1. ledna 2027 · Jan Novák", "Jedna. Dvě tři & čtyři", "Druhý", "Třetí"]
        );
        let layout = lay(feed);
        assert_eq!(layout.items, [link("https://www.a.cz/"), link("https://a.cz/1?a=1&b=2"), link("https://a.cz/2")]);
        // Podle názvů se dá skákat v osnově.
        assert_eq!(layout.headings.iter().map(|h| h.text.as_str()).collect::<Vec<_>>(), ["Zprávy & já", "První", "Druhý", "Třetí"]);
    }

    #[test]
    fn shows_rss_1() {
        let feed = "<rdf:RDF xmlns:rdf='http://www.w3.org/1999/02/22-rdf-syntax-ns#' xmlns='http://purl.org/rss/1.0/' xmlns:dc='http://purl.org/dc/elements/1.1/'>
            <channel><title>K</title><link>https://a.cz/</link></channel>
            <item><title>A</title><link>https://a.cz/1</link><dc:creator>Redakce</dc:creator><dc:date>2026-12-25</dc:date></item></rdf:RDF>";
        assert_eq!(lines(feed), ["K", "a.cz", "A", "Pátek 25. prosince 2026 · Redakce"]);
    }

    #[test]
    fn shows_atom() {
        let feed = "<feed xmlns='http://www.w3.org/2005/Atom' xml:base='https://b.cz/'><title>Blog</title><subtitle>a &lt; b</subtitle>
            <link rel='self' href='feed.xml'/><link href='/'/>
            <entry xml:base='clanky/'><title type='html'>&lt;i&gt;R&lt;/i&gt;ust</title><link rel='alternate' href='1'/>
            <author><name>Eva</name></author><updated>2027-01-02T10:00:00Z</updated><published>2026-12-24T00:00:00+00:00</published>
            <content type='html'>&lt;h2&gt;Obsah&lt;/h2&gt;&lt;img src='o.png'&gt;text</content></entry>
            <entry><title>Vec&lt;T&gt;</title><author><name>Blog</name></author>
            <summary type='xhtml'><div xmlns='http://www.w3.org/1999/xhtml'><p>A<b>b</b></p><p>C</p></div></summary></entry></feed>";
        assert_eq!(lines(feed), ["Blog", "a < b", "b.cz", "Rust", "Čtvrtek 24. prosince 2026 · Eva", "Obsah text", "Vec<T>", "Ab C"]);
        assert_eq!(lay(feed).items[..2], [link("https://b.cz/"), link("https://b.cz/clanky/1")]);
        assert_eq!(previews(feed), ["https://b.cz/clanky/o.png"]);
    }

    #[test]
    fn plays_enclosures() {
        let feed = "<rss><channel><title>K</title>
            <item><title>A</title><enclosure url='/a' type='audio/mpeg'/><enclosure url='/b.mp4'/><enclosure url='/c' type='application/pdf'/><enclosure url='/d.torrent' type='application/x-bittorrent'/></item>
            <item><title>B</title><link>https://www.youtube.com/watch?v=jNQXAC9-_Rw</link></item></channel></rss>";
        let media = |src: &str, kind| Item::Media { src: src.into(), kind };
        let video = "https://www.youtube.com/watch?v=jNQXAC9-_Rw";
        assert_eq!(
            lay(feed).items,
            [
                media("https://a.cz/a", Media::Audio),
                media("https://a.cz/b.mp4", Media::Video),
                media("https://a.cz/c", Media::Document),
                link(video),
                media(video, Media::Video),
            ]
        );
    }

    #[test]
    fn picks_preview() {
        let item = |item: &str| {
            previews(&format!(
                "<rss xmlns:media='http://search.yahoo.com/mrss/' xmlns:itunes='http://www.itunes.com/dtds/podcast-1.0.dtd'><channel>
                <title>K</title><itunes:image href='/logo.png'/><item><title>A</title>{item}</item></channel></rss>"
            ))
        };
        let content = "<media:content url='/velky.jpg' medium='image'/>";
        assert_eq!(item("<enclosure url='/e.jpg' type='image/jpeg'/>"), ["https://a.cz/e.jpg"]);
        assert_eq!(item(content), ["https://a.cz/velky.jpg"]);
        assert_eq!(item(&format!("<media:group>{content}<media:thumbnail url='/maly.jpg'/></media:group>")), ["https://a.cz/maly.jpg"]);
        assert_eq!(item("<itunes:image href='/dil.png'/>"), ["https://a.cz/dil.png"]);
        // Logo celého kanálu, počítadlo návštěv a cizí schéma náhled nejsou.
        assert!(item("<itunes:image href='/logo.png'/>").is_empty());
        let html = "<description>&lt;img src='/p.gif' width=1 height=1&gt;&lt;img src='/o.png'&gt;</description>";
        assert_eq!(item(html), ["https://a.cz/o.png"]);
        assert!(item("<media:thumbnail url='about:logo'/>").is_empty());
    }

    #[test]
    fn names_articles_without_title() {
        assert_eq!(rss("<description>Krátký text</description>"), ["Krátký text"]);
        let long = "slovo ".repeat(40);
        let shown = rss(&format!("<description>{long}</description>"));
        assert_eq!(shown[0], format!("{}…", "slovo ".repeat(13).trim_end()));
        assert_eq!(shown[1..].join(" "), long.trim_end());
        assert_eq!(rss("<link>https://a.cz/1</link>"), ["https://a.cz/1"]);
        assert_eq!(rss("<guid isPermaLink='false'>x</guid>"), ["(bez názvu)"]);
        // Popisek obrázku zastoupí chybějící text, název se neopakuje.
        assert_eq!(rss("<title>A</title><description>&lt;img src=/a.png alt='Vtip'&gt;</description>"), ["A", "Vtip"]);
        assert_eq!(rss("<title>A</title><description>A</description>"), ["A"]);
        assert_eq!(rss("<title>A</title><description>A: b</description>"), ["A", "b"]);
        assert_eq!(rss("<title>A</title><description>Ano</description>"), ["A", "Ano"]);
        assert_eq!(rss("<title>Vec&lt;T&gt; &amp;amp; &lt;b&gt;já&lt;/b&gt;</title>"), ["Vec<T> & <b>já</b>"]);
    }

    #[test]
    fn repairs_common_mistakes() {
        assert_eq!(rss("<title>A & B&nbsp;C &#xe1;&#0;\u{1}</title>"), ["A & B C á\u{fffd}"]);
        assert_eq!(rss("<title><![CDATA[A &amp; B]]> & C</title>"), ["A & B & C"]);
        // Chybějící jmenné prostory.
        assert_eq!(rss("<title>A</title><dc:creator>Eva</dc:creator><x:y/><media:description>text</media:description>"), ["A", "Eva", "text"]);
        let html = "<!DOCTYPE rss PUBLIC '-//x' 'http://x/rss.dtd'><rss><channel><title>K</title></channel></rss>";
        assert_eq!(lines(html), ["K", "Kanál zatím žádné články nemá."]);
    }

    #[test]
    fn leaves_other_documents_alone() {
        let url = Url::parse("https://a.cz/").unwrap();
        for text in [
            "", "<", "text", "<!-- rss", "<!DOCTYPE html><html><body><rss></rss>", "<?xml version='1.0'?><svg/>", "<rss>", "<rss/>",
            "<feed/>", "<feed><title>A</title></feed>", "<rdf:RDF xmlns:rdf='http://www.w3.org/1999/02/22-rdf-syntax-ns#'/>",
            "<!DOCTYPE rss [<!ENTITY a 'x'>]><rss><channel><title>&a;</title></channel></rss>",
        ] {
            assert_eq!(super::page(text, &url), None, "{text}");
        }
    }

    #[test]
    fn page_cannot_be_broken_by_content() {
        let feed = "<rss><channel><title>&lt;/title&gt;&lt;script&gt;</title><item><title>\"&gt;&lt;h1&gt;</title>
            <link>https://a.cz/\"&gt;&lt;h1&gt;</link><pubDate>&lt;h1&gt;včera</pubDate></item></channel></rss>";
        let page = load(feed);
        assert_eq!(page.html.tree.root().descendants().filter(|n| matches!(tag(*n), "h1" | "script")).count(), 1);
        assert!(lines(feed).contains(&"<h1>včera".to_string()), "nečitelné datum zůstane, jak je");
    }

    #[test]
    fn reader_ignores_feeds() {
        let item = format!("<item><title>A</title><description>{}</description></item>", "Dlouhý text, který zabere místo. ".repeat(20));
        let page = load(&format!("<rss><channel><title>K</title>{}</channel></rss>", item.repeat(5)));
        assert!(is_feed(&page) && reader::extract(&page).is_none());
    }

    #[test]
    fn reads_dates() {
        let day = 20_819;
        let local = |seconds: i64| {
            let (day, minute) = history::local(day * history::DAY + seconds);
            Some((day, Some(minute).filter(|m| *m != 0)))
        };
        let morning = local(8 * 3600 + 24 * 60);
        for text in [
            "Fri, 01 Jan 2027 08:24:00 GMT", "1 January 2027 08:24 UT", "Fri, 1 Jan 27 09:24:30 +0100", "01-Jan-2027 03:24:00 EST",
            "Fri, 01 Jan 2027 04:54:00 -0330", "2027-01-01T08:24:00Z", "2027-01-01T09:24:00.5+01:00", "2027-01-01 08:24:00", " 2027-01-01T00:24:00-08:00\n",
        ] {
            assert_eq!(parse_date(text), morning, "{text}");
        }
        for text in ["2027-01-01", "2027-01-01T00:00:00+05:00", "Fri, 01 Jan 2027 00:00:00 GMT", "1 Jan 2027", "2027-01-01T99:00"] {
            assert_eq!(parse_date(text), Some((day, None)), "{text}");
        }
        for text in ["", "včera", "2027-13-01", "2027-01-32", "1 Foo 2027", "1 Jan", "99999999999999999999 Jan 2027", "ěščřžýáíé"] {
            assert_eq!(parse_date(text), None, "{text}");
        }
        for days in [-1, 0, 11_015, 11_016, 11_017, day] {
            let d = history::date(days);
            assert_eq!(history::days(d.year, d.month as i64 + 1, d.day), Some(days));
        }
    }

    #[test]
    fn finds_links_in_page() {
        let html = "<head><link rel='stylesheet alternate' type='text/css' href=a.css><link rel=alternate hreflang=en href=/en>
            <link rel='ALTERNATE' type='application/rss+xml; charset=utf-8' title=' Články ' href='/rss'>
            <link rel=alternate type='application/rss+xml' title='Znovu' href='/rss'><link rel=alternate type='application/atom+xml' href=''>
            <link rel=alternate type='application/atom+xml' href='https://b.cz/atom'></head>";
        let url = Url::parse("https://a.cz/x/").unwrap();
        let page = Page::new(Request::get(url.clone()), Response { html: html.into(), url, status: 200, pdf: None });
        let found: Vec<_> = links(&page).into_iter().map(|l| (l.title, l.url.to_string())).collect();
        assert_eq!(found, [("Články".into(), "https://a.cz/rss".into()), (String::new(), "https://b.cz/atom".into())]);
    }
}
