mod app;
mod bookmarks;
mod clipboard;
mod cookies;
mod download;
mod drawing;
mod engines;
mod feed;
mod history;
mod images;
mod js;
mod keys;
mod markdown;
mod net;
mod page;
mod pages;
mod platform;
mod player;
mod reader;
mod render;
mod search;
mod session;
mod settings;
mod storage;
mod texts;
mod theme;
mod youtube;

use std::ffi::OsStr;
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::AtomicBool;

use settings::{Setting, Settings};
use texts::t;

fn main() -> ExitCode {
    // Na případnou chybu v nastavení upozorní až rozhraní.
    let (settings, _) = Settings::load(storage::Paths::of_user().settings);
    texts::choose(settings.get(Setting::Language));
    let mut dump = false;
    let mut reader = false;
    let mut internal = None;
    let mut download_dir: Option<PathBuf> = None;
    let mut width = 80;
    let mut words = Vec::new();
    // Jméno souboru na Linuxu nemusí být platné UTF-8.
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        let text = arg.to_string_lossy();
        match &*text {
            "-h" | "--help" => return print(t().cli.usage),
            "-V" | "--version" => return print(concat!("pavouk ", env!("CARGO_PKG_VERSION"))),
            "--dump" => dump = true,
            "--reader" => reader = true,
            "--style" | "--readme" | "--license" if internal.is_some() => {
                return fail(t().cli.one_page_only);
            }
            "--style" | "--readme" | "--license" => internal = Some(text.replace("--", "about:")),
            "--width" => match args.next().and_then(|w| w.to_str()?.parse().ok()) {
                Some(w) => width = w,
                None => return fail(t().cli.width_needs_number),
            },
            "--download-dir" => match args.next().filter(|dir| !dir.is_empty()).map(std::path::absolute) {
                Some(Ok(dir)) if !dir.exists() || dir.is_dir() => download_dir = Some(dir),
                Some(Ok(dir)) => return fail(&(t().downloads.not_folder)(&dir.display())),
                Some(Err(e)) => return fail(&e.to_string()),
                None => return fail(t().cli.download_dir_missing),
            },
            a if a.starts_with("--") => return fail(&format!("{}\n\n{}", (t().cli.unknown_option)(&a), t().cli.usage)),
            _ => words.push(arg.clone()),
        }
    }
    if internal.is_some() && !words.is_empty() {
        return fail(t().cli.page_without_address);
    }
    let url = match &internal {
        Some(page) => net::parse_input(page, &settings.engines()),
        None => net::parse_argument(words.join(OsStr::new(" ")), &settings.engines()),
    };
    if dump {
        let Some(url) = url else { return fail(t().cli.missing_address) };
        return match dump_page(url, width, reader) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => fail(&e),
        };
    }
    match app::run(url, reader, download_dir) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => fail(&e.to_string()),
    }
}

// Zavřená roura (třeba `| head`) není chyba. Makra `println` a `eprintln` by kvůli ní skončila panikou.
fn print(message: &str) -> ExitCode {
    let _ = writeln!(std::io::stdout(), "{message}");
    ExitCode::SUCCESS
}

fn fail(message: &str) -> ExitCode {
    let _ = writeln!(std::io::stderr(), "{message}");
    ExitCode::FAILURE
}

fn dump_page(url: url::Url, width: usize, reader: bool) -> Result<(), String> {
    let req = net::Request::get(url);
    let internal = if req.url.scheme() == "about" { pages::static_page(req.url.path()) } else { None };
    let res = match internal {
        Some(html) => net::Response { url: req.url.clone(), status: 200, html, pdf: None },
        None => net::fetch(&net::agent(), &req, false, &AtomicBool::new(false))?,
    };
    let page = page::Page::new(req, res);
    let article = if reader { reader::extract(&page) } else { None };
    if reader && article.is_none() {
        eprintln!("{}", t().cli.no_article);
    }
    let mut out = std::io::stdout().lock();
    // Bez rámečků, aby se výpis dal dál zpracovat a kód z něj kopírovat.
    for line in &render::render(&page, width, None, false, article.as_ref()).lines {
        // Zavřená roura (třeba `| head`) není chyba.
        if writeln!(out, "{}", render::line_text(line).trim_end()).is_err() {
            break;
        }
    }
    Ok(())
}
