//! Osnova stránky: seznam nadpisů, hledání v něm a skok na vybraný.

use ratatui::crossterm::event::{KeyCode, KeyEvent, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::Margin;

use super::App;
use super::input::{Mode, PromptKind};
use super::view::View;
use crate::search;
use crate::texts::t;

/// Co osnova právě ukazuje.
pub(super) struct Outline {
    /// Nadpis vybraný před hledáním.
    pub(super) index: usize,
    /// Hledá se v ní?
    pub(super) searching: bool,
    /// Pořadí nadpisů, které odpovídají hledanému textu.
    pub(super) shown: Vec<usize>,
    /// Který z nich je vybraný.
    pub(super) selected: usize,
}

impl Outline {
    fn new(view: &View, index: usize, searched: Option<&str>) -> Self {
        let wanted = searched.unwrap_or("").trim();
        let headings = view.layout.headings.iter().enumerate();
        let shown: Vec<usize> = headings.filter(|(_, h)| search::contains(&h.text, wanted)).map(|(i, _)| i).collect();
        // Dokud vybraný nadpis hledání odpovídá, zůstane vybraný. Jinak se vybere první.
        let selected = shown.iter().position(|&i| i == index).unwrap_or(0);
        Self { index, searching: searched.is_some(), shown, selected }
    }

    /// Vybraný nadpis. `None`, když hledání nic neodpovídá.
    pub(super) fn heading(&self) -> Option<usize> {
        self.shown.get(self.selected).copied()
    }
}

impl App {
    /// Osnova, pokud je právě otevřená.
    pub(super) fn outline(&self) -> Option<Outline> {
        let (index, searched) = match &self.mode {
            Mode::Outline { index } => (*index, None),
            Mode::Prompt(p) => match p.kind {
                PromptKind::Heading(index) => (index, Some(p.text.iter().collect::<String>())),
                _ => return None,
            },
            _ => return None,
        };
        Some(Outline::new(self.tabs.view(), index, searched.as_deref()))
    }

    /// Otevře osnovu s vybraným nadpisem té části, která je na horním okraji obrazovky.
    pub(super) fn open_outline(&mut self) {
        let view = self.tabs.view();
        let headings = &view.layout.headings;
        if headings.is_empty() {
            self.message = Some(t().messages.no_headings.into());
            return;
        }
        // Nadpisy v tabulce nemusí jít na stránce za sebou.
        let above = headings.iter().enumerate().filter(|(_, h)| h.line <= view.scroll);
        let index = above.max_by_key(|(_, h)| h.line).map_or(0, |(i, _)| i);
        self.mode = Mode::Outline { index };
    }

    pub(super) fn key_outline(&mut self, key: KeyEvent) {
        let Mode::Outline { index } = self.mode else { return };
        match key.code {
            KeyCode::Char('/') => self.prompt(PromptKind::Heading(index), ""),
            KeyCode::Enter => {
                self.mode = Mode::Normal;
                self.go_to_heading(index, "");
            }
            KeyCode::Esc | KeyCode::Char('q') => self.mode = Mode::Normal,
            code => self.move_in_outline(code),
        }
    }

    /// Vybere jiný nadpis z těch, které jsou právě v osnově vidět.
    pub(super) fn move_in_outline(&mut self, code: KeyCode) {
        let Some(outline) = self.outline().filter(|o| !o.shown.is_empty()) else { return };
        // Jeden řádek zůstane při skoku o stránku vidět.
        let page = self.area.height.saturating_sub(3).max(1) as usize;
        let to = match code {
            KeyCode::Down | KeyCode::Char('j') => outline.selected + 1,
            KeyCode::Up | KeyCode::Char('k') => outline.selected.saturating_sub(1),
            KeyCode::PageDown => outline.selected + page,
            KeyCode::PageUp => outline.selected.saturating_sub(page),
            KeyCode::Home => 0,
            KeyCode::End => usize::MAX,
            _ => return,
        };
        let to = outline.shown[to.min(outline.shown.len() - 1)];
        match &mut self.mode {
            Mode::Outline { index } => *index = to,
            Mode::Prompt(p) => p.kind = PromptKind::Heading(to),
            _ => {}
        }
    }

    /// Kliknutí na nadpis na něj rovnou skočí, kolečko posouvá výběr. Funguje i při hledání.
    pub(super) fn mouse_in_outline(&mut self, outline: &Outline, mouse: MouseEvent) {
        match mouse.kind {
            MouseEventKind::ScrollDown => self.move_in_outline(KeyCode::Down),
            MouseEventKind::ScrollUp => self.move_in_outline(KeyCode::Up),
            MouseEventKind::Down(MouseButton::Left) => {
                let (area, first) = self.outline_window(outline);
                let inner = area.inner(Margin::new(1, 1));
                if !inner.contains((mouse.column, mouse.row).into()) {
                    return;
                }
                if let Some(&heading) = outline.shown.get(first + (mouse.row - inner.y) as usize) {
                    self.mode = Mode::Normal;
                    self.go_to_heading(heading, "");
                }
            }
            _ => {}
        }
    }

    /// Posune stránku na nadpis vybraný v osnově. Když hledání žádný neodpovídá, zůstane otevřená.
    pub(super) fn go_to_heading(&mut self, index: usize, searched: &str) {
        let view = self.tabs.view_mut();
        match Outline::new(view, index, Some(searched)).heading() {
            Some(heading) => view.scroll_to(view.layout.headings[heading].line),
            None => self.prompt(PromptKind::Heading(index), searched),
        }
    }
}
