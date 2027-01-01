//! Stahování souborů na disk: jméno, místo ve složce a průběh.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;

use encoding_rs::{Encoding, UTF_8};
use percent_encoding::percent_decode_str;
use ureq::ResponseExt;
use url::Url;

use crate::net;
use crate::platform;
use crate::texts::t;

/// Delší jméno se zkrátí. Souborové systémy dovolují 255 bajtů a přidat se může ještě číslo a `.part`.
const MAX_NAME: usize = 200;

/// Stahování na pozadí. Zahozením se zruší a nedokončený soubor se smaže.
pub struct Download {
    /// Jméno podle adresy, skutečné může server určit jinak.
    pub name: String,
    state: Arc<State>,
    thread: Option<JoinHandle<Result<PathBuf, String>>>,
}

#[derive(Default)]
struct State {
    received: AtomicU64,
    /// Celková velikost, nula znamená neznámou.
    total: AtomicU64,
    cancel: AtomicBool,
    /// Soubory na disku, dokud stahování neskončí.
    files: Mutex<Option<Files>>,
}

struct Files {
    /// Prázdný soubor, který drží výsledné jméno.
    target: PathBuf,
    /// Sem se zapisuje. Na místo `target` se přesune, až když je celý.
    part: PathBuf,
}

impl Download {
    pub fn start(agent: ureq::Agent, url: Url, dir: PathBuf) -> Self {
        let state = Arc::new(State::default());
        let (name, shared) = (name_from_url(&url), state.clone());
        let thread = std::thread::spawn(move || {
            let result = shared.download(&agent, &url, &dir);
            shared.discard();
            result
        });
        Self { name, state, thread: Some(thread) }
    }

    pub fn is_finished(&self) -> bool {
        self.thread.as_ref().is_none_or(JoinHandle::is_finished)
    }

    /// Počká na konec a vrátí cestu k souboru.
    pub fn finish(mut self) -> Result<PathBuf, String> {
        let result = self.thread.take().and_then(|thread| thread.join().ok());
        result.unwrap_or_else(|| Err(t().downloads.interrupted.into()))
    }

    /// Kolik bajtů už je stažených a kolik jich bude celkem.
    pub fn progress(&self) -> (u64, Option<u64>) {
        let total = self.state.total.load(Ordering::Relaxed);
        (self.state.received.load(Ordering::Relaxed), (total > 0).then_some(total))
    }
}

impl Drop for Download {
    fn drop(&mut self) {
        // Vlákno může ještě čekat na data a program mezitím skončit, proto soubory maže už tohle.
        self.state.cancel.store(true, Ordering::Relaxed);
        self.state.discard();
    }
}

impl State {
    fn files(&self) -> MutexGuard<'_, Option<Files>> {
        self.files.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn download(&self, agent: &ureq::Agent, url: &Url, dir: &Path) -> Result<PathBuf, String> {
        let mut res = net::request_file(agent, url).map_err(|e| e.to_string())?;
        let status = res.status().as_u16();
        if !res.status().is_success() {
            return Err((t().downloads.bad_status)(&status));
        }
        let header = |name| res.headers().get(name).map(|v| String::from_utf8_lossy(v.as_bytes()).into_owned()).unwrap_or_default();
        let last_url = Url::parse(&res.get_uri().to_string()).unwrap_or_else(|_| url.clone());
        let name = name_from_header(&header("content-disposition"))
            .unwrap_or_else(|| with_extension(name_from_url(&last_url), &net::mime_of(&header("content-type"))));
        self.total.store(res.body().content_length().unwrap_or(0), Ordering::Relaxed);

        let not_saved = |e: io::Error| (t().downloads.not_saved)(&e);
        let mut file = self.create(dir, &name).map_err(not_saved)?;
        let mut reader = res.body_mut().with_config().limit(u64::MAX).reader();
        let mut part = vec![0; 64 * 1024];
        while !self.cancel.load(Ordering::Relaxed) {
            match reader.read(&mut part) {
                Ok(0) => {
                    drop(file);
                    return self.complete().map_err(not_saved);
                }
                Ok(n) => {
                    file.write_all(&part[..n]).map_err(not_saved)?;
                    self.received.fetch_add(n as u64, Ordering::Relaxed);
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e.to_string()),
            }
        }
        Err(t().downloads.interrupted.into())
    }

    /// Zabere ve složce volné jméno a vytvoří soubor pro nedokončená data. Nic existujícího nepřepíše.
    fn create(&self, dir: &Path, name: &str) -> io::Result<File> {
        fs::create_dir_all(dir)?;
        // Zámek drží i `drop`, takže po zrušení už žádný soubor nevznikne.
        let mut files = self.files();
        if self.cancel.load(Ordering::Relaxed) {
            return Err(io::Error::other(t().downloads.interrupted));
        }
        for n in 0.. {
            let target = dir.join(numbered(name, n));
            let part = dir.join(numbered(name, n) + ".part");
            match File::create_new(&target) {
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                created => drop(created?),
            }
            match File::create_new(&part) {
                Ok(file) => {
                    *files = Some(Files { target, part });
                    return Ok(file);
                }
                Err(e) => {
                    let _ = fs::remove_file(&target);
                    if e.kind() != io::ErrorKind::AlreadyExists {
                        return Err(e);
                    }
                }
            }
        }
        unreachable!("volné jméno se vždycky najde")
    }

    /// Přesune hotový soubor na výsledné místo.
    fn complete(&self) -> io::Result<PathBuf> {
        let mut files = self.files();
        let Some(Files { target, part }) = &*files else { return Err(io::Error::other(t().downloads.interrupted)) };
        fs::rename(part, target)?;
        Ok(files.take().map(|f| f.target).unwrap_or_default())
    }

    /// Smaže, co po nedokončeném stahování zbylo.
    fn discard(&self) {
        if let Some(Files { target, part }) = self.files().take() {
            let _ = fs::remove_file(part);
            let _ = fs::remove_file(target);
        }
    }
}

/// Jméno, pod kterým se soubor uloží, když už stejně pojmenovaných existuje `n`.
fn numbered(name: &str, n: usize) -> String {
    if n == 0 {
        return name.into();
    }
    let (stem, extension) = split_extension(name);
    format!("{stem} ({n}){extension}")
}

/// Rozdělí jméno před příponou. `tar.gz` a podobné jsou jedna přípona.
fn split_extension(name: &str) -> (&str, &str) {
    let dot = |name: &str| name.rfind('.').filter(|&i| i > 0 && name.len() - i <= 10 && !name[i..].contains(' '));
    let Some(at) = dot(name) else { return (name, "") };
    let at = if name[..at].ends_with(".tar") && at > 4 { at - 4 } else { at };
    name.split_at(at)
}

/// Poslední část adresy, jinak jméno serveru.
fn name_from_url(url: &Url) -> String {
    let last = url.path_segments().and_then(|mut s| s.rfind(|s| !s.is_empty())).unwrap_or("");
    let last = percent_decode_str(last).decode_utf8_lossy();
    safe_name(&last).or_else(|| safe_name(url.host_str().unwrap_or(""))).unwrap_or_else(|| "download".into())
}

/// Jméno z hlavičky `Content-Disposition`.
fn name_from_header(header: &str) -> Option<String> {
    let parameters = parameters(header);
    let find = |name: &str| parameters.iter().find(|(key, _)| key == name).map(|(_, value)| value.as_str());
    // `filename*=UTF-8''v%C3%BDkaz.pdf` má přednost, `filename` bývá jen náhrada bez diakritiky.
    let extended = find("filename*").and_then(|value| {
        let mut fields = value.splitn(3, '\'');
        let encoding = Encoding::for_label(fields.next()?.trim().as_bytes()).unwrap_or(UTF_8);
        let bytes: Vec<u8> = percent_decode_str(fields.nth(1)?).collect();
        Some(encoding.decode(&bytes).0.into_owned())
    });
    let name = |full: &str| safe_name(full.rsplit(['/', '\\']).next().unwrap_or(""));
    extended.as_deref().and_then(name).or_else(|| find("filename").and_then(name))
}

/// Parametry hlavičky oddělené středníky. Hodnota v uvozovkách může středník obsahovat.
fn parameters(header: &str) -> Vec<(String, String)> {
    let mut parts = vec![String::new()];
    let (mut quoted, mut chars) = (false, header.chars());
    while let Some(c) = chars.next() {
        let last = parts.len() - 1;
        match c {
            '"' => quoted = !quoted,
            // Zpětné lomítko patří k uvozovkám, v cestě z Windows ale odděluje složky.
            '\\' if quoted && chars.as_str().starts_with(['"', '\\']) => parts[last].extend(chars.next()),
            ';' if !quoted => parts.push(String::new()),
            c => parts[last].push(c),
        }
    }
    let pair = |part: &String| part.split_once('=').map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string()));
    parts.iter().filter_map(pair).collect()
}

/// Jméno, které na disku nemůže nadělat škodu: bez cest, řídicích znaků a tečky na začátku. Vyhovuje i Windows.
fn safe_name(name: &str) -> Option<String> {
    let hidden = |c: &char| c.is_control() || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}');
    let safe = |c| if r#"<>:"/\|?*"#.contains(c) { '_' } else { c };
    let name: String = name.chars().filter(|c| !hidden(c)).map(safe).collect();
    let name = name.trim_start_matches(|c: char| c == '.' || c.is_whitespace()).trim_end_matches(|c: char| c == '.' || c.is_whitespace());
    let name = if platform::reserved_name(name) { format!("_{name}") } else { name.into() };
    let (stem, extension) = split_extension(&name);
    let room = MAX_NAME.saturating_sub(extension.len());
    let end = stem.char_indices().map(|(i, c)| i + c.len_utf8()).take_while(|end| *end <= room).last().unwrap_or(0);
    (!name.is_empty()).then(|| format!("{}{extension}", &stem[..end]))
}

/// Doplní příponu souborům, které ji v adrese nemají a systém by je bez ní nepoznal.
fn with_extension(name: String, mime: &str) -> String {
    let known: &[&str] = match mime {
        "text/html" | "application/xhtml+xml" => &["html", "htm", "xhtml"],
        "image/jpeg" => &["jpg", "jpeg", "jpe", "jfif"],
        "image/png" => &["png"],
        "image/gif" => &["gif"],
        "image/webp" => &["webp"],
        "image/svg+xml" => &["svg", "svgz"],
        "application/pdf" => &["pdf"],
        _ => return name,
    };
    let extension = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    if known.contains(&extension.as_str()) { name } else { format!("{name}.{}", known[0]) }
}

#[cfg(test)]
pub mod tests {
    use std::net::TcpListener;
    use std::sync::mpsc;
    use std::time::Duration;

    use super::*;

    /// Server, který na každé spojení odpoví `head` a `body`. Pak čeká, dokud žije vrácený odesílatel,
    /// takže stahování neskončí, když hlavička slíbila víc dat.
    pub fn serve(head: &'static str, body: &'static [u8]) -> (Url, mpsc::Sender<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
        let (hold, wait) = mpsc::channel::<()>();
        std::thread::spawn(move || {
            let mut open = Vec::new();
            loop {
                let (mut stream, _) = listener.accept().unwrap();
                let mut request = [0; 4096];
                let _ = stream.read(&mut request);
                write!(stream, "HTTP/1.1 {head}\r\nConnection: close\r\n\r\n").unwrap();
                stream.write_all(body).unwrap();
                if wait.recv_timeout(Duration::from_millis(1)) == Err(mpsc::RecvTimeoutError::Timeout) {
                    open.push(stream);
                }
            }
        });
        (url, hold)
    }

    struct Dir(PathBuf);

    impl Dir {
        fn new(name: &str) -> Self {
            Self(std::env::temp_dir().join(format!("pavouk-test-download-{name}-{}", std::process::id())))
        }

        fn files(&self) -> Vec<String> {
            let mut names: Vec<_> = fs::read_dir(&self.0).into_iter().flatten().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
            names.sort();
            names
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn saves_without_overwriting() {
        let dir = Dir::new("save");
        let (url, _) = serve("200 OK\r\nContent-Length: 5", b"obsah");
        let save = || Download::start(net::agent(), url.join("/x/a.tar.gz?b=1").unwrap(), dir.0.join("nova")).finish();
        let nested = Dir(dir.0.join("nova"));
        let path = save().unwrap();
        assert_eq!((fs::read(&path).unwrap().as_slice(), path), (&b"obsah"[..], nested.0.join("a.tar.gz")));
        fs::write(nested.0.join("a (1).tar.gz.part"), "cizí").unwrap();
        assert_eq!(save().unwrap(), nested.0.join("a (2).tar.gz"));
        assert_eq!(nested.files(), ["a (1).tar.gz.part", "a (2).tar.gz", "a.tar.gz"]);
    }

    #[test]
    fn failure_leaves_nothing_behind() {
        let dir = Dir::new("fail");
        // Spojení se zavře dřív, než přijde slíbená velikost.
        for head in ["200 OK\r\nContent-Length: 50", "404 Not Found\r\nContent-Length: 5"] {
            let (url, _) = serve(head, b"obsah");
            assert!(Download::start(net::agent(), url, dir.0.clone()).finish().is_err(), "{head}");
            assert!(dir.files().is_empty(), "{head}");
        }
        let (url, _) = serve("200 OK\r\nContent-Length: 5", b"obsah");
        fs::create_dir_all(&dir.0).unwrap();
        fs::write(dir.0.join("soubor"), "").unwrap();
        assert!(Download::start(net::agent(), url, dir.0.join("soubor")).finish().unwrap_err().contains("nejde uložit"));
    }

    #[test]
    fn drop_cancels_and_cleans() {
        let dir = Dir::new("drop");
        let (url, _hold) = serve("200 OK\r\nContent-Length: 50", b"obsah");
        let download = Download::start(net::agent(), url.join("a.zip").unwrap(), dir.0.clone());
        while download.progress() != (5, Some(50)) {
            assert!(!download.is_finished());
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(dir.files(), ["a.zip", "a.zip.part"]);
        drop(download);
        assert!(dir.files().is_empty());
    }

    #[test]
    fn names_from_address() {
        let name = |url: &str, mime: &str| with_extension(name_from_url(&Url::parse(url).unwrap()), mime);
        assert_eq!(name("https://a.cz/x/V%C3%BDkaz%202026.zip?a=1#b", "application/zip"), "Výkaz 2026.zip");
        assert_eq!(name("https://a.cz/", "text/html"), "a.cz.html");
        assert_eq!(name("https://a.cz/clanek/", "text/html"), "clanek.html");
        assert_eq!(name("https://arxiv.org/pdf/1706.03762", "application/pdf"), "1706.03762.pdf");
        assert_eq!(name("https://a.cz/A.JPG", "image/jpeg"), "A.JPG");
        assert_eq!(name("https://a.cz/..%2F..%2F.bashrc", ""), "_.._.bashrc");
        assert_eq!(name("https://a.cz/.bashrc", ""), "bashrc");
        assert_eq!(name("https://a.cz/%E2%80%AEgpj.exe%00%0A", ""), "gpj.exe");
    }

    #[test]
    fn names_from_header() {
        let name = |header: &str| name_from_header(header).unwrap_or_default();
        assert_eq!(name("attachment; filename=a.zip"), "a.zip");
        assert_eq!(name(r#"attachment; FileName="a; \"b\".zip"; size=1"#), "a; _b_.zip");
        assert_eq!(name("attachment; filename=\"vykaz.pdf\"; filename*=UTF-8''v%C3%BDkaz.pdf"), "výkaz.pdf");
        assert_eq!(name("attachment; filename*=iso-8859-2'cs'%B9.txt"), "š.txt");
        assert_eq!(name(r#"attachment; filename="../../etc/passwd""#), "passwd");
        assert_eq!(name(r#"attachment; filename="C:\data\a.txt""#), "a.txt");
        for empty in ["", "inline", "attachment; filename=", "attachment; filename=\"..\"", "attachment; filename*=x"] {
            assert_eq!(name(empty), "", "{empty}");
        }
    }

    #[test]
    #[cfg(windows)]
    fn avoids_device_names() {
        assert_eq!(["nul", "aux.zip", "auxin.zip"].map(|name| safe_name(name).unwrap()), ["_nul", "_aux.zip", "auxin.zip"]);
    }

    #[test]
    fn shortens_and_numbers_names() {
        let long = safe_name(&format!("{}.tar.gz", "ž".repeat(300))).unwrap();
        assert!(long.len() <= MAX_NAME && long.ends_with("ž.tar.gz"), "{long}");
        let numbered = ["a.zip", "a", "a.b c", ".a", "a.tar.gz"].map(|name| numbered(name, 1));
        assert_eq!(numbered, ["a (1).zip", "a (1)", "a.b c (1)", ".a (1)", "a (1).tar.gz"]);
    }
}
