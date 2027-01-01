<a href="https://www.buymeacoffee.com/michalsara" target="_blank"><img src="https://cdn.buymeacoffee.com/buttons/v2/default-red.png" alt="Buy Me A Coffee" width="217" height="60"></a>

<p align="center">
  <img src="assets/logo-8bit-napis.png" alt="Logo Pavouka" width="432">
</p>

[English](README.md) | **Česky**

# Pavouk

Textový prohlížeč webu do terminálu. Je napsaný v Rustu nad knihovnou [Ratatui](https://ratatui.rs) a HTML vykresluje sám, bez CSS a JavaScriptu.

## Ukázky

Kliknutím se obrázek zvětší.

<table>
  <tr>
    <td width="50%" align="center">
      <a href="assets/screen-01.webp"><img src="assets/screen-01.webp" alt="Úvodní obrazovka s hledáním a seznamem záložek"></a><br>
      Úvodní obrazovka se záložkami
    </td>
    <td width="50%" align="center">
      <a href="assets/screen-02.webp"><img src="assets/screen-02.webp" alt="Článek v režimu čtení s nadpisy a obrázkem"></a><br>
      Režim čtení
    </td>
  </tr>
  <tr>
    <td width="50%" align="center">
      <a href="assets/screen-03.webp"><img src="assets/screen-03.webp" alt="Okno se zvukem a sloupci hlasitosti uprostřed stránky"></a><br>
      Přehrávač zvuku
    </td>
    <td width="50%" align="center">
      <a href="assets/screen-04.webp"><img src="assets/screen-04.webp" alt="Okno s videem z YouTube uprostřed stránky"></a><br>
      Přehrávač videa, umí i YouTube
    </td>
  </tr>
</table>

## Funkce

- panely, záložky a hledání na stránce, kterému nevadí chybějící háčky a čárky
- trvalá historie a adresní řádek, který z ní a ze záložek napovídá
- volba vyhledávače a zkratky pro hledání, třeba `w pavouk` na Wikipedii
- osnova stránky pro rychlý skok na nadpis
- naformátované soubory v markdownu, místní i z webu
- kanály RSS a Atom jako seznam článků s náhledy, podcasty jdou rovnou přehrát
- volitelné obnovení panelů po dalším spuštění
- formuláře a trvalé cookies
- obrázky PNG, JPEG, GIF, WebP a SVG, včetně kreseb vložených přímo do stránky, přes sixel, kitty nebo iTerm2 protokol, jinde složené ze znaků
- stahování souborů na pozadí
- zvuk, video a dokumenty PDF přímo v terminálu přes volitelné programy, jinak ve výchozí aplikaci
- videa z YouTube přes `mpv` a `yt-dlp`, na jejich stránce i vložená jinde
- režim čtení, který z článku nechá jen text bez okolí stránky
- načtení stránky i s JavaScriptem přes headless Firefox
- nabídka nastavení, která si volby pamatuje i po dalším spuštění
- světlý a tmavý vzhled, sám se přizpůsobí terminálu
- rozhraní v češtině a angličtině
- výpis stránky do prostého textu (`--dump`)

## Podporované systémy

| Systém | Stav |
| --- | --- |
| Linux | podporovaný |
| macOS | podporovaný |
| Windows | podporovaný, nejlépe ve [Windows Terminalu](https://aka.ms/terminal) |

## Instalace

### Homebrew

Na macOS i Linuxu (x86_64 i ARM) jde Pavouk nainstalovat přes [Homebrew](https://brew.sh) z [vlastního tapu](https://github.com/MikeshCZ/homebrew-tap):

```sh
brew tap MikeshCZ/tap
brew install pavouk
```

Když Homebrew odmítne instalovat z neověřeného tapu, povol ho příkazem `brew trust MikeshCZ/tap` a instalaci zopakuj.

Novou verzi nainstaluješ přes `brew update` a `brew upgrade pavouk`. Na Linuxu je potřeba glibc 2.35 nebo novější, OpenSSL si Homebrew doinstaluje sám.

### Hotový program

Archivy pro Linux, macOS a Windows (x86_64 i ARM) jsou ve [vydáních na GitHubu](https://github.com/MikeshCZ/Pavouk/releases). Rozbal je a soubor `pavouk` přesuň do složky, která je v `PATH`, například `~/.local/bin`. Na Linuxu je potřeba OpenSSL 3 a glibc 2.35 nebo novější.

Program není podepsaný certifikátem Apple. Když ho macOS odmítne spustit, povol ho příkazem:

```sh
xattr -d com.apple.quarantine pavouk
```

Na Windows rozbal zip a `pavouk.exe` přesuň do složky, která je v `PATH`. Nic dalšího instalovat nemusíš. Ani tady není program podepsaný, takže ho při prvním spuštění může zastavit filtr SmartScreen. Povolíš ho v PowerShellu:

```powershell
Unblock-File pavouk.exe
```

### Ze zdrojového kódu

Potřebuješ [Rust](https://www.rust-lang.org/tools/install) 1.90 nebo novější, na Linuxu navíc překladač C, vývojové soubory OpenSSL a `pkg-config`:

```sh
sudo pacman -S --needed base-devel openssl               # Arch Linux a odvozené distribuce
sudo apt install build-essential libssl-dev pkg-config   # Debian a Ubuntu
```

Na Windows potřebuje Rust nástroje Visual C++, jejich instalaci nabídne `rustup` sám. OpenSSL tam potřeba není.

V adresáři projektu spusť:

```sh
cargo install --path . --locked
```

### Volitelné programy

Pavouk funguje i bez nich. Stačí je nainstalovat, najde si je sám.

| Program | K čemu slouží | Když chybí |
| --- | --- | --- |
| [mpv](https://mpv.io) | zvuk a video v terminálu | otevře je výchozí aplikace |
| [yt-dlp](https://github.com/yt-dlp/yt-dlp) a [Deno](https://deno.com) | videa z YouTube v `mpv` | otevře je výchozí aplikace |
| [tdf](https://github.com/itsjunetime/tdf) | dokumenty PDF v terminálu | otevře je výchozí aplikace |
| [Firefox](https://www.mozilla.org/firefox/) | stránky, které potřebují JavaScript (klávesa `J`) | klávesa `J` nefunguje |

```sh
brew install mpv yt-dlp deno tdf             # Homebrew na macOS i Linuxu
sudo pacman -S mpv yt-dlp deno tdf firefox   # Arch Linux a odvozené distribuce
sudo apt install mpv                         # Debian a Ubuntu
```

Na Windows přes winget, po instalaci otevři nový terminál:

```powershell
winget install mpv-player.mpv-CI.MSVC
winget install yt-dlp.yt-dlp
winget install DenoLand.Deno
winget install Mozilla.Firefox
```

YouTube se často mění a starší `yt-dlp` s ním přestává fungovat, proto ho udržuj aktuální. V Debianu a Ubuntu bývá v balíčcích zastaralý, tam ho nainstaluj podle [jeho návodu](https://github.com/yt-dlp/yt-dlp/wiki/Installation).

Kde `tdf` v balíčcích není, postupuj podle [jeho README](https://github.com/itsjunetime/tdf#installation). Na Windows `tdf` [zatím nefunguje](https://github.com/itsjunetime/tdf/issues/167), proto ho tam neinstaluj. PDF pak otevře výchozí aplikace.

### Terminál

Skutečné obrázky, ostré video a PDF v `tdf` vyžadují terminál s grafickým protokolem, například Kitty, Ghostty, WezTerm, iTerm2 nebo Windows Terminal od verze 1.22. Jinde se obrázky a video skládají ze znaků a PDF otevře výchozí aplikace. Ostré video umí `mpv` přes protokol kitty, přes sixel jen v sestavení, které ho podporuje. Sestavení pro Windows z wingetu sixel nemá, takže ve Windows Terminalu se video skládá ze znaků.

## Použití

```sh
pavouk                                   # domovská stránka
pavouk cs.wikipedia.org                  # adresa, soubor nebo hledaný výraz
pavouk w pavouk                          # hledání se zkratkou, tady na Wikipedii
pavouk stranka.html                      # soubor z aktuální složky má přednost před webem
pavouk --reader cs.wikipedia.org         # spustit v režimu čtení
pavouk --dump --width 80 michalsara.cz   # výpis do textu, jde spojit s --reader
pavouk --download-dir ~/Data             # kam se do ukončení mají ukládat stažené soubory
pavouk --style                           # ukázka všech stylů a prvků, které umí zobrazit
pavouk --readme                          # tento popis přímo v Pavoukovi
pavouk --license                         # licence Pavouka i všech použitých knihoven
pavouk --version                         # číslo verze
```

### Ovládání

Stejný přehled zobrazí přímo v programu klávesa `?` nebo `F1`. Zkratky vycházejí z vimu a prohlížečů s podobným ovládáním. U dvojic jako `gg` tiskneš klávesy po sobě, po první se dole ukážou možnosti a `Esc` ji zruší.

**Pohyb po stránce**

| Klávesa | Akce |
| --- | --- |
| `j` / `k`, `↓` / `↑`, kolečko myši | posun po řádcích |
| mezerník, `PgDn`, `Ctrl+F` / `PgUp`, `Ctrl+B` | posun po stránkách |
| `d` / `u`, `Ctrl+D` / `Ctrl+U` | posun po půlstránkách |
| `gg` / `G`, `Home` / `End` | začátek / konec stránky |
| `m` | přeskočit na hlavní obsah |
| `go` | osnova stránky: vybrat nadpis klávesami nebo kliknutím a skočit na něj, `/` v ní hledá |
| `zr` | režim čtení: jen článek bez okolí stránky, zůstává zapnutý i pro další stránky |
| `/`, pak `n` / `N` | hledat na stránce bez ohledu na velikost písmen a diakritiku, další / předchozí výskyt |

**Adresy, odkazy a formuláře**

| Klávesa | Akce |
| --- | --- |
| `o`, `:`, `Ctrl+L` | zadat adresu nebo hledaný výraz, i se zkratkou vyhledávače; napovídá ze záložek a historie |
| `e` | upravit současnou adresu |
| `Tab` / `Shift+Tab` | další / předchozí odkaz nebo pole |
| `Enter`, kliknutí | otevřít odkaz, upravit pole, stisknout tlačítko, přehrát zvuk nebo video |
| `i` | psát do vybraného textového pole, jinak do prvního na stránce |
| `f` | očíslovat odkazy na obrazovce a vybrat číslem |
| `s` | odeslat formulář s vybraným polem |
| `H` / `L`, `h` / `l`, `←` / `→`, `Backspace` (zpět) | zpět / vpřed |
| `gh` | domovská stránka |
| `r` | načíst znovu (výsledek formuláře až druhým stiskem) |
| `J` | načíst stránku přes Firefox i s JavaScriptem |
| `gf` | otevřít kanál RSS nebo Atom, který stránka nabízí |
| `yy` | zkopírovat adresu stránky do schránky |
| `gx` | otevřít odkaz, zvuk, video, PDF nebo celou stránku ve výchozí aplikaci |
| `gd` | stáhnout vybraný odkaz, zvuk, video nebo PDF |
| `gc` | zrušit naposledy přidané stahování |
| `Esc` | zrušit načítání nebo výběr |

**Panely**

| Klávesa | Akce |
| --- | --- |
| `O`, `t`, `Ctrl+T` | nový panel |
| `F` | otevřít odkaz podle čísla v novém panelu na pozadí |
| `T`, prostřední tlačítko myši | otevřít vybraný odkaz / odkaz pod myší v novém panelu na pozadí |
| `gT` / `gt`, `,` / `.`, `Ctrl+PgUp` / `Ctrl+PgDn` | předchozí / další panel |
| `Alt+1` až `Alt+9`, kliknutí | přejít na panel |
| `x`, `Ctrl+W` | zavřít panel |
| `X` | vrátit zavřený panel |

**Ostatní**

| Klávesa | Akce |
| --- | --- |
| `b` / `B` | přidat či odebrat záložku / seznam záložek |
| `gi` | historie navštívených stránek |
| `zi` | obrázky zapnuté, složené ze znaků, nebo vypnuté |
| `zw` | přepnout šířku textu |
| `zt` | přepnout světlý a tmavý vzhled |
| `S` | nastavení |
| `C` `C` | smazat všechny uložené cookies (druhý stisk potvrzuje) |
| `q`, `:q` | konec, při stahování nebo více panelech, které se příště neobnoví, až po potvrzení |
| `Ctrl+C` | konec bez dotazu |

Kopírování přes `yy` používá na macOS `pbcopy`, na Linuxu `wl-copy`, `xclip` nebo `xsel`, na Windows přímo schránku systému. Přes SSH, nebo když tyto programy chybí, o zkopírování požádá terminál (OSC 52). Ten to musí umět a mít povolené, v tmuxu je navíc potřeba `set -g set-clipboard on`.

Text z terminálu vybereš myší se Shiftem, na macOS v iTerm2 s klávesou Option a v Terminálu s Fn.

### Nastavení

Klávesa `S` otevře nabídku hlavních nastavení. Šipkami vybereš řádek, `Enter` nebo mezerník ho přepne na další možnost, `←` na předchozí a `Esc` nabídku zavře. Řádek přepne i kliknutí myší.

| Nastavení | Výchozí | Další možnosti | Klávesy na stránce |
| --- | --- | --- | --- |
| Obrázky | zapnuté | ze znaků, vypnuté | `zi` |
| Šířka textu | nejvýš 100 znaků | celé okno | `zw` |
| Režim čtení | vypnutý | zapnutý | `zr` |
| Vzhled | podle terminálu | tmavý, světlý | `zt` |
| Video v terminálu | automaticky | jen ze znaků | |
| Obnovit panely | vypnuté | zapnuté | |
| Historie | rok | měsíc, vypnutá, bez omezení | |
| Smazat historii | | | |
| Stahovat do | složka systému pro stažené soubory | libovolná složka | |
| Vyhledávače | DuckDuckGo | vlastní seznam, viz [Vyhledávače](#vyhledávače) | |
| Jazyk / Language | podle systému | Čeština, English | |

Změna v nabídce platí hned a zůstane i po dalším spuštění. Klávesy `zi`, `zw`, `zr` a `zt` přepínají jen do ukončení programu.

Obrázky „ze znaků“ jsou hrubší, ale fungují v každém terminálu. Hodí se, když se ty skutečné zobrazují špatně. V terminálu bez grafiky se ze znaků skládají vždycky, takže tam tahle možnost v nabídce není.

Obrázek s průhledným okolím, jehož kresba by na pozadí stránky zanikla, například černé schéma v tmavém terminálu, dostane světlou podložku. Na světlém pozadí se světlá kresba podloží tmavě.

**Vzhled** „podle terminálu“ se při spuštění zeptá terminálu na barvu pozadí a podle ní zvolí barvy textu, pozadí nechá být. Změna v terminálu za běhu se projeví až po novém spuštění Pavouka. Když terminál neodpoví, rozhodne proměnná `COLORFGBG`, a pokud chybí, bere se pozadí jako tmavé. Tmavý a světlý vzhled obarví i pozadí, takže fungují v jakémkoli terminálu. Přehrávače a `tdf` mají barvy vlastní.

Když se video nezobrazí nebo je obraz rozbitý, přepni **Video v terminálu** na „jen ze znaků“. `mpv` se pak spustí s `--vo=tct`, což funguje v každém terminálu, a zvuk se přehraje bez okna. Automaticky se výstup volí podle terminálu: `--vo=kitty,tct`, `--vo=sixel,tct`, nebo jen `--vo=tct`.

Jazyk platí i pro `--help`, chybové hlášky a tohle README. „Podle systému“ se řídí proměnnými `LC_ALL`, `LC_MESSAGES` a `LANG`, a když v nich na macOS a Windows žádný jazyk není, nastavením systému. V českém systému to znamená češtinu, v každém jiném angličtinu. O stejný jazyk si Pavouk řekne i webům, které jich nabízejí víc; jen stránky načtené přes `J` se řídí jazykem Firefoxu.

Se zapnutým **Obnovit panely** se po spuštění bez adresy vrátí panely, které zůstaly otevřené minule. Pamatuje se jejich adresa a přibližné místo na stránce, historie zpět a vpřed ne. Hned se načte jen panel na obrazovce, ostatní až po přepnutí na ně. Panely se ukládají i za běhu, takže se vrátí i po zavření terminálu. Když Pavouka spustíš s adresou, otevře jen ji a uložené panely nechá na příště. Stejně tak druhý Pavouk spuštěný vedle prvního začne s domovskou stránkou a svoje panely neuloží. Vypnutím se uložené panely při ukončení smažou.

### Vyhledávače

Co v adresním řádku nevypadá jako adresa, to Pavouk vyhledá výchozím vyhledávačem. Když výraz začíná zkratkou a mezerou, použije se její vyhledávač: `w pavouk` hledá na Wikipedii. Stejně to funguje v novém panelu, na domovské stránce i v příkazové řádce. Samotná zkratka bez výrazu se vyhledá jako obyčejné slovo.

| Zkratka | Vyhledávač |
| --- | --- |
| `d` | DuckDuckGo |
| `w` | Wikipedie v jazyce rozhraní |
| `sz` | Seznam |
| `br` | Brave |
| `gh` | repozitáře na GitHubu |

Zkratka má přednost i před běžným slovem, takže `d moll stupnice` vyhledá na DuckDuckGo „moll stupnice“. Když ti to vadí, zkratku změň, nebo před výraz napiš ještě jednu, třeba `d d moll stupnice`.

Seznam upravíš v nastavení na řádku **Vyhledávače**. `Enter` změní vybraný vyhledávač, `a` přidá nový, `d` ho smaže a mezerník z něj udělá výchozí. Při úpravě se Pavouk postupně zeptá na zkratku, název a adresu. Adresu zjistíš tak, že na daném webu něco vyhledáš a v adrese výsledků nahradíš hledaný výraz za `%s`, například `https://www.example.com/hledat?q=%s`. Na místo `%l` se doplní jazyk rozhraní, `cs` nebo `en`.

Vyhledávač musí fungovat bez JavaScriptu a souhlasu s cookies, což třeba Google nesplňuje.

### Historie a napovídání

Klávesy `gi` otevřou historii navštívených stránek po dnech od nejnovější. Je to běžná stránka, takže se v ní hledá klávesou `/`, mezi dny se skáče přes osnovu `go` a záznam jde otevřít i v novém panelu. Na jednu se vejde tisíc záznamů, ke starším vede odkaz na konci. Stránka otevřená víckrát za den je v seznamu jen jednou.

Ukládá se adresa, název a čas, u každé stránky, která se načte. Výjimkou jsou vnitřní stránky, výsledky odeslaných formulářů a panely obnovené po spuštění. Jak dlouho záznamy zůstanou, určuje v nastavení řádek **Historie**. Starší se smažou při dalším spuštění. S vypnutou historií se nic nového neuloží, dosavadní záznamy ale zůstanou, dokud je nesmažeš řádkem **Smazat historii**. Ten se před smazáním zeptá.

Od druhého napsaného znaku ukazuje adresní řádek nejvýš šest odpovídajících záložek a stránek z historie. Stačí kousky slov z názvu i adresy v libovolném pořadí a bez diakritiky. Nahoře jsou záložky a stránky otevírané často a nedávno. Návrh vybereš šipkami, klávesou `Tab` nebo kliknutím, a než ho potvrdíš, jde ještě upravit. Dokud žádný nevybereš, `Enter` otevře přesně to, co je napsané.

### Kanály RSS a Atom

Kanál se zobrazí jako seznam článků a v záhlaví i v záložkách má před názvem ikonu RSS. Ta se ukáže jen s písmem z [Nerd Fonts](https://www.nerdfonts.com), jinde je místo ní prázdný čtvereček nebo otazník. U každého je název s odkazem na web, náhled, datum, autor a krátký úryvek. Klávesy `go` otevřou osnovu s názvy všech článků. Zvuk a video, hlavně u podcastů, přehraje `Enter` na `[▶ audio]` nebo `[▶ video]`.

Weby na svůj kanál často odkazují jen v hlavičce stránky, kde odkaz není vidět. Takový kanál otevřou klávesy `gf`, a když jich web nabízí víc, nechají z nich vybrat. Adresu kanálu jde zadat i přímo, stejně jako cestu k souboru. Kanál si můžeš uložit do záložek jako každou jinou stránku, nové články v něm ukáže `r`.

### Zvuk, video a PDF

Po dobu přehrávání nebo čtení PDF převezme terminál `mpv` nebo `tdf` a platí jejich vlastní klávesy. Zpátky na stránku se vrátíš klávesou `q`.

V terminálu s protokolem kitty (Kitty, Ghostty, iTerm2) se video i zvuk přehrají v okně uprostřed stránky, video nejvýš v rozlišení 1280×720. U zvuku okno ukazuje název, čas a sloupce podle hlasitosti jednotlivých výšek. Přes SSH a všude, kde terminál neumí sdílenou paměť, je okno menší a video má nejvýš 30 snímků za sekundu. V ostatních terminálech, v tmuxu a se starším `mpv` zabere přehrávání celou obrazovku. Nastavení z `mpv.conf` se v okně nepoužije.

Stránka videa z YouTube ukáže jen název, autora, náhled a začátek popisu. Video se nestahuje celé předem, `mpv` ho přehrává rovnou z webu v rozlišení nejvýš 720p. Než ho `yt-dlp` najde, trvá to pár vteřin.

PDF z webu Pavouk nejdřív stáhne, nejvýš 200 MB, a použije při tom svoje cookies. Otevřou se tak i dokumenty za přihlášením. Po zavření se stažený soubor smaže.

### Stahování souborů

Klávesy `gd` stáhnou cíl odkazu, který vybereš klávesou `Tab`. Stejně jde stáhnout zvuk, video nebo PDF vložené ve stránce. Otevřený obrázek a upozornění na soubor, který Pavouk neumí zobrazit, se také dají vybrat klávesou `Tab`. Videa z YouTube stahovat neumí.

Stahuje se na pozadí. Dole vpravo je vidět počet stahovaných souborů a kolik je z nich hotovo, po dokončení se dole ukáže cesta k souboru. Klávesy `gc` zruší naposledy přidané stahování, opakovaným stiskem postupně i ta starší. Jméno určuje server, jinak adresa. Existující soubor se nikdy nepřepíše, nový dostane číslo, třeba `soubor (1).zip`. Dokud stahování neskončí, zapisuje se do souboru s koncovkou `.part`. Po zrušení, chybě i ukončení Pavouka se nedokončený soubor smaže.

Složku změníš v nastavení na řádku **Stahovat do**. Zadává se celou cestou nebo cestou od `~/` a prázdná znamená výchozí. Přepínač `--download-dir` má přednost, ale platí jen do ukončení.

### Uložená data

| | Linux | macOS | Windows |
| --- | --- | --- | --- |
| Záložky, historie, cookies a panely k obnovení | `~/.local/share/pavouk` | `~/Library/Application Support/pavouk` | `%APPDATA%\pavouk\data` |
| Nastavení | `~/.config/pavouk/settings.json` | `~/Library/Application Support/pavouk/settings.json` | `%APPDATA%\pavouk\config\settings.json` |
| Dočasný profil Firefoxu, stažená PDF a ukázky | `~/.cache/pavouk` | `~/Library/Caches/pavouk` | `%LOCALAPPDATA%\pavouk\cache` |

## Omezení

- Se stránkou načtenou přes `J` už nejde živě pracovat, je to jen snímek po proběhnutí skriptů.
- Firefox spuštěný přes `J` nezná cookies z Pavouka, takže přihlášení se do něj nepřenese.
- Chybí podpora CSS a nahrávání souborů.
- Kresby SVG obarvené až stylem stránky mohou mít jiné barvy. Animace v nich se nepřehrávají.
- Přehrávače, které stránka skládá až JavaScriptem nejdou spustit. Výjimkou je YouTube, tam ale chybí vyhledávání, seznamy videí a komentáře.
- Během přehrávání nebo čtení PDF nejde procházet stránky.
- Režim čtení článek jen odhaduje, na některých webech proto může něco chybět nebo přebývat.
- Když je Pavouk na macOS násilně ukončen, může Firefox spuštěný přes `J` zůstat běžet na pozadí.
- Na Windows se vložený text bere jako napsaný na klávesnici, takže konec řádku v něm potvrdí adresu nebo pole.
- Výpis z `--dump` je v UTF-8. Když ho v PowerShellu posíláš dalšímu příkazu, nastav předtím `[Console]::OutputEncoding = [Text.UTF8Encoding]::new()`, jinak se rozbije diakritika.

## Vývoj

```sh
cargo run -- cs.wikipedia.org     # ladicí sestavení
cargo test
cargo clippy --all-targets
```

Ve složce `.vscode` je připravené ladění (F5) a úlohy pro debug i release. Vyžadují rozšíření rust-analyzer a CodeLLDB.

### Soubory

| Soubor | Obsah |
| --- | --- |
| `src/main.rs` | argumenty příkazové řádky a `--dump` |
| `src/app/mod.rs` | rozhraní: stav programu a hlavní smyčka |
| `src/app/view.rs` | zobrazená stránka, posun, výběr prvku a hledání |
| `src/app/restore.rs` | obnovení panelů po spuštění |
| `src/app/tabs.rs` | panely a jejich historie zpět a vpřed |
| `src/app/navigate.rs` | načítání stránek, odkazy a formuláře |
| `src/app/engines.rs` | okno s vyhledávači |
| `src/app/feeds.rs` | otevření kanálu, který stránka nabízí |
| `src/app/outline.rs` | osnova stránky |
| `src/app/suggest.rs` | napovídání v adresním řádku |
| `src/app/download.rs` | stahování vybraného odkazu a složka pro ně |
| `src/app/media.rs` | přehrávání, PDF a výchozí aplikace |
| `src/app/input.rs` | klávesy a myš |
| `src/app/draw.rs` | kreslení na obrazovku |
| `src/app/tests.rs` | testy ovládání |
| `src/theme.rs` | světlý a tmavý vzhled, zjištění pozadí terminálu |
| `src/texts/mod.rs` | seznam textů, které program ukazuje, a výběr jazyka |
| `src/texts/cs.rs`, `src/texts/en.rs` | texty v češtině a angličtině |
| `src/texts/style.cs.html`, `src/texts/style.en.html` | ukázková stránka pro `--style` |
| `README.md`, `README.cs.md` | README v angličtině a češtině, ukazuje je i `--readme` |
| `src/keys.rs` | tabulka klávesových zkratek, ze které vzniká i nápověda |
| `src/session.rs` | soubor s panely pro další spuštění |
| `src/bookmarks.rs` | záložky |
| `src/history.rs` | trvalá historie a její stránka |
| `src/net.rs` | stahování, kódování češtiny, adresní řádek |
| `src/download.rs` | ukládání stahovaných souborů na disk |
| `src/page.rs` | DOM, formuláře a jejich odeslání |
| `src/pages.rs` | vnitřní stránky: domovská, nápověda, README, licence, chyby |
| `src/markdown.rs` | převod markdownu na HTML |
| `src/feed.rs` | převod kanálů RSS a Atom na seznam článků |
| `src/youtube.rs` | rozpoznání videí z YouTube a jejich stránka |
| `src/engines.rs` | vyhledávače a jejich zkratky |
| `src/search.rs` | hledání textu na stránce |
| `src/reader.rs` | hledání článku pro režim čtení |
| `src/player.rs` | zvuk, video a PDF v terminálu |
| `src/render/mod.rs` | převod HTML na řádky textu |
| `src/render/out.rs` | skládání slov do řádků a odsazení |
| `src/render/table.rs` | tabulky |
| `src/images.rs` | stahování a příprava obrázků |
| `src/drawing.rs` | kresby SVG |
| `src/js.rs` | načítání přes headless Firefox (WebDriver BiDi) |
| `src/cookies.rs` | trvalé cookies |
| `src/clipboard.rs` | kopírování do schránky |
| `src/settings.rs` | trvalá nastavení z nabídky |
| `src/storage.rs` | umístění souborů programu a jejich bezpečný zápis |
| `src/platform/mod.rs` | rozdíly mezi systémy: společná část a jazyk |
| `src/platform/unix.rs`, `src/platform/windows.rs` | práva souborů, procesy, signály, dotazy na terminál a výchozí aplikace |
| `tests/cli.rs` | testy programu z příkazové řádky |
| `build.rs` | seznam licencí použitých knihoven pro `--license` |
| `licenses/` | texty licencí, které knihovny samy nepřikládají |

## Licence

Copyright (C) 2026 Michal Šára

Pavouk je svobodný software pod licencí [GPL-3.0](LICENSE). Licence použitých knihoven vypíše `pavouk --license`; jejich seznam vzniká sám při každém sestavení.

## 🧑‍💻 Autor

- [Více o autorovi](https://www.michalsara.cz)

## ☕ Pokud se ti tento repozitář líbí, můžeš **[mi koupit kafe](https://www.buymeacoffee.com/michalsara)**. Díky!
