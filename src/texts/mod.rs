//! Texty, které Pavouk ukazuje uživateli. Každý jazyk má vlastní soubor.
//!
//! Další jazyk se přidá jako soubor vedle `cs.rs`, řádek v [`LANGUAGES`] a možnost v nastavení. Na chybějící text
//! i na text se špatným počtem doplňovaných hodnot upozorní překladač.

mod cs;
mod en;

use std::fmt::Display;

use crate::history::Date;
use crate::keys::Action;
use crate::platform;

/// Kódy jazyků a jejich texty ve stejném pořadí jako v nastavení.
static LANGUAGES: [(&str, &Texts); 2] = [("cs", &cs::TEXTS), ("en", &en::TEXTS)];

/// Pro systémy v jazyce, který Pavouk neumí.
const FALLBACK: &str = "en";

/// Texty v jazyce uživatele.
pub fn t() -> &'static Texts {
    LANGUAGES[current::get()].1
}

/// Vybere jazyk podle pořadí možnosti v nastavení. První znamená jazyk systému.
pub fn choose(choice: usize) {
    current::set(match choice {
        0 => best(platform::language().as_deref()),
        n => n - 1,
    });
}

/// Kód vybraného jazyka.
pub fn code() -> &'static str {
    LANGUAGES[current::get()].0
}

/// Pořadí jazyka, který nejlíp odpovídá označení jako `cs-CZ` nebo `cs_CZ.UTF-8`.
fn best(locale: Option<&str>) -> usize {
    let code = locale.and_then(|l| l.split(['-', '_', '.', '@']).next()).unwrap_or("");
    let find = |code: &str| LANGUAGES.iter().position(|l| l.0.eq_ignore_ascii_case(code));
    find(code).or_else(|| find(FALLBACK)).unwrap_or(0)
}

/// Pořadí vybraného jazyka v [`LANGUAGES`].
#[cfg(not(test))]
mod current {
    use std::sync::atomic::{AtomicUsize, Ordering};

    static CURRENT: AtomicUsize = AtomicUsize::new(0);

    pub fn get() -> usize {
        CURRENT.load(Ordering::Relaxed)
    }

    pub fn set(language: usize) {
        CURRENT.store(language, Ordering::Relaxed);
    }
}

/// Testy běží souběžně ve vláknech jednoho procesu, proto má každé vlastní jazyk. Výchozí je čeština.
#[cfg(test)]
mod current {
    use std::cell::Cell;

    thread_local!(static CURRENT: Cell<usize> = const { Cell::new(0) });

    pub fn get() -> usize {
        CURRENT.get()
    }

    pub fn set(language: usize) {
        CURRENT.set(language);
    }
}

type Text = &'static str;
/// Text, do kterého se doplní hodnota.
type Fill = fn(&dyn Display) -> String;
type Fill2 = fn(&dyn Display, &dyn Display) -> String;

pub struct Texts {
    /// Hlavička `Accept-Language`: v jakém jazyce chce uživatel stránky.
    pub accept_language: Text,
    pub cli: Cli,
    pub screen: Screen,
    pub messages: Messages,
    pub downloads: Downloads,
    pub settings: Settings,
    pub engines: Engines,
    pub feeds: Feeds,
    pub outline: Outline,
    pub suggest: Suggest,
    pub history: History,
    pub question: Question,
    pub quit: Quit,
    pub help: Help,
    pub pages: Pages,
    pub license: License,
    pub content: Content,
    pub net: Net,
    pub firefox: Firefox,
    pub storage: Storage,
    pub media: Media,
}

/// Příkazová řádka.
pub struct Cli {
    pub usage: Text,
    pub one_page_only: Text,
    pub page_without_address: Text,
    pub width_needs_number: Text,
    pub download_dir_missing: Text,
    pub unknown_option: Fill,
    pub missing_address: Text,
    pub no_article: Text,
    pub needs_terminal: Text,
    pub terminal_failed: Fill,
}

/// Popisky kolem stránky a v oknech nad ní.
pub struct Screen {
    /// Název lišty s panely.
    pub tabs: Text,
    pub audio: Text,
    pub audio_loading: Text,
    pub video: Text,
    pub video_loading: Text,
    pub player_keys: Text,
    /// Místo na obrázek, který se ještě stahuje.
    pub picture: Text,
    /// Značka režimu čtení v záhlaví.
    pub reading: Text,
    pub untitled: Text,
    /// Název panelu, dokud není známá adresa.
    pub loading_tab: Text,
    pub address_prompt: Text,
    pub new_tab_prompt: Text,
    /// Za jménem víceřádkového pole.
    pub new_line_hint: Text,
    /// Stránka se vešla na obrazovku celá.
    pub whole_page: Text,
    pub percent: Fill,
    pub link_number: Fill,
    pub link_number_new_tab: Fill,
    /// Co jde stisknout po `g`, `z` a `y`.
    pub after_g: Text,
    /// Navíc před `after_g`, když se něco stahuje.
    pub after_g_downloading: Text,
    pub after_z: Text,
    pub after_y: Text,
    pub loading: Fill,
    pub loading_firefox: Fill,
    pub on_document: Text,
    pub on_media: Text,
    pub on_field: Text,
    pub on_page: Text,
}

/// Zprávy ve spodním řádku.
pub struct Messages {
    pub unknown_shortcut: Fill,
    pub no_main_content: Text,
    pub no_headings: Text,
    pub no_feed: Text,
    pub no_link_on_screen: Text,
    pub select_field_first: Text,
    pub select_link_first: Text,
    pub confirm_resend: Text,
    pub confirm_clear_cookies: Text,
    pub cookies_cleared: Text,
    pub cookies_not_cleared: Fill,
    pub loading_cancelled: Text,
    pub no_such_number: Text,
    pub already_visible: Text,
    pub not_found: Fill,
    pub not_openable: Text,
    pub opening: Fill,
    /// Jméno programu a chyba.
    pub not_started: Fill2,
    pub no_such_page: Text,
    pub server_error: Fill,
    pub no_such_place: Fill,
    pub invalid_link: Fill,
    pub email_link: Text,
    pub unknown_link: Fill,
    pub no_text_field: Text,
    pub form_target: Fill,
    pub firefox_only_web: Text,
    pub firefox_not_form: Text,
    pub address_copied: Text,
    pub address_sent_to_terminal: Text,
    pub address_not_copied: Fill,
    pub internal_bookmark: Text,
    pub bookmark_added: Text,
    pub bookmark_removed: Text,
    pub opened_in_tab: Fill,
    pub last_tab: Text,
    pub no_closed_tab: Text,
    pub only_links_in_tab: Text,
    pub history_start: Text,
    pub history_end: Text,
    pub reader_on: Text,
    pub reader_on_no_article: Text,
    pub reader_off: Text,
    pub theme_light: Text,
    pub theme_dark: Text,
    /// Doplní se možnost z [`Settings::images`].
    pub images: Fill,
}

/// Stahování souborů.
pub struct Downloads {
    /// Jméno souboru.
    pub started: Fill,
    /// Cesta k souboru.
    pub finished: Fill,
    /// Jméno souboru a důvod, například z následujících tří.
    pub failed: Fill2,
    pub bad_status: Fill,
    pub not_saved: Fill,
    pub interrupted: Text,
    /// Jméno souboru.
    pub cancelled: Fill,
    pub nothing_to_cancel: Text,
    pub only_web: Text,
    pub no_youtube: Text,
    pub folder_prompt: Text,
    pub not_absolute: Text,
    pub not_folder: Fill,
    pub new_folder: Text,
}

/// Nabídka nastavení.
pub struct Settings {
    pub title: Text,
    pub keys: Text,
    pub shortcut: Fill,
    pub images: Choices<3>,
    pub wide: Choices<2>,
    pub reader: Choices<2>,
    /// Pořadí odpovídá `Appearance`.
    pub theme: Choices<3>,
    pub text_video: Choices<2>,
    pub restore_tabs: Choices<2>,
    /// Pořadí odpovídá `Keep`.
    pub history: Choices<4>,
    pub clear_history: Text,
    pub history_entries: Fill,
    pub download_dir: Text,
    /// Jméno i jazyky musí poznat i ten, kdo nerozumí tomu současnému.
    pub language: Choices<3>,
    pub images_only_text: Text,
    pub images_best: Text,
    pub images_text: Text,
    pub images_nothing: Text,
    pub wide_hint: Text,
    pub reader_hint: Text,
    pub theme_unknown: Text,
    pub theme_light_terminal: Text,
    pub theme_dark_terminal: Text,
    pub theme_own: Text,
    pub restore_tabs_hint: Text,
    pub history_limited: Text,
    pub history_off: Text,
    pub history_forever: Text,
    pub clear_history_hint: Text,
    pub download_dir_hint: Text,
    pub language_hint: Text,
    /// Doplní se přepínač pro `mpv`.
    pub video_only_text: Fill,
    pub video_text: Fill,
    pub video_best: Fill,
}

/// Okno s vyhledávači.
pub struct Engines {
    /// I jako řádek v nastavení.
    pub title: Text,
    pub keys: Text,
    /// Vysvětlivka v nastavení.
    pub hint: Text,
    /// Značka u výchozího vyhledávače.
    pub default: Text,
    pub wikipedia: Text,
    pub keyword_prompt: Text,
    pub keyword_hint: Text,
    pub keyword_invalid: Text,
    /// Doplní se vyhledávač, který ji používá.
    pub keyword_taken: Fill,
    pub name_prompt: Text,
    pub name_hint: Text,
    pub url_prompt: Text,
    pub url_hint: Text,
    pub url_invalid: Text,
    pub last_one: Text,
}

/// Nastavení a popisy jeho možností v pořadí, v jakém se přepínají.
pub struct Choices<const N: usize> {
    pub label: Text,
    pub values: [Text; N],
}

/// Kanály RSS a Atom.
pub struct Feeds {
    /// Název okna s výběrem.
    pub title: Text,
    pub keys: Text,
    /// Na stránce kanálu bez článků.
    pub empty: Text,
}

/// Osnova stránky.
pub struct Outline {
    pub title: Text,
    pub keys: Text,
    /// Klávesy, když se v osnově hledá.
    pub search_keys: Text,
    pub prompt: Text,
    /// Hledání žádný nadpis neodpovídá.
    pub nothing: Text,
}

/// Návrhy v adresním řádku.
pub struct Suggest {
    pub title: Text,
    pub keys: Text,
}

/// Trvalá historie. Texty kromě chyb a otázky se vkládají do HTML.
pub struct History {
    pub title: Text,
    pub empty: Text,
    /// Upozornění na stránce, když se historie neukládá.
    pub off: Text,
    pub today: Text,
    pub yesterday: Text,
    pub date: fn(&Date) -> String,
    pub newer: Text,
    pub older: Text,
    pub clear_question: Text,
    pub cleared: Text,
    pub not_cleared: Fill,
    pub not_loaded: Fill,
    pub not_saved: Fill,
}

/// Odpovědi na otázku v okně. Musí začínat různými písmeny, dají se jimi vybrat.
pub struct Question {
    pub yes: Text,
    pub no: Text,
    pub keys: Text,
}

/// Dotaz před ukončením s více panely nebo rozběhnutým stahováním.
pub struct Quit {
    pub title: Text,
    /// Doplní se počet panelů.
    pub tabs: Fill,
    /// Doplní se počet souborů.
    pub downloads: Fill,
    pub question: Text,
}

pub struct Help {
    pub title: Text,
    pub key: Text,
    pub action: Text,
    /// Jak se jmenuje mezerník.
    pub space: Text,
    /// Akce, čím dalším se dají vyvolat, a popis. Klávesy se doplní z tabulky zkratek.
    pub rows: &'static [(&'static [Action], Text, Text)],
    /// Odstavce v HTML pod tabulkou.
    pub more_pages: Text,
    pub selecting_text: Text,
}

/// Vnitřní stránky. Texty se vkládají do HTML.
pub struct Pages {
    /// Ukázka všeho, co umí `render` zobrazit.
    pub style: Text,
    pub readme: Text,
    /// Nadpis kapitoly se snímky obrazovky, která se v programu vynechává.
    pub readme_gallery: Text,
    pub new_tab: Text,
    pub search_web: Text,
    pub search: Text,
    pub home_keys: Text,
    pub bookmarks: Text,
    pub no_bookmarks: Text,
    pub error: Text,
    pub not_loaded: Text,
    pub try_again: Text,
    pub image: Text,
    pub not_text: Text,
    pub unknown_type: Fill,
    pub open_elsewhere: Text,
    /// Jen u souborů z webu.
    pub download: Text,
    pub youtube_video: Text,
    pub youtube_author: Text,
}

/// Stránka s licencemi. Texty se vkládají do HTML.
pub struct License {
    pub title: Text,
    pub about: Text,
    /// Doplní se adresa zdrojového kódu.
    pub terms: Fill,
    pub go_to: Text,
    pub gpl: Text,
    pub libraries_link: Text,
    pub libraries: Text,
    pub libraries_about: Text,
    pub library: Text,
    pub version: Text,
    pub license: Text,
    pub rust_library: Text,
}

/// Co Pavouk doplňuje do obsahu cizích stránek, a chyby jejich formulářů.
pub struct Content {
    pub submit: Text,
    pub file_field: Text,
    pub redirect: Fill,
    pub video: Text,
    pub audio: Text,
    /// Nadpisy zvýrazněných upozornění v markdownu.
    pub alert_note: Text,
    pub alert_tip: Text,
    pub alert_important: Text,
    pub alert_warning: Text,
    pub alert_caution: Text,
    pub field_without_form: Text,
    pub form_not_found: Text,
    pub invalid_form_address: Text,
    pub no_uploads: Text,
}

/// Chyby při načítání stránek.
pub struct Net {
    pub unknown_scheme: Fill,
    pub download_failed: Fill,
    /// Pokračování věty z `download_failed`.
    pub download_cancelled: Text,
    pub not_loaded: Fill,
    pub too_many_redirects: Text,
    pub invalid_redirect: Text,
    pub unencrypted_form: Text,
    pub not_file: Fill,
    pub file_too_big: Text,
}

pub struct Firefox {
    pub not_prepared: Fill,
    pub not_connected: Fill,
    pub not_installed: Text,
    pub no_output: Text,
    pub not_started: Text,
    pub connection_failed: Fill,
    pub unknown_error: Text,
    pub no_tab: Text,
    pub invalid_answer: Fill,
    pub script_failed: Fill,
    pub timeout: Text,
}

/// Soubory s daty programu.
pub struct Storage {
    pub no_home: Text,
    /// Totéž jako pokračování věty za dvojtečkou.
    pub no_home_reason: Text,
    pub invalid_path: Text,
    pub bookmarks_not_loaded: Fill,
    pub bookmarks_not_saved: Fill,
    pub bookmarks_not_utf8: Text,
    pub cookies_nowhere: Text,
    pub cookies_not_loaded: Fill,
    pub cookies_not_saved: Fill,
    pub tabs_not_loaded: Fill,
    pub tabs_not_saved: Fill,
    pub settings_not_loaded: Fill,
    pub settings_not_saved: Fill,
    pub settings_damaged: Fill,
}

/// Zvuk, video a PDF v jiných programech.
pub struct Media {
    pub no_sample: Text,
    pub sample_not_saved: Fill,
    pub not_media: Fill,
    pub document_not_saved: Fill,
    /// Jméno souboru pro dokument, z jehož adresy žádné nevyplývá.
    pub document: Text,
    /// Doplní se jméno programu na stahování.
    pub youtube_failed: Fill,
    /// Doplní se jméno přehrávače.
    pub not_playable: Fill,
    pub playing_audio: Text,
    pub paused: Text,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_system_language() {
        let code = |locale| LANGUAGES[best(locale)].0;
        assert_eq!(["cs", "cs-CZ", "cs_CZ.UTF-8", "CS"].map(|l| code(Some(l))), ["cs"; 4]);
        assert_eq!(["en_US.UTF-8", "de-DE", "csb_PL", "C", ""].map(|l| code(Some(l))), ["en"; 5]);
        assert_eq!(code(None), "en");
    }

    #[test]
    fn languages_match() {
        // Stejné klávesy ve stejném pořadí a značky ukázkové stránky.
        let keys = |t: &Texts| t.help.rows.iter().map(|row| row.0).collect::<Vec<_>>();
        let tags = |t: &Texts| -> Vec<String> {
            let names = t.pages.style.split('<').skip(1).map(|s| s.split([' ', '>']).next().unwrap().to_string());
            names.collect()
        };
        for (code, texts) in &LANGUAGES {
            assert!(keys(texts) == keys(&cs::TEXTS), "{code}");
            assert_eq!(tags(texts), tags(&cs::TEXTS), "{code}");
            assert!(texts.pages.readme.contains(texts.pages.readme_gallery), "{code}");
            assert_ne!(texts.question.yes.chars().next(), texts.question.no.chars().next(), "{code}");
        }
        assert_eq!(cs::TEXTS.settings.language.values.len(), LANGUAGES.len() + 1);
    }

    #[test]
    fn english_is_translated() {
        let source = include_str!("en.rs").lines().filter(|l| !l.starts_with("//!") && !l.contains("Čeština"));
        for line in source {
            assert!(!line.to_lowercase().contains(|c| "áčďéěíňóřšťúůýž".contains(c)), "{line}");
        }
    }
}
