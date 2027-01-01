//! Převod markdownu na HTML. Umí totéž co GitHub, protože pro něj bývají dokumenty psané.

use std::collections::HashMap;

use pulldown_cmark::{BlockQuoteKind, CodeBlockKind, CowStr, Event, Options, Parser, Tag, TagEnd};
use url::Url;

use crate::pages::{escape, file_name};
use crate::texts::t;

/// Soubor v markdownu jako stránka. Jmenuje se podle prvního nadpisu, jinak podle souboru.
pub fn page(text: &str, url: &Url) -> String {
    let (html, heading) = convert(text);
    let title = heading.unwrap_or_else(|| file_name(url));
    format!("<title>{}</title>{html}", escape(&title))
}

/// Vrací HTML a text prvního nadpisu.
pub fn convert(text: &str) -> (String, Option<String>) {
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_GFM;
    let mut events = Vec::new();
    let (header, text) = split_header(text);
    if let Some(header) = header {
        events.push(Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced("yaml".into()))));
        events.push(Event::Text(header.into()));
        events.push(Event::End(TagEnd::CodeBlock));
    }

    let mut title = None;
    let mut ids = Ids::default();
    let mut notes = HashMap::new();
    // Rozepsaný nadpis: kde mezi událostmi začíná a jeho text bez popisků obrázků.
    let mut heading: Option<(usize, String)> = None;
    let mut in_image = false;
    for event in Parser::new_ext(text, options) {
        match &event {
            Event::Start(Tag::Heading { .. }) => heading = Some((events.len(), String::new())),
            Event::Start(Tag::Image { .. }) => in_image = true,
            Event::End(TagEnd::Image) => in_image = false,
            Event::Text(text) | Event::Code(text) if !in_image => {
                if let Some((_, heading)) = &mut heading {
                    heading.push_str(text);
                }
            }
            Event::SoftBreak | Event::HardBreak => {
                if let Some((_, heading)) = &mut heading {
                    heading.push(' ');
                }
            }
            Event::End(TagEnd::Heading(_)) => {
                if let Some((start, text)) = heading.take() {
                    if let Event::Start(Tag::Heading { id, .. }) = &mut events[start] {
                        *id = ids.add(slug(&text)).map(CowStr::from);
                    }
                    title = title.or(Some(text.trim().to_string()).filter(|t| !t.is_empty()));
                }
            }
            _ => {}
        }
        match event {
            Event::Start(Tag::BlockQuote(Some(kind))) => {
                events.push(Event::Start(Tag::BlockQuote(Some(kind))));
                events.push(Event::Html(format!("<p><b>{}</b></p>", alert_name(kind)).into()));
            }
            // Knihovna píše jen holé číslo, které by v terminálu splynulo se slovem před ním.
            Event::FootnoteReference(name) => {
                let n = number(&mut notes, name);
                events.push(Event::InlineHtml(format!("<a href='#fn-{n}'>[{n}]</a>").into()));
            }
            Event::Start(Tag::FootnoteDefinition(name)) => {
                let n = number(&mut notes, name);
                events.push(Event::Html(format!("<ol start={n}><li id='fn-{n}'>").into()));
            }
            Event::End(TagEnd::FootnoteDefinition) => events.push(Event::Html("</li></ol>\n".into())),
            event => events.push(event),
        }
    }
    let mut html = String::with_capacity(text.len() * 3 / 2);
    pulldown_cmark::html::push_html(&mut html, events.into_iter());
    (html, title)
}

/// Oddělí hlavičku YAML mezi řádky `---`. Knihovna by ji hledala i uprostřed dokumentu, kde jde o vodorovné čáry.
fn split_header(text: &str) -> (Option<&str>, &str) {
    let mut lines = text.split_inclusive('\n');
    let Some(first) = lines.next().filter(|l| l.trim_end() == "---") else { return (None, text) };
    let start = first.len();
    let mut end = start;
    for line in lines {
        let closing = matches!(line.trim_end(), "---" | "...");
        // Pod vodorovnou čárou na začátku dokumentu bývá prázdný řádek.
        if end == start && (closing || line.trim().is_empty()) {
            break;
        }
        if closing {
            return (Some(&text[start..end]), &text[end + line.len()..]);
        }
        end += line.len();
    }
    (None, text)
}

/// Poznámky pod čarou se číslují v pořadí, v jakém se na ně v textu narazí.
fn number<'a>(notes: &mut HashMap<CowStr<'a>, usize>, name: CowStr<'a>) -> usize {
    let next = notes.len() + 1;
    *notes.entry(name).or_insert(next)
}

fn alert_name(kind: BlockQuoteKind) -> &'static str {
    let texts = &t().content;
    match kind {
        BlockQuoteKind::Note => texts.alert_note,
        BlockQuoteKind::Tip => texts.alert_tip,
        BlockQuoteKind::Important => texts.alert_important,
        BlockQuoteKind::Warning => texts.alert_warning,
        BlockQuoteKind::Caution => texts.alert_caution,
    }
}

/// Kotva nadpisu podle pravidel GitHubu, se kterými počítají odkazy v obsahu dokumentu.
fn slug(heading: &str) -> String {
    // Samostatná diakritická znaménka a přepínač podoby emoji GitHub ponechává.
    let kept = |c: &char| c.is_alphanumeric() || matches!(c, '-' | '_' | ' ' | '\u{300}'..='\u{36f}' | '\u{fe0f}');
    heading.to_lowercase().chars().filter(kept).map(|c| if c == ' ' { '-' } else { c }).collect()
}

/// Použité kotvy a kolikrát se už která opakovala.
#[derive(Default)]
struct Ids(HashMap<String, usize>);

impl Ids {
    /// Opakovaný nadpis dostane na konec pořadové číslo.
    fn add(&mut self, slug: String) -> Option<String> {
        let mut id = slug.clone();
        while self.0.contains_key(&id) {
            let count = self.0.entry(slug.clone()).or_default();
            *count += 1;
            id = format!("{slug}-{count}");
        }
        self.0.insert(id.clone(), 0);
        Some(id).filter(|id| !id.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::{Request, Response};
    use crate::page::Page;
    use crate::render::{Layout, line_text, render};
    use crate::texts;

    fn show(text: &str) -> (Page, Layout) {
        texts::choose(1);
        let url = Url::parse("file:///tmp/m%C5%AFj%20soubor.md").unwrap();
        let page = Page::new(Request::get(url.clone()), Response { html: super::page(text, &url), url, status: 200, pdf: None });
        let layout = render(&page, 60, None, false, None);
        (page, layout)
    }

    fn lines(text: &str) -> Vec<String> {
        show(text).1.lines.iter().map(|l| line_text(l).trim_end().to_string()).collect()
    }

    #[test]
    fn title_comes_from_heading_or_file() {
        assert_eq!(show("text\n\n## ![logo](a.png) Můj `kód` & *já*\n\n# Další").0.title, "Můj kód & já");
        assert_eq!(show("jen text").0.title, "můj soubor.md");
        assert_eq!(show("# ![logo](a.png)").0.title, "můj soubor.md");
    }

    #[test]
    fn headings_have_github_anchors() {
        let text = "# Příliš žluťoučký kůň!\n\n## `a_b` – C++ & D\n\n## Stejný\n\n## Stejný\n\n## Stejný 1\n\n## 🚀 Start\n\n## !!!";
        let anchors = show(text).1.anchors;
        for id in ["příliš-žluťoučký-kůň", "a_b--c--d", "stejný", "stejný-1", "stejný-1-1", "-start"] {
            assert!(anchors.contains_key(id), "chybí {id}: {anchors:?}");
        }
        assert_eq!(anchors.len(), 6);
    }

    #[test]
    fn shows_header_as_code() {
        assert!(convert("---\ntitle: <a>\n\ntags: b\n---\n# Nadpis").0.starts_with("<pre><code class=\"language-yaml\">title: &lt;a&gt;\n\ntags: b\n</code></pre>\n<h1"));
        assert_eq!(split_header("---\r\na: b\r\n...\r\nx"), (Some("a: b\r\n"), "x"));
        // Vodorovné čáry a nedokončená hlavička.
        for text in ["---\n\na\n\n---\n", "---\n---\na", "---\na: b\n", "---", "a\n\n---\nb: c\n---\n", ""] {
            assert_eq!(split_header(text), (None, text));
        }
        assert!(!convert("a\n\n---\nb: c\n\n---\n").0.contains("<pre>"));
    }

    #[test]
    fn shows_github_extensions() {
        assert_eq!(lines("- [x] hotovo\n- [ ] zbývá"), ["• [x] hotovo", "• [ ] zbývá"]);
        assert_eq!(lines("> [!WARNING]\n> Pozor na *psa*."), ["│ Varování", "│", "│ Pozor na psa."]);
        assert!(convert("~~pryč~~").0.contains("<del>pryč</del>"));
        assert!(convert("|a|b|\n|-|-|\n|c|d|").0.contains("<table>"));
    }

    #[test]
    fn footnotes_lead_to_their_text() {
        let text = "Slovo[^b] a další[^a], znovu[^b].\n\n[^a]: První.\n[^b]: Druhá.";
        assert_eq!(lines(text), ["Slovo[1] a další[2], znovu[1].", "", " 2. První.", "", " 1. Druhá."]);
        let anchors = show(text).1.anchors;
        assert_eq!((anchors["fn-2"], anchors["fn-1"]), (2, 4));
    }
}
