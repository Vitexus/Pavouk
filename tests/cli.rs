//! Zkouší hotový program z příkazové řádky.

use std::process::{Command, Output, Stdio};

/// Program v češtině a bez nastavení toho, kdo testy spouští. Na Windows se složka uživatele změnit nedá,
/// takže tam testy s češtinou projdou, jen když v Pavoukovi není uložený jiný jazyk.
fn command() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_pavouk"));
    command.env("HOME", env!("CARGO_TARGET_TMPDIR")).env_remove("XDG_CONFIG_HOME").env("LC_ALL", "cs_CZ.UTF-8");
    command
}

fn pavouk(args: &[&str]) -> Output {
    command().args(args).stdin(Stdio::null()).output().unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).unwrap()
}

#[test]
fn prints_version() {
    for switch in ["--version", "-V"] {
        let out = pavouk(&[switch]);
        assert!(out.status.success());
        assert_eq!(text(&out.stdout), format!("pavouk {}\n", env!("CARGO_PKG_VERSION")));
    }
}

#[test]
fn refuses_to_run_without_terminal() {
    let out = pavouk(&[]);
    assert_eq!(out.status.code(), Some(1));
    // Žádná panika a nic pro terminál v přesměrovaném výstupu.
    assert!(out.stdout.is_empty());
    assert!(text(&out.stderr).starts_with("Pavouk potřebuje terminál"), "{}", text(&out.stderr));
}

#[test]
fn checks_download_folder() {
    let error = |args: &[&str]| text(&pavouk(args).stderr);
    assert_eq!(error(&["--download-dir"]), "--download-dir potřebuje složku\n");
    assert_eq!(error(&["--download-dir", ""]), "--download-dir potřebuje složku\n");
    assert!(error(&["--download-dir", "Cargo.toml"]).ends_with("Cargo.toml není složka\n"));
    // Složka se vytvoří až při stažení.
    let missing = format!("{}/nova-slozka", env!("CARGO_TARGET_TMPDIR"));
    assert!(error(&["--download-dir", &missing]).starts_with("Pavouk potřebuje terminál"));
    assert!(!std::path::Path::new(&missing).exists());
}

#[test]
fn survives_closed_pipe() {
    for switch in ["--help", "--version", "--neznamy"] {
        let closed = || {
            let (reader, writer) = std::io::pipe().unwrap();
            drop(reader);
            writer
        };
        let mut command = command();
        let status = command.arg(switch).stdout(closed()).stderr(closed()).status().unwrap();
        // Panika by skončila kódem 101.
        assert_eq!(status.code(), Some((switch == "--neznamy") as i32), "{switch}");
    }
}

#[test]
#[cfg(unix)]
fn accepts_file_name_outside_utf8() {
    use std::os::unix::ffi::OsStrExt;

    let dir = std::env::temp_dir().join(format!("pavouk-test-bytes-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(std::ffi::OsStr::from_bytes(b"\xff.html"));
    // macOS takový soubor vytvořit nedovolí, pak má program jen srozumitelně skončit.
    let created = std::fs::write(&path, "<p>obsah</p>").is_ok();
    let out = command().arg("--dump").arg(&path).output().unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(out.status.code(), Some(!created as i32), "{}", text(&out.stderr));
    assert_eq!(text(&out.stdout), if created { "obsah\n" } else { "" });
}

#[test]
fn opens_file_from_current_folder() {
    let dir = std::env::temp_dir().join(format!("pavouk-test-cli-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("vnorena")).unwrap();
    std::fs::write(dir.join("moje stranka.html"), "<p>místní soubor</p>").unwrap();
    let dump = |folder: &str, args: &[&str]| {
        let mut command = command();
        text(&command.arg("--dump").args(args).current_dir(dir.join(folder)).output().unwrap().stdout)
    };
    let found = [
        dump("", &["moje stranka.html"]),
        dump("", &["moje", "stranka.html"]),
        dump("vnorena", &["../moje stranka.html"]),
    ];
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(found, ["místní soubor\n"; 3]);
}

#[test]
fn follows_system_language() {
    let help = |locale: &str| text(&command().arg("--help").env("LC_ALL", locale).output().unwrap().stdout);
    assert!(help("cs_CZ.UTF-8").contains("Použití:"));
    assert!(help("en_US.UTF-8").contains("Usage:"));
    assert!(help("de_DE.UTF-8").contains("Usage:"));
}

#[test]
#[cfg(unix)]
fn prefers_saved_language() {
    let home = std::env::temp_dir().join(format!("pavouk-test-language-{}", std::process::id()));
    for folder in [".config/pavouk", "Library/Application Support/pavouk"] {
        std::fs::create_dir_all(home.join(folder)).unwrap();
        std::fs::write(home.join(folder).join("settings.json"), r#"{"language": "en"}"#).unwrap();
    }
    let out = command().arg("--help").env("HOME", &home).output().unwrap();
    std::fs::remove_dir_all(&home).unwrap();
    assert!(text(&out.stdout).contains("Usage:"));
}
