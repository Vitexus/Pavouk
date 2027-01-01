//! Klávesy a myš.

use ratatui::crossterm::event::{
    Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::layout::{Margin, Position, Rect};

use super::App;
use super::engines::Part;
use super::tabs::Nav;
use super::suggest::Suggest;
use super::view::Found;
use crate::feed::Link;
use crate::keys::{self, Action};
use crate::net::{self, Request};
use crate::page::Kind;
use crate::pages::about;
use crate::settings::Setting;
use crate::texts::t;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum PromptKind {
    Address,
    /// Adresa zadaná po dvojtečce. Na rozdíl od ostatních rozumí i `q`.
    Command,
    NewTab,
    Search,
    Field(usize),
    /// Hledání v osnově. Pamatuje si nadpis, který byl vybraný před ním.
    Heading(usize),
    /// Složka pro stažené soubory, píše se v nabídce nastavení.
    DownloadDir,
    /// Údaj o vyhledávači, píše se v okně s vyhledávači.
    Engine(Part),
}

pub(super) struct Prompt {
    pub(super) kind: PromptKind,
    pub(super) text: Vec<char>,
    pub(super) cursor: usize,
    pub(super) suggest: Suggest,
}

/// Otázka, na kterou se odpovídá Ano, nebo Ne.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Question {
    Quit,
    ClearHistory,
}

pub(super) enum Mode {
    Normal,
    /// Čeká se na druhou klávesu zkratky, která začíná tímto písmenem.
    Prefix(char),
    Prompt(Prompt),
    Hints { typed: String, new_tab: bool },
    Select { field: usize, index: usize },
    Settings { index: usize },
    /// Okno s vyhledávači, otevírá se z nastavení.
    Engines { index: usize },
    /// Výběr kanálu, když jich stránka nabízí víc.
    Feeds { index: usize, links: Vec<Link> },
    /// Osnova stránky s vybraným nadpisem. Když se v ní hledá, nahradí ji `PromptKind::Heading`.
    Outline { index: usize },
    /// `yes` je právě vybraná odpověď.
    Ask { question: Question, yes: bool },
}

impl Prompt {
    fn insert(&mut self, c: char) {
        self.text.insert(self.cursor, c);
        self.cursor += 1;
    }

    /// Klávesy pro úpravu textu.
    fn edit(&mut self, key: KeyEvent) {
        let (ctrl, alt) = (key.modifiers.contains(KeyModifiers::CONTROL), key.modifiers.contains(KeyModifiers::ALT));
        match key.code {
            KeyCode::Backspace if self.cursor > 0 => {
                self.cursor -= 1;
                self.text.remove(self.cursor);
            }
            KeyCode::Delete if self.cursor < self.text.len() => {
                self.text.remove(self.cursor);
            }
            KeyCode::Left => self.cursor = self.cursor.saturating_sub(1),
            KeyCode::Right => self.cursor = (self.cursor + 1).min(self.text.len()),
            KeyCode::Home => self.cursor = 0,
            KeyCode::End => self.cursor = self.text.len(),
            KeyCode::Char('a') if ctrl => self.cursor = 0,
            KeyCode::Char('e') if ctrl => self.cursor = self.text.len(),
            KeyCode::Char('u') if ctrl => {
                self.text.drain(..self.cursor);
                self.cursor = 0;
            }
            KeyCode::Char('w') if ctrl => {
                let mut start = self.cursor;
                while start > 0 && self.text[start - 1].is_whitespace() {
                    start -= 1;
                }
                while start > 0 && !self.text[start - 1].is_whitespace() {
                    start -= 1;
                }
                self.text.drain(start..self.cursor);
                self.cursor = start;
            }
            // Ctrl+Alt je na české klávesnici AltGr.
            KeyCode::Char(c) if !ctrl || alt => self.insert(c),
            _ => {}
        }
    }
}

impl App {
    pub(super) fn event(&mut self, event: Event) {
        match event {
            Event::Key(key) if key.kind != KeyEventKind::Release => self.key(key),
            Event::Mouse(mouse) => self.mouse(mouse),
            Event::Paste(text) => {
                if let Mode::Prompt(p) = &mut self.mode {
                    let multiline = matches!(p.kind, PromptKind::Field(i) if self.tabs.view().page.fields[i].kind == Kind::TextArea);
                    for c in text.replace("\r\n", "\n").replace('\r', "\n").chars() {
                        if !c.is_control() || c == '\n' && multiline {
                            p.insert(c);
                        }
                    }
                    self.suggest();
                }
            }
            _ => {}
        }
    }

    pub(super) fn prompt(&mut self, kind: PromptKind, text: &str) {
        let text: Vec<char> = text.chars().collect();
        self.mode = Mode::Prompt(Prompt { kind, cursor: text.len(), text, suggest: Suggest::default() });
    }

    fn key(&mut self, key: KeyEvent) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if ctrl && key.code == KeyCode::Char('c') {
            self.quit = true;
            return;
        }
        match &mut self.mode {
            Mode::Normal => self.key_normal(key),
            Mode::Prefix(first) => {
                let first = *first;
                self.key_prefix(first, key);
            }
            Mode::Prompt(_) => self.key_prompt(key),
            Mode::Hints { .. } => self.key_hints(key),
            Mode::Settings { index } => {
                let index = *index;
                self.key_settings(key, index);
            }
            Mode::Engines { index } => {
                let index = *index;
                self.key_engines(key, index);
            }
            Mode::Feeds { .. } => self.key_feeds(key),
            Mode::Outline { .. } => self.key_outline(key),
            Mode::Ask { question, yes } => {
                let (question, yes) = (*question, *yes);
                self.key_ask(key, question, yes);
            }
            Mode::Select { field, index } => {
                let field = *field;
                let count = match &self.tabs.view().page.fields[field].kind {
                    Kind::Select(options) => options.len(),
                    _ => 0,
                };
                match key.code {
                    KeyCode::Down | KeyCode::Char('j') => *index = (*index + 1).min(count.saturating_sub(1)),
                    KeyCode::Up | KeyCode::Char('k') => *index = index.saturating_sub(1),
                    KeyCode::Home => *index = 0,
                    KeyCode::End => *index = count.saturating_sub(1),
                    KeyCode::Enter => {
                        self.tabs.view_mut().page.fields[field].selected = *index;
                        self.mode = Mode::Normal;
                        self.tabs.view_mut().refresh(&self.images);
                    }
                    KeyCode::Esc | KeyCode::Char('q') => self.mode = Mode::Normal,
                    _ => {}
                }
            }
        }
    }

    fn key_normal(&mut self, key: KeyEvent) {
        self.message = None;
        let unconfirmed = self.unconfirmed.take();
        let Some(name) = keys::name(key) else { return };
        if let KeyCode::Char(first) = key.code && name.len() == 1 && keys::is_prefix(first) {
            self.mode = Mode::Prefix(first);
        } else if let Some(action) = keys::action(&name) {
            self.act(action, unconfirmed == Some(action));
        }
    }

    /// Druhá klávesa zkratky. Cokoli jiného než písmeno ji zruší.
    fn key_prefix(&mut self, first: char, key: KeyEvent) {
        self.mode = Mode::Normal;
        let KeyCode::Char(second) = key.code else { return };
        if key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) {
            return;
        }
        match keys::action(&format!("{first}{second}")) {
            Some(action) => self.act(action, false),
            None => self.message = Some((t().messages.unknown_shortcut)(&format!("{first}{second}"))),
        }
    }

    /// Provede akci. Nebezpečné jen požádají o potvrzení, dokud nejsou `confirmed` druhým stiskem.
    fn act(&mut self, action: Action, confirmed: bool) {
        let tab = self.tabs.current_mut();
        let pending = tab.pending.is_some();
        let view = &mut tab.view;
        let page = view.step();
        match action {
            Action::Help => self.navigate(about("help"), Nav::Push),
            Action::Quit => self.ask_to_quit(),

            Action::LineDown => view.scroll_by(1),
            Action::LineUp => view.scroll_by(-1),
            Action::HalfDown => view.scroll_by(page / 2),
            Action::HalfUp => view.scroll_by(-page / 2),
            Action::PageDown => view.scroll_by(page),
            Action::PageUp => view.scroll_by(-page),
            Action::Top => view.scroll_to(0),
            Action::Bottom => view.scroll_to(usize::MAX),
            Action::MainContent => match view.layout.main {
                Some(line) => view.scroll_to(line),
                None => self.message = Some(t().messages.no_main_content.into()),
            },
            Action::Outline => self.open_outline(),
            Action::Search => self.prompt(PromptKind::Search, ""),
            Action::FindNext => self.find(true, false),
            Action::FindPrevious => self.find(false, false),

            Action::Address => self.prompt(PromptKind::Address, ""),
            Action::Command => self.prompt(PromptKind::Command, ""),
            Action::EditAddress => {
                let url = view.page.url.to_string();
                self.prompt(PromptKind::Address, &url);
            }
            Action::NextItem => view.move_focus(true),
            Action::PreviousItem => view.move_focus(false),
            Action::Activate => self.activate(),
            Action::EditField => self.edit_field(),
            Action::Hints | Action::HintsNewTab if view.visible_items().is_empty() => {
                self.message = Some(t().messages.no_link_on_screen.into());
            }
            Action::Hints => self.mode = Mode::Hints { typed: String::new(), new_tab: false },
            Action::HintsNewTab => self.mode = Mode::Hints { typed: String::new(), new_tab: true },
            Action::SubmitForm => match view.focused_field() {
                Some(field) => self.submit(field),
                None => self.message = Some(t().messages.select_field_first.into()),
            },
            Action::Back => self.history(true),
            Action::Forward => self.history(false),
            Action::Home => self.navigate(about("home"), Nav::Push),
            Action::Reload if pending => self.wake(),
            Action::Reload if view.page.request.post.is_some() && !confirmed => {
                self.unconfirmed = Some(action);
                self.message = Some(t().messages.confirm_resend.into());
            }
            Action::Reload => {
                let request = view.page.request.clone();
                self.navigate(request, Nav::Replace);
            }
            Action::JavaScript => self.load_with_js(),
            Action::Feed => self.open_feed(),
            Action::CopyAddress => self.copy_address(),
            Action::OpenExternal => self.open_external(),
            Action::Download => self.download(),
            Action::CancelDownload => self.cancel_download(),
            Action::Cancel => {
                view.focus = None;
                if self.tabs.current_mut().stop() {
                    self.message = Some(t().messages.loading_cancelled.into());
                }
                self.search.clear();
            }

            Action::NewTab => self.prompt(PromptKind::NewTab, ""),
            Action::OpenInBackground => match view.focus {
                Some(item) => self.open_in_background(item),
                None => self.message = Some(t().messages.select_link_first.into()),
            },
            Action::PreviousTab => self.step_tab(false),
            Action::NextTab => self.step_tab(true),
            Action::SwitchTab(to) => self.switch(to),
            Action::CloseTab => self.close_tab(),
            Action::ReopenTab => self.reopen_tab(),

            Action::ToggleBookmark => self.toggle_bookmark(),
            Action::Bookmarks => self.navigate(about("bookmarks"), Nav::Push),
            Action::History => self.navigate(about("history"), Nav::Push),
            Action::Images => self.step(Setting::Images, true),
            Action::Wide => self.step(Setting::Wide, true),
            Action::Reader => self.step(Setting::Reader, true),
            Action::Theme => self.toggle_theme(),
            Action::Settings => self.mode = Mode::Settings { index: 0 },
            Action::ClearCookies if confirmed => {
                self.message = Some(match self.cookies.clear(&self.agent) {
                    Ok(()) => t().messages.cookies_cleared.into(),
                    Err(e) => (t().messages.cookies_not_cleared)(&e),
                });
            }
            Action::ClearCookies => {
                self.unconfirmed = Some(action);
                self.message = Some(t().messages.confirm_clear_cookies.into());
            }
        }
    }

    /// Skončí, ale stahování ani více panelů, které se příště nevrátí, nezavře bez dotazu.
    fn ask_to_quit(&mut self) {
        if self.tabs.len() > 1 && !self.keeps_tabs() || !self.downloads.is_empty() {
            self.mode = Mode::Ask { question: Question::Quit, yes: false };
        } else {
            self.quit = true;
        }
    }

    fn key_ask(&mut self, key: KeyEvent, question: Question, yes: bool) {
        // Odpověď jde vybrat i prvním písmenem.
        let starts = |answer: &str, c: char| answer.to_lowercase().starts_with(c.to_ascii_lowercase());
        let plain = !key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
        match key.code {
            KeyCode::Left | KeyCode::Right | KeyCode::Tab | KeyCode::BackTab => self.mode = Mode::Ask { question, yes: !yes },
            KeyCode::Enter => self.answer(question, yes),
            KeyCode::Esc => self.answer(question, false),
            KeyCode::Char(c) if plain && starts(t().question.yes, c) => self.answer(question, true),
            KeyCode::Char(c) if plain && starts(t().question.no, c) => self.answer(question, false),
            _ => {}
        }
    }

    fn answer(&mut self, question: Question, yes: bool) {
        // Otázka z nabídky nastavení se vrátí do ní.
        self.mode = self.settings_index().map_or(Mode::Normal, |index| Mode::Settings { index });
        match question {
            Question::Quit => self.quit = yes,
            Question::ClearHistory if yes => self.clear_history(),
            Question::ClearHistory => {}
        }
    }

    fn clear_history(&mut self) {
        self.message = Some(match self.history.clear() {
            Ok(()) => t().history.cleared.into(),
            Err(e) => (t().history.not_cleared)(&e),
        });
        for view in self.tabs.views_mut().filter(|view| view.page.url.path() == "history") {
            view.rebuild(&self.bookmarks, &self.history, &self.images);
        }
    }

    /// Vybraný řádek nastavení, pokud je nabídka otevřená.
    pub(super) fn settings_index(&self) -> Option<usize> {
        match &self.mode {
            Mode::Settings { index } => Some(*index),
            Mode::Prompt(p) if p.kind == PromptKind::DownloadDir => Some(Setting::DownloadDir.position()),
            Mode::Ask { question: Question::ClearHistory, .. } => Some(Setting::ClearHistory.position()),
            _ => None,
        }
    }

    fn key_settings(&mut self, key: KeyEvent, index: usize) {
        self.message = None;
        let last = Setting::ALL.len() - 1;
        let index = match key.code {
            KeyCode::Down | KeyCode::Char('j') => (index + 1).min(last),
            KeyCode::Up | KeyCode::Char('k') => index.saturating_sub(1),
            KeyCode::Home => 0,
            KeyCode::End => last,
            KeyCode::Enter | KeyCode::Char(' ') if Setting::ALL[index] == Setting::DownloadDir => return self.ask_download_dir(),
            KeyCode::Enter | KeyCode::Char(' ') if Setting::ALL[index] == Setting::ClearHistory => {
                self.mode = Mode::Ask { question: Question::ClearHistory, yes: false };
                return;
            }
            KeyCode::Enter | KeyCode::Char(' ') if Setting::ALL[index] == Setting::SearchEngines => {
                self.mode = Mode::Engines { index: 0 };
                return;
            }
            KeyCode::Left | KeyCode::Right if Setting::ALL[index].count() == 0 => index,
            KeyCode::Enter | KeyCode::Char(' ') | KeyCode::Left | KeyCode::Right => {
                let setting = Setting::ALL[index];
                self.step(setting, key.code != KeyCode::Left);
                if let Err(e) = self.settings.set(setting, self.choice(setting)) {
                    self.message = Some((t().storage.settings_not_saved)(&e));
                }
                index
            }
            KeyCode::Esc | KeyCode::Char('q' | 'S') => {
                self.mode = Mode::Normal;
                return;
            }
            _ => index,
        };
        self.mode = Mode::Settings { index };
    }

    fn key_hints(&mut self, key: KeyEvent) {
        let items = self.tabs.view().visible_items();
        let Mode::Hints { typed, new_tab } = &mut self.mode else { return };
        let new_tab = *new_tab;
        let mut confirm = false;
        match key.code {
            KeyCode::Char(c) if c.is_ascii_digit() => typed.push(c),
            KeyCode::Backspace if !typed.is_empty() => {
                typed.pop();
            }
            KeyCode::Enter => confirm = true,
            _ => {
                self.mode = Mode::Normal;
                return;
            }
        }
        if typed.is_empty() {
            return;
        }
        let n: usize = typed.parse().unwrap_or(0);
        if n == 0 || n > items.len() {
            self.mode = Mode::Normal;
            self.message = Some(t().messages.no_such_number.into());
        } else if confirm || n * 10 > items.len() {
            self.mode = Mode::Normal;
            if new_tab {
                self.open_in_background(items[n - 1]);
            } else {
                self.tabs.view_mut().focus = Some(items[n - 1]);
                self.activate();
            }
        }
    }

    fn key_prompt(&mut self, key: KeyEvent) {
        let Mode::Prompt(p) = &mut self.mode else { return };
        let in_outline = matches!(p.kind, PromptKind::Heading(_));
        let suggests = p.suggest.any();
        match key.code {
            KeyCode::Esc => self.close_prompt(),
            KeyCode::Backspace if p.text.is_empty() => self.close_prompt(),
            KeyCode::Enter if key.modifiers.contains(KeyModifiers::ALT) => {
                if matches!(p.kind, PromptKind::Field(i) if self.tabs.view().page.fields[i].kind == Kind::TextArea) {
                    p.insert('\n');
                }
            }
            KeyCode::Enter => {
                let (kind, text) = (p.kind, p.text.iter().collect::<String>());
                self.mode = Mode::Normal;
                self.confirm(kind, text);
            }
            KeyCode::Down | KeyCode::Up | KeyCode::PageDown | KeyCode::PageUp if in_outline => self.move_in_outline(key.code),
            KeyCode::Down | KeyCode::Tab if suggests => self.step_suggestion(true),
            KeyCode::Up | KeyCode::BackTab if suggests => self.step_suggestion(false),
            _ => {
                let before = p.text.clone();
                p.edit(key);
                if p.text != before {
                    self.suggest();
                }
            }
        }
    }

    /// Zahodí rozepsaný text. Z hledání v osnově se vrátí k celé osnově, ze složky k nastavení a z vyhledávače k jejich seznamu.
    fn close_prompt(&mut self) {
        if let Some(index) = self.engines_index() {
            self.message = None;
            self.mode = Mode::Engines { index };
            return;
        }
        if let Some(index) = self.settings_index() {
            self.mode = Mode::Settings { index };
            return;
        }
        self.mode = match self.outline() {
            Some(outline) => Mode::Outline { index: outline.heading().unwrap_or(outline.index) },
            None => Mode::Normal,
        };
    }

    fn find(&mut self, forward: bool, include_current: bool) {
        if self.search.is_empty() {
            return;
        }
        match self.tabs.view_mut().find(&self.search, forward, include_current) {
            Found::Moved => {}
            Found::AlreadyVisible => self.message = Some(t().messages.already_visible.into()),
            Found::Nowhere => self.message = Some((t().messages.not_found)(&self.search)),
        }
    }

    fn confirm(&mut self, kind: PromptKind, text: String) {
        match kind {
            PromptKind::Command if text.trim() == "q" => self.ask_to_quit(),
            PromptKind::Address | PromptKind::Command => {
                if let Some(url) = net::parse_input(&text, &self.settings.engines()) {
                    self.navigate(Request::get(url), Nav::Push);
                }
            }
            PromptKind::NewTab => {
                let request = net::parse_input(&text, &self.settings.engines()).map_or_else(|| about("home"), Request::get);
                self.open_tab(request, false);
            }
            PromptKind::Search => {
                self.search = text;
                self.find(true, true);
            }
            PromptKind::DownloadDir => self.set_download_dir(&text),
            PromptKind::Engine(part) => self.confirm_engine(part, &text),
            PromptKind::Heading(index) => self.go_to_heading(index, &text),
            PromptKind::Field(i) => {
                self.tabs.view_mut().page.fields[i].value = text;
                self.tabs.view_mut().refresh(&self.images);
                // Jediné textové pole (typicky hledání) se Enterem rovnou odešle.
                let f = &self.tabs.view().page.fields[i];
                if f.kind != Kind::TextArea && f.form.is_some() && self.tabs.view().page.text_inputs(i) == 1 {
                    self.submit(i);
                } else {
                    self.tabs.view_mut().move_focus(true);
                }
            }
        }
    }

    /// Myš v nabídce nad stránkou: kliknutí znamená totéž co výběr a Enter, kolečko posouvá výběr.
    fn mouse_in_window(&mut self, mouse: MouseEvent) {
        let press = |app: &mut Self, code| app.key(KeyEvent::from(code));
        let menu = matches!(self.mode, Mode::Settings { .. } | Mode::Engines { .. } | Mode::Feeds { .. } | Mode::Select { .. });
        let at = Position::new(mouse.column, mouse.row);
        match mouse.kind {
            MouseEventKind::Down(MouseButton::Left) => {}
            MouseEventKind::ScrollDown if menu => return press(self, KeyCode::Down),
            MouseEventKind::ScrollUp if menu => return press(self, KeyCode::Up),
            _ => return,
        }
        // Řádek nabídky pod myší, pokud leží v okně o daném počtu řádků.
        let row = |area: Rect, rows: u16, first: usize| {
            let inner = Rect { height: rows, ..area.inner(Margin::new(1, 1)) };
            inner.contains(at).then(|| first + (at.y - inner.y) as usize)
        };
        match self.mode {
            Mode::Settings { index } => {
                let (area, rows, first) = self.settings_window(index);
                if let Some(index) = row(area, rows, first) {
                    self.mode = Mode::Settings { index };
                    press(self, KeyCode::Enter);
                }
            }
            Mode::Engines { index } => {
                let (area, rows, first) = self.engines_window(index);
                if let Some(index) = row(area, rows, first) {
                    self.mode = Mode::Engines { index };
                    press(self, KeyCode::Enter);
                }
            }
            Mode::Feeds { index, ref links } => {
                let (area, rows, first) = self.feeds_window(index, links.len());
                if let (Some(to), Mode::Feeds { index, .. }) = (row(area, rows, first), &mut self.mode) {
                    *index = to;
                    press(self, KeyCode::Enter);
                }
            }
            Mode::Select { field, index } => {
                let (area, first) = self.select_window(field, index);
                if let Some(index) = row(area, area.height.saturating_sub(2), first) {
                    self.mode = Mode::Select { field, index };
                    press(self, KeyCode::Enter);
                }
            }
            Mode::Ask { question, .. } => {
                if let Some(answer) = self.answers(question).iter().position(|place| place.contains(at)) {
                    self.answer(question, answer == 0);
                }
            }
            Mode::Prompt(_) => {
                let area = self.suggestions_area();
                if area.contains(at) {
                    self.select_suggestion(Some((at.y - area.y) as usize));
                    press(self, KeyCode::Enter);
                }
            }
            _ => {}
        }
    }

    fn mouse(&mut self, mouse: MouseEvent) {
        if let Mode::Prefix(_) = self.mode {
            // Samotný pohyb myši rozepsanou zkratku nezruší.
            if matches!(mouse.kind, MouseEventKind::Moved) {
                return;
            }
            self.mode = Mode::Normal;
        }
        if let Some(outline) = self.outline() {
            return self.mouse_in_outline(&outline, mouse);
        }
        if !matches!(self.mode, Mode::Normal) {
            return self.mouse_in_window(mouse);
        }
        match mouse.kind {
            MouseEventKind::ScrollDown => self.tabs.view_mut().scroll_by(3),
            MouseEventKind::ScrollUp => self.tabs.view_mut().scroll_by(-3),
            MouseEventKind::Down(MouseButton::Left) if self.tab_row.contains((mouse.column, mouse.row).into()) => {
                let column = mouse.column - self.tab_row.x;
                let bar = self.tabs.bar(self.tab_row.width);
                if let Some(hit) = bar.iter().find(|(_, x, w)| (*x..x + w).contains(&column)) {
                    self.switch(hit.0);
                }
            }
            MouseEventKind::Down(button @ (MouseButton::Left | MouseButton::Middle)) => {
                let left = self.left();
                if mouse.row < self.area.y || mouse.row >= self.area.bottom() || mouse.column < left {
                    return;
                }
                let y = self.tabs.view().scroll + (mouse.row - self.area.y) as usize;
                let column = (mouse.column - left) as usize;
                if let Some(item) = self.tabs.view().item_at(y, column) {
                    self.message = None;
                    if button == MouseButton::Middle {
                        return self.open_in_background(item);
                    }
                    self.tabs.view_mut().focus = Some(item);
                    self.activate();
                }
            }
            _ => {}
        }
    }
}
