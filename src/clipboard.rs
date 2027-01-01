//! Kopírování do schránky systému.

use std::io::{self, Write};
#[cfg(not(windows))]
use std::process::{Command, Stdio};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;

#[cfg(windows)]
use crate::platform;

/// Programy, které naplní schránku textem ze standardního vstupu. Použije se první funkční.
#[cfg(not(windows))]
const PROGRAMS: &[(&str, &[&str])] = if cfg!(target_os = "macos") {
    &[("pbcopy", &[])]
} else {
    &[("wl-copy", &[]), ("xclip", &["-selection", "clipboard"]), ("xsel", &["--clipboard", "--input"])]
};

/// Zkopíruje text do schránky. Vrací `false`, když o to jen požádal terminál, který výsledek neoznámí.
pub fn copy(text: &str) -> io::Result<bool> {
    // Přes SSH by se naplnila schránka vzdáleného počítače, k té uživatele dovede jen terminál.
    let remote = ["SSH_CONNECTION", "SSH_TTY"].iter().any(|name| std::env::var_os(name).is_some());
    if !remote && copy_here(text) {
        return Ok(true);
    }
    let mut out = io::stdout();
    out.write_all(request(text).as_bytes())?;
    out.flush()?;
    Ok(false)
}

/// Naplní schránku tohohle počítače.
#[cfg(not(windows))]
fn copy_here(text: &str) -> bool {
    PROGRAMS.iter().any(|(name, args)| pipe(name, args, text).unwrap_or(false))
}

#[cfg(windows)]
fn copy_here(text: &str) -> bool {
    platform::set_clipboard(text).is_ok()
}

#[cfg(not(windows))]
fn pipe(name: &str, args: &[&str], text: &str) -> io::Result<bool> {
    let mut child =
        Command::new(name).args(args).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
    // Vstup se musí zavřít dřív, než se začne čekat na konec.
    let written = child.stdin.take().map_or(Ok(()), |mut input| input.write_all(text.as_bytes()));
    Ok(child.wait()?.success() && written.is_ok())
}

/// Žádost pro terminál (OSC 52).
fn request(text: &str) -> String {
    format!("\x1b]52;c;{}\x07", STANDARD.encode(text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asks_terminal_in_base64() {
        assert_eq!(request("https://a.cz/"), "\x1b]52;c;aHR0cHM6Ly9hLmN6Lw==\x07");
    }

    #[test]
    #[cfg(not(windows))]
    fn reports_program_result() {
        assert!(pipe("cat", &[], "text").unwrap());
        assert!(!pipe("false", &[], "text").unwrap());
        assert!(pipe("pavouk-takovy-program-neni", &[], "text").is_err());
    }
}
