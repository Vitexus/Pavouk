//! Kreslení na obrazovku.

use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Margin, Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::widgets::{Block, BorderType, Clear, Widget};
use ratatui_image::sliced::{SignedPosition, SlicedImage};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use super::App;
use super::engines::Part;
use super::input::{Mode, PromptKind, Question};
use super::outline::Outline;
use super::suggest::short_address;
use super::tabs::Tab;
use crate::feed::{self, Link};
use crate::history::Keep;
use crate::images::Show;
use crate::page::{Kind, clean};
use crate::player::{self, Playback};
use crate::render::{Item, Media};
use crate::engines::Engine;
use crate::settings::Setting;
use crate::texts::t;
use crate::theme::{self, Appearance};

/// Od téhle výšky terminálu má lišta panelů vlastní rámeček.
const FRAMED_TABS: u16 = 16;
/// Dočasná barva rámečků, kterou `tint` po nakreslení nahradí přechodem.
const FRAME: Style = Style::new().fg(Color::Magenta);
/// Odstíny pavouka z loga, od levého horního rohu k pravému dolnímu.
const PURPLE: [(u8, u8, u8); 4] = [(0xc0, 0x84, 0xfc), (0xa8, 0x55, 0xf7), (0x93, 0x33, 0xea), (0x6b, 0x21, 0xa8)];
/// Nejbližší barvy pro terminály, které umí jen 256 barev.
const PURPLE_256: [u8; 4] = [141, 135, 93, 55];

impl App {
    pub(super) fn left(&self) -> u16 {
        self.area.x + self.area.width.saturating_sub(self.tabs.view().width as u16) / 2
    }

    pub(super) fn draw(&mut self, frame: &mut Frame) {
        let theme = self.theme();
        if self.images.background != theme.background() {
            self.images.background = theme.background();
            self.replace_pictures();
        }
        let mut pictures = Vec::new();
        let cursor = self.draw_screen(frame, &mut pictures);
        if let Some(cursor) = cursor {
            // Kurzor terminálu by na opačném pozadí nemusel být vidět.
            match theme.background() {
                Some(_) => {
                    let place = Rect::new(cursor.x, cursor.y, 1, 1);
                    frame.buffer_mut().set_style(place, Style::new().add_modifier(Modifier::REVERSED));
                }
                None => frame.set_cursor_position(cursor),
            }
        }
        theme.paint(frame.buffer_mut(), &pictures);
    }

    /// Nakreslí obrazovku základními barvami, `pictures` doplní o místa s obrázky. Vrací místo kurzoru.
    fn draw_screen(&mut self, frame: &mut Frame, pictures: &mut Vec<Rect>) -> Option<Position> {
        let full = frame.area();
        // Lišta panelů se objeví, až když je jich víc.
        // V nízkém terminálu zůstane bez rámečku, aby zbylo místo na stránku.
        let bar = match self.tabs.len() {
            1 => 0,
            _ if full.height < FRAMED_TABS => 1,
            _ => 3,
        };
        if full.height < 3 + bar || full.width < 12 {
            return None;
        }
        let outline = Rect { y: full.y + bar, height: full.height - bar, ..full };
        let block = Block::bordered().border_type(BorderType::Rounded).border_style(FRAME);
        let area = block.inner(outline);
        let tabs = Rect { height: bar, ..full };
        self.tab_row = if bar == 3 { block.inner(tabs) } else { tabs };
        if area != self.area {
            self.area = area;
            self.fit();
        }
        if bar == 3 {
            (&block).render(tabs, frame.buffer_mut());
            draw_label(frame.buffer_mut(), tabs.x + 2, tabs.y, t().screen.tabs, Style::new().add_modifier(Modifier::BOLD), TOP);
        }
        block.render(outline, frame.buffer_mut());
        self.draw_page(frame.buffer_mut(), pictures);
        if bar > 0 {
            self.draw_tabs(frame.buffer_mut(), self.tab_row);
        }
        self.draw_header(frame.buffer_mut(), Rect { height: 1, ..outline });
        let bottom = Rect::new(full.x, full.bottom() - 1, full.width, 1);
        let cursor = self.draw_footer(frame.buffer_mut(), bottom);
        if bar == 3 {
            tint(frame.buffer_mut(), tabs, self.truecolor);
        }
        tint(frame.buffer_mut(), outline, self.truecolor);
        self.draw_suggestions(frame.buffer_mut(), outline);
        if let Mode::Select { field, index } = self.mode {
            self.draw_select(frame.buffer_mut(), field, index);
        }
        if let Some(index) = self.settings_index() {
            self.draw_settings(frame.buffer_mut(), index);
        }
        if let Some(index) = self.engines_index() {
            self.draw_engines(frame.buffer_mut(), index);
        }
        if let Mode::Feeds { index, links } = &self.mode {
            self.draw_feeds(frame.buffer_mut(), *index, links);
        }
        if let Some(outline) = self.outline() {
            self.draw_outline(frame.buffer_mut(), &outline);
        }
        if let Mode::Ask { question, yes } = self.mode {
            self.draw_question(frame.buffer_mut(), question, yes);
        }
        if let Some(Playback { kind, window: Some(window), .. }) = self.playback {
            self.draw_window(frame.buffer_mut(), window.area, kind);
        }
        cursor.map(|x| Position::new(x, bottom.y))
    }

    /// Rámeček pro video nebo zvuk. Obraz do něj kreslí `mpv`, do té doby je v něm jen upozornění.
    fn draw_window(&self, buf: &mut Buffer, inner: Rect, kind: Media) {
        let texts = &t().screen;
        let (title, text) = match kind {
            Media::Audio => (texts.audio, texts.audio_loading),
            _ => (texts.video, texts.video_loading),
        };
        let area = Rect::new(inner.x - 1, inner.y - 1, inner.width + 2, inner.height + 2);
        // Terminál se mohl těsně před přehráním zmenšit.
        if area.intersection(buf.area) != area {
            return;
        }
        self.draw_box(buf, area, title, texts.player_keys);
        let x = inner.x + inner.width.saturating_sub(text.width() as u16) / 2;
        buf.set_string(x, inner.y + inner.height / 2, text, Style::new().fg(Color::Yellow));
    }

    /// Prázdný rámeček přes stránku, v horní hraně s názvem a v dolní s klávesami.
    fn draw_box(&self, buf: &mut Buffer, area: Rect, title: &str, keys: &str) {
        Clear.render(area, buf);
        Block::bordered().border_type(BorderType::Rounded).border_style(FRAME).render(area, buf);
        let room = area.width.saturating_sub(6) as usize;
        draw_label(buf, area.x + 2, area.y, &shorten(title, room), Style::new().add_modifier(Modifier::BOLD), TOP);
        draw_label(buf, area.x + 2, area.bottom() - 1, &shorten(keys, room), Style::new().fg(Color::DarkGray), BOTTOM);
        tint(buf, area, self.truecolor);
    }

    fn draw_page(&mut self, buf: &mut Buffer, pictures: &mut Vec<Rect>) {
        let left = self.left();
        let right = self.area.right();
        for row in 0..self.area.height {
            let y = self.area.y + row;
            let Some(line) = self.tabs.view().layout.lines.get(self.tabs.view().scroll + row as usize) else { break };
            let mut x = left;
            for span in line {
                let focused = span.item.is_some() && span.item == self.tabs.view().focus;
                // U pole v rámečku se zvýrazní jen vnitřek, hrany zůstanou čitelné.
                let edge = span.text.starts_with(['╭', '│', '╰']) && matches!(span.item.map(|i| &self.tabs.view().layout.items[i]), Some(Item::Field(_)));
                let style = match (focused, edge) {
                    (false, _) => span.style,
                    (true, true) => span.style.add_modifier(Modifier::BOLD),
                    (true, false) => span.style.add_modifier(Modifier::REVERSED),
                };
                x = buf.set_stringn(x, y, &span.text, right.saturating_sub(x) as usize, style).0;
            }
        }
        let scroll = self.tabs.view().scroll;
        let shown = scroll..scroll + self.area.height as usize;
        let hits = self.tabs.view_mut().search(&self.search);
        for &(line, col, width) in hits.iter().flat_map(|h| &h.places).filter(|p| shown.contains(&p.0)) {
            let place = Rect::new(left.saturating_add(col as u16), self.area.y + (line - scroll) as u16, width as u16, 1);
            buf.set_style(place.intersection(self.area), Style::new().bg(Color::Yellow).fg(Color::Black));
        }
        self.draw_pictures(buf, left, pictures);
        if let Mode::Hints { typed, .. } = &self.mode {
            let style = Style::new().bg(Color::Yellow).fg(Color::Black).add_modifier(Modifier::BOLD);
            for (n, item) in self.tabs.view().visible_items().into_iter().enumerate() {
                let label = (n + 1).to_string();
                if let (true, Some((line, col))) = (label.starts_with(typed.as_str()), self.tabs.view().layout.positions[item]) {
                    let x = left + col as u16;
                    let y = self.area.y + (line - self.tabs.view().scroll) as u16;
                    if x < right {
                        buf.set_stringn(x, y, &label, (right - x) as usize, style);
                    }
                }
            }
        }
    }

    fn draw_pictures(&mut self, buf: &mut Buffer, left: u16, places: &mut Vec<Rect>) {
        // Čísla odkazů ani výběr by přes obrázek nebyly vidět, tak ho na chvíli nahradí popisek.
        let show = match &self.mode {
            Mode::Normal | Mode::Prefix(_) => true,
            Mode::Prompt(p) => !matches!(p.kind, PromptKind::Heading(_) | PromptKind::DownloadDir | PromptKind::Engine(_)),
            _ => false,
        };
        let scroll = self.tabs.view().scroll;
        // Obrázek by překryl i návrhy adres, tak končí nad nimi.
        let suggestions = self.suggestions_area().height;
        let height = self.area.height - if suggestions > 0 { suggestions + 1 } else { 0 };
        let bottom = scroll + height as usize;
        for p in &self.tabs.view().layout.pictures {
            let x = left.saturating_add(p.col as u16);
            if p.line >= bottom || p.line + p.rows <= scroll || x >= self.area.right() {
                continue;
            }
            let first = p.line.max(scroll);
            let y = self.area.y + (first - scroll) as u16;
            let shown = (p.line + p.rows).min(bottom) - first;
            if p.item.is_some() && p.item == self.tabs.view().focus && x > 0 {
                for row in 0..shown as u16 {
                    buf.set_string(x - 1, y + row, "▐", Style::new().fg(Color::Yellow));
                }
            }
            let ready = if show { self.images.protocol(&p.url, (p.cols as u16, p.rows as u16)) } else { None };
            match ready {
                Some(ready) => {
                    let area = Rect::new(x, self.area.y, self.area.right() - x, height);
                    let position = SignedPosition { x: 0, y: (p.line as i64 - scroll as i64) as i16 };
                    SlicedImage::new(ready, position).render(area, buf);
                    places.push(Rect::new(x, y, p.cols as u16, shown as u16).intersection(area));
                }
                None => {
                    let room = p.cols.min((self.area.right() - x) as usize);
                    let dim = Style::new().fg(Color::DarkGray);
                    buf.set_stringn(x, y, shorten(&format!("     {}", t().screen.picture), room), room, dim);
                }
            }
        }
    }

    fn draw_tabs(&self, buf: &mut Buffer, area: Rect) {
        let tabs: Vec<&Tab> = self.tabs.iter().collect();
        for (i, x, w) in self.tabs.bar(area.width) {
            let style = if i == self.tabs.index() {
                Style::new().add_modifier(Modifier::REVERSED | Modifier::BOLD)
            } else {
                Style::new().fg(Color::Gray)
            };
            let busy = if tabs[i].loading.is_some() { "… " } else { "" };
            let room = w.saturating_sub(1) as usize;
            let label = shorten(&format!(" {} {busy}{}", i + 1, tabs[i].title()), room);
            buf.set_style(Rect::new(area.x + x, area.y, room as u16, 1), style);
            buf.set_stringn(area.x + x, area.y, label, room, style);
        }
    }

    fn draw_header(&self, buf: &mut Buffer, area: Rect) {
        let page = &self.tabs.view().page;
        let star = if self.bookmarks.contains(page.url.as_str()) { "★ " } else { "" };
        let feed = if feed::is_feed(page) { feed::ICON } else { "" };
        let js = if page.request.js { "[JS] " } else { "" };
        let reading = if self.tabs.view().article.is_some() { format!("{} ", t().screen.reading) } else { String::new() };
        let title = if page.title.is_empty() { t().screen.untitled } else { &page.title };
        let bold = Style::new().add_modifier(Modifier::BOLD);
        let title = shorten(&format!("{reading}{js}{feed}{star}{title}"), (area.width as usize * 3 / 5).saturating_sub(4));
        let x = draw_label(buf, area.x + 2, area.y, &title, bold, TOP);
        // Adresa končí dva sloupce před rohem a od názvu ji dělí aspoň kousek čáry.
        let room = area.right().saturating_sub(x + 5) as usize;
        if room >= 8 {
            let url = shorten(page.url.as_str(), room);
            draw_label(buf, area.right() - url.width() as u16 - 4, area.y, &url, Style::default(), TOP);
        }
    }

    /// Návrhy k rozepsané adrese, od stránky je dělí čára.
    fn draw_suggestions(&self, buf: &mut Buffer, outline: Rect) {
        let (suggestions, selected) = self.suggestions();
        let area = self.suggestions_area();
        if suggestions.is_empty() {
            return;
        }
        let texts = &t().suggest;
        let whole = Rect { y: area.y - 1, height: area.height + 2, ..outline };
        let top = Rect { height: 1, ..whole };
        Clear.render(Rect { height: area.height + 1, ..Rect { y: top.y, ..area } }, buf);
        buf.set_string(top.x, top.y, format!("├{}┤", "─".repeat(area.width as usize)), FRAME);
        let end = draw_label(buf, top.x + 2, top.y, texts.title, Style::new().add_modifier(Modifier::BOLD), TOP);
        let keys = top.right().saturating_sub(texts.keys.width() as u16 + 4);
        if keys > end {
            draw_label(buf, keys, top.y, texts.keys, Style::new().fg(Color::DarkGray), TOP);
        }
        tint(buf, whole, self.truecolor);
        let room = area.width.saturating_sub(4) as usize;
        for (y, (i, page)) in (area.y..).zip(suggestions.iter().enumerate()) {
            let star = if page.bookmark { "★" } else { " " };
            let address = clean(short_address(&page.url));
            let title = if page.title.is_empty() { &address } else { &page.title };
            let x = buf.set_stringn(area.x + 1, y, format!("{star} {}", shorten(title, room * 3 / 5)), room, Style::default()).0;
            let left = (area.right() - 1).saturating_sub(x + 3) as usize;
            if !page.title.is_empty() && left >= 8 {
                let address = shorten(&address, left);
                buf.set_string(area.right() - 1 - address.width() as u16, y, address, Style::new().fg(Color::Blue));
            }
            if selected == Some(i) {
                buf.set_style(Rect { y, height: 1, ..area }, Style::new().fg(Color::Reset).add_modifier(Modifier::REVERSED));
            }
        }
    }

    /// Vrací sloupec kurzoru, pokud se právě píše.
    fn draw_footer(&self, buf: &mut Buffer, area: Rect) -> Option<u16> {
        let width = area.width as usize;
        if let Mode::Prompt(p) = &self.mode {
            let label = match p.kind {
                PromptKind::Address | PromptKind::Command => t().screen.address_prompt.to_string(),
                PromptKind::NewTab => t().screen.new_tab_prompt.to_string(),
                PromptKind::Search => "/".to_string(),
                PromptKind::DownloadDir => t().downloads.folder_prompt.to_string(),
                PromptKind::Engine(Part::Keyword) => t().engines.keyword_prompt.to_string(),
                PromptKind::Engine(Part::Name) => t().engines.name_prompt.to_string(),
                PromptKind::Engine(Part::Url) => t().engines.url_prompt.to_string(),
                PromptKind::Heading(_) => t().outline.prompt.to_string(),
                PromptKind::Field(i) => {
                    let f = &self.tabs.view().page.fields[i];
                    let name = if f.label.is_empty() { clean(&f.name) } else { f.label.clone() };
                    let hint = if f.kind == Kind::TextArea { t().screen.new_line_hint } else { "" };
                    format!("{}{hint}: ", shorten(&name, width / 4))
                }
            };
            let secret = matches!(p.kind, PromptKind::Field(i) if self.tabs.view().page.fields[i].kind == Kind::Password);
            let show = |c: char| if secret { '•' } else if c == '\n' { '⏎' } else { c };
            let bold = Style::new().add_modifier(Modifier::BOLD);
            let end = area.right() - 3;
            buf.set_string(area.x + 2, area.y, BOTTOM.0, FRAME);
            buf.set_string(area.x + 3, area.y, " ".repeat((end - area.x - 3) as usize), Style::new().fg(Color::Reset));
            buf.set_string(end, area.y, BOTTOM.1, FRAME);
            let (x, _) = buf.set_stringn(area.x + 3, area.y, &label, width / 2, bold);
            let room = end.saturating_sub(x + 1) as usize;
            // Dlouhý text se posune tak, aby byl kurzor vidět.
            let mut start = p.cursor;
            let mut used = 0;
            while start > 0 {
                let w = show(p.text[start - 1]).width().unwrap_or(0);
                if used + w > room {
                    break;
                }
                used += w;
                start -= 1;
            }
            let text: String = p.text[start..].iter().map(|&c| show(c)).collect();
            buf.set_stringn(x, area.y, text, room, Style::default());
            return Some(x + used as u16);
        }

        let lines = self.tabs.view().layout.lines.len();
        let max = lines.saturating_sub(self.tabs.view().look.height);
        let percent = (self.tabs.view().scroll * 100).checked_div(max);
        let position = percent.map_or_else(|| t().screen.whole_page.to_string(), |p| (t().screen.percent)(&p));
        let dim = Style::new().fg(Color::DarkGray);
        // Seznam zkratek dostane na chvíli celý řádek, jinak by se do běžného terminálu nevešel.
        let whole = matches!(self.mode, Mode::Prefix(_));
        let start = if whole { area.right() - 2 } else { area.right() - position.width() as u16 - 4 };
        if !whole {
            draw_label(buf, start, area.y, &position, dim, BOTTOM);
        }
        // V úzkém okně by na zprávy nezbylo místo.
        let progress = self.download_progress().filter(|_| !whole).map(|text| (start.saturating_sub(text.width() as u16 + 2), text));
        let start = match progress.filter(|(x, _)| *x >= area.x + 16) {
            Some((x, text)) => {
                draw_label(buf, x, area.y, &text, Style::new().fg(Color::Cyan), BOTTOM);
                x
            }
            None => start,
        };

        let (text, style) = if let Mode::Hints { typed, new_tab } = &self.mode {
            let label = if *new_tab { t().screen.link_number_new_tab } else { t().screen.link_number };
            (label(typed), Style::new().add_modifier(Modifier::BOLD))
        } else if let Mode::Prefix(first) = self.mode {
            let keys = match first {
                'g' if !self.downloads.is_empty() => &(t().screen.after_g_downloading.to_owned() + t().screen.after_g),
                'g' => t().screen.after_g,
                'z' => t().screen.after_z,
                _ => t().screen.after_y,
            };
            (format!("{first}:  {keys}"), Style::new().add_modifier(Modifier::BOLD))
        } else if let Some(l) = &self.tabs.current().loading {
            let frames = ['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏'];
            let tick = l.since.elapsed().as_millis() as usize / 80 % frames.len();
            let label = if l.request.js { t().screen.loading_firefox } else { t().screen.loading };
            (format!("{} {}", frames[tick], label(&l.request.url)), Style::new().fg(Color::Yellow))
        } else if let Some(m) = &self.message {
            (m.clone(), Style::new().fg(Color::Yellow))
        } else {
            match self.tabs.view().focus.map(|i| &self.tabs.view().layout.items[i]) {
                Some(Item::Link(href)) => {
                    let url = self.tabs.view().page.resolve(href).map_or_else(|| clean(href), |u| u.to_string());
                    (url, Style::new().fg(Color::Blue))
                }
                Some(Item::Media { kind: Media::Document, .. }) => (t().screen.on_document.into(), Style::new().fg(Color::Cyan)),
                Some(Item::Media { .. }) => (t().screen.on_media.into(), Style::new().fg(Color::Cyan)),
                Some(Item::Field(_)) => (t().screen.on_field.into(), dim),
                None => (t().screen.on_page.into(), dim),
            }
        };
        let room = start.saturating_sub(area.x + 5) as usize;
        if room > 0 {
            draw_label(buf, area.x + 2, area.y, &shorten(&text, room), style, BOTTOM);
        }
        None
    }

    /// Možnosti výběru ve formuláři.
    fn options(&self, field: usize) -> &[(String, String)] {
        match &self.tabs.view().page.fields[field].kind {
            Kind::Select(options) => options,
            _ => &[],
        }
    }

    /// Okno s možnostmi a pořadí první, která je v něm vidět.
    pub(super) fn select_window(&self, field: usize, index: usize) -> (Rect, usize) {
        let options = self.options(field);
        let widest = options.iter().map(|o| o.1.width()).max().unwrap_or(0);
        let w = (widest as u16).saturating_add(4).max(12).min(self.area.width);
        let h = (options.len().min(1000) as u16 + 2).min(self.area.height);
        let area = Rect::new(self.area.x + (self.area.width - w) / 2, self.area.y + (self.area.height - h) / 2, w, h);
        (area, (index + 1).saturating_sub(h.saturating_sub(2) as usize))
    }

    fn draw_select(&self, buf: &mut Buffer, field: usize, index: usize) {
        let (area, first) = self.select_window(field, index);
        Clear.render(area, buf);
        let block = Block::bordered().border_type(BorderType::Rounded).border_style(FRAME);
        let inner = block.inner(area);
        block.render(area, buf);
        tint(buf, area, self.truecolor);
        for (row, (i, (_, label))) in self.options(field).iter().enumerate().skip(first).take(inner.height as usize).enumerate() {
            let line = Rect::new(inner.x, inner.y + row as u16, inner.width, 1);
            let style = if i == index { Style::new().add_modifier(Modifier::REVERSED) } else { Style::default() };
            buf.set_style(line, style);
            buf.set_stringn(line.x + 1, line.y, label, line.width.saturating_sub(1) as usize, style);
        }
    }

    /// Co se před ukončením ztratí: více otevřených panelů a rozběhnuté stahování.
    fn lost_by_quitting(&self) -> Vec<String> {
        let texts = &t().quit;
        let tabs = (self.tabs.len() > 1 && self.session.is_none()).then(|| (texts.tabs)(&self.tabs.len()));
        let downloads = (!self.downloads.is_empty()).then(|| (texts.downloads)(&self.downloads.len()));
        tabs.into_iter().chain(downloads).collect()
    }

    /// Okno s otázkou a řádky textu nad odpověďmi.
    fn question_window(&self, question: Question) -> (Rect, Vec<String>) {
        let (mut lines, text) = match question {
            Question::Quit => (self.lost_by_quitting(), t().quit.question),
            Question::ClearHistory => (Vec::new(), t().history.clear_question),
        };
        lines.extend([text.into(), String::new()]);
        // Vychází z celého terminálu, ať se odpovědi vejdou i do nízkého okna, kde na stránku zbývá jediný řádek.
        let full = Rect::new(0, 0, self.area.right() + 1, self.area.bottom() + 1);
        let widest = lines.iter().map(|l| l.width()).max().unwrap_or(0).max(t().question.keys.width() + 2);
        let (w, h) = ((widest as u16 + 6).min(full.width), (lines.len() as u16 + 3).min(full.height));
        let area = Rect::new(full.x + (full.width - w) / 2, full.y + (full.height - h) / 2, w, h);
        // Kde není místo, stačí samotná otázka.
        let fits = h as usize >= lines.len() + 3;
        (area, if fits { lines } else { vec![text.into()] })
    }

    /// Místa odpovědí Ano a Ne.
    pub(super) fn answers(&self, question: Question) -> [Rect; 2] {
        let inner = self.question_window(question).0.inner(Margin::new(2, 1));
        let width = |answer: &str| answer.width() as u16 + 2;
        let (yes, no) = (width(t().question.yes), width(t().question.no));
        let row = |x, width| Rect::new(x, inner.bottom().saturating_sub(1), width, 1).intersection(inner);
        [row(inner.x, yes), row(inner.x + yes + 2, no)]
    }

    fn draw_question(&self, buf: &mut Buffer, question: Question, yes: bool) {
        let texts = &t().question;
        let title = match question {
            Question::Quit => t().quit.title,
            Question::ClearHistory => t().settings.clear_history,
        };
        let (area, lines) = self.question_window(question);
        self.draw_box(buf, area, title, texts.keys);
        let inner = area.inner(Margin::new(2, 1));
        let room = inner.width as usize;
        for (y, line) in (inner.y..).zip(lines) {
            buf.set_stringn(inner.x, y, shorten(&line, room), room, Style::default());
        }
        for ((answer, selected), place) in [(texts.yes, yes), (texts.no, !yes)].into_iter().zip(self.answers(question)) {
            let style = if selected { Style::new().add_modifier(Modifier::REVERSED | Modifier::BOLD) } else { Style::default() };
            buf.set_stringn(place.x, place.y, format!(" {answer} "), place.width as usize, style);
        }
    }

    /// Okno osnovy a pořadí prvního nadpisu, který je v něm vidět. Podle toho se kreslí i hledá místo kliknutí.
    pub(super) fn outline_window(&self, outline: &Outline) -> (Rect, usize) {
        let labels = self.outline_labels();
        // Velikost okna se při hledání nemění.
        let widest = labels.iter().map(|l| l.width()).max().unwrap_or(0).max(t().outline.keys.width() + 2);
        let w = widest.saturating_add(4).min(self.area.width as usize) as u16;
        let h = labels.len().saturating_add(2).min(self.area.height as usize) as u16;
        let area = Rect::new(self.area.x + (self.area.width - w) / 2, self.area.y + (self.area.height - h) / 2, w, h);
        // Vybraný nadpis se drží uprostřed, ať je vidět, co je před ním i za ním.
        let rows = h.saturating_sub(2) as usize;
        let first = outline.selected.saturating_sub(rows / 2).min(outline.shown.len().saturating_sub(rows));
        (area, first)
    }

    /// Nadpisy odsazené podle úrovní, které na stránce jsou.
    fn outline_labels(&self) -> Vec<String> {
        let headings = &self.tabs.view().layout.headings;
        let mut levels: Vec<u8> = headings.iter().map(|h| h.level).collect();
        levels.sort_unstable();
        levels.dedup();
        let depth = |level| levels.iter().position(|l| *l == level).unwrap_or(0);
        headings.iter().map(|h| format!("{}{}", "  ".repeat(depth(h.level)), h.text)).collect()
    }

    fn draw_outline(&self, buf: &mut Buffer, outline: &Outline) {
        let texts = &t().outline;
        let labels = self.outline_labels();
        let (area, first) = self.outline_window(outline);
        self.draw_box(buf, area, texts.title, if outline.searching { texts.search_keys } else { texts.keys });
        let inner = area.inner(Margin::new(1, 1));
        let (rows, room) = (inner.height as usize, inner.width.saturating_sub(2) as usize);
        if outline.shown.is_empty() && rows > 0 {
            buf.set_stringn(inner.x + 1, inner.y, shorten(texts.nothing, room), room, Style::new().fg(Color::DarkGray));
        }
        for (y, (n, &i)) in (inner.y..).zip(outline.shown.iter().enumerate().skip(first).take(rows)) {
            buf.set_stringn(inner.x + 1, y, shorten(&labels[i], room), room, Style::default());
            if n == outline.selected {
                buf.set_style(Rect::new(inner.x, y, inner.width, 1), Style::new().add_modifier(Modifier::REVERSED));
            }
        }
    }

    /// Okno nastavení, kolik řádků nabídky se do něj vejde a pořadí prvního z nich.
    pub(super) fn settings_window(&self, index: usize) -> (Rect, u16, usize) {
        self.menu_window(Setting::ALL.len() as u16, 62, index)
    }

    pub(super) fn engines_window(&self, index: usize) -> (Rect, u16, usize) {
        self.menu_window(self.settings.engines().list().len() as u16, 70, index)
    }

    fn menu_window(&self, count: u16, width: u16, index: usize) -> (Rect, u16, usize) {
        // Pod seznamem je prázdný řádek a vysvětlivka k vybranému řádku.
        let (w, h) = (width.min(self.area.width), (count + 4).min(self.area.height));
        let area = Rect::new(self.area.x + (self.area.width - w) / 2, self.area.y + (self.area.height - h) / 2, w, h);
        let inner = h.saturating_sub(2);
        let rows = if inner >= count + 2 { count } else { inner };
        (area, rows, (index + 1).saturating_sub(rows as usize))
    }

    fn draw_engines(&self, buf: &mut Buffer, index: usize) {
        let (area, rows, first) = self.engines_window(index);
        let texts = &t().engines;
        self.draw_box(buf, area, texts.title, texts.keys);
        let inner = area.inner(Margin::new(1, 1));
        let room = inner.width.saturating_sub(2) as usize;
        let dim = Style::new().fg(Color::DarkGray);
        let engines = self.settings.engines();
        let keyword = |e: &Engine| shorten(&clean(&e.keyword), room / 3);
        let widest = engines.list().iter().map(|e| keyword(e).width()).max().unwrap_or(0);
        for (y, (i, engine)) in (inner.y..).zip(engines.list().iter().enumerate().skip(first).take(rows as usize)) {
            let line = Rect::new(inner.x, y, inner.width, 1);
            let keyword = keyword(engine);
            let text = format!("{keyword}{}   {}", " ".repeat(widest - keyword.width()), clean(&engine.name));
            let end = buf.set_stringn(line.x + 1, y, shorten(&text, room), room, Style::default()).0;
            let x = line.right().saturating_sub(texts.default.width() as u16 + 1);
            if i == 0 && x > end {
                buf.set_string(x, y, texts.default, dim);
            }
            if i == index {
                buf.set_style(line, Style::new().fg(Color::Reset).add_modifier(Modifier::REVERSED));
            }
        }
        if let Some(selected) = engines.list().get(index).filter(|_| inner.height > rows) {
            buf.set_stringn(inner.x + 1, inner.bottom() - 1, shorten(&self.engine_hint(selected), room), room, dim);
        }
    }

    pub(super) fn feeds_window(&self, index: usize, count: usize) -> (Rect, u16, usize) {
        self.menu_window(count.min(1000) as u16, 70, index)
    }

    /// Kanály stránky, pod seznamem adresa toho vybraného.
    fn draw_feeds(&self, buf: &mut Buffer, index: usize, links: &[Link]) {
        let (area, rows, first) = self.feeds_window(index, links.len());
        self.draw_box(buf, area, t().feeds.title, t().feeds.keys);
        let inner = area.inner(Margin::new(1, 1));
        let room = inner.width.saturating_sub(2) as usize;
        for (y, (i, link)) in (inner.y..).zip(links.iter().enumerate().skip(first).take(rows as usize)) {
            // Adresy kanálů jednoho webu se liší až na konci.
            let title = if link.title.is_empty() { shorten_start(link.url.as_str(), room) } else { shorten(&link.title, room) };
            buf.set_stringn(inner.x + 1, y, title, room, Style::default());
            if i == index {
                buf.set_style(Rect::new(inner.x, y, inner.width, 1), Style::new().fg(Color::Reset).add_modifier(Modifier::REVERSED));
            }
        }
        if let Some(link) = links.get(index).filter(|_| inner.height > rows) {
            let style = Style::new().fg(Color::DarkGray);
            buf.set_stringn(inner.x + 1, inner.bottom() - 1, shorten_start(link.url.as_str(), room), room, style);
        }
    }

    fn draw_settings(&self, buf: &mut Buffer, index: usize) {
        let (area, rows, first) = self.settings_window(index);
        let texts = &t().settings;
        self.draw_box(buf, area, texts.title, texts.keys);
        let inner = area.inner(Margin::new(1, 1));
        let room = inner.width.saturating_sub(2) as usize;
        let dim = Style::new().fg(Color::DarkGray);
        let widest = Setting::ALL.iter().map(|s| s.label().width()).max().unwrap_or(0);
        for (row, (i, setting)) in Setting::ALL.into_iter().enumerate().skip(first).take(rows as usize).enumerate() {
            let line = Rect::new(inner.x, inner.y + row as u16, inner.width, 1);
            let label = setting.label();
            let value = match setting {
                // Z dlouhé cesty je důležitější konec.
                Setting::DownloadDir => shorten_start(&clean(&self.download_dir_text()), room.saturating_sub(widest + 3)),
                Setting::SearchEngines => clean(&self.settings.engines().list()[0].name),
                Setting::ClearHistory => (texts.history_entries)(&self.history.visits().len()),
                _ => setting.value(self.choice(setting)).to_string(),
            };
            let text = format!("{label}{}   {value}", " ".repeat(widest - label.width()));
            let end = buf.set_stringn(line.x + 1, line.y, shorten(&text, room), room, Style::default()).0;
            let shortcut = setting.shortcut().map(|c| (texts.shortcut)(&c)).unwrap_or_default();
            let x = line.right().saturating_sub(shortcut.width() as u16 + 1);
            if x > end {
                buf.set_string(x, line.y, shortcut, dim);
            }
            if i == index {
                buf.set_style(line, Style::new().fg(Color::Reset).add_modifier(Modifier::REVERSED));
            }
        }
        if inner.height > rows {
            let output = player::video_output(self.video_protocol());
            let hint = match Setting::ALL[index] {
                Setting::Images => match self.images.show {
                    Show::Best if self.text_only() => texts.images_only_text,
                    Show::Best => texts.images_best,
                    Show::Text => texts.images_text,
                    Show::Nothing => texts.images_nothing,
                }
                .into(),
                Setting::Wide => texts.wide_hint.into(),
                Setting::Reader => texts.reader_hint.into(),
                Setting::Theme => match (self.appearance, self.images.terminal) {
                    (Appearance::Terminal, None) => texts.theme_unknown,
                    (Appearance::Terminal, color) if theme::is_light(color) => texts.theme_light_terminal,
                    (Appearance::Terminal, _) => texts.theme_dark_terminal,
                    _ => texts.theme_own,
                }
                .into(),
                Setting::RestoreTabs => texts.restore_tabs_hint.into(),
                Setting::History => match self.history.keep {
                    Keep::Year | Keep::Month => texts.history_limited,
                    Keep::Off => texts.history_off,
                    Keep::Forever => texts.history_forever,
                }
                .into(),
                Setting::ClearHistory => texts.clear_history_hint.into(),
                Setting::DownloadDir => texts.download_dir_hint.into(),
                Setting::SearchEngines => t().engines.hint.into(),
                Setting::Language => texts.language_hint.into(),
                Setting::TextVideo if self.text_only() => (texts.video_only_text)(&output),
                Setting::TextVideo if self.text_video => (texts.video_text)(&output),
                Setting::TextVideo => (texts.video_best)(&output),
            };
            buf.set_stringn(inner.x + 1, inner.bottom() - 1, shorten(&hint, room), room, dim);
        }
    }
}

/// Zakončení popisku vsazeného do horní a dolní hrany rámečku.
const TOP: (&str, &str) = ("┐", "┌");
const BOTTOM: (&str, &str) = ("┘", "└");

/// Vsadí popisek do hrany rámečku. Vrací sloupec za ním.
fn draw_label(buf: &mut Buffer, x: u16, y: u16, text: &str, style: Style, ends: (&str, &str)) -> u16 {
    let x = buf.set_stringn(x, y, ends.0, 1, FRAME).0;
    // Bez vlastní barvy by popisek převzal barvu hrany pod sebou.
    let style = Style::new().fg(Color::Reset).patch(style);
    let x = buf.set_stringn(x, y, text, usize::MAX, style).0;
    buf.set_stringn(x, y, ends.1, 1, FRAME).0
}

/// Obarví hrany rámečku přechodem přes celou obrazovku, takže sousední rámečky na sebe navazují.
/// Popisky a značky v hraně mají vlastní barvu a nemění se.
fn tint(buf: &mut Buffer, frame: Rect, truecolor: bool) {
    let screen = buf.area;
    for position in frame.positions() {
        let edge = position.x == frame.x
            || position.x + 1 == frame.right()
            || position.y == frame.y
            || position.y + 1 == frame.bottom();
        if edge && Some(buf[position].fg) == FRAME.fg {
            let part = |at: u16, size: u16| f32::from(at) / f32::from(size.max(2) - 1);
            let t = (part(position.x - screen.x, screen.width) + part(position.y - screen.y, screen.height)) / 2.0;
            buf[position].fg = purple(t, truecolor);
        }
    }
}

/// Barva přechodu v místě `t` od 0 do 1.
fn purple(t: f32, truecolor: bool) -> Color {
    let last = PURPLE.len() - 1;
    let t = t.clamp(0.0, 1.0) * last as f32;
    if !truecolor {
        return Color::Indexed(PURPLE_256[t.round() as usize]);
    }
    let i = (t as usize).min(last - 1);
    let (from, to) = (PURPLE[i], PURPLE[i + 1]);
    let mix = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * (t - i as f32)).round() as u8;
    Color::Rgb(mix(from.0, to.0), mix(from.1, to.1), mix(from.2, to.2))
}

fn shorten(s: &str, room: usize) -> String {
    if s.width() <= room {
        return s.to_string();
    }
    let mut out = String::new();
    let mut used = 1;
    for c in s.chars() {
        used += c.width().unwrap_or(0);
        if used > room {
            break;
        }
        out.push(c);
    }
    if room > 0 {
        out.push('…');
    }
    out
}

/// Zkrátí text od začátku.
fn shorten_start(s: &str, room: usize) -> String {
    let reversed = |s: &str| s.chars().rev().collect::<String>();
    reversed(&shorten(&reversed(s), room))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_fades_through_logo_colors() {
        let steps = [0.0, 1.0 / 3.0, 2.0 / 3.0, 1.0];
        let shades = PURPLE.map(|(r, g, b)| Color::Rgb(r, g, b));
        assert_eq!(steps.map(|t| purple(t, true)), shades);
        assert_eq!(steps.map(|t| purple(t, false)), PURPLE_256.map(Color::Indexed));

        let area = Rect::new(0, 0, 10, 4);
        let mut buf = Buffer::empty(area);
        Block::bordered().border_style(FRAME).render(area, &mut buf);
        draw_label(&mut buf, 2, 0, "x", Style::new().fg(Color::Blue), TOP);
        draw_label(&mut buf, 5, 0, "x", Style::new(), TOP);
        tint(&mut buf, area, true);
        assert_eq!(buf[(0, 0)].fg, shades[0]);
        assert_eq!(buf[(9, 3)].fg, shades[3]);
        assert_eq!(buf[(3, 0)].fg, Color::Blue);
        assert_eq!(buf[(6, 0)].fg, Color::Reset);
        assert!(buf.content.iter().all(|c| Some(c.fg) != FRAME.fg));
    }

    #[test]
    fn shortens_to_width() {
        assert_eq!(shorten("abcdef", 4), "abc…");
        assert_eq!(shorten("abc", 3), "abc");
        assert_eq!(shorten("abc", 0), "");
        assert_eq!(shorten_start("~/a/bcd", 4), "…bcd");
    }
}
