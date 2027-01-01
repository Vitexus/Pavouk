//! Otevřené panely uložené pro další spuštění.

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use url::Url;

use crate::page::clean;
use crate::storage;

/// Jak často se panely ukládají za běhu, aby se vrátily i po pádu nebo zavření terminálu.
const INTERVAL: Duration = Duration::from_secs(5);

/// Co se pamatuje o jednom panelu.
#[derive(Clone, Debug, PartialEq)]
pub struct SavedTab {
    pub url: Url,
    /// Název na lištu, dokud se stránka nenačte.
    pub title: String,
    /// Stránka načtená přes Firefox.
    pub js: bool,
    /// Řádek na horním okraji obrazovky a počet řádků celé stránky, při jiné šířce se místo přepočítá.
    pub line: usize,
    pub lines: usize,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SavedTabs {
    pub list: Vec<SavedTab>,
    pub current: usize,
}

/// Soubor s panely. Patří jedinému spuštěnému Pavoukovi, ostatní ho nečtou ani nepřepisují.
pub struct Session {
    path: PathBuf,
    /// Uvolní se i po pádu programu.
    lock: File,
    saved: Option<SavedTabs>,
    at: Instant,
}

impl Session {
    /// Zabere soubor pro sebe. `None`, když ho už používá jiný Pavouk.
    pub fn open(path: &Path) -> io::Result<Option<Self>> {
        let lock = storage::try_lock(path)?;
        Ok(lock.map(|lock| Self { path: path.to_path_buf(), lock, saved: None, at: Instant::now() }))
    }

    pub fn load(&self) -> io::Result<SavedTabs> {
        match std::fs::read(&self.path) {
            Ok(data) => Ok(parse(&serde_json::from_slice(&data)?)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(SavedTabs::default()),
            Err(e) => Err(e),
        }
    }

    /// Je čas na další průběžné uložení?
    pub fn is_due(&self) -> bool {
        self.at.elapsed() >= INTERVAL
    }

    /// Uloží panely, pokud se od minula změnily.
    pub fn save(&mut self, tabs: SavedTabs) -> io::Result<()> {
        self.at = Instant::now();
        if self.saved.as_ref() != Some(&tabs) {
            storage::replace(&self.path, &serde_json::to_vec_pretty(&to_json(&tabs))?)?;
            self.saved = Some(tabs);
        }
        Ok(())
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // Pouhé zavření nestačí: právě spouštěný program může mít na okamžik kopii otevřeného souboru.
        let _ = self.lock.unlock();
    }
}

/// Smaže uložené panely, pokud je zrovna nepoužívá jiný Pavouk.
pub fn forget(path: &Path) -> io::Result<()> {
    if !path.exists() {
        return Ok(());
    }
    // Zámek se drží, dokud soubor nezmizí.
    let session = Session::open(path)?;
    session.map_or(Ok(()), |session| std::fs::remove_file(&session.path))
}

fn to_json(tabs: &SavedTabs) -> Value {
    let tab = |t: &SavedTab| json!({"url": t.url.as_str(), "title": t.title, "js": t.js, "line": t.line, "lines": t.lines});
    json!({"current": tabs.current, "tabs": tabs.list.iter().map(tab).collect::<Vec<_>>()})
}

/// Co v souboru chybí nebo nedává smysl, to se přeskočí.
fn parse(json: &Value) -> SavedTabs {
    let number = |value: &Value| value.as_u64().unwrap_or(0) as usize;
    let tab = |tab: &Value| {
        let url = Url::parse(tab["url"].as_str()?).ok()?;
        matches!(url.scheme(), "http" | "https" | "file" | "about").then(|| SavedTab {
            url,
            title: clean(tab["title"].as_str().unwrap_or("")),
            js: tab["js"].as_bool().unwrap_or(false),
            line: number(&tab["line"]),
            lines: number(&tab["lines"]),
        })
    };
    let list: Vec<_> = json["tabs"].as_array().into_iter().flatten().filter_map(tab).collect();
    SavedTabs { current: number(&json["current"]).min(list.len().saturating_sub(1)), list }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn belongs_to_one_instance() {
        let dir = std::env::temp_dir().join(format!("pavouk-test-session-{}", std::process::id()));
        let path = dir.join("session.json");
        let mut session = Session::open(&path).unwrap().unwrap();
        assert_eq!(session.load().unwrap(), SavedTabs::default());
        let tab = |url: &str| SavedTab { url: Url::parse(url).unwrap(), title: "Žluťoučký".into(), js: true, line: 3, lines: 9 };
        let tabs = SavedTabs { list: vec![tab("https://a.cz/x#y"), tab("about:help")], current: 1 };
        session.save(tabs.clone()).unwrap();
        assert_eq!(session.load().unwrap(), tabs);

        assert!(Session::open(&path).unwrap().is_none());
        forget(&path).unwrap();
        assert!(path.exists(), "používá ho někdo jiný");
        drop(session);
        assert_eq!(Session::open(&path).unwrap().unwrap().load().unwrap(), tabs);
        forget(&path).unwrap();
        assert!(!path.exists());
        forget(&path).unwrap();

        std::fs::write(&path, "nesmysl").unwrap();
        assert!(Session::open(&path).unwrap().unwrap().load().is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn skips_nonsense() {
        let json = json!({"current": 7, "tabs": [{"url": "javascript:x"}, {"title": "x"}, 5, {"url": "http://a.cz", "title": "a\u{1b}b", "line": -1}]});
        let tabs = parse(&json);
        assert_eq!((tabs.current, tabs.list.len()), (0, 1));
        assert_eq!((tabs.list[0].title.as_str(), tabs.list[0].line), ("ab", 0));
        assert_eq!(parse(&json!([])), SavedTabs::default());
    }
}
