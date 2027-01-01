//! Zvuk, video, dokumenty a výchozí aplikace systému.

use std::ffi::OsStr;

use ratatui_image::picker::ProtocolType;
use url::Url;

use super::App;
use super::tabs::Nav;
use crate::net::{self, Request};
use crate::page::clean;
use crate::platform::{self, OPENER};
use crate::player::{self, Playback, Window};
use crate::render::{Item, Media};
use crate::texts::t;
use crate::youtube;

impl App {
    /// Přehraje zvuk nebo video přes `mpv` a dokument ukáže v `tdf`. Když chybí, otevře výchozí aplikaci.
    pub(super) fn play(&mut self, src: &str, kind: Media) {
        let url = match self.link_target(src) {
            Ok(url) => url,
            Err(e) => {
                self.message = Some(e);
                return;
            }
        };
        let protocol = if kind == Media::Document { self.images.protocol_type() } else { self.video_protocol() };
        let youtube = kind == Media::Video && youtube::video(&url).is_some();
        let available = player::available(kind, protocol) && (!youtube || player::youtube_available());
        // Vložený dokument z webu se musí nejdřív stáhnout, stejně jako po kliknutí na odkaz.
        if kind == Media::Document && available {
            return self.navigate(Request::get(url), Nav::Push);
        }
        match player::playable(&url) {
            Ok(target) if available => {
                // V tmuxu mpv neví, kde na obrazovce leží jeho část okna.
                let windowed = kind != Media::Document && protocol == ProtocolType::Kitty && !self.images.tmux();
                let window = if windowed { Window::new(kind, self.area, self.images.font(), self.shared_memory) } else { None };
                self.playback = Some(Playback { target, kind, protocol, youtube, temporary: false, window });
            }
            Ok(target) => self.launch(&target),
            Err(e) => self.message = Some(e),
        }
    }

    /// Protokol pro video a zvuk. Ze znaků se skládají i tam, kde to tak uživatel chce.
    pub(super) fn video_protocol(&self) -> ProtocolType {
        if self.text_video { ProtocolType::Halfblocks } else { self.images.protocol_type() }
    }

    /// Ukáže PDF v terminálu, nebo ho otevře ve výchozí aplikaci. `data` má jen stažený dokument.
    pub(super) fn view_document(&mut self, url: &Url, data: &[u8]) {
        let protocol = self.images.protocol_type();
        let temporary = !data.is_empty();
        let local = temporary || matches!(url.scheme(), "file" | "about");
        if !local || !player::available(Media::Document, protocol) {
            return self.open_document(url);
        }
        match if temporary { player::save(url, data) } else { player::playable(url) } {
            Ok(target) => self.playback = Some(Playback { target, kind: Media::Document, protocol, youtube: false, temporary, window: None }),
            Err(e) => self.message = Some(e),
        }
    }

    /// Otevře zvuk, video nebo PDF ve výchozí aplikaci systému.
    fn open_document(&mut self, url: &Url) {
        match player::playable(url) {
            Ok(target) => self.launch(&target),
            Err(e) => self.message = Some(e),
        }
    }

    pub(super) fn open_external(&mut self) {
        if let Some(Item::Media { src, .. }) = self.tabs.view().focus.map(|i| self.tabs.view().layout.items[i].clone()) {
            match self.link_target(&src) {
                Ok(url) => self.open_document(&url),
                Err(e) => self.message = Some(e),
            }
            return;
        }
        let page = &self.tabs.view().page;
        let url = match self.tabs.view().focus.map(|i| &self.tabs.view().layout.items[i]) {
            Some(Item::Link(href)) => page.resolve(href),
            _ => Some(page.url.clone()),
        };
        // Místní PDF: buď odkaz, na který stránka smí vést, nebo upozornění v novém panelu.
        let allowed = |u: &Url| *u == page.url || self.link_target(u.as_str()).is_ok();
        let local = |u: &&Url| matches!(u.scheme(), "file" | "about") && net::has_pdf_extension(u) && allowed(u);
        if let Some(url) = url.as_ref().filter(local).cloned() {
            return self.open_document(&url);
        }
        let Some(url) = url.filter(|u| matches!(u.scheme(), "http" | "https" | "mailto")) else {
            self.message = Some(t().messages.not_openable.into());
            return;
        };
        self.launch(url.as_str().as_ref());
    }

    fn launch(&mut self, target: &OsStr) {
        self.message = Some(match platform::open(target) {
            Ok(()) => (t().messages.opening)(&clean(&target.to_string_lossy())),
            Err(e) => (t().messages.not_started)(&OPENER, &e),
        });
    }
}
