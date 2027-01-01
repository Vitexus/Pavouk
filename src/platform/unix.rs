//! Linux a macOS.

use std::ffi::OsStr;
use std::fs::{DirBuilder, File, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// Příkaz, který otevře adresu ve výchozí aplikaci.
pub const OPENER: &str = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };

/// Otevře adresu nebo soubor ve výchozí aplikaci a nečeká na ni.
pub fn open(target: &OsStr) -> io::Result<()> {
    let mut child =
        Command::new(OPENER).arg(target).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// Jméno souboru, které si systém vyhrazuje pro zařízení. Je to potíž jen na Windows.
pub fn reserved_name(_: &str) -> bool {
    false
}

/// Otevře pro zápis prázdný soubor, který smí číst jen vlastník.
pub fn private_file(path: &Path) -> io::Result<File> {
    OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(path)
}

/// Otevře soubor pro zápis na konec. Číst ho smí jen vlastník.
pub fn private_append(path: &Path) -> io::Result<File> {
    OpenOptions::new().append(true).create(true).mode(0o600).open(path)
}

/// O kolik sekund byl v daném okamžiku (v sekundách od 1. 1. 1970 UTC) místní čas před světovým.
pub fn utc_offset(time: i64) -> i64 {
    // SAFETY: `tm` jsou jen čísla a ukazatel, nuly jsou pro ně platné. `localtime_r` nesahá na sdílenou paměť.
    unsafe {
        let mut parts: libc::tm = std::mem::zeroed();
        let time = time as libc::time_t;
        if libc::localtime_r(&time, &mut parts).is_null() { 0 } else { parts.tm_gmtoff }
    }
}

/// Pošle terminálu dotaz a vrátí, co odpověděl do textu `end` nebo do vypršení času. Terminál musí být v raw režimu.
pub fn ask_terminal(query: &str, end: &str, limit: Duration) -> String {
    let deadline = Instant::now() + limit;
    let mut answer = String::new();
    let mut out = io::stdout();
    if out.write_all(query.as_bytes()).and_then(|()| out.flush()).is_err() {
        return answer;
    }
    while !answer.contains(end) {
        let left = deadline.saturating_duration_since(Instant::now()).as_millis() as libc::c_int;
        let mut input = libc::pollfd { fd: libc::STDIN_FILENO, events: libc::POLLIN, revents: 0 };
        // SAFETY: předává se jediný platný záznam.
        if left == 0 || unsafe { libc::poll(&mut input, 1, left) } == 0 {
            break;
        }
        if input.revents & libc::POLLIN == 0 {
            // Čekání mohl přerušit signál, jinak je vstup zavřený.
            if input.revents != 0 {
                break;
            }
            continue;
        }
        let mut data = [0_u8; 64];
        // Přímo ze systému, protože `std` si čte dopředu a stisknuté klávesy by se ztratily.
        // SAFETY: zapisuje se nejvýš do celého pole.
        let count = unsafe { libc::read(libc::STDIN_FILENO, data.as_mut_ptr().cast(), data.len()) };
        if count <= 0 {
            break;
        }
        answer.extend(data[..count as usize].iter().map(|b| char::from(*b)));
    }
    answer
}

/// Vytvoří složku i s nadřazenými, dovnitř smí jen vlastník.
pub fn private_dir(path: &Path) -> io::Result<()> {
    DirBuilder::new().recursive(true).mode(0o700).create(path)
}

pub fn process_exists(pid: i32) -> bool {
    // SAFETY: signál 0 nic neposílá, jen ověří, že proces existuje.
    let sent = unsafe { libc::kill(pid, 0) } == 0;
    // EPERM znamená, že proces běží, ale patří někomu jinému.
    sent || io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

/// Po dobu práce s jiným programem v terminálu Pavouka neukončí Ctrl+C.
/// Dostane ho celá skupina procesů, ukončit má ale jen spuštěný program. Ten si obsluhu vrátí na výchozí.
pub fn ignoring_interrupt<T>(work: impl FnOnce() -> T) -> T {
    extern "C" fn ignore(_: libc::c_int) {}
    let handler = ignore as extern "C" fn(libc::c_int);
    let before = unsafe { libc::signal(libc::SIGINT, handler as libc::sighandler_t) };
    let result = work();
    if before != libc::SIG_ERR {
        unsafe { libc::signal(libc::SIGINT, before) };
    }
    result
}

/// Na macOS Firefox nebývá v PATH, proto se nejdřív hledá mezi aplikacemi.
pub fn firefox_program() -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        const APP: &str = "Applications/Firefox.app/Contents/MacOS/firefox";
        let home = directories::BaseDirs::new().map(|d| d.home_dir().join(APP));
        if let Some(path) = [Some(Path::new("/").join(APP)), home].into_iter().flatten().find(|p| p.exists()) {
            return path;
        }
    }
    PathBuf::from("firefox")
}

/// Oddělí Firefox od terminálu i od profilů uživatele. `profile` je jeho jednorázová složka.
#[cfg_attr(not(target_os = "macos"), allow(unused_variables))]
pub fn isolate_firefox(command: &mut Command, profile: &Path) -> io::Result<()> {
    command.process_group(0);
    // Firefox i s vlastním profilem čte profiles.ini uživatele. K datům jiných aplikací ale macOS
    // terminál bez povolení nepustí a Firefox by skončil, proto dostane jednorázový domov.
    #[cfg(target_os = "macos")]
    {
        let home = profile.join("home");
        std::fs::create_dir_all(home.join("Library/Application Support"))?;
        command.env("CFFIXED_USER_HOME", home);
    }
    // SAFETY: mezi fork a exec se volá jen prctl, což je bezpečné systémové volání.
    #[cfg(target_os = "linux")]
    unsafe {
        command.pre_exec(|| {
            // Firefox skončí, i když Pavouka zabije třeba zavření terminálu.
            if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) == -1 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
    Ok(())
}

/// Drží procesy, které Firefox spustí. Tady stačí ukončit ten hlavní.
pub struct Leash;

impl Leash {
    pub fn new(_: &Child) -> io::Result<Self> {
        Ok(Self)
    }

    pub fn kill(&self) {}
}
