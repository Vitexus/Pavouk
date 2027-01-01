//! Načítání stránek s JavaScriptem přes headless Firefox (protokol WebDriver BiDi).
//!
//! Firefox vlastní jediné vlákno, které běží až do konce programu. Je to nutné: PDEATHSIG se
//! váže na vlákno, které proces spustilo, ne na celý program.

use std::io::{BufRead, BufReader, ErrorKind};
use std::net::TcpStream;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tungstenite::{Message, WebSocket};
use url::Url;

use crate::net::Response;
use crate::platform;
use crate::storage;
use crate::texts::t;

/// Po této době bez použití se Firefox ukončí, aby nezabíral paměť.
const IDLE: Duration = Duration::from_secs(180);
const START_TIMEOUT: Duration = Duration::from_secs(60);
const LOAD_TIMEOUT: Duration = Duration::from_secs(45);
/// Jak dlouho po načtení nejvýš čekat, až skripty přestanou stránku měnit.
const SETTLE_TIMEOUT: Duration = Duration::from_secs(10);
const TICK: Duration = Duration::from_millis(100);

const PREFS: &str = r#"
user_pref("remote.active-protocols", 1);
user_pref("permissions.default.image", 2);
user_pref("media.autoplay.default", 5);
user_pref("browser.shell.checkDefaultBrowser", false);
user_pref("browser.startup.page", 0);
user_pref("browser.newtabpage.enabled", false);
user_pref("browser.aboutwelcome.enabled", false);
user_pref("datareporting.policy.dataSubmissionEnabled", false);
user_pref("toolkit.telemetry.enabled", false);
user_pref("app.normandy.enabled", false);
user_pref("app.update.enabled", false);
user_pref("extensions.update.enabled", false);
user_pref("browser.download.folderList", 2);
"#;

const PROBE: &str = "document.readyState + ' ' + document.documentElement.innerHTML.length";

/// Promítne do HTML to, co ví jen živý prohlížeč: skryté prvky a stav formulářů.
const SNAPSHOT: &str = r#"(() => {
  for (const e of document.querySelectorAll('body *'))
    if (getComputedStyle(e).display === 'none' && e.localName !== 'option') e.setAttribute('hidden', '');
  for (const e of document.querySelectorAll('input')) {
    if (e.type === 'checkbox' || e.type === 'radio') e.toggleAttribute('checked', e.checked);
    else if (e.type !== 'file') e.setAttribute('value', e.value);
  }
  for (const e of document.querySelectorAll('textarea')) e.textContent = e.value;
  for (const e of document.querySelectorAll('option')) e.toggleAttribute('selected', e.selected);
  const nav = performance.getEntriesByType('navigation')[0];
  return JSON.stringify({
    url: location.href,
    status: (nav && nav.responseStatus) || 200,
    html: document.documentElement.outerHTML,
  });
})()"#;

type Reply = Box<dyn FnOnce(Result<Response, String>) + Send>;

struct Job {
    url: Url,
    cancel: Arc<AtomicBool>,
    reply: Reply,
}

/// Vlákno s Firefoxem. Při zahození Firefox ukončí a počká na úklid.
pub struct Worker {
    tx: Option<Sender<Job>>,
    thread: Option<JoinHandle<()>>,
}

impl Worker {
    pub fn new() -> Self {
        let (tx, rx) = channel();
        Self { tx: Some(tx), thread: Some(std::thread::spawn(move || work(rx))) }
    }

    pub fn load(&self, url: Url, cancel: Arc<AtomicBool>, reply: Reply) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(Job { url, cancel, reply });
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.tx = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn work(rx: Receiver<Job>) {
    let mut firefox: Option<Firefox> = None;
    loop {
        let job = match rx.recv_timeout(IDLE) {
            Ok(job) => job,
            Err(RecvTimeoutError::Timeout) => {
                firefox = None;
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => return,
        };
        if job.cancel.load(Ordering::Relaxed) {
            continue;
        }
        if firefox.as_mut().is_some_and(|f| !f.alive()) {
            firefox = None;
        }
        let result = match &mut firefox {
            Some(f) => f.load(&job.url, &job.cancel),
            None => Firefox::start(&job.cancel).and_then(|f| firefox.insert(f).load(&job.url, &job.cancel)),
        };
        (job.reply)(result);
    }
}

fn not_prepared(e: std::io::Error) -> String {
    (t().firefox.not_prepared)(&e)
}

/// Připraví složku s jednorázovým profilem.
fn create_profile() -> Result<PathBuf, String> {
    let dirs = storage::dirs().ok_or(t().storage.no_home)?;
    storage::remove_stale(dirs.cache_dir(), "firefox-");
    let profile = dirs.cache_dir().join(format!("firefox-{}", std::process::id()));
    let downloads = profile.join("downloads");
    std::fs::create_dir_all(&downloads).map_err(not_prepared)?;
    let dir = json!(downloads.to_string_lossy());
    let prefs = format!("{PREFS}user_pref(\"browser.download.dir\", {dir});\n");
    std::fs::write(profile.join("user.js"), prefs).map_err(not_prepared)?;
    Ok(profile)
}

fn connect(address: &str) -> Result<WebSocket<TcpStream>, String> {
    let fail = |e: String| (t().firefox.not_connected)(&e);
    let stream = TcpStream::connect(address).map_err(|e| fail(e.to_string()))?;
    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
    stream.set_read_timeout(Some(Duration::from_secs(10))).map_err(not_prepared)?;
    let (socket, _) = tungstenite::client(format!("ws://{address}/session"), stream).map_err(|e| fail(e.to_string()))?;
    // Krátké čekání při čtení, aby šlo načítání kdykoli zrušit.
    socket.get_ref().set_read_timeout(Some(TICK)).map_err(not_prepared)?;
    Ok(socket)
}

/// Proces s jednorázovým profilem. Při zahození se ukončí a profil se smaže.
struct Process {
    child: Child,
    leash: platform::Leash,
    profile: PathBuf,
}

impl Process {
    fn start(profile: PathBuf) -> Result<Self, String> {
        let mut command = Command::new(platform::firefox_program());
        command
            .args(["--headless", "--no-remote", "--remote-debugging-port=0", "--profile"])
            .arg(&profile)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        platform::isolate_firefox(&mut command, &profile).map_err(not_prepared)?;
        let mut child = command.spawn().map_err(|e| {
            let _ = std::fs::remove_dir_all(&profile);
            if e.kind() == ErrorKind::NotFound { t().firefox.not_installed.to_string() } else { not_prepared(e) }
        })?;
        match platform::Leash::new(&child) {
            Ok(leash) => Ok(Self { child, leash, profile }),
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = std::fs::remove_dir_all(&profile);
                Err(not_prepared(e))
            }
        }
    }

    /// Počká, až Firefox oznámí, na jaké adrese poslouchá.
    fn address(&mut self, cancel: &AtomicBool, deadline: Instant) -> Result<String, String> {
        // Výstup je nutné číst pořád, jinak by se Firefox zasekl na plné rouře.
        let stderr = self.child.stderr.take().ok_or(t().firefox.no_output)?;
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stderr).split(b'\n').map_while(Result::ok) {
                let line = String::from_utf8_lossy(&line);
                if let Some((_, address)) = line.split_once("WebDriver BiDi listening on ws://") {
                    let _ = tx.send(address.trim().to_string());
                }
            }
        });
        loop {
            match rx.recv_timeout(TICK) {
                Ok(address) => return Ok(address),
                Err(RecvTimeoutError::Disconnected) => return Err(t().firefox.not_started.into()),
                Err(RecvTimeoutError::Timeout) => check(cancel, deadline)?,
            }
        }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.child.kill();
        self.leash.kill();
        let _ = self.child.wait();
        // Procesy pro obsah stránek končí o chvilku později a ještě mohou zapisovat.
        for _ in 0..20 {
            match std::fs::remove_dir_all(&self.profile) {
                Err(e) if e.kind() != ErrorKind::NotFound => std::thread::sleep(TICK),
                _ => break,
            }
        }
    }
}

struct Firefox {
    socket: WebSocket<TcpStream>,
    process: Process,
    next_id: u64,
    broken: bool,
}

impl Firefox {
    fn start(cancel: &AtomicBool) -> Result<Self, String> {
        let mut process = Process::start(create_profile()?)?;
        let deadline = Instant::now() + START_TIMEOUT;
        let address = process.address(cancel, deadline)?;
        let mut firefox = Self { socket: connect(&address)?, process, next_id: 0, broken: false };
        let caps = json!({"capabilities": {"alwaysMatch": {"unhandledPromptBehavior": {"default": "dismiss"}}}});
        firefox.call("session.new", caps, cancel, deadline)?;
        Ok(firefox)
    }

    fn alive(&mut self) -> bool {
        !self.broken && matches!(self.process.child.try_wait(), Ok(None))
    }

    fn send(&mut self, method: &str, params: Value) -> Result<u64, String> {
        self.next_id += 1;
        let text = json!({"id": self.next_id, "method": method, "params": params}).to_string();
        self.socket.send(Message::text(text)).map_err(|e| {
            self.broken = true;
            (t().firefox.connection_failed)(&e)
        })?;
        Ok(self.next_id)
    }

    fn call(&mut self, method: &str, params: Value, cancel: &AtomicBool, deadline: Instant) -> Result<Value, String> {
        let id = self.send(method, params)?;
        loop {
            check(cancel, deadline)?;
            let message = match self.socket.read() {
                Ok(m) => m,
                Err(tungstenite::Error::Io(e)) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                    continue;
                }
                Err(e) => {
                    self.broken = true;
                    return Err((t().firefox.connection_failed)(&e));
                }
            };
            let Message::Text(text) = message else { continue };
            let Ok(mut value) = serde_json::from_str::<Value>(&text) else { continue };
            // Události a odpovědi na dřívější zrušené příkazy se přeskočí.
            if value["id"].as_u64() != Some(id) {
                continue;
            }
            if value["type"] == "error" {
                let reason = value["message"].as_str().or(value["error"].as_str()).unwrap_or(t().firefox.unknown_error);
                return Err(format!("Firefox: {}", reason.lines().next().unwrap_or("")));
            }
            return Ok(value["result"].take());
        }
    }

    fn load(&mut self, url: &Url, cancel: &AtomicBool) -> Result<Response, String> {
        let deadline = Instant::now() + LOAD_TIMEOUT;
        let tab = self.call("browsingContext.create", json!({"type": "tab"}), cancel, deadline)?;
        let context = tab["context"].as_str().ok_or(t().firefox.no_tab)?.to_string();
        let result = self.load_in(&context, url, cancel, deadline);
        // Panel se zavře i po chybě nebo zrušení. Na odpověď se nečeká.
        let _ = self.send("browsingContext.close", json!({"context": context}));
        result
    }

    fn load_in(&mut self, tab: &str, url: &Url, cancel: &AtomicBool, deadline: Instant) -> Result<Response, String> {
        let params = json!({"context": tab, "url": url.as_str(), "wait": "interactive"});
        self.call("browsingContext.navigate", params, cancel, deadline)?;

        // Hotovo je, když se délka stránky třikrát po sobě nezmění.
        let settled = (Instant::now() + SETTLE_TIMEOUT).min(deadline);
        let mut last = String::new();
        let mut stable = 0;
        while stable < 3 && Instant::now() < settled {
            // Chyba tu znamená, že stránka právě přechází jinam; zkusí se to znovu.
            let now = self.evaluate(tab, PROBE, cancel, settled).unwrap_or_default();
            check(cancel, deadline)?;
            stable = if now == last && now.starts_with("complete") { stable + 1 } else { 0 };
            last = now;
            std::thread::sleep(Duration::from_millis(300));
        }

        let text = self.evaluate(tab, SNAPSHOT, cancel, deadline)?;
        let snapshot: Value = serde_json::from_str(&text).map_err(|e| (t().firefox.invalid_answer)(&e))?;
        Ok(Response {
            url: snapshot["url"].as_str().and_then(|u| Url::parse(u).ok()).unwrap_or_else(|| url.clone()),
            status: snapshot["status"].as_u64().unwrap_or(200) as u16,
            html: snapshot["html"].as_str().unwrap_or("").to_string(),
            pdf: None,
        })
    }

    /// Spustí výraz odděleně od skriptů stránky, takže ho nemohou podvrhnout.
    fn evaluate(&mut self, tab: &str, code: &str, cancel: &AtomicBool, deadline: Instant) -> Result<String, String> {
        let params = json!({
            "expression": code,
            "target": {"context": tab, "sandbox": "pavouk"},
            "awaitPromise": false,
        });
        let result = self.call("script.evaluate", params, cancel, deadline)?;
        match result["result"]["value"].as_str() {
            Some(text) => Ok(text.to_string()),
            None => Err((t().firefox.script_failed)(&result["exceptionDetails"]["text"])),
        }
    }
}

fn check(cancel: &AtomicBool, deadline: Instant) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        Err(t().messages.loading_cancelled.into())
    } else if Instant::now() > deadline {
        Err(t().firefox.timeout.into())
    } else {
        Ok(())
    }
}
