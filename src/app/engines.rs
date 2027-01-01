//! Okno s vyhledávači a jejich zkratkami.

use ratatui::crossterm::event::{KeyCode, KeyEvent};

use super::App;
use super::input::{Mode, PromptKind};
use crate::engines::Engine;
use crate::page::clean;
use crate::settings::Setting;
use crate::texts::t;

/// Údaj o vyhledávači, který se právě píše. Ptá se na ně v tomto pořadí.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Part {
    Keyword,
    Name,
    Url,
}

/// Rozepsaný vyhledávač.
#[derive(Default)]
pub(super) struct Draft {
    engine: Engine,
    /// Původní zkratka, u nového vyhledávače chybí.
    old: Option<String>,
    /// Řádek vybraný v okně.
    index: usize,
}

impl App {
    /// Vybraný řádek, pokud je okno s vyhledávači otevřené.
    pub(super) fn engines_index(&self) -> Option<usize> {
        match &self.mode {
            Mode::Engines { index } => Some(*index),
            Mode::Prompt(p) if matches!(p.kind, PromptKind::Engine(_)) => Some(self.draft.index),
            _ => None,
        }
    }

    pub(super) fn key_engines(&mut self, key: KeyEvent, index: usize) {
        self.message = None;
        let engines = self.settings.engines();
        let last = engines.list().len() - 1;
        let index = index.min(last);
        let engine = engines.list()[index].clone();
        self.mode = Mode::Engines {
            index: match key.code {
                KeyCode::Down | KeyCode::Char('j') => (index + 1).min(last),
                KeyCode::Up | KeyCode::Char('k') => index.saturating_sub(1),
                KeyCode::Home => 0,
                KeyCode::End => last,
                KeyCode::Enter => return self.edit_engine(Draft { old: Some(engine.keyword.clone()), engine, index }),
                KeyCode::Char('a') => return self.edit_engine(Draft { index, ..Draft::default() }),
                KeyCode::Char('d') | KeyCode::Delete if last == 0 => {
                    self.message = Some(t().engines.last_one.into());
                    index
                }
                KeyCode::Char('d') | KeyCode::Delete => {
                    self.report(|app| app.settings.change_engines(|e| e.remove(&engine.keyword)));
                    index.min(self.settings.engines().list().len() - 1)
                }
                KeyCode::Char(' ') => {
                    self.report(|app| app.settings.change_engines(|e| e.make_default(&engine.keyword)));
                    self.settings.engines().position(&engine.keyword).unwrap_or(0)
                }
                KeyCode::Esc | KeyCode::Char('q') => {
                    self.mode = Mode::Settings { index: Setting::SearchEngines.position() };
                    return;
                }
                _ => index,
            },
        };
    }

    /// Provede změnu nastavení a případnou chybu ukáže.
    fn report(&mut self, change: impl FnOnce(&mut Self) -> std::io::Result<()>) {
        if let Err(e) = change(self) {
            self.message = Some((t().storage.settings_not_saved)(&e));
        }
    }

    fn edit_engine(&mut self, draft: Draft) {
        self.draft = draft;
        self.ask_engine(Part::Keyword);
    }

    fn ask_engine(&mut self, part: Part) {
        let engine = &self.draft.engine;
        let text = match part {
            Part::Keyword => &engine.keyword,
            Part::Name => &engine.name,
            Part::Url => &engine.url,
        };
        let text = text.clone();
        self.prompt(PromptKind::Engine(part), &text);
    }

    /// Uloží napsaný údaj a zeptá se na další. Špatný nechá opravit.
    pub(super) fn confirm_engine(&mut self, part: Part, text: &str) {
        let texts = &t().engines;
        let text = text.trim();
        let engines = self.settings.engines();
        let taken = engines.list().iter().find(|e| e.keyword == text && self.draft.old.as_deref() != Some(text));
        let error = match part {
            Part::Keyword if !Engine::is_keyword(text) => Some(texts.keyword_invalid.to_string()),
            Part::Keyword => taken.map(|e| (texts.keyword_taken)(&clean(&e.name))),
            Part::Url if Engine::parse_url(text).is_none() => Some(texts.url_invalid.to_string()),
            _ => None,
        };
        if error.is_some() {
            self.prompt(PromptKind::Engine(part), text);
            self.message = error;
            return;
        }
        self.message = None;
        let engine = &mut self.draft.engine;
        match part {
            Part::Keyword => {
                engine.keyword = text.into();
                self.ask_engine(Part::Name);
            }
            Part::Name => {
                engine.name = if text.is_empty() { engine.keyword.clone() } else { text.into() };
                self.ask_engine(Part::Url);
            }
            Part::Url => {
                engine.url = Engine::parse_url(text).unwrap_or_default();
                let Draft { engine, old, index } = std::mem::take(&mut self.draft);
                let keyword = engine.keyword.clone();
                self.report(|app| app.settings.change_engines(|e| e.put(old.as_deref(), engine)));
                self.mode = Mode::Engines { index: self.settings.engines().position(&keyword).unwrap_or(index) };
            }
        }
    }

    /// Řádek pod seznamem: při psaní chyba nebo rada, jinak adresa vybraného vyhledávače.
    pub(super) fn engine_hint(&self, selected: &Engine) -> String {
        let texts = &t().engines;
        let Mode::Prompt(p) = &self.mode else { return clean(&selected.url) };
        let hint = match p.kind {
            PromptKind::Engine(Part::Keyword) => texts.keyword_hint,
            PromptKind::Engine(Part::Name) => texts.name_hint,
            _ => texts.url_hint,
        };
        self.message.clone().unwrap_or_else(|| hint.into())
    }
}
