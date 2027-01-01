//! Stahování souborů: co se stáhne, kam a jak o tom uživatel ví.

use super::App;
use super::input::{Mode, PromptKind};
use crate::download::Download;
use crate::page::clean;
use crate::render::Item;
use crate::settings::Setting;
use crate::storage;
use crate::texts::t;
use crate::youtube;

impl App {
    /// Začne na pozadí stahovat cíl vybraného odkazu, zvuku, videa nebo dokumentu.
    pub(super) fn download(&mut self) {
        let view = self.tabs.view();
        let href = match view.focus.map(|i| &view.layout.items[i]) {
            Some(Item::Link(href) | Item::Media { src: href, .. }) => href,
            Some(Item::Field(_)) | None => {
                self.message = Some(t().messages.select_link_first.into());
                return;
            }
        };
        let url = match self.link_target(href) {
            Ok(url) if !matches!(url.scheme(), "http" | "https") => Err(t().downloads.only_web.into()),
            Ok(url) if youtube::video(&url).is_some() => Err(t().downloads.no_youtube.into()),
            result => result,
        };
        self.message = Some(match (url, &self.download_dir) {
            (Err(e), _) => e,
            (_, None) => t().storage.no_home.into(),
            (Ok(url), Some(dir)) => {
                let download = Download::start(self.agent.clone(), url, dir.clone());
                let message = (t().downloads.started)(&download.name);
                self.downloads.push(download);
                message
            }
        });
    }

    /// Zruší naposledy přidané stahování. Nedokončený soubor se zahozením smaže.
    pub(super) fn cancel_download(&mut self) {
        self.message = Some(match self.downloads.pop() {
            Some(download) => (t().downloads.cancelled)(&download.name),
            None => t().downloads.nothing_to_cancel.into(),
        });
    }

    /// Oznámí stahování, která mezitím skončila.
    pub(super) fn collect_downloads(&mut self) {
        while let Some(i) = self.downloads.iter().position(Download::is_finished) {
            let download = self.downloads.remove(i);
            let name = download.name.clone();
            self.message = Some(match download.finish() {
                Ok(path) => (t().downloads.finished)(&clean(&storage::display(&path))),
                Err(e) => (t().downloads.failed)(&name, &e),
            });
            // Zpráva přepsala případnou výzvu k potvrzení, takže už neplatí.
            self.unconfirmed = None;
        }
    }

    /// Průběh všech stahování dohromady, třeba „↓ 2  45 %“.
    pub(super) fn download_progress(&self) -> Option<String> {
        let progress = || self.downloads.iter().map(Download::progress);
        let received: u64 = progress().map(|p| p.0).sum();
        // Bez velikosti kteréhokoli souboru procenta nejdou spočítat.
        let done = match progress().map(|p| p.1).sum::<Option<u64>>() {
            Some(total) => (t().screen.percent)(&(received.min(total) * 100).checked_div(total).unwrap_or(0)),
            None if received < 1_000_000 => format!("{} kB", received / 1000),
            None => format!("{} MB", received / 1_000_000),
        };
        (!self.downloads.is_empty()).then(|| format!("↓ {}  {done}", self.downloads.len()))
    }

    /// Složka, kam se stahuje, tak jak ji uživatel uvidí a může upravit.
    pub(super) fn download_dir_text(&self) -> String {
        self.download_dir.as_deref().map(storage::display).unwrap_or_default()
    }

    /// Změní složku pro stahování a zapamatuje si ji. Prázdný text znamená výchozí.
    pub(super) fn set_download_dir(&mut self, text: &str) {
        self.mode = Mode::Settings { index: Setting::DownloadDir.position() };
        let chosen = match text.trim() {
            "" => None,
            text => match storage::parse_dir(text) {
                Some(path) => Some(path),
                None => {
                    self.message = Some(t().downloads.not_absolute.into());
                    return;
                }
            },
        };
        if let Some(path) = chosen.as_ref().filter(|p| p.exists() && !p.is_dir()) {
            self.message = Some((t().downloads.not_folder)(&clean(&path.to_string_lossy())));
            return;
        }
        let missing = chosen.as_ref().is_some_and(|p| !p.exists());
        self.message = match self.settings.set_download_dir(chosen.as_deref()) {
            Err(e) => Some((t().storage.settings_not_saved)(&e)),
            Ok(()) => missing.then(|| t().downloads.new_folder.into()),
        };
        self.download_dir = chosen.or_else(|| self.default_download_dir.clone());
    }

    pub(super) fn ask_download_dir(&mut self) {
        let dir = self.download_dir_text();
        self.prompt(PromptKind::DownloadDir, &dir);
    }
}
