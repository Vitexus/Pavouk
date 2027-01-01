//! Otevření kanálu RSS nebo Atom, který stránka nabízí jen ve své hlavičce.

use ratatui::crossterm::event::{KeyCode, KeyEvent};

use super::App;
use super::input::Mode;
use super::tabs::Nav;
use crate::feed;
use crate::net::Request;
use crate::texts::t;

impl App {
    /// Jediný kanál otevře rovnou, z více nechá vybrat.
    pub(super) fn open_feed(&mut self) {
        let mut links = feed::links(&self.tabs.view().page);
        links.retain(|link| self.link_target(link.url.as_str()).is_ok());
        match links.as_slice() {
            [] => self.message = Some(t().messages.no_feed.into()),
            [link] => self.navigate(Request::get(link.url.clone()), Nav::Push),
            _ => self.mode = Mode::Feeds { index: 0, links },
        }
    }

    pub(super) fn key_feeds(&mut self, key: KeyEvent) {
        let Mode::Feeds { index, links } = &mut self.mode else { return };
        let last = links.len() - 1;
        match key.code {
            KeyCode::Down | KeyCode::Char('j') => *index = (*index + 1).min(last),
            KeyCode::Up | KeyCode::Char('k') => *index = index.saturating_sub(1),
            KeyCode::Home => *index = 0,
            KeyCode::End => *index = last,
            KeyCode::Enter => {
                let request = Request::get(links[*index].url.clone());
                self.mode = Mode::Normal;
                self.navigate(request, Nav::Push);
            }
            KeyCode::Esc | KeyCode::Char('q') => self.mode = Mode::Normal,
            _ => {}
        }
    }
}
