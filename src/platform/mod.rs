//! Vše, co se mezi systémy liší: jazyk, práva souborů, procesy, signály a dotazy na terminál.

#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

use std::path::PathBuf;

#[cfg(unix)]
pub use unix::*;
#[cfg(windows)]
pub use windows::*;

/// Jazyk, který má uživatel nastavený v systému, například `cs-CZ`.
pub fn language() -> Option<String> {
    // Přednost mají proměnné prostředí i na macOS a Windows. `C` ale neznamená angličtinu, jen že jazyk nikdo nevybral.
    let mut variables = ["LC_ALL", "LC_MESSAGES", "LANG"].into_iter().filter_map(|name| std::env::var(name).ok());
    let chosen = |value: &String| !matches!(value.split('.').next(), Some("" | "C" | "POSIX"));
    variables.find(|v| !v.is_empty()).filter(chosen).or_else(sys_locale::get_locale)
}

/// Najde program ve složkách z `PATH`.
pub fn find_program(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    std::env::split_paths(&path).map(|dir| dir.join(&file)).find(|file| file.is_file())
}
