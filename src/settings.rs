//! Trvalá nastavení, která se mění v nabídce.

use std::io;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use crate::engines::Engines;
use crate::storage;
use crate::texts::t;

/// Řádky nabídky nastavení. Většina má pár možností, označují se pořadím.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Setting {
    Images,
    Wide,
    Reader,
    /// Světlý, nebo tmavý vzhled.
    Theme,
    /// Video skládat vždy ze znaků, i když terminál hlásí, že umí víc.
    TextVideo,
    /// Po spuštění otevřít panely z minula.
    RestoreTabs,
    /// Jak dlouho se uchovává historie.
    History,
    /// Ne nastavení, ale řádek, který historii smaže.
    ClearHistory,
    /// Složka pro stažené soubory. Nemá možnosti, píše se.
    DownloadDir,
    /// Vyhledávače a jejich zkratky. Upravují se ve vlastním okně.
    SearchEngines,
    /// Jazyk rozhraní.
    Language,
}

impl Setting {
    /// Pořadí v nabídce.
    pub const ALL: [Self; 11] = [
        Self::Images,
        Self::Wide,
        Self::Reader,
        Self::Theme,
        Self::TextVideo,
        Self::RestoreTabs,
        Self::History,
        Self::ClearHistory,
        Self::DownloadDir,
        Self::SearchEngines,
        Self::Language,
    ];

    pub fn position(self) -> usize {
        Self::ALL.iter().position(|s| *s == self).unwrap_or(0)
    }

    /// Jméno v souboru.
    fn key(self) -> &'static str {
        match self {
            Self::Images => "images",
            Self::Wide => "wide",
            Self::Reader => "reader",
            Self::Theme => "theme",
            Self::TextVideo => "text_video",
            Self::RestoreTabs => "restore_tabs",
            Self::History => "history",
            Self::ClearHistory => "clear_history",
            Self::DownloadDir => "download_dir",
            Self::SearchEngines => "search_engines",
            Self::Language => "language",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Images => t().settings.images.label,
            Self::Wide => t().settings.wide.label,
            Self::Reader => t().settings.reader.label,
            Self::Theme => t().settings.theme.label,
            Self::TextVideo => t().settings.text_video.label,
            Self::RestoreTabs => t().settings.restore_tabs.label,
            Self::History => t().settings.history.label,
            Self::ClearHistory => t().settings.clear_history,
            Self::DownloadDir => t().settings.download_dir,
            Self::SearchEngines => t().engines.title,
            Self::Language => t().settings.language.label,
        }
    }

    /// Možnosti v pořadí, v jakém se přepínají: hodnota v souboru a popis. První je výchozí.
    fn choices(self) -> Vec<(Value, &'static str)> {
        let texts = &t().settings;
        let (values, labels): (Vec<Value>, &[&str]) = match self {
            // Pořadí odpovídá `Show`.
            Self::Images => (vec![true.into(), "text".into(), false.into()], &texts.images.values),
            Self::Wide => (vec![false.into(), true.into()], &texts.wide.values),
            Self::Reader => (vec![false.into(), true.into()], &texts.reader.values),
            // Pořadí odpovídá `Appearance`.
            Self::Theme => (vec!["auto".into(), "dark".into(), "light".into()], &texts.theme.values),
            Self::TextVideo => (vec![false.into(), true.into()], &texts.text_video.values),
            Self::RestoreTabs => (vec![false.into(), true.into()], &texts.restore_tabs.values),
            // Pořadí odpovídá `Keep`.
            Self::History => (vec!["year".into(), "month".into(), false.into(), "forever".into()], &texts.history.values),
            Self::ClearHistory | Self::DownloadDir | Self::SearchEngines => (Vec::new(), &[]),
            // Pořadí odpovídá `texts::choose`.
            Self::Language => (vec!["auto".into(), "cs".into(), "en".into()], &texts.language.values),
        };
        values.into_iter().zip(labels.iter().copied()).collect()
    }

    pub fn count(self) -> usize {
        self.choices().len()
    }

    /// Popis možnosti.
    pub fn value(self, choice: usize) -> &'static str {
        self.choices()[choice].1
    }

    /// Klávesy, které totéž přepnou přímo na stránce.
    pub fn shortcut(self) -> Option<&'static str> {
        match self {
            Self::Images => Some("zi"),
            Self::Wide => Some("zw"),
            Self::Reader => Some("zr"),
            Self::Theme => Some("zt"),
            _ => None,
        }
    }
}

pub struct Settings {
    path: Option<PathBuf>,
    saved: Map<String, Value>,
}

impl Settings {
    /// Načte nastavení z disku. Druhá hodnota je případné varování pro uživatele.
    pub fn load(path: Option<PathBuf>) -> (Self, Option<String>) {
        let (saved, warning) = match path.as_deref().map_or_else(|| Ok(Map::new()), read) {
            Ok(saved) => (saved, None),
            Err(e) => (Map::new(), Some((t().storage.settings_not_loaded)(&e))),
        };
        (Self { path, saved }, warning)
    }

    /// Uložená možnost. Místo neznámé hodnoty platí výchozí.
    pub fn get(&self, setting: Setting) -> usize {
        let saved = self.saved.get(setting.key());
        setting.choices().iter().position(|(value, _)| Some(value) == saved).unwrap_or(0)
    }

    /// Uloží jednu možnost. Mění čerstvě načtený soubor, takže změny jiných spuštěných Pavouků zachová.
    pub fn set(&mut self, setting: Setting, choice: usize) -> io::Result<()> {
        self.write(setting, Some(setting.choices()[choice].0.clone()))
    }

    /// Uložená složka pro stažené soubory.
    pub fn download_dir(&self) -> Option<PathBuf> {
        let saved = self.saved.get(Setting::DownloadDir.key())?.as_str()?;
        Some(PathBuf::from(saved)).filter(|path| path.is_absolute())
    }

    /// Uloží složku pro stažené soubory, `None` vrátí výchozí.
    pub fn set_download_dir(&mut self, dir: Option<&Path>) -> io::Result<()> {
        self.write(Setting::DownloadDir, dir.map(|path| path.to_string_lossy().into()))
    }

    pub fn engines(&self) -> Engines {
        Engines::from_json(self.saved.get(Setting::SearchEngines.key()))
    }

    /// Změní seznam vyhledávačů.
    pub fn change_engines(&mut self, change: impl FnOnce(&mut Engines)) -> io::Result<()> {
        let key = Setting::SearchEngines.key();
        self.edit(|saved| {
            let mut engines = Engines::from_json(saved.get(key));
            change(&mut engines);
            saved.insert(key.into(), engines.to_json());
        })
    }

    fn write(&mut self, setting: Setting, value: Option<Value>) -> io::Result<()> {
        self.edit(|saved| {
            match value {
                Some(value) => saved.insert(setting.key().into(), value),
                None => saved.remove(setting.key()),
            };
        })
    }

    fn edit(&mut self, change: impl FnOnce(&mut Map<String, Value>)) -> io::Result<()> {
        let path = self.path.as_ref().ok_or_else(|| io::Error::other(t().storage.no_home_reason))?;
        let _lock = storage::lock(path)?;
        // Vadný soubor se nepřepisuje, ať se dá zachránit.
        let mut saved = read(path)?;
        change(&mut saved);
        storage::replace(path, &serde_json::to_vec_pretty(&saved)?)?;
        self.saved = saved;
        Ok(())
    }
}

fn read(path: &Path) -> io::Result<Map<String, Value>> {
    match std::fs::read_to_string(path) {
        Ok(text) if text.trim().is_empty() => Ok(Map::new()),
        Ok(text) => serde_json::from_str(&text).map_err(|e| io::Error::other((t().storage.settings_damaged)(&e))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Map::new()),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_survive_other_instances_and_damage() {
        let dir = std::env::temp_dir().join(format!("pavouk-test-settings-{}", std::process::id()));
        let path = dir.join("settings.json");
        let load = || Settings::load(Some(path.clone()));
        let values = || Setting::ALL.map(|s| load().0.get(s));

        let ((mut a, warning), (mut b, _)) = (load(), load());
        assert_eq!(warning, None);
        assert_eq!(values(), [0; 11]);
        a.set(Setting::TextVideo, 1).unwrap();
        b.set(Setting::Images, 2).unwrap();
        assert_eq!(values(), [2, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0]);
        b.set(Setting::Images, 1).unwrap();
        assert_eq!(values(), [1, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0]);

        // Neznámé klíče mohla uložit novější verze.
        std::fs::write(&path, r#"{"nove": 1, "images": false, "wide": "ano", "reader": true, "language": "en"}"#).unwrap();
        assert_eq!(values(), [2, 0, 1, 0, 0, 0, 0, 0, 0, 0, 2]);
        a.set(Setting::Reader, 0).unwrap();
        assert!(std::fs::read_to_string(&path).unwrap().contains("nove"));

        assert_eq!(a.download_dir(), None);
        let chosen = Path::new(if cfg!(windows) { r"C:\data\žluté" } else { "/data/žluté" });
        a.set_download_dir(Some(chosen)).unwrap();
        assert_eq!(load().0.download_dir().as_deref(), Some(chosen));
        a.set_download_dir(None).unwrap();
        assert_eq!(load().0.download_dir(), None);

        // Změna vychází z toho, co mezitím uložil jiný Pavouk.
        a.change_engines(|e| e.remove("sz")).unwrap();
        b.change_engines(|e| e.make_default("w")).unwrap();
        let keywords: Vec<_> = load().0.engines().list().iter().map(|e| e.keyword.clone()).collect();
        assert_eq!(keywords, ["w", "d", "br", "gh"]);

        std::fs::write(&path, "nesmysl").unwrap();
        assert!(load().1.is_some());
        assert!(a.set(Setting::Wide, 1).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "nesmysl");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
