//! Testy ovládání: stisknuté klávesy a co je po nich na obrazovce.

use std::collections::HashSet;
use std::path::{MAIN_SEPARATOR, Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::Rect;
use ratatui_image::picker::Picker;
use url::Url;

use super::App;
use super::tabs::Nav;
use super::view::View;
use crate::download::tests::serve;
use crate::net::{Request, Response};
use crate::page::Page;
use crate::settings::Setting;
use crate::storage::Paths;

const WIDTH: u16 = 80;
const HEIGHT: u16 = 24;

/// Program s vlastní dočasnou složkou, takže nesahá na data uživatele.
struct Tester {
    app: App,
    dir: PathBuf,
}

impl Drop for Tester {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn start(dir: &Path) -> App {
    let file = |name: &str| Some(dir.join(name));
    let paths = Paths { bookmarks: file("bookmarks.tsv"), cookies: file("cookies.json"), settings: file("settings.json"), downloads: file("stazene"), session: file("session.json"), history: file("history.tsv") };
    App::new(Rect::new(1, 1, WIDTH - 2, HEIGHT - 2), Picker::halfblocks(), paths)
}

impl Tester {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("pavouk-test-app-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // Bez symbolických odkazů, ať adresy souborů odpovídají těm na stránkách. Na Windows by cesta dostala předponu `\\?\`.
        let dir = if cfg!(windows) { dir } else { dir.canonicalize().unwrap() };
        Self { app: start(&dir), dir }
    }

    /// Program, který ukazuje stránku `html` uloženou v souboru `a.html`.
    fn with_page(name: &str, html: &str) -> Self {
        let mut tester = Self::new(name);
        tester.write("a.html", html);
        let url = tester.url("a.html");
        let response = Response { url: url.clone(), status: 200, html: html.into(), pdf: None };
        tester.app.show(Page::new(Request::get(url), response), Nav::Push);
        tester
    }

    fn write(&self, name: &str, html: &str) {
        std::fs::write(self.dir.join(name), html).unwrap();
    }

    fn url(&self, name: &str) -> Url {
        Url::from_file_path(self.dir.join(name)).unwrap()
    }

    fn key(&mut self, code: KeyCode, modifiers: KeyModifiers) {
        self.app.event(Event::Key(KeyEvent::new(code, modifiers)));
    }

    /// Klávesy bez Ctrl a Alt: každý znak je jedna, `\t` je tabulátor, `\n` Enter a `\x1b` Esc.
    fn press(&mut self, keys: &str) {
        for c in keys.chars() {
            let code = match c {
                '\t' => KeyCode::Tab,
                '\n' => KeyCode::Enter,
                '\x1b' => KeyCode::Esc,
                c => KeyCode::Char(c),
            };
            self.key(code, KeyModifiers::NONE);
        }
    }

    fn ctrl(&mut self, c: char) {
        self.key(KeyCode::Char(c), KeyModifiers::CONTROL);
    }

    /// Počká, až se načtou všechny panely.
    fn wait(&mut self) {
        while self.app.tabs.loading() {
            let (id, result) = self.app.rx.recv_timeout(Duration::from_secs(10)).unwrap();
            self.app.loaded(id, result);
        }
        self.app.fit();
    }

    fn view(&self) -> &View {
        self.app.tabs.view()
    }

    fn scroll(&self) -> usize {
        self.view().scroll
    }

    fn title(&self) -> &str {
        &self.view().page.title
    }

    fn message(&self) -> &str {
        self.app.message.as_deref().unwrap_or("")
    }

    fn values(&self) -> Vec<&str> {
        self.view().page.fields.iter().map(|f| f.value.as_str()).collect()
    }

    fn screen(&mut self) -> String {
        let mut terminal = Terminal::new(TestBackend::new(WIDTH, HEIGHT)).unwrap();
        terminal.draw(|f| self.app.draw(f)).unwrap();
        let cells: Vec<&str> = terminal.backend().buffer().content.iter().map(|c| c.symbol()).collect();
        cells.chunks(WIDTH as usize).map(|row| row.concat() + "\n").collect()
    }
}

fn long(name: &str) -> String {
    format!("<title>{name}</title>{}", (0..100).map(|n| format!("řádek {n}<br>")).collect::<String>())
}

#[test]
fn scrolls() {
    let mut t = Tester::with_page("scroll", &long("Dlouhá"));
    let mut check = |keys: &str, scroll| {
        t.press(keys);
        assert_eq!(t.scroll(), scroll, "{keys}");
    };
    check("jjj", 3);
    check("k", 2);
    check(" ", 22);
    check("d", 32);
    check("u", 22);
    check("gg", 0);
    check("k", 0);
    check("G", 78);
    check("j", 78);
    // Neznámá druhá klávesa zkratku zruší.
    check("gqj", 78);
    assert_eq!(t.message(), "");
    t.press("gq");
    assert_eq!(t.message(), "Zkratka gq tu není");
    for (code, scroll) in [
        (KeyCode::Home, 0),
        (KeyCode::Down, 1),
        (KeyCode::PageDown, 21),
        (KeyCode::PageUp, 1),
        (KeyCode::Up, 0),
        (KeyCode::End, 78),
    ] {
        t.key(code, KeyModifiers::NONE);
        assert_eq!(t.scroll(), scroll, "{code:?}");
    }
    t.press("gg");
    for (c, scroll) in [('f', 20), ('d', 30), ('u', 20), ('b', 0), ('j', 0)] {
        t.ctrl(c);
        assert_eq!(t.scroll(), scroll, "Ctrl+{c}");
    }
    let mouse = |kind| Event::Mouse(MouseEvent { kind, column: 5, row: 5, modifiers: KeyModifiers::NONE });
    t.app.event(mouse(MouseEventKind::ScrollDown));
    assert_eq!(t.scroll(), 3);
    t.app.event(mouse(MouseEventKind::ScrollUp));
    assert_eq!(t.scroll(), 0);
}

#[test]
fn moves_focus_and_follows_links() {
    let filler = "<br>x".repeat(60);
    let html = format!("<title>A</title><a href='#dole'>dolů</a> <a href=b.html>druhá</a>{filler}<p id=dole>cíl <a href=c.html>třetí</a>");
    let mut t = Tester::with_page("links", &html);
    t.write("b.html", "<title>B</title>");
    t.press("\t");
    assert_eq!(t.view().focus, Some(0));
    assert!(t.screen().lines().last().unwrap().contains("file://"), "dole je adresa odkazu");
    t.press("\n");
    assert!(t.scroll() > 30, "kotva na téže stránce");
    // Výběr pokračuje tím, co je na obrazovce, a zpět od něj.
    t.press("\t");
    assert_eq!(t.view().focus, Some(2));
    t.key(KeyCode::BackTab, KeyModifiers::NONE);
    assert_eq!((t.view().focus, t.scroll()), (Some(1), 0));
    t.press("\n");
    t.wait();
    assert_eq!(t.title(), "B");

    t.press("H");
    assert_eq!((t.title(), t.view().focus), ("A", Some(1)));
    t.press("l");
    assert_eq!(t.title(), "B");
    t.press("l");
    assert_eq!(t.message(), "Dál už nic není");
    t.key(KeyCode::Backspace, KeyModifiers::NONE);
    assert_eq!(t.title(), "A");
    t.press("\x1b");
    assert_eq!(t.view().focus, None);
}

#[test]
fn clicks_and_hints() {
    let html = "<title>A</title><a href=b.html>první</a> <a href=c.html>druhý</a>";
    let mut t = Tester::with_page("hints", html);
    t.write("b.html", "<title>B</title>");
    t.write("c.html", "<title>C</title>");
    t.press("f");
    let screen = t.screen();
    assert!(screen.contains("1rvní 2ruhý") && screen.contains("Číslo odkazu:"), "{screen}");
    t.press("2");
    t.wait();
    assert_eq!(t.title(), "C");
    t.press("Hf9");
    assert_eq!(t.message(), "Takové číslo tu není");
    t.press("F1");
    t.wait();
    assert_eq!((t.title(), t.app.tabs.len()), ("A", 2));

    let click = |button, column| Event::Mouse(MouseEvent { kind: MouseEventKind::Down(button), column, row: 4, modifiers: KeyModifiers::NONE });
    t.screen();
    t.app.event(click(MouseButton::Middle, 2));
    t.wait();
    assert_eq!((t.title(), t.app.tabs.len()), ("A", 3));
    t.app.event(click(MouseButton::Left, 2));
    t.wait();
    assert_eq!(t.title(), "B");
    t.press("f");
    assert_eq!(t.message(), "Na obrazovce není žádný odkaz");
}

#[test]
fn fills_forms() {
    let html = "<form action='ftp://a.cz/'><input name=a value=x><input type=checkbox name=c><input type=radio name=r value=1 checked>
        <input type=radio name=r value=2><select name=s><option>A<option>B<option>C</select><textarea name=t></textarea>
        <input type=password name=p><input name=b></form><form action='ftp://b.cz/'><input name=q></form>";
    let mut t = Tester::with_page("forms", html);
    let fields = |t: &Tester| t.view().page.fields.iter().map(|f| (f.checked, f.selected)).collect::<Vec<_>>();

    t.press("i");
    // Úpravy textu, písmena nejsou zkratky.
    t.press("jq");
    t.key(KeyCode::Left, KeyModifiers::NONE);
    t.key(KeyCode::Backspace, KeyModifiers::NONE);
    t.press("ř");
    assert!(t.screen().contains("a: xřq"));
    t.press("\n");
    assert_eq!(t.values()[0], "xřq");
    // Po potvrzení je vybrané další pole.
    t.press("\n\t\t\n");
    assert_eq!(fields(&t)[1..4], [(true, 0), (false, 0), (true, 0)]);
    t.press("\t\njjjk");
    assert!(t.screen().contains("│ B "), "nabídka možností");
    t.press("\n");
    assert_eq!(fields(&t)[4], (false, 1));
    t.press("\t\nab");
    t.key(KeyCode::Enter, KeyModifiers::ALT);
    t.press("c\n");
    assert_eq!(t.values()[5], "ab\nc");
    t.press("\ntajné");
    let screen = t.screen();
    assert!(screen.contains("•••••") && !screen.contains("tajné"));
    t.press("\x1b");
    assert_eq!(t.values()[6], "", "Esc úpravu zahodí");
    t.press("s");
    assert_eq!(t.message(), "Formulář nejde odeslat na „ftp:“");

    // Jediné textové pole se odešle Enterem.
    t.press("\x1b");
    t.key(KeyCode::BackTab, KeyModifiers::NONE);
    t.press("\n");
    t.app.event(Event::Paste("vložený\ntext".into()));
    t.press("\n");
    assert_eq!(*t.values().last().unwrap(), "vloženýtext");
    assert_eq!(t.message(), "Formulář nejde odeslat na „ftp:“");
    t.press("\x1bs");
    assert_eq!(t.message(), "Nejdřív vyber pole formuláře klávesou Tab");
}

#[test]
fn edits_prompt() {
    let mut t = Tester::with_page("prompt", "<title>A</title>");
    t.write("b.html", "<title>B</title>");
    let typed = |t: &mut Tester| t.screen().lines().last().unwrap().split_once("hledání: ").map(|(_, s)| s.trim_end_matches([' ', '─', '╯', '└']).to_string());
    t.press("ojedna dvě tři");
    t.ctrl('w');
    assert_eq!(typed(&mut t).unwrap(), "jedna dvě");
    t.ctrl('a');
    t.press("x");
    t.ctrl('e');
    t.press("y");
    assert_eq!(typed(&mut t).unwrap(), "xjedna dvě y");
    t.ctrl('u');
    t.key(KeyCode::Backspace, KeyModifiers::NONE);
    assert_eq!(typed(&mut t), None, "smazání za začátek řádek zavře");

    let address = t.dir.join("b.html").display().to_string();
    t.press(":");
    t.press(&address);
    t.press("\n");
    t.wait();
    assert_eq!(t.title(), "B");
    t.press("e");
    assert!(typed(&mut t).unwrap().ends_with("b.html"));
    t.press("\x1b:q\n");
    assert!(t.app.quit);
}

#[test]
fn searches() {
    let mut t = Tester::with_page("search", &long("Dlouhá"));
    t.press("/ŘÁDEK 5\n");
    assert_eq!(t.scroll(), 5);
    t.press("n");
    assert_eq!(t.scroll(), 50);
    t.press("N");
    assert_eq!(t.scroll(), 5);
    t.press("/řádek 99\n");
    assert_eq!(t.scroll(), 78);
    t.press("n");
    assert_eq!(t.message(), "Další výskyty jsou už na obrazovce");
    t.press("/radek 12\n");
    assert_eq!(t.scroll(), 12, "bez háčků a čárek, za koncem stránky se pokračuje od začátku");
    t.press("/nic\n");
    assert_eq!(t.message(), "„nic“ na stránce není");
    t.press("\x1bn");
    assert_eq!(t.message(), "", "Esc hledání ukončí");
}

#[test]
fn handles_tabs() {
    let mut t = Tester::with_page("tabs", "<title>A</title><a href=b.html>b</a>");
    t.write("b.html", "<title>B</title><a href=x>x</a>");
    t.press("x");
    assert_eq!(t.message(), "Poslední panel. Pavouka ukončíš klávesou q");
    t.press("\tT");
    assert_eq!((t.message(), t.title()), ("Otevřeno v panelu 2", "A"));
    t.wait();
    t.press("t\n");
    assert_eq!(t.title(), "Pavouk");
    let titles = |t: &Tester| t.app.tabs.iter().map(|t| t.title().to_string()).collect::<Vec<_>>();
    assert_eq!(titles(&t), ["A", "B", "Pavouk"]);
    let screen = t.screen();
    assert!(screen.contains("Panely") && screen.contains(" 1 A") && screen.contains(" 2 B"), "{screen}");

    // Dokola oběma směry.
    t.press("gt");
    assert_eq!(t.title(), "A");
    t.press(",");
    assert_eq!(t.title(), "Pavouk");
    t.press("gT");
    assert_eq!(t.title(), "B");
    t.press(".");
    assert_eq!(t.title(), "Pavouk");
    t.key(KeyCode::Char('1'), KeyModifiers::ALT);
    assert_eq!((t.title(), t.view().focus), ("A", Some(0)));
    t.key(KeyCode::Char('9'), KeyModifiers::ALT);
    assert_eq!(t.title(), "A");
    t.key(KeyCode::PageUp, KeyModifiers::CONTROL);
    assert_eq!(t.title(), "Pavouk");

    // Po zavření posledního se ukáže předchozí, po zavření prostředního následující.
    t.press("x");
    assert_eq!((t.title(), titles(&t).len()), ("B", 2));
    t.press(",");
    t.ctrl('w');
    assert_eq!((t.title(), titles(&t)), ("B", vec!["B".to_string()]));
    t.press("X");
    assert_eq!((t.title(), titles(&t)), ("A", vec!["B".to_string(), "A".to_string()]));
    t.press("X");
    assert_eq!(titles(&t), ["B", "A", "Pavouk"]);
    t.press("X");
    assert_eq!(t.message(), "Žádný zavřený panel");
    t.screen();
    t.app.event(Event::Mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: 3, row: 1, modifiers: KeyModifiers::NONE }));
    assert_eq!(t.title(), "B");
}

#[test]
fn asks_before_dangerous_actions() {
    let mut t = Tester::with_page("confirm", "<title>A</title>");
    t.press("C");
    assert!(t.message().starts_with("Smazat všechny cookies"));
    t.press("jC");
    assert!(t.message().starts_with("Smazat všechny cookies"), "jiná klávesa potvrzení ruší");
    t.press("C");
    assert_eq!(t.message(), "Cookies smazány");

    let url = Url::parse("http://127.0.0.1:1/").unwrap();
    let request = Request { url: url.clone(), post: Some(Vec::new()), js: false };
    t.app.show(Page::new(request, Response { url, status: 200, html: String::new(), pdf: None }), Nav::Push);
    let loading = |t: &Tester| t.app.tabs.loading();
    t.press("r");
    assert!(t.message().contains("Odeslat ho znovu?") && !loading(&t));
    t.press("Cr");
    assert!(!loading(&t), "potvrzení platí jen pro stejnou klávesu");
    t.press("r");
    assert!(loading(&t));
    t.press("\x1b");
    assert_eq!((t.message(), loading(&t)), ("Načítání zrušeno", false));
    t.press("J");
    assert_eq!(t.message(), "Výsledek odeslaného formuláře přes Firefox načíst nejde");
}

#[test]
fn keeps_settings_and_bookmarks() {
    let mut t = Tester::with_page("settings", "<title>A</title><p>text</p>");
    t.press("zw");
    assert!(t.app.wide);
    t.press("Sj");
    let screen = t.screen();
    assert!(screen.contains("Nastavení") && screen.contains("Šířka textu         celé okno"), "{screen}");
    // Klávesy platí jen do ukončení, nabídka ukládá.
    assert!(!start(&t.dir).wide);
    t.press("\n\nj ");
    let next = start(&t.dir);
    assert_eq!((next.wide, next.reader), (true, true));
    t.press("qzr");
    assert_eq!((t.app.reader, t.message()), (false, "Režim čtení vypnutý"));
    t.press("zi");
    assert_eq!(t.message(), "Obrázky vypnuté", "bez grafiky se možnost ze znaků přeskočí");

    t.press("b");
    assert_eq!(t.message(), "Záložka přidána");
    assert!(t.screen().contains("★ A"));
    t.press("B");
    assert_eq!(t.title(), "Záložky");
    assert!(t.screen().contains("• A"));
    t.press("b");
    assert_eq!(t.message(), "Vnitřní stránky do záložek nepatří");
    t.press("ghHHb");
    assert_eq!((t.title(), t.message()), ("A", "Záložka odebrána"));
    t.press("?");
    assert_eq!(t.title(), "Nápověda");
    t.key(KeyCode::F(1), KeyModifiers::NONE);
    t.press("q");
    assert!(t.app.quit);
}

#[test]
fn switches_language() {
    let mut t = Tester::with_page("language", "<title>A</title><form><input type=file></form>");
    t.press("Oabout:help\nghgt");
    t.press("S");
    t.key(KeyCode::End, KeyModifiers::NONE);
    assert!(t.screen().contains("Jazyk / Language    podle systému"), "{}", t.screen());
    // Přes češtinu na angličtinu.
    t.press("\n\n");
    let screen = t.screen();
    assert!(screen.contains("Settings") && screen.contains("Language            English"), "{screen}");
    t.press("\x1b");
    assert!(t.screen().contains("[file – not supported]"), "{}", t.screen());
    // Přeložené jsou i stránky v jiném panelu a v historii.
    t.press("gtH");
    assert_eq!(t.title(), "Help");
    t.press("H");
    assert_eq!(t.message(), "This is the beginning of the history");
    assert_eq!(start(&t.dir).language, 2);

    // Vejde se i text, který je v angličtině delší.
    t.press("S");
    for _ in 0..Setting::ALL.len() {
        let screen = t.screen();
        // Cesta ke složce se vejít nemusí.
        assert!(!screen.lines().skip(5).take(16).any(|l| l.contains('…') && !l.contains("Download to")), "{screen}");
        t.press("j");
    }
    t.key(KeyCode::Left, KeyModifiers::NONE);
    assert!(t.screen().contains("Nastavení"));
}

#[test]
fn asks_before_closing_more_tabs() {
    let start = |name| {
        let mut t = Tester::with_page(name, "<title>A</title><p>text</p>");
        t.press("Oabout:help\n");
        t
    };
    let mut t = start("quit");
    // Odpověď Ne je vybraná předem, Esc a písmeno `n` znamenají totéž.
    for keys in ["q\n", ":q\n\n", "q\x1b", "qn", "q\t\t\n"] {
        t.press(&keys[..keys.len() - 1]);
        let screen = t.screen();
        assert!(screen.contains("Je otevřeno více panelů (2).") && screen.contains("Má se Pavouk ukončit?"), "{screen}");
        assert!(screen.contains(" Ano    Ne "), "{screen}");
        t.press(&keys[keys.len() - 1..]);
        assert!(!t.app.quit && !t.screen().contains("Ukončit"), "{keys:?}");
    }
    // Ostatní klávesy nic nedělají, ani na stránce pod dotazem.
    t.press("qxqj");
    t.ctrl('a');
    assert!(!t.app.quit && t.app.tabs.len() == 2 && t.screen().contains("Ukončit"));
    t.press("a");
    assert!(t.app.quit);

    for (name, keys) in [("quit-enter", "q\t\n"), ("quit-command", ":q\nA")] {
        let mut t = start(name);
        t.press(keys);
        assert!(t.app.quit, "{keys:?}");
    }
    // Ctrl+C se neptá, ani když je dotaz na obrazovce.
    for keys in ["", "q"] {
        let mut t = start("quit-ctrl");
        t.press(keys);
        t.ctrl('c');
        assert!(t.app.quit);
    }
    // S jediným panelem není na co se ptát.
    let mut t = start("quit-single");
    t.press("xq");
    assert!(t.app.quit);
}

#[test]
fn quit_question_fits_small_window() {
    let mut t = Tester::with_page("quit-small", "<title>A</title><p>text</p>");
    t.press("Oabout:help\nq");
    for (width, height) in [(12, 4), (20, 5), (30, 6), (40, 8)] {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|f| t.app.draw(f)).unwrap();
        let screen: String = terminal.backend().buffer().content.iter().map(|c| c.symbol()).collect();
        assert!(screen.contains(" Ano ") && screen.contains("Má se"), "{width}x{height}: {screen}");
    }
}

#[test]
fn highlights_wrapped_phrase() {
    let words = "slovo ".repeat(11);
    let mut t = Tester::with_page("search-wrap", &format!("<title>A</title><p>{words} první část <b>dru</b>há část</p><p>konec</p>"));
    t.press("/cast druha\n");
    let highlighted = |t: &mut Tester| {
        let mut terminal = Terminal::new(TestBackend::new(WIDTH, HEIGHT)).unwrap();
        terminal.draw(|f| t.app.draw(f)).unwrap();
        let cells = terminal.backend().buffer().content.clone();
        let marked = |row: &[ratatui::buffer::Cell]| row.iter().filter(|c| c.bg == ratatui::style::Color::Yellow).map(|c| c.symbol()).collect::<String>();
        cells.chunks(WIDTH as usize).map(marked).filter(|row| !row.is_empty()).collect::<Vec<_>>()
    };
    // Část věty před zalomením a zbytek na dalším řádku.
    let found = highlighted(&mut t);
    assert_eq!((t.message(), found.concat().as_str()), ("", "částdruhá"), "{found:?}");
    assert_eq!(found.len(), 2);
    // Po změně šířky se výskyt najde na novém místě.
    t.app.area.width = 40;
    t.app.fit();
    assert_eq!(t.app.tabs.view_mut().search("cast druha").len(), 1);
    t.press("\x1b");
    assert!(highlighted(&mut t).is_empty());
}

/// Stránka s kapitolami, mezi kterými je vždy víc než obrazovka textu.
fn chapters(name: &str) -> Tester {
    let filler = "<br>x".repeat(40);
    let chapters = [(1, "Pavouci"), (3, "Křižák"), (3, "Skákavka"), (1, "Příklady"), (3, "Křečík")];
    let html: String = chapters.iter().map(|(level, text)| format!("<h{level}>{text}</h{level}>{filler}")).collect();
    Tester::with_page(name, &format!("<title>A</title>{html}"))
}

/// Vybraný nadpis a všechny nadpisy, které osnova ukazuje.
fn outline(t: &Tester) -> Option<(Option<String>, Vec<String>)> {
    let outline = t.app.outline()?;
    let text = |i: usize| t.view().layout.headings[i].text.clone();
    Some((outline.heading().map(text), outline.shown.iter().map(|&i| text(i)).collect()))
}

#[test]
fn jumps_through_outline() {
    let mut t = chapters("outline");
    let selected = |t: &Tester| outline(t).and_then(|o| o.0).unwrap_or_default();
    // Řádek, který je na horním okraji stránky.
    let top = |t: &Tester| crate::render::line_text(&t.view().layout.lines[t.scroll()]);
    t.press("go");
    let screen = t.screen();
    assert!(screen.contains("┐Osnova┌") && screen.contains("│ Pavouci  ") && screen.contains("│   Křižák  "), "{screen}");
    assert_eq!(selected(&t), "Pavouci");
    t.press("jjk");
    assert_eq!((selected(&t).as_str(), t.scroll()), ("Křižák", 0), "stránka čeká na potvrzení");
    t.press("\n");
    assert_eq!((outline(&t), top(&t).as_str()), (None, "Křižák"));
    // Otevře se na kapitole, která se právě čte. Esc ani `q` stránku neposune.
    t.press("jjj");
    let scroll = t.scroll();
    for close in ["\x1b", "q"] {
        t.press("go");
        assert_eq!(selected(&t), "Křižák");
        t.press("j");
        t.press(close);
        assert_eq!((outline(&t), t.scroll(), t.app.quit), (None, scroll, false));
    }
    for (code, heading) in [(KeyCode::End, "Křečík"), (KeyCode::Down, "Křečík"), (KeyCode::Home, "Pavouci"), (KeyCode::PageDown, "Křečík"), (KeyCode::PageUp, "Pavouci")] {
        t.press("\x1bgo");
        if code == KeyCode::Down || code == KeyCode::PageUp {
            t.key(KeyCode::End, KeyModifiers::NONE);
        }
        t.key(code, KeyModifiers::NONE);
        assert_eq!(selected(&t), heading, "{code:?}");
    }

    let mut t = Tester::with_page("outline-none", "<title>A</title><p>text</p>");
    t.press("go");
    assert_eq!((outline(&t), t.message()), (None, "Na stránce nejsou žádné nadpisy"));
}

#[test]
fn searches_in_outline() {
    let mut t = chapters("outline-search");
    let state = |t: &Tester| outline(t).map(|(selected, shown)| (selected.unwrap_or_default(), shown.join(" ")));
    let expect = |selected: &str, shown: &str| Some((selected.to_string(), shown.to_string()));
    let all = "Pavouci Křižák Skákavka Příklady Křečík";
    t.press("go/kr");
    assert_eq!(state(&t), expect("Křižák", "Křižák Křečík"));
    let screen = t.screen();
    assert!(screen.contains("Hledat v osnově: kr") && screen.contains("Křečík") && !screen.contains("Skákavka"), "{screen}");
    t.key(KeyCode::Down, KeyModifiers::NONE);
    assert_eq!(state(&t), expect("Křečík", "Křižák Křečík"));
    // Esc se vrátí k celé osnově a výběr zůstane, druhý ji zavře.
    t.press("\x1b");
    assert_eq!(state(&t), expect("Křečík", all));
    t.press("\x1b");
    assert_eq!(state(&t), None);

    t.press("go/j");
    assert_eq!(state(&t), expect("", ""));
    assert!(t.screen().contains("Žádný takový nadpis"));
    t.key(KeyCode::Down, KeyModifiers::NONE);
    t.press("\n");
    assert_eq!(state(&t), expect("", ""), "není kam skočit");
    t.key(KeyCode::Backspace, KeyModifiers::NONE);
    assert_eq!(state(&t), expect("Pavouci", all));
    t.app.event(Event::Paste("PRIKLADY ".into()));
    assert_eq!(state(&t), expect("Příklady", "Příklady"));
    t.press("\n");
    assert_eq!((state(&t), t.message()), (None, ""));
    assert_eq!(t.scroll(), t.view().layout.headings[3].line);
    // Hledání na stránce o hledání v osnově neví.
    assert_eq!(t.app.search, "");

    // Nová stránka osnovu té předchozí zavře.
    for keys in ["go", "go/k"] {
        t.press(keys);
        assert!(outline(&t).is_some());
        t.app.navigate(crate::pages::about("home"), Nav::Push);
        t.wait();
        assert_eq!(outline(&t), None);
        t.press("H");
    }
}

#[test]
fn long_outline_fits_any_window() {
    let headings: String = (0..60).map(|n| format!("<h2>Kapitola {n} s delším názvem</h2><p>x</p>")).collect();
    let mut t = Tester::with_page("outline-long", &format!("<title>A</title>{headings}"));
    t.press("go");
    for _ in 0..30 {
        t.press("j");
    }
    for keys in ["", "/kapitola"] {
        t.press(keys);
        for (width, height) in [(12, 3), (12, 5), (30, 8), (80, 24), (200, 70)] {
            let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
            terminal.draw(|f| t.app.draw(f)).unwrap();
            let marked = |c: &&ratatui::buffer::Cell| c.modifier.contains(ratatui::style::Modifier::REVERSED);
            let selected: String = terminal.backend().buffer().content.iter().filter(marked).map(|c| c.symbol()).collect();
            let expected = if width == 12 { "Kapit" } else { "Kapitola 30 s delším" };
            assert!(height == 3 || selected.contains(expected), "{width}x{height}: {selected}");
        }
    }
}

impl Tester {
    /// Počká, až skončí všechna stahování.
    fn finish_downloads(&mut self) {
        for _ in 0..2000 {
            self.app.collect_downloads();
            if self.app.downloads.is_empty() {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("stahování neskončilo");
    }

    fn downloaded(&self, folder: &str) -> Vec<String> {
        let files = std::fs::read_dir(self.dir.join(folder)).into_iter().flatten();
        let mut names: Vec<_> = files.map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        names
    }
}

#[test]
fn downloads_selected_link() {
    let (url, _) = serve("200 OK\r\nContent-Length: 5", b"obsah");
    let html = format!("<title>A</title><a href='{url}a.zip'>zip</a> <video src='{url}v.mp4'></video> <a href=b.html>b</a>
        <iframe src='https://www.youtube.com/embed/abcdefghijk'></iframe><form><input name=q></form>");
    let mut t = Tester::with_page("download", &html);
    t.press("gd");
    assert_eq!(t.message(), "Nejdřív vyber odkaz klávesou Tab");
    t.press("\tgd");
    assert_eq!(t.message(), "Stahuji a.zip  (gc zruší)");
    t.finish_downloads();
    assert!(t.message().starts_with("Staženo: ") && t.message().ends_with(&format!("stazene{MAIN_SEPARATOR}a.zip")), "{}", t.message());
    t.press("gd\tgd");
    t.finish_downloads();
    assert_eq!(t.downloaded("stazene"), ["a (1).zip", "a.zip", "v.mp4"]);
    for message in ["Stáhnout jde jen soubor z webu", "Videa z YouTube Pavouk stahovat neumí", "Nejdřív vyber odkaz klávesou Tab"] {
        t.press("\tgd");
        assert_eq!(t.message(), message);
    }
    assert!(t.app.downloads.is_empty());

    let (url, _) = serve("404 Not Found\r\nContent-Length: 0", b"");
    let mut t = Tester::with_page("download-404", &format!("<title>A</title><a href='{url}x.zip'>x</a>"));
    t.press("\tgd");
    t.finish_downloads();
    assert_eq!(t.message(), "x.zip se nepodařilo stáhnout: server odpověděl chybou 404");
    assert!(t.downloaded("stazene").is_empty());
}

#[test]
fn image_and_notice_can_be_downloaded() {
    let address = Url::parse("http://127.0.0.1:1/a%26b.png").unwrap();
    for html in [crate::pages::image_page(&address), crate::pages::binary_notice(&address, "application/zip")] {
        let mut t = Tester::with_page("download-notice", &html);
        t.press("\tgd");
        assert_eq!(t.message(), "Stahuji a&b.png  (gc zruší)");
    }
}

#[test]
fn running_download_can_be_cancelled() {
    let (url, _hold) = serve("200 OK\r\nContent-Length: 20", b"obsah");
    let start = |name| {
        let mut t = Tester::with_page(name, &format!("<title>A</title><a href='{url}a.zip'>a</a> <a href='{url}b.zip'>b</a>"));
        t.press("\tgd");
        while t.app.download_progress().as_deref() != Some("↓ 1  25 %") {
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(t.downloaded("stazene"), ["a.zip", "a.zip.part"]);
        t
    };
    let mut t = start("download-cancel");
    let screen = t.screen();
    assert!(screen.contains("┘↓ 1  25 %└┘vše└"), "{screen}");
    // Esc se stahování netýká, `gc` ruší od naposledy přidaného.
    t.press("\x1b\x1b\x1b");
    assert_eq!((t.message(), t.app.downloads.len()), ("", 1));
    t.press("\t\tgd");
    while t.downloaded("stazene").len() < 4 {
        std::thread::sleep(Duration::from_millis(1));
    }
    t.press("g");
    assert!(t.screen().contains("g:  c zrušit stahování  g ↑  h domů"), "{}", t.screen());
    t.press("c");
    assert_eq!((t.message(), t.app.downloads.len()), ("Stahování b.zip zrušeno", 1));
    assert_eq!(t.downloaded("stazene"), ["a.zip", "a.zip.part"]);
    t.press("gc");
    assert_eq!((t.message(), t.app.downloads.len()), ("Stahování a.zip zrušeno", 0));
    assert!(t.downloaded("stazene").is_empty());
    t.press("g");
    assert!(!t.screen().contains("zrušit stahování"));
    t.press("c");
    assert_eq!(t.message(), "Nic se nestahuje");

    let mut t = start("download-quit");
    t.press("q");
    let screen = t.screen();
    assert!(screen.contains("Stahování ještě neskončilo (1).") && !screen.contains("více panelů") && !t.app.quit, "{screen}");
    t.press("\nOabout:help\nq");
    let screen = t.screen();
    assert!(screen.contains("Je otevřeno více panelů (2).") && screen.contains("Stahování ještě") && screen.contains(" Ano "), "{screen}");
    t.press("a");
    assert!(t.app.quit);
    // S programem zmizí i nedokončený soubor.
    t.app.downloads.clear();
    assert!(t.downloaded("stazene").is_empty());
    let mut t = start("download-ctrl");
    t.ctrl('c');
    assert!(t.app.quit);
}

#[test]
fn changes_download_folder() {
    let (url, _) = serve("200 OK\r\nContent-Length: 5", b"obsah");
    let mut t = Tester::with_page("download-folder", &format!("<title>A</title><a href='{url}a.zip'>zip</a>"));
    let default = t.dir.join("stazene");
    t.press("Sjjjjjjjj");
    let screen = t.screen();
    assert!(screen.contains("Stahovat do") && screen.contains(&format!("{MAIN_SEPARATOR}stazene ")) && screen.contains("Enter změní složku"), "{screen}");
    // Šipky tu nemají co přepínat. Esc psaní zruší a zůstane v nabídce.
    t.key(KeyCode::Right, KeyModifiers::NONE);
    t.press("\nx\x1b");
    assert_eq!(t.app.settings_index(), Some(8));
    assert_eq!(t.app.download_dir.as_ref(), Some(&default));

    let write = |t: &mut Tester, text: &str| {
        t.press("\n");
        t.ctrl('u');
        t.press(text);
        let screen = t.screen();
        assert!(screen.contains("Nastavení") && screen.contains("Složka pro stažené soubory: "), "{screen}");
        t.press("\n");
    };
    let (new, file) = (t.dir.join("jiná složka"), t.dir.join("a.html"));
    write(&mut t, "jen/kousek");
    assert_eq!(t.message(), "Zadej celou cestu, nebo cestu od ~/");
    write(&mut t, file.to_str().unwrap());
    assert!(t.message().ends_with("a.html není složka"));
    assert_eq!(t.app.download_dir.as_ref(), Some(&default));
    write(&mut t, &format!("{}/", new.display()));
    assert_eq!(t.message(), "Složka zatím neexistuje, vytvoří se při prvním stažení");
    assert_eq!(start(&t.dir).download_dir.as_ref(), Some(&new));
    t.press("\x1b\tgd");
    t.finish_downloads();
    assert_eq!((t.downloaded("jiná složka"), t.downloaded("stazene")), (vec!["a.zip".to_string()], vec![]));
    t.press("Sjjjjjjjj");
    write(&mut t, "");
    assert_eq!((t.message(), t.app.download_dir.as_ref()), ("", Some(&default)));
    assert_eq!(start(&t.dir).download_dir, Some(default));
}

/// Zapne obnovování panelů v nabídce nastavení.
fn restore_tabs(t: &mut Tester) {
    t.press("Sjjjjj\n");
    assert!(t.screen().contains("Obnovit panely      zapnuté"), "{}", t.screen());
    t.press("\x1b");
}

impl Tester {
    /// Ukončí program a spustí ho znovu nad stejnými daty.
    fn restart(&mut self, url: Option<Url>) {
        self.app.save_tabs().unwrap();
        self.app.session = None;
        self.app = start(&self.dir);
        self.app.open_first(url);
    }

    fn titles(&self) -> Vec<String> {
        self.app.tabs.iter().map(|t| t.title().to_string()).collect()
    }
}

#[test]
fn restores_tabs() {
    let mut t = Tester::with_page("restore", &long("A"));
    t.write("b.html", &long("B"));
    t.press("jjjjj");
    let b = Request::get(t.url("b.html"));
    t.app.open_tab(b, false);
    t.wait();
    t.press("jjjOabout:help\n");
    // Bez zapnutého nastavení se nic neukládá a dotaz při ukončení zůstává.
    t.app.save_tabs().unwrap();
    assert!(!t.dir.join("session.json").exists());
    t.press("q");
    assert!(!t.app.quit);
    t.press("\n");
    restore_tabs(&mut t);
    t.press("gTq");
    assert!(t.app.quit, "panely se vrátí, není se na co ptát");

    t.restart(None);
    assert_eq!((t.titles(), t.app.tabs.index()), (vec!["A".into(), "B".into(), "Nápověda".into()], 1));
    // Načítá se jen panel na obrazovce.
    let loading = |t: &Tester| t.app.tabs.iter().map(|t| t.loading.is_some()).collect::<Vec<_>>();
    assert_eq!(loading(&t), [false, true, false]);
    t.wait();
    assert_eq!((t.title(), t.scroll()), ("B", 3));
    assert!(t.view().page.html.html().contains("řádek 50"));
    // Nenačtený panel se uloží tak, jak byl, i po zrušeném načítání.
    t.press(",\x1b");
    assert_eq!((loading(&t), t.message()), (vec![false; 3], "Načítání zrušeno"));
    t.press("j");
    t.restart(None);
    assert_eq!((t.titles().len(), t.app.tabs.index()), (3, 0));
    t.press("\x1br");
    assert_eq!(loading(&t), [true, false, false], "klávesa r to zkusí znovu");
    t.wait();
    assert_eq!((t.title(), t.scroll()), ("A", 5));
    t.press(",");
    assert_eq!(t.title(), "Nápověda");

    // Po vypnutí se uložené panely smažou.
    t.press("Sjjjjj\n\x1bq");
    assert!(!t.app.quit);
    t.app.save_tabs().unwrap();
    assert!(!t.dir.join("session.json").exists());
}

#[test]
fn restored_tab_survives_failure() {
    let mut t = Tester::with_page("restore-fail", &long("A"));
    restore_tabs(&mut t);
    t.press("jjjj");
    std::fs::remove_file(t.dir.join("a.html")).unwrap();
    for _ in 0..2 {
        t.restart(None);
        t.wait();
        assert!(t.screen().contains("Stránku se nepodařilo načíst"));
        assert_eq!(t.titles(), ["A"], "na liště zůstává původní název");
    }
    t.write("a.html", &long("A"));
    t.press("r");
    t.wait();
    assert_eq!((t.title(), t.scroll()), ("A", 4));
    // Od načtení se pamatuje skutečný stav.
    t.press("j");
    t.restart(None);
    t.wait();
    assert_eq!(t.scroll(), 5);
}

#[test]
fn other_runs_keep_saved_tabs() {
    let mut t = Tester::with_page("restore-other", "<title>A</title>");
    restore_tabs(&mut t);
    t.write("b.html", "<title>B</title>");
    let b = t.url("b.html");

    // Druhý Pavouk vedle prvního začne domovskou stránkou, nic neukládá a před ukončením se ptá.
    t.app.save_tabs().unwrap();
    let mut second = Tester { app: start(&t.dir), dir: t.dir.join("second") };
    second.app.open_first(None);
    assert_eq!(second.titles(), ["Pavouk"]);
    second.press("Oabout:help\nq");
    assert!(!second.app.quit && second.screen().contains("více panelů"));
    drop(t.app.session.take());
    second.app.save_tabs().unwrap();
    drop(second);

    // Spuštění s adresou otevře jen ji a uložené panely nechá na příště.
    t.restart(Some(b));
    t.wait();
    assert_eq!(t.titles(), ["B"]);
    t.press("Oabout:help\nq");
    assert!(!t.app.quit);
    t.press("\n");
    t.restart(None);
    t.wait();
    assert_eq!(t.titles(), ["A"]);

    std::fs::write(t.dir.join("session.json"), "nesmysl").unwrap();
    t.app.session = None;
    t.app = start(&t.dir);
    t.app.open_first(None);
    assert!(t.message().starts_with("Panely z minula nejdou obnovit: ") && t.title() == "Pavouk", "{}", t.message());
}

fn send(t: &mut Tester, kind: MouseEventKind, column: u16, row: u16) {
    t.app.event(Event::Mouse(MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE }));
}

/// Klikne na první výskyt textu na obrazovce.
fn click(t: &mut Tester, text: &str) {
    let screen = t.screen();
    let place = |(row, line): (usize, &str)| Some((line[..line.find(text)?].chars().count() as u16, row as u16));
    let (column, row) = screen.lines().enumerate().find_map(place).unwrap_or_else(|| panic!("{text}: {screen}"));
    send(t, MouseEventKind::Down(MouseButton::Left), column, row);
}

#[test]
fn outline_takes_mouse() {
    let mut t = chapters("outline-mouse");
    let line = |t: &Tester, heading: usize| t.view().layout.headings[heading].line;
    t.press("go");
    click(&mut t, "Skákavka");
    assert_eq!((outline(&t), t.scroll()), (None, line(&t, 2)));
    // Rámeček ani místo vedle okna nic nevybere a stránka pod oknem se neposouvá.
    t.press("go");
    let scroll = t.scroll();
    click(&mut t, "Osnova");
    send(&mut t, MouseEventKind::Down(MouseButton::Left), 1, 1);
    send(&mut t, MouseEventKind::ScrollDown, 1, 1);
    assert_eq!((outline(&t).unwrap().0.as_deref(), t.scroll()), (Some("Příklady"), scroll));
    send(&mut t, MouseEventKind::ScrollUp, 1, 1);
    assert_eq!(outline(&t).unwrap().0.as_deref(), Some("Skákavka"));
    // Při hledání se kliká do zúženého seznamu, prázdné místo pod ním nic nedělá.
    t.press("/kr");
    let bottom = t.screen().lines().position(|l| l.contains("celá osnova")).unwrap() as u16;
    send(&mut t, MouseEventKind::Down(MouseButton::Left), 40, bottom - 1);
    assert!(outline(&t).is_some());
    click(&mut t, "Křečík");
    assert_eq!((outline(&t), t.scroll()), (None, line(&t, 4)));

    // Dlouhá osnova je posunutá tak, aby byl vybraný nadpis uprostřed.
    let headings: String = (0..60).map(|n| format!("<h2>Kapitola {n}.</h2><p>{}</p>", "x<br>".repeat(30))).collect();
    let mut t = Tester::with_page("outline-mouse-long", &format!("<title>A</title>{headings}"));
    t.press("go");
    for _ in 0..30 {
        send(&mut t, MouseEventKind::ScrollDown, 40, 10);
    }
    click(&mut t, "Kapitola 33.");
    assert_eq!(t.scroll(), line(&t, 33));
}

#[test]
fn settings_take_mouse() {
    let mut t = Tester::with_page("settings-mouse", &long("A"));
    t.press("S");
    click(&mut t, "nejvýš 100 znaků");
    assert!(t.app.wide && start(&t.dir).wide && t.app.settings_index() == Some(1));
    click(&mut t, "Šířka textu");
    assert!(!t.app.wide);
    // Název okna, prázdný řádek, vysvětlivka ani místo vedle nic nepřepnou.
    let settings = |t: &Tester| Setting::ALL.map(|s| t.app.choice(s));
    let before = settings(&t);
    for text in ["Nastavení", "Kratší řádky", "Esc zavře", "řádek 1 "] {
        click(&mut t, text);
        assert_eq!((settings(&t), t.app.settings_index()), (before, Some(1)), "{text}");
    }
    let hint = t.screen().lines().position(|l| l.contains("Kratší řádky")).unwrap() as u16;
    send(&mut t, MouseEventKind::Down(MouseButton::Left), 40, hint - 1);
    assert_eq!(settings(&t), before);
    // Kolečko posouvá výběr, ne stránku.
    send(&mut t, MouseEventKind::ScrollDown, 40, 10);
    send(&mut t, MouseEventKind::ScrollDown, 40, 10);
    send(&mut t, MouseEventKind::ScrollUp, 40, 10);
    assert_eq!((t.app.settings_index(), t.scroll()), (Some(2), 0));
    click(&mut t, "Stahovat do");
    assert!(t.screen().contains("Složka pro stažené soubory: "));
    // Rozepsaná složka se kliknutím neztratí.
    t.press("x");
    click(&mut t, "Režim čtení");
    assert!(t.screen().contains("stazenex") && !t.app.reader);
}

#[test]
fn select_takes_mouse() {
    let options: String = (0..50).map(|n| format!("<option>volba {n}.")).collect();
    let mut t = Tester::with_page("select-mouse", &format!("<title>A</title><form><select name=s>{options}</select></form>"));
    let selected = |t: &Tester| t.view().page.fields[0].selected;
    t.press("\t\n");
    click(&mut t, "volba 7.");
    assert_eq!(selected(&t), 7);
    assert!(!t.screen().contains("volba 8."), "nabídka se zavřela");
    // Posunutá nabídka.
    t.press("\n");
    for _ in 0..30 {
        send(&mut t, MouseEventKind::ScrollDown, 1, 1);
    }
    send(&mut t, MouseEventKind::Down(MouseButton::Left), 1, 1);
    assert_eq!(selected(&t), 7, "kliknutí vedle nic nevybere");
    click(&mut t, "volba 25.");
    assert_eq!(selected(&t), 25);
}

#[test]
fn quit_question_takes_mouse() {
    let mut t = Tester::with_page("quit-mouse", "<title>A</title><p>text</p>");
    t.press("Oabout:help\nq");
    // Mezera mezi odpověďmi ani otázka neznamenají nic, kolečko odpověď nemění.
    click(&mut t, "  Ne ");
    click(&mut t, "Má se Pavouk");
    send(&mut t, MouseEventKind::ScrollDown, 1, 1);
    assert!(!t.app.quit && t.screen().contains("Má se Pavouk ukončit?"));
    click(&mut t, "Ne ");
    assert!(!t.app.quit && !t.screen().contains("Má se Pavouk ukončit?"));
    t.press("q");
    click(&mut t, "Ano");
    assert!(t.app.quit);
}

/// Otevře v panelu soubor `name` se stránkou, která se jmenuje `title`.
fn visit(t: &mut Tester, name: &str, title: &str) {
    t.write(name, &format!("<title>{title}</title><p>text</p>"));
    let url = t.url(name);
    t.press(&format!("o{url}\n"));
    t.wait();
    assert_eq!(t.title(), title);
}

#[test]
fn remembers_visited_pages() {
    let mut t = Tester::new("history");
    t.press("gi");
    assert_eq!(t.title(), "Historie");
    assert!(t.screen().contains("Zatím tu nic není."));
    visit(&mut t, "a.html", "První");
    visit(&mut t, "b.html", "Druhá");
    // Znovu načtená, vnitřní ani chybějící stránka do historie nepřibudou, stránka na pozadí ano.
    t.press("r");
    t.wait();
    t.press("?gh");
    let missing = t.url("neni.html");
    t.press(&format!("o{missing}\n"));
    t.wait();
    t.write("c.html", "<title>Třetí</title>");
    let c = Request::get(t.url("c.html"));
    t.app.open_tab(c, true);
    t.wait();
    let titles = |t: &Tester| t.app.history.visits().iter().map(|v| v.title.clone()).collect::<Vec<_>>();
    assert_eq!(titles(&t), ["První", "Druhá", "Třetí"]);

    // Přežije ukončení a obnovený panel se nepočítá jako nová návštěva.
    restore_tabs(&mut t);
    t.restart(None);
    t.wait();
    assert_eq!(titles(&t).len(), 3);
    t.press("gi");
    let screen = t.screen();
    // Na liště panelů je Třetí taky.
    let line = |text: &str| screen.lines().collect::<Vec<_>>().iter().rposition(|l| l.contains(text)).unwrap_or_else(|| panic!("{text}: {screen}"));
    assert!(line("Dnes") < line("Třetí") && line("Třetí") < line("Druhá") && line("Druhá") < line("První"), "{screen}");
    t.press("\t\t\n");
    t.wait();
    assert_eq!(t.title(), "Druhá");
}

#[test]
fn history_can_be_limited_and_cleared() {
    let mut t = Tester::new("history-settings");
    visit(&mut t, "a.html", "První");
    t.press("giS");
    let row = |t: &mut Tester, text: &str| {
        let screen = t.screen();
        assert!(screen.contains(text), "{text}: {screen}");
    };
    t.press("jjjjjj");
    row(&mut t, "Historie            rok ");
    row(&mut t, "Starší záznamy se smažou");
    t.press("\n");
    row(&mut t, "Historie            měsíc ");
    t.press("\n");
    row(&mut t, "Historie            vypnutá ");
    assert_eq!(start(&t.dir).history.keep, crate::history::Keep::Off);
    t.press("\x1b");
    visit(&mut t, "b.html", "Druhá");
    assert_eq!(t.app.history.visits().len(), 1);
    t.press("gi");
    row(&mut t, "Ukládání historie je vypnuté");
    row(&mut t, "První");

    // Smazání se ptá, předem je vybrané Ne a obě odpovědi se vrátí do nabídky.
    t.press("Sjjjjjjj");
    row(&mut t, "Smazat historii     záznamů: 1 ");
    for keys in ["\n", "\x1b", "n"] {
        t.press("\n");
        row(&mut t, "Opravdu smazat celou historii?");
        t.press(keys);
        assert_eq!((t.app.settings_index(), t.app.history.visits().len()), (Some(7), 1), "{keys:?}");
        assert!(!t.screen().contains("Opravdu"));
    }
    t.key(KeyCode::Right, KeyModifiers::NONE);
    assert!(!t.screen().contains("Opravdu"));
    // Myší stačí kliknout na řádek a na odpověď.
    click(&mut t, "Smazat historii");
    click(&mut t, "Ano");
    assert_eq!((t.app.settings_index(), t.message()), (Some(7), "Historie smazána"));
    assert!(t.app.history.visits().is_empty() && !t.dir.join("history.tsv").exists());
    t.press("\x1b");
    let screen = t.screen();
    assert!(screen.contains("Zatím tu nic není.") && !screen.contains("První"), "otevřená stránka s historií se změní hned: {screen}");
}

#[test]
fn address_suggests_known_pages() {
    let mut t = Tester::new("suggest");
    visit(&mut t, "a.html", "Zvíře křižák");
    t.press("b");
    visit(&mut t, "b.html", "Zvíře běžník");
    visit(&mut t, "c.html", "Čolek");
    let (a, b) = (t.url("a.html"), t.url("b.html"));
    let text = |t: &Tester| match &t.app.mode {
        super::Mode::Prompt(p) => p.text.iter().collect::<String>(),
        _ => String::new(),
    };
    // Jediné písmeno je málo.
    t.press("oz");
    assert!(!t.screen().contains("Záložky a historie"));
    t.press("vire");
    let screen = t.screen();
    let lines: Vec<&str> = screen.lines().collect();
    assert!(lines[20].contains("┐Záložky a historie┌") && lines[20].starts_with('├') && lines[20].ends_with('┤'), "{screen}");
    assert!(lines[21].contains("★ Zvíře křižák") && lines[22].contains("  Zvíře běžník") && lines[23].contains("hledání: zvire"), "{screen}");

    // Výběr doplní adresu a za posledním návrhem se vrátí napsaný text.
    t.press("\t");
    assert_eq!(text(&t), a.as_str());
    t.key(KeyCode::Down, KeyModifiers::NONE);
    assert_eq!(text(&t), b.as_str());
    t.press("\t");
    assert_eq!(text(&t), "zvire");
    t.key(KeyCode::Up, KeyModifiers::NONE);
    assert_eq!(text(&t), b.as_str());
    t.press("\n");
    t.wait();
    assert_eq!(t.title(), "Zvíře běžník");

    // Hledá se bez diakritiky a vybraný návrh jde upravit.
    t.press(":KRIZ\t");
    t.key(KeyCode::Backspace, KeyModifiers::NONE);
    assert_eq!(text(&t), a.as_str().strip_suffix('l').unwrap());
    t.press("l\n");
    t.wait();
    assert_eq!(t.title(), "Zvíře křižák");
    // Bez výběru platí to, co je napsané.
    t.press("oabout:help\n");
    assert_eq!(t.title(), "Nápověda");

    // Klikat jde i do nového panelu, vložený text hledá taky.
    t.press("O");
    t.app.event(Event::Paste("čolek".into()));
    click(&mut t, "Záložky a historie");
    assert_eq!(t.app.tabs.len(), 1);
    click(&mut t, "Čolek");
    t.wait();
    assert_eq!((t.title(), t.app.tabs.len()), ("Čolek", 2));

    // V jiných řádcích se nenapovídá a nízké okno návrhy zkrátí.
    t.press("/zvire");
    assert!(!t.screen().contains("Záložky a historie"));
    t.press("\x1bozvire");
    for height in 3..9 {
        let mut terminal = Terminal::new(TestBackend::new(20, height)).unwrap();
        terminal.draw(|f| t.app.draw(f)).unwrap();
        t.press("\t");
        terminal.draw(|f| t.app.draw(f)).unwrap();
    }
}

/// Otevře okno s vyhledávači.
fn open_engines(t: &mut Tester) {
    t.press("S");
    let steps = Setting::SearchEngines.position();
    t.press(&"j".repeat(steps));
    t.press("\n");
}

#[test]
fn edits_search_engines() {
    let mut t = Tester::with_page("engines", "<title>A</title>");
    let keywords = |t: &Tester| {
        assert_eq!(t.app.settings.engines(), start(&t.dir).settings.engines());
        t.app.settings.engines().list().iter().map(|e| e.keyword.clone()).collect::<Vec<_>>().join(" ")
    };
    t.press("S");
    assert!(t.screen().contains("Vyhledávače         DuckDuckGo"), "{}", t.screen());
    t.press("\x1b");
    open_engines(&mut t);
    let screen = t.screen();
    for text in ["┐Vyhledávače┌", "d    DuckDuckGo", "výchozí │", "w    Wikipedie", "https://html.duckduckgo.com/html/?q=%s", "┘Enter upraví", "Esc zpět└"] {
        assert!(screen.contains(text), "{text}: {screen}");
    }

    // Nový vyhledávač. Špatný údaj jde opravit, než se okno zeptá na další.
    t.press("aw\n");
    assert!(t.screen().contains("Tuhle zkratku už má Wikipedie.") && t.screen().contains("Zkratka: w"), "{}", t.screen());
    t.press(" x\n");
    assert!(t.screen().contains("jedno slovo bez mezer"));
    t.ctrl('u');
    t.press("x\n");
    assert!(t.screen().contains("Název: ") && t.screen().contains("Jméno do seznamu"));
    t.press("\na.cz\n");
    assert!(t.screen().contains("obsahovat %s") && t.screen().contains("Adresa: a.cz"));
    t.press("/%s\n");
    assert_eq!((keywords(&t).as_str(), t.app.engines_index(), t.message()), ("d w sz br gh x", Some(5), ""));
    assert!(t.screen().contains("x    x ") && t.screen().contains("https://a.cz/%s"), "{}", t.screen());

    // Mezerník, úprava, mazání. Esc uprostřed úprav nic nezmění.
    t.press(" ");
    assert_eq!((keywords(&t).as_str(), t.app.engines_index()), ("x d w sz br gh", Some(0)));
    t.press("\ny\nz\n\x1b");
    assert_eq!((keywords(&t).as_str(), t.app.engines_index()), ("x d w sz br gh", Some(0)));
    t.press("\ny\nz\n\n");
    assert_eq!(t.app.settings.engines().list()[0].name, "xz");
    click(&mut t, "Seznam");
    assert!(t.screen().contains("Zkratka: sz"));
    t.press("\x1bddd");
    assert_eq!((keywords(&t).as_str(), t.app.engines_index()), ("xy d w", Some(2)));
    t.press("ddd");
    assert_eq!((keywords(&t).as_str(), t.message()), ("xy", "Poslední vyhledávač smazat nejde"));
    t.press("\x1b");
    assert_eq!(t.app.settings_index(), Some(Setting::SearchEngines.position()));
}

#[test]
fn searches_through_chosen_engine() {
    let (url, _server) = serve("200 OK\r\nContent-Type: text/html\r\nContent-Length: 23", b"<title>Nalezeno</title>");
    let mut t = Tester::new("engine-search");
    open_engines(&mut t);
    t.press(&format!("ax\nX\n{url}x?%s\na"));
    t.press(&format!("v\nV\n{url}v?%s\n \x1b\x1b"));
    // Adresní řádek, nový panel i domovská stránka.
    for (keys, found) in [("ox a b\n", "x?a%20b"), ("ox\n", "v?x"), ("tx c\n", "x?c"), ("ghix č\n", "x?%C4%8D"), ("ghipavouk\n", "v?pavouk")] {
        t.press(keys);
        t.wait();
        assert_eq!((t.title(), t.view().page.url.as_str()), ("Nalezeno", format!("{url}{found}").as_str()), "{keys}");
    }
    // Cizí stránka se na domovské hledání napojit nesmí.
    let mut t = Tester::with_page("engine-foreign", "<title>A</title><form action='about:search'><input name=q></form>");
    t.press("ix\n");
    assert!(t.app.tabs.current().loading.is_none() && t.message().contains("about:"), "{}", t.message());
}

#[test]
fn search_engine_texts_fit() {
    for language in 1..Setting::Language.count() {
        crate::texts::choose(language);
        let mut t = Tester::with_page("engine-texts", "");
        crate::texts::choose(language);
        open_engines(&mut t);
        for keys in ["", "a", "\n", "x\n", "\n", "\n"] {
            t.press(keys);
            let screen = t.screen();
            // V záhlaví je zkrácená adresa stránky.
            assert!(!screen.lines().skip(1).any(|l| l.contains('…')), "{screen}");
        }
    }
}

#[test]
fn switches_theme() {
    use ratatui::style::{Color, Modifier};

    let mut t = Tester::with_page("theme", "<title>A</title><p>text <a href=b.html>odkaz</a>");
    let cells = |t: &mut Tester| {
        let mut terminal = Terminal::new(TestBackend::new(WIDTH, HEIGHT)).unwrap();
        terminal.draw(|f| t.app.draw(f)).unwrap();
        terminal.backend().buffer().clone()
    };
    let link = |t: &mut Tester| {
        let cells = cells(t);
        let cell = cells.content.iter().find(|c| c.modifier.contains(Modifier::UNDERLINED)).unwrap();
        (cell.fg, cell.bg)
    };
    t.app.truecolor = true;
    let (light, own) = (Color::Rgb(0x1d, 0x62, 0xeb), Color::Rgb(0xef, 0xf1, 0xf5));
    let plain = (Color::Blue, Color::Reset);
    // Terminál barvu neprozradil, bere se jako tmavý.
    assert_eq!(link(&mut t), plain);
    t.press("zt");
    assert_eq!((link(&mut t), t.message()), ((light, own), "Světlý vzhled"));
    assert!(cells(&mut t).content.iter().all(|c| c.bg == own), "vlastní pozadí má celá obrazovka");
    // Kurzor si Pavouk kreslí sám, ten z terminálu by na opačném pozadí nemusel být vidět.
    t.press("oab");
    assert!(cells(&mut t)[(26, HEIGHT - 1)].modifier.contains(Modifier::REVERSED), "{}", t.screen());
    t.press("\x1bzt");
    assert_eq!((link(&mut t), t.message()), (plain, "Tmavý vzhled"));

    // Ve světlém terminálu se jeho pozadí nechá být a opačný je tmavý.
    t.app.images.terminal = Some([255; 3]);
    assert_eq!(link(&mut t), (light, Color::Reset));
    t.press("zt");
    assert_eq!(link(&mut t), (Color::Rgb(0x89, 0xb4, 0xfa), Color::Rgb(0x1e, 0x1e, 0x2e)));
    t.press("ztSjjj");
    let screen = t.screen();
    assert!(screen.contains("Vzhled              podle terminálu") && screen.contains("Terminál má světlé pozadí."), "{screen}");
    // Klávesa platí do ukončení, nabídka ukládá.
    assert_eq!(start(&t.dir).choice(Setting::Theme), 0);
    t.press("\n\n");
    assert!(t.screen().contains("Vzhled              světlý"));
    assert_eq!(start(&t.dir).choice(Setting::Theme), 2);
}

#[test]
fn draws_embedded_and_linked_svg() {
    use ratatui::style::Color;

    let svg = |color| format!("<svg xmlns='http://www.w3.org/2000/svg' width='200' height='100'><rect width='100' height='100' fill='{color}'/></svg>");
    let mut t = Tester::with_page("svg", &format!("{}<img src=b.svg alt=kresba>", svg("#ff0000")));
    t.write("b.svg", &svg("#000000"));
    t.app.images.terminal = Some([0; 3]);
    let mut colors = || {
        let mut terminal = Terminal::new(TestBackend::new(WIDTH, HEIGHT)).unwrap();
        for _ in 0..500 {
            t.app.images.collect();
            t.app.fit();
            terminal.draw(|f| t.app.draw(f)).unwrap();
            if t.view().layout.pictures.len() == 2 && !t.app.images.busy() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let cells = terminal.backend().buffer().content.iter();
        cells.filter_map(|c| if let Color::Rgb(r, g, b) = c.bg { Some([r, g, b]) } else { None }).collect::<HashSet<_>>()
    };
    let drawn = colors();
    // Červená je na černé vidět, černá kresba ze souboru dostala světlou podložku.
    assert!(drawn.contains(&[255, 0, 0]) && drawn.contains(&[0; 3]) && drawn.contains(&crate::theme::LIGHT), "{drawn:?}");

    let address = t.url("b.svg");
    let page = crate::net::fetch(&t.app.agent, &Request::get(address.clone()), false, &AtomicBool::new(false)).unwrap();
    assert_eq!(page.html, crate::pages::image_page(&address));
}

#[test]
fn opens_feed_of_page() {
    let feed = |title: &str| format!("<rss><channel><title>{title}</title><item><title>Článek</title><link>a.html</link></item></channel></rss>");
    let link = |href: &str, title: &str| format!("<link rel=alternate type='application/rss+xml' href='{href}' title='{title}'>");
    let mut t = Tester::with_page("feed", &format!("<title>A</title>{}", link("prvni.xml", "")));
    t.write("prvni.xml", &feed("První"));
    t.press("gf");
    t.wait();
    assert_eq!(t.title(), "První");
    assert!(t.screen().starts_with("╭─┐\u{f09e} První┌"), "{}", t.screen());
    // Záložka kanálu má ikonu taky.
    t.press("bB");
    assert!(t.screen().contains("• \u{f09e} První"), "{}", t.screen());
    t.press("gh");
    assert!(t.screen().contains("• \u{f09e} První"), "{}", t.screen());
    t.press("HH");
    assert_eq!(t.title(), "První");
    // Kanál sám už žádný další nenabízí, z článku se dá vrátit.
    t.press("gf");
    assert_eq!(t.message(), "Stránka nenabízí žádný kanál RSS ani Atom");
    t.press("\t\n");
    t.wait();
    assert_eq!(t.title(), "A");
    assert!(!t.screen().contains('\u{f09e}'));

    let html = format!("<title>A</title>{}{}{}", link("prvni.xml", "Články"), link("druhy.xml", ""), link("javascript:x", "Nic"));
    let mut t = Tester::with_page("feeds", &html);
    t.write("prvni.xml", &feed("První"));
    t.write("druhy.xml", &feed("Druhý"));
    t.press("gf");
    let screen = t.screen();
    for text in ["┐Kanály stránky┌", "│ Články", "/druhy.xml", "/prvni.xml", "Esc zavře└"] {
        assert!(screen.contains(text), "{text}: {screen}");
    }
    assert!(!screen.contains("Nic"));
    t.press("jjj\n");
    t.wait();
    assert_eq!(t.title(), "Druhý");
    t.press("Hgf");
    click(&mut t, "Články");
    t.wait();
    assert_eq!(t.title(), "První");
    t.press("Hgf\x1bj");
    assert!(matches!(t.app.mode, super::Mode::Normal) && !t.screen().contains("Kanály stránky"));
    // Web nesmí kanálem otevřít místní soubor.
    let url = Url::parse("https://a.cz/").unwrap();
    let html = link("file:///etc/hosts", "Soubor");
    t.app.show(Page::new(Request::get(url.clone()), Response { url, status: 200, html, pdf: None }), Nav::Push);
    t.press("gf");
    assert_eq!(t.message(), "Stránka nenabízí žádný kanál RSS ani Atom");
}

#[test]
fn shortcut_hints_fit() {
    for language in 1..Setting::Language.count() {
        let mut t = Tester::with_page("prefix-texts", "");
        crate::texts::choose(language);
        for keys in ["g", "z", "y"] {
            t.press(keys);
            let screen = t.screen();
            assert!(!screen.lines().last().unwrap().contains('…'), "{screen}");
            t.press("\x1b");
        }
    }
}
