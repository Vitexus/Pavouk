//! Windows.

use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{
    ERROR_ACCESS_DENIED, FILETIME, GetLastError, GlobalFree, SYSTEMTIME, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::System::Console::{
    CTRL_BREAK_EVENT, CTRL_C_EVENT, INPUT_RECORD, KEY_EVENT, ReadConsoleInputW, SetConsoleCtrlHandler,
};
use windows_sys::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectExtendedLimitInformation, SetInformationJobObject, TerminateJobObject,
};
use windows_sys::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows_sys::Win32::System::Ole::CF_UNICODETEXT;
use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};
use windows_sys::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTimeEx};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows_sys::core::BOOL;

/// Funkce systému, která otevře adresu ve výchozí aplikaci.
pub const OPENER: &str = "ShellExecute";

/// Otevře adresu nebo soubor ve výchozí aplikaci a nečeká na ni.
pub fn open(target: &OsStr) -> io::Result<()> {
    let (verb, target) = (wide("open".as_ref()), wide(target));
    // SAFETY: oba texty končí nulou a platí po celou dobu volání.
    let result = unsafe { ShellExecuteW(null_mut(), verb.as_ptr(), target.as_ptr(), null(), null(), SW_SHOWNORMAL) };
    // Čísla do 32 jsou chyby.
    if result as isize > 32 { Ok(()) } else { Err(io::Error::last_os_error()) }
}

/// Text pro systém, ukončený nulou.
fn wide(text: &OsStr) -> Vec<u16> {
    text.encode_wide().chain([0]).collect()
}

/// Jméno souboru, které si systém vyhrazuje pro zařízení, třeba `nul` nebo `com1.txt`.
pub fn reserved_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or("").trim_end().to_ascii_lowercase();
    let port = |prefix| stem.strip_prefix(prefix).is_some_and(|n| matches!(n.as_bytes(), [b'1'..=b'9']));
    matches!(stem.as_str(), "con" | "prn" | "aux" | "nul") || port("com") || port("lpt")
}

/// Otevře pro zápis prázdný soubor. Ve složce uživatele ho smí číst jen on a správce, práva se dědí.
pub fn private_file(path: &Path) -> io::Result<File> {
    OpenOptions::new().write(true).create(true).truncate(true).open(path)
}

/// Otevře soubor pro zápis na konec. Práva se dědí ze složky uživatele.
pub fn private_append(path: &Path) -> io::Result<File> {
    OpenOptions::new().append(true).create(true).open(path)
}

/// Vytvoří složku i s nadřazenými. Práva se dědí ze složky uživatele.
pub fn private_dir(path: &Path) -> io::Result<()> {
    fs::create_dir_all(path)
}

/// O kolik sekund byl v daném okamžiku (v sekundách od 1. 1. 1970 UTC) místní čas před světovým.
pub fn utc_offset(time: i64) -> i64 {
    /// Systém počítá stovky nanosekund od roku 1601.
    const SECOND: i64 = 10_000_000;
    const EPOCH: i64 = 11_644_473_600;
    let Some(ticks) = time.checked_add(EPOCH).and_then(|t| t.checked_mul(SECOND)).filter(|t| *t >= 0) else { return 0 };
    let time = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let (mut utc, mut local) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    let mut shifted = FILETIME::default();
    // SAFETY: všechny ukazatele vedou na platné proměnné. Bez zadaného pásma se vezme to nastavené v systému.
    let converted = unsafe {
        FileTimeToSystemTime(&time, &mut utc) != 0
            && SystemTimeToTzSpecificLocalTimeEx(null(), &utc, &mut local) != 0
            && SystemTimeToFileTime(&local, &mut shifted) != 0
    };
    let shifted = i64::from(shifted.dwHighDateTime) << 32 | i64::from(shifted.dwLowDateTime);
    // Převod zahazuje zlomky milisekund, celé sekundy ale zůstanou přesné.
    if converted { (shifted - ticks) / SECOND } else { 0 }
}

/// Pošle terminálu dotaz a vrátí, co odpověděl do textu `end` nebo do vypršení času. Terminál musí být v raw režimu.
pub fn ask_terminal(query: &str, end: &str, limit: Duration) -> String {
    let deadline = Instant::now() + limit;
    let mut answer = String::new();
    let Ok(input) = OpenOptions::new().read(true).write(true).open("CONIN$") else { return answer };
    let mut out = io::stdout();
    if out.write_all(query.as_bytes()).and_then(|()| out.flush()).is_err() {
        return answer;
    }
    while !answer.contains(end) {
        let left = deadline.saturating_duration_since(Instant::now()).as_millis() as u32;
        // SAFETY: `input` je otevřený po celou dobu čekání.
        if left == 0 || unsafe { WaitForSingleObject(input.as_raw_handle(), left) } != WAIT_OBJECT_0 {
            break;
        }
        // Odpověď přichází jako stisknuté klávesy. Čte se po jedné události, aby se ty další neztratily.
        let (mut record, mut count) = (INPUT_RECORD::default(), 0);
        // SAFETY: zapíše se nejvýš jeden záznam.
        if unsafe { ReadConsoleInputW(input.as_raw_handle(), &mut record, 1, &mut count) } == 0 || count == 0 {
            break;
        }
        if u32::from(record.EventType) != KEY_EVENT {
            continue;
        }
        // SAFETY: druh události říká, že je platná tahle část.
        let (down, unit) = unsafe { (record.Event.KeyEvent.bKeyDown, record.Event.KeyEvent.uChar.UnicodeChar) };
        if down != 0 && unit != 0 {
            answer.extend(char::from_u32(unit.into()));
        }
    }
    answer
}

pub fn process_exists(pid: i32) -> bool {
    // SAFETY: proces se jen otevře pro čekání a hned zase zavře.
    unsafe {
        let process = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid as u32);
        if process.is_null() {
            // Proces běží, ale patří někomu jinému.
            return GetLastError() == ERROR_ACCESS_DENIED;
        }
        let process = OwnedHandle::from_raw_handle(process);
        // Ukončený proces systém zná, dokud ho má někdo otevřený.
        WaitForSingleObject(process.as_raw_handle(), 0) == WAIT_TIMEOUT
    }
}

/// Po dobu práce s jiným programem v terminálu Pavouka neukončí Ctrl+C.
/// Dostanou ho všechny programy v terminálu, ukončit má ale jen ten spuštěný. Obsluha se na něj nedědí.
pub fn ignoring_interrupt<T>(work: impl FnOnce() -> T) -> T {
    unsafe extern "system" fn ignore(event: u32) -> BOOL {
        matches!(event, CTRL_C_EVENT | CTRL_BREAK_EVENT).into()
    }
    // SAFETY: obsluha nesahá na žádná data.
    unsafe { SetConsoleCtrlHandler(Some(ignore), 1) };
    let result = work();
    unsafe { SetConsoleCtrlHandler(Some(ignore), 0) };
    result
}

/// Firefox nebývá v PATH, proto se nejdřív hledá tam, kam se instaluje.
pub fn firefox_program() -> PathBuf {
    let folders = ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"].into_iter().filter_map(std::env::var_os);
    let mut programs = folders.map(|folder| Path::new(&folder).join(r"Mozilla Firefox\firefox.exe"));
    programs.find(|program| program.is_file()).unwrap_or_else(|| "firefox".into())
}

/// Firefox je okenní program, takže s terminálem nic společného nemá.
pub fn isolate_firefox(_: &mut Command, _: &Path) -> io::Result<()> {
    Ok(())
}

/// Drží Firefox i všechny procesy, které spustí. Když Pavouk skončí, třeba i násilně, systém je ukončí s ním.
pub struct Leash(OwnedHandle);

impl Leash {
    pub fn new(child: &Child) -> io::Result<Self> {
        // SAFETY: úloha se vytvoří bez jména a hned dostane vlastníka, který ji zavře.
        let job = unsafe {
            let job = CreateJobObjectW(null(), null());
            if job.is_null() {
                return Err(io::Error::last_os_error());
            }
            OwnedHandle::from_raw_handle(job)
        };
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let size = size_of_val(&limits) as u32;
        // SAFETY: předává se platná struktura i s velikostí a dva otevřené objekty.
        let held = unsafe {
            SetInformationJobObject(job.as_raw_handle(), JobObjectExtendedLimitInformation, (&raw const limits).cast(), size) != 0
                && AssignProcessToJobObject(job.as_raw_handle(), child.as_raw_handle()) != 0
        };
        if held { Ok(Self(job)) } else { Err(io::Error::last_os_error()) }
    }

    pub fn kill(&self) {
        // SAFETY: úloha je otevřená, dokud existuje `self`.
        unsafe { TerminateJobObject(self.0.as_raw_handle(), 1) };
    }
}

/// Zkopíruje text do schránky systému.
pub fn set_clipboard(text: &str) -> io::Result<()> {
    let text = wide(text.as_ref());
    // Schránku může mít zrovna otevřenou jiný program.
    let mut tries = 10;
    // SAFETY: schránka se otevírá bez okna a na konci se zase zavře.
    while unsafe { OpenClipboard(null_mut()) } == 0 {
        tries -= 1;
        if tries == 0 {
            return Err(io::Error::last_os_error());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    // SAFETY: kopíruje se přesně tolik znaků, kolik se zabralo. Paměť po úspěchu patří systému, jinak se uvolní.
    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, size_of_val(text.as_slice()));
        let target = if memory.is_null() { null_mut() } else { GlobalLock(memory) };
        let mut done = false;
        if !target.is_null() {
            target.cast::<u16>().copy_from_nonoverlapping(text.as_ptr(), text.len());
            GlobalUnlock(memory);
            done = EmptyClipboard() != 0 && !SetClipboardData(CF_UNICODETEXT.into(), memory).is_null();
        }
        let result = if done { Ok(()) } else { Err(io::Error::last_os_error()) };
        if !done && !memory.is_null() {
            GlobalFree(memory);
        }
        CloseClipboard();
        result
    }
}

#[cfg(test)]
mod tests {
    use std::process::Stdio;

    use super::*;
    use crate::platform::find_program;

    #[test]
    fn recognizes_reserved_names() {
        for name in ["CON", "nul.txt", "com1", "LPT9.tar.gz", "aux .c"] {
            assert!(reserved_name(name), "{name}");
        }
        for name in ["", "console", "com", "com0", "com10", "a.con", "nulový.txt"] {
            assert!(!reserved_name(name), "{name}");
        }
    }

    #[test]
    fn local_time_is_close_to_utc() {
        for time in [0, 1_700_000_000, 1_720_000_000] {
            let offset = utc_offset(time);
            assert!(offset.abs() <= 14 * 3600 && offset % 900 == 0, "{offset}");
        }
        assert_eq!((utc_offset(i64::MAX), utc_offset(i64::MIN)), (0, 0));
    }

    #[test]
    fn finds_programs() {
        assert!(find_program("cmd").is_some_and(|path| path.is_file()));
        assert_eq!(find_program("pavouk-takovy-program-neni"), None);
    }

    #[test]
    fn leash_ends_processes() {
        // Příkazový řádek spustí další proces a čeká na něj, podobně jako Firefox.
        let start = || {
            let child = Command::new("cmd").args(["/c", "ping -n 60 127.0.0.1"]).stdout(Stdio::null()).spawn().unwrap();
            let leash = Leash::new(&child).unwrap();
            (child, leash)
        };
        let begin = Instant::now();
        let (mut killed, leash) = start();
        assert!(process_exists(killed.id() as i32));
        leash.kill();
        killed.wait().unwrap();
        assert!(!process_exists(killed.id() as i32));
        // Totéž se stane, když Pavouk skončí a systém úlohu zavře.
        let (mut orphan, leash) = start();
        drop(leash);
        orphan.wait().unwrap();
        assert!(begin.elapsed() < Duration::from_secs(20));
    }
}
