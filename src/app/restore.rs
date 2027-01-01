//! Obnovení panelů po spuštění a jejich ukládání.

use std::io;

use url::Url;

use super::App;
use super::tabs::{Nav, Tab, Tabs, blank_page};
use super::view::View;
use crate::net::Request;
use crate::pages::about;
use crate::session::{self, Session};
use crate::texts::t;

impl App {
    /// Po spuštění otevře zadanou adresu, jinak panely z minula.
    pub(super) fn open_first(&mut self, url: Option<Url>) {
        // Navigace zprávu smaže, varování o cookies a záložkách ale musí být vidět.
        let warning = self.message.take();
        match url {
            Some(url) => {
                // Panely z minula počkají na spuštění bez adresy.
                self.skip_session = self.restore_tabs;
                self.navigate(Request::get(url), Nav::Replace);
            }
            None => self.restore(),
        }
        self.message = self.message.take().or(warning);
    }

    fn restore(&mut self) {
        if !self.keeps_tabs() {
            return;
        }
        let saved = match self.session.as_ref().map(Session::load) {
            Some(Ok(saved)) => saved,
            Some(Err(e)) => {
                self.message = Some((t().storage.tabs_not_loaded)(&e));
                return;
            }
            None => return,
        };
        if saved.list.is_empty() {
            return;
        }
        let look = self.look();
        let blank = |saved| Tab::restored(View::new(blank_page(), look, &self.images), saved);
        let tabs = saved.list.into_iter().map(blank).collect();
        self.tabs = Tabs::restored(tabs, saved.current);
        self.wake();
        self.fit();
    }

    /// Načte obnovený panel, který je na obrazovce a ještě načtený není.
    pub(super) fn wake(&mut self) {
        let tab = self.tabs.current_mut();
        if tab.loading.is_some() {
            return;
        }
        let Some(saved) = tab.pending.take() else { return };
        if saved.url.scheme() == "about" {
            let page = self.internal_page(saved.url.clone()).or_else(|| self.internal_page(about("home").url));
            let look = self.look();
            let tab = self.tabs.current_mut();
            tab.show(page.expect("domovská stránka existuje"), Nav::Replace, look, &self.images);
            tab.settle(&saved);
            return;
        }
        let request = Request { url: saved.url.clone(), post: None, js: saved.js };
        let mut loading = self.start(request, Nav::Replace, true);
        loading.restored = Some(saved);
        self.tabs.current_mut().loading = Some(loading);
    }

    /// Vrátí se současné panely při dalším spuštění? Pokud mají, zabere si pro ně soubor.
    pub(super) fn keeps_tabs(&mut self) -> bool {
        if !self.restore_tabs {
            self.session = None;
        } else if self.session.is_none() && !self.skip_session {
            self.session = self.session_path.as_deref().and_then(|path| Session::open(path).ok().flatten());
            // Soubor jiného Pavouka se nesmí přepsat ani potom, co skončí.
            self.skip_session = self.session.is_none();
        }
        self.session.is_some()
    }

    /// Uloží panely průběžně. Případnou chybu ohlásí až uložení při ukončení.
    pub(super) fn autosave_tabs(&mut self) {
        if self.keeps_tabs() && let Some(session) = self.session.as_mut().filter(|s| s.is_due()) {
            let _ = session.save(self.tabs.saved());
        }
    }

    /// Uloží panely před ukončením. Když se obnovovat nemají, po těch dřívějších uklidí.
    pub(super) fn save_tabs(&mut self) -> io::Result<()> {
        let keeps = self.keeps_tabs();
        match (&mut self.session, &self.session_path) {
            (Some(session), _) if keeps => session.save(self.tabs.saved()),
            (_, Some(path)) if !self.restore_tabs => session::forget(path),
            _ => Ok(()),
        }
    }
}
