//! Načítání stránek, odkazy a formuláře.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use url::Url;

use super::App;
use super::input::{Mode, PromptKind};
use super::tabs::{Loading, Nav};
use crate::clipboard;
use crate::feed;
use crate::js;
use crate::net::{self, Request, Response};
use crate::page::{Kind, Page, clean};
use crate::pages::error_page;
use crate::player;
use crate::render::{Item, Media};
use crate::texts::t;

impl App {
    pub(super) fn navigate(&mut self, request: Request, nav: Nav) {
        self.message = None;
        if request.url.scheme() == "about" {
            self.tabs.current_mut().stop();
            if net::has_pdf_extension(&request.url) {
                return self.view_document(&request.url, &[]);
            }
            match self.internal_page(request.url) {
                Some(page) => self.show(page, nav),
                None => self.message = Some(t().messages.no_such_page.into()),
            }
            return;
        }
        let loading = self.start(request, nav, false);
        let tab = self.tabs.current_mut();
        tab.stop();
        tab.loading = Some(loading);
    }

    /// Spustí načítání na pozadí. Zahozením výsledku se zruší.
    pub(super) fn start(&mut self, request: Request, nav: Nav, background: bool) -> Loading {
        // Dokument z panelu na pozadí by se neměl kde ukázat, tak se ani nestahuje.
        let documents = !background && player::available(Media::Document, self.images.protocol_type());
        self.seq += 1;
        let (id, agent, tx, req) = (self.seq, self.agent.clone(), self.tx.clone(), request.clone());
        let cancel = Arc::new(AtomicBool::new(false));
        if request.js {
            let reply = Box::new(move |result| {
                let _ = tx.send((id, result));
            });
            self.firefox.get_or_insert_with(js::Worker::new).load(req.url, cancel.clone(), reply);
        } else {
            let cancel = cancel.clone();
            std::thread::spawn(move || {
                let _ = tx.send((id, net::fetch(&agent, &req, documents, &cancel)));
            });
        }
        Loading { id, request, nav, since: Instant::now(), cancel, restored: None }
    }

    pub(super) fn loaded(&mut self, id: u64, result: Result<Response, String>) {
        // Odpovědi zrušených požadavků se zahodí.
        let Some(mut loading) = self.tabs.current_mut().loading.take_if(|l| l.id == id) else {
            return self.loaded_in_background(id, result);
        };
        self.save_cookies();
        let restored = loading.restored.take();
        match result {
            Ok(mut res) => {
                let status = res.status;
                // Obnovený panel sám nespouští jiný program, jen ukáže upozornění na dokument.
                let pdf = res.pdf.take().filter(|_| status < 400 && restored.is_none());
                // Adresa bez obsahu nestačí, když dokument vznikl až odesláním formuláře. Pak zůstane upozornění.
                let usable = pdf.filter(|data| !data.is_empty() || loading.request.post.is_none());
                let document = usable.map(|data| (res.url.clone(), data));
                let visited = (restored.is_none() && status < 400).then(|| res.url.clone());
                let before = self.tabs.view().page.url.clone();
                // Současná stránka zůstane, jen prázdný panel dostane upozornění s adresou.
                if document.is_none() || self.tabs.view().page.url.as_str() == "about:blank" {
                    self.show(Page::new(loading.request.clone(), res), loading.nav);
                }
                if let Some(url) = visited.filter(|url| *url != before) {
                    let page = &self.tabs.view().page;
                    let title = if page.url == url { page.title.clone() } else { String::new() };
                    self.remember(&loading.request, &url, &title);
                }
                if let Some(saved) = &restored {
                    self.tabs.current_mut().settle(saved);
                }
                if let Some((url, data)) = document {
                    self.view_document(&url, &data);
                } else if status >= 400 {
                    self.message = Some((t().messages.server_error)(&status));
                }
            }
            Err(e) => {
                if self.tabs.view().page.url.as_str() == "about:blank" {
                    self.show(error_page(loading.request.clone(), &e), Nav::Replace);
                } else {
                    self.message = Some(e);
                }
                // Třeba není připojení. Panel se zkusí načíst znovu a nic z něj se neztratí.
                if restored.is_some() {
                    self.tabs.current_mut().pending = restored;
                }
            }
        }
    }

    fn loaded_in_background(&mut self, id: u64, result: Result<Response, String>) {
        let look = self.look();
        let Some(tab) = self.tabs.waiting_for(id) else { return };
        let Some(mut loading) = tab.loading.take() else { return };
        let restored = loading.restored.take();
        let request = loading.request.clone();
        match result {
            Ok(res) => {
                let visited = (restored.is_none() && res.status < 400).then(|| res.url.clone());
                tab.show(Page::new(request.clone(), res), loading.nav, look, &self.images);
                if let Some(saved) = &restored {
                    tab.settle(saved);
                }
                if let Some(url) = visited {
                    let title = tab.view.page.title.clone();
                    self.remember(&request, &url, &title);
                }
            }
            Err(e) => {
                tab.show(error_page(request, &e), loading.nav, look, &self.images);
                tab.pending = restored;
            }
        }
        self.save_cookies();
    }

    /// Přidá stránku do trvalé historie. Výsledek formuláře ne, ze samotné adresy by se znovu neotevřel.
    fn remember(&mut self, request: &Request, url: &Url, title: &str) {
        if request.post.is_none() && let Err(e) = self.history.add(url.as_str(), title) {
            self.message = Some((t().history.not_saved)(&e));
        }
    }

    fn save_cookies(&mut self) {
        if let Err(e) = self.cookies.save(&self.agent) {
            self.message = Some((t().storage.cookies_not_saved)(&e));
        }
    }

    fn follow(&mut self, href: &str) {
        let page = &self.tabs.view().page;
        let url = match self.link_target(href) {
            Ok(url) => url,
            Err(e) => {
                self.message = Some(e);
                return;
            }
        };
        let without_fragment = |u: &Url| {
            let mut u = u.clone();
            u.set_fragment(None);
            u
        };
        if let Some(fragment) = url.fragment().filter(|_| without_fragment(&url) == without_fragment(&page.url)) {
            match self.tabs.view().anchor(fragment) {
                Some(line) => self.tabs.view_mut().scroll_to(line),
                None if matches!(fragment, "" | "top") => self.tabs.view_mut().scroll_to(0),
                None => self.message = Some((t().messages.no_such_place)(&clean(fragment))),
            }
            return;
        }
        self.navigate(Request::get(url), Nav::Push);
    }

    /// Cíl odkazu, pokud na něj stránka smí odkazovat.
    pub(super) fn link_target(&self, href: &str) -> Result<Url, String> {
        let page = &self.tabs.view().page;
        let url = page.resolve(href).ok_or_else(|| (t().messages.invalid_link)(&clean(href)))?;
        let from = page.url.scheme();
        match url.scheme() {
            "http" | "https" => Ok(url),
            // Web nesmí odkazovat do místních souborů ani vnitřních stránek.
            "file" if matches!(from, "file" | "about") => Ok(url),
            "about" if from == "about" => Ok(url),
            "mailto" => Err(t().messages.email_link.into()),
            other => Err((t().messages.unknown_link)(&other)),
        }
    }

    /// Začne psát do vybraného textového pole, jinak do prvního na stránce.
    pub(super) fn edit_field(&mut self) {
        if self.tabs.view_mut().select_text_field() {
            self.activate();
        } else {
            self.message = Some(t().messages.no_text_field.into());
        }
    }

    pub(super) fn activate(&mut self) {
        let Some(focus) = self.tabs.view().focus else { return };
        let field = match self.tabs.view().layout.items[focus].clone() {
            Item::Link(href) => return self.follow(&href),
            Item::Media { src, kind } => return self.play(&src, kind),
            Item::Field(i) => i,
        };
        let f = &mut self.tabs.view_mut().page.fields[field];
        match &f.kind {
            Kind::Checkbox => f.checked = !f.checked,
            Kind::Radio => self.tabs.view_mut().page.set_radio(field),
            Kind::Submit => return self.submit(field),
            Kind::Select(options) if options.is_empty() => return,
            Kind::Select(_) => {
                self.mode = Mode::Select { field, index: f.selected };
                return;
            }
            _ => {
                let text = f.value.clone();
                return self.prompt(PromptKind::Field(field), &text);
            }
        }
        self.tabs.view_mut().refresh(&self.images);
    }

    pub(super) fn submit(&mut self, field: usize) {
        let page = &self.tabs.view().page;
        match page.submit(field) {
            // Hledání na domovské stránce.
            Ok(req) if req.url.scheme() == "about" && page.url.scheme() == "about" => {
                let text = req.url.query_pairs().find(|(name, _)| name == "q").map(|(_, text)| text.into_owned());
                if let Some(url) = self.settings.engines().search(&text.unwrap_or_default()) {
                    self.navigate(Request::get(url), Nav::Push);
                }
            }
            Ok(req) if matches!(req.url.scheme(), "http" | "https") => self.navigate(req, Nav::Push),
            Ok(req) => self.message = Some((t().messages.form_target)(&req.url.scheme())),
            Err(e) => self.message = Some(e),
        }
    }

    /// Načte současnou stránku znovu, tentokrát s JavaScriptem. Původní verze zůstane v historii.
    pub(super) fn load_with_js(&mut self) {
        let page = &self.tabs.view().page;
        if !matches!(page.url.scheme(), "http" | "https") {
            self.message = Some(t().messages.firefox_only_web.into());
        } else if page.request.post.is_some() {
            self.message = Some(t().messages.firefox_not_form.into());
        } else {
            let nav = if page.request.js { Nav::Replace } else { Nav::Push };
            self.navigate(Request { url: page.url.clone(), post: None, js: true }, nav);
        }
    }

    pub(super) fn copy_address(&mut self) {
        self.message = Some(match clipboard::copy(self.tabs.view().page.url.as_str()) {
            Ok(true) => t().messages.address_copied.into(),
            Ok(false) => t().messages.address_sent_to_terminal.into(),
            Err(e) => (t().messages.address_not_copied)(&e),
        });
    }

    pub(super) fn toggle_bookmark(&mut self) {
        let page = &self.tabs.view().page;
        if page.url.scheme() == "about" {
            self.message = Some(t().messages.internal_bookmark.into());
            return;
        }
        // S ikonou se kanál pozná od stránky téhož webu i v seznamu záložek.
        let icon = if feed::is_feed(page) { feed::ICON } else { "" };
        self.message = Some(match self.bookmarks.toggle(page.url.as_str(), &format!("{icon}{}", page.title)) {
            Ok(true) => t().messages.bookmark_added.into(),
            Ok(false) => t().messages.bookmark_removed.into(),
            Err(e) => (t().storage.bookmarks_not_saved)(&e),
        });
    }
}
