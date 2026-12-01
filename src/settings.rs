//! The Settings tab's catalog: every option, filed by what it's for and given a control that fits
//! its value (a switch, a slider with its range and unit, a list of named choices, text), plus the
//! theme's colors and the key bindings. Edits are written into config.toml with `toml_edit`, so the
//! file keeps its comments and layout; the app then reloads it.

use std::collections::BTreeMap;
use std::path::Path;

use toml_edit::{DocumentMut, TableLike};

use crate::config::DEFAULT_CONFIG;
use crate::keymap::{Action, Binding, Key, Keymap};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Unit {
    Plain,
    Percent,
    /// 0.0 to 1.0, shown as a percentage
    Fraction,
    Secs,
    Ms,
    Db,
    Hz,
    Fps,
    Speed,
    Rows,
}

#[derive(Clone, Copy, Debug)]
pub enum Control {
    Toggle,
    /// `zero` names the value 0 where it means something ("off", "as many as fit").
    Slider { min: f64, max: f64, step: f64, unit: Unit, zero: Option<&'static str> },
    /// (value as the config writes it, label)
    Choice(&'static [(&'static str, &'static str)]),
    Theme,
    Text,
    /// Several strings, edited comma-separated.
    List,
}

#[derive(Debug)]
pub struct Setting {
    /// "section.option" in config.toml
    pub key: &'static str,
    pub label: &'static str,
    pub about: &'static str,
    pub control: Control,
}

pub struct Page {
    pub name: &'static str,
    pub settings: &'static [Setting],
}

/// A page of the Settings tab: options, the equalizer, the theme's colors, or one category of key
/// bindings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PageId {
    Options(usize),
    Equalizer,
    Colors,
    Keys(&'static str),
}

/// A row of a page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Item {
    Option(&'static Setting),
    Color(&'static str),
    Key(Action),
}

impl PartialEq for Setting {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
    }
}

pub fn pages() -> Vec<PageId> {
    let mut v: Vec<PageId> = (0..PAGES.len()).map(PageId::Options).collect();
    // after Sound
    v.insert(1, PageId::Equalizer);
    v.push(PageId::Colors);
    for a in Action::ALL {
        if !v.contains(&PageId::Keys(a.category())) {
            v.push(PageId::Keys(a.category()));
        }
    }
    v
}

pub fn page_name(p: PageId) -> String {
    match p {
        PageId::Options(i) => PAGES[i].name.to_string(),
        PageId::Equalizer => "Equalizer".into(),
        PageId::Colors => "Colors".into(),
        PageId::Keys(cat) => format!("{cat} keys"),
    }
}

pub fn items(p: PageId) -> Vec<Item> {
    match p {
        PageId::Options(i) => PAGES[i].settings.iter().map(Item::Option).collect(),
        // the sliders, not a list
        PageId::Equalizer => Vec::new(),
        PageId::Colors => crate::theme::SLOTS.iter().map(|s| Item::Color(s)).collect(),
        PageId::Keys(cat) => Action::ALL.iter().filter(|a| a.category() == cat).map(|a| Item::Key(*a)).collect(),
    }
}

pub fn color_label(slot: &str) -> &'static str {
    match slot {
        "bg" => "Background",
        "fg" => "Text",
        "dim" => "Quiet text",
        "accent" => "Accent",
        "accent2" => "Second accent",
        "border" => "Borders",
        "border_focus" => "Focused border",
        "title" => "Titles",
        "sel_bg" => "Selection",
        "sel_fg" => "Selected text",
        "playing" => "Playing track",
        "progress" => "Progress",
        "progress_bg" => "Progress track",
        "error" => "Errors",
        "warn" => "Warnings",
        "ok" => "Done",
        "lyric_active" => "Current lyric line",
        "lyric" => "Other lyric lines",
        "gradient" => "Visualizer gradient",
        _ => "Color",
    }
}

/// "70%", "3 s", "+1.5 dB", "16 kHz" … (`zero` when the value is 0 and names it).
pub fn format(v: f64, unit: Unit, zero: Option<&str>) -> String {
    if let Some(z) = zero.filter(|_| v == 0.0) {
        return z.to_string();
    }
    let n = |x: f64| {
        let s = format!("{:.2}", x);
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    };
    match unit {
        Unit::Plain => n(v),
        Unit::Percent => format!("{}%", n(v)),
        Unit::Fraction => format!("{}%", n(v * 100.0)),
        Unit::Secs if v >= 60.0 && v % 60.0 == 0.0 => format!("{} min", n(v / 60.0)),
        Unit::Secs if v >= 60.0 => format!("{} min {} s", (v / 60.0).floor(), n(v % 60.0)),
        Unit::Secs => format!("{} s", n(v)),
        Unit::Ms => format!("{} ms", n(v)),
        Unit::Db if v > 0.0 => format!("+{} dB", n(v)),
        Unit::Db => format!("{} dB", n(v)),
        Unit::Hz if v >= 1000.0 => format!("{} kHz", n(v / 1000.0)),
        Unit::Hz => format!("{} Hz", n(v)),
        Unit::Fps => format!("{} fps", n(v)),
        Unit::Speed => format!("{}×", n(v)),
        Unit::Rows if v == 1.0 => "1 row".into(),
        Unit::Rows => format!("{} rows", n(v)),
    }
}

/// One slider step from `v` (clamped, on the step grid from `min`).
pub fn step(v: f64, min: f64, max: f64, step: f64, delta: f64) -> f64 {
    snap(v + step * delta, min, max, step)
}

pub fn snap(v: f64, min: f64, max: f64, step: f64) -> f64 {
    let v = (((v - min) / step).round() * step + min).clamp(min, max);
    (v * 1e6).round() / 1e6
}

pub fn find(key: &str) -> Option<&'static Setting> {
    PAGES.iter().flat_map(|p| p.settings.iter()).find(|s| s.key == key)
}

pub fn number(v: &toml::Value) -> f64 {
    v.as_float().or(v.as_integer().map(|i| i as f64)).unwrap_or(0.0)
}

/// A choice's value as written: the string, or the number.
pub fn raw(v: &toml::Value) -> String {
    v.as_str().map_or_else(|| v.to_string(), String::from)
}

/// A slider's value in the option's own type.
pub fn typed(key: &str, v: f64) -> toml::Value {
    let int = key == "ui.library_split" || lookup(&defaults(), key).is_some_and(toml::Value::is_integer);
    if int { toml::Value::Integer(v.round() as i64) } else { toml::Value::Float(v) }
}

/// The browse column's share in percent of `ui.library_split` ([browse, tracks], or an older
/// [modes, groups, tracks]).
pub fn split_share(split: &[u16]) -> i64 {
    match split {
        [.., b, t] => i64::from(*b) * 100 / (i64::from(*b) + i64::from(*t)).max(1),
        _ => 26,
    }
}

/// A setting's value in words: "on", "70%", "Per album", "~/Music, ~/Downloads" …
pub fn shown(s: &Setting, v: &toml::Value) -> String {
    match s.control {
        Control::Toggle => if v.as_bool() == Some(true) { "on" } else { "off" }.into(),
        Control::Slider { unit, zero, .. } => format(number(v), unit, zero),
        Control::Choice(choices) => {
            let raw = raw(v);
            choices.iter().find(|c| c.0 == raw).map_or(raw, |c| c.1.to_string())
        }
        Control::Theme | Control::Text => v.as_str().unwrap_or_default().to_string(),
        Control::List => v.as_array().map(|a| a.iter().filter_map(toml::Value::as_str).collect::<Vec<_>>().join(", ")).unwrap_or_default(),
    }
}

/// What a setting shows when it isn't set.
pub fn default_value(defaults: &toml::Table, s: &Setting) -> toml::Value {
    if s.key == "ui.library_split" {
        return toml::Value::Integer(split_share(&crate::config::Config::default().ui.library_split));
    }
    lookup(defaults, s.key).cloned().unwrap_or(toml::Value::Boolean(false))
}

/// Every option's default, by "section.option" (`ipc.socket`, unset by default, is "").
pub fn defaults() -> toml::Table {
    let mut cfg = crate::config::Config::default();
    cfg.ipc.socket = Some(String::new());
    toml::Table::try_from(cfg).expect("the config serializes to TOML")
}

pub fn lookup<'a>(table: &'a toml::Table, key: &str) -> Option<&'a toml::Value> {
    let (section, name) = key.split_once('.')?;
    table.get(section)?.get(name)
}

/// Set (or with None, remove so the default applies) `key` in the config file at `path`,
/// starting from the commented template if there's no file yet.
pub fn write(path: &Path, key: &str, value: Option<toml::Value>) -> Result<(), String> {
    edit(path, |doc| set(doc, key, value))
}

pub fn edit(path: &Path, f: impl FnOnce(&mut DocumentMut) -> Result<(), String>) -> Result<(), String> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => DEFAULT_CONFIG.to_string(),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    let mut doc: DocumentMut = text.parse().map_err(|e| format!("{}: {e}", path.display()))?;
    f(&mut doc)?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    std::fs::write(path, doc.to_string()).map_err(|e| format!("{}: {e}", path.display()))
}

fn table<'a>(doc: &'a mut DocumentMut, section: &str) -> Result<&'a mut dyn TableLike, String> {
    doc.entry(section).or_insert(toml_edit::table()).as_table_like_mut().ok_or_else(|| format!("[{section}] in the config isn't a table"))
}

pub fn set(doc: &mut DocumentMut, key: &str, value: Option<toml::Value>) -> Result<(), String> {
    let (section, name) = key.split_once('.').ok_or_else(|| format!("bad setting {key}"))?;
    let t = table(doc, section)?;
    match value {
        None => {
            t.remove(name);
        }
        Some(v) => {
            let mut new = to_edit(&v);
            match t.get_mut(name) {
                // in place, so the comments above the line (the key's) stay, and its spacing and a
                // trailing comment (the value's)
                Some(old) => {
                    if let Some(decor) = old.as_value().map(|o| o.decor().clone()) {
                        *new.decor_mut() = decor;
                    }
                    *old = toml_edit::Item::Value(new);
                }
                None => {
                    t.insert(name, toml_edit::Item::Value(new));
                }
            }
        }
    }
    Ok(())
}

fn to_edit(v: &toml::Value) -> toml_edit::Value {
    match v {
        toml::Value::String(s) => s.as_str().into(),
        toml::Value::Integer(i) => (*i).into(),
        // f32 options read back a hair off (0.05000000074505806): write what was meant
        toml::Value::Float(f) => ((*f * 1e6).round() / 1e6).into(),
        toml::Value::Boolean(b) => (*b).into(),
        toml::Value::Array(a) => toml_edit::Value::Array(a.iter().map(to_edit).collect()),
        other => other.to_string().into(),
    }
}

/// How a key is written in [keys]: what `display` shows, with words for the arrows.
fn key_name(k: Key) -> String {
    k.display().replace('↑', "up").replace('↓', "down").replace('←', "left").replace('→', "right")
}

fn default_keymap() -> Keymap {
    Keymap::new(&BTreeMap::new()).0
}

/// Drop the [keys] entries for which `drop(key, value)` holds.
fn drop_entries(t: &mut dyn TableLike, drop: impl Fn(Key, &str) -> bool) {
    let names: Vec<String> = t
        .iter()
        .filter(|(name, item)| Key::parse(name).is_some_and(|k| drop(k, item.as_str().unwrap_or_default().trim())))
        .map(|(name, _)| name.to_string())
        .collect();
    for n in names {
        t.remove(&n);
    }
}

/// Bind `key` to `action` (taking it from whatever it did before).
pub fn bind(doc: &mut DocumentMut, key: Key, action: Action) -> Result<(), String> {
    let t = table(doc, "keys")?;
    drop_entries(t, |k, _| k == key);
    if default_keymap().binding(&key) != Some(&Binding::Action(action)) {
        t.insert(&key_name(key), toml_edit::value(action.name()));
    }
    Ok(())
}

/// Unbind every key `current` binds to `action`.
pub fn unbind(doc: &mut DocumentMut, action: Action, current: &Keymap) -> Result<(), String> {
    let keys = current.bound(action);
    let t = table(doc, "keys")?;
    drop_entries(t, |k, _| keys.contains(&k));
    let defaults = default_keymap();
    for k in keys.into_iter().filter(|k| defaults.binding(k).is_some()) {
        // without an entry the key would fall back to its default binding
        t.insert(&key_name(k), toml_edit::value("none"));
    }
    Ok(())
}

/// Back to the default keys of `action`: drop the entries binding other keys to it and those that
/// moved or unbound its default keys.
pub fn reset_keys(doc: &mut DocumentMut, action: Action) -> Result<(), String> {
    let own = default_keymap().bound(action);
    let t = table(doc, "keys")?;
    drop_entries(t, |k, v| own.contains(&k) || Action::from_name(v) == Some(action));
    Ok(())
}

const fn toggle(key: &'static str, label: &'static str, about: &'static str) -> Setting {
    Setting { key, label, about, control: Control::Toggle }
}

#[allow(clippy::too_many_arguments)]
const fn slider(
    key: &'static str,
    label: &'static str,
    about: &'static str,
    min: f64,
    max: f64,
    step: f64,
    unit: Unit,
    zero: Option<&'static str>,
) -> Setting {
    Setting { key, label, about, control: Control::Slider { min, max, step, unit, zero } }
}

const fn choice(key: &'static str, label: &'static str, about: &'static str, choices: &'static [(&'static str, &'static str)]) -> Setting {
    Setting { key, label, about, control: Control::Choice(choices) }
}

const fn text(key: &'static str, label: &'static str, about: &'static str) -> Setting {
    Setting { key, label, about, control: Control::Text }
}

const fn list(key: &'static str, label: &'static str, about: &'static str) -> Setting {
    Setting { key, label, about, control: Control::List }
}

const PLACEHOLDERS: &str = "{title} {artist} {album} {album_artist} {year} {genre} {track} {duration} {position} {remaining} {state} {icon} {volume} {speed} {file}";

pub const PAGES: &[Page] = &[
    Page {
        name: "Sound",
        settings: &[
            slider("playback.max_volume", "Loudest volume", "How far the volume goes. Above 100% orbit amplifies, which can distort.", 50.0, 150.0, 5.0, Unit::Percent, None),
            slider("playback.volume_step", "Volume step", "How much one press of the volume keys changes it.", 1.0, 25.0, 1.0, Unit::Percent, None),
            choice(
                "playback.replaygain",
                "Even out loudness",
                "Uses the ReplayGain tags in your files so quiet and loud tracks play at a similar level.",
                &[("off", "Off"), ("track", "Per track"), ("album", "Per album"), ("auto", "Album in order, track on shuffle")],
            ),
            slider("playback.replaygain_preamp_db", "Loudness boost", "Extra gain on top of the evened-out level.", -12.0, 12.0, 0.5, Unit::Db, None),
            toggle("playback.replaygain_prevent_clip", "Stop boosts from clipping", "Lowers the gain when a track's peaks would distort."),
            toggle("playback.gapless", "Gapless", "Loads the next track ahead, so live albums and mixes run on without a gap."),
            slider("playback.fade_ms", "Fade on pause", "A short fade when pausing, resuming and stopping, so there's no click.", 0.0, 1000.0, 20.0, Unit::Ms, Some("off")),
            slider("playback.speed_step", "Speed step", "How much the speed keys change the playback speed.", 0.01, 0.5, 0.01, Unit::Speed, None),
        ],
    },
    Page {
        name: "Playback",
        settings: &[
            choice(
                "playback.on_select",
                "Enter on a track",
                "What choosing a track in the Library or a playlist does.",
                &[("list", "Play the list from there"), ("single", "Play only that track"), ("enqueue", "Add it to the queue")],
            ),
            slider("playback.seek_step_secs", "Seek step", "How far the seek keys jump.", 1.0, 60.0, 1.0, Unit::Secs, None),
            slider("playback.seek_step_large_secs", "Long seek step", "How far the long seek keys jump.", 5.0, 300.0, 5.0, Unit::Secs, None),
            slider(
                "playback.prev_restarts_after_secs",
                "Previous restarts after",
                "Past this point, previous starts the track over instead of going back a track.",
                0.0,
                30.0,
                1.0,
                Unit::Secs,
                Some("never"),
            ),
            slider(
                "playback.count_play_after",
                "Count a play after",
                "How much of a track you hear before it counts towards its plays (Most played, the radio).",
                0.05,
                1.0,
                0.05,
                Unit::Fraction,
                None,
            ),
        ],
    },
    Page {
        name: "Startup",
        settings: &[
            toggle("playback.resume_session", "Pick up where you left off", "Brings back the queue, the track, the volume, the EQ and the modes."),
            toggle("playback.resume_position", "…at the same second", "Also returns to the point in the track where you quit."),
            toggle("playback.autoplay", "Start playing", "Plays right away instead of waiting paused."),
            choice(
                "ui.default_tab",
                "Open on",
                "The tab orbit opens with.",
                &[
                    ("library", "Library"),
                    ("queue", "Queue"),
                    ("playlists", "Playlists"),
                    ("now-playing", "Now Playing"),
                    ("settings", "Settings"),
                ],
            ),
            slider("playback.volume", "Volume on a fresh start", "The volume when there's no session to pick up.", 0.0, 150.0, 5.0, Unit::Percent, None),
            choice(
                "playback.repeat",
                "Repeat on a fresh start",
                "The repeat mode when there's no session to pick up.",
                &[("off", "Off"), ("all", "All"), ("one", "One")],
            ),
            toggle("playback.shuffle", "Shuffle on a fresh start", "Shuffle when there's no session to pick up."),
        ],
    },
    Page {
        name: "Look",
        settings: &[
            Setting { key: "ui.theme", label: "Theme", about: "The colors. The theme key cycles them for this session only.", control: Control::Theme },
            choice(
                "ui.icons",
                "Icons",
                "Nerd Font icons need a patched font in the terminal; ASCII works everywhere.",
                &[("unicode", "Unicode"), ("nerd", "Nerd Font"), ("ascii", "ASCII")],
            ),
            choice(
                "ui.border",
                "Borders",
                "The frame around panes and popups.",
                &[("rounded", "Rounded"), ("plain", "Plain"), ("double", "Double"), ("thick", "Thick"), ("none", "None")],
            ),
            toggle("ui.compact", "Compact layout", "No borders or padding, and tables instead of track cards: more fits on screen."),
            choice(
                "ui.progress",
                "Progress bar",
                "How the player bar draws the song's progress.",
                &[("line", "Line"), ("block", "Block"), ("segments", "Segments"), ("dots", "Dots"), ("gradient", "Gradient")],
            ),
            choice("ui.player_bar", "Player bar", "Where the player bar sits.", &[("bottom", "Bottom"), ("top", "Top")]),
            toggle("ui.show_tab_bar", "Tab bar", "The row of tabs at the top."),
            toggle("ui.highlight_playing", "Highlight the playing track", "Colors the playing track's row in every list."),
            toggle("ui.dynamic_accent", "Accent from the cover", "Tints the accent color with the album art's main color."),
            slider("ui.fps", "Frame rate", "Redraws per second while music plays. Lower saves battery; idle, orbit only redraws on input.", 5.0, 240.0, 5.0, Unit::Fps, None),
        ],
    },
    Page {
        name: "Library",
        settings: &[
            list("library.dirs", "Music folders", "Folders scanned for music, with everything inside them. ~ is your home folder."),
            choice(
                "ui.browse_mode",
                "Group by",
                "How the Library's browse column groups tracks.",
                &[("folders", "Folders"), ("artists", "Artists"), ("albums", "Albums"), ("genres", "Genres"), ("years", "Years"), ("tracks", "All tracks")],
            ),
            choice(
                "ui.sort",
                "Sort tracks by",
                "Natural order is album, disc and track for albums and artists, file names for folders, titles otherwise.",
                &[
                    ("default", "Natural order"),
                    ("title", "Title"),
                    ("artist", "Artist"),
                    ("album", "Album"),
                    ("duration", "Length"),
                    ("year", "Year"),
                    ("added", "Date added"),
                    ("plays", "Plays"),
                    ("path", "File path"),
                    ("random", "Random"),
                ],
            ),
            toggle("ui.sort_desc", "Reverse the order", "Sorts from last to first."),
            slider("ui.library_split", "Browse column width", "The browse column's share of the Library's width.", 15.0, 50.0, 1.0, Unit::Percent, None),
            list(
                "ui.columns",
                "Table columns",
                "Columns of the compact layout's tables, in order: index, track, title, artist, album, album-artist, genre, year, duration, plays, format, bitrate, favorite.",
            ),
            slider(
                "library.rescan_every_secs",
                "Look for changes every",
                "Rescans in the background to pick up added, removed and retagged files. Only changed files are read again.",
                0.0,
                3600.0,
                15.0,
                Unit::Secs,
                Some("only at startup"),
            ),
            slider("library.min_duration_secs", "Skip tracks shorter than", "Leaves out short clips and sound effects.", 0.0, 300.0, 5.0, Unit::Secs, Some("keep everything")),
            list("library.exclude", "Skip paths containing", "Any file whose path contains one of these is left out, e.g. /Voice Memos/ or /Podcasts/."),
            list("library.extensions", "File types", "Extensions read as music, without the dot."),
            toggle("library.ignore_hidden", "Skip hidden files", "Leaves out files and folders whose name starts with a dot."),
            toggle("library.follow_symlinks", "Follow links", "Scans into folders that symbolic links point to."),
            toggle("library.use_cache", "Remember tags between runs", "Starts instantly instead of reading every file again."),
        ],
    },
    Page {
        name: "Now Playing",
        settings: &[
            toggle("ui.show_art", "Album art", "Covers in Now Playing, the player bar and the track cards."),
            toggle("ui.show_lyrics", "Lyrics panel", "Lyrics next to the visualizer in Now Playing."),
            choice("ui.lyrics_align", "Lyrics alignment", "Where lyric lines sit in their panel.", &[("center", "Centered"), ("left", "Left")]),
            choice("ui.time_display", "Time in the player bar", "Time played so far, or time left.", &[("elapsed", "Played"), ("remaining", "Left")]),
            toggle("ui.mini_visualizer", "Mini visualizer", "A small visualizer in the player bar."),
        ],
    },
    Page {
        name: "Visualizer",
        settings: &[
            choice(
                "visualizer.mode",
                "Style",
                "What Now Playing draws while music plays.",
                &[("bars", "Bars"), ("mirror", "Mirror"), ("blocks", "Blocks"), ("wave", "Wave"), ("vu", "VU meter"), ("cassette", "Cassette")],
            ),
            toggle("visualizer.gradient", "Color by height", "Colors bars with the theme's gradient, low to high."),
            toggle("visualizer.peaks", "Peak markers", "A marker that holds at each bar's highest point for a moment."),
            slider("visualizer.peak_hold_ms", "Peak hold", "How long the peak markers stay up.", 100.0, 3000.0, 100.0, Unit::Ms, None),
            slider("visualizer.smoothing", "Smoothing", "Evens out the bars between frames; higher is calmer.", 0.0, 0.95, 0.05, Unit::Fraction, Some("none")),
            slider("visualizer.falloff", "Fall speed", "How fast bars drop, in full heights per second.", 0.2, 6.0, 0.1, Unit::Plain, None),
            slider("visualizer.bars", "Bars", "How many bars to draw.", 0.0, 128.0, 1.0, Unit::Plain, Some("as many as fit")),
            slider("visualizer.bar_width", "Bar width", "Each bar's width, in cells.", 1.0, 6.0, 1.0, Unit::Plain, None),
            slider("visualizer.bar_gap", "Gap between bars", "In cells.", 0.0, 4.0, 1.0, Unit::Plain, Some("none")),
            slider("visualizer.min_freq", "Lowest frequency", "The left edge of the spectrum.", 20.0, 500.0, 10.0, Unit::Hz, None),
            slider("visualizer.max_freq", "Highest frequency", "The right edge of the spectrum.", 2000.0, 22000.0, 500.0, Unit::Hz, None),
            slider("visualizer.db_floor", "Quietest level shown", "Anything quieter draws as an empty bar.", -120.0, -20.0, 5.0, Unit::Db, None),
            choice(
                "visualizer.fft_size",
                "Detail",
                "Bigger windows separate low notes better but react later.",
                &[("512", "512 · quickest"), ("1024", "1024"), ("2048", "2048"), ("4096", "4096 · balanced"), ("8192", "8192"), ("16384", "16384 · finest bass")],
            ),
            toggle("visualizer.stereo", "Left and right apart", "Mirror and VU styles show the two channels separately."),
        ],
    },
    Page {
        name: "Lyrics",
        settings: &[
            toggle("lyrics.enabled", "Lyrics", "Looks for lyrics at all."),
            toggle(
                "lyrics.online",
                "Find lyrics online",
                "Looks up tracks without lyrics on lrclib.net (sending artist, title, album and length) and saves them next to the file. Needs curl. The language radio needs it too.",
            ),
            slider("lyrics.offset_ms", "Timing", "Shifts every song's lyrics; later is positive. ( and ) shift one song's.", -5000.0, 5000.0, 50.0, Unit::Ms, Some("on time")),
            toggle("lyrics.sidecar", "Lyrics files next to songs", "Reads song.lrc or song.txt beside song.mp3."),
            toggle("lyrics.embedded", "Lyrics in the file's tags", "Reads lyrics stored inside the audio file."),
            list("lyrics.dirs", "Lyrics folders", "More folders searched for \"artist - title.lrc\" or \"title.lrc\"."),
        ],
    },
    Page {
        name: "System",
        settings: &[
            toggle("notifications.enabled", "Notify on track change", "A desktop notification for every new track."),
            text("notifications.title", "Notification title", PLACEHOLDERS),
            text("notifications.body", "Notification text", PLACEHOLDERS),
            toggle("ui.terminal_title", "Window title", "Names the terminal window after the playing track."),
            text("ui.title_format", "Window title format", PLACEHOLDERS),
            toggle("ipc.enabled", "Remote control", "Lets `orbit ctl` and scripts control orbit, e.g. orbit ctl next."),
            text("ipc.socket", "Remote control socket", "Where `orbit ctl` connects. Empty uses the default in the runtime or temp folder."),
            toggle("ui.mouse", "Mouse", "Click tabs, rows, buttons and the progress bar; scroll lists, the volume and EQ sliders."),
            slider("ui.message_timeout_secs", "Messages stay for", "How long status messages like this one stay.", 1.0, 15.0, 1.0, Unit::Secs, None),
            slider("ui.scroll_margin", "Scroll margin", "Rows kept in view above and below the selection.", 0.0, 10.0, 1.0, Unit::Rows, None),
        ],
    },
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;

    fn all() -> impl Iterator<Item = &'static Setting> {
        PAGES.iter().flat_map(|p| p.settings.iter())
    }

    /// `value` for `key` in an otherwise empty config, deserialized.
    fn with(key: &str, value: toml::Value) -> Result<Config, toml::de::Error> {
        let (section, name) = key.split_once('.').unwrap();
        let mut t = toml::Table::new();
        t.insert(section.into(), toml::Value::Table(toml::Table::from_iter([(name.to_string(), value)])));
        t.try_into()
    }

    #[test]
    fn every_option_has_one_setting() {
        let defaults = defaults();
        let mut keys: Vec<&str> = all().map(|s| s.key).collect();
        let n = keys.len();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), n, "a setting is listed twice");
        for (section, options) in &defaults {
            // [eq] has the equalizer page; [keys] and [colors] have pages of their own
            if ["eq", "keys", "colors"].contains(&section.as_str()) {
                continue;
            }
            for name in options.as_table().unwrap().keys() {
                let key = format!("{section}.{name}");
                assert!(keys.contains(&key.as_str()), "{key} has no setting");
            }
        }
        for key in keys {
            assert!(lookup(&defaults, key).is_some(), "{key} is not an option");
        }
    }

    #[test]
    fn controls_fit_their_options() {
        let defaults = defaults();
        for s in all() {
            let default = lookup(&defaults, s.key).unwrap();
            match s.control {
                Control::Toggle => assert!(default.is_bool(), "{}", s.key),
                Control::Slider { min, max, .. } if s.key == "ui.library_split" => assert!(min < 26.0 && 26.0 < max),
                Control::Slider { min, max, step: st, .. } => {
                    let v = default.as_float().or(default.as_integer().map(|i| i as f64)).unwrap_or_else(|| panic!("{}", s.key));
                    assert!((min..=max).contains(&v), "{} default {v} is off the slider", s.key);
                    // (f32 options read back a hair off)
                    assert!((snap(v, min, max, st) - v).abs() < 1e-6, "{} default {v} is between steps", s.key);
                }
                Control::Choice(choices) => {
                    for (value, _) in choices {
                        let v = match default {
                            toml::Value::Integer(_) => toml::Value::Integer(value.parse().unwrap()),
                            _ => toml::Value::String(value.to_string()),
                        };
                        let cfg = with(s.key, v).unwrap_or_else(|e| panic!("{} = {value}: {e}", s.key));
                        assert!(cfg.validate().is_empty(), "{} = {value}", s.key);
                    }
                    let d = default.as_str().map(String::from).unwrap_or_else(|| default.to_string());
                    assert!(choices.iter().any(|(v, _)| *v == d), "{}: the default {d} isn't a choice", s.key);
                }
                Control::Theme | Control::Text => assert!(default.is_str(), "{}", s.key),
                Control::List => assert!(default.is_array(), "{}", s.key),
            }
        }
    }

    #[test]
    fn values_read_well() {
        assert_eq!(format(70.0, Unit::Percent, None), "70%");
        assert_eq!(format(0.5, Unit::Fraction, None), "50%");
        assert_eq!(format(90.0, Unit::Secs, None), "1 min 30 s");
        assert_eq!(format(120.0, Unit::Secs, None), "2 min");
        assert_eq!(format(1.5, Unit::Db, None), "+1.5 dB");
        assert_eq!(format(16000.0, Unit::Hz, None), "16 kHz");
        assert_eq!(format(0.0, Unit::Ms, Some("off")), "off");
        assert_eq!(step(0.55, 0.0, 0.95, 0.05, 1.0), 0.6);
        assert_eq!(step(0.95, 0.0, 0.95, 0.05, 1.0), 0.95);
        assert_eq!(step(5.0, 5.0, 300.0, 5.0, -1.0), 5.0);
    }

    fn temp(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("orbit-settings-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir.join("config.toml")
    }

    #[test]
    fn writing_keeps_the_file_readable_and_commented() {
        let path = temp("write");
        write(&path, "ui.theme", Some(toml::Value::String("nord".into()))).unwrap();
        write(&path, "visualizer.smoothing", Some(toml::Value::Float(0.6))).unwrap();
        write(&path, "ipc.socket", Some(toml::Value::String("/tmp/x.sock".into()))).unwrap();
        write(&path, "colors.accent", Some(toml::Value::String("#ff79c6".into()))).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("# Color theme"), "the template's comments stay");
        assert!(text.contains("theme = \"nord\""));
        let (cfg, warnings) = Config::load_with_warnings(&path).unwrap();
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!((cfg.ui.theme.as_str(), cfg.visualizer.smoothing), ("nord", 0.6));
        assert_eq!(cfg.ipc.socket.as_deref(), Some("/tmp/x.sock"));
        assert_eq!(cfg.colors.get("accent").map(String::as_str), Some("#ff79c6"));
        write(&path, "ui.theme", None).unwrap();
        assert_eq!(Config::load(&path).unwrap().ui.theme, Config::default().ui.theme);
    }

    #[test]
    fn rebinding_keys() {
        let path = temp("keys");
        let keymap = |path: &Path| Keymap::new(&Config::load(path).unwrap().keys).0;
        let n = Key::parse("n").unwrap();
        let next_keys = default_keymap().bound(Action::Next);
        assert!(next_keys.contains(&n));
        // a new key for next, taken from what it did
        let x = Key::parse("ctrl+x").unwrap();
        edit(&path, |d| bind(d, x, Action::Next)).unwrap();
        assert_eq!(keymap(&path).binding(&x), Some(&Binding::Action(Action::Next)));
        // unbinding removes the default keys too
        let km = keymap(&path);
        edit(&path, |d| unbind(d, Action::Next, &km)).unwrap();
        assert!(keymap(&path).bound(Action::Next).is_empty());
        // and the reset brings back exactly the defaults
        edit(&path, |d| reset_keys(d, Action::Next)).unwrap();
        let mut got = keymap(&path).bound(Action::Next);
        let mut want = next_keys.clone();
        got.sort_by_key(|k| k.display());
        want.sort_by_key(|k| k.display());
        assert_eq!(got, want);
        // binding a default key back to its own action leaves no entry behind
        edit(&path, |d| bind(d, n, Action::Next)).unwrap();
        assert!(Config::load(&path).unwrap().keys.is_empty());
        // arrows are written as words
        edit(&path, |d| bind(d, Key::parse("shift+up").unwrap(), Action::VolumeUp)).unwrap();
        assert!(Config::load(&path).unwrap().keys.contains_key("shift+up"));
    }
}
