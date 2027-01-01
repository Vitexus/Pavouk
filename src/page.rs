//! Načtený dokument: DOM, formulářová pole a sestavení odesílaných dat.

use std::collections::HashMap;

use ego_tree::{NodeId, NodeRef};
use scraper::{Html, Node};
use url::Url;

use crate::drawing::{self, Drawing};
use crate::net::{Request, Response};
use crate::texts::t;
use crate::youtube;

#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    Text,
    Password,
    TextArea,
    Hidden,
    Checkbox,
    Radio,
    Select(Vec<(String, String)>),
    Submit,
}

impl Kind {
    /// Pole, do kterého se píše.
    pub fn is_text(&self) -> bool {
        matches!(self, Self::Text | Self::Password | Self::TextArea)
    }
}

#[derive(Debug)]
pub struct Field {
    pub node: NodeId,
    pub form: Option<NodeId>,
    pub name: String,
    /// U výběru index zvolené možnosti v `selected`, jinak odesílaná hodnota.
    pub value: String,
    pub label: String,
    pub checked: bool,
    pub selected: usize,
    pub disabled: bool,
    pub size: usize,
    pub kind: Kind,
}

pub struct Page {
    pub request: Request,
    pub url: Url,
    pub base: Url,
    pub title: String,
    pub html: Html,
    pub fields: Vec<Field>,
    /// Kresby SVG vložené přímo do stránky, které se mají zobrazit.
    pub drawings: HashMap<NodeId, Drawing>,
}

pub fn attr<'a>(node: NodeRef<'a, Node>, name: &str) -> Option<&'a str> {
    node.value().as_element().and_then(|e| e.attr(name))
}

pub fn tag<'a>(node: NodeRef<'a, Node>) -> &'a str {
    node.value().as_element().map_or("", |e| e.name())
}

/// Prvek skrytý přímo v HTML. Stejně označuje skryté prvky i načtení přes Firefox.
pub fn is_hidden(node: NodeRef<Node>) -> bool {
    let by_style = |s: &str| {
        let s = s.to_ascii_lowercase().replace(' ', "");
        s.contains("display:none") || s.contains("visibility:hidden")
    };
    attr(node, "hidden").is_some() || attr(node, "style").is_some_and(by_style)
}

pub fn text_of(node: NodeRef<Node>) -> String {
    let raw: String = node.descendants().filter_map(|n| n.value().as_text().map(|t| &**t)).collect();
    raw.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Odstraní řídicí znaky, aby stránka nemohla ovládat terminál.
pub fn clean(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).collect()
}

impl Page {
    pub fn new(request: Request, res: Response) -> Self {
        // Parser bere obsah <noscript> jako holý text. JavaScript nemáme, takže ho chceme zobrazit.
        let mut html = Html::parse_document(&rename_noscript(&res.html));
        if !request.js && res.status < 400 && let Some(video) = youtube::video(&res.url) {
            html = Html::parse_document(&youtube::page(&html, &video));
        }
        // Ikony v SVG mívají vlastní <title>, ten stránku nepojmenovává.
        let in_svg = |n: &NodeRef<Node>| n.ancestors().any(|a| tag(a) == "svg");
        let title = html.tree.root().descendants().find(|n| tag(*n) == "title" && !in_svg(n));
        let title = title.map(|n| clean(&text_of(n))).unwrap_or_default();
        let base = html
            .tree
            .root()
            .descendants()
            .find(|n| tag(*n) == "base" && attr(*n, "href").is_some())
            .and_then(|n| res.url.join(attr(n, "href")?).ok())
            .unwrap_or_else(|| res.url.clone());
        let fields = collect_fields(&html);
        let drawings = drawing::collect(html.tree.root());
        Self { request, url: res.url, base, title, html, fields, drawings }
    }

    pub fn resolve(&self, href: &str) -> Option<Url> {
        let url = self.base.join(href.trim()).ok()?;
        // DuckDuckGo balí výsledky do přesměrování; jdeme rovnou na cíl.
        if url.host_str().is_some_and(|h| h.ends_with("duckduckgo.com")) && url.path() == "/l/"
            && let Some((_, target)) = url.query_pairs().find(|(k, _)| k == "uddg")
        {
            return Url::parse(&target).ok();
        }
        Some(url)
    }

    /// Počet viditelných textových polí ve formuláři, do něhož pole patří.
    pub fn text_inputs(&self, idx: usize) -> usize {
        let form = self.fields[idx].form;
        self.fields
            .iter()
            .filter(|f| f.form == form && f.kind.is_text())
            .count()
    }

    pub fn set_radio(&mut self, idx: usize) {
        let (form, name) = (self.fields[idx].form, self.fields[idx].name.clone());
        for (i, f) in self.fields.iter_mut().enumerate() {
            if f.kind == Kind::Radio && f.form == form && f.name == name {
                f.checked = i == idx;
            }
        }
    }

    /// Sestaví požadavek z formuláře, do kterého patří pole `idx`.
    pub fn submit(&self, idx: usize) -> Result<Request, String> {
        let form_id = self.fields[idx].form.ok_or(t().content.field_without_form)?;
        let form = self.html.tree.get(form_id).ok_or(t().content.form_not_found)?;
        let button = if self.fields[idx].kind == Kind::Submit {
            Some(idx)
        } else {
            self.fields.iter().position(|f| f.form == Some(form_id) && f.kind == Kind::Submit && !f.disabled)
        };
        let button_node = button.and_then(|b| self.html.tree.get(self.fields[b].node));
        let setting = |on_button: &str, on_form: &str| {
            button_node.and_then(|b| attr(b, on_button)).or_else(|| attr(form, on_form)).unwrap_or("")
        };

        let mut data = Vec::new();
        for (i, f) in self.fields.iter().enumerate() {
            if f.form != Some(form_id) || f.disabled || f.name.is_empty() {
                continue;
            }
            let value = match &f.kind {
                Kind::Submit if Some(i) != button => continue,
                Kind::Checkbox | Kind::Radio if !f.checked => continue,
                Kind::Select(options) => match options.get(f.selected) {
                    Some((value, _)) => value.clone(),
                    None => continue,
                },
                Kind::TextArea => f.value.replace('\n', "\r\n"),
                _ => f.value.clone(),
            };
            data.push((f.name.clone(), value));
        }

        let action = setting("formaction", "action").trim();
        let mut url = if action.is_empty() { self.url.clone() } else { self.resolve(action).ok_or(t().content.invalid_form_address)? };
        url.set_fragment(None);
        if setting("formmethod", "method").eq_ignore_ascii_case("post") {
            if setting("formenctype", "enctype").eq_ignore_ascii_case("multipart/form-data") {
                return Err(t().content.no_uploads.into());
            }
            return Ok(Request { url, post: Some(data), js: false });
        }
        url.set_query(None);
        if !data.is_empty() {
            url.query_pairs_mut().extend_pairs(&data);
        }
        Ok(Request::get(url))
    }
}

fn rename_noscript(html: &str) -> String {
    let lower = html.to_ascii_lowercase();
    let mut out = String::with_capacity(html.len() + 64);
    let mut last = 0;
    for (at, m) in lower.match_indices("noscript") {
        if lower[..at].ends_with('<') || lower[..at].ends_with("</") {
            out.push_str(&html[last..at]);
            out.push_str("x-noscript");
            last = at + m.len();
        }
    }
    out.push_str(&html[last..]);
    out
}

fn collect_fields(html: &Html) -> Vec<Field> {
    let root = html.tree.root();
    let mut fields = Vec::new();
    for node in root.descendants() {
        let kind_attr = attr(node, "type").unwrap_or("").to_ascii_lowercase();
        let value = attr(node, "value");
        let mut label = String::new();
        let mut text = value.unwrap_or("").to_string();
        let mut selected = 0;
        let kind = match tag(node) {
            "input" => match kind_attr.as_str() {
                "hidden" => Kind::Hidden,
                "password" => Kind::Password,
                "checkbox" | "radio" => {
                    text = value.unwrap_or("on").to_string();
                    if kind_attr == "radio" { Kind::Radio } else { Kind::Checkbox }
                }
                "submit" | "image" => {
                    let named = [value, attr(node, "alt"), attr(node, "title"), attr(node, "aria-label")];
                    label = named.into_iter().flatten().find(|l| !l.trim().is_empty()).unwrap_or(t().content.submit).to_string();
                    Kind::Submit
                }
                "button" | "reset" | "file" => continue,
                _ => Kind::Text,
            },
            "button" if matches!(kind_attr.as_str(), "" | "submit") => {
                label = text_of(node);
                if label.is_empty() {
                    label = attr(node, "aria-label").or(attr(node, "title")).unwrap_or(t().content.submit).to_string();
                }
                Kind::Submit
            }
            "textarea" => {
                text = node.descendants().filter_map(|n| n.value().as_text().map(|t| t.to_string())).collect();
                Kind::TextArea
            }
            "select" => {
                let mut options = Vec::new();
                for o in node.descendants().filter(|n| tag(*n) == "option") {
                    if attr(o, "selected").is_some() {
                        selected = options.len();
                    }
                    let text = clean(&text_of(o));
                    options.push((attr(o, "value").map_or_else(|| text.clone(), str::to_string), text));
                }
                Kind::Select(options)
            }
            _ => continue,
        };
        if label.is_empty() {
            label = attr(node, "placeholder").or(attr(node, "aria-label")).unwrap_or("").to_string();
        }
        let form = match attr(node, "form") {
            Some(id) => root.descendants().find(|n| tag(*n) == "form" && attr(*n, "id") == Some(id)),
            None => node.ancestors().find(|n| tag(*n) == "form"),
        };
        fields.push(Field {
            node: node.id(),
            form: form.map(|f| f.id()),
            name: attr(node, "name").unwrap_or("").to_string(),
            value: text,
            label: clean(&label),
            checked: attr(node, "checked").is_some(),
            selected,
            disabled: attr(node, "disabled").is_some(),
            size: attr(node, "size").and_then(|s| s.parse().ok()).unwrap_or(24).clamp(3, 60),
            kind,
        });
    }
    fields
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn page(html: &str) -> Page {
        let url = Url::parse("https://example.com/dir/p?old=1").unwrap();
        Page::new(Request::get(url.clone()), Response { url, status: 200, html: html.into(), pdf: None })
    }

    #[test]
    fn get_form() {
        let mut p = page(
            r#"<form action="/s"><input name=q value="a b"><input type=hidden name=h value=1>
            <input type=checkbox name=c><input type=checkbox name=d checked><input name=x disabled value=1>
            <select name=s><option value=1>A<option selected>B</select>
            <button name=go value=1>Jdi</button><button name=other value=2>Ne</button></form>"#,
        );
        assert_eq!(p.submit(0).unwrap().url.as_str(), "https://example.com/s?q=a+b&h=1&d=on&s=B&go=1");
        p.fields[0].value = "ž&".into();
        let last = p.fields.len() - 1;
        assert_eq!(p.submit(last).unwrap().url.as_str(), "https://example.com/s?q=%C5%BE%26&h=1&d=on&s=B&other=2");
    }

    #[test]
    fn post_form_and_radio() {
        let mut p = page(
            r#"<form method=POST><input type=radio name=r value=1 checked><input type=radio name=r value=2>
            <textarea name=t>x
y</textarea></form>"#,
        );
        p.set_radio(1);
        let r = p.submit(0).unwrap();
        assert_eq!(r.url.as_str(), "https://example.com/dir/p?old=1");
        assert_eq!(r.post.unwrap(), [("r".into(), "2".into()), ("t".into(), "x\r\ny".into())]);
    }

    #[test]
    fn multipart_is_refused() {
        assert!(page("<form method=post enctype=multipart/form-data><input name=a></form>").submit(0).is_err());
    }

    #[test]
    fn resolves_links() {
        let p = page("<base href='/x/'><title> A\n B\u{1b}[31m</title>");
        assert_eq!(p.title, "A B[31m");
        assert_eq!(p.resolve("y").unwrap().as_str(), "https://example.com/x/y");
        assert_eq!(page("<svg><title>Ikona</title></svg><title>Web</title>").title, "Web");
        assert_eq!(page("<svg><title>Ikona</title></svg>").title, "");
        let ddg = "//duckduckgo.com/l/?uddg=https%3A%2F%2Frust-lang.org%2F&rut=1";
        assert_eq!(p.resolve(ddg).unwrap().as_str(), "https://rust-lang.org/");
    }
}
