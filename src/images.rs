//! Stahování, dekódování a příprava obrázků pro terminál.
//!
//! Vše náročné běží ve vláknech na pozadí; rozhraní si jen vyzvedává hotové výsledky.

use std::cell::Cell;
use std::collections::{HashMap, hash_map};
use std::io::Cursor;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

use image::imageops::{self, FilterType};
use image::{DynamicImage, ImageReader, Limits, Rgba, RgbaImage};
use ratatui::layout::Size;
use ratatui_image::Resize;
use ratatui_image::picker::{Picker, ProtocolType};
use ratatui_image::sliced::SlicedProtocol;
use url::Url;

use crate::drawing;
use crate::net;
use crate::page::Page;
use crate::theme::{self, Rgb};

/// Nejvyšší výška obrázku v řádcích.
pub const MAX_ROWS: usize = 20;
/// Menší obrázky (v bodech) jsou ikony a ozdoby; místo nich zůstává popisek.
const MIN_WIDTH: u32 = 48;
const MIN_HEIGHT: u32 = 32;
const MAX_STORED_WIDTH: u32 = 1600;
const MAX_CACHE: usize = 48 * 1024 * 1024;
const MAX_PER_PAGE: usize = 80;
const FETCHERS: usize = 3;
/// Kreslení SVG se zanořuje a při přetečení zásobníku by spadl celý program.
pub const FETCHER_STACK: usize = 16 * 1024 * 1024;

/// Stav obrázku z pohledu rozvržení stránky.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Known {
    /// Ještě se nestahoval.
    Unknown,
    /// Stahuje se, nejde zobrazit, nebo je to jen ikona.
    Missing,
    /// Původní rozměry v bodech.
    Ready(u32, u32),
}

/// Jak se mají obrázky ukazovat. Pořadí odpovídá možnostem v nastavení.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Show {
    /// Tak dobře, jak terminál umí.
    Best,
    /// Složené ze znaků i tam, kde terminál umí víc.
    Text,
    Nothing,
}

impl Show {
    pub const ALL: [Self; 3] = [Self::Best, Self::Text, Self::Nothing];
}

/// Podoba obrázku pro terminál: velikost ve znacích, jestli je ze znaků i složený a pozadí pro průhledná místa.
type Form = ((u16, u16), bool, Option<Rgb>);

/// Co potřebuje vědět vykreslování stránky.
pub struct Sizes<'a> {
    /// Rozměry znaku v bodech.
    pub font: (u32, u32),
    pub lookup: &'a dyn Fn(&Url) -> Known,
}

impl Sizes<'_> {
    /// Velikost ve znacích; obrázek se jen zmenšuje. `declared` je šířka uvedená v HTML.
    pub fn fit(&self, (w, h): (u32, u32), declared: Option<u32>, avail: usize) -> (usize, usize) {
        let (fw, fh) = (self.font.0 as f64, self.font.1 as f64);
        let (w, h) = (w as f64, h as f64);
        let scale = [
            1.0,
            declared.map_or(1.0, |d| d as f64 / w),
            avail as f64 * fw / w,
            MAX_ROWS as f64 * fh / h,
        ]
        .into_iter()
        .fold(f64::INFINITY, f64::min);
        let cells = |px: f64, cell: f64| ((px * scale / cell).ceil() as usize).max(1);
        (cells(w, fw).min(avail), cells(h, fh).min(MAX_ROWS))
    }
}

pub fn too_small(w: Option<u32>, h: Option<u32>) -> bool {
    w.is_some_and(|w| w < MIN_WIDTH) || h.is_some_and(|h| h < MIN_HEIGHT)
}

struct Picture {
    natural: (u32, u32),
    data: Arc<DynamicImage>,
    outline: Option<Outline>,
    /// Připravené podoby. `None` se právě připravuje nebo selhala.
    encoded: HashMap<Form, Option<SlicedProtocol>>,
    used: Cell<u64>,
}

impl Picture {
    fn bytes(&self) -> usize {
        self.data.as_bytes().len()
    }
}

enum Entry {
    Loading,
    Failed,
    Ready(Picture),
}

struct Fetch {
    url: Url,
    /// Kresba ze stránky, která se nemusí stahovat.
    source: Option<Arc<str>>,
    referer: Option<String>,
    /// Patří obrázek ke stránce? Cizí servery nedostanou cookies, aby přes ně nešlo sledovat.
    own: bool,
    page: u64,
}

struct Encode {
    url: Url,
    form: Form,
    data: Arc<DynamicImage>,
}

struct Decoded {
    natural: (u32, u32),
    data: DynamicImage,
    outline: Option<Outline>,
}

enum Done {
    Fetched(Url, Option<Decoded>),
    Encoded(Url, Form, Option<Box<SlicedProtocol>>),
}

pub struct Store {
    picker: Picker,
    entries: HashMap<Url, Entry>,
    fetch: Sender<Fetch>,
    encode: Sender<Encode>,
    done: Receiver<Done>,
    /// Pořadí stránky. Vlákna podle něj zahodí frontu z už opuštěné stránky.
    page: Arc<AtomicU64>,
    requested: usize,
    waiting: usize,
    /// Zvýší se, když se změní něco, co ovlivňuje rozvržení.
    pub version: u64,
    pub show: Show,
    /// Vlastní pozadí stránky, když se nekreslí na pozadí terminálu.
    pub background: Option<Rgb>,
    /// Pozadí terminálu, pokud ho prozradil.
    pub terminal: Option<Rgb>,
}

impl Store {
    pub fn new(picker: Picker, agent: ureq::Agent) -> Self {
        let (fetch, fetch_rx) = channel::<Fetch>();
        let (encode, encode_rx) = channel::<Encode>();
        let (done_tx, done) = channel();
        let page = Arc::new(AtomicU64::new(0));
        let fetch_rx = Arc::new(Mutex::new(fetch_rx));
        let max_height = MAX_ROWS as u32 * font(&picker).1;
        let stranger = net::agent();
        for _ in 0..FETCHERS {
            let (rx, tx, page, agent) = (fetch_rx.clone(), done_tx.clone(), page.clone(), agent.clone());
            let stranger = stranger.clone();
            let work = move || {
                loop {
                    let Ok(Ok(job)) = rx.lock().map(|rx| rx.recv()) else { return };
                    if job.page != page.load(Ordering::Relaxed) {
                        continue;
                    }
                    let agent = if job.own { &agent } else { &stranger };
                    let bytes = match job.source {
                        Some(source) => Some(source.as_bytes().to_vec()),
                        None => net::fetch_image(agent, &job.url, job.referer.as_deref()),
                    };
                    let picture = bytes.and_then(|bytes| guard(|| decode(&bytes, max_height)));
                    if tx.send(Done::Fetched(job.url, picture)).is_err() {
                        return;
                    }
                }
            };
            // Bez vlákna zůstanou místo obrázků popisky.
            let _ = std::thread::Builder::new().stack_size(FETCHER_STACK).spawn(work);
        }
        let (mut best, mut text) = (picker.clone(), picker.clone());
        text.set_protocol_type(ProtocolType::Halfblocks);
        std::thread::spawn(move || {
            for job in encode_rx {
                let ((width, height), as_text, background) = job.form;
                let size = Size::new(width, height);
                let worker = if as_text { &mut text } else { &mut best };
                worker.set_background_color(background.map(opaque));
                let resize = Resize::Fit(Some(FilterType::Triangle));
                let ready =
                    guard(|| SlicedProtocol::new_with_resize(worker, flatten(&job.data, background), size, resize).ok());
                let _ = done_tx.send(Done::Encoded(job.url, job.form, ready.map(Box::new)));
            }
        });
        Self {
            picker,
            entries: HashMap::new(),
            fetch,
            encode,
            done,
            page,
            requested: 0,
            waiting: 0,
            version: 0,
            show: Show::Best,
            background: None,
            terminal: None,
        }
    }

    /// Co terminál umí nejlepšího, bez ohledu na `show`.
    pub fn protocol_type(&self) -> ProtocolType {
        self.picker.protocol_type()
    }

    pub fn tmux(&self) -> bool {
        self.picker.tmux_detected()
    }

    pub fn font(&self) -> (u32, u32) {
        font(&self.picker)
    }

    pub fn known(&self, url: &Url) -> Known {
        match self.entries.get(url) {
            None => Known::Unknown,
            Some(Entry::Ready(p)) => {
                p.used.set(self.page.load(Ordering::Relaxed));
                Known::Ready(p.natural.0, p.natural.1)
            }
            Some(_) => Known::Missing,
        }
    }

    /// Přechod na jinou stránku: zruší čekající stahování a uvolní nejdéle nepoužité obrázky.
    pub fn new_page(&mut self) {
        self.page.fetch_add(1, Ordering::Relaxed);
        self.requested = 0;
        self.waiting = 0;
        self.entries.retain(|_, e| matches!(e, Entry::Ready(_)));
        let mut pictures = Vec::new();
        for (url, entry) in &mut self.entries {
            if let Entry::Ready(p) = entry {
                p.encoded.clear();
                pictures.push((p.used.get(), p.bytes(), url.clone()));
            }
        }
        pictures.sort_by_key(|p| std::cmp::Reverse(p.0));
        let mut total = 0;
        for (_, bytes, url) in pictures {
            total += bytes;
            if total > MAX_CACHE {
                self.entries.remove(&url);
            }
        }
        self.version += 1;
    }

    /// Zahodí podoby odeslané do terminálu. Jiný program je z něj mohl smazat, takže se musí poslat znovu.
    pub fn forget_sent(&mut self) {
        for entry in self.entries.values_mut() {
            if let Entry::Ready(p) = entry {
                p.encoded.clear();
            }
        }
    }

    /// Zařadí ke stažení obrázky ze stránky `page`.
    pub fn request(&mut self, urls: &[Url], page: &Page) {
        if urls.is_empty() {
            return;
        }
        let from = &page.url;
        let drawings: HashMap<_, _> = page.drawings.values().map(|d| (&d.url, &d.source)).collect();
        for url in urls {
            if self.requested >= MAX_PER_PAGE {
                return;
            }
            let source = drawings.get(url).map(|s| Arc::clone(s));
            if self.entries.contains_key(url) || source.is_none() && !allowed(url, from) {
                continue;
            }
            // Cizím serverům se prozradí jen web, ne celá adresa stránky.
            let referer = (from.scheme() == url.scheme() && from.scheme().starts_with("http"))
                .then(|| format!("{}/", from.origin().ascii_serialization()));
            let page = self.page.load(Ordering::Relaxed);
            if self.fetch.send(Fetch { url: url.clone(), source, referer, own: same_site(url, from), page }).is_ok() {
                self.entries.insert(url.clone(), Entry::Loading);
                self.requested += 1;
                self.waiting += 1;
            }
        }
    }

    /// Obrázek připravený k vykreslení. Pokud ještě není, zařídí jeho přípravu.
    pub fn protocol(&mut self, url: &Url, size: (u16, u16)) -> Option<&SlicedProtocol> {
        let as_text = self.show == Show::Text;
        // Ze znaků nejde průhledné místo složit, bez doplněného pozadí by bylo černé.
        let opaque = as_text || self.protocol_type() == ProtocolType::Halfblocks;
        let Some(Entry::Ready(p)) = self.entries.get_mut(url) else { return None };
        let page = self.background.or(self.terminal).unwrap_or(theme::DARK);
        let underlay = p.outline.as_ref().and_then(|o| o.underlay(page));
        let form = (size, as_text, underlay.or(self.background).or(self.terminal.filter(|_| opaque)));
        if let hash_map::Entry::Vacant(slot) = p.encoded.entry(form) {
            slot.insert(None);
            if self.encode.send(Encode { url: url.clone(), form, data: p.data.clone() }).is_ok() {
                self.waiting += 1;
            }
        }
        p.encoded.get(&form)?.as_ref()
    }

    pub fn busy(&self) -> bool {
        self.waiting > 0
    }

    /// Převezme hotovou práci z vláken.
    pub fn collect(&mut self) {
        while let Ok(done) = self.done.try_recv() {
            self.waiting = self.waiting.saturating_sub(1);
            match done {
                Done::Fetched(url, Some(Decoded { natural, data, outline })) => {
                    let used = Cell::new(self.page.load(Ordering::Relaxed));
                    let picture = Picture { natural, data: Arc::new(data), outline, encoded: HashMap::new(), used };
                    self.entries.insert(url, Entry::Ready(picture));
                    self.version += 1;
                }
                Done::Fetched(url, None) => {
                    self.entries.insert(url, Entry::Failed);
                }
                Done::Encoded(url, form, ready) => {
                    if let Some(Entry::Ready(p)) = self.entries.get_mut(&url) {
                        p.encoded.insert(form, ready.map(|r| *r));
                    }
                }
            }
        }
    }
}

fn opaque([r, g, b]: Rgb) -> Rgba<u8> {
    Rgba([r, g, b, 255])
}

/// Podloží průhledný obrázek barvou.
fn flatten(picture: &DynamicImage, background: Option<Rgb>) -> DynamicImage {
    let Some(color) = background.filter(|_| picture.color().has_alpha()) else { return picture.clone() };
    let mut flat = RgbaImage::from_pixel(picture.width(), picture.height(), opaque(color));
    imageops::overlay(&mut flat, picture, 0, 0);
    DynamicImage::from(flat).to_rgb8().into()
}

/// Barvy na obrysu kresby s průhledným okolím, podle kterých se pozná, jestli na pozadí stránky nezanikne.
///
/// Počty bodů podle odmocniny jasu, protože oko lépe rozlišuje tmavé odstíny.
struct Outline(Box<[u32; 256]>);

impl Outline {
    /// Od tohoto podílu nezřetelného obrysu se obrázek podloží.
    const LOST: f64 = 0.25;

    /// Obrázek bez průhledného okolí žádný obrys nemá.
    fn of(picture: &DynamicImage) -> Option<Self> {
        let pixels = picture.as_rgba8()?;
        let mut counts = Box::new([0; 256]);
        let alpha = |x: u32, y: u32| pixels.get_pixel_checked(x, y).map_or(255, |p| p[3]);
        for (x, y, &Rgba([r, g, b, a])) in pixels.enumerate_pixels() {
            // Stín přechází do ztracena, na rozdíl od obrysu tedy nemá ostrou hranu.
            let sharp = |other: u8| other < a / 2;
            let around = [(x.wrapping_sub(1), y), (x + 1, y), (x, y.wrapping_sub(1)), (x, y + 1)];
            if a >= 48 && around.into_iter().any(|(x, y)| sharp(alpha(x, y))) {
                counts[(theme::brightness([r, g, b]).sqrt() * 255.0) as usize] += 1;
            }
        }
        counts.iter().any(|n| *n > 0).then_some(Self(counts))
    }

    /// Jaký podíl obrysu není na pozadí zřetelný.
    fn lost(&self, background: Rgb) -> f64 {
        // Obrázky na webu počítají se světlým pozadím, takže tam bledší barvy bývají záměr.
        let least = if theme::is_light(Some(background)) { 1.2 } else { 1.8 };
        let background = theme::brightness(background);
        let visible = |level: usize| theme::contrast((level as f64 / 255.0).powi(2), background) >= least;
        let lost: u32 = self.0.iter().enumerate().filter(|(level, _)| !visible(*level)).map(|(_, n)| n).sum();
        f64::from(lost) / f64::from(self.0.iter().sum::<u32>())
    }

    /// Barva, kterou je potřeba kresbu podložit, aby na stránce s daným pozadím nezanikla.
    fn underlay(&self, page: Rgb) -> Option<Rgb> {
        let lost = self.lost(page);
        let other = if theme::is_light(Some(page)) { theme::DARK } else { theme::LIGHT };
        (lost >= Self::LOST && self.lost(other) < lost / 2.0).then_some(other)
    }
}

fn font(picker: &Picker) -> (u32, u32) {
    let size = picker.font_size();
    (size.width.max(1).into(), size.height.max(1).into())
}

fn same_site(a: &Url, b: &Url) -> bool {
    let (Some(a), Some(b)) = (a.host_str(), b.host_str()) else { return false };
    let under = |a: &str, b: &str| a.strip_suffix(b).is_some_and(|rest| rest.is_empty() || rest.ends_with('.'));
    let (a, b) = (a.trim_start_matches("www."), b.trim_start_matches("www."));
    under(a, b) || under(b, a)
}

/// Web nesmí sahat na místní soubory, ani kvůli obrázku.
fn allowed(url: &Url, from: &Url) -> bool {
    match url.scheme() {
        "http" | "https" => true,
        // Obrázek na cizím počítači by na Windows při pouhém zobrazení stránky odeslal přihlášení uživatele.
        "file" => from.scheme() == "file" && url.host_str() == from.host_str(),
        "about" => from.scheme() == "about",
        _ => false,
    }
}

thread_local! {
    static GUARDED: Cell<bool> = const { Cell::new(false) };
}

/// Pracuje toto vlákno s obrázkem? Jeho panika se zachytí, takže se nemá vypisovat ani rušit terminál.
pub fn guarded() -> bool {
    GUARDED.get()
}

/// Panika v knihovně kvůli vadnému obrázku znamená jen to, že se obrázek nezobrazí.
fn guard<T>(work: impl FnOnce() -> Option<T>) -> Option<T> {
    GUARDED.set(true);
    let result = catch_unwind(AssertUnwindSafe(work));
    GUARDED.set(false);
    result.ok().flatten()
}

/// Dekóduje obrázek a rovnou ho zmenší na největší velikost, jakou může terminál potřebovat.
fn decode(bytes: &[u8], max_height: u32) -> Option<Decoded> {
    let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format().ok()?;
    if reader.format().is_none() && drawing::is_svg(bytes) {
        let (natural, pixels) = drawing::draw(bytes, (MAX_STORED_WIDTH, max_height))?;
        let data = pixels.into();
        return Some(Decoded { natural, outline: Outline::of(&data), data });
    }
    let mut limits = Limits::default();
    limits.max_image_width = Some(12_000);
    limits.max_image_height = Some(12_000);
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    let picture = reader.decode().ok()?;
    let natural = (picture.width(), picture.height());
    if too_small(Some(natural.0), Some(natural.1)) {
        return None;
    }
    let large = natural.0 > MAX_STORED_WIDTH || natural.1 > max_height;
    let picture = match (picture.color().has_alpha(), large) {
        (true, true) => shrink_transparent(picture.into_rgba8(), max_height),
        (false, true) => picture.thumbnail(MAX_STORED_WIDTH, max_height),
        _ => picture,
    };
    let data = if picture.color().has_alpha() { picture.into_rgba8().into() } else { picture.into_rgb8().into() };
    Some(Decoded { natural, outline: Outline::of(&data), data })
}

/// Průhledné body mívají pod sebou černou. Bez vynásobení průhledností by se při zmenšení vmíchala do obrysu.
fn shrink_transparent(mut pixels: RgbaImage, max_height: u32) -> DynamicImage {
    let each = |pixels: &mut RgbaImage, change: fn(u32, u32) -> u32| {
        for Rgba([r, g, b, a]) in pixels.pixels_mut() {
            for c in [r, g, b] {
                *c = change((*c).into(), (*a).into()).min(255) as u8;
            }
        }
    };
    each(&mut pixels, |c, a| (c * a + 127) / 255);
    let mut small = DynamicImage::from(pixels).thumbnail(MAX_STORED_WIDTH, max_height).into_rgba8();
    each(&mut small, |c, a| (c * 255 + a / 2).checked_div(a).unwrap_or(0));
    small.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fits_into_cells() {
        let s = Sizes { font: (10, 20), lookup: &|_| Known::Unknown };
        assert_eq!(s.fit((400, 200), None, 100), (40, 10));
        assert_eq!(s.fit((4000, 1000), None, 80), (80, 10));
        assert_eq!(s.fit((400, 200), Some(200), 100), (20, 5));
        assert_eq!(s.fit((100, 4000), None, 80).1, MAX_ROWS);
    }

    #[test]
    fn decodes_shrinks_and_rejects() {
        let png = |w, h| {
            let mut out = Cursor::new(Vec::new());
            DynamicImage::new_rgb8(w, h).write_to(&mut out, image::ImageFormat::Png).unwrap();
            out.into_inner()
        };
        let Decoded { natural, data, .. } = decode(&png(1000, 800), 400).unwrap();
        assert_eq!((natural, data.width(), data.height()), ((1000, 800), 500, 400));
        assert!(decode(&png(16, 16), 400).is_none());
        assert!(decode(b"nesmysl", 400).is_none());
    }

    #[test]
    fn transparent_picture_gets_background() {
        let mut pixels = RgbaImage::from_pixel(2, 1, Rgba([0, 0, 0, 0]));
        pixels.put_pixel(1, 0, Rgba([10, 20, 30, 255]));
        let picture = DynamicImage::from(pixels);
        let flat = flatten(&picture, Some([200, 210, 220]));
        assert_eq!(flat.as_bytes(), [200, 210, 220, 10, 20, 30]);
        assert_eq!(flatten(&picture, None), picture);
    }

    /// Obrázek s průhledným okolím, uvnitř má proužky daných barev.
    fn stripes(colors: &[Rgb]) -> DynamicImage {
        let mut pixels = RgbaImage::new(100, 100);
        for (x, y, p) in pixels.enumerate_pixels_mut() {
            if x % 10 < 5 && (10..90).contains(&y) {
                *p = opaque(colors[x as usize / 10 % colors.len()]);
            }
        }
        pixels.into()
    }

    #[test]
    fn underlays_only_drawings_that_would_vanish() {
        let (black, white, red) = ([0; 3], [255; 3], [220, 60, 50]);
        let underlay = |picture: &DynamicImage, page| Outline::of(picture).and_then(|o| o.underlay(page));
        for (colors, on_dark, on_light) in [
            (&[black][..], Some(theme::LIGHT), None),
            (&[white], None, Some(theme::DARK)),
            (&[red], None, None),
            // Popisky grafu musí být čitelné, i když jsou sloupce barevné.
            (&[black, red], Some(theme::LIGHT), None),
            // Když by na druhém pozadí zmizela jiná část, nic se nezíská.
            (&[black, white], None, None),
        ] {
            let picture = stripes(colors);
            assert_eq!((underlay(&picture, theme::DARK), underlay(&picture, theme::LIGHT)), (on_dark, on_light), "{colors:?}");
        }
        // Bez průhledného okolí je pozadí součástí obrázku. Na měkkém stínu nezáleží.
        assert!(Outline::of(&RgbaImage::from_pixel(50, 50, Rgba([0, 0, 0, 255])).into()).is_none());
        assert!(Outline::of(&DynamicImage::new_rgb8(50, 50)).is_none());
        let shadow = RgbaImage::from_fn(200, 50, |x, _| Rgba([0, 0, 0, 255 - x as u8]));
        assert!(Outline::of(&shadow.into()).is_none());
    }

    #[test]
    fn shrinks_transparent_picture_without_dark_edge() {
        let mut pixels = RgbaImage::new(3200, 400);
        for (x, _, p) in pixels.enumerate_pixels_mut() {
            if x % 9 < 5 {
                *p = Rgba([250, 200, 100, 255]);
            }
        }
        let small = shrink_transparent(pixels, 400).into_rgba8();
        assert_eq!(small.dimensions(), (1600, 200));
        assert!(small.pixels().any(|p| p[3] == 0) && small.pixels().any(|p| (1..255).contains(&p[3])));
        // U skoro průhledných bodů zaokrouhlení vychází hrubě, vidět to ale není.
        let near = |a: u8, b: u8| a.abs_diff(b) <= 4;
        assert!(small.pixels().filter(|p| p[3] > 60).all(|p| near(p[0], 250) && near(p[1], 200) && near(p[2], 100)));
    }

    #[test]
    fn draws_svg() {
        let svg = "<?xml version='1.0'?><svg xmlns='http://www.w3.org/2000/svg' width='2000' height='1000'><rect width='1000' height='1000'/></svg>";
        let Decoded { natural, data, outline } = decode(svg.as_bytes(), 400).unwrap();
        assert_eq!((natural, data.width(), data.height()), ((2000, 1000), 800, 400));
        assert_eq!(outline.unwrap().underlay(theme::DARK), Some(theme::LIGHT));
        assert!(decode(b"<svg nesmysl", 400).is_none());
    }

    /// Na skoro průhledných bodech padala v ladicím sestavení kontrola v image-webp (viz Cargo.toml).
    #[test]
    fn decodes_nearly_transparent_animated_webp() {
        let (w, h) = (64u32, 64u32);
        let mut still = Cursor::new(Vec::new());
        let pixels = image::RgbaImage::from_pixel(w, h, image::Rgba([255, 255, 255, 1]));
        DynamicImage::from(pixels).write_to(&mut still, image::ImageFormat::WebP).unwrap();

        let chunk = |name: &[u8], data: &[u8]| [name, &(data.len() as u32).to_le_bytes(), data].concat();
        let size = [&(w - 1).to_le_bytes()[..3], &(h - 1).to_le_bytes()[..3]].concat();
        // Snímek na pozici 0, 0 s nulovou délkou, který se prolíná s pozadím.
        let frame = [&[0; 6], &size[..], &[0; 4], &still.get_ref()[12..]].concat();
        let body = [
            b"WEBP".to_vec(),
            chunk(b"VP8X", &[&[0x12, 0, 0, 0], &size[..]].concat()),
            chunk(b"ANIM", &[0; 6]),
            chunk(b"ANMF", &frame),
        ]
        .concat();
        assert_eq!(decode(&chunk(b"RIFF", &body), 400).unwrap().natural, (w, h));
    }

    #[test]
    fn composes_from_characters_on_request() {
        let mut picker = Picker::halfblocks();
        picker.set_protocol_type(ProtocolType::Sixel);
        let mut store = Store::new(picker, net::agent());
        let url = Url::parse("about:zkouska").unwrap();
        let data = Arc::new(DynamicImage::new_rgb8(100, 100));
        let picture = Picture { natural: (100, 100), data, outline: None, encoded: HashMap::new(), used: Cell::new(0) };
        store.entries.insert(url.clone(), Entry::Ready(picture));
        let mut text = |show| {
            store.show = show;
            for _ in 0..500 {
                store.collect();
                if let Some(ready) = store.protocol(&url, (10, 5)) {
                    return matches!(ready, SlicedProtocol::Halfblocks(_));
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            panic!("obrázek se nepřipravil");
        };
        assert_eq!([Show::Best, Show::Text, Show::Best].map(&mut text), [false, true, false]);
    }

    #[test]
    fn survives_panic_in_decoder() {
        assert_eq!(guard(|| -> Option<()> { panic!("vadný obrázek") }), None);
        assert!(!guarded());
        assert_eq!(guard(|| Some(guarded())), Some(true));
    }

    #[test]
    fn recognizes_same_site() {
        let same = |a: &str, b: &str| same_site(&Url::parse(a).unwrap(), &Url::parse(b).unwrap());
        assert!(same("https://img.a.cz/x", "https://www.a.cz/"));
        assert!(same("https://a.cz/x", "https://a.cz/"));
        assert!(!same("https://sledovac.cz/x", "https://a.cz/"));
        assert!(!same("https://zlaa.cz/x", "https://a.cz/"));
    }

    #[test]
    fn web_cannot_read_local_images() {
        let u = |s| Url::parse(s).unwrap();
        assert!(!allowed(&u("file:///a.png"), &u("https://a.cz")));
        assert!(allowed(&u("file:///a.png"), &u("file:///b.html")));
        assert!(!allowed(&u("file://server/slozka/a.png"), &u("file:///b.html")));
        assert!(allowed(&u("file://server/slozka/a.png"), &u("file://server/b.html")));
        assert!(!allowed(&u("data:image/png;base64,AA"), &u("https://a.cz")));
    }
}
