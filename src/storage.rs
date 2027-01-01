//! Soubory programu na disku: kde leží a jak se bezpečně zapisují.

use std::fs::{self, File, TryLockError};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use directories::{ProjectDirs, UserDirs};

use crate::platform;

/// Složky pro data, nastavení a dočasné soubory. `None`, když systém nezná domovský adresář.
pub fn dirs() -> Option<ProjectDirs> {
    ProjectDirs::from("", "", "pavouk")
}

/// Soubory, ve kterých si program pamatuje data mezi spuštěními. `None` znamená, že je není kam uložit.
#[derive(Default)]
pub struct Paths {
    pub bookmarks: Option<PathBuf>,
    pub cookies: Option<PathBuf>,
    pub settings: Option<PathBuf>,
    /// Složka pro stažené soubory, dokud si uživatel nevybere jinou.
    pub downloads: Option<PathBuf>,
    /// Otevřené panely.
    pub session: Option<PathBuf>,
    pub history: Option<PathBuf>,
}

impl Paths {
    pub fn of_user() -> Self {
        let Some(dirs) = dirs() else { return Self::default() };
        Self {
            bookmarks: Some(dirs.data_dir().join("bookmarks.tsv")),
            cookies: Some(dirs.data_dir().join("cookies.json")),
            settings: Some(dirs.config_dir().join("settings.json")),
            downloads: downloads(),
            session: Some(dirs.data_dir().join("session.json")),
            history: Some(dirs.data_dir().join("history.tsv")),
        }
    }
}

/// Složka, kam systém ukládá stažené soubory. Na Linuxu nemusí být nastavená.
fn downloads() -> Option<PathBuf> {
    let user = UserDirs::new()?;
    Some(user.download_dir().map_or_else(|| user.home_dir().join("Downloads"), Path::to_path_buf))
}

fn home() -> Option<PathBuf> {
    UserDirs::new().map(|user| user.home_dir().to_path_buf())
}

/// Cesta pro uživatele, domovskou složku zkrátí na `~`.
pub fn display(path: &Path) -> String {
    match home().and_then(|home| path.strip_prefix(home).ok().map(Path::to_path_buf)) {
        Some(rest) if rest.as_os_str().is_empty() => "~".into(),
        Some(rest) => Path::new("~").join(rest).display().to_string(),
        None => path.display().to_string(),
    }
}

/// Složka zadaná celou cestou nebo cestou od `~`. Jiná by závisela na tom, odkud se Pavouk spustil.
pub fn parse_dir(text: &str) -> Option<PathBuf> {
    let path = match Path::new(text).strip_prefix("~") {
        Ok(rest) => home()?.join(rest),
        Err(_) => PathBuf::from(text),
    };
    // Složení z částí odstraní lomítko na konci.
    path.is_absolute().then(|| path.components().collect())
}

/// Zámek proti souběžnému zápisu; uvolní se zavřením souboru.
pub fn lock(path: &Path) -> io::Result<File> {
    let file = lock_file(path)?;
    file.lock()?;
    Ok(file)
}

/// Totéž bez čekání: `None`, když zámek drží jiný Pavouk.
pub fn try_lock(path: &Path) -> io::Result<Option<File>> {
    let file = lock_file(path)?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(e)) => Err(e),
    }
}

fn lock_file(path: &Path) -> io::Result<File> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    platform::private_file(&path.with_extension("lock"))
}

/// Nahradí celý soubor najednou, takže po pádu nezůstane napůl zapsaný.
/// Cookies fungují jako hesla, takže ho smí číst jen vlastník.
pub fn replace(path: &Path, data: &[u8]) -> io::Result<()> {
    let tmp = path.with_extension("tmp");
    platform::private_file(&tmp)?.write_all(data)?;
    fs::rename(&tmp, path)
}

/// Smaže složky pojmenované číslem procesu, které zbyly po násilně ukončeném Pavoukovi.
pub fn remove_stale(cache: &Path, prefix: &str) {
    for entry in fs::read_dir(cache).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let pid = name.to_str().and_then(|n| n.strip_prefix(prefix)).and_then(|p| p.parse::<i32>().ok());
        if pid.is_some_and(|pid| !platform::process_exists(pid)) {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use std::process::{Command, Stdio};

    use super::*;

    #[test]
    fn shortens_home() {
        let home = home().unwrap();
        let (nested, outside) = if cfg!(windows) { (r"~\a\b", r"C:\a") } else { ("~/a/b", "/a") };
        for (path, text) in [(home.join("a").join("b"), nested), (home, "~"), (outside.into(), outside)] {
            assert_eq!(display(&path), text);
            assert_eq!(parse_dir(&format!("{text}/")), Some(path));
        }
        assert_eq!((parse_dir("a/b"), parse_dir("~a")), (None, None));
    }

    #[test]
    fn removes_only_stale_profiles() {
        // Program s testy, který jen vypíše jejich seznam a skončí.
        let mut child = Command::new(std::env::current_exe().unwrap()).arg("--list").stdout(Stdio::null()).spawn().unwrap();
        let dead = child.id();
        child.wait().unwrap();

        let cache = std::env::temp_dir().join(format!("pavouk-test-profiles-{}", std::process::id()));
        let running = cache.join(format!("firefox-{}", std::process::id()));
        let stale = cache.join(format!("firefox-{dead}"));
        std::fs::create_dir_all(&running).unwrap();
        std::fs::create_dir_all(&stale).unwrap();

        remove_stale(&cache, "firefox-");
        let result = (running.exists(), stale.exists());
        std::fs::remove_dir_all(&cache).unwrap();
        assert_eq!(result, (true, false));
    }
}
