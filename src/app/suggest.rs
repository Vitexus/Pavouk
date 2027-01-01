//! Napovídání v adresním řádku ze záložek a z historie.

use std::collections::HashMap;

use ratatui::layout::Rect;
use url::Url;

use super::App;
use super::input::{Mode, Prompt, PromptKind};
use crate::bookmarks::Bookmarks;
use crate::history::Visit;
use crate::page::clean;
use crate::search::folded;

/// Víc návrhů by zakrylo stránku a stejně by se v nich dlouho hledalo.
const MOST: usize = 6;
/// Jediné písmeno odpovídá skoro všemu. Navíc by se nabídka mihla při každém `:q`.
const SHORTEST: usize = 2;
const DAY: i64 = 24 * 60 * 60;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Suggestion {
    pub(super) url: String,
    pub(super) title: String,
    pub(super) bookmark: bool,
}

/// Stránka, kterou jde nabídnout.
struct Known {
    page: Suggestion,
    /// Název a adresa v podobě, ve které se hledá.
    text: String,
    /// Kolikrát a jak dávno byla otevřená.
    weight: u32,
    last: i64,
}

/// Návrhy k rozepsané adrese.
#[derive(Default)]
pub(super) struct Suggest {
    /// Připraví se až při prvním hledání.
    known: Option<Vec<Known>>,
    found: Vec<Suggestion>,
    selected: Option<usize>,
    /// Co uživatel napsal, než si vybral návrh.
    typed: Vec<char>,
}

fn known(bookmarks: &Bookmarks, visits: &[Visit]) -> Vec<Known> {
    let mut known: Vec<Known> = Vec::new();
    let mut places: HashMap<&str, usize> = HashMap::new();
    let new = |url: &str, title: &str, bookmark| {
        let page = Suggestion { url: url.into(), title: title.into(), bookmark };
        Known { page, text: String::new(), weight: if bookmark { 200 } else { 0 }, last: 0 }
    };
    for (url, title) in bookmarks.iter() {
        places.entry(url).or_insert_with(|| {
            known.push(new(url, title, true));
            known.len() - 1
        });
    }
    let newest = visits.last().map_or(0, |v| v.time);
    for visit in visits {
        let at = *places.entry(&visit.url).or_insert_with(|| {
            known.push(new(&visit.url, "", false));
            known.len() - 1
        });
        let page = &mut known[at];
        // U záložky platí název, pod kterým je uložená.
        if !visit.title.is_empty() && (!page.page.bookmark || page.page.title.is_empty()) {
            page.page.title.clone_from(&visit.title);
        }
        page.weight = page.weight.saturating_add(match (newest - visit.time) / DAY {
            ..=3 => 100,
            4..=13 => 70,
            14..=30 => 50,
            31..=89 => 30,
            _ => 10,
        });
        page.last = visit.time;
    }
    for page in &mut known {
        page.page.title = clean(&page.page.title);
        page.text = folded(&format!("{} {}", page.page.title, decoded(&page.page.url)));
    }
    known
}

fn decoded(url: &str) -> String {
    percent_encoding::percent_decode_str(url).decode_utf8_lossy().into_owned()
}

/// Stránky, které obsahují všechna napsaná slova. Přednost mají ty, kde jimi nějaké slovo začíná.
fn find(known: &[Known], typed: &str) -> Vec<Suggestion> {
    let typed = folded(&decoded(typed));
    let words: Vec<&str> = typed.split_whitespace().collect();
    if words.is_empty() {
        return Vec::new();
    }
    let starts = |text: &str, word: &str| {
        text.match_indices(word).any(|(at, _)| !text[..at].ends_with(char::is_alphanumeric))
    };
    let matching = known.iter().filter(|k| words.iter().all(|w| k.text.contains(w)));
    let mut found: Vec<_> = matching.map(|k| (words.iter().all(|w| starts(&k.text, w)), k.weight, k.last, k)).collect();
    found.sort_by_key(|(starts, weight, last, _)| std::cmp::Reverse((*starts, *weight, *last)));
    found.into_iter().take(MOST).map(|(.., k)| k.page.clone()).collect()
}

impl Suggest {
    pub(super) fn any(&self) -> bool {
        !self.found.is_empty()
    }
}

impl Prompt {
    /// Píše se do něj adresa?
    fn is_address(&self) -> bool {
        matches!(self.kind, PromptKind::Address | PromptKind::Command | PromptKind::NewTab)
    }
}

impl App {
    /// Vyhledá návrhy k právě změněnému textu.
    pub(super) fn suggest(&mut self) {
        let Mode::Prompt(p) = &mut self.mode else { return };
        if !p.is_address() {
            return;
        }
        p.suggest.selected = None;
        p.suggest.found.clear();
        if p.text.len() < SHORTEST {
            return;
        }
        let known = p.suggest.known.get_or_insert_with(|| {
            self.history.refresh();
            known(&self.bookmarks, self.history.visits())
        });
        p.suggest.found = find(known, &p.text.iter().collect::<String>());
    }

    /// Návrhy, které se vejdou na obrazovku, a pořadí vybraného.
    pub(super) fn suggestions(&self) -> (&[Suggestion], Option<usize>) {
        let Mode::Prompt(p) = &self.mode else { return (&[], None) };
        // Nad návrhy je ještě dělicí čára a aspoň řádek stránky.
        let room = self.area.height.saturating_sub(2) as usize;
        (&p.suggest.found[..p.suggest.found.len().min(room)], p.suggest.selected)
    }

    /// Řádky s návrhy nad adresním řádkem.
    pub(super) fn suggestions_area(&self) -> Rect {
        let rows = self.suggestions().0.len() as u16;
        Rect { y: self.area.bottom() - rows, height: rows, ..self.area }
    }

    /// Vybere další, nebo předchozí návrh. Za posledním se vrátí k tomu, co uživatel napsal.
    pub(super) fn step_suggestion(&mut self, forward: bool) {
        let (shown, selected) = self.suggestions();
        let count = shown.len();
        let next = match (selected, forward) {
            (None, true) => 0,
            (None, false) => count.wrapping_sub(1),
            (Some(i), true) => i + 1,
            (Some(i), false) => i.wrapping_sub(1),
        };
        self.select_suggestion(Some(next).filter(|i| *i < count));
    }

    /// Doplní vybraný návrh do adresního řádku, kde ho jde i upravit.
    pub(super) fn select_suggestion(&mut self, to: Option<usize>) {
        let Mode::Prompt(p) = &mut self.mode else { return };
        if p.suggest.selected.is_none() {
            p.suggest.typed.clone_from(&p.text);
        }
        p.text = match to {
            Some(i) => p.suggest.found[i].url.chars().collect(),
            None => p.suggest.typed.clone(),
        };
        p.cursor = p.text.len();
        p.suggest.selected = to;
    }
}

/// Adresa bez toho, co je skoro u všech stejné.
pub(super) fn short_address(url: &str) -> &str {
    let web = Url::parse(url).is_ok_and(|u| u.scheme() != "file");
    let short = url.split_once("://").filter(|_| web).map_or(url, |(_, rest)| rest);
    short.strip_prefix("www.").unwrap_or(short).trim_end_matches('/')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_and_sorts_pages() {
        let dir = std::env::temp_dir().join(format!("pavouk-test-suggest-{}", std::process::id()));
        let mut bookmarks = Bookmarks::load(Some(dir.join("bookmarks.tsv"))).0;
        bookmarks.toggle("https://zalozka.cz/pavouci", "Pavoučí záložka").unwrap();
        std::fs::remove_dir_all(dir).unwrap();
        let visit = |days: i64, url: &str, title: &str| Visit { time: (1000 - days) * DAY, url: url.into(), title: title.into() };
        let visits = [
            visit(400, "https://stare.cz/", "Pavouk kdysi"),
            visit(200, "https://github.com/MikeshCZ/Pavouk", ""),
            visit(5, "https://zalozka.cz/pavouci", "Jiný název"),
            visit(2, "https://opavouk.cz/", "Opavouk"),
            visit(1, "https://opavouk.cz/", "Opavouk"),
            visit(1, "https://github.com/MikeshCZ/Pavouk", "Repozitář"),
            visit(0, "https://cs.wikipedia.org/wiki/K%C5%99e%C4%8D%C3%ADk", "Hlodavec"),
        ];
        let known = known(&bookmarks, &visits);
        let find = |typed: &str| find(&known, typed).into_iter().map(|s| s.title).collect::<Vec<_>>();
        // Záložka, častější a novější návštěvy, nakonec shoda uprostřed slova.
        assert_eq!(find("PAVOU"), ["Pavoučí záložka", "Repozitář", "Pavouk kdysi", "Opavouk"]);
        assert_eq!(find("git pavouk"), ["Repozitář"]);
        assert_eq!(find("https://github"), ["Repozitář"]);
        assert_eq!(find("krecik wiki"), ["Hlodavec"]);
        assert_eq!(find("wiki/K%C5%99e"), ["Hlodavec"]);
        assert!(find("nic").is_empty() && find("  ").is_empty() && find("jiny nazev").is_empty());
        assert!(super::find(&known, "zalozka")[0].bookmark);
        assert_eq!(super::find(&known, "cz").len(), 4);
    }

    #[test]
    fn shortens_address() {
        assert_eq!(short_address("https://www.a.cz/"), "a.cz");
        assert_eq!(short_address("http://a.cz/b?x=http://c"), "a.cz/b?x=http://c");
        assert_eq!(short_address("file:///a/b.html"), "file:///a/b.html");
    }
}
