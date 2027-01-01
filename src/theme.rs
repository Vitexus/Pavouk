//! Světlý a tmavý vzhled. Zbytek programu kreslí základními barvami a hotová obrazovka se tu přebarví.

use std::time::Duration;

use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::style::Color;

use crate::platform;

pub type Rgb = [u8; 3];

/// Možnosti v pořadí, v jakém jsou v nastavení.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Appearance {
    /// Pozadí i základní barvy zůstanou z terminálu, světlému se přizpůsobí jen čitelnost.
    Terminal,
    /// Vlastní pozadí bez ohledu na terminál.
    Dark,
    Light,
}

impl Appearance {
    pub const ALL: [Self; 3] = [Self::Terminal, Self::Dark, Self::Light];
}

/// Podoby jedné barvy.
struct Shade {
    /// Barvy, kterými kreslí zbytek programu.
    from: &'static [Color],
    light: Rgb,
    dark: Rgb,
}

const fn hex(color: u32) -> Rgb {
    let [_, r, g, b] = color.to_be_bytes();
    [r, g, b]
}

const fn rgb(color: u32) -> Color {
    let [r, g, b] = hex(color);
    Color::Rgb(r, g, b)
}

/// Tmavé odstíny jsou z palety Catppuccin Mocha, světlé z Catppuccin Latte. Ty jsou ale většinou ztmavené,
/// aby měl text na světlém pozadí dostatečný kontrast.
const TEXT: [Shade; 11] = [
    Shade { from: &[Color::Magenta], light: hex(0x8839ef), dark: hex(0xcba6f7) },
    Shade { from: &[Color::Blue], light: hex(0x1d62eb), dark: hex(0x89b4fa) },
    Shade { from: &[Color::Cyan], light: hex(0x13787d), dark: hex(0x94e2d5) },
    Shade { from: &[Color::Green], light: hex(0x317b21), dark: hex(0xa6e3a1) },
    Shade { from: &[Color::Yellow], light: hex(0x955f13), dark: hex(0xf9e2af) },
    Shade { from: &[Color::DarkGray], light: hex(0x686b80), dark: hex(0x868ba3) },
    Shade { from: &[Color::Gray], light: hex(0x5c5f77), dark: hex(0xbac2de) },
    // Nadpisy h2, h3, h5 a h6. Čtvrtá úroveň je zelená jako kód.
    Shade { from: &[rgb(0xfab387), Color::Indexed(216)], light: hex(0xb94908), dark: hex(0xfab387) },
    Shade { from: &[rgb(0xf9e2af), Color::Indexed(223)], light: hex(0x955f13), dark: hex(0xf9e2af) },
    Shade { from: &[rgb(0x74c7ec), Color::Indexed(117)], light: hex(0x187788), dark: hex(0x74c7ec) },
    Shade { from: &[rgb(0xb4befe), Color::Indexed(147)], light: hex(0x5565be), dark: hex(0xb4befe) },
];
const GREEN_HEADING: [Color; 2] = [rgb(0xa6e3a1), Color::Indexed(151)];

/// Vlastní pozadí stránky.
pub const LIGHT: Rgb = hex(0xeff1f5);
pub const DARK: Rgb = hex(0x1e1e2e);

const BACKGROUND: Shade = Shade { from: &[Color::Reset], light: LIGHT, dark: DARK };
const FOREGROUND: Shade = Shade { from: &[Color::Reset], light: hex(0x4c4f69), dark: hex(0xcdd6f4) };
/// Pozadí nalezeného textu a čísel odkazů, písmo je na něm vždycky tmavé.
const HIGHLIGHT: Shade = Shade { from: &[Color::Yellow], light: hex(0xe5a13f), dark: hex(0xf9e2af) };
const ON_HIGHLIGHT: Color = rgb(0x11111b);

pub struct Theme {
    light: bool,
    /// Kreslí se i pozadí, ne jen text.
    own_background: bool,
    truecolor: bool,
}

impl Theme {
    /// `terminal` je pozadí terminálu. Když ho neprozradil, považuje se za tmavý.
    pub fn new(look: Appearance, terminal: Option<Rgb>, truecolor: bool) -> Self {
        let light = match look {
            Appearance::Terminal => is_light(terminal),
            Appearance::Dark => false,
            Appearance::Light => true,
        };
        Self { light, own_background: look != Appearance::Terminal, truecolor }
    }

    pub fn is_light(&self) -> bool {
        self.light
    }

    /// Vlastní pozadí. `None` znamená, že je vidět pozadí terminálu.
    pub fn background(&self) -> Option<Rgb> {
        self.own_background.then(|| self.pick(&BACKGROUND))
    }

    /// Přebarví obrazovku. V obrázcích doplní jen pozadí, jejich vlastní barvy nechá být.
    pub fn paint(&self, buf: &mut Buffer, pictures: &[Rect]) {
        if !self.light && !self.own_background {
            return;
        }
        for position in buf.area.positions() {
            let picture = pictures.iter().any(|p| p.contains(position));
            self.paint_cell(buf, position, picture);
        }
    }

    fn paint_cell(&self, buf: &mut Buffer, position: Position, picture: bool) {
        let cell = &mut buf[position];
        if self.own_background {
            if cell.fg == Color::Reset {
                cell.fg = self.color(&FOREGROUND);
            }
            if cell.bg == Color::Reset {
                cell.bg = self.color(&BACKGROUND);
            }
        }
        if picture {
            return;
        }
        if cell.bg == Color::Yellow {
            cell.bg = self.color(&HIGHLIGHT);
            cell.fg = self.fit(ON_HIGHLIGHT);
        } else if let Some(shade) = shade(cell.fg) {
            cell.fg = self.color(shade);
        }
    }

    fn pick(&self, shade: &Shade) -> Rgb {
        if self.light { shade.light } else { shade.dark }
    }

    fn color(&self, shade: &Shade) -> Color {
        let [r, g, b] = self.pick(shade);
        self.fit(Color::Rgb(r, g, b))
    }

    /// Barva, kterou terminál umí.
    fn fit(&self, color: Color) -> Color {
        match color {
            Color::Rgb(r, g, b) if !self.truecolor => Color::Indexed(nearest([r, g, b])),
            color => color,
        }
    }
}

fn shade(color: Color) -> Option<&'static Shade> {
    let color = if GREEN_HEADING.contains(&color) { Color::Green } else { color };
    TEXT.iter().find(|shade| shade.from.contains(&color))
}

/// Je barva spíš světlá? Oko vnímá nejsilněji zelenou a nejslaběji modrou.
pub fn is_light(color: Option<Rgb>) -> bool {
    color.is_some_and(|[r, g, b]| u32::from(r) * 299 + u32::from(g) * 587 + u32::from(b) * 114 > 127_500)
}

/// Jas barvy od 0 do 1 podle WCAG.
pub fn brightness([r, g, b]: Rgb) -> f64 {
    let channel = |c: u8| {
        let c = f64::from(c) / 255.0;
        if c <= 0.03928 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * channel(r) + 0.7152 * channel(g) + 0.0722 * channel(b)
}

/// Kontrast dvou jasů, od 1 do 21.
pub fn contrast(a: f64, b: f64) -> f64 {
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// Nejbližší z 256 barev. Prvních šestnáct si každý terminál určuje sám, proto se nepoužijí.
fn nearest(color: Rgb) -> u8 {
    let level = |n: u8| if n == 0 { 0 } else { n * 40 + 55 };
    let value = |i: u8| match i {
        232.. => [8 + (i - 232) * 10; 3],
        _ => [level((i - 16) / 36), level((i - 16) / 6 % 6), level((i - 16) % 6)],
    };
    let distance = |i: &u8| -> u32 { value(*i).iter().zip(color).map(|(a, b)| u32::from(a.abs_diff(b)).pow(2)).sum() };
    (16..=255).min_by_key(distance).unwrap_or(16)
}

/// Zeptá se terminálu na barvu pozadí. Musí se volat dřív, než se začnou číst klávesy.
pub fn terminal_background() -> Option<Rgb> {
    // Textová konzole Linuxu odpovědět neumí a starší verze by dotaz vypsaly na obrazovku.
    if std::env::var("TERM").is_ok_and(|term| term == "linux") {
        return None;
    }
    // Na druhý dotaz odpoví každý terminál, takže se nečeká, když prvnímu nerozumí.
    let answer = platform::ask_terminal("\x1b]11;?\x07\x1b[5n", "\x1b[0n", Duration::from_secs(2));
    parse(&answer).or_else(|| from_variable(&std::env::var("COLORFGBG").ok()?))
}

/// Najde barvu v odpovědi, třeba `\x1b]11;rgb:1e1e/1e1e/2e2e\x07`. Každá složka má jednu až čtyři šestnáctkové číslice.
fn parse(answer: &str) -> Option<Rgb> {
    let color = answer.split_once("]11;rgb")?.1;
    let color = color.strip_prefix('a').unwrap_or(color).strip_prefix(':')?;
    let mut parts = color.split(|c: char| !c.is_ascii_hexdigit()).map(|part| {
        let most = 16_u32.checked_pow(part.len() as u32).filter(|_| (1..=4).contains(&part.len()))? - 1;
        Some((u32::from_str_radix(part, 16).ok()? * 255 / most) as u8)
    });
    Some([parts.next()??, parts.next()??, parts.next()??])
}

/// Některé terminály místo odpovědi nastavují proměnnou s čísly barev textu a pozadí, třeba `0;15`.
fn from_variable(value: &str) -> Option<Rgb> {
    match value.rsplit(';').next()?.parse::<u8>().ok()? {
        7 | 15 => Some([255; 3]),
        0..=15 => Some([0; 3]),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_background() {
        assert_eq!(parse("\x1b]11;rgb:ffff/fafa/f0f0\x07\x1b[0n"), Some([255, 250, 240]));
        assert_eq!(parse("\x1b[0n\x1b]11;rgb:1e/1e/2e\x1b\\"), Some([30, 30, 46]));
        assert_eq!(parse("\x1b]11;rgba:0000/0000/0000/cccc\x07"), Some([0; 3]));
        for nonsense in ["", "\x1b[0n", "\x1b]11;rgb:\x07", "\x1b]11;rgb:ff/ff", "\x1b]11;rgb:12345/0/0\x07", "\x1b]10;rgb:1/1/1\x07"] {
            assert_eq!(parse(nonsense), None, "{nonsense:?}");
        }
        assert_eq!(["0;15", "0;default;7", "15;0", "x", ""].map(from_variable), [Some([255; 3]), Some([255; 3]), Some([0; 3]), None, None]);
        assert!(is_light(Some(BACKGROUND.light)) && !is_light(Some(BACKGROUND.dark)) && !is_light(None));
    }

    #[test]
    fn text_is_readable() {
        let contrast = |a, b| contrast(brightness(a), brightness(b));
        for shade in TEXT.iter().chain([&FOREGROUND]) {
            let both = [contrast(shade.light, BACKGROUND.light), contrast(shade.dark, BACKGROUND.dark)];
            assert!(both.iter().all(|c| *c >= 4.5), "{:?}: {both:?}", shade.from);
        }
        for background in [HIGHLIGHT.light, HIGHLIGHT.dark] {
            assert!(contrast(hex(0x11111b), background) >= 7.0);
        }
    }

    #[test]
    fn finds_nearest_color() {
        assert_eq!(nearest([0, 0, 0]), 16);
        assert_eq!(nearest([255, 255, 255]), 231);
        assert_eq!(nearest([95, 135, 175]), 67);
        assert_eq!(nearest([30, 30, 32]), 234);
        assert_eq!(nearest([238, 238, 238]), 255);
    }

    #[test]
    fn paints_screen() {
        let screen = |theme: Theme| {
            let mut buf = Buffer::empty(Rect::new(0, 0, 4, 1));
            buf[(0, 0)].fg = Color::Blue;
            buf[(1, 0)].set_fg(Color::Black).set_bg(Color::Yellow);
            // Obrázek ze znaků, jehož bod má shodou okolností barvu nadpisu.
            buf[(2, 0)].fg = rgb(0xfab387);
            theme.paint(&mut buf, &[Rect::new(2, 0, 1, 1)]);
            buf.content.iter().map(|c| (c.fg, c.bg)).collect::<Vec<_>>()
        };
        let plain = [(Color::Blue, Color::Reset), (Color::Black, Color::Yellow), (rgb(0xfab387), Color::Reset), (Color::Reset, Color::Reset)];
        assert_eq!(screen(Theme::new(Appearance::Terminal, None, true)), plain);
        assert_eq!(screen(Theme::new(Appearance::Terminal, Some([20; 3]), true)), plain);

        let light = screen(Theme::new(Appearance::Terminal, Some([250; 3]), true));
        assert_eq!(light, [(rgb(0x1d62eb), Color::Reset), (ON_HIGHLIGHT, rgb(0xe5a13f)), plain[2], plain[3]]);
        let (own, text) = (rgb(0xeff1f5), rgb(0x4c4f69));
        assert_eq!(screen(Theme::new(Appearance::Light, None, true)), [(rgb(0x1d62eb), own), light[1], (rgb(0xfab387), own), (text, own)]);
        let few = screen(Theme::new(Appearance::Dark, Some([250; 3]), false));
        assert!(few.iter().enumerate().all(|(i, (fg, bg))| i == 2 || matches!((fg, bg), (Color::Indexed(16..), Color::Indexed(16..)))), "{few:?}");
    }
}
