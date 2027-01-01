//! Záložky v textovém souboru: na každém řádku adresa, tabulátor a název.

use std::io;
use std::path::{Path, PathBuf};

use crate::pages::escape;
use crate::storage;
use crate::texts::t;

pub struct Bookmarks {
    path: Option<PathBuf>,
    list: Vec<(String, String)>,
}

impl Bookmarks {
    /// Načte záložky z disku. Druhá hodnota je případné varování pro uživatele.
    pub fn load(path: Option<PathBuf>) -> (Self, Option<String>) {
        let (list, warning) = match path.as_deref().map_or_else(|| Ok(Vec::new()), Self::read) {
            Ok(list) => (list, None),
            Err(e) => (Vec::new(), Some((t().storage.bookmarks_not_loaded)(&e))),
        };
        (Self { path, list }, warning)
    }

    fn read(path: &Path) -> io::Result<Vec<(String, String)>> {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
            Err(e) if e.kind() == io::ErrorKind::InvalidData => {
                return Err(io::Error::other(t().storage.bookmarks_not_utf8));
            }
            Err(e) => return Err(e),
        };
        let lines = text.lines().filter(|l| !l.trim().is_empty());
        let split = lines.map(|l| l.split_once('\t').unwrap_or((l, "")));
        Ok(split.map(|(u, t)| (u.to_string(), t.to_string())).collect())
    }

    pub fn contains(&self, url: &str) -> bool {
        self.list.iter().any(|(u, _)| u == url)
    }

    /// Adresy a názvy.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.list.iter().map(|(u, t)| (u.as_str(), t.as_str()))
    }

    /// Přidá, nebo odebere záložku. Mění čerstvě načtený soubor, takže změny jiných spuštěných Pavouků zachová.
    pub fn toggle(&mut self, url: &str, title: &str) -> io::Result<bool> {
        let path = self.path.as_ref().ok_or_else(|| io::Error::other(t().storage.no_home_reason))?;
        // Rozhoduje to, co uživatel vidí v záhlaví.
        let add = !self.contains(url);
        let _lock = storage::lock(path)?;
        // Vadný soubor se nepřepisuje, ať se dá zachránit.
        let mut list = Self::read(path)?;
        list.retain(|(u, _)| u != url);
        if add {
            list.push((url.to_string(), title.to_string()));
        }
        let text: String = list.iter().map(|(u, t)| format!("{u}\t{t}\n")).collect();
        storage::replace(path, text.as_bytes())?;
        self.list = list;
        Ok(add)
    }

    pub fn html(&self) -> String {
        if self.list.is_empty() {
            return format!("<p>{}</p>", t().pages.no_bookmarks);
        }
        let items: String = self
            .list
            .iter()
            .map(|(u, t)| format!("<li><a href=\"{}\">{}</a></li>", escape(u), escape(if t.is_empty() { u } else { t })))
            .collect();
        format!("<ul>{items}</ul>")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bookmarks_survive_other_instances_and_damage() {
        let dir = std::env::temp_dir().join(format!("pavouk-test-bookmarks-{}", std::process::id()));
        let path = dir.join("bookmarks.tsv");
        let load = || Bookmarks::load(Some(path.clone()));
        let saved = || std::fs::read_to_string(&path).unwrap();

        let ((mut a, warning), (mut b, _)) = (load(), load());
        assert_eq!(warning, None);
        assert!(a.toggle("https://a.cz/", "A").unwrap());
        assert!(b.toggle("https://b.cz/", "B").unwrap());
        assert_eq!(saved(), "https://a.cz/\tA\nhttps://b.cz/\tB\n");
        assert!(!a.toggle("https://a.cz/", "A").unwrap());
        assert_eq!(saved(), "https://b.cz/\tB\n");
        assert!(a.contains("https://b.cz/"));

        let damaged = b"https://b.cz/\tB\nhttps://c.cz/\t\xe1\n";
        std::fs::write(&path, damaged).unwrap();
        let (mut c, warning) = load();
        assert!(warning.is_some());
        assert!(c.toggle("https://d.cz/", "D").is_err() && a.toggle("https://d.cz/", "D").is_err());
        assert_eq!(std::fs::read(&path).unwrap(), damaged);
        // Po opravě souboru jde ukládat i bez nového spuštění.
        std::fs::write(&path, "https://b.cz/\tB\n").unwrap();
        assert!(c.toggle("https://d.cz/", "D").unwrap());
        assert_eq!(saved(), "https://b.cz/\tB\nhttps://d.cz/\tD\n");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
