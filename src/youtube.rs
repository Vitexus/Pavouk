//! Videa z YouTube: rozpoznání adresy a stránka, která nahradí tu skládanou JavaScriptem.

use scraper::Html;
use url::Url;

use crate::page::{attr, tag};
use crate::pages::escape;
use crate::texts::t;

/// Adresa videa v jednotném tvaru. Z původní zůstane jen ověřené číslo videa a čas, od kterého se má přehrát,
/// takže se dá bezpečně předat jinému programu.
pub fn video(url: &Url) -> Option<Url> {
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    let query = |name: &str| url.query_pairs().find(|(k, _)| k == name).map(|(_, v)| v.into_owned());
    let mut path = url.path_segments()?;
    let id = match url.host_str()?.trim_start_matches("www.") {
        "youtu.be" => path.next()?.to_string(),
        "youtube.com" | "m.youtube.com" | "music.youtube.com" | "youtube-nocookie.com" => match path.next()? {
            "watch" => query("v")?,
            "shorts" | "live" | "embed" | "v" => path.next()?.to_string(),
            _ => return None,
        },
        _ => return None,
    };
    let valid = id.len() == 11 && id.chars().all(|c| c.is_ascii_alphanumeric() || "-_".contains(c));
    // Vložený seznam videí a vysílání kanálu mají na místě čísla stejně dlouhé slovo.
    if !valid || matches!(id.as_str(), "videoseries" | "live_stream") {
        return None;
    }
    let mut video = Url::parse(&format!("https://www.youtube.com/watch?v={id}")).ok()?;
    let start = query("t").or_else(|| query("start"));
    if let Some(start) = start.filter(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric())) {
        video.query_pairs_mut().append_pair("t", &start);
    }
    Some(video)
}

/// Stránka s videem podle údajů v hlavičce té původní, její tělo je bez JavaScriptu prázdné.
pub fn page(original: &Html, video: &Url) -> String {
    let find = |name: &str, key: &str, value: &str, content: &str| {
        let mut nodes = original.tree.root().descendants();
        let node = nodes.find(|n| tag(*n) == name && attr(*n, key) == Some(value))?;
        attr(node, content).map(str::trim).filter(|s| !s.is_empty()).map(escape)
    };
    // Smazané nebo soukromé video název nemá.
    let title = find("meta", "property", "og:title", "content").unwrap_or_else(|| t().pages.youtube_video.into());
    let mut html = format!(
        "<title>{title} - YouTube</title><h1>{title}</h1><iframe src=\"{}\" title=\"{title}\"></iframe>",
        escape(video.as_str())
    );
    if let Some(author) = find("link", "itemprop", "name", "content") {
        // Stejně označené jsou i odkazy na video a náhled.
        let mut links = original.tree.root().descendants().filter(|n| attr(*n, "itemprop") == Some("url"));
        let channel = links.find_map(|n| attr(n, "href").filter(|h| h.contains("youtube.com/@") || h.contains("youtube.com/channel/")));
        let label = t().pages.youtube_author;
        html += &match channel {
            Some(link) => format!("<p>{label}: <a href=\"{}\">{author}</a></p>", escape(link)),
            None => format!("<p>{label}: {author}</p>"),
        };
    }
    if let Some(image) = find("meta", "property", "og:image", "content") {
        html += &format!("<p><img src=\"{image}\" alt=\"\"></p>");
    }
    if let Some(description) = find("meta", "property", "og:description", "content") {
        html += &format!("<p>{description}</p>");
    }
    html
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::{Request, Response};
    use crate::page::Page;
    use crate::render::Item;

    fn check(url: &str) -> Option<String> {
        video(&Url::parse(url).unwrap()).map(Into::into)
    }

    #[test]
    fn recognizes_videos() {
        let plain = Some("https://www.youtube.com/watch?v=jNQXAC9-_Rw".to_string());
        for url in [
            "https://www.youtube.com/watch?v=jNQXAC9-_Rw",
            "http://youtube.com/watch?app=desktop&v=jNQXAC9-_Rw&list=PL1#x",
            "https://m.youtube.com/watch?v=jNQXAC9-_Rw",
            "https://youtu.be/jNQXAC9-_Rw?si=abc",
            "https://www.youtube.com/shorts/jNQXAC9-_Rw",
            "https://www.youtube.com/live/jNQXAC9-_Rw",
            "https://www.youtube-nocookie.com/embed/jNQXAC9-_Rw?rel=0",
        ] {
            assert_eq!(check(url), plain, "{url}");
        }
        let timed = Some("https://www.youtube.com/watch?v=jNQXAC9-_Rw&t=1m5s".to_string());
        assert_eq!(check("https://youtu.be/jNQXAC9-_Rw?t=1m5s"), timed);
        assert_eq!(check("https://www.youtube.com/embed/jNQXAC9-_Rw?start=1m5s"), timed);
        assert_eq!(check("https://youtu.be/jNQXAC9-_Rw?t=--x"), plain);
    }

    #[test]
    fn ignores_other_addresses() {
        for url in [
            "https://www.youtube.com/",
            "https://www.youtube.com/results?search_query=pavouk",
            "https://www.youtube.com/watch?v=--script=x",
            "https://www.youtube.com/watch?v=a/../../../b",
            "https://www.youtube.com/embed/videoseries?list=PL1",
            "https://www.youtube.com/embed/live_stream?channel=UC1",
            "https://youtube.com.example.com/watch?v=jNQXAC9-_Rw",
            "https://example.com/embed/jNQXAC9-_Rw",
            "file:///watch?v=jNQXAC9-_Rw",
        ] {
            assert_eq!(check(url), None, "{url}");
        }
    }

    #[test]
    fn builds_page_from_metadata() {
        let load = |html: &str, status, js| {
            let url = Url::parse("https://www.youtube.com/watch?v=jNQXAC9-_Rw").unwrap();
            let request = Request { js, ..Request::get(url.clone()) };
            let page = Page::new(request, Response { url, status, html: html.into(), pdf: None });
            let layout = crate::render::render(&page, 60, None, false, None);
            let lines: Vec<_> = layout.lines.iter().map(|l| crate::render::line_text(l).trim_end().to_string()).collect();
            (page.title, lines.join("\n"), layout.items)
        };
        let html = "<title>x</title><meta property=og:title content='A &lt;b&gt; &quot;C&quot;'>
            <meta property=og:description content='Popis videa'><body><p>původní</p>
            <link itemprop=url href='https://www.youtube.com/watch?v=jNQXAC9-_Rw'>
            <link itemprop=url href='http://www.youtube.com/@autor'><link itemprop=name content=Autorka>";
        let (title, text, items) = load(html, 200, false);
        assert_eq!(title, "A <b> \"C\" - YouTube");
        for expected in ["[▶ video: A <b> \"C\"]", "Autor: Autorka", "Popis videa"] {
            assert!(text.contains(expected), "{expected}: {text}");
        }
        assert!(!text.contains("původní"));
        assert_eq!(items[1..], [Item::Link("http://www.youtube.com/@autor".into())]);
        assert!(load("", 200, false).1.contains("[▶ video: Video na YouTube]"));
        crate::texts::choose(2);
        assert!(load(html, 200, false).1.contains("Author: Autorka"));
        crate::texts::choose(1);
        // Stránka po proběhnutí skriptů už obsah má a chybové hlášení se nemá schovat.
        assert!(load(html, 200, true).1.contains("původní"));
        assert!(load(html, 404, false).1.contains("původní"));
    }
}
