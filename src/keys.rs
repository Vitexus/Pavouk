//! Klávesové zkratky na stránce: co která klávesa dělá. Z téže tabulky vzniká i nápověda.

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// Co se dá na stránce udělat klávesou.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Help,
    Quit,
    // Pohyb po stránce.
    LineDown,
    LineUp,
    HalfDown,
    HalfUp,
    PageDown,
    PageUp,
    Top,
    Bottom,
    MainContent,
    Outline,
    Search,
    FindNext,
    FindPrevious,
    // Adresy, odkazy a formuláře.
    Address,
    /// Adresa po dvojtečce, která rozumí i `q`.
    Command,
    EditAddress,
    NextItem,
    PreviousItem,
    Activate,
    EditField,
    Hints,
    SubmitForm,
    Back,
    Forward,
    Home,
    Reload,
    JavaScript,
    Feed,
    CopyAddress,
    OpenExternal,
    Download,
    CancelDownload,
    Cancel,
    // Panely.
    NewTab,
    HintsNewTab,
    OpenInBackground,
    PreviousTab,
    NextTab,
    /// Panel podle pořadí od nuly.
    SwitchTab(usize),
    CloseTab,
    ReopenTab,
    // Ostatní.
    ToggleBookmark,
    Bookmarks,
    History,
    Images,
    Wide,
    Reader,
    Theme,
    Settings,
    ClearCookies,
}

/// Klávesy pojmenované jako ve funkci `name`. Dvě písmena za sebou jsou zkratka, která se tiskne postupně.
pub const BINDINGS: &[(&str, Action)] = &[
    ("?", Action::Help),
    ("F1", Action::Help),
    ("q", Action::Quit),
    ("j", Action::LineDown),
    ("↓", Action::LineDown),
    ("k", Action::LineUp),
    ("↑", Action::LineUp),
    ("d", Action::HalfDown),
    ("Ctrl+D", Action::HalfDown),
    ("u", Action::HalfUp),
    ("Ctrl+U", Action::HalfUp),
    (SPACE, Action::PageDown),
    ("PgDn", Action::PageDown),
    ("Ctrl+F", Action::PageDown),
    ("PgUp", Action::PageUp),
    ("Ctrl+B", Action::PageUp),
    ("gg", Action::Top),
    ("Home", Action::Top),
    ("G", Action::Bottom),
    ("End", Action::Bottom),
    ("m", Action::MainContent),
    ("go", Action::Outline),
    ("/", Action::Search),
    ("n", Action::FindNext),
    ("N", Action::FindPrevious),
    ("o", Action::Address),
    ("Ctrl+L", Action::Address),
    (":", Action::Command),
    ("e", Action::EditAddress),
    ("Tab", Action::NextItem),
    ("Shift+Tab", Action::PreviousItem),
    ("Enter", Action::Activate),
    ("i", Action::EditField),
    ("f", Action::Hints),
    ("s", Action::SubmitForm),
    ("H", Action::Back),
    ("h", Action::Back),
    ("←", Action::Back),
    ("Backspace", Action::Back),
    ("L", Action::Forward),
    ("l", Action::Forward),
    ("→", Action::Forward),
    ("gh", Action::Home),
    ("r", Action::Reload),
    ("J", Action::JavaScript),
    ("gf", Action::Feed),
    ("yy", Action::CopyAddress),
    ("gx", Action::OpenExternal),
    ("gd", Action::Download),
    ("gc", Action::CancelDownload),
    ("Esc", Action::Cancel),
    ("O", Action::NewTab),
    ("t", Action::NewTab),
    ("Ctrl+T", Action::NewTab),
    ("F", Action::HintsNewTab),
    ("T", Action::OpenInBackground),
    ("gT", Action::PreviousTab),
    (",", Action::PreviousTab),
    ("Ctrl+PgUp", Action::PreviousTab),
    ("gt", Action::NextTab),
    (".", Action::NextTab),
    ("Ctrl+PgDn", Action::NextTab),
    ("Alt+1", Action::SwitchTab(0)),
    ("Alt+2", Action::SwitchTab(1)),
    ("Alt+3", Action::SwitchTab(2)),
    ("Alt+4", Action::SwitchTab(3)),
    ("Alt+5", Action::SwitchTab(4)),
    ("Alt+6", Action::SwitchTab(5)),
    ("Alt+7", Action::SwitchTab(6)),
    ("Alt+8", Action::SwitchTab(7)),
    ("Alt+9", Action::SwitchTab(8)),
    ("x", Action::CloseTab),
    ("Ctrl+W", Action::CloseTab),
    ("X", Action::ReopenTab),
    ("b", Action::ToggleBookmark),
    ("B", Action::Bookmarks),
    ("gi", Action::History),
    ("zi", Action::Images),
    ("zw", Action::Wide),
    ("zr", Action::Reader),
    ("zt", Action::Theme),
    ("S", Action::Settings),
    ("C", Action::ClearCookies),
];

/// Jediný název klávesy, který se uživateli ukazuje jinak.
const SPACE: &str = "Space";

/// Název stisknuté klávesy v `BINDINGS`. `None` mají klávesy, které na stránce nic neznamenají.
pub fn name(key: KeyEvent) -> Option<String> {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let alt = key.modifiers.contains(KeyModifiers::ALT);
    let plain = match key.code {
        // Číslo panelu platí i s AltGr, který terminál hlásí jako Ctrl+Alt.
        KeyCode::Char(c) if alt && (!ctrl || c.is_ascii_digit()) => return Some(format!("Alt+{c}")),
        KeyCode::Char(c) if ctrl => return c.is_ascii_lowercase().then(|| format!("Ctrl+{}", c.to_ascii_uppercase())),
        KeyCode::PageDown if ctrl => "Ctrl+PgDn",
        KeyCode::PageUp if ctrl => "Ctrl+PgUp",
        KeyCode::Char(' ') => SPACE,
        KeyCode::Char(c) => return Some(c.into()),
        KeyCode::F(n) => return Some(format!("F{n}")),
        KeyCode::Down => "↓",
        KeyCode::Up => "↑",
        KeyCode::Left => "←",
        KeyCode::Right => "→",
        KeyCode::PageDown => "PgDn",
        KeyCode::PageUp => "PgUp",
        KeyCode::Home => "Home",
        KeyCode::End => "End",
        KeyCode::Tab => "Tab",
        KeyCode::BackTab => "Shift+Tab",
        KeyCode::Enter => "Enter",
        KeyCode::Backspace => "Backspace",
        KeyCode::Esc => "Esc",
        _ => return None,
    };
    Some(plain.into())
}

pub fn action(name: &str) -> Option<Action> {
    BINDINGS.iter().find(|(key, _)| *key == name).map(|(_, action)| *action)
}

/// Začíná tímto písmenem zkratka ze dvou písmen?
pub fn is_prefix(first: char) -> bool {
    BINDINGS.iter().any(|(key, _)| is_sequence(key) && key.starts_with(first))
}

fn is_sequence(key: &str) -> bool {
    key.len() == 2 && key.chars().all(|c| c.is_ascii_alphabetic())
}

/// Klávesy pro dané akce do nápovědy, třeba „j ↓ / k ↑“. Čárka je také klávesa, proto se neoddělují jí. `space` je název mezerníku.
pub fn describe(actions: &[Action], space: &str) -> String {
    let keys = |action: &Action| {
        let keys = BINDINGS.iter().filter(|(_, a)| a == action).map(|(key, _)| if *key == SPACE { space } else { key });
        keys.collect::<Vec<_>>().join(" ")
    };
    actions.iter().map(keys).collect::<Vec<_>>().join(" / ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bindings_are_reachable() {
        for (i, (key, _)) in BINDINGS.iter().enumerate() {
            assert!(BINDINGS[..i].iter().all(|(k, _)| k != key), "{key} je v tabulce dvakrát");
            // Klávesa, kterou začíná zkratka, by samostatně nikdy nic neudělala.
            let single = key.chars().next().filter(|_| key.chars().count() == 1);
            assert!(!single.is_some_and(is_prefix), "{key}");
        }
    }

    #[test]
    fn names_keys() {
        let check = |code, modifiers| name(KeyEvent::new(code, modifiers)).and_then(|n| action(&n));
        let (none, ctrl, alt) = (KeyModifiers::NONE, KeyModifiers::CONTROL, KeyModifiers::ALT);
        assert_eq!(check(KeyCode::Char('d'), ctrl), Some(Action::HalfDown));
        assert_eq!(check(KeyCode::Char('D'), KeyModifiers::SHIFT), None);
        assert_eq!(check(KeyCode::Char('j'), ctrl), None);
        assert_eq!(check(KeyCode::Char('j'), alt), None);
        assert_eq!(check(KeyCode::Char('2'), alt), Some(Action::SwitchTab(1)));
        assert_eq!(check(KeyCode::Char('2'), ctrl | alt), Some(Action::SwitchTab(1)));
        assert_eq!(check(KeyCode::PageDown, none), Some(Action::PageDown));
        assert_eq!(check(KeyCode::PageDown, ctrl), Some(Action::NextTab));
        assert_eq!(check(KeyCode::Down, ctrl), Some(Action::LineDown));
        assert_eq!(check(KeyCode::Char(' '), none), Some(Action::PageDown));
        assert_eq!(check(KeyCode::Insert, none), None);
        assert!(is_prefix('g') && is_prefix('z') && is_prefix('y') && !is_prefix('F'));
    }

    #[test]
    fn describes_actions() {
        assert_eq!(describe(&[Action::LineDown, Action::LineUp], ""), "j ↓ / k ↑");
        assert_eq!(describe(&[Action::PageDown], "mezerník"), "mezerník PgDn Ctrl+F");
    }
}
