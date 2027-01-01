//! Stahování stránek a převod bajtů na text.

use std::ffi::OsStr;
use std::io::{self, Read};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use encoding_rs::{Encoding, UTF_8, WINDOWS_1250, WINDOWS_1252};
use ureq::ResponseExt;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
use url::Url;

use crate::engines::Engines;
use crate::feed;
use crate::markdown;
use crate::pages::{binary_notice, escape, image_page};
use crate::texts::t;

const MAX_BODY: u64 = 10 * 1024 * 1024;
const MAX_PDF: u64 = 200 * 1024 * 1024;
const MAX_REDIRECTS: usize = 10;
const TIMEOUT: Option<Duration> = Some(Duration::from_secs(30));
/// Velké dokumenty se smí stahovat déle, dokud data přicházejí.
const PDF_TIMEOUT: Option<Duration> = Some(Duration::from_secs(600));
#[cfg(target_os = "macos")]
const USER_AGENT: &str = concat!("Mozilla/5.0 (Macintosh; Intel Mac OS X 10.15) pavouk/", env!("CARGO_PKG_VERSION"));
#[cfg(windows)]
const USER_AGENT: &str = concat!("Mozilla/5.0 (Windows NT 10.0; Win64; x64) pavouk/", env!("CARGO_PKG_VERSION"));
#[cfg(not(any(target_os = "macos", windows)))]
const USER_AGENT: &str = concat!("Mozilla/5.0 (X11; Linux x86_64) pavouk/", env!("CARGO_PKG_VERSION"));

#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub url: Url,
    /// `Some` znamená POST s těmito poli.
    pub post: Option<Vec<(String, String)>>,
    /// Načíst přes Firefox, aby proběhl JavaScript.
    pub js: bool,
}

impl Request {
    pub fn get(url: Url) -> Self {
        Self { url, post: None, js: false }
    }
}

pub struct Response {
    pub url: Url,
    pub status: u16,
    pub html: String,
    /// Místo stránky přišel dokument PDF, `html` je jen upozornění. Prázdný obsah znamená, že se nestáhl.
    pub pdf: Option<Vec<u8>>,
}

pub fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .tls_config(
            TlsConfig::builder()
                .provider(TlsProvider::NativeTls)
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
        .timeout_global(TIMEOUT)
        .http_status_as_error(false)
        .user_agent(USER_AGENT)
        .build()
        .into()
}

/// S `documents` stáhne i obsah PDF, jinak jen oznámí, že jde o dokument. Nastavením `cancel` se stahování přeruší.
pub fn fetch(agent: &ureq::Agent, req: &Request, documents: bool, cancel: &AtomicBool) -> Result<Response, String> {
    match req.url.scheme() {
        "http" | "https" => fetch_http(agent, req, documents, cancel),
        "file" => fetch_file(&req.url),
        other => Err((t().net.unknown_scheme)(&other)),
    }
}

fn fetch_http(agent: &ureq::Agent, req: &Request, documents: bool, cancel: &AtomicBool) -> Result<Response, String> {
    let limit = if documents { PDF_TIMEOUT } else { TIMEOUT };
    let (mut res, url) = follow(agent, req, limit, cancel)?;
    let status = res.status().as_u16();
    let content_type = res
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let mime = mime_of(&content_type);
    if is_image(&mime) {
        return Ok(Response { html: image_page(&url), url, status, pdf: None });
    }
    if !is_textual(&mime) {
        let pdf = is_pdf(&mime, &url).then(|| {
            let wanted = documents && status < 400;
            // Když se stažení nepovede, zbývá otevřít adresu ve výchozí aplikaci.
            let body = wanted.then(|| read_body(res.body_mut(), MAX_PDF, cancel).ok());
            body.flatten().unwrap_or_default()
        });
        return Ok(Response { html: binary_notice(&url, &mime), url, status, pdf });
    }
    let body = read_body(res.body_mut(), MAX_BODY, cancel).map_err(|e| (t().net.download_failed)(&e))?;
    Ok(Response { html: to_html(&body, &content_type, &url), url, status, pdf: None })
}

pub type HttpResponse = ureq::http::Response<ureq::Body>;

/// Odešle požadavek a dojde až na konec přesměrování. Vrací i konečnou adresu s kotvou.
fn follow(agent: &ureq::Agent, req: &Request, limit: Option<Duration>, cancel: &AtomicBool) -> Result<(HttpResponse, Url), String> {
    let (mut target, mut post) = (req.url.clone(), req.post.as_deref());
    let mut redirects = 0;
    let res = loop {
        let fragment = target.fragment().map(str::to_string);
        target.set_fragment(None);
        let res = send(agent, &target, post, limit).map_err(|e| (t().net.not_loaded)(&e))?;
        target.set_fragment(fragment.as_deref());
        // Přesměrování po GET vyřídil už ureq. Odeslaný formulář ale zopakovat neumí, a to kódy 307 a 308 vyžadují.
        let Some(next) = post.and_then(|_| redirect(&res, &target)) else { break res };
        let next = next?;
        redirects += 1;
        if redirects > MAX_REDIRECTS {
            return Err(t().net.too_many_redirects.into());
        }
        if cancel.load(Ordering::Relaxed) {
            return Err(t().messages.loading_cancelled.into());
        }
        if !matches!(res.status().as_u16(), 307 | 308) {
            post = None;
        }
        target = next;
    };
    let mut url = Url::parse(&res.get_uri().to_string()).unwrap_or_else(|_| target.clone());
    if url.fragment().is_none() {
        url.set_fragment(target.fragment());
    }
    Ok((res, url))
}

/// Odešle jeden požadavek, s `post` jako formulář.
fn send(agent: &ureq::Agent, url: &Url, post: Option<&[(String, String)]>, limit: Option<Duration>) -> Result<HttpResponse, ureq::Error> {
    match post {
        None => prepare(agent.get(url.as_str()), limit).call(),
        Some(fields) => prepare(agent.post(url.as_str()), limit)
            .config()
            .max_redirects(0)
            .max_redirects_will_error(false)
            .build()
            .send_form(fields.iter().map(|(k, v)| (k.as_str(), v.as_str()))),
    }
}

/// Časové limity a hlavičky společné všem stránkám.
fn prepare<Body>(request: ureq::RequestBuilder<Body>, limit: Option<Duration>) -> ureq::RequestBuilder<Body> {
    limited(request, limit).header("Accept", "text/html,application/xhtml+xml,text/plain;q=0.9,*/*;q=0.5")
}

/// Vyžádá si soubor ke stažení. Trvat smí libovolně dlouho, dokud data přicházejí.
pub fn request_file(agent: &ureq::Agent, url: &Url) -> Result<HttpResponse, ureq::Error> {
    let mut url = url.clone();
    url.set_fragment(None);
    // Bez komprese je předem známá velikost.
    limited(agent.get(url.as_str()), None).header("Accept", "*/*").header("Accept-Encoding", "identity").call()
}

fn limited<Body>(request: ureq::RequestBuilder<Body>, limit: Option<Duration>) -> ureq::RequestBuilder<Body> {
    request
        .config()
        .timeout_global(limit)
        .timeout_connect(TIMEOUT)
        .timeout_recv_response(TIMEOUT)
        .timeout_per_read(TIMEOUT)
        .build()
        .header("Accept-Language", t().accept_language)
}

/// Kam odpověď na formulář přesměrovává, pokud vůbec. Bez vlastní kotvy zůstává ta původní.
fn redirect(res: &HttpResponse, from: &Url) -> Option<Result<Url, String>> {
    let status = res.status().as_u16();
    if !matches!(status, 301 | 302 | 303 | 307 | 308) {
        return None;
    }
    // Některé weby posílají adresu s diakritikou bez zakódování.
    let location = String::from_utf8_lossy(res.headers().get("location")?.as_bytes()).into_owned();
    let Some(mut target) = from.join(&location).ok().filter(|u| matches!(u.scheme(), "http" | "https")) else {
        return Some(Err(t().net.invalid_redirect.into()));
    };
    if matches!(status, 307 | 308) && from.scheme() == "https" && target.scheme() == "http" {
        return Some(Err(t().net.unencrypted_form.into()));
    }
    if target.fragment().is_none() {
        target.set_fragment(from.fragment());
    }
    Some(Ok(target))
}

/// Čte po částech, aby šlo stahování kdykoli zrušit. Zahozením odpovědi se pak spojení zavře.
fn read_body(body: &mut ureq::Body, limit: u64, cancel: &AtomicBool) -> Result<Vec<u8>, ureq::Error> {
    let mut reader = body.with_config().limit(limit).reader();
    let (mut data, mut part) = (Vec::new(), vec![0; 64 * 1024]);
    while !cancel.load(Ordering::Relaxed) {
        match reader.read(&mut part) {
            Ok(0) => return Ok(data),
            Ok(n) => data.extend_from_slice(&part[..n]),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e.into()),
        }
    }
    Err(io::Error::other(t().net.download_cancelled).into())
}

fn fetch_file(url: &Url) -> Result<Response, String> {
    let path = url.to_file_path().map_err(|_| t().storage.invalid_path.to_string())?;
    let err = |e: std::io::Error| format!("{}: {e}", path.display());
    let meta = std::fs::metadata(&path).map_err(err)?;
    if !meta.is_file() {
        return Err((t().net.not_file)(&path.display()));
    }
    let extension = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    if matches!(extension.as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg") {
        return Ok(Response { url: url.clone(), status: 200, html: image_page(url), pdf: None });
    }
    if extension == "pdf" {
        let html = binary_notice(url, "application/pdf");
        return Ok(Response { url: url.clone(), status: 200, html, pdf: Some(Vec::new()) });
    }
    if meta.len() > MAX_BODY {
        return Err(t().net.file_too_big.into());
    }
    let body = std::fs::read(&path).map_err(err)?;
    let is_html = matches!(extension.as_str(), "html" | "htm" | "xhtml");
    let content_type = if is_html { "text/html" } else { "text/plain" };
    Ok(Response { url: url.clone(), status: 200, html: to_html(&body, content_type, url), pdf: None })
}

fn is_image(mime: &str) -> bool {
    matches!(mime, "image/png" | "image/jpeg" | "image/gif" | "image/webp" | "image/svg+xml")
}

/// Logo na domovskou stránku.
const LOGO: &[u8] = include_bytes!("../assets/logo-8bit.png");
/// Nápis v záhlaví README.
const WORDMARK: &[u8] = include_bytes!("../assets/logo-8bit-napis.png");

/// Stáhne obrázek. Při jakékoli chybě vrátí `None` a na stránce zůstane popisek.
pub fn fetch_image(agent: &ureq::Agent, url: &Url, referer: Option<&str>) -> Option<Vec<u8>> {
    match url.as_str() {
        "about:logo" => return Some(LOGO.to_vec()),
        "about:napis" => return Some(WORDMARK.to_vec()),
        _ => {}
    }
    if url.scheme() == "file" {
        let path = url.to_file_path().ok()?;
        let meta = std::fs::metadata(&path).ok()?;
        return if meta.is_file() && meta.len() <= MAX_BODY { std::fs::read(path).ok() } else { None };
    }
    let mut request = agent.get(url.as_str()).header("Accept", "image/webp,image/png,image/jpeg,image/svg+xml,image/gif;q=0.8");
    if let Some(referer) = referer {
        request = request.header("Referer", referer);
    }
    let mut res = request.call().ok()?;
    if !res.status().is_success() {
        return None;
    }
    res.body_mut().with_config().limit(MAX_BODY).read_to_vec().ok()
}

pub fn mime_of(content_type: &str) -> String {
    content_type.split(';').next().unwrap_or("").trim().to_ascii_lowercase()
}

fn is_html(mime: &str) -> bool {
    matches!(mime, "" | "text/html" | "application/xhtml+xml")
}

/// Rozhoduje typ od serveru. Adresa s příponou může být i běžná stránka o souboru, třeba na Wikipedii.
fn is_pdf(mime: &str, url: &Url) -> bool {
    let generic = matches!(mime, "application/octet-stream" | "binary/octet-stream" | "application/x-download");
    matches!(mime, "application/pdf" | "application/x-pdf") || generic && has_pdf_extension(url)
}

pub fn has_pdf_extension(url: &Url) -> bool {
    url.path().to_ascii_lowercase().ends_with(".pdf")
}

/// Servery markdown často posílají jako prostý text. Stránka v HTML o takovém souboru, třeba na GitHubu, markdown není.
fn is_markdown(mime: &str, url: &Url) -> bool {
    let path = url.path().to_ascii_lowercase();
    let extension = path.ends_with(".md") || path.ends_with(".markdown");
    matches!(mime, "text/markdown" | "text/x-markdown") || mime == "text/plain" && extension
}

fn is_textual(mime: &str) -> bool {
    is_html(mime)
        || mime.starts_with("text/")
        || mime.ends_with("+json")
        || mime.ends_with("+xml") && mime != "image/svg+xml"
        || matches!(mime, "application/json" | "application/xml" | "application/javascript")
}

fn to_html(body: &[u8], content_type: &str, url: &Url) -> String {
    let text = decode(body, content_type, url);
    let mime = mime_of(content_type);
    if let Some(list) = feed::page(&text, url) {
        list
    } else if is_html(&mime) {
        text
    } else if is_markdown(&mime, url) {
        markdown::page(&text, url)
    } else {
        // Parser zahodí první nový řádek v <pre>, proto ho přidáváme navíc.
        format!("<pre>\n{}</pre>", escape(&text))
    }
}

/// Určí kódování: BOM, hlavička, `<meta>` nebo `<?xml?>`, platné UTF-8, a nakonec odhad podle domény.
fn decode(body: &[u8], content_type: &str, url: &Url) -> String {
    let enc = Encoding::for_bom(body)
        .map(|(e, _)| e)
        .or_else(|| charset_label(content_type).and_then(|l| Encoding::for_label(l.as_bytes())))
        .or_else(|| {
            let head = String::from_utf8_lossy(&body[..body.len().min(4096)]).into_owned();
            let (meta, xml) = (charset_label(&head), xml_encoding(&head));
            let labels = if is_html(&mime_of(content_type)) { [meta, xml] } else { [xml, meta] };
            // Údaj byl čitelný jako ASCII, takže o UTF-16 jít nemůže. Podle normy se pak bere UTF-8.
            labels.into_iter().flatten().find_map(|l| Encoding::for_label(l.as_bytes())).map(Encoding::output_encoding)
        })
        .unwrap_or_else(|| {
            let host = url.host_str().unwrap_or("");
            if std::str::from_utf8(body).is_ok() {
                UTF_8
            } else if host.ends_with(".cz") || host.ends_with(".sk") {
                WINDOWS_1250
            } else {
                WINDOWS_1252
            }
        });
    enc.decode(body).0.into_owned()
}

fn charset_label(s: &str) -> Option<String> {
    label_after(s, "charset=")
}

/// Kódování z úvodního `<?xml version="1.0" encoding="…"?>`.
fn xml_encoding(head: &str) -> Option<String> {
    let declaration = head.strip_prefix("<?xml")?.split("?>").next()?;
    label_after(&declaration.replace(char::is_whitespace, ""), "encoding=")
}

fn label_after(s: &str, key: &str) -> Option<String> {
    let lower = s.to_ascii_lowercase();
    let rest = &lower[lower.find(key)? + key.len()..];
    let label: String = rest
        .trim_start_matches(['"', '\'', ' '])
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || "-_:.".contains(*c))
        .collect();
    (!label.is_empty()).then_some(label)
}

/// Vstup z příkazové řádky. Na rozdíl od adresního řádku má přednost existující soubor, i když vypadá jako adresa.
pub fn parse_argument(input: impl AsRef<OsStr>, engines: &Engines) -> Option<Url> {
    let path = Path::new(&input);
    if path.is_file() { file_url(path) } else { parse_input(&path.to_string_lossy(), engines) }
}

fn file_url(path: &Path) -> Option<Url> {
    let url = Url::from_file_path(std::path::absolute(path).ok()?).ok()?;
    // Teprve parser z cesty odstraní „..“, jinak by měl tentýž soubor víc adres.
    Url::parse(url.as_str()).ok()
}

/// Cesta zapsaná jako na Windows, například `C:\a.html`, `..\a.html` nebo `\\server\a.html`.
fn is_windows_path(input: &str) -> bool {
    let drive = matches!(input.as_bytes(), [letter, b':', b'/' | b'\\', ..] if letter.is_ascii_alphabetic());
    drive || [r"\", r".\", r"..\", r"~\"].iter().any(|p| input.starts_with(p))
}

/// Vstup z adresního řádku: adresa, cesta k souboru, nebo hledaný výraz, případně se zkratkou vyhledávače.
pub fn parse_input(input: &str, engines: &Engines) -> Option<Url> {
    let input = input.trim();
    if input.is_empty() {
        return None;
    }
    if let Some(url) = engines.shortcut(input) {
        return Some(url);
    }
    let path = ["/", "./", "../", "~/"].iter().any(|p| input.starts_with(p)) || cfg!(windows) && is_windows_path(input);
    if path {
        return match input.strip_prefix("~/").or_else(|| input.strip_prefix(r"~\")) {
            Some(rest) => file_url(&directories::BaseDirs::new()?.home_dir().join(rest)),
            None => file_url(Path::new(input)),
        };
    }
    if (input.contains("://") || input.starts_with("about:"))
        && let Ok(u) = Url::parse(input)
    {
        return Some(u);
    }
    let host = input.split(['/', '?', '#']).next().unwrap_or("");
    let name = host.split(':').next().unwrap_or("");
    let local = name == "localhost" || name.parse::<std::net::Ipv4Addr>().is_ok();
    let looks_like_host = local || name.contains('.') && !name.starts_with('.') && !name.ends_with('.');
    if !input.contains(char::is_whitespace) && looks_like_host {
        let scheme = if local { "http" } else { "https" };
        if let Ok(u) = Url::parse(&format!("{scheme}://{input}")) {
            return Some(u);
        }
    }
    engines.search(input)
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::net::TcpListener;
    use std::sync::Arc;

    use super::*;

    fn dec(body: &[u8], ct: &str, url: &str) -> String {
        decode(body, ct, &Url::parse(url).unwrap())
    }

    #[test]
    fn decodes_czech_encodings() {
        let (b, _, _) = WINDOWS_1250.encode("Příliš žluťoučký kůň");
        assert_eq!(dec(&b, "text/html; charset=windows-1250", "http://a.com"), "Příliš žluťoučký kůň");
        assert_eq!(dec(&b, "text/html", "http://a.cz"), "Příliš žluťoučký kůň");
        assert_eq!(dec("kůň".as_bytes(), "", "http://a.cz"), "kůň");
        let mut page = b"<meta charset=\"iso-8859-2\">".to_vec();
        page.push(0xb9);
        assert!(dec(&page, "text/html", "http://a.com").ends_with('š'));
    }

    #[test]
    fn decodes_by_declaration_in_document() {
        let xml = |declaration: &str| [declaration.as_bytes(), b"<a>\xb9</a>"].concat();
        for declaration in ["<?xml version='1.0' encoding='iso-8859-2'?>", "<?xml version=\"1.0\" encoding = \"ISO-8859-2\" ?>"] {
            assert!(dec(&xml(declaration), "text/xml", "http://a.com").ends_with("<a>š</a>"));
            assert!(dec(&xml(declaration), "application/xhtml+xml", "http://a.com").ends_with("<a>š</a>"));
        }
        // Hlavička serveru má přednost a slovo encoding jinde v textu nic neznamená.
        assert!(dec(&xml("<?xml encoding='iso-8859-2'?>"), "text/xml; charset=windows-1252", "http://a.com").contains('¹'));
        assert!(dec(&xml("<b>encoding='iso-8859-2'</b>"), "text/xml", "http://a.com").contains('¹'));
        // V HTML rozhoduje <meta>, v XML deklarace.
        let both = xml("<?xml encoding='iso-8859-2'?><meta charset=windows-1252>");
        assert!(dec(&both, "text/html", "http://a.com").contains('¹'));
        assert!(dec(&both, "text/xml", "http://a.com").contains('š'));
        assert!(dec("<meta charset=utf-16><p>kůň".as_bytes(), "text/html", "http://a.com").ends_with("kůň"));
    }

    #[test]
    fn address_bar() {
        let p = |s| parse_input(s, &Engines::default()).unwrap().to_string();
        assert_eq!(p("example.com/a"), "https://example.com/a");
        assert_eq!(p("localhost:8000"), "http://localhost:8000/");
        assert_eq!(p("http://x.cz"), "http://x.cz/");
        assert_eq!(p("kde je kůň"), "https://html.duckduckgo.com/html/?q=kde%20je%20k%C5%AF%C5%88");
        assert_eq!(p("rust"), "https://html.duckduckgo.com/html/?q=rust");
        #[cfg(unix)]
        assert_eq!(p("/tmp/a.html"), "file:///tmp/a.html");
        #[cfg(windows)]
        {
            for path in [r"C:\tmp\a.html", "C:/tmp/a.html", r"c:\tmp\x\..\a.html"] {
                assert_eq!(p(path).to_lowercase(), "file:///c:/tmp/a.html");
            }
            assert_eq!(p(r"\\server\slozka\a.html"), "file://server/slozka/a.html");
            for path in ["/tmp/a.html", r".\tmp\a.html", r"..\tmp\a.html", r"~\tmp\a.html"] {
                assert!(p(path).starts_with("file:///") && p(path).ends_with("/tmp/a.html"), "{path}");
            }
        }
        assert!(p("c: co to je").starts_with("https://html.duckduckgo.com/"));
        assert_eq!(p("w a.cz/b"), "https://cs.wikipedia.org/w/index.php?search=a.cz%2Fb");
        assert!(parse_input("  ", &Engines::default()).is_none());
        // Cesta se nesmí odeslat do vyhledávače.
        let parent = p("../a b.html");
        assert!(parent.starts_with("file:///") && parent.ends_with("/a%20b.html") && !parent.contains(".."), "{parent}");
        assert_eq!(p("Cargo.toml"), "https://cargo.toml/");
    }

    #[test]
    fn argument_prefers_existing_file() {
        // Testy běží ve složce projektu.
        let p = |s| parse_argument(s, &Engines::default()).unwrap();
        for name in ["Cargo.toml", "src/main.rs"] {
            assert_eq!(p(name).to_file_path().unwrap(), std::path::absolute(name).unwrap());
        }
        assert_eq!(p("chybi.toml").as_str(), "https://chybi.toml/");
        // Složka není soubor.
        assert_eq!(p("src").as_str(), "https://html.duckduckgo.com/html/?q=src");
        assert!(parse_argument("", &Engines::default()).is_none());
    }

    /// Server posílá data, dokud druhá strana nezavře spojení. Vrací, kolik jich odeslal.
    fn endless(mime: &'static str, cancel: Arc<AtomicBool>) -> (Url, std::thread::JoinHandle<usize>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let _ = stream.read(&mut [0; 4096]).unwrap();
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: {mime}\r\nContent-Length: {MAX_BODY}\r\n\r\n").unwrap();
            let mut sent = 0;
            while sent < MAX_BODY as usize && stream.write_all(&[b'x'; 1024]).is_ok() {
                sent += 1024;
                if sent == 256 * 1024 {
                    cancel.store(true, Ordering::Relaxed);
                }
                std::thread::sleep(Duration::from_micros(100));
            }
            sent
        });
        (url, server)
    }

    #[test]
    fn cancel_stops_download() {
        for mime in ["application/pdf", "text/html"] {
            let cancel = Arc::new(AtomicBool::new(false));
            let (url, server) = endless(mime, cancel.clone());
            let result = fetch(&agent(), &Request::get(url), true, &cancel);
            assert!(result.map_or(true, |r| r.pdf.is_some_and(|data| data.is_empty())), "{mime}");
            assert!(server.join().unwrap() < MAX_BODY as usize, "{mime}: server odeslal všechno");
        }
    }

    #[test]
    fn recognizes_pdf() {
        let check = |mime, url| is_pdf(mime, &Url::parse(url).unwrap());
        assert!(check("application/pdf", "https://a.com/pdf/1234"));
        assert!(check("application/octet-stream", "https://a.com/A.PDF?x=1"));
        assert!(!check("application/octet-stream", "https://a.com/a.zip"));
        assert!(!check("text/html", "https://a.com/Soubor:a.pdf"));
        assert!(has_pdf_extension(&Url::parse("file:///tmp/A.PDF").unwrap()));
    }

    #[test]
    fn recognizes_markdown() {
        let check = |mime, url| is_markdown(mime, &Url::parse(url).unwrap());
        assert!(check("text/markdown", "https://a.com/dokument"));
        assert!(check("text/plain", "https://a.com/README.MD?x=1#y") && check("text/plain", "file:///tmp/a.markdown"));
        assert!(!check("text/plain", "https://a.com/a.txt") && !check("text/plain", "https://a.com/?f=a.md"));
        assert!(!check("text/html", "https://github.com/a/b/blob/main/README.md"));
        let html = to_html(b"# A", "text/plain; charset=utf-8", &Url::parse("https://a.com/a.md").unwrap());
        assert_eq!(html, "<title>A</title><h1 id=\"a\">A</h1>\n");
    }

    /// Na každé další spojení odpoví další z odpovědí. Vrací první řádek a tělo přijatých požadavků.
    fn serve(answers: Vec<String>) -> (Url, std::thread::JoinHandle<Vec<(String, String)>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
        let server = std::thread::spawn(move || {
            let answer = |answer: String| {
                let (mut stream, _) = listener.accept().unwrap();
                let mut request = String::new();
                let (head, body) = loop {
                    let mut part = [0; 4096];
                    let n = stream.read(&mut part).unwrap();
                    request += std::str::from_utf8(&part[..n]).unwrap();
                    let Some((head, body)) = request.split_once("\r\n\r\n") else { continue };
                    let length = label_after(head, "content-length:").map_or(0, |l| l.parse().unwrap());
                    if body.len() >= length {
                        break (head.lines().next().unwrap().to_string(), body.to_string());
                    }
                };
                write!(stream, "HTTP/1.1 {answer}\r\nConnection: close\r\nContent-Length: 2\r\n\r\nok").unwrap();
                (head, body)
            };
            answers.into_iter().map(answer).collect()
        });
        (url, server)
    }

    #[test]
    fn form_survives_redirect() {
        let send = |answers: &[&str]| {
            let (url, server) = serve(answers.iter().map(|a| a.to_string()).collect());
            let post = Some(vec![("a".to_string(), "ž 1".to_string())]);
            let request = Request { url: url.join("/form#x").unwrap(), post, js: false };
            let response = fetch(&agent(), &request, false, &AtomicBool::new(false)).unwrap();
            assert_eq!((response.status, response.html.as_str()), (200, "ok"));
            (server.join().unwrap(), url.make_relative(&response.url).unwrap())
        };
        let post = |path: &str| (format!("POST {path} HTTP/1.1"), "a=%C5%BE+1".to_string());
        let get = |path: &str| (format!("GET {path} HTTP/1.1"), String::new());
        // 307 a 308 formulář zopakují, ostatní pokračují obyčejným načtením.
        let (requests, end) = send(&["307 X\r\nLocation: /b", "308 X\r\nLocation: c?d=1", "200 OK"]);
        assert_eq!(requests, [post("/form"), post("/b"), post("/c?d=1")]);
        assert_eq!(end, "c?d=1#x");
        for code in [301, 302, 303] {
            let (requests, end) = send(&[&format!("{code} X\r\nLocation: /hotovo#y"), "200 OK"]);
            assert_eq!(requests, [post("/form"), get("/hotovo")]);
            assert_eq!(end, "hotovo#y");
        }
    }

    #[test]
    fn form_redirect_has_limits() {
        let answer = |status: u16, location: &str| {
            let mut response = ureq::http::Response::new(ureq::Body::builder().data(""));
            *response.status_mut() = status.try_into().unwrap();
            response.headers_mut().insert("location", location.parse().unwrap());
            redirect(&response, &Url::parse("https://a.cz/x").unwrap())
        };
        assert_eq!(answer(307, "y").unwrap().unwrap().as_str(), "https://a.cz/y");
        assert!(answer(307, "file:///etc/passwd").unwrap().is_err());
        // Vyplněná data nesmí ze šifrovaného spojení dál nešifrovaně, obyčejné načtení ano.
        assert!(answer(307, "http://a.cz/").unwrap().is_err() && answer(308, "http://a.cz/").unwrap().is_err());
        assert!(answer(303, "http://a.cz/").unwrap().is_ok());
        assert!(answer(200, "y").is_none());

        let (url, server) = serve(vec!["307 X\r\nLocation: /".to_string(); MAX_REDIRECTS + 1]);
        let request = Request { url, post: Some(Vec::new()), js: false };
        assert!(fetch(&agent(), &request, false, &AtomicBool::new(false)).is_err());
        assert_eq!(server.join().unwrap().len(), MAX_REDIRECTS + 1);
    }

    #[test]
    fn plain_text_is_escaped() {
        let u = Url::parse("http://a.com").unwrap();
        assert_eq!(to_html(b"<b>&", "text/plain", &u), "<pre>\n&lt;b&gt;&amp;</pre>");
    }
}
