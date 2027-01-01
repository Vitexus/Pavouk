//! Panely a jejich historie.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use url::Url;

use super::App;
use super::input::{Mode, PromptKind};
use super::view::{Look, View};
use crate::images::Store;
use crate::net::{self, Request, Response};
use crate::page::Page;
use crate::pages::{about, internal_page, static_page};
use crate::render::Item;
use crate::session::{SavedTab, SavedTabs};
use crate::texts::t;

const MAX_HISTORY: usize = 30;
const MAX_CLOSED: usize = 10;

/// Co se má stát se současnou stránkou, až dorazí nová.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Nav {
    Push,
    Replace,
}

pub(super) struct Loading {
    pub(super) id: u64,
    pub(super) request: Request,
    pub(super) nav: Nav,
    pub(super) since: Instant,
    pub(super) cancel: Arc<AtomicBool>,
    /// Panel z minulého spuštění, který se takhle obnovuje.
    pub(super) restored: Option<SavedTab>,
}

impl Drop for Loading {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

pub(super) struct Tab {
    pub(super) view: View,
    back: Vec<View>,
    forward: Vec<View>,
    pub(super) loading: Option<Loading>,
    /// Panel z minulého spuštění, který se teprve načte. Do té doby je v něm prázdná stránka.
    pub(super) pending: Option<SavedTab>,
}

impl Tab {
    pub(super) fn new(view: View) -> Self {
        Self { view, back: Vec::new(), forward: Vec::new(), loading: None, pending: None }
    }

    pub(super) fn restored(view: View, saved: SavedTab) -> Self {
        Self { pending: Some(saved), ..Self::new(view) }
    }

    /// Zruší načítání. Obnovovaný panel zůstane připravený na další pokus.
    pub(super) fn stop(&mut self) -> bool {
        let Some(mut loading) = self.loading.take() else { return false };
        self.pending = loading.restored.take().or(self.pending.take());
        true
    }

    /// Posune obnovenou stránku přibližně tam, kde byla.
    pub(super) fn settle(&mut self, saved: &SavedTab) {
        let lines = self.view.layout.lines.len();
        let line = if saved.lines == lines { saved.line } else { saved.line.saturating_mul(lines) / saved.lines.max(1) };
        self.view.scroll_to(line);
    }

    /// Co si o panelu pamatovat pro další spuštění. Prázdný panel nic.
    fn saved(&self) -> Option<SavedTab> {
        let page = &self.view.page;
        let blank = page.url.as_str() == "about:blank";
        match &self.loading {
            Some(l) if l.restored.is_some() => return l.restored.clone(),
            Some(l) if blank => {
                return Some(SavedTab { url: l.request.url.clone(), title: String::new(), js: l.request.js, line: 0, lines: 0 });
            }
            _ => {}
        }
        if self.pending.is_some() {
            return self.pending.clone();
        }
        // Odeslaný formulář se nezopakuje, obnoví se jen adresa, na kterou vedl.
        (!blank).then(|| SavedTab {
            url: page.url.clone(),
            title: page.title.clone(),
            js: page.request.js,
            line: self.view.scroll,
            lines: self.view.layout.lines.len(),
        })
    }

    pub(super) fn show(&mut self, page: Page, nav: Nav, look: Look, images: &Store) {
        let same = nav == Nav::Replace && page.url == self.view.page.url;
        self.pending = None;
        let scroll = self.view.scroll;
        let old = std::mem::replace(&mut self.view, View::new(page, look, images));
        if nav == Nav::Push {
            self.back.push(old);
            if self.back.len() > MAX_HISTORY {
                self.back.remove(0);
            }
            self.forward.clear();
        }
        if same {
            self.view.scroll = scroll;
        } else if let Some(line) = self.view.page.url.fragment().and_then(|f| self.view.anchor(f)) {
            self.view.scroll = line;
        }
    }

    /// Přejde na předchozí nebo následující stránku. Vrací `false`, když tam žádná není.
    fn step_history(&mut self, back: bool) -> bool {
        let (from, to) = if back { (&mut self.back, &mut self.forward) } else { (&mut self.forward, &mut self.back) };
        let Some(view) = from.pop() else { return false };
        to.push(std::mem::replace(&mut self.view, view));
        true
    }

    pub(super) fn title(&self) -> &str {
        let named = |saved: &'_ SavedTab| !saved.title.is_empty();
        let restored = self.loading.as_ref().map_or(&self.pending, |l| &l.restored);
        if let Some(saved) = restored.as_ref().filter(|s| named(s)) {
            return &saved.title;
        }
        match &self.loading {
            Some(l) => l.request.url.host_str().unwrap_or(t().screen.loading_tab),
            None if self.pending.is_some() => self.pending.as_ref().map_or("", |saved| saved.url.as_str()),
            None if self.view.page.title.is_empty() => self.view.page.url.as_str(),
            None => &self.view.page.title,
        }
    }
}

/// Stránka panelu, ve kterém se zatím nic nenačetlo.
pub(super) fn blank_page() -> Page {
    let request = about("blank");
    let html = static_page("blank").expect("prázdná stránka existuje");
    Page::new(request.clone(), Response { url: request.url, status: 200, html, pdf: None })
}

/// Otevřené panely. Aspoň jeden existuje vždycky.
pub(super) struct Tabs {
    list: Vec<Tab>,
    /// Pořadí panelu na obrazovce.
    current: usize,
    closed: Vec<Tab>,
}

impl Tabs {
    pub(super) fn new(tab: Tab) -> Self {
        Self::restored(vec![tab], 0)
    }

    pub(super) fn restored(list: Vec<Tab>, current: usize) -> Self {
        Self { list, current, closed: Vec::new() }
    }

    /// Panely pro další spuštění.
    pub(super) fn saved(&self) -> SavedTabs {
        let count = |tabs: &[Tab]| tabs.iter().filter_map(Tab::saved).count();
        let list: Vec<_> = self.list.iter().filter_map(Tab::saved).collect();
        SavedTabs { current: count(&self.list[..self.current]).min(list.len().saturating_sub(1)), list }
    }

    /// Panel na obrazovce.
    pub(super) fn current(&self) -> &Tab {
        &self.list[self.current]
    }

    pub(super) fn current_mut(&mut self) -> &mut Tab {
        &mut self.list[self.current]
    }

    /// Stránka na obrazovce.
    pub(super) fn view(&self) -> &View {
        &self.current().view
    }

    pub(super) fn view_mut(&mut self) -> &mut View {
        &mut self.current_mut().view
    }

    /// Pořadí panelu na obrazovce.
    pub(super) fn index(&self) -> usize {
        self.current
    }

    pub(super) fn len(&self) -> usize {
        self.list.len()
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = &Tab> {
        self.list.iter()
    }

    pub(super) fn loading(&self) -> bool {
        self.list.iter().any(|t| t.loading.is_some())
    }

    /// Všechny stránky v paměti včetně historie a zavřených panelů.
    pub(super) fn views_mut(&mut self) -> impl Iterator<Item = &mut View> {
        let tabs = self.list.iter_mut().chain(&mut self.closed);
        tabs.flat_map(|t| std::iter::once(&mut t.view).chain(&mut t.back).chain(&mut t.forward))
    }

    /// Panel, který čeká na odpověď s tímto číslem.
    pub(super) fn waiting_for(&mut self, id: u64) -> Option<&mut Tab> {
        self.list.iter_mut().find(|t| t.loading.as_ref().is_some_and(|l| l.id == id))
    }

    /// Zavře panel na obrazovce. Na jeho místo přijde následující, za posledním předchozí.
    fn close(&mut self) {
        let mut tab = self.list.remove(self.current);
        self.current = self.current.min(self.list.len() - 1);
        tab.stop();
        self.closed.push(tab);
        if self.closed.len() > MAX_CLOSED {
            self.closed.remove(0);
        }
    }

    /// Kde na liště leží který panel: pořadí, sloupec a šířka.
    pub(super) fn bar(&self, width: u16) -> Vec<(usize, u16, u16)> {
        let n = self.list.len();
        let each = (width as usize / n).clamp(10, 26).min(width.max(1) as usize);
        let fits = (width as usize / each).max(1);
        let first = (self.current + 1).saturating_sub(fits);
        (first..n).take(fits).enumerate().map(|(i, tab)| (tab, (i * each) as u16, each as u16)).collect()
    }
}

impl App {
    /// Stránka, kterou skládá sám Pavouk, s čerstvým obsahem.
    pub(super) fn internal_page(&mut self, url: Url) -> Option<Page> {
        self.history.refresh();
        internal_page(url, &self.bookmarks, &self.history)
    }

    pub(super) fn open_tab(&mut self, request: Request, background: bool) {
        self.message = None;
        // Ukázkové PDF není stránka, panel by zůstal prázdný.
        if request.url.scheme() == "about" && net::has_pdf_extension(&request.url) {
            return self.view_document(&request.url, &[]);
        }
        let internal = self.internal_page(request.url.clone());
        let external = internal.is_none();
        let page = internal.unwrap_or_else(blank_page);
        let mut tab = Tab::new(View::new(page, self.look(), &self.images));
        if external {
            tab.loading = Some(self.start(request, Nav::Replace, background));
        }
        self.add_tab(tab, background);
    }

    fn add_tab(&mut self, tab: Tab, background: bool) {
        self.tabs.list.push(tab);
        if background {
            self.message = Some((t().messages.opened_in_tab)(&self.tabs.len()));
        } else {
            self.switch(self.tabs.len() - 1);
        }
    }

    pub(super) fn switch(&mut self, to: usize) {
        if to != self.tabs.current && to < self.tabs.len() {
            self.change_tab(|tabs| tabs.current = to);
        }
    }

    /// Ukáže jiný panel. Který to bude, určí `change`.
    fn change_tab(&mut self, change: impl FnOnce(&mut Tabs)) {
        self.mode = Mode::Normal;
        self.message = None;
        self.replace_pictures();
        self.images.new_page();
        change(&mut self.tabs);
        self.wake();
        self.fit();
    }

    pub(super) fn step_tab(&mut self, forward: bool) {
        let n = self.tabs.len();
        self.switch((self.tabs.current + if forward { 1 } else { n - 1 }) % n);
    }

    pub(super) fn close_tab(&mut self) {
        if self.tabs.len() == 1 {
            self.message = Some(t().messages.last_tab.into());
        } else {
            self.change_tab(Tabs::close);
        }
    }

    pub(super) fn reopen_tab(&mut self) {
        match self.tabs.closed.pop() {
            Some(tab) => self.add_tab(tab, false),
            None => self.message = Some(t().messages.no_closed_tab.into()),
        }
    }

    pub(super) fn open_in_background(&mut self, item: usize) {
        match self.tabs.view().layout.items[item].clone() {
            Item::Link(href) => match self.link_target(&href) {
                Ok(url) => self.open_tab(Request::get(url), true),
                Err(e) => self.message = Some(e),
            },
            Item::Field(_) | Item::Media { .. } => self.message = Some(t().messages.only_links_in_tab.into()),
        }
    }

    pub(super) fn show(&mut self, page: Page, nav: Nav) {
        // Rozepsaná adresa, hledání, zkratka, nastavení, vyhledávače a otázka zůstanou.
        // Pole, čísla, kanály a osnova patřily k předchozí stránce.
        let keep = match &self.mode {
            Mode::Prompt(p) => !matches!(p.kind, PromptKind::Field(_) | PromptKind::Heading(_)),
            Mode::Settings { .. } | Mode::Engines { .. } | Mode::Ask { .. } | Mode::Prefix(_) => true,
            Mode::Normal | Mode::Hints { .. } | Mode::Select { .. } | Mode::Feeds { .. } | Mode::Outline { .. } => false,
        };
        if !keep {
            self.mode = Mode::Normal;
        }
        self.replace_pictures();
        self.images.new_page();
        let look = self.look();
        self.tabs.current_mut().show(page, nav, look, &self.images);
        self.tabs.view_mut().clamp();
    }

    pub(super) fn history(&mut self, back: bool) {
        self.message = None;
        let tab = self.tabs.current_mut();
        tab.stop();
        let pictures = !tab.view.layout.pictures.is_empty();
        if tab.step_history(back) {
            self.redraw |= pictures;
            self.images.new_page();
            self.fit();
        } else {
            self.message = Some(if back { t().messages.history_start } else { t().messages.history_end }.into());
        }
    }
}
