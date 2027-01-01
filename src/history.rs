//! Trvalá historie v textovém souboru: na každém řádku čas návštěvy, adresa a název oddělené tabulátory.

use std::collections::HashSet;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use url::Url;

use crate::pages::escape;
use crate::platform;
use crate::storage;
use crate::texts::t;

pub const DAY: i64 = 24 * 60 * 60;
/// Kolik návštěv ukáže jedna stránka s historií. Rozvrhnout jich najednou desetitisíce by trvalo.
const PER_PAGE: usize = 1000;

/// Jak dlouho se historie uchovává.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Keep {
    Year,
    Month,
    /// Nic nového se neukládá. To, co už v historii je, zůstane.
    Off,
    Forever,
}

impl Keep {
    /// Pořadí v nabídce nastavení.
    pub const ALL: [Self; 4] = [Self::Year, Self::Month, Self::Off, Self::Forever];

    fn days(self) -> Option<i64> {
        match self {
            Self::Year => Some(365),
            Self::Month => Some(31),
            Self::Off | Self::Forever => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Visit {
    /// Počet sekund od 1. 1. 1970 UTC.
    pub time: i64,
    pub url: String,
    pub title: String,
}

/// Den v kalendáři. Dny v týdnu se počítají od pondělí a stejně jako měsíce od nuly.
pub struct Date {
    pub weekday: usize,
    pub day: i64,
    pub month: usize,
    pub year: i64,
}

/// Podle délky a času změny se pozná, že do souboru zapsal jiný Pavouk.
type Stamp = Option<(u64, SystemTime)>;

pub struct History {
    path: Option<PathBuf>,
    pub keep: Keep,
    /// Od nejstarší.
    visits: Vec<Visit>,
    stamp: Stamp,
}

impl History {
    /// Načte historii z disku a zahodí z ní, co je starší než `keep`. Druhá hodnota je případné varování pro uživatele.
    pub fn load(path: Option<PathBuf>, keep: Keep) -> (Self, Option<String>) {
        let mut history = Self { path, keep, visits: Vec::new(), stamp: None };
        let warning = match history.read() {
            Ok(()) => history.forget_old(now()).err().map(|e| (t().history.not_saved)(&e)),
            Err(e) => Some((t().history.not_loaded)(&e)),
        };
        (history, warning)
    }

    fn read(&mut self) -> io::Result<()> {
        let Some(path) = &self.path else { return Ok(()) };
        // Razítko se bere před čtením, aby se případný zápis mezi tím příště poznal.
        let stamp = stamp(path);
        self.visits = match std::fs::read(path) {
            Ok(data) => parse(&String::from_utf8_lossy(&data)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(e),
        };
        self.stamp = stamp;
        Ok(())
    }

    fn forget_old(&mut self, now: i64) -> io::Result<()> {
        let (Some(path), Some(days)) = (self.path.clone(), self.keep.days()) else { return Ok(()) };
        let oldest = now - days * DAY;
        if self.visits.first().is_none_or(|v| v.time >= oldest) {
            return Ok(());
        }
        let _lock = storage::lock(&path)?;
        self.read()?;
        self.visits.retain(|v| v.time >= oldest);
        storage::replace(&path, self.visits.iter().map(line).collect::<String>().as_bytes())?;
        self.stamp = stamp(&path);
        Ok(())
    }

    /// Načte, co mezitím zapsali jiní spuštění Pavouci. Když to nejde, zůstane to, co je v paměti.
    pub fn refresh(&mut self) {
        if self.path.as_deref().is_some_and(|path| stamp(path) != self.stamp) {
            let _ = self.read();
        }
    }

    /// Od nejstarší.
    pub fn visits(&self) -> &[Visit] {
        &self.visits
    }

    pub fn add(&mut self, url: &str, title: &str) -> io::Result<()> {
        self.add_at(now(), url, title)
    }

    fn add_at(&mut self, time: i64, url: &str, title: &str) -> io::Result<()> {
        if self.keep == Keep::Off {
            return Ok(());
        }
        // Tabulátor nebo konec řádku v názvu by rozbil soubor.
        let title = title.split(|c: char| c.is_whitespace() || c.is_control()).filter(|w| !w.is_empty());
        let visit = Visit { time, url: url.to_string(), title: title.collect::<Vec<_>>().join(" ") };
        if let Some(path) = self.path.clone() {
            let _lock = storage::lock(&path)?;
            self.refresh();
            platform::private_append(&path)?.write_all(line(&visit).as_bytes())?;
            self.stamp = stamp(&path);
        }
        self.visits.push(visit);
        Ok(())
    }

    pub fn clear(&mut self) -> io::Result<()> {
        if let Some(path) = &self.path {
            let _lock = storage::lock(path)?;
            match std::fs::remove_file(path) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
                _ => {}
            }
        }
        self.visits.clear();
        self.stamp = None;
        Ok(())
    }

    /// Obsah stránky `about:history`. Za otazníkem v adrese může být pořadí další části.
    pub fn html(&self, query: Option<&str>) -> String {
        self.html_at(now(), query)
    }

    fn html_at(&self, now: i64, query: Option<&str>) -> String {
        let texts = &t().history;
        let mut html = format!("<title>{title}</title><h1>{title}</h1>", title = texts.title);
        if self.keep == Keep::Off {
            html += &format!("<p>{}</p>", texts.off);
        }
        if self.visits.is_empty() {
            return html + &format!("<p>{}</p>", texts.empty);
        }
        let part = query.and_then(|q| q.parse::<usize>().ok()).unwrap_or(1).max(1);
        let days = self.by_days();
        let shown = days.iter().skip((part - 1).saturating_mul(PER_PAGE)).take(PER_PAGE);
        let (today, _) = local(now);
        let mut current = None;
        for &(day, minute, visit) in shown {
            if current != Some(day) {
                let end = if current.is_some() { "</ul>" } else { "" };
                html += &format!("{end}<h2>{}</h2><ul>", name(day, today));
                current = Some(day);
            }
            let title = if visit.title.is_empty() { &visit.url } else { &visit.title };
            let url = Url::parse(&visit.url).ok();
            let host = url.as_ref().and_then(Url::host_str).map(|h| h.strip_prefix("www.").unwrap_or(h));
            let host = host.map_or_else(String::new, |h| format!(" <x-right>{}</x-right>", escape(h)));
            html += &format!(
                "<li>{}:{:02} <a href=\"{}\">{}</a>{host}</li>",
                minute / 60,
                minute % 60,
                escape(&visit.url),
                escape(title),
            );
        }
        if current.is_some() {
            html += "</ul>";
        }
        let link = |part: usize, text: &str| format!("<a href='about:history?{part}'>{text}</a> &nbsp; ");
        let newer = (part > 1).then(|| link(part - 1, texts.newer));
        let older = (part.saturating_mul(PER_PAGE) < days.len()).then(|| link(part + 1, texts.older));
        html + &format!("<p>{}{}</p>", newer.unwrap_or_default(), older.unwrap_or_default())
    }

    /// Den, minuta v něm a návštěva od nejnovější. Stránka otevřená víckrát za den je tu jen jednou.
    fn by_days(&self) -> Vec<(i64, i64, &Visit)> {
        let mut seen = HashSet::new();
        let all = self.visits.iter().rev().map(|v| (local(v.time), v));
        all.filter(|((day, _), v)| seen.insert((*day, v.url.as_str()))).map(|((day, minute), v)| (day, minute, v)).collect()
    }
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// Kolikátý den od 1. 1. 1970 a kolikátá minuta dne to je v místním čase.
pub fn local(time: i64) -> (i64, i64) {
    let time = time.saturating_add(platform::utc_offset(time));
    (time.div_euclid(DAY), time.rem_euclid(DAY) / 60)
}

fn name(day: i64, today: i64) -> String {
    match today - day {
        0 => t().history.today.into(),
        1 => t().history.yesterday.into(),
        _ => (t().history.date)(&date(day)),
    }
}

/// Datum podle počtu dní od 1. 1. 1970.
pub fn date(days: i64) -> Date {
    // Rok se počítá od března, aby přestupný den vyšel na jeho konec. Čtyři století mají vždy stejně dní.
    let shifted = days + 719_468;
    let (era, day) = (shifted.div_euclid(146_097), shifted.rem_euclid(146_097));
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    Date {
        weekday: (days + 3).rem_euclid(7) as usize,
        day: day - (153 * month + 2) / 5 + 1,
        month: ((month + 2) % 12) as usize,
        year: year + era * 400 + i64::from(month >= 10),
    }
}

/// Počet dní od 1. 1. 1970. Opak `date`, měsíce se ale počítají od jedné. `None`, když takové datum být nemůže.
pub fn days(year: i64, month: i64, day: i64) -> Option<i64> {
    if !(1..=9999).contains(&year) || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let year = if month < 3 { year - 1 } else { year };
    let (era, year) = (year.div_euclid(400), year.rem_euclid(400));
    let day = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    Some(era * 146_097 + year * 365 + year / 4 - year / 100 + day - 719_468)
}

fn stamp(path: &Path) -> Stamp {
    let file = std::fs::metadata(path).ok()?;
    Some((file.len(), file.modified().ok()?))
}

fn line(visit: &Visit) -> String {
    format!("{}\t{}\t{}\n", visit.time, visit.url, visit.title)
}

/// Řádky, které nedávají smysl, se přeskočí.
fn parse(text: &str) -> Vec<Visit> {
    let visit = |line: &str| {
        let mut parts = line.splitn(3, '\t');
        let (time, url) = (parts.next()?.parse().ok()?, parts.next()?);
        let known = ["https://", "http://", "file://"].iter().any(|scheme| url.starts_with(scheme));
        known.then(|| Visit { time, url: url.to_string(), title: parts.next().unwrap_or("").to_string() })
    };
    let mut visits: Vec<Visit> = text.lines().filter_map(visit).collect();
    visits.sort_by_key(|v| v.time);
    visits
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("pavouk-test-history-{name}-{}", std::process::id()))
    }

    fn urls(history: &History) -> Vec<&str> {
        history.visits().iter().map(|v| v.url.as_str()).collect()
    }

    #[test]
    fn history_survives_other_instances_and_damage() {
        let dir = temp("file");
        let path = dir.join("history.tsv");
        let load = |keep| {
            let (history, warning) = History::load(Some(path.clone()), keep);
            assert_eq!(warning, None);
            history
        };
        let (mut a, mut b) = (load(Keep::Year), load(Keep::Year));
        a.add("https://a.cz/", "A\tž\n B").unwrap();
        b.add("https://b.cz/", "").unwrap();
        a.refresh();
        assert_eq!((urls(&a), urls(&b)), (vec!["https://a.cz/", "https://b.cz/"], vec!["https://a.cz/", "https://b.cz/"]));
        assert_eq!(a.visits()[0].title, "A ž B");
        #[cfg(unix)]
        assert_eq!(std::os::unix::fs::PermissionsExt::mode(&path.metadata().unwrap().permissions()) & 0o777, 0o600);

        // Z poškozeného souboru zůstane, co jde přečíst.
        let mut data = std::fs::read(&path).unwrap();
        data.extend(b"nesmysl\n5\n5\tjavascript:x\tx\n\n5\thttps://c.cz/\t\xe1\n");
        std::fs::write(&path, data).unwrap();
        let mut c = load(Keep::Forever);
        assert_eq!(urls(&c), ["https://c.cz/", "https://a.cz/", "https://b.cz/"]);

        // Vypnutá historie nic nepřidá, ale ani neztratí.
        c.keep = Keep::Off;
        c.add("https://d.cz/", "D").unwrap();
        assert_eq!(load(Keep::Off).visits().len(), 3);
        assert_eq!(urls(&load(Keep::Year)), ["https://a.cz/", "https://b.cz/"]);
        assert_eq!(load(Keep::Forever).visits().len(), 2, "staré záznamy zmizely i ze souboru");

        c.clear().unwrap();
        c.clear().unwrap();
        a.refresh();
        assert!(a.visits().is_empty() && c.visits().is_empty() && !path.exists());
        a.add("https://e.cz/", "E").unwrap();
        assert_eq!(urls(&load(Keep::Year)), ["https://e.cz/"]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn forgets_by_age() {
        let dir = temp("age");
        let path = dir.join("history.tsv");
        let now = 2_000_000_000;
        for (keep, left) in [(Keep::Forever, 3), (Keep::Off, 3), (Keep::Year, 2), (Keep::Month, 1)] {
            let (mut history, _) = History::load(Some(path.clone()), Keep::Forever);
            for days in [400, 40, 4] {
                history.add_at(now - days * DAY, "https://a.cz/", "").unwrap();
            }
            history.keep = keep;
            history.forget_old(now).unwrap();
            assert_eq!(history.visits().len(), left, "{keep:?}");
            history.clear().unwrap();
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn counts_dates() {
        let check = |days| {
            let d = date(days);
            (d.weekday, d.day, d.month + 1, d.year)
        };
        assert_eq!(check(0), (3, 1, 1, 1970));
        assert_eq!(check(-1), (2, 31, 12, 1969));
        assert_eq!(check(11_016), (1, 29, 2, 2000));
        assert_eq!(check(11_017), (2, 1, 3, 2000));
        assert_eq!(check(20_818), (3, 31, 12, 2026));
        assert_eq!(check(20_819), (4, 1, 1, 2027));
    }

    #[test]
    fn page_groups_visits_by_days() {
        let (mut history, _) = History::load(None, Keep::Year);
        assert!(history.html(None).contains("Zatím"));
        // Poledne místního času, ať den nezávisí na časovém pásmu.
        let noon = |days: i64| 20_818 * DAY + DAY / 2 - days * DAY;
        let time = |days| noon(days) - platform::utc_offset(noon(days));
        for (days, url, title) in [(9, "https://a.cz/", "A"), (1, "https://a.cz/", "A"), (0, "https://a.cz/", "A"), (0, "https://www.b.cz/?x&y", "<B>"), (0, "https://a.cz/", "A")] {
            history.add_at(time(days), url, title).unwrap();
        }
        let html = history.html_at(time(0), None);
        let headings: Vec<_> = html.split("<h2>").skip(1).map(|part| part.split('<').next().unwrap()).collect();
        assert_eq!(headings, ["Dnes", "Včera", "Úterý 22. prosince 2026"]);
        assert_eq!(html.matches("<li>").count(), 4, "stejná adresa je v jednom dni jen jednou");
        assert!(html.contains("<li>12:00 <a href=\"https://www.b.cz/?x&amp;y\">&lt;B&gt;</a> <x-right>b.cz</x-right>"), "{html}");
        assert!(!html.contains("about:history"));

        for n in 0..PER_PAGE {
            history.add_at(time(0), &format!("https://c.cz/{n}"), "").unwrap();
        }
        let page = |query| history.html_at(time(0), query);
        let (first, second) = (page(None), page(Some("2")));
        assert_eq!((first.matches("<li>").count(), second.matches("<li>").count()), (PER_PAGE, 4));
        assert!(first.contains("about:history?2") && second.contains("about:history?1") && !second.contains("about:history?3"));
        for query in ["99", "0", "x"] {
            assert!(page(Some(query)).contains("about:history?"), "{query}");
        }
    }
}
