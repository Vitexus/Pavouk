//! Stránky, které skládá sám Pavouk: domovská, nápověda, README, licence, chyby a upozornění.

use url::Url;

use crate::bookmarks::Bookmarks;
use crate::history::History;
use crate::keys::{self, Action};
use crate::markdown;
use crate::net::{Request, Response};
use crate::page::Page;
use crate::texts::t;

fn help() -> String {
    let texts = &t().help;
    let row = |(actions, extra, text): &(&[Action], &str, &str)| {
        let keys = keys::describe(actions, texts.space);
        let keys = [keys.as_str(), extra].into_iter().filter(|k| !k.is_empty()).collect::<Vec<_>>().join(", ");
        format!("<tr><td>{}<td>{text}\n", escape(&keys))
    };
    format!(
        "<title>{title}</title><h1>{title}</h1>
        <table><tr><th>{}<th>{}
        {}</table><p>{}</p><p>{}</p>",
        texts.key,
        texts.action,
        texts.rows.iter().map(row).collect::<String>(),
        texts.more_pages,
        texts.selecting_text,
        title = texts.title,
    )
}

/// Vnitřní stránky, které nezávisí na stavu programu, takže je umí vypsat i `--dump`.
pub fn static_page(name: &str) -> Option<String> {
    Some(match name {
        "help" => help(),
        "style" => t().pages.style.to_string(),
        "readme" => readme(),
        "license" => license(),
        "blank" => format!("<title>{}</title>", t().pages.new_tab),
        _ => return None,
    })
}

/// Licence Pavouka i všech knihoven v něm. Program se šíří bez dalších souborů, takže tu musí být všechno.
fn license() -> String {
    let texts = &t().license;
    // Seznam sestavuje `build.rs`, který jazyk uživatele nezná.
    let libraries = include_str!(concat!(env!("OUT_DIR"), "/licenses.html")).replace("STANDARD_LIBRARY", texts.rust_library);
    format!(
        "<title>{title}</title><h1>{title}</h1>
        <p>Pavouk {version} – {about}<br>Copyright (C) 2026 Michal Šára</p>
        <p>{terms}</p>
        <p>{} <a href='#gpl'>{gpl}</a>, <a href='#knihovny'>{}</a>.</p>
        <h2 id=gpl>{gpl}</h2><pre>\n{}</pre>
        <h2 id=knihovny>{}</h2>
        <p>{}</p><table><tr><th>{}<th>{}<th>{}\n{libraries}",
        texts.go_to,
        texts.libraries_link,
        escape(include_str!("../LICENSE")),
        texts.libraries,
        texts.libraries_about,
        texts.library,
        texts.version,
        texts.license,
        title = texts.title,
        version = env!("CARGO_PKG_VERSION"),
        about = texts.about,
        terms = (texts.terms)(&env!("CARGO_PKG_REPOSITORY")),
        gpl = texts.gpl,
    )
}

/// README zabalené v programu. Soubory z repozitáře nahradí jejich zabalené podoby.
fn readme() -> String {
    let text = t().pages.readme;
    // Tlačítko před logem by se stahovalo z cizího serveru. Stejný odkaz je i na konci.
    let text = text.find("<p ").map_or(text, |logo| &text[logo..]);
    // Snímky obrazovky v programu nejsou a kdo čte README tady, vidí Pavouka na vlastní oči.
    let (before, rest) = text.split_once(t().pages.readme_gallery).unwrap_or((text, ""));
    let after = rest.find("\n## ").map_or("", |at| &rest[at + 1..]);
    let text = format!("{before}{after}")
        .replace("assets/logo-8bit-napis.png", "about:napis")
        .replace("](LICENSE)", "](about:license)")
        .replace("](README", concat!("](", env!("CARGO_PKG_REPOSITORY"), "/blob/main/README"));
    format!("<title>README</title>{}", markdown::convert(&text).0)
}

pub fn internal_page(url: Url, bookmarks: &Bookmarks, history: &History) -> Option<Page> {
    let texts = &t().pages;
    let html = match url.path() {
        "home" => format!(
            "<title>Pavouk</title><img src='about:logo' width=180 alt=''><h1>Pavouk <x-right>v{}</x-right></h1>
            <form action='about:search'><input name=q size=40 placeholder='{}'>
            <input type=submit value='{}'></form>
            <p>{}</p>
            <fieldset><legend>{}</legend>{}</fieldset>",
            env!("CARGO_PKG_VERSION"),
            texts.search_web,
            texts.search,
            texts.home_keys,
            texts.bookmarks,
            bookmarks.html()
        ),
        "bookmarks" => format!("<title>{title}</title><fieldset><legend>{title}</legend>{}</fieldset>", bookmarks.html(), title = texts.bookmarks),
        "history" => history.html(url.query()),
        name => static_page(name)?,
    };
    Some(Page::new(Request::get(url.clone()), Response { url, status: 200, html, pdf: None }))
}

pub fn error_page(request: Request, error: &str) -> Page {
    let texts = &t().pages;
    let html = format!(
        "<title>{}</title><h1>{}</h1><p>{}</p><p>{}</p>
        <p>{}</p>",
        texts.error,
        texts.not_loaded,
        escape(request.url.as_str()),
        escape(error),
        texts.try_again
    );
    let url = request.url.clone();
    Page::new(request, Response { url, status: 0, html, pdf: None })
}

pub fn about(name: &str) -> Request {
    Request::get(Url::parse(&format!("about:{name}")).expect("platná vnitřní adresa"))
}

/// Jméno souboru z konce adresy, prázdné u složky.
pub fn file_name(url: &Url) -> String {
    let name = url.path_segments().and_then(|mut s| s.next_back()).unwrap_or("");
    percent_encoding::percent_decode_str(name).decode_utf8_lossy().into_owned()
}

/// Samotný obrázek se zobrazí jako stránka, která ho obsahuje.
pub fn image_page(url: &Url) -> String {
    let name = file_name(url);
    let name = escape(if name.is_empty() { t().pages.image } else { &name });
    // Jako odkaz jde obrázek vybrat a stáhnout.
    let url = escape(url.as_str());
    format!("<title>{name}</title><a href=\"{url}\"><img src=\"{url}\" alt=\"{name}\"></a>")
}

pub fn binary_notice(url: &Url, mime: &str) -> String {
    let texts = &t().pages;
    let download = if matches!(url.scheme(), "http" | "https") { texts.download } else { "" };
    format!(
        "<title>{title}</title><h1>{title}</h1><p>{}</p><p>{} {download}</p><p><a href=\"{url}\">{url}</a></p>",
        (texts.unknown_type)(&escape(mime)),
        texts.open_elsewhere,
        title = texts.not_text,
        url = escape(url.as_str()),
    )
}

pub fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::Keep;
    use crate::player;
    use crate::render::{Item, line_text, render};
    use crate::settings::Setting;
    use crate::texts;

    /// Provede test ve všech jazycích.
    fn in_all_languages(test: impl Fn()) {
        for choice in 1..Setting::Language.count() {
            texts::choose(choice);
            test();
        }
    }

    #[test]
    fn help_and_readme_cover_all_keys() {
        in_all_languages(|| {
            let readme = t().pages.readme;
            let key_tables = readme.split("\n### ").find(|part| part.contains("| `gg` / `G`,")).unwrap();
            for (key, action) in keys::BINDINGS {
                if matches!(action, Action::SwitchTab(_)) {
                    continue;
                }
                assert!(t().help.rows.iter().any(|row| row.0.contains(action)), "v nápovědě chybí {action:?}");
                assert!(key_tables.contains(&format!("`{key}`")) || *key == "Space", "v README chybí {key}");
            }
            assert!(help().contains(&format!("<td>{} PgDn Ctrl+F / PgUp Ctrl+B<td>", t().help.space)));
        });
    }

    #[test]
    fn license_covers_libraries() {
        in_all_languages(|| {
            let html = license();
            assert!(html.contains(t().license.rust_library) && !html.contains("STANDARD_LIBRARY"));
            assert!(html.contains("https://github.com/") && html.contains("END OF TERMS AND CONDITIONS"));
            // Přímé závislosti z Cargo.toml.
            let manifest = include_str!("../Cargo.toml");
            let section = manifest.split("[dependencies]").nth(1).unwrap().split("\n[").next().unwrap();
            for name in section.lines().filter(|l| !l.starts_with('#')).filter_map(|l| l.split_once(" = ")).map(|l| l.0) {
                assert!(html.contains(&format!(">{name}</a>")), "chybí {name}");
            }
            assert!(html.contains("Mozilla Public License Version 2.0") && html.contains("The Rust Project Contributors"));
        });
    }

    #[test]
    fn home_shows_version_on_the_right() {
        in_all_languages(|| {
            let page = internal_page(about("home").url, &Bookmarks::load(None).0, &History::load(None, Keep::Off).0).unwrap();
            let version = concat!("v", env!("CARGO_PKG_VERSION"));
            let layout = render(&page, 60, None, true, None);
            let line = layout.lines.iter().find(|l| line_text(l).starts_with("Pavouk")).unwrap();
            assert_eq!(line_text(line), format!("Pavouk{version:>54}"));
            assert!(line.last().unwrap().style.add_modifier.contains(ratatui::style::Modifier::ITALIC));

            // V úzkém okně se verze přesune pod nadpis.
            let layout = render(&page, 10, None, true, None);
            let lines: Vec<_> = layout.lines.iter().map(|l| line_text(l).trim().to_string()).collect();
            assert!(lines.windows(2).any(|w| w == ["Pavouk", version]), "{lines:?}");
        });
    }

    #[test]
    fn readme_is_self_contained() {
        in_all_languages(|| {
            let page = internal_page(about("readme").url, &Bookmarks::load(None).0, &History::load(None, Keep::Off).0).unwrap();
            let layout = render(&page, 100, None, true, None);
            let text: Vec<_> = layout.lines.iter().map(line_text).collect();
            assert!(text.iter().any(|l| l.starts_with("├─") && l.contains('┼')), "tabulky se nepřevedly");
            // Odkaz na soubor v repozitáři by v programu nikam nevedl, `readme` ho musí nahradit.
            for item in &layout.items {
                let Item::Link(href) = item else { panic!("nečekaný prvek {item:?}") };
                let known = href.strip_prefix("about:").is_some_and(|name| static_page(name).is_some());
                let place = href.strip_prefix('#').map(|id| percent_encoding::percent_decode_str(id).decode_utf8_lossy());
                let here = place.is_some_and(|id| layout.anchors.contains_key(&*id));
                assert!(href.starts_with("https://") || known || here, "{href}");
            }
            let html = readme();
            assert!(html.contains("about:napis") && !html.contains("assets/"));
            assert!(!html.contains("src=\"http"), "vnitřní stránka nemá nic stahovat");
            assert!(!html.contains("assets/screen") && html.matches("<h2 ").count() >= 7);
        });
    }

    #[test]
    fn style_page_offers_existing_samples() {
        in_all_languages(|| {
            // Ukázková stránka odkazuje jen na ukázky, které opravdu existují.
            let page = internal_page(about("style").url, &Bookmarks::load(None).0, &History::load(None, Keep::Off).0).unwrap();
            let items = render(&page, 80, None, true, None).items;
            let samples: Vec<_> = items.iter().filter_map(|i| if let Item::Media { src, .. } = i { Some(src) } else { None }).collect();
            let (internal, web): (Vec<_>, Vec<_>) = samples.into_iter().partition(|s| s.starts_with("about:"));
            assert_eq!(internal.len(), 3);
            assert!(internal.iter().all(|s| player::sample(s.strip_prefix("about:").unwrap()).is_some()));
            assert_eq!(web, ["https://www.youtube.com/watch?v=Vq2Ndje2YJo"]);
        });
    }
}
