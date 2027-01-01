//! Trvalé cookies na disku.
//!
//! Ukládají se jen ty, kterým web nastavil platnost; ostatní mají podle normy skončit s programem.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::storage;
use crate::texts::t;

/// Cookies podle domény, cesty a jména.
type Map = BTreeMap<String, Value>;

pub struct Cookies {
    /// `None`, když se nemá ukládat.
    path: Option<PathBuf>,
    /// Stav při posledním uložení nebo načtení. Podle něj se pozná, co se změnilo tady.
    base: Map,
}

impl Cookies {
    /// Načte cookies z disku. Druhá hodnota je případné varování pro uživatele.
    pub fn load(path: Option<PathBuf>, agent: &ureq::Agent) -> (Self, Option<String>) {
        let Some(path) = path else {
            return (Self { path: None, base: Map::new() }, Some(t().storage.cookies_nowhere.into()));
        };
        let loaded = read(&path).and_then(|(text, base)| {
            if !text.is_empty() {
                agent.cookie_jar_lock().load_json(text.as_bytes()).map_err(io::Error::other)?;
            }
            Ok(base)
        });
        match loaded {
            Ok(base) => (Self { path: Some(path), base }, None),
            // Vadný soubor se nepřepisuje, ať se dá zachránit.
            Err(e) => {
                let warning = (t().storage.cookies_not_loaded)(&e);
                (Self { path: None, base: Map::new() }, Some(warning))
            }
        }
    }

    /// Zapíše na disk to, co se od minula změnilo. Změny jiných spuštěných Pavouků zachová.
    pub fn save(&mut self, agent: &ureq::Agent) -> io::Result<()> {
        let Some(path) = &self.path else { return Ok(()) };
        let mut json = Vec::new();
        agent.cookie_jar_lock().save_json(&mut json).map_err(io::Error::other)?;
        let current = parse(&json)?;
        if current == self.base {
            return Ok(());
        }
        let _lock = storage::lock(path)?;
        let mut disk = read(path)?.1;
        merge(&mut disk, &self.base, &current);
        write(path, &disk)?;
        self.base = current;
        Ok(())
    }

    pub fn clear(&mut self, agent: &ureq::Agent) -> io::Result<()> {
        agent.cookie_jar_lock().clear();
        self.base.clear();
        let Some(path) = &self.path else { return Ok(()) };
        let _lock = storage::lock(path)?;
        write(path, &Map::new())
    }
}

fn merge(disk: &mut Map, base: &Map, current: &Map) {
    disk.retain(|key, _| !base.contains_key(key) || current.contains_key(key));
    for (key, cookie) in current {
        if base.get(key) != Some(cookie) {
            disk.insert(key.clone(), cookie.clone());
        }
    }
}

fn parse(json: &[u8]) -> io::Result<Map> {
    let list: Vec<Value> = serde_json::from_slice(json)?;
    let key = |c: &Value| {
        let name = c["raw_cookie"].as_str().and_then(|r| r.split('=').next()).unwrap_or("");
        format!("{}\t{}\t{name}", c["domain"], c["path"][0])
    };
    Ok(list.into_iter().map(|c| (key(&c), c)).collect())
}

fn read(path: &Path) -> io::Result<(String, Map)> {
    match fs::read_to_string(path) {
        Ok(text) if text.trim().is_empty() => Ok((String::new(), Map::new())),
        Ok(text) => {
            let map = parse(text.as_bytes())?;
            Ok((text, map))
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok((String::new(), Map::new())),
        Err(e) => Err(e),
    }
}

fn write(path: &Path, cookies: &Map) -> io::Result<()> {
    storage::replace(path, &serde_json::to_vec(&cookies.values().collect::<Vec<_>>())?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ureq::http::Uri;

    fn set(agent: &ureq::Agent, cookie: &str) {
        let uri = Uri::from_static("https://example.com/");
        let cookie = ureq::Cookie::parse(cookie.to_string(), &uri).unwrap();
        // Prošlá cookie se vloží jako smazání té dosavadní.
        let _ = agent.cookie_jar_lock().insert(cookie, &uri);
    }

    fn names(path: &Path) -> Vec<String> {
        let agent = crate::net::agent();
        let (_, warning) = Cookies::load(Some(path.to_path_buf()), &agent);
        assert_eq!(warning, None);
        let mut names: Vec<_> = agent.cookie_jar_lock().iter().map(|c| c.name().to_string()).collect();
        names.sort();
        names
    }

    #[test]
    fn persists_and_merges_instances() {
        let dir = std::env::temp_dir().join(format!("pavouk-test-{}", std::process::id()));
        let path = dir.join("cookies.json");
        let (a, b) = (crate::net::agent(), crate::net::agent());
        set(&a, "stara=1; Max-Age=1000");
        set(&a, "relace=1");
        let mut in_a = Cookies::load(Some(path.clone()), &crate::net::agent()).0;
        in_a.save(&a).unwrap();
        assert_eq!(names(&path), ["stara"]);
        #[cfg(unix)]
        assert_eq!(std::os::unix::fs::PermissionsExt::mode(&fs::metadata(&path).unwrap().permissions()) & 0o777, 0o600);

        let mut in_b = Cookies::load(Some(path.clone()), &b).0;
        set(&b, "z_b=1; Max-Age=1000");
        in_b.save(&b).unwrap();
        set(&a, "z_a=1; Max-Age=1000");
        set(&a, "stara=; Max-Age=0");
        in_a.save(&a).unwrap();
        // Přidané v obou zůstanou, odhlášení v jednom se neztratí.
        assert_eq!(names(&path), ["z_a", "z_b"]);
        set(&b, "z_b=2; Max-Age=1000");
        in_b.save(&b).unwrap();
        assert_eq!(names(&path), ["z_a", "z_b"]);

        in_a.clear(&a).unwrap();
        assert!(names(&path).is_empty());

        fs::write(&path, "nesmysl").unwrap();
        let (mut broken, warning) = Cookies::load(Some(path.clone()), &a);
        assert!(warning.is_some());
        set(&a, "x=1; Max-Age=1000");
        broken.save(&a).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "nesmysl");
        fs::remove_dir_all(dir).unwrap();
    }
}
