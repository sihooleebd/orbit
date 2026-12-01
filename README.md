```
   ____  ____  ____  __________
  / __ \/ __ \/ __ )/  _/_  __/
 / / / / /_/ / __  |/ /  / /   
/ /_/ / _, _/ /_/ // /  / /    
\____/_/ |_/_____/___/ /_/     
```

# ◈ Orbit

A beautiful **music player for your terminal** that makes a local library feel alive. It brings the best parts of streaming apps to music you own: a **radio of similar songs** picked by listening to the audio itself (fully offline, no accounts), gapless playback, a real 10-band EQ, synced lyrics, sharp album art and media keys.

Built in Rust with [ratatui](https://ratatui.rs) and [rodio](https://github.com/RustAudio/rodio). Runs on macOS and Linux.

<p align="center"><img src="assets/overview.png" width="860" alt="The Library: the folder tree, and a folder's tracks as cards with their covers"></p>

- **Radio**: orbit fingerprints every track in the background (MFCC timbre plus spectral features) and plays what sounds alike. `M` starts a radio from the selected track, album or artist, in any language, the same one, or only others; the **Radio** smart playlist fills itself from what you've been playing.
- **Library**: browse a folder tree (every folder open, only those with music; a folder plays everything under it), artists, albums, genres, years or all tracks, with 10 sort orders. Click an artist or album name anywhere to open it here. Tags are read from the files, and when they're missing orbit falls back to file names ("003 - King Gnu - 白日"). Metadata is cached, so startup is instant, and files you add, remove or retag show up within a minute on their own.
- **Tag editor**: `e` fixes the title, artist, album, album artist, genre, year and track number of a track, or of a whole album at once.
- **Search**: fzf-style fuzzy search across title, artist, album and file name. It has field filters (`a:yoasobi y:2019-`) and treats katakana and hiragana, full-width and half-width characters, and accented letters as equal.
- **Playback**:
  - gapless, with exact seeking (keys, `:seek 1:23`, `:seek 50%`, or clicking the progress bar)
  - shuffle (every track once per cycle), repeat off / all / one, stop after the current track
  - A-B loop, sleep timer, speed 0.25×–4×
  - volume up to 150 %, ReplayGain, short fades on pause and resume
- **10-band equalizer**: 14 presets plus custom curves. Changes apply live, without glitches.
- **Now Playing**: big album art next to the details (format, plays and skips, track N of M, when it was added and last played), the lyrics, an **Up next** list with covers, and the visualizer.
- **Album art**: full resolution in kitty, Ghostty, WezTerm, iTerm2 and sixel terminals, on every track card (Library, Queue, Playlists, Up next) and in the player bar; truecolor half-blocks elsewhere. `c` turns them all off. Tracks without a cover get a generated one.
- **Lyrics**: synced `.lrc` lyrics highlight along with the song, **word by word like karaoke** when they have word timings, with per-track timing offsets. `L` looks up missing ones on [lrclib.net](https://lrclib.net), word timings included where it has them. Shift_JIS, EUC-JP, EUC-KR and GBK lyric files are decoded correctly.
- **Visualizer**: six styles (bars, mirror, blocks, wave oscilloscope, stereo VU meters, and a cassette deck whose tape winds from reel to reel as the song plays, its waveform on the tape), fully tunable, plus a mini spectrum in the player bar.
- **Queue and playlists**:
  - play next, enqueue, reorder, save the queue as a playlist; `u` (or ▤ in the player bar) shows what plays next from any tab
  - M3U8 playlists (it also finds `.m3u` files in your music folders)
  - smart lists: Favorites, Most Played, Recently Played, Recently Added, Never Played, Radio
- **Download**: `w` (or `:download <url>`) fetches audio as mp3 with [yt-dlp](https://github.com/yt-dlp/yt-dlp), tags and cover art included, straight into your library.
- **Customizable**:
  - 32 themes plus per-slot color overrides
  - Nerd Font, Unicode or ASCII icons
  - track cards with covers, or a compact layout with tables (13 columns to choose from)
  - 5 border styles, 5 progress-bar styles
  - every key can be remapped, including to `:commands`
  - the config reloads live
- **Control from anywhere**: hardware media keys and the system Now Playing panel with the cover (Control Center and the lock screen, MPRIS on Linux), plus `orbit ctl next` and `orbit ctl status "{artist} - {title}"` for hotkeys and status bars. Desktop notifications, terminal title, mouse support, and session restore (queue, position, EQ, modes).

## Install

**Homebrew** (macOS and Linuxbrew) — pulls in the system libraries for you:

```sh
brew install sihooleebd/tap/orbit
```

**Cargo:**

```sh
cargo install --git https://github.com/sihooleebd/orbit --tag v0.3.7
```

Or from a local clone (re-run to update):

```sh
cargo install --path .          # puts `orbit` in ~/.cargo/bin
```

**Linux**, when building with cargo, also needs the ALSA and D-Bus development
packages (Homebrew handles these itself):

```sh
sudo apt install libasound2-dev libdbus-1-dev pkg-config        # Debian/Ubuntu
sudo dnf install alsa-lib-devel dbus-devel pkgconf-pkg-config   # Fedora
```

Formats: MP3, FLAC, WAV, AAC/M4A/MP4 and Ogg Vorbis are built in. If `ffmpeg` is installed, anything it can decode works too (Opus, ALAC, AIFF, WMA, …). Downloads need `yt-dlp` on your `PATH`, and online lyrics need `curl`.

## Quick start

```sh
orbit                          # scans ~/Music (change [library] dirs in the config)
orbit ~/Music/LocalFiles/Jpop  # play a folder right away
orbit --volume 40%             # start quieter
```

Inside orbit: `?` shows every key and command, `/` searches, `:` opens the command line. Tabs: `1` Library · `2` Queue · `3` Playlists · `4` Settings (the equalizer is one of its pages). Click the player bar (or press `0`) to open Now Playing, and again to go back. A big terminal window looks best. In VS Code, maximize the terminal panel or run "Terminal: Move Terminal into Editor Area".

## Screenshots

Now Playing (click the player bar) with album art, synced lyrics, what's next and the visualizer (`v` flips through the styles, down to the cassette deck), and the Queue:

<table>
  <tr>
    <td width="50%"><img src="assets/now-playing.png" width="100%" alt="Now Playing with album art, synced lyrics, Up next and the wave visualizer"></td>
    <td width="50%"><img src="assets/queue.png" width="100%" alt="The queue as track cards with covers"></td>
  </tr>
</table>

A radio from one track (`M`), and fuzzy search (`/`) across Japanese, Korean and romanized names:

<table>
  <tr>
    <td width="50%"><img src="assets/radio.png" width="100%" alt="A radio queue of similar-sounding tracks"></td>
    <td width="50%"><img src="assets/search.png" width="100%" alt="Fuzzy search results"></td>
  </tr>
</table>

The equalizer (a page of Settings) and the help screen (`?`):

<table>
  <tr>
    <td width="50%"><img src="assets/equalizer.png" width="100%" alt="The equalizer page of Settings, with the presets"></td>
    <td width="50%"><img src="assets/help.png" width="100%" alt="The help screen"></td>
  </tr>
</table>

### Themes

32 built in; `ctrl+t` cycles them live, `orbit --list-themes` shows them all:

<table>
  <tr>
    <td align="center" width="20%"><img src="assets/themes/orbit.png" width="100%"><br><sub>orbit</sub></td>
    <td align="center" width="20%"><img src="assets/themes/ember.png" width="100%"><br><sub>ember</sub></td>
    <td align="center" width="20%"><img src="assets/themes/catppuccin-mocha.png" width="100%"><br><sub>catppuccin-mocha</sub></td>
    <td align="center" width="20%"><img src="assets/themes/tokyo-night.png" width="100%"><br><sub>tokyo-night</sub></td>
    <td align="center" width="20%"><img src="assets/themes/dracula.png" width="100%"><br><sub>dracula</sub></td>
  </tr>
  <tr>
    <td align="center" width="20%"><img src="assets/themes/nord.png" width="100%"><br><sub>nord</sub></td>
    <td align="center" width="20%"><img src="assets/themes/gruvbox-dark.png" width="100%"><br><sub>gruvbox-dark</sub></td>
    <td align="center" width="20%"><img src="assets/themes/rose-pine.png" width="100%"><br><sub>rose-pine</sub></td>
    <td align="center" width="20%"><img src="assets/themes/kanagawa.png" width="100%"><br><sub>kanagawa</sub></td>
    <td align="center" width="20%"><img src="assets/themes/catppuccin-latte.png" width="100%"><br><sub>catppuccin-latte</sub></td>
  </tr>
</table>

## Keys

These are the defaults. Rebind them on the Settings tab's key pages (enter, then the new key) or in `[keys]`; `orbit keys` lists your current bindings.

| Key | Action |
|---|---|
| `q` `ctrl+c` | quit |
| `?` · `/` · `:` | help · search · command line |
| `1`–`4` · `[` `]` · `0` | switch tab · previous / next tab · Now Playing (or click the player bar) |
| `j` `k` `↑` `↓` · `g` `G` · `ctrl+d` `ctrl+u` | move · top / bottom · page down / up |
| `h` `l` `←` `→` · `tab` | switch pane (library: browse → groups → tracks) |
| `enter` · `esc` | play / open · back / close |
| `o` | jump to the playing track |
| `space` · `S` | play / pause · stop |
| `n` · `p` | next · previous (restarts the track if it's past 3 s) |
| `.` `,` (`shift+→` `shift+←`) · `>` `<` | seek ±5 s · ±30 s |
| `+` `-` · `m` | volume · mute |
| `}` `{` · `\` | faster / slower · normal speed |
| `s` · `r` · `x` | shuffle · repeat off/all/one · stop after this track |
| `B` · `Z` | A-B loop (set A, set B, clear) · sleep timer (15…90 min, end of track, off) |
| `a` · `i` · `A` · `M` · `u` | enqueue · play next · enqueue the whole list · radio from the selection · what plays next (a popup over the player bar) |
| `d` · `K` `J` · `D` · `X` | remove · move up / down · clear queue · shuffle the queue in place |
| `f` · `P` · `N` · `R` · `W` | favorite · add to playlist · new playlist · rename · save queue as playlist |
| `t` `T` · `b` · `U` · `w` · `e` | sort / reverse · browse mode · rescan · download · edit tags |
| `v` · `y` · `L` · `c` | visualizer style · lyrics · look up lyrics online · album art |
| `(` `)` · `Y` | lyrics timing ∓250 ms · sync the lyrics by tapping along |
| `E` · `ctrl+n` `ctrl+p` | EQ on/off · next / previous preset (on its Settings page: `h` `l` pick a band, `j` `k` adjust it) |
| `ctrl+t` · `ctrl+e` · `ctrl+b` · `ctrl+v` | next theme · elapsed/remaining time · compact layout (tables instead of track cards) · mini visualizer |
| `ctrl+r` · `ctrl+l` | reload config · redraw |

Mouse:
- click a tab, row or button
- click the player bar to open Now Playing, and again to go back
- click an artist or album name to open it in the Library
- double-click to play
- scroll lists, the lyrics or the volume
- click the progress bar to seek
- drag the EQ sliders

## Commands

The same language works in the `:` prompt, in `orbit ctl …`, and in key bindings (`"F2" = ":vol 30"`). Run `orbit commands` for the full list.

```
play [file|folder|search text]    seek <+10|-10|1:23|50%>      vol <50|+5|-5|reset>     mute [on|off]
speed <1.25|+0.1|reset>           shuffle [on|off]             repeat [off|all|one]     stopafter [on|off]
sleep <30|1h30m|end|off>          loop <a|b|clear>             eq <on|off|PRESET|band N DB|preamp DB|reset>
theme [name]  vis [bars|mirror|blocks|wave|vu|cassette]  sort <key> [asc|desc]  view <folders|artists|…>
goto <tab>    add <path>…   clear   save <name>   load <name>   playlist new|delete|rename …   search <text>
rescan   radio [sameLang|diffLang|anyLang]   download <url> [folder]   lyrics offset <ms|+ms|-ms|reset>   fav [on|off]   status [format]
reload   help   quit
```

The command line also accepts aliases (`volume`, `v`, `unmute`, `skip`, `previous`, `dl`, `similar`, …) and completes with `tab`. It also completes theme, preset and playlist names, plus files and folders after `add` or `play ~/…`.

## Radio

The first time orbit sees your library it listens to each track in the background (the `≈` percentage in the top bar). Each track's fingerprint is cached, so this happens once per file.

- `M` on a track plays it, then the 50 tracks that sound most like it. On an album, artist or playlist, the radio follows the sound of all of it.
- `:radio` (or `orbit ctl radio`) starts one from the playing track and keeps it playing.
- The **Radio** smart playlist holds what sounds like your recent and most played tracks.
- `:radio sameLang` keeps to the language of what it started from, `:radio diffLang` plays only other languages, `:radio anyLang` lifts the rule. `M` remembers the last one. This needs `online = true` under `[lyrics]`: orbit reads each song's language from its lyrics (and from titles in Japanese, Korean or other telling scripts), so it learns more as lyrics come in. Now Playing shows the language it found.

## Download

`w` opens `:download `; paste a URL (a video or a whole playlist) and press enter. orbit runs yt-dlp in the background (`⇣` in the top bar shows playlist progress), saves mp3s with tags and cover art into `Downloads` in your first music folder, and rescans. Name another folder with `:download <url> Lofi Mix`. Already-downloaded items are skipped.

## Editing tags

`e` opens the tag editor for the selection: a track, or every track of the album, artist or playlist selected in the left pane. Fields the tracks disagree on read *(mixed)* and are left alone unless you type in them. `tab` and `↑` `↓` move between fields, `enter` saves, `esc` cancels.

orbit writes a copy of each file and swaps it in, so the playing track carries on and a failed write leaves the file untouched. The library updates by itself.

## Search syntax

- Words separated by spaces must all match, in any order: `yoru yoasobi`.
- `'exact`, `^prefix`, `suffix$`, `!exclude`.
- Field filters: `t:` title, `a:` artist, `al:` album, `g:` genre, `p:` path, `y:2020`, `y:2010-2019`, `y:2015-`, `y:-1999`.
- Case, accents (é = e), full-width vs half-width, and katakana vs hiragana (ヨルシカ = よるしか) are ignored.
- File names are searched too, so romanized names find songs tagged in Japanese.
- In the results: `enter` plays now, `tab` enqueues, `alt+enter` plays next.

## Remote control and status bars

Media keys and the system Now Playing panel (macOS Control Center and lock screen, MPRIS on Linux) work out of the box. For everything else:

```sh
orbit ctl toggle            # bind these to global hotkeys (Raycast, skhd, Shortcuts, …)
orbit ctl next
orbit ctl vol +5
orbit ctl play ~/Music/LocalFiles/Kpop
orbit ctl status "{icon} {artist} - {title} [{position}/{duration}]"
```

Placeholders:
- from the track: `{title} {artist} {album} {album_artist} {year} {genre} {track} {disc} {duration} {file} {path} {folder} {format} {bitrate} {sample_rate} {channels}`
- from the player: `{state} {icon} {position} {remaining} {volume} {speed} {shuffle} {repeat} {queue}`
- fallbacks and width: `{year|n/a}` (fallback), `{title:.30}` (cut to 30 columns), `{volume:>3}` (right-align), and `{{` for a literal brace

A tmux status line, for example:

```tmux
set -g status-right '#(orbit ctl status "{icon} {title:.30} - {artist:.20}" 2>/dev/null)'
```

`orbit ctl` exits with status 1 when orbit isn't running or the command fails, so scripts can check it.

## Configuration

```sh
orbit --init-config     # writes ~/.config/orbit/config.toml, fully commented
orbit --print-config    # prints the default config
orbit check             # reports every problem in your config, with typo suggestions
orbit --list-themes     # themes with color swatches
```

The Settings tab (`4`) changes every option in place: switches, sliders with their units, choices with a preview (themes show their colors, borders their corners), the equalizer, the theme's single colors and the keys. `←` `→` adjust, `enter` toggles or asks for a value, `d` goes back to the default. Changes are written to config.toml, keeping its comments, and apply right away.

Every option is optional. Change the file by hand and press `ctrl+r` (or run `:reload`) to apply it without restarting. Some examples:

```toml
[library]
dirs = ["~/Music/LocalFiles"]
exclude = [".band/", ".logicx/", "/Voice Memos/"]   # default skips GarageBand / Logic projects

[ui]
theme = "catppuccin-mocha"
icons = "nerd"                   # needs a Nerd Font; "unicode" and "ascii" work everywhere
border = "rounded"               # rounded | plain | double | thick | none
progress = "gradient"            # line | block | segments | dots | gradient
columns = ["index", "title", "artist", "album", "year", "duration", "favorite"]   # compact layout's tables
dynamic_accent = true            # tint the accent color from the album art

[lyrics]
online = true                    # look up missing lyrics on lrclib.net automatically

[playback]
on_select = "list"               # list | single | enqueue: what enter does on a track
replaygain = "album"
fade_ms = 150

[visualizer]
mode = "cassette"
bar_width = 1
peaks = true

[keys]
"ctrl+n" = "next"
"F2" = ":vol 30"                 # any :command
"x" = "none"                     # unbind

[colors]                         # override any theme slot
accent = "#ff79c6"
gradient = ["#50fa7b", "#f1fa8c", "#ff5555"]
```

Themes: orbit (the default: deep space, cyan to magenta), ember, default (your terminal's own colors), catppuccin-mocha, catppuccin-macchiato, catppuccin-frappe, catppuccin-latte, tokyo-night, tokyo-night-day, dracula, nord, gruvbox-dark, gruvbox-light, rose-pine, rose-pine-moon, rose-pine-dawn, kanagawa, everforest, one-dark, monokai, ayu-dark, ayu-light, github-dark, github-light, nightfox, solarized-dark, solarized-light, synthwave, sakura, matrix, mono, high-contrast.

EQ presets: flat, bass-boost, bass-cut, treble-boost, vocal, loudness, pop, rock, jazz, classical, electronic, hip-hop, acoustic, night.

## Lyrics and album art

orbit looks for lyrics in this order:
1. `Song.lrc` or `Song.txt` next to `Song.mp3`
2. the folders listed in `[lyrics] dirs` (`Artist - Title.lrc`)
3. lyrics embedded in the file (including SYLT synced frames)

When none are found, `L` looks the playing track up on [lrclib.net](https://lrclib.net) and saves the result as `Song.lrc` next to the file. Apart from downloads, this is the only thing orbit does online, and it sends just the artist, title, album and length. Set `online = true` under `[lyrics]` to look up every track that has no lyrics automatically.

Synced lyrics follow playback, and `(` `)` shift the timing for the current track (orbit remembers the offset). Or press `Y` to sync them by ear: after a 3-2-1 countdown the song plays from just before the first line (from the very start if it opens with it), and you tap `space` as each of four lines starts; the lyrics take the average. `→` skips a line, `r` goes back for another try, `s` plays at half speed for more precise taps, `esc` leaves the timing as it was. Lines that share a timestamp, such as a line and its translation, highlight together. With word timings (enhanced LRC, `[00:12.00]<00:12.00>Never <00:12.40>gonna …`, or karaoke-style SYLT frames) the current line fills in as it's sung.

Album art comes from the file's embedded picture (front cover preferred), else from an image in the song's folder: one named after the track (as yt-dlp saves thumbnails), after the album, or `cover`, `folder`, `front`, `album`, `artwork` (`.jpg`, `.png`, `.webp`, …). Subfolders like `Covers/` and the album folder above `CD1/` are checked too. Black bars around video thumbnails are trimmed.

Full-resolution art needs a terminal with a graphics protocol (kitty, Ghostty, WezTerm, iTerm2, or one with sixel); inside tmux, also `set -g allow-passthrough on`. `c` hides the art.

## Files

| Path | Contents |
|---|---|
| `~/.config/orbit/config.toml` | configuration |
| `~/.local/share/orbit/state.json` | session, play counts, favorites |
| `~/.local/share/orbit/playlists/*.m3u8` | your playlists |
| `~/.cache/orbit/library.json` | metadata cache (safe to delete) |
| `~/.cache/orbit/radio.json` | radio fingerprints (safe to delete; they're computed again) |

These follow `XDG_CONFIG_HOME`, `XDG_DATA_HOME` and `XDG_CACHE_HOME` if they're set. `orbit completions zsh` (or bash, fish) prints shell completions.

## License

[MIT](LICENSE) © 2026 Benjamin Lee
