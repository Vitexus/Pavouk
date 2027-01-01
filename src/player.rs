//! Zvuk a video přes `mpv` a dokumenty přes `tdf` přímo v terminálu.

use std::ffi::OsString;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};

use ratatui::crossterm::cursor::{MoveTo, Show};
use ratatui::crossterm::event::{
    self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture,
};
use ratatui::crossterm::terminal::{Clear, ClearType, EnterAlternateScreen, disable_raw_mode, enable_raw_mode};
use ratatui::crossterm::{execute, queue};
use ratatui::layout::Rect;
use ratatui_image::picker::ProtocolType;
use url::Url;

use crate::platform;
use crate::render::{Media, truecolor};
use crate::storage;
use crate::texts::t;

/// Přípony místních souborů, které se smí předat jinému programu.
const MEDIA: &[&str] = &[
    "aac", "avi", "flac", "m4a", "m4v", "mkv", "mov", "mp3", "mp4", "mpeg", "mpg", "oga", "ogg", "ogv", "opus", "pdf", "wav", "webm",
];

/// Program, přes který `mpv` samo hledá videa z YouTube.
const YT_DLP: &str = "yt-dlp";

/// Větší obraz by se do okna stejně zmenšoval. Když takový není, vezme se jakýkoli.
const YOUTUBE_FORMAT: &str = "--ytdl-format=bv*[height<=720]+ba/b[height<=720]/bv*+ba/b";

/// Kód, kterým na Windows skončí program přerušený přes Ctrl+C (`STATUS_CONTROL_C_EXIT`).
const CTRL_C_EXIT: i32 = 0xC000_013A_u32 as i32;

/// Co se má přehrát nebo zobrazit, jakmile rozhraní uvolní terminál.
pub struct Playback {
    pub target: OsString,
    pub kind: Media,
    pub protocol: ProtocolType,
    /// Video z YouTube, jeho skutečnou adresu musí `mpv` zjistit přes `yt-dlp`.
    pub youtube: bool,
    /// Soubor vznikl jen pro zobrazení a má se pak smazat i se složkou.
    pub temporary: bool,
    /// Místo pro video nebo zvuk uprostřed stránky. Bez něj dostane program celou obrazovku.
    pub window: Option<Window>,
}

/// Okno s videem nebo obrazem zvuku, kolem kterého zůstane vidět stránka.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Window {
    /// Plocha obrazu ve znacích, bez rámečku.
    pub area: Rect,
    /// Tatáž plocha v bodech.
    size: (u32, u32),
    /// Terminál si snímky přečte ze sdílené paměti.
    shared: bool,
}

impl Window {
    /// Užší okno by nemělo smysl, přehrávání pak dostane celou obrazovku.
    const MIN_COLUMNS: u16 = 24;

    /// Okno uprostřed `room`, kolem kterého zbude místo na rámeček. `font` jsou rozměry znaku v bodech.
    /// Video ho má 16:9, zvuku stačí poloviční výška.
    pub fn new(kind: Media, room: Rect, font: (u32, u32), shared: bool) -> Option<Self> {
        let ratio = if kind == Media::Audio { 32 } else { 16 };
        // Snímky se posílají nekomprimované. Bez sdílené paměti jdou navíc jako text a větší by terminál nestíhal.
        let limit = if shared { 1280 } else { 640 };
        let (columns, rows) = (room.width.saturating_sub(2), room.height.saturating_sub(2));
        let width = limit.min(u32::from(columns) * font.0).min(u32::from(rows) * font.1 * ratio / 9);
        // Celé znaky, ať mezi videem a rámečkem nezůstane mezera.
        let columns = (width / font.0) as u16;
        let rows = ((width * 9 / ratio).div_ceil(font.1) as u16).min(rows);
        if columns < Self::MIN_COLUMNS || rows == 0 {
            return None;
        }
        let area = Rect::new(room.x + (room.width - columns) / 2, room.y + (room.height - rows) / 2, columns, rows);
        Some(Self { area, size: (u32::from(columns) * font.0, u32::from(rows) * font.1), shared })
    }

    fn arguments(&self) -> Vec<OsString> {
        let mut arguments: Vec<OsString> = [
            // Nastavení uživatele počítá s běžným oknem, tady by mohlo přehrávání zpomalit nebo posunout.
            "--no-config",
            "--profile=sw-fast",
            "--vo-kitty-alt-screen=no",
            "--vo-kitty-config-clear=no",
            // Ovládací lišta by myš hledala podle celé obrazovky, ne podle okna.
            "--osc=no",
            // Přehrávání z webu se rozjede, až má pár vteřin do zásoby.
            "--cache-pause-initial=yes",
            "--cache-pause-wait=5",
        ]
        .map(OsString::from)
        .into();
        let numbers = [
            ("width", self.size.0),
            ("height", self.size.1),
            // Sloupce a řádky se v mpv počítají od jedné.
            ("left", u32::from(self.area.x) + 1),
            ("top", u32::from(self.area.y) + 1),
        ];
        arguments.extend(numbers.map(|(name, value)| format!("--vo-kitty-{name}={value}").into()));
        arguments.push(if self.shared { "--vo-kitty-use-shm=yes" } else { "--vf=lavfi=[fps=fps='min(source_fps,30)']" }.into());
        arguments
    }

    /// Zvuk nemá obraz, tak se z něj vytvoří sloupce podle hlasitosti jednotlivých výšek. Nad nimi je název a čas.
    fn spectrum(&self) -> [OsString; 3] {
        let (width, height) = self.size;
        // Málo velkých bodů, ať sloupce vypadají osmibitově jako logo.
        // Zesiluje se jen signál pro obraz, sloupce by jinak u běžné hudby byly nízké.
        let graph = format!(
            "[aid1]asplit[ao][a];[a]aformat=sample_fmts=fltp:channel_layouts=mono,volume=5,\
             showfreqs=s=64x36:mode=bar:rate=30:ascale=sqrt:fscale=log:colors=0xa855f7,\
             scale={width}:{height}:flags=neighbor,setsar=1,format=rgb24[vo]"
        );
        [
            format!("--lavfi-complex={graph}").into(),
            "--osd-font-size=70".into(),
            ["--osd-msg1=${media-title}\n${time-pos}${?duration: / ${duration}}${?pause==yes:   ", t().media.paused, "}"].concat().into(),
        ]
    }
}

/// Co předat jinému programu, aby otevřel zvuk, video nebo PDF.
pub fn playable(url: &Url) -> Result<OsString, String> {
    let path = match url.scheme() {
        "about" => {
            let data = sample(url.path()).ok_or(t().media.no_sample)?;
            let dirs = storage::dirs().ok_or(t().storage.no_home)?;
            let path = dirs.cache_dir().join(url.path());
            std::fs::create_dir_all(dirs.cache_dir())
                .and_then(|()| std::fs::write(&path, data))
                .map_err(|e| (t().media.sample_not_saved)(&e))?;
            path
        }
        "file" => {
            let path = url.to_file_path().map_err(|()| t().storage.invalid_path)?;
            // Systém by jinak místo videa mohl spustit třeba program.
            let extension = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
            if !path.is_file() || !MEDIA.contains(&extension.as_str()) {
                return Err((t().media.not_media)(&path.display()));
            }
            path
        }
        _ => return Ok(url.as_str().into()),
    };
    Ok(path.into())
}

pub fn sample(name: &str) -> Option<&'static [u8]> {
    match name {
        "ukazka.mp4" => Some(include_bytes!("../assets/ukazka.mp4")),
        "ukazka.pdf" => Some(include_bytes!("../assets/ukazka.pdf")),
        "ukazka.mp3" => Some(include_bytes!("../assets/ukazka.mp3")),
        _ => None,
    }
}

/// Uloží stažený dokument tak, aby ho mohl číst jen vlastník: mohl by být za přihlášením. Smaže ho `play`.
pub fn save(url: &Url, data: &[u8]) -> Result<OsString, String> {
    let write = || -> io::Result<PathBuf> {
        let dirs = storage::dirs().ok_or_else(|| io::Error::other(t().storage.no_home_reason))?;
        storage::remove_stale(dirs.cache_dir(), "pdf-");
        let dir = dirs.cache_dir().join(format!("pdf-{}", std::process::id()));
        platform::private_dir(&dir)?;
        let path = dir.join(file_name(url));
        std::fs::write(&path, data)?;
        Ok(path)
    };
    write().map(Into::into).map_err(|e| (t().media.document_not_saved)(&e))
}

/// Jméno souboru podle adresy. Prohlížeč ho ukazuje v záhlaví.
fn file_name(url: &Url) -> String {
    let last = url.path_segments().and_then(|mut s| s.rfind(|s| !s.is_empty())).unwrap_or("");
    let last = percent_encoding::percent_decode_str(last).decode_utf8_lossy();
    let safe = |c: char| if c.is_alphanumeric() || "-_. ".contains(c) { c } else { '_' };
    let name: String = last.trim_start_matches('.').chars().map(safe).take(60).collect();
    let stem = match name.to_ascii_lowercase().strip_suffix(".pdf") {
        // Převod na malá písmena ASCII nemění délku.
        Some(stem) => &name[..stem.len()],
        None => &name,
    };
    format!("{}.pdf", if stem.is_empty() || platform::reserved_name(stem) { t().media.document } else { stem })
}

/// Čím má `mpv` kreslit obraz. Co neumí, to přeskočí. Kreslení ze znaků funguje všude.
pub fn video_output(protocol: ProtocolType) -> &'static str {
    match protocol {
        ProtocolType::Kitty => "--vo=kitty,tct",
        ProtocolType::Sixel | ProtocolType::Iterm2 => "--vo=sixel,tct",
        ProtocolType::Halfblocks => "--vo=tct",
    }
}

/// Program, který daný obsah ukáže přímo v terminálu.
fn program(kind: Media) -> &'static str {
    if kind == Media::Document { "tdf" } else { "mpv" }
}

pub fn available(kind: Media, protocol: ProtocolType) -> bool {
    // Video složené ze znaků se dá sledovat, stránka textu by byla nečitelná.
    if kind == Media::Document && protocol == ProtocolType::Halfblocks {
        return false;
    }
    installed(program(kind))
}

/// Jestli jde přehrát video z YouTube.
pub fn youtube_available() -> bool {
    installed(YT_DLP)
}

fn installed(name: &str) -> bool {
    platform::find_program(name).is_some()
}

/// Předá terminál jinému programu a počká, až skončí. Volající pak musí celou obrazovku překreslit.
pub fn play(playback: &Playback) -> Result<(), String> {
    let result = platform::ignoring_interrupt(|| hand_over(playback));
    if let Some(dir) = Path::new(&playback.target).parent().filter(|_| playback.temporary) {
        let _ = std::fs::remove_dir_all(dir);
    }
    let name = program(playback.kind);
    match result.map_err(|e| (t().messages.not_started)(&name, &e))?.code() {
        // U mpv znamená 4 ukončení signálem, tedy třeba Ctrl+C. Windows pro něj mají vlastní kód.
        Some(0 | 4 | CTRL_C_EXIT) | None => Ok(()),
        Some(_) if playback.youtube => Err((t().media.youtube_failed)(&YT_DLP)),
        Some(_) => Err((t().media.not_playable)(&name)),
    }
}

fn hand_over(playback: &Playback) -> io::Result<ExitStatus> {
    let mut out = io::stdout();
    queue!(out, DisableMouseCapture, DisableBracketedPaste)?;
    if playback.window.is_none() {
        take_screen(&mut out, playback.kind)?;
    }
    out.flush()?;
    disable_raw_mode()?;
    let name = program(playback.kind);
    let program = platform::find_program(name).unwrap_or_else(|| name.into());
    let run = |window| {
        let mut command = Command::new(&program);
        if cfg!(windows) {
            // `mpv.exe` je okenní program a s terminálem pracuje, jen když mu to řekne tahle proměnná.
            // Jinak ji nastavuje `mpv.com`, které ale v `PATH` být nemusí.
            command.env("_started_from_console", "yes");
        }
        command.args(arguments(playback, window)).status()
    };
    let mut status = run(playback.window);
    // Kódem 1 skončí starší mpv, které přepínače pro okno nezná, kódem 2 sestavení bez filtrů pro obraz zvuku.
    let refused = |code| code == Some(1) || code == Some(2) && playback.kind == Media::Audio;
    if playback.window.is_some() && status.as_ref().is_ok_and(|s| refused(s.code())) {
        take_screen(&mut out, playback.kind)?;
        status = run(None);
    }

    // Program po sobě mohl přepnout na běžnou obrazovku.
    enable_raw_mode()?;
    execute!(out, EnterAlternateScreen, EnableMouseCapture, EnableBracketedPaste)?;
    // Klávesy stisknuté na konci nepatří stránce.
    while event::poll(std::time::Duration::ZERO)? {
        event::read()?;
    }
    status
}

/// Uvolní programu celou obrazovku.
fn take_screen(out: &mut io::Stdout, kind: Media) -> io::Result<()> {
    queue!(out, Clear(ClearType::All), MoveTo(0, 0), Show)?;
    if kind == Media::Audio {
        // Řádek může skončit až po návratu z režimu raw, proto i návrat na začátek.
        write!(out, "{}\r\n\r\n", t().media.playing_audio)?;
    }
    out.flush()
}

fn arguments(playback: &Playback, window: Option<Window>) -> Vec<OsString> {
    let mut arguments: Vec<OsString> = match playback.kind {
        // Dostává vždy úplnou cestu k místnímu souboru.
        Media::Document => return vec![playback.target.clone()],
        Media::Audio if window.is_none() => {
            vec!["--no-video".into(), "--force-window=no".into(), "--term-osd-bar=yes".into()]
        }
        Media::Video | Media::Audio => {
            let colors = if truecolor() { "--vo-tct-256=no" } else { "--vo-tct-256=yes" };
            let mut arguments = vec![video_output(playback.protocol).into(), colors.into(), "--really-quiet".into()];
            arguments.extend(window.iter().flat_map(Window::arguments));
            if playback.kind == Media::Audio {
                arguments.extend(window.iter().flat_map(Window::spectrum));
            }
            arguments
        }
    };
    if playback.youtube {
        arguments.extend(["--ytdl=yes", YOUTUBE_FORMAT].map(OsString::from));
    } else {
        arguments.push("--ytdl=no".into());
    }
    // Adresa pochází ze stránky, nesmí se vyložit jako přepínač.
    arguments.push("--".into());
    arguments.push(playback.target.clone());
    arguments
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;

    use super::*;

    #[test]
    fn plays_only_media() {
        let dir = std::env::temp_dir().join(format!("pavouk-test-media-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("adresar.mp4")).unwrap();
        for name in ["a.MP4", "program.command"] {
            std::fs::write(dir.join(name), "").unwrap();
        }
        let check = |name: &str| playable(&Url::from_file_path(dir.join(name)).unwrap()).is_ok();
        let result = ["a.MP4", "program.command", "adresar.mp4", "chybi.mp4"].map(check);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(result, [true, false, false, false]);

        let web = Url::parse("https://example.com/v.mp4").unwrap();
        assert_eq!(playable(&web).unwrap(), "https://example.com/v.mp4");
    }

    #[test]
    fn names_documents() {
        let name = |url| file_name(&Url::parse(url).unwrap());
        assert_eq!(name("https://a.cz/x/V%C3%BDkaz%202026.pdf?a=1"), "Výkaz 2026.pdf");
        assert_eq!(name("https://arxiv.org/pdf/1706.03762"), "1706.03762.pdf");
        assert_eq!(name("https://a.cz/..%2F..%2Fetc.pdf"), "_.._etc.pdf");
        assert_eq!(name("https://a.cz/A.PDF"), "A.pdf");
        assert_eq!(name("https://a.cz/"), "dokument.pdf");
    }

    #[test]
    fn documents_need_real_graphics() {
        assert!(!available(Media::Document, ProtocolType::Halfblocks));
    }

    #[test]
    fn video_falls_back_to_characters() {
        let output = [ProtocolType::Kitty, ProtocolType::Sixel, ProtocolType::Iterm2, ProtocolType::Halfblocks].map(video_output);
        assert_eq!(output, ["--vo=kitty,tct", "--vo=sixel,tct", "--vo=sixel,tct", "--vo=tct"]);
    }

    #[test]
    fn address_is_never_an_option() {
        let mut playback = Playback {
            target: "--script=x".into(),
            kind: Media::Video,
            protocol: ProtocolType::Kitty,
            youtube: false,
            temporary: false,
            window: None,
        };
        let window = Window::new(Media::Video, Rect::new(1, 1, 130, 41), (20, 40), true);
        for arguments in [arguments(&playback, None), arguments(&playback, window)] {
            assert_eq!(arguments[0], OsStr::new("--vo=kitty,tct"));
            assert_eq!(arguments[arguments.len() - 3..], ["--ytdl=no", "--", "--script=x"]);
        }
        playback.youtube = true;
        let arguments = arguments(&playback, window);
        assert_eq!(arguments[arguments.len() - 4..], ["--ytdl=yes", YOUTUBE_FORMAT, "--", "--script=x"]);
    }

    #[test]
    fn window_is_centered_and_limited() {
        let room = Rect::new(1, 1, 130, 41);
        let window = Window::new(Media::Video, room, (20, 40), true).unwrap();
        assert_eq!((window.area, window.size), (Rect::new(34, 12, 64, 18), (1280, 720)));
        let arguments = window.arguments();
        for expected in ["--vo-kitty-left=35", "--vo-kitty-top=13", "--vo-kitty-use-shm=yes"] {
            assert!(arguments.contains(&expected.into()), "{expected}");
        }

        // Zvuk má okno stejně široké a poloviční výšku.
        let audio = Window::new(Media::Audio, room, (20, 40), true).unwrap();
        assert_eq!((audio.area, audio.size), (Rect::new(34, 17, 64, 9), (1280, 360)));

        // Bez sdílené paměti je okno menší a snímků posílá míň.
        let slow = Window::new(Media::Video, room, (20, 40), false).unwrap();
        assert_eq!(slow.size, (640, 360));
        assert!(!slow.arguments().contains(&"--vo-kitty-use-shm=yes".into()));

        // Rámeček se do stránky vejde v každém terminálu, nebo okno vůbec nevznikne.
        for (width, height) in (0..200).flat_map(|w| (0..60).map(move |h| (w, h))) {
            let room = Rect::new(1, 4, width, height);
            for (font, kind) in [((7, 15), Media::Video), ((9, 19), Media::Audio), ((20, 40), Media::Video)] {
                if let Some(Window { area, .. }) = Window::new(kind, room, font, true) {
                    assert!(area.x > room.x && area.right() < room.right(), "{room} {area}");
                    assert!(area.y > room.y && area.bottom() < room.bottom(), "{room} {area}");
                }
            }
        }
        assert_eq!(Window::new(Media::Video, Rect::new(1, 1, 20, 10), (20, 40), true), None);
    }
}
