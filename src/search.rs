//! Hledání textu na stránce bez ohledu na zalomení řádků, velikost písmen a diakritiku.

use icu_normalizer::DecomposingNormalizerBorrowed;
use unicode_width::UnicodeWidthChar;

use crate::render::{Join, Layout, Line, Part};

/// Místo na stránce: řádek, sloupec a šířka.
type Place = (usize, usize, usize);

/// Nalezený text. Zalomený má místo na každém řádku, kam zasahuje.
#[derive(Debug, PartialEq)]
pub struct Hit {
    pub places: Vec<Place>,
}

impl Hit {
    /// Řádek, na kterém nalezený text začíná.
    pub fn line(&self) -> usize {
        self.places[0].0
    }
}

/// Všechny výskyty `text` v pořadí, v jakém jdou na stránce za sebou.
pub fn search(layout: &Layout, text: &str) -> Vec<Hit> {
    let wanted: Vec<char> = folded(text).chars().collect();
    let mut hits = Vec::new();
    if wanted.is_empty() {
        return hits;
    }
    for block in layout.parts.chunk_by(|_, next| next.join != Join::Nothing) {
        let mut chars: Vec<(char, Place)> = Vec::new();
        for part in block {
            if part.join == Join::Space {
                // Mezera, ve které se řádek zalomil, na stránce není vidět.
                push(&mut chars, ' ', (part.line, part.col, 0));
            }
            each_char(&layout.lines[part.line], part, |c, col, width| {
                fold(c, |c| push(&mut chars, c, (part.line, col, width)));
            });
        }
        let mut at = 0;
        while let Some(window) = chars.get(at..at + wanted.len()) {
            if window.iter().map(|c| c.0).eq(wanted.iter().copied()) {
                let places = places(window.iter().map(|c| c.1));
                if !places.is_empty() {
                    hits.push(Hit { places });
                }
                at += wanted.len();
            } else {
                at += 1;
            }
        }
    }
    // Buňky tabulky jsou za sebou, ale na stránce vedle sebe.
    hits.sort_by_key(|h| h.places[0]);
    hits
}

/// Obsahuje `text` hledaný text? Porovnává stejně jako `search`.
pub fn contains(text: &str, wanted: &str) -> bool {
    folded(text).contains(&folded(wanted))
}

/// Text v podobě, ve které se porovnává.
pub fn folded(text: &str) -> String {
    let mut chars = Vec::new();
    text.chars().for_each(|c| fold(c, |c| push(&mut chars, c, ())));
    chars.into_iter().map(|c| c.0).collect()
}

/// Přidá znak, z více mezer za sebou jen první.
fn push<T>(chars: &mut Vec<(char, T)>, c: char, value: T) {
    let c = if c.is_whitespace() { ' ' } else { c };
    if c != ' ' || chars.last().is_none_or(|last| last.0 != ' ') {
        chars.push((c, value));
    }
}

/// Převede znak na podobu, ve které se porovnává: malé písmeno bez diakritiky.
fn fold(c: char, mut emit: impl FnMut(char)) {
    if c.is_ascii() {
        return emit(c.to_ascii_lowercase());
    }
    // Háčky, čárky a podobná znaménka. Ta z jiných písem, třeba z japonštiny, dělají z písmena jiné.
    let mark = |c: &char| matches!(c, '\u{300}'..='\u{36f}');
    for c in c.to_lowercase() {
        let parts = || DecomposingNormalizerBorrowed::new_nfd().normalize_iter(std::iter::once(c));
        if parts().any(|c| mark(&c)) {
            parts().filter(|c| !mark(c)).for_each(|c| emit(plain(c)));
        } else {
            emit(plain(c));
        }
    }
}

/// Písmena, která Unicode za složená z písmena a znaménka nepovažuje.
fn plain(c: char) -> char {
    match c {
        'ł' => 'l',
        'đ' => 'd',
        'ø' => 'o',
        c => c,
    }
}

/// Projde znaky jednoho úseku řádku i s jejich sloupcem a šířkou.
fn each_char(line: &Line, part: &Part, mut visit: impl FnMut(char, usize, usize)) {
    let mut col = 0;
    for c in line.iter().flat_map(|span| span.text.chars()) {
        let width = c.width().unwrap_or(0);
        if col >= part.col + part.width {
            break;
        }
        if col >= part.col {
            visit(c, col, width);
        }
        col += width;
    }
}

/// Spojí znaky na stejném řádku do jednoho místa.
fn places(chars: impl Iterator<Item = Place>) -> Vec<Place> {
    let mut places: Vec<Place> = Vec::new();
    for (line, col, width) in chars.filter(|c| c.2 > 0) {
        match places.last_mut() {
            Some(last) if last.0 == line => last.2 = col + width - last.1,
            _ => places.push((line, col, width)),
        }
    }
    places
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::page::tests::page;
    use crate::render::render;

    /// Místa všech výskytů na stránce vykreslené do dané šířky.
    fn find(html: &str, width: usize, text: &str) -> Vec<Vec<Place>> {
        search(&render(&page(html), width, None, true, None), text).into_iter().map(|h| h.places).collect()
    }

    #[test]
    fn ignores_case_and_diacritics() {
        let html = "<p>Kůň a KŮŇ a kun</p>";
        for text in ["kůň", "kun", "KUN", "ku\u{30a}n\u{30c}"] {
            assert_eq!(find(html, 80, text), [[(0, 0, 3)], [(0, 6, 3)], [(0, 12, 3)]], "{text}");
        }
        assert_eq!(find("<p>Příliš žluťoučký kůň, Łódź, Đakovo, Tromsø</p>", 80, "prilis zlutoucky kun, lodz, dakovo, tromso").len(), 1);
        assert_eq!(find("<p>Пётр, Ǿ, 한글</p>", 80, "петр, o, 한글").len(), 1);
        // Písmeno s připojeným znaménkem zabírá jediný sloupec.
        assert_eq!(find("<p>ku\u{30a}n\u{30c} b</p>", 80, "kun b"), [[(0, 0, 5)]]);
        assert_eq!(find("<p>日本 a</p>", 80, "A"), [[(0, 5, 1)]]);
        assert!(find("<p>が 각</p>", 80, "か").is_empty() && find("<p>が 각</p>", 80, "가").is_empty(), "jsou to jiná písmena");
        assert!(find(html, 80, "").is_empty() && find(html, 80, "\u{301}").is_empty());
    }

    #[test]
    fn joins_wrapped_lines() {
        // jedna dva | tři čtyři | pět
        let html = "<p>jedna dva tři <b>čty</b>ři pět</p>";
        assert_eq!(find(html, 10, "dva tri"), [[(0, 6, 3), (1, 0, 3)]]);
        assert_eq!(find(html, 10, "dva  tři čtyři p"), [vec![(0, 6, 3), (1, 0, 9), (2, 0, 1)]]);
        assert_eq!(find(html, 10, "dva "), [[(0, 6, 3)]]);
        assert!(find(html, 10, "dvatři").is_empty());
        // Slovo delší než řádek se rozdělí bez mezery.
        let long = "<p>a nejneobhospodařovávatelnějšími b</p>";
        assert_eq!(find(long, 12, "nejneobhospodarovavatelnejsimi").len(), 1);
        assert_eq!(find(long, 12, "hospodar"), [[(1, 7, 5), (2, 0, 3)]]);
        assert_eq!(find("<p>jedna<br>dva</p>", 40, "jedna dva"), [[(0, 0, 5), (1, 0, 3)]]);
        assert_eq!(find("<pre>let a;\n    let b;</pre>", 40, "a; let b"), [[(1, 6, 2), (2, 6, 5)]]);
    }

    #[test]
    fn does_not_join_separate_blocks() {
        for html in ["<p>jedna</p><p>dva</p>", "<div>jedna</div><div>dva</div>", "<ul><li>jedna<li>dva</ul>", "<h2>jedna</h2>dva"] {
            assert!(find(html, 40, "jedna dva").is_empty() && find(html, 40, "jednadva").is_empty(), "{html}");
        }
        assert!(find("<table><tr><td>jedna<td>dva<tr><td>dva<td>x</table>", 40, "jedna dva").is_empty());
    }

    #[test]
    fn finds_inside_frames_quotes_and_lists() {
        // Svislé čáry a odsazení na začátku řádku k textu nepatří, odrážky a čísla ano.
        let text = "jedna dva tři čtyři pět šest";
        assert_eq!(find(&format!("<blockquote>{text}</blockquote>"), 24, "čtyři pět"), [[(0, 16, 5), (1, 2, 3)]]);
        assert_eq!(find(&format!("<ol><li>{text}</ol>"), 26, "1. jedna dva tři čtyři pět"), [[(0, 1, 22), (1, 4, 3)]]);
        assert_eq!(find(&format!("<ul><li>x<ul><li>{text}</ul></ul>"), 28, "pět šest"), [[(1, 24, 3), (2, 4, 4)]]);
        let framed = "<fieldset><legend>Název skupiny</legend>obsah skupiny</fieldset>";
        assert_eq!(find(framed, 40, "skupiny"), [[(0, 9, 7)], [(1, 8, 7)]]);
        let nested = "<blockquote><fieldset><legend>Název</legend>obsah</fieldset></blockquote>";
        assert_eq!((find(nested, 40, "nazev"), find(nested, 40, "obsah")), (vec![vec![(0, 5, 5)]], vec![vec![(1, 4, 5)]]));
        // Text polí a tlačítek.
        assert_eq!(find("<form>Jméno <input value='Jan Novák'></form>", 60, "jan novak"), [[(1, 8, 9)]]);
    }

    #[test]
    fn finds_inside_table_cells() {
        let html = "<table><tr><th>Druh<th>Popis<tr><td>skákavka pruhovaná<td>drobný pavouk, který dobře vidí a skáče na kořist</table>";
        for width in [30, 40, 200] {
            let layout = render(&page(html), width, None, true, None);
            for text in ["skakavka pruhovana", "drobny pavouk, ktery dobre vidi a skace na korist"] {
                let hits = search(&layout, text);
                assert_eq!(hits.len(), 1, "{width} {text}");
                // Na nalezených místech je přesně hledaný text.
                let shown = hits[0].places.iter().map(|&(line, col, width)| {
                    let mut part = String::new();
                    each_char(&layout.lines[line], &Part { line, col, width, join: Join::Nothing }, |c, _, _| fold(c, |c| part.push(c)));
                    part
                });
                assert_eq!(shown.collect::<Vec<_>>().join(" "), text, "{width}");
            }
        }
    }
}
