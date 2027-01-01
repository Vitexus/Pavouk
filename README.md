<a href="https://www.buymeacoffee.com/michalsara" target="_blank"><img src="https://cdn.buymeacoffee.com/buttons/v2/default-red.png" alt="Buy Me A Coffee" width="217" height="60"></a>

<p align="center">
  <img src="assets/logo-8bit-napis.png" alt="Pavouk logo" width="432">
</p>

**English** | [Česky](README.cs.md)

# Pavouk

A text web browser for the terminal. It is written in Rust on top of [Ratatui](https://ratatui.rs) and renders HTML by itself, without CSS and JavaScript.

*Pavouk* means “spider” in Czech.

## Screenshots

Click an image to enlarge it.

<table>
  <tr>
    <td width="50%" align="center">
      <a href="assets/screen-01.webp"><img src="assets/screen-01.webp" alt="Home page with search and a list of bookmarks"></a><br>
      Home page with bookmarks
    </td>
    <td width="50%" align="center">
      <a href="assets/screen-02.webp"><img src="assets/screen-02.webp" alt="An article in reader mode with headings and an image"></a><br>
      Reader mode
    </td>
  </tr>
  <tr>
    <td width="50%" align="center">
      <a href="assets/screen-03.webp"><img src="assets/screen-03.webp" alt="Audio window with volume bars in the middle of a page"></a><br>
      Audio player
    </td>
    <td width="50%" align="center">
      <a href="assets/screen-04.webp"><img src="assets/screen-04.webp" alt="Window with a YouTube video in the middle of a page"></a><br>
      Video player, YouTube included
    </td>
  </tr>
</table>

## Features

- tabs, bookmarks and search on the page, which does not mind missing accents
- persistent history and an address bar that suggests pages from it and from bookmarks
- a choice of search engines with shortcuts, such as `w spider` for Wikipedia
- page outline for jumping to a heading
- formatted Markdown files, both local and from the web
- RSS and Atom feeds as a list of articles with previews, podcasts play right from it
- optional restoring of tabs on the next start
- forms and persistent cookies
- PNG, JPEG, GIF, WebP and SVG images, including drawings embedded in the page, through the sixel, kitty or iTerm2 protocol, made of characters elsewhere
- downloading files in the background
- audio, video and PDF documents right in the terminal through optional programs, otherwise in the default app
- YouTube videos through `mpv` and `yt-dlp`, both on their own page and embedded elsewhere
- reader mode, which shows only the text of an article without the rest of the page
- loading a page including JavaScript through headless Firefox
- a settings menu that remembers your choices for the next start
- light and dark theme that adapts to the terminal by itself
- interface in Czech and English
- printing a page as plain text (`--dump`)

## Supported systems

| System | Status |
| --- | --- |
| Linux | supported |
| macOS | supported |
| Windows | supported, best in [Windows Terminal](https://aka.ms/terminal) |

## Installation

### Homebrew

On macOS and Linux (both x86_64 and ARM), Pavouk can be installed with [Homebrew](https://brew.sh) from [its own tap](https://github.com/MikeshCZ/homebrew-tap):

```sh
brew tap MikeshCZ/tap
brew install pavouk
```

If Homebrew refuses to install from an untrusted tap, allow it with `brew trust MikeshCZ/tap` and repeat the installation.

To install a new version, run `brew update` and `brew upgrade pavouk`. Linux needs glibc 2.35 or newer, Homebrew installs OpenSSL by itself.

### Prebuilt program

Archives for Linux, macOS and Windows (both x86_64 and ARM) are in the [releases on GitHub](https://github.com/MikeshCZ/Pavouk/releases). Unpack one and move the `pavouk` file to a folder in your `PATH`, such as `~/.local/bin`. Linux needs OpenSSL 3 and glibc 2.35 or newer.

The program is not signed with an Apple certificate. If macOS refuses to run it, allow it with:

```sh
xattr -d com.apple.quarantine pavouk
```

On Windows, unpack the zip and move `pavouk.exe` to a folder in your `PATH`. You do not have to install anything else. The program is not signed here either, so the SmartScreen filter may stop it when you first run it. Allow it in PowerShell with:

```powershell
Unblock-File pavouk.exe
```

### From source

You need [Rust](https://www.rust-lang.org/tools/install) 1.90 or newer, and on Linux also a C compiler, the OpenSSL development files and `pkg-config`:

```sh
sudo pacman -S --needed base-devel openssl               # Arch Linux and derived distributions
sudo apt install build-essential libssl-dev pkg-config   # Debian and Ubuntu
```

On Windows, Rust needs the Visual C++ tools, `rustup` offers to install them by itself. OpenSSL is not needed there.

In the project folder, run:

```sh
cargo install --path . --locked
```

### Optional programs

Pavouk works without them too. Just install them, it finds them by itself.

| Program | What it is for | When it is missing |
| --- | --- | --- |
| [mpv](https://mpv.io) | audio and video in the terminal | the default app opens them |
| [yt-dlp](https://github.com/yt-dlp/yt-dlp) and [Deno](https://deno.com) | YouTube videos in `mpv` | the default app opens them |
| [tdf](https://github.com/itsjunetime/tdf) | PDF documents in the terminal | the default app opens them |
| [Firefox](https://www.mozilla.org/firefox/) | pages that need JavaScript (the `J` key) | the `J` key does not work |

```sh
brew install mpv yt-dlp deno tdf             # Homebrew on macOS and Linux
sudo pacman -S mpv yt-dlp deno tdf firefox   # Arch Linux and derived distributions
sudo apt install mpv                         # Debian and Ubuntu
```

On Windows, use winget and open a new terminal after the installation:

```powershell
winget install mpv-player.mpv-CI.MSVC
winget install yt-dlp.yt-dlp
winget install DenoLand.Deno
winget install Mozilla.Firefox
```

YouTube changes often and older versions of `yt-dlp` stop working with it, so keep it up to date. The Debian and Ubuntu packages tend to be outdated, install it there according to [its instructions](https://github.com/yt-dlp/yt-dlp/wiki/Installation).

Where `tdf` is not packaged, follow [its README](https://github.com/itsjunetime/tdf#installation). On Windows, `tdf` [does not work yet](https://github.com/itsjunetime/tdf/issues/167), so do not install it there. PDF then opens in the default app.

### Terminal

Real images, sharp video and PDF in `tdf` need a terminal with a graphics protocol, such as Kitty, Ghostty, WezTerm, iTerm2 or Windows Terminal 1.22 and newer. Elsewhere, images and video are made of characters and PDF opens in the default app. `mpv` can show sharp video through the kitty protocol, and through sixel only in builds that support it. The Windows build from winget does not, so video in Windows Terminal is made of characters.

## Usage

```sh
pavouk                                   # home page
pavouk en.wikipedia.org                  # address, file or search terms
pavouk w spider                          # search with a shortcut, here on Wikipedia
pavouk page.html                         # a file in the current folder takes precedence over the web
pavouk --reader en.wikipedia.org         # start in reader mode
pavouk --dump --width 80 michalsara.cz   # print as text, can be combined with --reader
pavouk --download-dir ~/Data             # where to save downloaded files until you quit
pavouk --style                           # sample of all styles and elements it can show
pavouk --readme                          # this description right in Pavouk
pavouk --license                         # licenses of Pavouk and all the libraries it uses
pavouk --version                         # version number
```

### Controls

The same overview is shown in the program with `?` or `F1`. The shortcuts are based on vim and browsers with similar controls. In pairs such as `gg`, press the keys one after another; after the first one, the options appear at the bottom and `Esc` cancels it.

**Moving around the page**

| Key | Action |
| --- | --- |
| `j` / `k`, `↓` / `↑`, mouse wheel | scroll by lines |
| Space, `PgDn`, `Ctrl+F` / `PgUp`, `Ctrl+B` | scroll by pages |
| `d` / `u`, `Ctrl+D` / `Ctrl+U` | scroll by half pages |
| `gg` / `G`, `Home` / `End` | top / bottom of the page |
| `m` | skip to the main content |
| `go` | page outline: pick a heading with the keys or a click and jump to it, `/` searches in it |
| `zr` | reader mode: only the article without the rest of the page, stays on for other pages |
| `/`, then `n` / `N` | search the page regardless of case and accents, next / previous match |

**Addresses, links and forms**

| Key | Action |
| --- | --- |
| `o`, `:`, `Ctrl+L` | enter an address or a search term, also with a search engine shortcut; suggests bookmarks and history |
| `e` | edit the current address |
| `Tab` / `Shift+Tab` | next / previous link or field |
| `Enter`, click | open a link, edit a field, press a button, play audio or video |
| `i` | type into the selected text field, or the first one on the page |
| `f` | number the links on the screen and pick one by its number |
| `s` | submit the form with the selected field |
| `H` / `L`, `h` / `l`, `←` / `→`, `Backspace` (back) | back / forward |
| `gh` | home page |
| `r` | reload (press twice for the result of a form) |
| `J` | load the page in Firefox, including JavaScript |
| `gf` | open the RSS or Atom feed offered by the page |
| `yy` | copy the page address to the clipboard |
| `gx` | open a link, audio, video, PDF or the whole page in the default app |
| `gd` | download the selected link, audio, video or PDF |
| `gc` | cancel the most recently added download |
| `Esc` | cancel loading or selection |

**Tabs**

| Key | Action |
| --- | --- |
| `O`, `t`, `Ctrl+T` | new tab |
| `F` | open a link by its number in a new background tab |
| `T`, middle mouse button | open the selected link / the link under the mouse in a new background tab |
| `gT` / `gt`, `,` / `.`, `Ctrl+PgUp` / `Ctrl+PgDn` | previous / next tab |
| `Alt+1` to `Alt+9`, click | go to a tab |
| `x`, `Ctrl+W` | close the tab |
| `X` | reopen a closed tab |

**Other**

| Key | Action |
| --- | --- |
| `b` / `B` | add or remove a bookmark / list of bookmarks |
| `gi` | history of visited pages |
| `zi` | images on, made of characters, or off |
| `zw` | change the text width |
| `zt` | switch between the light and dark theme |
| `S` | settings |
| `C` `C` | delete all stored cookies (the second press confirms) |
| `q`, `:q` | quit, asks first when a download is running or several tabs are open that will not be restored |
| `Ctrl+C` | quit without asking |

Copying with `yy` uses `pbcopy` on macOS, `wl-copy`, `xclip` or `xsel` on Linux, and the system clipboard directly on Windows. Over SSH, or when these programs are missing, it asks the terminal to copy (OSC 52). The terminal has to support and allow it, and tmux also needs `set -g set-clipboard on`.

To select text in the terminal, hold Shift while using the mouse. On macOS, hold Option in iTerm2 and Fn in Terminal.

### Settings

The `S` key opens a menu with the main settings. Pick a row with the arrows, change it to the next option with `Enter` or Space and to the previous one with `←`, and close the menu with `Esc`. A mouse click changes a row too.

| Setting | Default | Other options | Keys on the page |
| --- | --- | --- | --- |
| Images | on | made of characters, off | `zi` |
| Text width | up to 100 characters | whole window | `zw` |
| Reader mode | off | on | `zr` |
| Theme | same as terminal | dark, light | `zt` |
| Video in terminal | automatic | made of characters | |
| Restore tabs | off | on | |
| History | one year | one month, off, no limit | |
| Delete history | | | |
| Download to | the system folder for downloads | any folder | |
| Search engines | DuckDuckGo | your own list, see [Search engines](#search-engines) | |
| Language | same as system | Čeština, English | |

A change in the menu applies at once and is kept for the next start. The `zi`, `zw`, `zr` and `zt` keys only last until you quit.

Images “made of characters” are coarser, but they work in every terminal. They are useful when the real ones look wrong. A terminal without graphics always makes them of characters, so the menu does not offer this option there.

A picture with transparent surroundings that would vanish on the page background, such as a black diagram in a dark terminal, gets a light underlay. On a light background, a light drawing gets a dark one.

With **Theme** set to “same as terminal”, Pavouk asks the terminal for its background color on start, picks text colors to match and leaves the background alone. A change made in the terminal while Pavouk runs only shows after you restart Pavouk. If the terminal does not answer, the `COLORFGBG` variable decides, and without it the background is taken as dark. The dark and light themes color the background too, so they work in any terminal. The players and `tdf` have their own colors.

If a video does not show or the picture is broken, set **Video in terminal** to “made of characters”. `mpv` then runs with `--vo=tct`, which works in every terminal, and audio plays without a window. The automatic output depends on the terminal: `--vo=kitty,tct`, `--vo=sixel,tct`, or just `--vo=tct`.

The language also applies to `--help`, error messages and this README. “Same as system” follows the `LC_ALL`, `LC_MESSAGES` and `LANG` variables, and the system settings on macOS and Windows when they name no language. On a Czech system it means Czech, on any other English. Websites that come in several languages are asked for the same one; only pages loaded with `J` follow the language of Firefox.

With **Restore tabs** on, starting without an address brings back the tabs that were open last time. Pavouk remembers their addresses and roughly where you were on the page, but not the back and forward history. Only the tab on the screen loads right away, the others when you switch to them. Tabs are also saved while Pavouk runs, so they come back even after you close the terminal. If you start Pavouk with an address, it opens only that and keeps the saved tabs for the next time. Likewise, a second Pavouk running next to the first one starts with the home page and does not save its tabs. Turning the setting off deletes the saved tabs when you quit.

### Search engines

Anything in the address bar that does not look like an address is searched with the default search engine. When the text starts with a shortcut and a space, the engine of that shortcut is used: `w spider` searches Wikipedia. The same works in a new tab, on the home page and on the command line. A shortcut alone, without a search term, is searched as an ordinary word.

| Shortcut | Search engine |
| --- | --- |
| `d` | DuckDuckGo |
| `w` | Wikipedia in the language of the interface |
| `sz` | Seznam (Czech) |
| `br` | Brave |
| `gh` | GitHub repositories |

A shortcut takes precedence over an ordinary word, so `d minor scale` searches DuckDuckGo for “minor scale”. If that bothers you, change the shortcut, or type another one before the text, such as `d d minor scale`.

To edit the list, use the **Search engines** row in the settings. `Enter` changes the selected engine, `a` adds a new one, `d` deletes it and Space makes it the default. When editing, Pavouk asks for the shortcut, name and address one by one. To find the address, search for something on the website and replace the search term in the address of the results with `%s`, for example `https://www.example.com/search?q=%s`. `%l` is replaced with the language of the interface, `cs` or `en`.

The search engine has to work without JavaScript and cookie consent, which Google, for example, does not.

### History and suggestions

`gi` opens the history of visited pages, grouped by day with the newest first. It is an ordinary page, so `/` searches it, the `go` outline jumps between days and entries can be opened in a new tab too. One page holds a thousand entries, a link at the end leads to older ones. A page opened several times in one day is listed only once.

Pavouk saves the address, title and time of every page it loads. The exceptions are internal pages, results of submitted forms and tabs restored on start. The **History** row in the settings decides how long the entries are kept. Older ones are deleted on the next start. With history off, nothing new is saved, but the existing entries stay until you delete them with the **Delete history** row, which asks first.

From the second character on, the address bar shows up to six matching bookmarks and pages from the history. Parts of words from the title or address are enough, in any order and without accents. Bookmarks and pages opened often and recently come first. Pick a suggestion with the arrows, `Tab` or a click; you can still edit it before you confirm it. Until you pick one, `Enter` opens exactly what you typed.

### RSS and Atom feeds

A feed is shown as a list of articles, with an RSS icon before its title in the header and in bookmarks. The icon needs a font from [Nerd Fonts](https://www.nerdfonts.com), other fonts show an empty box or a question mark instead. Each has a title linking to the website, a preview image, the date, the author and a short excerpt. The `go` keys open an outline with the titles of all articles. Audio and video, mostly in podcasts, play when you press `Enter` on `[▶ audio]` or `[▶ video]`.

Websites often link to their feed only in the page header, where the link is not visible. The `gf` keys open such a feed, and when the website offers more of them, they let you pick one. You can also enter the address of a feed directly, or a path to a file. A feed can be bookmarked like any other page, and `r` shows its new articles.

### Audio, video and PDF

While you play media or read a PDF, `mpv` or `tdf` takes over the terminal and its own keys apply. Press `q` to return to the page.

In a terminal with the kitty protocol (Kitty, Ghostty, iTerm2), video and audio play in a window in the middle of the page, video in at most 1280×720. For audio, the window shows the title, the time and bars with the volume of individual pitches. Over SSH, and wherever the terminal does not support shared memory, the window is smaller and video has at most 30 frames per second. In other terminals, in tmux and with an older `mpv`, playback takes up the whole screen. Settings from `mpv.conf` are not used in the window.

The page of a YouTube video shows only its title, author, thumbnail and the beginning of the description. The video is not downloaded in advance, `mpv` plays it straight from the web in at most 720p. It takes `yt-dlp` a few seconds to find it.

Pavouk first downloads PDFs from the web, up to 200 MB, and uses its cookies for that. This way, documents behind a login open too. The downloaded file is deleted when you close it.

### Downloading files

`gd` downloads the target of the link you select with `Tab`. Audio, video and PDF embedded in a page can be downloaded the same way. An open image and the notice about a file that Pavouk cannot show can be selected with `Tab` too. It cannot download YouTube videos.

Files download in the background. The bottom right corner shows how many files are being downloaded and how much of them is done, and the path to the file appears at the bottom when it is finished. `gc` cancels the most recently added download, press it again for the older ones. The server chooses the name, otherwise it comes from the address. An existing file is never overwritten, the new one gets a number, such as `file (1).zip`. Until the download finishes, the data goes to a file ending in `.part`. The unfinished file is deleted when the download is cancelled or fails, and when you quit Pavouk.

To change the folder, use the **Download to** row in the settings. Enter a full path or a path starting with `~/`; empty means the default. The `--download-dir` option takes precedence, but only lasts until you quit.

### Stored data

| | Linux | macOS | Windows |
| --- | --- | --- | --- |
| Bookmarks, history, cookies and tabs to restore | `~/.local/share/pavouk` | `~/Library/Application Support/pavouk` | `%APPDATA%\pavouk\data` |
| Settings | `~/.config/pavouk/settings.json` | `~/Library/Application Support/pavouk/settings.json` | `%APPDATA%\pavouk\config\settings.json` |
| Temporary Firefox profile, downloaded PDFs and samples | `~/.cache/pavouk` | `~/Library/Caches/pavouk` | `%LOCALAPPDATA%\pavouk\cache` |

## Limitations

- A page loaded with `J` is not live, it is just a snapshot taken after its scripts have run.
- Firefox started with `J` does not know the cookies from Pavouk, so logins do not carry over to it.
- CSS and file uploads are not supported.
- SVG drawings colored by the page style may have different colors. Animations in them are not played.
- Players that a page builds with JavaScript cannot be started. YouTube is an exception, but without search, playlists and comments.
- You cannot browse pages while playing media or reading a PDF.
- Reader mode only guesses what the article is, so on some websites something may be missing or left over.
- If Pavouk is killed on macOS, Firefox started with `J` may keep running in the background.
- On Windows, pasted text is taken as typed on the keyboard, so a line break in it confirms the address or field.
- The output of `--dump` is in UTF-8. To pass it to another command in PowerShell, first set `[Console]::OutputEncoding = [Text.UTF8Encoding]::new()`, otherwise accented letters break.

## Development

```sh
cargo run -- en.wikipedia.org     # debug build
cargo test
cargo clippy --all-targets
```

The `.vscode` folder has debugging (F5) and tasks for debug and release builds ready. They need the rust-analyzer and CodeLLDB extensions.

The code is commented in Czech. The [Czech README](README.cs.md) describes the individual source files.

## License

Copyright (C) 2026 Michal Šára

Pavouk is free software under the [GPL-3.0](LICENSE) license. `pavouk --license` prints the licenses of the libraries it uses; the list is made automatically with every build.

## 🧑‍💻 Author

- [More about the author](https://www.michalsara.cz)

## ☕ If you like this repository, you can **[buy me a coffee](https://www.buymeacoffee.com/michalsara)**. Thanks!
