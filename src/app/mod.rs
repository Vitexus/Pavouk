//! Interaktivní rozhraní: stav programu a hlavní smyčka.

mod download;
mod draw;
mod engines;
mod feeds;
mod input;
mod media;
mod navigate;
mod outline;
mod restore;
mod suggest;
mod tabs;
#[cfg(test)]
mod tests;
mod view;

use std::io::{self, IsTerminal};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use ratatui::crossterm::event::{
    self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture,
};
use ratatui::crossterm::execute;
use ratatui::layout::Rect;
#[cfg(not(windows))]
use ratatui_image::picker::cap_parser::QueryStdioOptions;
use ratatui_image::picker::Picker;
#[cfg(not(windows))]
use ratatui_image::picker::{Capability, ProtocolType};
use url::Url;

use self::engines::Draft;
use self::input::Mode;
use self::tabs::{Tab, Tabs};
use self::view::{Look, View};
use crate::bookmarks::Bookmarks;
use crate::cookies::Cookies;
use crate::download::Download;
use crate::history::{History, Keep};
use crate::images::{self, Show, Store};
use crate::js;
use crate::keys::Action;
use crate::net::{self, Response};
use crate::pages::{about, internal_page};
use crate::player::{self, Playback};
use crate::render::truecolor;
use crate::session::Session;
use crate::settings::{Setting, Settings};
use crate::storage::Paths;
use crate::texts::t;
use crate::theme::{self, Appearance};

struct App {
    agent: ureq::Agent,
    images: Store,
    cookies: Cookies,
    /// Akce, která čeká na potvrzení druhým stiskem.
    unconfirmed: Option<Action>,
    tabs: Tabs,
    mode: Mode,
    message: Option<String>,
    /// Vzniká až při prvním použití. Musí být až za panely, aby se při ukončení nejdřív zrušilo načítání.
    firefox: Option<js::Worker>,
    seq: u64,
    tx: Sender<(u64, Result<Response, String>)>,
    rx: Receiver<(u64, Result<Response, String>)>,
    search: String,
    bookmarks: Bookmarks,
    history: History,
    /// Rozběhnutá stahování. Zahozením programu se zruší.
    downloads: Vec<Download>,
    download_dir: Option<PathBuf>,
    default_download_dir: Option<PathBuf>,
    settings: Settings,
    /// Vyhledávač rozepsaný v okně s vyhledávači.
    draft: Draft,
    /// Obnovovat panely po dalším spuštění.
    restore_tabs: bool,
    session_path: Option<PathBuf>,
    /// Soubor s panely, když ho používá tenhle Pavouk.
    session: Option<Session>,
    /// Uložené panely se v tomhle spuštění nemají číst ani přepsat.
    skip_session: bool,
    wide: bool,
    reader: bool,
    /// Video skládat vždy ze znaků.
    text_video: bool,
    /// Pořadí možnosti jazyka v nastavení.
    language: usize,
    /// Oblast s textem stránky při posledním kreslení.
    area: Rect,
    /// Řádek s panely při posledním kreslení, prázdný při jediném panelu.
    tab_row: Rect,
    appearance: Appearance,
    /// Terminál umí 24bitové barvy.
    truecolor: bool,
    /// Terminál umí číst snímky videa ze sdílené paměti.
    shared_memory: bool,
    /// Překreslit celý terminál. Po obrázcích by jinak u písem se spřežkami mohly zůstat zbytky.
    redraw: bool,
    /// Přehrávání, které spustí hlavní smyčka. Potřebuje pro sebe celý terminál.
    playback: Option<Playback>,
    quit: bool,
}

/// `download_dir` je složka pro stažené soubory, která platí jen do ukončení.
pub fn run(url: Option<Url>, reader: bool, download_dir: Option<PathBuf>) -> io::Result<()> {
    if !io::stdout().is_terminal() {
        return Err(io::Error::other(t().cli.needs_terminal));
    }
    let mut terminal = ratatui::try_init().map_err(|e| {
        let _ = ratatui::try_restore();
        io::Error::other((t().cli.terminal_failed)(&e))
    })?;
    // Dotazy na barvu pozadí a grafiku musí proběhnout dřív, než začneme číst klávesy.
    let background = theme::terminal_background();
    let picker = Picker::from_query_stdio().unwrap_or_else(|_| Picker::halfblocks());
    let shared_memory = shares_memory(&picker);
    // Ratatui při pádu obnoví terminál, ale o myši a vkládání neví.
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if images::guarded() {
            return;
        }
        let _ = execute!(io::stdout(), DisableMouseCapture, DisableBracketedPaste);
        hook(info);
    }));
    let _ = execute!(io::stdout(), EnableMouseCapture, EnableBracketedPaste);

    let result = (|| {
        let size = terminal.size()?;
        let area = Rect::new(1, 1, size.width.saturating_sub(2), size.height.saturating_sub(2));
        let mut app = App::new(area, picker, Paths::of_user());
        app.reader |= reader;
        app.shared_memory = shared_memory;
        app.images.terminal = background;
        app.download_dir = download_dir.or(app.download_dir.take());
        app.open_first(url);
        while !app.quit {
            if std::mem::take(&mut app.redraw) {
                terminal.clear()?;
            }
            terminal.draw(|f| app.draw(f))?;
            let wait = if app.playback.is_some() {
                0
            } else if app.tabs.loading() || app.images.busy() {
                80
            } else if app.downloads.is_empty() {
                1000
            } else {
                250
            };
            if event::poll(Duration::from_millis(wait))? {
                app.event(event::read()?);
                while !app.quit && app.playback.is_none() && event::poll(Duration::ZERO)? {
                    app.event(event::read()?);
                }
            }
            while let Ok((id, result)) = app.rx.try_recv() {
                app.loaded(id, result);
            }
            // Rámeček musí být na obrazovce dřív, než do něj mpv začne kreslit.
            if app.playback.as_ref().is_some_and(|p| p.window.is_some()) {
                terminal.draw(|f| app.draw(f))?;
            }
            // Až po doručení odpovědí, ať stažený dokument nečeká na další událost.
            if let Some(playback) = app.playback.take() {
                app.message = player::play(&playback).err();
                app.images.forget_sent();
                app.redraw = true;
            }
            app.images.collect();
            app.collect_downloads();
            app.fit();
            app.autosave_tabs();
        }
        // Terminál se teprve obnoví, chybu pak vypíše main.
        let tabs = app.save_tabs().map_err(|e| io::Error::other((t().storage.tabs_not_saved)(&e)));
        app.cookies.save(&app.agent).map_err(|e| io::Error::other((t().storage.cookies_not_saved)(&e))).and(tabs)
    })();
    let _ = execute!(io::stdout(), DisableMouseCapture, DisableBracketedPaste);
    ratatui::restore();
    result
}

/// Zeptá se terminálu, jestli umí číst obrázky ze sdílené paměti. Přes SSH například nemůže.
/// Ptá se zvlášť, aby ji nepoužily i obrázky stránky: co by se nestihlo vykreslit, zůstalo by v ní viset.
#[cfg(not(windows))]
fn shares_memory(picker: &Picker) -> bool {
    if picker.protocol_type() != ProtocolType::Kitty {
        return false;
    }
    let probe = QueryStdioOptions { kitty_shared_memory_object: QueryStdioOptions::probe_kitty_smo(), ..Default::default() };
    Picker::from_query_stdio_with_options(probe).is_ok_and(|p| p.capabilities().contains(&Capability::KittySharedMemory))
}

/// Na Windows kitty protokol sdílenou paměť nemá.
#[cfg(windows)]
fn shares_memory(_: &Picker) -> bool {
    false
}

impl App {
    fn new(area: Rect, picker: Picker, paths: Paths) -> Self {
        let (bookmarks, bookmarks_warning) = Bookmarks::load(paths.bookmarks);
        let (tx, rx) = channel();
        let agent = net::agent();
        let (settings, settings_warning) = Settings::load(paths.settings);
        let (history, history_warning) = History::load(paths.history, Keep::ALL[settings.get(Setting::History)]);
        let page = internal_page(about("home").url, &bookmarks, &history).expect("domovská stránka existuje");
        let mut images = Store::new(picker, agent.clone());
        images.show = Show::ALL[settings.get(Setting::Images)];
        let on = |setting| settings.get(setting) == 1;
        let (cookies, cookies_warning) = Cookies::load(paths.cookies, &agent);
        let warnings = [bookmarks_warning, history_warning, cookies_warning, settings_warning];
        let message = warnings.into_iter().flatten().reduce(|a, b| format!("{a}. {b}"));
        let mut app = Self {
            agent,
            tabs: Tabs::new(Tab::new(View::new(page, Look { width: 80, reader_width: 80, reader: false, height: 1 }, &images))),
            images,
            cookies,
            unconfirmed: None,
            mode: Mode::Normal,
            message,
            firefox: None,
            seq: 0,
            tx,
            rx,
            search: String::new(),
            bookmarks,
            history,
            downloads: Vec::new(),
            download_dir: settings.download_dir().or(paths.downloads.clone()),
            default_download_dir: paths.downloads,
            restore_tabs: on(Setting::RestoreTabs),
            session_path: paths.session,
            session: None,
            skip_session: false,
            wide: on(Setting::Wide),
            reader: on(Setting::Reader),
            text_video: on(Setting::TextVideo),
            language: settings.get(Setting::Language),
            area,
            tab_row: Rect::ZERO,
            appearance: Appearance::ALL[settings.get(Setting::Theme)],
            truecolor: truecolor(),
            settings,
            draft: Draft::default(),
            shared_memory: false,
            redraw: false,
            playback: None,
            quit: false,
        };
        app.fit();
        app
    }
}
