//! Vyhledávače a jejich zkratky, třeba `w Gravelix` pro Wikipedii.

use serde_json::{Value, json};
use url::Url;
use url::form_urlencoded::byte_serialize;

use crate::texts::{self, t};

/// Místo v adrese pro hledaný výraz.
const TERM: &str = "%s";
/// Místo v adrese pro jazyk rozhraní.
const LANGUAGE: &str = "%l";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Engine {
    /// Zkratka, která se píše před hledaný výraz.
    pub keyword: String,
    pub name: String,
    /// Adresa výsledků s místy pro výraz a jazyk.
    pub url: String,
}

impl Engine {
    pub fn search(&self, term: &str) -> Option<Url> {
        // Mezera jako `%20` platí kdekoli v adrese, plus jen za otazníkem.
        let term = byte_serialize(term.as_bytes()).collect::<String>().replace('+', "%20");
        let url = self.url.replace(LANGUAGE, texts::code()).replace(TERM, &term);
        Url::parse(&url).ok().filter(|u| matches!(u.scheme(), "http" | "https"))
    }

    /// Adresa od uživatele, pokud se přes ni dá hledat. `https://` si může odpustit.
    pub fn parse_url(text: &str) -> Option<String> {
        let text = text.trim();
        let url = if text.contains("://") { text.to_string() } else { format!("https://{text}") };
        let engine = Self { url, ..Self::default() };
        // Mezera odhalí výraz na místě, kam nepatří, například v názvu serveru.
        (engine.url.contains(TERM) && engine.search("a b").is_some()).then_some(engine.url)
    }

    pub fn is_keyword(text: &str) -> bool {
        !text.is_empty() && !text.contains(char::is_whitespace)
    }

    fn from_json(value: &Value) -> Option<Self> {
        let text = |key| value.get(key)?.as_str().map(str::to_string);
        let engine = Self { keyword: text("keyword")?, name: text("name")?, url: Self::parse_url(&text("url")?)? };
        Self::is_keyword(&engine.keyword).then_some(engine)
    }
}

/// Seznam vyhledávačů, nikdy prázdný. První je výchozí.
#[derive(Clone, Debug, PartialEq)]
pub struct Engines(Vec<Engine>);

impl Default for Engines {
    /// Vyhledávače, které fungují bez JavaScriptu.
    fn default() -> Self {
        let list = [
            ("d", "DuckDuckGo", "https://html.duckduckgo.com/html/?q=%s"),
            ("w", t().engines.wikipedia, "https://%l.wikipedia.org/w/index.php?search=%s"),
            ("sz", "Seznam", "https://search.seznam.cz/?q=%s"),
            ("br", "Brave", "https://search.brave.com/search?q=%s"),
            ("gh", "GitHub", "https://github.com/search?q=%s&type=repositories"),
        ];
        Self(list.map(|(keyword, name, url)| Engine { keyword: keyword.into(), name: name.into(), url: url.into() }).into())
    }
}

impl Engines {
    /// Uložený seznam. Vadné položky vynechá, a když žádná nezbude, platí výchozí.
    pub fn from_json(value: Option<&Value>) -> Self {
        let saved = value.and_then(Value::as_array).into_iter().flatten();
        let list: Vec<_> = saved.filter_map(Engine::from_json).collect();
        if list.is_empty() { Self::default() } else { Self(list) }
    }

    pub fn to_json(&self) -> Value {
        self.0.iter().map(|e| json!({ "keyword": e.keyword, "name": e.name, "url": e.url })).collect()
    }

    pub fn list(&self) -> &[Engine] {
        &self.0
    }

    pub fn position(&self, keyword: &str) -> Option<usize> {
        self.0.iter().position(|e| e.keyword == keyword)
    }

    /// Výraz se zkratkou na začátku. Samotná zkratka je obyčejný výraz.
    pub fn shortcut(&self, text: &str) -> Option<Url> {
        let (keyword, term) = text.trim().split_once(char::is_whitespace)?;
        self.0[self.position(keyword)?].search(term.trim())
    }

    /// Vyhledá výraz podle zkratky, jinak výchozím vyhledávačem.
    pub fn search(&self, text: &str) -> Option<Url> {
        let text = text.trim();
        if text.is_empty() {
            return None;
        }
        self.shortcut(text).or_else(|| self.0[0].search(text))
    }

    /// Nahradí vyhledávač se zkratkou `old`, jinak přidá nový na konec.
    pub fn put(&mut self, old: Option<&str>, engine: Engine) {
        let at = old.and_then(|keyword| self.position(keyword));
        // Stejnou zkratku mohl mezitím přidat jiný spuštěný Pavouk.
        let taken = self.position(&engine.keyword).filter(|i| Some(*i) != at);
        match at {
            Some(at) => self.0[at] = engine,
            None => self.0.push(engine),
        }
        if let Some(taken) = taken {
            self.0.remove(taken);
        }
    }

    /// Poslední vyhledávač zůstane, bez něj by nebylo čím hledat.
    pub fn remove(&mut self, keyword: &str) {
        if self.0.len() > 1 {
            self.0.retain(|e| e.keyword != keyword);
        }
    }

    pub fn make_default(&mut self, keyword: &str) {
        if let Some(at) = self.position(keyword) {
            self.0[..=at].rotate_right(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn engine(keyword: &str, url: &str) -> Engine {
        Engine { keyword: keyword.into(), name: keyword.to_uppercase(), url: url.into() }
    }

    fn keywords(engines: &Engines) -> String {
        engines.0.iter().map(|e| e.keyword.as_str()).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn searches_by_keyword() {
        let engines = Engines::default();
        let search = |text: &str| engines.search(text).map(String::from).unwrap_or_default();
        assert_eq!(search("w Gravelix"), "https://cs.wikipedia.org/w/index.php?search=Gravelix");
        assert_eq!(search("  gh   a+b %s &c "), "https://github.com/search?q=a%2Bb%20%25s%20%26c&type=repositories");
        // Samotná nebo neznámá zkratka je součástí výrazu.
        for (text, term) in [("w", "w"), ("w ", "w"), ("W a", "W%20a"), ("x kůň", "x%20k%C5%AF%C5%88")] {
            assert_eq!(search(text), format!("https://html.duckduckgo.com/html/?q={term}"));
            assert_eq!(engines.shortcut(text), None);
        }
        assert_eq!(engines.search(" "), None);
        texts::choose(2);
        assert!(search("w x").starts_with("https://en.wikipedia.org/"));
    }

    #[test]
    fn checks_address() {
        assert_eq!(Engine::parse_url(" a.cz/%l/%s ").unwrap(), "https://a.cz/%l/%s");
        assert_eq!(Engine::parse_url("http://localhost:80/?q=%s").unwrap(), "http://localhost:80/?q=%s");
        for url in ["", "%s", "https://a.cz/", "https://%s.a.cz/", "file:///%s", "about:%s"] {
            assert_eq!(Engine::parse_url(url), None, "{url}");
        }
    }

    #[test]
    fn edits_list() {
        let mut engines = Engines(vec![engine("a", "https://a.cz/%s"), engine("b", "https://b.cz/%s")]);
        engines.put(None, engine("c", "https://c.cz/%s"));
        engines.make_default("c");
        assert_eq!(keywords(&engines), "c a b");
        engines.put(Some("a"), engine("x", "https://x.cz/%s"));
        assert_eq!(keywords(&engines), "c x b");
        engines.put(Some("x"), engine("c", "https://d.cz/%s"));
        assert_eq!((keywords(&engines).as_str(), engines.0[0].url.as_str()), ("c b", "https://d.cz/%s"));
        assert_eq!(Engines::from_json(Some(&engines.to_json())), engines);
        for keyword in ["c", "b", "b"] {
            engines.remove(keyword);
        }
        assert_eq!(keywords(&engines), "b");
    }

    #[test]
    fn skips_damaged_entries() {
        let saved = json!([1, { "keyword": "a b", "name": "", "url": "https://a.cz/%s" }, { "keyword": "a", "name": "A", "url": "a" },
            { "keyword": "b", "name": "B", "url": "https://b.cz/%s" }]);
        assert_eq!(keywords(&Engines::from_json(Some(&saved))), "b");
        for saved in [json!([]), json!("a"), json!([{}])] {
            assert_eq!(Engines::from_json(Some(&saved)), Engines::default());
        }
    }
}
