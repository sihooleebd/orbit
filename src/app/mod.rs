//! Application state and behavior: input -> actions/commands -> library/queue/engine updates.
//!
//! `App` holds the state; the interface's own state (tabs, panes, overlays, clickable regions) is
//! in `crate::view`. This file has the struct, setting it up, the loop's `tick` and the read-only
//! helpers the UI uses; the rest is split by concern: `input` (keys, mouse) feeds `actions` and
//! `commands` (the `:` language, also over IPC), which drive `playback`, `navigation`, `overlays`,
//! `playlists`, `library` (view, scans, session), `settings` (the Settings tab), `radio`, `lyrics`
//! and `media` (the system Now Playing panel); `jobs` collects what other threads report back.
//!
//! Contract with `ui/`: `ui::draw(frame, &mut app)` only READS the fields below (plus the helper
//! methods at the bottom), except that it writes `app.hit` (clickable regions of this frame),
//! `app.vis_bands` (how many visualizer bars fit), and scroll offsets inside ListState/TableState.
//!
//! Lyrics panel: when `app.lyrics_following()` is true the UI keeps the current synced line in
//! view; otherwise it shows the lyrics scrolled to `app.lyrics_scroll`.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::time::{Duration, Instant};

use ratatui::crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::Position;
use ratatui::style::Color;
use ratatui::widgets::{ListState, TableState};

use crate::art::ArtCache;
use crate::command::{self, Command, EqArg, Level, LoopArg, SeekTarget, SleepArg};
use crate::config::{self, Config, EqSettings, Paths, PlayContext, ReplayGainMode, TimeDisplay};
use crate::download::{self, DownloadMsg};
use crate::dsp::{EQ_FREQS, EQ_MAX_DB, EQ_PRESETS};
use crate::ipc::IpcServer;
use crate::keymap::{Action, Binding, Keymap};
use crate::library::{BrowseMode, Library, ScanMsg, SortKey, TAG_FIELDS, Track, TrackId, fmt_duration};
use crate::lang::{self, Languages};
use crate::lyrics::Lyrics;
use crate::media::Media;
use crate::notify;
use crate::player::{Engine, EngineEvent, PlayState};
use crate::playlist::{self, Playlists, Smart};
use crate::queue::{Queue, QueueSource};
use crate::radio::{Features, RadioLanguage};
use crate::search::Searcher;
use crate::state::State;
use crate::theme::{self, Icons, Theme};
use crate::view::{ConfirmAction, EqView, Hit, Input, LibPane, LibraryView, Link, ListTarget, Message, MsgKind, Overlay, PlPane, PlaylistEntry, PlaylistView, PromptPurpose, SetPane, SettingsView, Sleep, Tab, TagForm};
use crate::visualizer::{Analyzer, VisMode};

/// Results of work done on other threads.
enum Done {
    /// A lyrics lookup for the file at this path; `asked` when the user asked for it.
    Lyrics { path: PathBuf, result: Result<Option<Lyrics>, String>, asked: bool },
    /// Tags written: how many files, and the errors of the others.
    Tags { saved: usize, errors: Vec<String> },
    /// Languages detected for tracks that had none cached.
    Languages(Vec<(PathBuf, Option<&'static str>)>),
}

/// What a left-button drag adjusts (set on press, cleared on release).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Drag {
    Progress,
    Volume,
    Eq(usize),
}

/// Consecutive unplayable tracks before playback gives up.
const MAX_FAILURES: u32 = 5;
const DOUBLE_CLICK: Duration = Duration::from_millis(400);
/// Synced lyrics follow playback again this long after the last manual scroll.
const LYRICS_FOLLOW_AFTER: Duration = Duration::from_secs(4);
const AUTOSAVE_EVERY: Duration = Duration::from_secs(30);
/// Loop wake-up interval when nothing animates (IPC, scan progress, timers still get serviced).
const IDLE_TICK: Duration = Duration::from_millis(250);
/// Messages animate for this long after appearing and before expiring.
const MESSAGE_ANIM: Duration = Duration::from_millis(400);
const SLEEP_STEPS: [u32; 5] = [15, 30, 45, 60, 90];
const HISTORY_MAX: usize = 100;
const SEARCH_LIMIT: usize = 300;
const LYRICS_OFFSET_STEP: f32 = 250.0;
/// Tap-to-sync: playback starts this long before the line to tap (or at the start of the song),
/// after a countdown this long; this many taps are averaged.
const SYNC_PREROLL: i64 = 4000;
pub const SYNC_COUNTDOWN: Duration = Duration::from_secs(3);
pub const SYNC_TAPS: usize = 4;

/// Lines scrolled per wheel notch in text views (lyrics, help).
const WHEEL_LINES: isize = 3;
/// Tracks a radio queues after its seed.
const RADIO_LEN: usize = 50;
/// Identifies the files a scan found, by path, size and mtime: equal when nothing changed.
fn files_fingerprint(lib: &Library) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for t in &lib.tracks {
        (&t.path, t.size, t.mtime).hash(&mut h);
    }
    h.finish()
}

/// Radio fingerprints, in the cache folder.
const RADIO_FILE: &str = "radio.json";
/// Track languages, in the cache folder.
const LANG_FILE: &str = "languages.json";
const DEFAULT_STATUS: &str = "{state} {artist} - {title} [{position}/{duration}] vol {volume}%";

pub struct App {
    pub cfg: Config,
    pub paths: Paths,
    pub theme: Theme,
    pub icons: Icons,
    pub keymap: Keymap,

    pub lib: Library,
    pub scan: Option<Receiver<ScanMsg>>,
    /// (done, total) while scanning.
    pub scan_progress: Option<(usize, usize)>,

    /// None when no audio device could be opened (the UI still works).
    pub engine: Option<Engine>,
    pub queue: Queue,
    pub playlists: Playlists,
    pub state: State,
    pub searcher: Searcher,
    pub analyzer: Analyzer,
    pub art: ArtCache,
    pub lyrics: Option<Lyrics>,
    /// Manual scroll of the lyrics panel (unsynced lyrics, or after the user scrolls).
    pub lyrics_scroll: u16,

    pub tab: Tab,
    pub library_view: LibraryView,
    pub queue_state: TableState,
    pub playlist_view: PlaylistView,
    pub eq_view: EqView,
    pub settings_view: SettingsView,
    /// The tab Now Playing was opened from: closing it goes back there.
    last_tab: Tab,
    pub overlay: Option<Overlay>,
    pub message: Option<Message>,

    /// Percent, 0..=cfg.playback.max_volume.
    pub volume: u8,
    pub muted: bool,
    pub speed: f32,
    pub eq: EqSettings,
    pub vis_mode: VisMode,
    /// Bars the visualizer area fits (written by the UI, read by `tick`).
    pub vis_bands: usize,
    pub show_lyrics: bool,
    pub show_art: bool,
    pub compact: bool,
    pub mini_vis: bool,
    pub time_remaining: bool,
    pub sleep: Option<Sleep>,
    pub ab: (Option<Duration>, Option<Duration>),
    /// Effective lyric offset for the playing track (config + per-track), ms.
    pub lyrics_offset_ms: i32,
    pub command_history: Vec<String>,
    /// Dominant cover color when ui.dynamic_accent is on.
    pub cover_accent: Option<Color>,

    pub hit: Hit,
    pub ipc: Option<IpcServer>,
    /// Media keys and the system Now Playing panel (None in tests, or without the OS service).
    pub media: Option<Media>,
    /// Radio fingerprints (None in tests: nothing gets analysed).
    pub features: Option<Features>,
    /// (done, total) while the library is analysed for the radio.
    pub analysis_progress: Option<(usize, usize)>,
    /// (item, of) while a download runs; (0, 0) until yt-dlp reports a playlist.
    pub download_progress: Option<(u32, u32)>,
    pub should_quit: bool,
    /// Something changed; redraw on the next loop iteration.
    pub dirty: bool,
    /// Set by the `redraw` action: the main loop should clear the terminal before the next draw
    /// (repainting every cell), then reset this.
    pub force_clear: bool,

    /// Files/folders from the command line, played once the first scan is done.
    cli_paths: Vec<PathBuf>,
    /// Restore the saved session (resume_session && !--no-resume).
    resume: bool,
    /// The first library scan has finished.
    scanned: bool,
    /// Theme chosen with `theme`/cycle-theme (persisted in the session).
    theme_override: Option<String>,
    /// Command-line text typed before browsing history.
    cmd_draft: String,
    /// Track whose start-up work (art, lyrics, notification) last ran.
    setup_track: Option<TrackId>,
    /// The current play was already recorded (as a play or a skip).
    counted: bool,
    /// Where the last `Engine::load` started its track (past zero when a session resumes).
    load_start: Duration,
    /// Consecutive tracks that failed to play.
    failures: u32,
    /// Last track whose gapless preload failed (not retried every tick).
    preload_failed: Option<TrackId>,
    /// Length of the running sleep timer, for cycling.
    sleep_minutes: u32,
    /// Whole seconds left on the sleep timer at the last redraw.
    sleep_shown: Option<u64>,
    /// When the user last scrolled synced lyrics by hand.
    lyrics_manual: Option<Instant>,
    last_click: Option<(Instant, ListTarget, usize)>,
    drag: Option<Drag>,
    last_title: Option<String>,
    last_save: Instant,
    /// Stats/session changed since the last save.
    state_dirty: bool,
    /// Theme/keymap/IPC/config warnings collected at startup.
    startup_warnings: Vec<String>,
    /// What the Now Playing panel was last told: (track, state, position, when).
    media_sent: Option<(Option<TrackId>, PlayState, Duration, Instant)>,
    /// The cover file shown in the Now Playing panel, and the track it is for.
    media_cover: Option<(PathBuf, Option<PathBuf>)>,
    analysis: Option<Receiver<(PathBuf, Option<Vec<f32>>)>>,
    download: Option<Receiver<DownloadMsg>>,
    done_tx: Sender<Done>,
    done_rx: Receiver<Done>,
    /// The track whose lyrics are being looked up.
    pub lyrics_lookup: Option<PathBuf>,
    /// Tracks whose lyrics were looked up on their own this session (not tried again).
    lyrics_looked_up: HashSet<PathBuf>,
    /// The running scan is a background check: no progress, no track count.
    scan_quiet: bool,
    /// Scan again once the running scan is done (something changed while it ran).
    rescan_pending: bool,
    last_scan: Instant,
    /// The files the last scan found (see `files_fingerprint`).
    scan_fingerprint: u64,
    /// Track languages for `radio sameLang|diffLang` (None in tests: nothing gets detected).
    pub langs: Option<Languages>,
    langs_dirty: bool,
    /// Languages are being detected in the background.
    langs_running: bool,
}

impl App {
    pub fn new(cfg: Config, paths: Paths, cli: &crate::Cli) -> anyhow::Result<App> {
        let engine = Engine::new(&cfg.playback);
        let err = engine.as_ref().err().map(|e| format!("no audio output: {e}"));
        let mut app = App::build(cfg, paths, cli, engine.ok());
        app.media = Media::new(Duration::from_secs(app.cfg.playback.seek_step_secs as u64));
        app.features = Some(Features::load(&app.paths.cache_dir.join(RADIO_FILE)));
        app.langs = Some(Languages::load(&app.paths.cache_dir.join(LANG_FILE)));
        if let Some(e) = err {
            app.flash(e, MsgKind::Error);
        }
        Ok(app)
    }

    fn build(cfg: Config, paths: Paths, cli: &crate::Cli, engine: Option<Engine>) -> App {
        let state = State::load(&paths.state_file);
        let resume = cfg.playback.resume_session && !cli.no_resume;
        // a theme chosen in orbit is kept until the config names a different one
        let (saved_theme, base) = (&state.session.theme, &state.session.theme_base);
        let theme_override = saved_theme.clone().filter(|_| base.as_ref().is_none_or(|b| *b == cfg.ui.theme));
        let theme_name =
            cli.theme.clone().or_else(|| theme_override.clone().filter(|_| resume)).unwrap_or_else(|| cfg.ui.theme.clone());
        let (theme, mut warnings) = Theme::from_config(&theme_name, &cfg.colors);
        let (keymap, key_warnings) = Keymap::new(&cfg.keys);
        warnings.extend(key_warnings);
        let ipc = bind_ipc(&cfg, &paths).unwrap_or_else(|e| {
            warnings.push(e);
            None
        });
        let scan = Some(crate::library::spawn_scan(cfg.library.clone(), paths.library_cache.clone(), cli.rescan));
        let playlists = Playlists::load(&paths.playlists_dir, &cfg.music_dirs());
        let (done_tx, done_rx) = mpsc::channel();
        let mut queue = Queue::default();
        queue.set_shuffle(cfg.playback.shuffle);
        queue.repeat = cfg.playback.repeat;
        let mut app = App {
            theme,
            icons: theme::icons(cfg.ui.icons),
            keymap,
            lib: Library::empty(),
            scan,
            scan_progress: Some((0, 0)),
            engine,
            queue,
            playlists,
            state,
            searcher: Searcher::new(),
            analyzer: Analyzer::new(),
            art: ArtCache::new(),
            lyrics: None,
            lyrics_scroll: 0,
            tab: cfg.ui.default_tab,
            library_view: LibraryView {
                mode: cfg.ui.browse_mode,
                sort: cfg.ui.sort,
                sort_desc: cfg.ui.sort_desc,
                ..LibraryView::default()
            },
            queue_state: TableState::default(),
            playlist_view: PlaylistView::default(),
            eq_view: EqView::default(),
            settings_view: SettingsView::default(),
            last_tab: Tab::Library,
            overlay: None,
            message: None,
            volume: cli.volume.unwrap_or(cfg.playback.volume).min(max_volume(&cfg)),
            muted: false,
            speed: 1.0,
            eq: config_eq(&cfg),
            vis_mode: cfg.visualizer.mode,
            vis_bands: 32,
            show_lyrics: cfg.ui.show_lyrics,
            show_art: cfg.ui.show_art,
            compact: cfg.ui.compact,
            mini_vis: cfg.ui.mini_visualizer,
            time_remaining: cfg.ui.time_display == TimeDisplay::Remaining,
            sleep: None,
            ab: (None, None),
            lyrics_offset_ms: cfg.lyrics.offset_ms,
            command_history: Vec::new(),
            cover_accent: None,
            hit: Hit::default(),
            ipc,
            media: None,
            features: None,
            analysis_progress: None,
            download_progress: None,
            should_quit: false,
            dirty: true,
            force_clear: false,
            cli_paths: cli.paths.clone(),
            resume,
            scanned: false,
            theme_override,
            cmd_draft: String::new(),
            setup_track: None,
            counted: false,
            load_start: Duration::ZERO,
            failures: 0,
            preload_failed: None,
            sleep_minutes: 0,
            sleep_shown: None,
            lyrics_manual: None,
            last_click: None,
            drag: None,
            last_title: None,
            last_save: Instant::now(),
            state_dirty: false,
            startup_warnings: Vec::new(),
            media_sent: None,
            media_cover: None,
            analysis: None,
            download: None,
            done_tx,
            done_rx,
            lyrics_lookup: None,
            lyrics_looked_up: HashSet::new(),
            scan_quiet: false,
            rescan_pending: false,
            last_scan: Instant::now(),
            scan_fingerprint: 0,
            langs: None,
            langs_dirty: false,
            langs_running: false,
            cfg,
            paths,
        };
        // nothing saved yet (first run): the config's shuffle, repeat etc. apply
        if resume && app.paths.state_file.exists() {
            app.apply_session_settings(cli.volume.is_some());
        }
        app.command_history = app.state.session.command_history.clone();
        app.rebuild_library_view(None);
        app.load_playlist_view(None);
        app.apply_engine_settings();
        app.startup_warnings = warnings;
        app.flash_startup_warnings();
        app
    }

    /// Merge config-file warnings (unknown keys, bad values from `Config::load_with_warnings`) into
    /// the startup warnings and show the first one. An audio error already on screen wins.
    pub fn add_config_warnings(&mut self, warnings: Vec<String>) {
        for w in warnings {
            if !self.startup_warnings.contains(&w) {
                self.startup_warnings.push(w);
            }
        }
        if !self.message.as_ref().is_some_and(|m| m.kind == MsgKind::Error) {
            self.flash_startup_warnings();
        }
    }

    fn flash_startup_warnings(&mut self) {
        let Some(first) = self.startup_warnings.first() else { return };
        let more = match self.startup_warnings.len() {
            1 => String::new(),
            n => format!(" (+{} more, run `orbit check`)", n - 1),
        };
        let text = format!("{first}{more}");
        self.flash(text, MsgKind::Warn);
    }

    /// Volume, modes, EQ, tab, browse mode and visualizer from the saved session (the queue is
    /// restored once the library is scanned).
    fn apply_session_settings(&mut self, keep_volume: bool) {
        let s = &self.state.session;
        if let Some(on) = s.shuffle {
            self.queue.set_shuffle(on);
        }
        self.queue.repeat = s.repeat.unwrap_or(self.queue.repeat);
        if let Some(v) = s.volume.filter(|_| !keep_volume) {
            self.volume = v.min(max_volume(&self.cfg));
        }
        self.muted = s.muted;
        self.speed = if (0.25..=4.0).contains(&s.speed) { s.speed } else { 1.0 };
        if let Some(eq) = &s.eq {
            self.eq = eq.clone();
        }
        if let Some(tab) = s.tab {
            self.tab = tab;
        }
        if let Some(mode) = s.browse_mode {
            self.library_view.mode = mode;
        }
        if let Some(mode) = s.vis_mode {
            self.vis_mode = mode;
        }
        self.compact = s.compact.unwrap_or(self.compact);
        self.show_art = s.show_art.unwrap_or(self.show_art);
        self.show_lyrics = s.show_lyrics.unwrap_or(self.show_lyrics);
        self.mini_vis = s.mini_visualizer.unwrap_or(self.mini_vis);
        self.time_remaining = s.time_remaining.unwrap_or(self.time_remaining);
    }

    fn apply_engine_settings(&mut self) {
        let Some(e) = self.engine.as_mut() else { return };
        let p = &self.cfg.playback;
        e.set_volume(self.volume, self.muted);
        e.set_speed(self.speed);
        e.set_eq(&self.eq);
        // "auto": album gain while the queue plays in order, track gain while it's shuffled
        let rg = match p.replaygain {
            ReplayGainMode::Auto if self.queue.shuffle => ReplayGainMode::Track,
            ReplayGainMode::Auto => ReplayGainMode::Album,
            mode => mode,
        };
        e.set_replaygain(rg, p.replaygain_preamp_db, p.replaygain_prevent_clip);
        e.set_fade(p.fade_ms);
    }

    /// Called every loop iteration before drawing.
    pub fn tick(&mut self) {
        self.drain_scan();
        self.auto_rescan();
        self.drain_analysis();
        self.drain_download();
        self.drain_done();
        self.serve_ipc();
        self.serve_media();
        let events = self.engine.as_mut().map(|e| e.poll()).unwrap_or_default();
        for ev in events {
            self.on_engine_event(ev);
        }
        self.track_progress();
        if self.art.poll() {
            // the cover decoded off-thread has arrived; its accent is made readable on this theme
            self.refresh_accent();
            self.dirty = true;
        }
        self.export_media_cover();
        self.check_sleep();
        self.sync_countdown();
        if self.lyrics_manual.is_some_and(|t| t.elapsed() >= LYRICS_FOLLOW_AFTER) {
            self.lyrics_manual = None;
            self.lyrics_scroll = 0;
            self.dirty = true;
        }
        self.sync_preload();
        let playing = self.play_state() == PlayState::Playing;
        if playing || self.analyzer.active() {
            let tap = self.engine.as_ref().map(|e| e.tap());
            self.analyzer.update(tap.as_deref(), &self.cfg.visualizer, self.vis_bands.max(1), playing);
        }
        self.update_title();
        self.sync_media();
        if self.last_save.elapsed() >= AUTOSAVE_EVERY {
            if self.state_dirty || playing {
                self.save_state();
            }
            self.save_languages();
            self.last_save = Instant::now();
        }
        if self.message.as_ref().is_some_and(|m| m.at.elapsed() >= self.message_timeout()) {
            self.message = None;
            self.dirty = true;
        }
        self.fix_selections();
    }

    fn message_timeout(&self) -> Duration {
        Duration::from_secs(self.cfg.ui.message_timeout_secs.max(1) as u64)
    }

    fn message_animating(&self) -> bool {
        let timeout = self.message_timeout();
        self.message.as_ref().is_some_and(|m| {
            let age = m.at.elapsed();
            age < MESSAGE_ANIM || age + MESSAGE_ANIM >= timeout
        })
    }

    fn animating(&self) -> bool {
        let counting = matches!(self.overlay, Some(Overlay::SyncLyrics { countdown: Some(_), .. }));
        self.play_state() == PlayState::Playing || self.analyzer.active() || self.message_animating() || counting
    }

    /// True if the next loop iteration should draw.
    pub fn needs_redraw(&self) -> bool {
        self.dirty || self.animating()
    }

    /// How long the main loop may wait for input before the next tick.
    pub fn frame_timeout(&self) -> Duration {
        if self.animating() {
            Duration::from_millis(1000 / self.cfg.ui.fps.clamp(1, 240) as u64)
        } else {
            IDLE_TICK
        }
    }

    /// Save state before exit.
    pub fn shutdown(&mut self) {
        self.end_sync(false); // not at half speed next time
        self.save_state();
        self.save_languages();
        if let Some(file) = self.media_cover.take().and_then(|(_, file)| file) {
            let _ = std::fs::remove_file(file);
        }
        if let Some(f) = self.features.as_ref().filter(|_| self.analysis.is_some()) {
            let _ = f.save(&self.paths.cache_dir.join(RADIO_FILE));
        }
        if self.last_title.take().is_some() {
            notify::set_terminal_title("");
        }
    }

    /// Show a transient message in the status line.
    pub fn flash(&mut self, text: impl Into<String>, kind: MsgKind) {
        self.message = Some(Message { text: text.into(), kind, at: Instant::now() });
        self.dirty = true;
    }

    pub fn now_playing(&self) -> Option<&Track> {
        self.engine.as_ref().and_then(|e| e.current()).and_then(|id| self.lib.get(id))
    }

    pub fn play_state(&self) -> PlayState {
        self.engine.as_ref().map(|e| e.state()).unwrap_or_default()
    }

    pub fn position(&self) -> Duration {
        self.engine.as_ref().map(|e| e.position()).unwrap_or_default()
    }

    pub fn duration(&self) -> Option<Duration> {
        self.engine.as_ref().and_then(|e| e.duration()).or_else(|| self.now_playing().map(|t| t.duration))
    }

    pub fn track(&self, id: TrackId) -> Option<&Track> {
        self.lib.get(id)
    }

    pub fn is_current(&self, id: TrackId) -> bool {
        self.engine.as_ref().and_then(|e| e.current()) == Some(id)
    }

    pub fn plays(&self, id: TrackId) -> u32 {
        self.lib.get(id).map(|t| self.state.plays(&t.path)).unwrap_or(0)
    }

    pub fn is_favorite(&self, id: TrackId) -> bool {
        self.lib.get(id).is_some_and(|t| self.state.is_favorite(&t.path))
    }

    /// Smart playlists first, then user playlists.
    pub fn playlist_entries(&self) -> Vec<PlaylistEntry> {
        Smart::ALL.iter().map(|s| PlaylistEntry::Smart(*s)).chain((0..self.playlists.lists.len()).map(PlaylistEntry::User)).collect()
    }

    pub fn entry_label(&self, e: PlaylistEntry) -> String {
        match e {
            PlaylistEntry::Smart(s) => s.label().to_string(),
            PlaylistEntry::User(i) => self.playlists.lists.get(i).map(|p| p.name.clone()).unwrap_or_default(),
        }
    }

    /// The cover color for ui.dynamic_accent, darkened to stay readable on a light theme.
    fn refresh_accent(&mut self) {
        self.cover_accent = self.art.dominant_color().filter(|_| self.cfg.ui.dynamic_accent).map(|c| crate::art::readable_on(c, self.theme.bg));
    }

    /// The accent color to use (cover color when dynamic accent is on).
    pub fn accent(&self) -> Color {
        self.cover_accent.filter(|_| self.cfg.ui.dynamic_accent).unwrap_or(self.theme.accent)
    }

    /// Paths of `ids` (for playlists / persistence).
    pub fn paths_of(&self, ids: &[TrackId]) -> Vec<PathBuf> {
        ids.iter().filter_map(|i| self.lib.get(*i)).map(|t| t.path.clone()).collect()
    }

    /// True when the lyrics panel should follow playback (synced lyrics and no manual scroll in the
    /// last few seconds); otherwise it shows the lyrics scrolled to `lyrics_scroll`.
    pub fn lyrics_following(&self) -> bool {
        self.lyrics.as_ref().is_some_and(|l| l.synced) && self.lyrics_manual.is_none()
    }
}

/// The IPC server for the configured socket (None when disabled). Err(warning) if it can't bind.
fn bind_ipc(cfg: &Config, paths: &Paths) -> Result<Option<IpcServer>, String> {
    if !cfg.ipc.enabled {
        return Ok(None);
    }
    let socket = cfg.ipc.socket.as_deref().map(config::expand_tilde).unwrap_or_else(|| paths.socket.clone());
    IpcServer::bind(&socket).map(Some).map_err(|e| format!("remote control off ({}: {e})", socket.display()))
}

/// `[eq]` from the config with a named preset's bands filled in ("custom" keeps `bands`).
fn config_eq(cfg: &Config) -> EqSettings {
    let mut eq = cfg.eq.clone();
    if let Some(bands) = crate::dsp::eq_preset(&eq.preset) {
        eq.bands = bands;
    }
    eq
}

/// The engine takes 0..=150 %.
fn max_volume(cfg: &Config) -> u8 {
    cfg.playback.max_volume.clamp(1, 150)
}

fn absolute(p: PathBuf) -> PathBuf {
    std::path::absolute(&p).unwrap_or(p)
}

fn on_off(on: bool) -> &'static str {
    if on { "on" } else { "off" }
}

/// "31 Hz", "1 kHz" for EQ band 1..=10.
fn band_label(band: usize) -> String {
    let f = EQ_FREQS[band - 1];
    if f >= 1000.0 { format!("{} kHz", f / 1000.0) } else { format!("{f} Hz") }
}

/// Rows moved by a navigation action (isize::MIN / MAX jump to the ends).
fn nav_delta(a: Action, page: isize) -> isize {
    match a {
        Action::Up => -1,
        Action::Down => 1,
        Action::PageUp => -page,
        Action::PageDown => page,
        Action::Top => isize::MIN,
        Action::Bottom => isize::MAX,
        _ => 0,
    }
}

/// The selection after moving `delta` rows in a list of `len` (clamped); None for an empty list.
fn moved(sel: Option<usize>, len: usize, delta: isize) -> Option<usize> {
    (len > 0).then(|| (sel.unwrap_or(0) as isize).saturating_add(delta).clamp(0, len as isize - 1) as usize)
}

/// Pane/band index after a step, clamped or wrapping.
fn step(i: usize, n: usize, delta: isize, wrap: bool) -> usize {
    let j = i as isize + delta;
    if wrap { j.rem_euclid(n as isize) as usize } else { j.clamp(0, n as isize - 1) as usize }
}

fn clamp_selection(sel: &mut Option<usize>, len: usize) {
    *sel = (len > 0).then(|| sel.unwrap_or(0).min(len - 1));
}

mod actions;
mod commands;
mod input;
mod jobs;
mod library;
mod lyrics;
mod media;
mod navigation;
mod overlays;
mod playback;
mod playlists;
mod radio;
mod settings;

#[cfg(test)]
mod tests;
