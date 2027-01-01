//! Kresby SVG: výběr těch vložených přímo do stránky a jejich převod na obrázek.

use std::collections::HashMap;
use std::fmt::Write;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::Cursor;
use std::sync::{Arc, LazyLock};

use ego_tree::iter::Edge;
use ego_tree::{NodeId, NodeRef};
use image::{ImageReader, RgbaImage};
use resvg::tiny_skia::{Pixmap, Transform};
use resvg::usvg::{self, fontdb};
use scraper::Node;
use scraper::node::Element;
use url::Url;

use crate::images::too_small;
use crate::page::{attr, clean, is_hidden, tag, text_of};
use crate::pages::escape;

const SVG: &str = "http://www.w3.org/2000/svg";
/// Prvky, které samy něco nakreslí.
const SHAPES: [&str; 9] = ["path", "rect", "circle", "ellipse", "line", "polyline", "polygon", "use", "image"];
/// Kresba bez uvedené velikosti musí mít aspoň tolik tvarů, jinak to je nejspíš ikona zmenšená až stylem.
const MIN_SHAPES: usize = 5;
/// Nejmenší šířka kresby bez uvedené velikosti. Prohlížeč by ji roztáhl na celou stránku.
const FREE_WIDTH: f64 = 600.0;
/// Hlubší zanoření by mohlo přetéct zásobník. Každá průhledná skupina navíc zabere paměť na celý obrázek.
const MAX_DEPTH: u32 = 100;
/// Nejvíc bodů rastrového obrázku vloženého do kresby.
const MAX_EMBEDDED: u64 = 32_000_000;

/// Kresba zapsaná přímo v HTML.
pub struct Drawing {
    /// Klíč do zásobníku obrázků, odvozený z obsahu.
    pub url: Url,
    pub source: Arc<str>,
    pub label: String,
}

/// Najde ve stránce kresby, které stojí za zobrazení, tedy ne ikony a ozdoby.
pub fn collect(root: NodeRef<Node>) -> HashMap<NodeId, Drawing> {
    let mut found = HashMap::new();
    for node in root.descendants().filter(|n| tag(*n) == "svg") {
        let inside = node.ancestors().any(|a| tag(a) == "svg" || is_hidden(a));
        if attr(node, "aria-hidden") == Some("true") || is_hidden(node) || inside {
            continue;
        }
        let Some((width, height)) = size(node) else { continue };
        if too_small(Some(width as u32), Some(height as u32)) {
            continue;
        }
        let source = to_xml(node, width, height);
        let mut hasher = DefaultHasher::new();
        source.hash(&mut hasher);
        let Ok(url) = Url::parse(&format!("svg:{:x}-{:x}", source.len(), hasher.finish())) else { continue };
        let title = || node.children().find(|n| tag(*n) == "title").map(text_of);
        let label = attr(node, "aria-label").map(str::to_string).or_else(title).unwrap_or_default();
        found.insert(node.id(), Drawing { url, source: source.into(), label: clean(label.trim()) });
    }
    found
}

/// Velikost kresby v bodech. `None` dostanou ty, které vypadají na ikonu.
fn size(node: NodeRef<Node>) -> Option<(f64, f64)> {
    let style = |name: &str| {
        let declaration = attr(node, "style")?.split(';').filter_map(|d| d.split_once(':')).find(|d| d.0.trim() == name)?;
        length(declaration.1)
    };
    let declared = |name| style(name).or_else(|| length(attr(node, name)?));
    let view = attr(node, "viewBox").and_then(|v| {
        let numbers: Vec<f64> = v.split([' ', ',', '\n', '\t']).filter_map(|n| n.parse().ok()).collect();
        let [_, _, w, h] = numbers[..] else { return None };
        (w > 0.0 && h > 0.0).then_some((w, h))
    });
    match (declared("width"), declared("height"), view) {
        (Some(w), Some(h), _) => Some((w, h)),
        (Some(w), None, Some(view)) => Some((w, w * view.1 / view.0)),
        (None, Some(h), Some(view)) => Some((h * view.0 / view.1, h)),
        (_, _, view) => {
            // Uvnitř odkazu to bývá logo nebo ikona.
            if node.ancestors().any(|a| matches!(tag(a), "a" | "button")) {
                return None;
            }
            let count = |names: &[&str]| node.descendants().filter(|n| names.contains(&tag(*n))).count();
            if count(&["text", "foreignObject"]) == 0 && count(&SHAPES) < MIN_SHAPES {
                return None;
            }
            let (w, h) = view?;
            let scale = (FREE_WIDTH / w).max(1.0);
            Some((w * scale, h * scale))
        }
    }
}

/// Délka v bodech. Procenta závisejí na okolí, takže se berou jako neuvedená.
fn length(value: &str) -> Option<f64> {
    let value = value.trim();
    let digits = value.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(value.len());
    let unit = match value[digits..].trim() {
        "" | "px" => 1.0,
        "em" | "rem" => 16.0,
        "ex" => 8.0,
        "pt" => 4.0 / 3.0,
        _ => return None,
    };
    value[..digits].parse().ok().map(|n: f64| n * unit).filter(|n| *n > 0.0)
}

/// Přepíše kresbu z HTML na samostatný dokument. Parser HTML odpouští víc než XML, proto se vypisuje jen to, co v něm
/// projde.
fn to_xml(root: NodeRef<Node>, width: f64, height: f64) -> String {
    let mut out = format!(
        "<svg xmlns=\"{SVG}\" xmlns:xlink=\"http://www.w3.org/1999/xlink\" width=\"{width}\" height=\"{height}\""
    );
    let mut skipped = None;
    for edge in root.traverse() {
        match edge {
            Edge::Open(node) if skipped.is_none() => {
                if let Some(text) = node.value().as_text() {
                    out += &escape(&printable(text));
                } else if let Some(el) = node.value().as_element() {
                    if node == root {
                        attributes(&mut out, el, true);
                    } else if el.name() == "foreignObject" {
                        skipped = Some(node.id());
                        out += &label(node).unwrap_or_default();
                    } else if &*el.name.ns != SVG || !is_name(el.name()) || el.name() == "script" {
                        skipped = Some(node.id());
                    } else {
                        let _ = write!(out, "<{}", el.name());
                        attributes(&mut out, el, false);
                    }
                }
            }
            Edge::Close(node) if skipped.is_none() => {
                if let Some(el) = node.value().as_element() {
                    let _ = write!(out, "</{}>", el.name());
                }
            }
            Edge::Close(node) if skipped == Some(node.id()) => skipped = None,
            _ => {}
        }
    }
    out
}

fn attributes(out: &mut String, el: &Element, root: bool) {
    for (name, value) in &el.attrs {
        let local = &*name.local;
        let prefix = name.prefix.as_deref().filter(|p| matches!(*p, "xlink" | "xml"));
        // Velikost kořene už je vypsaná, i když byla ve stylu.
        if !is_name(local) || local == "xmlns" || local.starts_with("on") || root && matches!(local, "width" | "height") {
            continue;
        }
        let sized = |d: &&str| !matches!(d.split(':').next().unwrap_or("").trim(), "width" | "height");
        let value = match local {
            "style" if root => value.split(';').filter(sized).collect::<Vec<_>>().join(";"),
            _ => value.to_string(),
        };
        let prefix = prefix.map(|p| format!("{p}:")).unwrap_or_default();
        let _ = write!(out, " {prefix}{local}=\"{}\"", escape(&printable(&value)));
    }
    out.push('>');
}

/// Popisky v diagramech bývají kousky HTML, které kreslicí knihovna neumí. Vypíše se z nich aspoň text.
fn label(node: NodeRef<Node>) -> Option<String> {
    // Ve <switch> po nich následuje náhrada, která bude věrnější.
    if node.parent().is_some_and(|p| tag(p) == "switch") {
        return None;
    }
    let number = |name| attr(node, name).map_or(Some(0.0), |v| v.trim().trim_end_matches("px").parse::<f64>().ok());
    let (x, y, w, h) = (number("x")?, number("y")?, number("width")?, number("height")?);
    let text = printable(&text_of(node));
    if text.is_empty() || w <= 0.0 || h <= 0.0 {
        return None;
    }
    // Průměrný znak je široký asi polovinu velikosti písma.
    let size = (w * 2.0 / text.chars().count() as f64).min(16.0);
    let (x, y) = (x + w / 2.0, y + h / 2.0 + size * 0.35);
    Some(format!("<text x=\"{x}\" y=\"{y}\" font-size=\"{size}\" text-anchor=\"middle\">{}</text>", escape(&text)))
}

fn is_name(s: &str) -> bool {
    s.starts_with(|c: char| c.is_ascii_alphabetic()) && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_".contains(c))
}

/// Vynechá znaky, které v XML nesmějí být ani zapsané kódem.
fn printable(s: &str) -> String {
    s.chars().filter(|c| !c.is_control() || "\t\n\r".contains(*c)).filter(|c| !"\u{fffe}\u{ffff}".contains(*c)).collect()
}

/// Je to nejspíš SVG? Vlastní značku na začátku nemá, před kresbou může být hlavička XML i komentáře.
pub fn is_svg(bytes: &[u8]) -> bool {
    let start = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes).trim_ascii_start();
    start.starts_with(b"<") && bytes.windows(4).any(|w| w == b"<svg")
}

/// Nakreslí SVG a rovnou ho zmenší, aby nebylo větší než `max`. Vrací i původní velikost.
pub fn draw(source: &[u8], max: (u32, u32)) -> Option<((u32, u32), RgbaImage)> {
    let options = usvg::Options { max_depth: MAX_DEPTH, font_family: String::new(), ..Default::default() };
    let resolvers = usvg::Resolvers { image_href: embedded_only(), font: &*FONTS };
    let tree = usvg::Tree::from_data(source, &options, &resolvers).ok()?;
    let (width, height) = (tree.size().width(), tree.size().height());
    let natural = (width.ceil() as u32, height.ceil() as u32);
    if too_small(Some(natural.0), Some(natural.1)) {
        return None;
    }
    let scale = (max.0 as f32 / width).min(max.1 as f32 / height).min(1.0);
    let cells = |length: f32, max: u32| ((length * scale).ceil() as u32).clamp(1, max);
    let mut pixmap = Pixmap::new(cells(width, max.0), cells(height, max.1))?;
    resvg::render(&tree, Transform::from_scale(scale, scale), &mut pixmap.as_mut());
    let (w, h) = (pixmap.width(), pixmap.height());
    let pixels = pixmap.pixels().iter().flat_map(|p| {
        let c = p.demultiply();
        [c.red(), c.green(), c.blue(), c.alpha()]
    });
    Some((natural, RgbaImage::from_raw(w, h, pixels.collect())?))
}

/// Písma ze systému. Načtou se až s prvním textem, protože to chvíli trvá.
static FONTS: LazyLock<usvg::FontdbResolver> = LazyLock::new(|| {
    usvg::FontdbResolver::new(|| {
        let mut fonts = fontdb::Database::new();
        fonts.load_system_fonts();
        // Nastavené písmo v systému být nemusí a text by pak zmizel.
        let installed = |family| fonts.query(&fontdb::Query { families: &[family], ..Default::default() });
        let common = ["DejaVu Sans", "Liberation Sans", "Noto Sans"].map(fontdb::Family::Name);
        let sans = std::iter::once(fontdb::Family::SansSerif).chain(common).find_map(installed);
        let sans = sans.and_then(|id| fonts.face(id)).or_else(|| fonts.faces().next());
        if let Some(name) = sans.and_then(|f| f.families.first()).map(|f| f.0.clone()) {
            // Na patkové písmo se přechází, když chybí to požadované. Bezpatkové je v terminálu čitelnější.
            fonts.set_serif_family(name.clone());
            fonts.set_sans_serif_family(name);
        }
        fonts
    })
});

/// Kresba smí použít jen obrázky, které má v sobě. Jinak by se přes ni daly číst soubory z disku.
fn embedded_only() -> usvg::ImageHrefResolver<'static> {
    let embedded = usvg::ImageHrefResolver::default_data_resolver();
    usvg::ImageHrefResolver {
        resolve_string: Box::new(|_, _, _| None),
        resolve_data: Box::new(move |mime, data, options, resolvers| {
            let reader = ImageReader::new(Cursor::new(&data[..])).with_guessed_format().ok()?;
            if reader.format().is_some() {
                let (w, h) = reader.into_dimensions().ok()?;
                if u64::from(w) * u64::from(h) > MAX_EMBEDDED {
                    return None;
                }
            }
            embedded(mime, data, options, resolvers)
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::page::tests::page;

    fn labels(html: &str) -> Vec<String> {
        let page = page(html);
        let nodes = page.html.tree.root().descendants();
        nodes.filter_map(|n| page.drawings.get(&n.id())).map(|d| d.label.clone()).collect()
    }

    fn only(html: &str) -> Drawing {
        page(html).drawings.into_values().next().expect("stránka má kresbu")
    }

    fn svg(content: &str) -> String {
        format!("<svg xmlns='{SVG}' width='100' height='100'>{content}</svg>")
    }

    /// Barva bodu uprostřed.
    fn center(source: &str) -> [u8; 4] {
        draw(source.as_bytes(), (100, 100)).unwrap().1.get_pixel(50, 50).0
    }

    #[test]
    fn skips_icons() {
        let shapes = "<path d='M0 0h9v9z'/>".repeat(5);
        let html = format!(
            "<svg width=24 height=24 aria-label=ikona>{shapes}</svg>
            <svg style='width: 1.5em; height: 1.5em' viewBox='0 0 512 512' aria-label=ikona>{shapes}</svg>
            <svg viewBox='0 0 512 512' aria-label=ikona><path d='M0 0h9v9z'/></svg>
            <svg width=300 height=100 aria-hidden=true aria-label=ozdoba>{shapes}</svg>
            <div hidden><svg width=300 height=100 aria-label=skrytá>{shapes}</svg></div>
            <a href=/><svg viewBox='0 0 300 100' aria-label=logo>{shapes}</svg></a>
            <svg width=300 height=100 aria-label=první><svg width=200 height=100 aria-label=vnitřní></svg></svg>
            <svg width='100%' viewBox='0 0 100 50'><title>druhý
              graf</title>{shapes}</svg>
            <svg viewBox='0 0 100 50' aria-label=třetí><text>a</text></svg>"
        );
        assert_eq!(labels(&html), ["první", "druhý graf", "třetí"]);
    }

    #[test]
    fn reads_size() {
        let size = |attributes: &str| {
            let page = page(&format!("<svg {attributes}><text>a</text></svg>"));
            size(page.html.tree.root().descendants().find(|n| tag(*n) == "svg").unwrap())
        };
        assert_eq!(size("width=200 height=100px"), Some((200.0, 100.0)));
        assert_eq!(size("width=10em viewBox='0 0 100 50'"), Some((160.0, 80.0)));
        assert_eq!(size("height=100 viewBox='0,0,100,50'"), Some((200.0, 100.0)));
        assert_eq!(size("width=10 height=10 style='width:300px;height:200px'"), Some((300.0, 200.0)));
        assert_eq!(size("width=100% height=100% viewBox='0 0 100 50'"), Some((600.0, 300.0)));
        assert_eq!(size("viewBox='0 0 900 300'"), Some((900.0, 300.0)));
        assert_eq!(size("viewBox='0 0 0 0'"), None);
        assert_eq!(size("width=-5"), None);
    }

    /// Zápis běžný v HTML by jako XML neprošel.
    #[test]
    fn rewrites_html_as_xml() {
        let drawing = only(
            "<svg width=100 height=100 style='width:100px;fill:#00f' @click=x :class=y onclick=z viewBox='0 0 100 100'>
            <title>A &amp;nbsp; &lt;B&gt;&nbsp;</title><linearGradient id=g><stop stop-color=red></linearGradient>
            <script>if (a < b) {}</script><inkscape:x>y</inkscape:x><!-- -- -->
            <rect width=100 height=40 fill='url(#g)'></rect><use xlink:href='#r'/><rect id=r y=40 width=100 height=60 /></svg>",
        );
        assert_eq!(center(&drawing.source), [0, 0, 255, 255], "{}", drawing.source);
        assert!(!drawing.source.contains("click") && !drawing.source.contains("a &lt; b"));
        assert_eq!(drawing.label, "A &nbsp; <B>");
        assert!(drawing.source.contains("linearGradient"));
    }

    #[test]
    fn same_drawings_share_picture() {
        let url = |color| only(&format!("<svg width=100 height=100 fill={color}></svg>")).url;
        assert_eq!(url("red"), url("red"));
        assert_ne!(url("red"), url("blue"));
    }

    #[test]
    fn keeps_labels_of_diagrams() {
        let html = |tag| format!(
            "<svg width=100 height=100><{tag}><foreignObject x=10 y=20 width=80 height=30><div>Krok <b>1</b></div></foreignObject></{tag}></svg>"
        );
        let source = only(&html("g")).source;
        assert!(source.contains("text-anchor=\"middle\">Krok 1</text>"), "{source}");
        assert!(!only(&html("switch")).source.contains("Krok"));
    }

    #[test]
    fn draws_text_with_system_fonts() {
        let drawn = |family: &str| {
            let text = format!("<text x='0' y='80' font-size='80' font-family='{family}'>Žluťoučký</text>");
            draw(svg(&text).as_bytes(), (100, 100)).unwrap().1.pixels().filter(|p| p[3] > 0).count()
        };
        assert!(drawn("Neexistující") > 100 && drawn("") > 100);
    }

    #[test]
    fn does_not_read_files() {
        let file = std::env::temp_dir().join(format!("pavouk-kresba-{}.png", std::process::id()));
        RgbaImage::from_pixel(9, 9, image::Rgba([255, 0, 0, 255])).save(&file).unwrap();
        let png = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, std::fs::read(&file).unwrap());
        let image = |href: &str| center(&svg(&format!("<image href='{href}' width='100' height='100'/>")));
        let outside = [image(file.to_str().unwrap()), image(&format!("file://{}", file.display()))];
        std::fs::remove_file(&file).unwrap();
        assert_eq!(outside, [[0; 4]; 2]);
        assert_eq!(image(&format!("data:image/png;base64,{png}")), [255, 0, 0, 255]);
    }

    /// Záměrně zákeřné kresby nesmějí shodit program ani zabrat celou paměť.
    #[test]
    fn survives_hostile_drawings() {
        let deep = |n| svg(&("<g opacity='.9'>".repeat(n) + "<rect width='100' height='100'/>" + &"</g>".repeat(n)));
        assert!(draw(deep(50).as_bytes(), (100, 100)).is_some());
        // Hloubka se počítá i s kořenem a obdélníkem. Větší zásobník má i vlákno, které kresby převádí.
        let source = deep(97);
        let deepest = std::thread::Builder::new().stack_size(crate::images::FETCHER_STACK);
        let drawn = deepest.spawn(move || draw(source.as_bytes(), (100, 100)).is_some()).unwrap();
        assert!(drawn.join().unwrap());
        assert!(draw(deep(5_000).as_bytes(), (100, 100)).is_none());
        let bomb: String = (1..12)
            .map(|i| format!("<g id='g{i}'>{}</g>", format!("<use href='#g{}'/>", i - 1).repeat(10)))
            .collect();
        assert!(draw(svg(&format!("<g id='g0'/>{bomb}<use href='#g11'/>")).as_bytes(), (100, 100)).is_none());
        let huge = format!("<svg xmlns='{SVG}' width='1e9' height='1e9'><rect width='1e9' height='1e9'/></svg>");
        assert_eq!(draw(huge.as_bytes(), (100, 100)).unwrap().1.dimensions(), (100, 100));
    }

    #[test]
    fn recognizes_svg() {
        assert!(is_svg(b"\xef\xbb\xbf\n<?xml version='1.0'?><!-- a --><svg/>"));
        assert!(!is_svg(b"<html><p>svg") && !is_svg(b"text <svg>") && !is_svg(b""));
    }
}
