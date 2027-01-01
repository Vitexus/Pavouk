//! Zobrazená stránka: rozvržení, posun, výběr prvku a hledání.

use ratatui_image::picker::ProtocolType;
use unicode_width::UnicodeWidthStr;
use url::Url;

use super::App;
use crate::bookmarks::Bookmarks;
use crate::history::{History, Keep};
use crate::images::{Show, Sizes, Store};
use crate::page::Page;
use crate::pages::internal_page;
use crate::reader::{self, Article};
use crate::render::{Item, Layout, line_text, render};
use crate::search::{self, Hit};
use crate::settings::Setting;
use crate::texts::{self, t};
use crate::theme::{self, Appearance, Theme};

const TEXT_WIDTH: u16 = 100;
/// V režimu čtení jsou řádky kratší, lépe se sledují očima.
const READER_WIDTH: usize = 76;

/// Jak se mají stránky zobrazovat.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Look {
    pub(super) width: usize,
    pub(super) reader_width: usize,
    pub(super) reader: bool,
    /// Kolik řádků stránky se vejde na obrazovku.
    pub(super) height: usize,
}

pub(super) struct View {
    pub(super) page: Page,
    pub(super) layout: Layout,
    pub(super) look: Look,
    /// Článek nalezený v režimu čtení. Bez něj se zobrazuje celá stránka.
    pub(super) article: Option<Article>,
    pub(super) width: usize,
    /// Verze úložiště obrázků, se kterou rozvržení vzniklo.
    images: u64,
    pub(super) scroll: usize,
    pub(super) focus: Option<usize>,
    /// Naposledy hledaný text a jeho výskyty v současném rozvržení.
    searched: String,
    hits: Vec<Hit>,
}

impl View {
    pub(super) fn new(page: Page, look: Look, images: &Store) -> Self {
        let article = find_article(&page, look);
        let width = if article.is_some() { look.reader_width } else { look.width };
        let layout = lay_out(&page, width, images, article.as_ref());
        Self { page, layout, look, article, width, images: images.version, scroll: 0, focus: None, searched: String::new(), hits: Vec::new() }
    }

    /// Rozvrhne stránku znovu, protože se změnil její obsah.
    pub(super) fn refresh(&mut self, images: &Store) {
        self.relayout(self.look, images);
    }

    /// Složí vnitřní stránku znovu, protože se změnil jazyk nebo data. Zůstane přibližně na stejném místě.
    pub(super) fn rebuild(&mut self, bookmarks: &Bookmarks, history: &History, images: &Store) {
        let url = &self.page.url;
        let Some(page) = (url.scheme() == "about").then(|| internal_page(url.clone(), bookmarks, history)).flatten() else { return };
        let (scroll, lines) = (self.scroll, self.layout.lines.len());
        *self = Self::new(page, self.look, images);
        self.scroll_to(scroll * self.layout.lines.len() / lines.max(1));
    }

    pub(super) fn relayout(&mut self, look: Look, images: &Store) {
        let before = self.article.is_some();
        if look.reader != self.look.reader {
            self.article = find_article(&self.page, look);
        }
        self.look = look;
        let width = if self.article.is_some() { look.reader_width } else { look.width };
        let old = std::mem::replace(&mut self.layout, lay_out(&self.page, width, images, self.article.as_ref()));
        self.images = images.version;
        self.searched.clear();
        self.hits.clear();
        if before != self.article.is_some() {
            // Prvky se přečíslovaly, místo ke čtení se proto hledá podle textu.
            self.focus = None;
            self.scroll = same_place(&old, self.scroll, &self.layout);
            self.width = width;
            return;
        }
        if width != self.width {
            self.scroll = self.scroll * self.layout.lines.len() / old.lines.len().max(1);
            self.width = width;
            return;
        }
        // Obrázky dotažené nad obrazovkou nesmí odsunout to, co uživatel právě čte.
        // Prvky se číslují pořád stejně, takže se drží prvního od horního okraje.
        let pairs = old.positions.iter().zip(&self.layout.positions);
        let anchor = pairs
            .filter_map(|(a, b)| Some((a.as_ref()?.0, b.as_ref()?.0)))
            .find(|(before, _)| *before >= self.scroll);
        if let Some((before, now)) = anchor.filter(|_| self.scroll > 0) {
            self.scroll = (self.scroll + now).saturating_sub(before);
        }
    }

    pub(super) fn anchor(&self, fragment: &str) -> Option<usize> {
        let decoded = percent_encoding::percent_decode_str(fragment).decode_utf8_lossy();
        self.layout.anchors.get(fragment).or_else(|| self.layout.anchors.get(&*decoded)).copied()
    }

    pub(super) fn focused_field(&self) -> Option<usize> {
        match self.layout.items[self.focus?] {
            Item::Field(i) => Some(i),
            Item::Link(_) | Item::Media { .. } => None,
        }
    }

    // ---- posun ----

    /// O kolik řádků posouvá skok o stránku. Dva zůstanou vidět, ať se neztratí souvislost.
    pub(super) fn step(&self) -> isize {
        self.look.height.saturating_sub(2).max(1) as isize
    }

    pub(super) fn clamp(&mut self) {
        let max = self.layout.lines.len().saturating_sub(self.look.height);
        self.scroll = self.scroll.min(max);
    }

    pub(super) fn scroll_to(&mut self, line: usize) {
        self.scroll = line;
        self.clamp();
    }

    pub(super) fn scroll_by(&mut self, delta: isize) {
        self.scroll_to(self.scroll.saturating_add_signed(delta));
    }

    /// Posune stránku, jen když řádek není vidět.
    fn reveal(&mut self, line: usize) {
        if !self.visible(line) {
            self.scroll_to(line.saturating_sub(self.look.height / 3));
        }
    }

    fn visible(&self, line: usize) -> bool {
        (self.scroll..self.scroll + self.look.height).contains(&line)
    }

    // ---- výběr prvku ----

    /// Prvky na obrazovce v pořadí, v jakém dostanou čísla.
    pub(super) fn visible_items(&self) -> Vec<usize> {
        let positions = &self.layout.positions;
        (0..positions.len()).filter(|&i| positions[i].is_some_and(|(y, _)| self.visible(y))).collect()
    }

    /// Prvek na řádku a sloupci stránky.
    pub(super) fn item_at(&self, line: usize, column: usize) -> Option<usize> {
        let mut x = 0;
        for span in self.layout.lines.get(line)? {
            x += span.text.width();
            if column < x {
                return span.item;
            }
        }
        None
    }

    /// Vybere další, nebo předchozí prvek. Když výběr není vidět, začíná se od okraje obrazovky.
    pub(super) fn move_focus(&mut self, forward: bool) {
        let positions = &self.layout.positions;
        let current = self.focus.filter(|&i| positions[i].is_some_and(|(y, _)| self.visible(y)));
        let shown = |i: &usize| positions[*i].is_some();
        let top = self.scroll;
        let bottom = top + self.look.height;
        let next = match (current, forward) {
            (Some(i), true) => (i + 1..positions.len()).find(shown),
            (Some(i), false) => (0..i).rev().find(shown),
            (None, true) => (0..positions.len()).find(|&i| positions[i].is_some_and(|(y, _)| y >= top)),
            (None, false) => (0..positions.len()).rev().find(|&i| positions[i].is_some_and(|(y, _)| y < bottom)),
        };
        if let Some(i) = next {
            self.select(i);
        }
    }

    /// Vybere prvek a posune stránku tak, aby byl vidět.
    pub(super) fn select(&mut self, item: usize) {
        let line = self.layout.positions[item].map_or(0, |p| p.0);
        // Pole v rámečku má tři řádky a vidět musí být celé.
        let last = if matches!(self.layout.items[item], Item::Field(_)) { line + 2 } else { line };
        self.focus = Some(item);
        self.reveal(last);
        self.reveal(line);
    }

    /// Vybere textové pole: to už vybrané, jinak první na stránce. Vrací `false`, když tam žádné není.
    pub(super) fn select_text_field(&mut self) -> bool {
        let editable = |&i: &usize| {
            let text = |f: usize| self.page.fields[f].kind.is_text();
            self.layout.positions[i].is_some() && matches!(self.layout.items[i], Item::Field(f) if text(f))
        };
        let field = self.focus.filter(editable).or_else(|| (0..self.layout.items.len()).find(editable));
        if let Some(item) = field {
            self.select(item);
        }
        field.is_some()
    }

    // ---- hledání ----

    /// Výskyty hledaného textu. Znovu je hledá, jen když se změnil text nebo rozvržení.
    pub(super) fn search(&mut self, text: &str) -> &[Hit] {
        if self.searched != text {
            self.hits = search::search(&self.layout, text);
            self.searched = text.to_string();
        }
        &self.hits
    }

    /// Posune stránku na další, nebo předchozí řádek s textem. `include_current` bere i ten horní na obrazovce.
    pub(super) fn find(&mut self, text: &str, forward: bool, include_current: bool) -> Found {
        // Hledá se od horního okraje; po posunu je nalezený řádek právě tam.
        let at = self.scroll;
        let hits = self.search(text);
        // Za posledním výskytem se pokračuje prvním a před prvním posledním.
        let found = if forward {
            hits.iter().find(|h| h.line() > at || include_current && h.line() == at).or(hits.first())
        } else {
            hits.iter().rev().find(|h| h.line() < at).or(hits.last())
        };
        let Some(line) = found.map(Hit::line) else { return Found::Nowhere };
        self.scroll_to(line);
        if self.scroll == at && !include_current { Found::AlreadyVisible } else { Found::Moved }
    }
}

/// Jak dopadlo hledání na stránce.
pub(super) enum Found {
    Moved,
    /// Další výskyty jsou na konci stránky, který už je celý vidět.
    AlreadyVisible,
    Nowhere,
}

fn find_article(page: &Page, look: Look) -> Option<Article> {
    if look.reader && page.url.scheme() != "about" { reader::extract(page) } else { None }
}

/// Řádek nového rozvržení se stejným textem, jaký byl ve starém na řádku `scroll`.
fn same_place(old: &Layout, scroll: usize, new: &Layout) -> usize {
    let words = |layout: &Layout, from: usize| -> Vec<(usize, String)> {
        let lines = layout.lines.iter().enumerate().skip(from);
        let split = |(y, line)| {
            let words: Vec<_> = line_text(line).split_whitespace().map(|w| (y, w.to_string())).collect();
            words
        };
        // Čáry rámečků a odrážky se mohou lišit.
        lines.flat_map(split).filter(|(_, w)| w.chars().any(char::is_alphanumeric)).collect()
    };
    if scroll == 0 {
        return 0;
    }
    let (wanted, all) = (words(old, scroll), words(new, 0));
    // Začátek obrazovky mohl být v okolí článku, tak se zkouší i text pod ním.
    let samples = wanted.windows(6).take(400);
    let same = |a: &[(usize, String)], b: &[(usize, String)]| a.iter().zip(b).all(|(a, b)| a.1 == b.1);
    samples.filter_map(|s| all.windows(6).find(|w| same(s, w))).map(|w| w[0].0).next().unwrap_or(0)
}

fn lay_out(page: &Page, width: usize, images: &Store, article: Option<&Article>) -> Layout {
    let lookup = |url: &Url| images.known(url);
    let sizes = Sizes { font: images.font(), lookup: &lookup };
    render(page, width, (images.show != Show::Nothing).then_some(&sizes), true, article)
}

impl App {
    pub(super) fn look(&self) -> Look {
        let w = self.area.width.saturating_sub(2);
        let width = if self.wide { w } else { w.min(TEXT_WIDTH) }.max(10) as usize;
        let reader_width = if self.wide { width } else { width.min(READER_WIDTH) };
        Look { width, reader_width, reader: self.reader, height: self.area.height.max(1) as usize }
    }

    fn toggle_reader(&mut self) {
        self.reader = !self.reader;
        self.replace_pictures();
        self.fit();
        self.message = Some(match (self.reader, self.tabs.view().article.is_some()) {
            (true, true) => t().messages.reader_on,
            (true, false) => t().messages.reader_on_no_article,
            (false, _) => t().messages.reader_off,
        }.into());
    }

    /// Pořadí právě platné možnosti.
    pub(super) fn choice(&self, setting: Setting) -> usize {
        match setting {
            Setting::Images => self.images.show as usize,
            Setting::Wide => self.wide.into(),
            Setting::Reader => self.reader.into(),
            Setting::Theme => self.appearance as usize,
            Setting::TextVideo => self.text_video.into(),
            Setting::Language => self.language,
            Setting::RestoreTabs => self.restore_tabs.into(),
            Setting::History => self.history.keep as usize,
            Setting::ClearHistory | Setting::DownloadDir | Setting::SearchEngines => 0,
        }
    }

    /// Terminál bez grafiky skládá obrázky i video ze znaků vždycky.
    pub(super) fn text_only(&self) -> bool {
        self.images.protocol_type() == ProtocolType::Halfblocks
    }

    /// Přepne na další, nebo předchozí možnost do ukončení programu. Trvale ji ukládá jen nabídka.
    pub(super) fn step(&mut self, setting: Setting, forward: bool) {
        let count = setting.count();
        let step = if forward { 1 } else { count.saturating_sub(1) };
        match setting {
            Setting::Images => {
                let next = |show: Show| Show::ALL[(show as usize + step) % count];
                let mut show = next(self.images.show);
                // Bez grafiky by se proti zapnutým obrázkům nic nezměnilo.
                if show == Show::Text && self.text_only() {
                    show = next(show);
                }
                self.replace_pictures();
                self.images.show = show;
                self.images.version += 1;
                self.message = Some((t().messages.images)(&setting.value(show as usize)));
                self.fit();
            }
            Setting::Wide => {
                self.wide = !self.wide;
                self.fit();
            }
            Setting::Reader => self.toggle_reader(),
            Setting::Theme => self.appearance = Appearance::ALL[(self.appearance as usize + step) % count],
            Setting::TextVideo => self.text_video = !self.text_video,
            Setting::RestoreTabs => {
                self.restore_tabs = !self.restore_tabs;
                self.keeps_tabs();
            }
            // Kratší doba se projeví až při dalším spuštění, takže se dá přes nabídku bezpečně přejít.
            Setting::History => self.history.keep = Keep::ALL[(self.history.keep as usize + step) % count],
            Setting::ClearHistory | Setting::DownloadDir | Setting::SearchEngines => {}
            Setting::Language => {
                self.language = (self.language + step) % count;
                texts::choose(self.language);
                self.translate();
            }
        }
    }

    pub(super) fn theme(&self) -> Theme {
        Theme::new(self.appearance, self.images.terminal, self.truecolor)
    }

    /// Přepne světlý a tmavý vzhled do ukončení programu. Ten, který odpovídá terminálu, nechá terminálu i pozadí.
    pub(super) fn toggle_theme(&mut self) {
        let light = !self.theme().is_light();
        self.appearance = match light {
            _ if light == theme::is_light(self.images.terminal) => Appearance::Terminal,
            true => Appearance::Light,
            false => Appearance::Dark,
        };
        self.message = Some(if light { t().messages.theme_light } else { t().messages.theme_dark }.into());
    }

    /// Promítne změnu jazyka do otevřených stránek. Chybové stránky zůstanou, jak byly, do nového načtení.
    fn translate(&mut self) {
        self.replace_pictures();
        for view in self.tabs.views_mut() {
            view.rebuild(&self.bookmarks, &self.history, &self.images);
        }
        // Do cizích stránek doplňuje Pavouk popisky až při rozvržení.
        self.images.version += 1;
        self.fit();
    }

    /// Obrázky na obrazovce se změní. Terminál se proto musí překreslit celý, jinak by po nich mohly zůstat zbytky.
    pub(super) fn replace_pictures(&mut self) {
        self.redraw |= !self.tabs.view().layout.pictures.is_empty();
    }

    /// Přizpůsobí stránku současnému oknu a nastavení a řekne si o obrázky, které na ní chybí.
    pub(super) fn fit(&mut self) {
        let look = self.look();
        let view = self.tabs.view_mut();
        if view.look != look || view.images != self.images.version {
            view.relayout(look, &self.images);
        }
        if self.images.show != Show::Nothing {
            self.images.request(&view.layout.wanted, &view.page);
        }
        view.clamp();
    }
}
