use std::path::Path;

use ratatui::layout::Rect;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;
use crate::playlist::Playlist;
use crate::view::ListHit;
use crate::queue::Repeat;

const FIXTURES: usize = 12;
const TRACK_SECS: u32 = 10;

/// Silent 8 kHz mono WAVs shared by all tests, so a real engine can decode the fake tracks.
fn fixture_dir() -> &'static Path {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let dir = std::env::temp_dir().join("orbit-app-test-fixtures");
        std::fs::create_dir_all(&dir).unwrap();
        let (rate, data) = (8000u32, 8000 * TRACK_SECS * 2);
        let mut wav = Vec::new();
        for part in [&b"RIFF"[..], &(36 + data).to_le_bytes(), b"WAVEfmt ", &16u32.to_le_bytes(), &1u16.to_le_bytes()] {
            wav.extend_from_slice(part);
        }
        for part in [&1u16.to_le_bytes()[..], &rate.to_le_bytes(), &(rate * 2).to_le_bytes(), &2u16.to_le_bytes()] {
            wav.extend_from_slice(part);
        }
        for part in [&16u16.to_le_bytes()[..], b"data", &data.to_le_bytes()] {
            wav.extend_from_slice(part);
        }
        wav.resize(44 + data as usize, 0);
        for i in 0..FIXTURES {
            let path = dir.join(format!("track{i:02}.wav"));
            if !path.exists() {
                let tmp = dir.join(format!("track{i:02}.{}.tmp", std::process::id()));
                std::fs::write(&tmp, &wav).unwrap();
                std::fs::rename(&tmp, &path).unwrap();
            }
        }
        dir
    })
}

fn fake_tracks(n: usize) -> Vec<Track> {
    (0..n)
        .map(|i| {
            let mut t = Track::default();
            t.path = fixture_dir().join(format!("track{i:02}.wav"));
            t.title = format!("Song {i:02}");
            t.artist = ["Alpha", "Beta", "Gamma"][i % 3].to_string();
            t.album_artist = t.artist.clone();
            t.album = format!("Album {}", i / 4);
            t.folder = if i < n / 2 { "A" } else { "B" }.to_string();
            t.track_no = Some(i as u32 % 4 + 1);
            t.duration = Duration::from_secs(TRACK_SECS as u64);
            t.format = "WAV".into();
            t
        })
        .collect()
}

/// Every file location inside a fresh temp dir (never the user's real files).
fn test_paths() -> Paths {
    static N: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!("orbit-app-test-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    let mut p = Paths::new(Some(dir.join("config.toml")));
    p.config_dir = dir.clone();
    p.data_dir = dir.clone();
    p.cache_dir = dir.clone();
    p.state_file = dir.join("state.json");
    p.playlists_dir = dir.join("playlists");
    p.library_cache = dir.join("library.json");
    p.socket = dir.join("orbit.sock");
    p
}

fn test_config() -> Config {
    let mut cfg = Config::default();
    cfg.library.dirs.clear();
    cfg.ipc.enabled = false;
    cfg.ui.terminal_title = false;
    cfg.notifications.enabled = false;
    cfg.playback.resume_session = false;
    cfg.playback.gapless = false;
    cfg.playback.volume = 0;
    cfg
}

/// An app over `n` fake tracks whose first scan has finished; `engine` = with the playback engine.
fn app_with(n: usize, engine: bool) -> App {
    app_cfg(test_config(), n, engine)
}

fn app_cfg(cfg: Config, n: usize, engine: bool) -> App {
    let engine = if engine { Engine::new(&cfg.playback).ok() } else { None };
    let mut app = App::build(cfg, test_paths(), &crate::Cli::default(), engine);
    app.scan = None;
    app.on_scan_done(Library::from_tracks(vec![fixture_dir().to_path_buf()], fake_tracks(n)));
    app.message = None;
    app
}

fn key(code: KeyCode) -> Event {
    Event::Key(KeyEvent::new(code, KeyModifiers::NONE))
}

fn ctrl(c: char) -> Event {
    Event::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL))
}

fn typ(app: &mut App, s: &str) {
    for c in s.chars() {
        app.handle_event(key(KeyCode::Char(c)));
    }
}

fn mouse(kind: MouseEventKind, x: u16, y: u16) -> Event {
    Event::Mouse(MouseEvent { kind, column: x, row: y, modifiers: KeyModifiers::NONE })
}

fn click(app: &mut App, x: u16, y: u16) {
    app.handle_event(mouse(MouseEventKind::Down(MouseButton::Left), x, y));
    app.handle_event(mouse(MouseEventKind::Up(MouseButton::Left), x, y));
}

fn msg(app: &App) -> String {
    app.message.as_ref().map(|m| m.text.clone()).unwrap_or_default()
}

fn playing(app: &App) -> Option<TrackId> {
    app.engine.as_ref().and_then(|e| e.current())
}

fn ok(app: &mut App, cmd: Command) -> String {
    app.exec(cmd).unwrap()
}

fn input_text(app: &App) -> String {
    match &app.overlay {
        Some(Overlay::Search { input, .. } | Overlay::Command { input, .. } | Overlay::Prompt { input, .. }) => input.text.clone(),
        Some(Overlay::Tags(form)) => form.inputs[form.focus].text.clone(),
        _ => panic!("no text overlay open"),
    }
}

#[test]
fn input_editing() {
    let press = |i: &mut Input, code, mods| i.handle_key(&KeyEvent::new(code, mods));
    let mut i = Input::with("héllo 世界");
    assert_eq!(i.cursor, 8);
    press(&mut i, KeyCode::Left, KeyModifiers::NONE);
    press(&mut i, KeyCode::Backspace, KeyModifiers::NONE);
    assert_eq!(i.text, "héllo 界");
    press(&mut i, KeyCode::Char('a'), KeyModifiers::CONTROL);
    press(&mut i, KeyCode::Char('X'), KeyModifiers::SHIFT);
    assert_eq!((i.text.as_str(), i.cursor), ("Xhéllo 界", 1));
    press(&mut i, KeyCode::Char('e'), KeyModifiers::CONTROL);
    press(&mut i, KeyCode::Char('w'), KeyModifiers::CONTROL);
    assert_eq!((i.text.as_str(), i.cursor), ("Xhéllo ", 7));
    press(&mut i, KeyCode::Home, KeyModifiers::NONE);
    press(&mut i, KeyCode::Right, KeyModifiers::NONE);
    press(&mut i, KeyCode::Char('k'), KeyModifiers::CONTROL);
    assert_eq!(i.text, "X");
    press(&mut i, KeyCode::Char('u'), KeyModifiers::CONTROL);
    assert_eq!((i.text.as_str(), i.cursor), ("", 0));
    assert!(!press(&mut i, KeyCode::Char('x'), KeyModifiers::ALT));
    i.insert_str("a\nb");
    assert_eq!((i.text.as_str(), i.cursor), ("a b", 3));
    press(&mut i, KeyCode::Backspace, KeyModifiers::ALT);
    assert_eq!(i.text, "a ");
}

#[test]
fn library_panes_and_navigation() {
    let mut app = app_with(8, false);
    let n = app.library_view.tracks.len();
    assert!(n > 0);
    assert_eq!(app.library_view.pane, LibPane::Tracks);
    app.handle_action(Action::Back);
    assert_eq!(app.library_view.pane, LibPane::Groups);
    app.handle_action(Action::Left);
    app.handle_action(Action::Left);
    assert_eq!(app.library_view.pane, LibPane::Modes);
    app.handle_action(Action::FocusPrev);
    assert_eq!(app.library_view.pane, LibPane::Tracks);
    app.handle_action(Action::Right);
    assert_eq!(app.library_view.pane, LibPane::Tracks);

    app.handle_action(Action::Down);
    assert_eq!(app.library_view.track_state.selected(), Some(1.min(n - 1)));
    app.handle_action(Action::Bottom);
    assert_eq!(app.library_view.track_state.selected(), Some(n - 1));
    app.handle_action(Action::Top);
    assert_eq!(app.library_view.track_state.selected(), Some(0));
    app.hit.lists = vec![ListHit { area: Rect::new(0, 0, 40, 3), target: ListTarget::LibTracks, offset: 0, len: n, rows: 1 }];
    app.handle_action(Action::PageDown);
    assert_eq!(app.library_view.track_state.selected(), Some(3.min(n - 1)));

    // moving in the modes pane switches the browse mode, keeping the selected track in view
    let keep = app.selected_lib_track().unwrap();
    app.library_view.pane = LibPane::Modes;
    app.handle_action(Action::Down);
    assert_eq!(app.library_view.mode, BrowseMode::Artists);
    assert!(!app.library_view.groups.is_empty());
    assert_eq!(app.selected_lib_track(), Some(keep));
    app.handle_action(Action::CycleBrowseMode);
    assert_eq!(app.library_view.mode, BrowseMode::Albums);
    assert_eq!(app.library_view.mode_state.selected(), Some(2));

    // Select on a mode focuses the groups; moving there loads that group's tracks
    app.handle_action(Action::Select);
    assert_eq!(app.library_view.pane, LibPane::Groups);
    app.handle_action(Action::Bottom);
    let g = app.library_view.group_state.selected().unwrap();
    let mut want = app.library_view.groups[g].tracks.clone();
    let mut got = app.library_view.tracks.clone();
    want.sort();
    got.sort();
    assert_eq!(want, got);

    app.handle_action(Action::PrevTab);
    assert_eq!(app.tab, Tab::Settings);
    app.handle_action(Action::NextTab);
    assert_eq!(app.tab, Tab::Library);
}

#[test]
fn sort_keeps_the_selected_track() {
    let mut app = app_with(6, false);
    app.library_view.track_state.select(Some(1));
    let keep = app.selected_lib_track();
    app.handle_action(Action::ReverseSort);
    assert!(app.library_view.sort_desc);
    assert_eq!(app.selected_lib_track(), keep);
    assert_eq!(msg(&app), "sort default (desc)");
    app.handle_action(Action::CycleSort);
    assert_eq!(app.library_view.sort, SortKey::Title);
    assert_eq!(app.selected_lib_track(), keep);
}

#[test]
fn select_honors_on_select() {
    // list: the queue becomes the list, starting at the track
    let mut app = app_with(6, true);
    app.library_view.track_state.select(Some(2));
    app.handle_action(Action::Select);
    assert_eq!(app.queue.tracks, app.library_view.tracks);
    assert_eq!(app.queue.current, Some(2));
    if app.engine.is_some() {
        assert_eq!(playing(&app), Some(app.library_view.tracks[2]));
    }

    // single: play it now, keeping the queue
    let mut cfg = test_config();
    cfg.playback.on_select = PlayContext::Single;
    let mut app = app_cfg(cfg, 6, true);
    app.queue.set(vec![4, 5], Some(0));
    app.library_view.track_state.select(Some(1));
    let id = app.library_view.tracks[1];
    app.handle_action(Action::Select);
    assert_eq!(app.queue.tracks, vec![4, id, 5]);
    assert_eq!(app.queue.current, Some(1));

    // enqueue: appended, and started because nothing was playing
    let mut cfg = test_config();
    cfg.playback.on_select = PlayContext::Enqueue;
    let mut app = app_cfg(cfg, 6, true);
    app.queue.set(vec![4], None);
    app.library_view.track_state.select(Some(0));
    let id = app.library_view.tracks[0];
    app.handle_action(Action::Select);
    assert_eq!(app.queue.tracks, vec![4, id]);
    assert_eq!(app.queue.current, Some(1));

    // a group plays as a whole
    let mut app = app_with(6, false);
    app.library_view.pane = LibPane::Groups;
    app.handle_action(Action::Select);
    assert_eq!(app.queue.tracks, app.library_view.tracks);
    assert_eq!(app.queue.current, Some(0));
}

#[test]
fn queue_actions_from_the_library() {
    let mut app = app_with(6, false);
    let v = app.library_view.tracks.clone();
    let last = v.len() - 1;
    app.library_view.track_state.select(Some(0));
    app.handle_action(Action::Enqueue);
    assert_eq!(app.queue.tracks, vec![v[0]]);
    app.queue.jump(0);
    app.library_view.track_state.select(Some(last));
    app.handle_action(Action::PlayNext);
    app.handle_action(Action::EnqueueAll);
    assert_eq!(app.queue.tracks.len(), 2 + v.len());
    assert_eq!(&app.queue.tracks[..2], &[v[0], v[last]]);
    assert_eq!(msg(&app), format!("queued {} tracks", v.len()));
    app.library_view.pane = LibPane::Modes;
    app.handle_action(Action::Enqueue);
    assert_eq!(msg(&app), "nothing selected");
}

#[test]
fn queue_tab_editing() {
    let mut app = app_with(6, false);
    app.queue.set(vec![0, 1, 2, 3], Some(0));
    app.set_tab(Tab::Queue);
    app.queue_state.select(Some(1));
    app.handle_action(Action::MoveDown);
    assert_eq!(app.queue.tracks, vec![0, 2, 1, 3]);
    assert_eq!(app.queue_state.selected(), Some(2));
    app.handle_action(Action::MoveUp);
    assert_eq!(app.queue.tracks, vec![0, 1, 2, 3]);
    assert_eq!(app.queue_state.selected(), Some(1));
    app.queue_state.select(Some(3));
    app.handle_action(Action::MoveDown);
    assert_eq!(app.queue.tracks, vec![0, 1, 2, 3]);
    app.handle_action(Action::Remove);
    assert_eq!(app.queue.tracks, vec![0, 1, 2]);
    assert_eq!(app.queue_state.selected(), Some(2));
    // play-next on the queue moves the row right after the current track
    app.handle_action(Action::PlayNext);
    assert_eq!(app.queue.tracks, vec![0, 2, 1]);
    assert_eq!(app.queue_state.selected(), Some(1));
    app.handle_action(Action::JumpToCurrent);
    assert_eq!(app.queue_state.selected(), Some(0));
    // clearing asks first
    app.handle_action(Action::ClearQueue);
    assert!(matches!(app.overlay, Some(Overlay::Confirm { action: ConfirmAction::ClearQueue, .. })));
    app.handle_event(key(KeyCode::Char('x')));
    assert!(app.overlay.is_some());
    app.handle_event(key(KeyCode::Char('n')));
    assert!(app.overlay.is_none());
    assert_eq!(app.queue.len(), 3);
    app.handle_action(Action::ClearQueue);
    app.handle_event(key(KeyCode::Char('y')));
    assert!(app.queue.is_empty());
    assert_eq!(app.queue_state.selected(), None);
}

#[test]
fn removing_the_playing_track_skips_or_stops() {
    let mut app = app_with(6, true);
    if app.engine.is_none() {
        return;
    }
    app.queue.set(vec![0, 1, 2], Some(1));
    app.play_queue_current(Duration::ZERO, false);
    app.set_tab(Tab::Queue);
    app.queue_state.select(Some(1));
    app.handle_action(Action::Remove);
    assert_eq!(app.queue.tracks, vec![0, 2]);
    assert_eq!(playing(&app), Some(2));
    app.queue_state.select(Some(1));
    app.handle_action(Action::Remove);
    assert_eq!(app.play_state(), PlayState::Stopped);
}

#[test]
fn engine_events_drive_the_queue() {
    let mut app = app_with(6, true);
    if app.engine.is_none() {
        return;
    }
    app.queue.set(vec![0, 1, 2], Some(0));
    app.play_queue_current(Duration::ZERO, false);
    app.tick();
    assert_eq!(app.setup_track, Some(0));
    // gapless transition: the queue follows the engine
    app.on_engine_event(EngineEvent::Advanced { from: 0, to: 1 });
    assert_eq!((app.queue.current, app.setup_track), (Some(1), Some(1)));
    // a finished track advances and loads the next one
    app.on_engine_event(EngineEvent::Finished(1));
    assert_eq!(app.queue.current, Some(2));
    assert_eq!(playing(&app), Some(2));
    // stop after the current track
    app.queue.stop_after_current = true;
    app.engine.as_mut().unwrap().stop();
    app.on_engine_event(EngineEvent::Finished(2));
    assert!(!app.queue.stop_after_current);
    assert_eq!(app.play_state(), PlayState::Stopped);
    assert_eq!(msg(&app), "stopped after current track");
    // the sleep timer's end-of-track mode stops without advancing
    app.queue.set(vec![0, 1], Some(0));
    app.sleep = Some(Sleep::EndOfTrack);
    app.on_engine_event(EngineEvent::Finished(0));
    assert_eq!((app.queue.current, app.sleep), (Some(0), None));
    assert_eq!(msg(&app), "sleep timer: stopped");
}

#[test]
fn failures_skip_ahead_then_give_up() {
    let mut app = app_with(8, true);
    if app.engine.is_none() {
        return;
    }
    app.queue.set((0..8).collect(), Some(0));
    app.play_queue_current(Duration::ZERO, false);
    for i in 0..MAX_FAILURES as usize {
        app.engine.as_mut().unwrap().stop();
        app.on_engine_event(EngineEvent::Error { track: Some(i), message: "bad file".into() });
    }
    assert_eq!(app.play_state(), PlayState::Stopped);
    assert!(msg(&app).contains("failed to play"));
    assert_eq!(app.queue.current, Some(MAX_FAILURES as usize - 1));
}

#[test]
fn prev_restarts_or_goes_back() {
    let mut app = app_with(3, true);
    if app.engine.is_none() {
        return;
    }
    app.queue.set(vec![0, 1, 2], Some(1));
    app.play_queue_current(Duration::from_secs(5), true);
    app.handle_action(Action::Prev);
    assert_eq!(app.queue.current, Some(1));
    assert!(app.position() < Duration::from_secs(1));
    app.handle_action(Action::Prev);
    assert_eq!((app.queue.current, playing(&app)), (Some(0), Some(0)));
    app.handle_action(Action::Next);
    assert_eq!((app.queue.current, playing(&app)), (Some(1), Some(1)));
    // library: jump to the playing track
    app.set_tab(Tab::Library);
    app.library_view.track_state.select(Some(0));
    app.handle_action(Action::JumpToCurrent);
    assert_eq!(app.selected_lib_track(), Some(1));
}

#[test]
fn toggle_pause_starts_the_queue() {
    let mut app = app_with(3, true);
    if app.engine.is_none() {
        return;
    }
    assert_eq!(app.exec(Command::Toggle), Err("the queue is empty".into()));
    app.queue.set(vec![2, 1], None);
    app.handle_action(Action::TogglePause);
    assert_eq!((app.play_state(), playing(&app)), (PlayState::Playing, Some(2)));
    assert_eq!(ok(&mut app, Command::Toggle), "paused");
    assert_eq!(ok(&mut app, Command::Play(None)), "playing Song 02 - Gamma");
    assert!(ok(&mut app, Command::Status(None)).starts_with("playing Gamma - Song 02 [0:0"));
    app.handle_action(Action::Stop);
    assert_eq!(app.play_state(), PlayState::Stopped);
}

#[test]
fn exec_replies() {
    let mut app = app_with(4, false);
    assert_eq!(ok(&mut app, Command::Volume(Level::Set(55.0))), "volume 55%");
    assert_eq!(ok(&mut app, Command::Volume(Level::Up(80.0))), "volume 100%");
    assert_eq!(ok(&mut app, Command::Mute(None)), "muted");
    assert_eq!(ok(&mut app, Command::Mute(Some(false))), "unmuted, volume 100%");
    assert_eq!(ok(&mut app, Command::Speed(Level::Set(1.25))), "speed 1.25x");
    assert_eq!(ok(&mut app, Command::Speed(Level::Up(10.0))), "speed 4.00x");
    assert_eq!(ok(&mut app, Command::Speed(Level::Reset)), "speed 1.00x");
    assert_eq!(ok(&mut app, Command::Shuffle(None)), "shuffle on");
    assert_eq!(ok(&mut app, Command::Repeat(None)), "repeat all");
    assert_eq!(ok(&mut app, Command::Repeat(Some(Repeat::One))), "repeat one");
    assert_eq!(ok(&mut app, Command::StopAfter(None)), "stop after current on");
    assert_eq!(ok(&mut app, Command::Sleep(SleepArg::Minutes(30))), "sleep in 30 min");
    assert_eq!(ok(&mut app, Command::Sleep(SleepArg::EndOfTrack)), "sleep at end of track");
    assert_eq!(ok(&mut app, Command::Sleep(SleepArg::Off)), "sleep timer off");
    assert_eq!(ok(&mut app, Command::Eq(EqArg::Band(3, 4.0))), "eq 125 Hz +4.0 dB");
    assert_eq!((app.eq.preset.as_str(), app.eq.enabled), ("custom", true));
    assert_eq!(ok(&mut app, Command::Eq(EqArg::Preset("ROCK".into()))), "eq preset rock");
    assert_eq!(Some(app.eq.bands), crate::dsp::eq_preset("rock"));
    assert!(app.exec(Command::Eq(EqArg::Preset("nope".into()))).unwrap_err().contains("unknown preset"));
    assert!(app.exec(Command::Eq(EqArg::Band(11, 1.0))).is_err());
    assert_eq!(ok(&mut app, Command::Eq(EqArg::Preamp(-30.0))), "eq preamp -12.0 dB");
    assert_eq!(ok(&mut app, Command::Eq(EqArg::Reset)), "eq reset");
    assert_eq!(ok(&mut app, Command::Eq(EqArg::Toggle)), "eq off");
    assert_eq!(ok(&mut app, Command::Vis(Some(VisMode::Vu))), "visualizer vu");
    assert_eq!(ok(&mut app, Command::Sort(SortKey::Title, Some(true))), "sort title (desc)");
    assert_eq!(ok(&mut app, Command::View(BrowseMode::Albums)), "view albums");
    assert_eq!(app.library_view.mode, BrowseMode::Albums);
    assert_eq!(ok(&mut app, Command::GotoEq), "");
    assert!(app.on_eq());
    let status = Command::Status(Some("{state}|{volume}|{queue}|{shuffle}|{repeat}|{title}".into()));
    assert_eq!(ok(&mut app, status), "stopped|100|0/0|on|one|");
    assert_eq!(ok(&mut app, Command::Status(None)), "stopped, volume 100%");
    assert_eq!(app.exec(Command::Seek(SeekTarget::Forward(Duration::from_secs(5)))), Err("nothing playing".into()));
    assert!(app.exec(Command::Theme(Some("no-such-theme".into()))).is_err());
    assert_eq!(ok(&mut app, Command::Theme(Some("default".into()))), "theme default");
    assert_eq!(app.theme_override.as_deref(), Some("default"));
    assert!(app.exec(Command::Load("nothing".into())).is_err());
    assert!(app.exec(Command::Favorite(None)).is_err());
    assert!(app.exec(Command::LyricsOffset(Level::Up(250.0))).is_err());
    assert_eq!(app.exec(Command::Toggle), Err("no audio output".into()));
    assert!(app.exec(Command::Add(vec!["/definitely/not/here".into()])).unwrap_err().contains("no such file"));
    let file = fixture_dir().join("track01.wav").display().to_string();
    assert_eq!(ok(&mut app, Command::Add(vec![file])), "added Song 01 - Beta");
    assert_eq!(app.queue.tracks, vec![1]);
    assert_eq!(ok(&mut app, Command::Clear), "queue cleared");
    assert_eq!(ok(&mut app, Command::Help), "");
    assert!(matches!(app.overlay, Some(Overlay::Help { .. })));
    assert_eq!(ok(&mut app, Command::Rescan), "rescanning…");
    assert_eq!(app.exec(Command::Rescan), Err("already scanning".into()));
    assert_eq!(ok(&mut app, Command::Quit), "");
    assert!(app.should_quit);
}

#[test]
fn session_round_trip_maps_tracks_by_path() {
    let mut a = app_with(6, false);
    a.queue.set(vec![5, 3, 1], Some(1));
    a.queue.repeat = Repeat::All;
    a.volume = 42;
    a.muted = true;
    a.eq.preamp_db = -3.0;
    a.tab = Tab::Queue;
    a.vis_mode = VisMode::Wave;
    a.library_view.mode = BrowseMode::Genres;
    a.command_history = vec!["vol 30".into()];
    a.snapshot_session();
    let saved = a.state.session.clone();
    assert_eq!(saved.queue, a.paths_of(&[5, 3, 1]));
    assert_eq!(saved.command_history, ["vol 30"]);

    // the next run finds the same files in another order: tracks map by path
    let restore_session = |tracks: Vec<Track>, session: &crate::state::Session| {
        let mut cfg = test_config();
        cfg.playback.resume_session = true;
        let mut b = App::build(cfg, test_paths(), &crate::Cli::default(), None);
        b.scan = None;
        b.state.session = session.clone();
        b.apply_session_settings(false);
        b.on_scan_done(Library::from_tracks(Vec::new(), tracks));
        b
    };
    let restore = |tracks: Vec<Track>| restore_session(tracks, &saved);
    let mut reversed = fake_tracks(6);
    reversed.reverse();
    let b = restore(reversed);
    assert_eq!(b.paths_of(&b.queue.tracks), a.paths_of(&[5, 3, 1]));
    assert_eq!(b.queue.current, Some(1));
    assert_eq!((b.queue.repeat, b.volume, b.muted, b.tab, b.vis_mode), (Repeat::All, 42, true, Tab::Queue, VisMode::Wave));
    assert_eq!((b.eq.preamp_db, b.library_view.mode), (-3.0, BrowseMode::Genres));

    // the saved current file is gone: resume at the next one that still exists
    let mut gone = saved.clone();
    gone.queue[1] = fixture_dir().join("gone.wav");
    let b = restore_session(fake_tracks(6), &gone);
    assert_eq!(b.paths_of(&b.queue.tracks), a.paths_of(&[5, 1]));

    // a file played from outside the music folders (not in the scan) is read again
    let without_3: Vec<Track> = fake_tracks(6).into_iter().filter(|t| !t.path.ends_with("track03.wav")).collect();
    let b = restore(without_3);
    assert_eq!(b.paths_of(&b.queue.tracks), a.paths_of(&[5, 3, 1]));
    assert_eq!(b.queue.current, Some(1));
    // a file the scan didn't find but that exists (played from outside the music folders) stays
    let without_3: Vec<Track> = fake_tracks(6).into_iter().filter(|t| !t.path.ends_with("track03.wav")).collect();
    let b = restore(without_3);
    assert_eq!(b.paths_of(&b.queue.tracks), saved.queue);

    // view settings are saved only where they differ from the config, so config edits apply
    let mut cfg = test_config();
    (cfg.playback.resume_session, cfg.ui.compact, cfg.visualizer.mode) = (true, true, VisMode::Mirror);
    let mut d = App::build(cfg, test_paths(), &crate::Cli::default(), None);
    assert!(d.queue.shuffle == test_config().playback.shuffle && d.compact);
    d.state.session = saved.clone();
    d.apply_session_settings(false);
    assert_eq!((d.compact, d.vis_mode), (true, VisMode::Wave), "compact follows the edited config, wave was chosen in orbit");
    // no saved session yet: playback.shuffle / repeat apply
    let mut cfg = test_config();
    (cfg.playback.resume_session, cfg.playback.shuffle, cfg.playback.repeat) = (true, true, Repeat::One);
    let d = App::build(cfg, test_paths(), &crate::Cli::default(), None);
    assert_eq!((d.queue.shuffle, d.queue.repeat), (true, Repeat::One));

    // quitting before the first scan keeps the saved queue
    let mut c = App::build(test_config(), test_paths(), &crate::Cli::default(), None);
    c.scan = None;
    c.state.session = saved.clone();
    c.snapshot_session();
    assert_eq!(c.state.session.queue, saved.queue);
}

/// Tick until `done` holds (background threads are at work), for up to 10 s.
fn wait(app: &mut App, done: impl Fn(&App) -> bool) {
    for _ in 0..1000 {
        app.tick();
        if done(app) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("timed out; message: {}", msg(app));
}

#[test]
fn tag_editor_saves_changed_fields_and_quiet_rescans_pick_up_files() {
    use crate::lyrics::tests::{TempDir, wav};
    let dir = TempDir::new("tag-editor");
    for name in ["Alpha - One.wav", "Beta - Two.wav"] {
        dir.file(&format!("Album/{name}"), wav());
    }
    let mut cfg = test_config();
    cfg.library.dirs = vec![dir.0.to_string_lossy().into_owned()];
    cfg.library.rescan_every_secs = 0;
    let mut app = App::build(cfg, test_paths(), &crate::Cli::default(), None);
    wait(&mut app, |a| a.scan.is_none());
    let ids: Vec<TrackId> = (0..app.lib.len()).collect();
    assert_eq!(ids.len(), 2);

    app.open_tag_form(ids);
    let Some(Overlay::Tags(form)) = &mut app.overlay else { panic!("no tag editor") };
    assert_eq!(form.initial[..3], ["", "", "Album"], "titles and artists differ, the album is shared");
    assert_eq!(form.mixed[..3], [true, true, false]);
    form.focus = 2;
    form.inputs[2] = Input::with("Night Walk");
    form.inputs[5] = Input::with("19x9");
    app.handle_event(key(KeyCode::Enter));
    assert!(msg(&app).contains("must be numbers") && app.overlay.is_some(), "bad year: the form stays open");
    let Some(Overlay::Tags(form)) = &mut app.overlay else { panic!() };
    form.inputs[5] = Input::with("1999");
    app.handle_event(key(KeyCode::Enter));
    assert!(app.overlay.is_none());
    wait(&mut app, |a| a.scan.is_none() && a.lib.tracks.iter().all(|t| t.album == "Night Walk"));
    assert!(app.lib.tracks.iter().all(|t| t.year == Some(1999)));
    assert_eq!(app.lib.tracks.iter().map(|t| t.artist.as_str()).collect::<Vec<_>>(), ["Alpha", "Beta"], "untouched");
    assert_eq!(msg(&app), "saved tags of 2 tracks", "a quiet scan doesn't flash the track count");

    // background check: nothing changed, the library stays as it is; a new file shows up
    let generation = app.lib.generation();
    app.cfg.library.rescan_every_secs = 60;
    app.last_scan -= Duration::from_secs(61);
    app.tick();
    assert!(app.scan.is_some() && app.scan_progress.is_none(), "quiet: no progress shown");
    wait(&mut app, |a| a.scan.is_none());
    assert_eq!(app.lib.generation(), generation);
    dir.file("Album/Gamma - Three.wav", wav());
    app.last_scan -= Duration::from_secs(61);
    wait(&mut app, |a| a.lib.len() == 3);
}

#[test]
fn rescan_keeps_playback_and_remaps_by_path() {
    let mut app = app_with(6, true);
    app.queue.set(vec![1, 3, 4], Some(1));
    if app.engine.is_some() {
        app.play_queue_current(Duration::ZERO, false);
        app.tick();
    }
    app.library_view.track_state.select(Some(2));
    let selected = app.selected_lib_track().map(|id| app.lib.tracks[id].path.clone());
    let queued = app.paths_of(&app.queue.tracks);
    let playing_path = app.now_playing().map(|t| t.path.clone());

    let mut tracks = fake_tracks(6);
    tracks.reverse();
    app.on_scan_done(Library::from_tracks(Vec::new(), tracks));
    assert_eq!(app.paths_of(&app.queue.tracks), queued);
    assert_eq!(app.queue.current, Some(1));
    assert_eq!(app.now_playing().map(|t| t.path.clone()), playing_path);
    assert_eq!(app.selected_lib_track().map(|id| app.lib.tracks[id].path.clone()), selected);
    if app.engine.is_some() {
        assert_eq!(app.play_state(), PlayState::Playing);
    }

    // files the scan no longer finds (e.g. added from elsewhere) stay while queued
    app.on_scan_done(Library::from_tracks(Vec::new(), fake_tracks(2)));
    assert_eq!(app.paths_of(&app.queue.tracks), queued);
    assert_eq!(app.now_playing().map(|t| t.path.clone()), playing_path);
}

#[test]
fn mouse_tabs_lists_double_click_and_wheel() {
    let mut app = app_with(8, false);
    app.hit.tabs = vec![(Rect::new(0, 0, 10, 1), Tab::Library), (Rect::new(10, 0, 10, 1), Tab::Queue)];
    click(&mut app, 12, 0);
    assert_eq!(app.tab, Tab::Queue);
    click(&mut app, 3, 0);
    assert_eq!(app.tab, Tab::Library);
    app.handle_event(mouse(MouseEventKind::ScrollDown, 3, 0));
    assert_eq!(app.tab, Tab::Queue);
    app.handle_event(mouse(MouseEventKind::ScrollUp, 3, 0));
    assert_eq!(app.tab, Tab::Library);

    app.set_browse_mode(BrowseMode::Tracks);
    let n = app.library_view.tracks.len();
    assert_eq!(n, 8);
    app.library_view.pane = LibPane::Groups;
    app.hit.lists = vec![ListHit { area: Rect::new(40, 2, 60, 10), target: ListTarget::LibTracks, offset: 0, len: n, rows: 1 }];
    click(&mut app, 45, 5);
    assert_eq!(app.library_view.pane, LibPane::Tracks);
    assert_eq!(app.library_view.track_state.selected(), Some(3));
    assert!(app.queue.is_empty());
    click(&mut app, 45, 5);
    assert_eq!(app.queue.current, Some(3));
    app.handle_event(mouse(MouseEventKind::ScrollDown, 45, 5));
    assert_eq!(app.library_view.track_state.selected(), Some(4));
    app.handle_event(mouse(MouseEventKind::ScrollUp, 45, 5));
    assert_eq!(app.library_view.track_state.selected(), Some(3));
    // below the last row: focus only
    app.library_view.pane = LibPane::Modes;
    click(&mut app, 45, 11);
    assert_eq!((app.library_view.pane, app.library_view.track_state.selected()), (LibPane::Tracks, Some(3)));
    // buttons run their action
    app.hit.buttons = vec![(Rect::new(0, 20, 3, 1), Action::ToggleShuffle)];
    click(&mut app, 1, 20);
    assert!(app.queue.shuffle);
    // mouse off in the config: events are ignored
    app.cfg.ui.mouse = false;
    click(&mut app, 12, 0);
    assert_eq!(app.tab, Tab::Library);
}

#[test]
fn mouse_eq_volume_progress_and_overlays() {
    let mut app = app_with(4, true);
    app.open_eq();
    app.hit.eq_sliders = vec![(Rect::new(10, 5, 3, 13), 3)];
    click(&mut app, 11, 5);
    assert_eq!((app.eq.bands[2], app.eq_view.selected, app.eq.enabled), (12.0, 3, true));
    app.handle_event(mouse(MouseEventKind::Down(MouseButton::Left), 11, 11));
    assert_eq!(app.eq.bands[2], 0.0);
    app.handle_event(mouse(MouseEventKind::Drag(MouseButton::Left), 30, 17));
    assert_eq!(app.eq.bands[2], -12.0);
    app.handle_event(mouse(MouseEventKind::Up(MouseButton::Left), 30, 17));
    app.handle_event(mouse(MouseEventKind::ScrollUp, 11, 8));
    assert_eq!(app.eq.bands[2], -11.0);

    app.hit.volume = Some(Rect::new(100, 30, 11, 1));
    click(&mut app, 105, 30);
    assert_eq!(app.volume, 50);
    app.handle_event(mouse(MouseEventKind::ScrollUp, 105, 30));
    assert_eq!(app.volume, 55);

    // clicks outside an overlay close it; wheel inside the help scrolls it
    app.handle_action(Action::Help);
    app.hit.overlay = Some(Rect::new(20, 5, 40, 10));
    app.handle_event(mouse(MouseEventKind::ScrollDown, 25, 7));
    assert!(matches!(app.overlay, Some(Overlay::Help { scroll: 3 })));
    click(&mut app, 25, 7);
    app.handle_event(mouse(MouseEventKind::Down(MouseButton::Right), 25, 7));
    assert!(app.overlay.is_some());
    click(&mut app, 0, 0);
    assert!(app.overlay.is_none());

    if app.engine.is_none() {
        return;
    }
    app.queue.set(vec![0], Some(0));
    app.play_queue_current(Duration::ZERO, true);
    app.hit.progress = Some(Rect::new(0, 30, 100, 1));
    click(&mut app, 50, 30);
    assert!((app.position().as_secs_f32() - TRACK_SECS as f32 / 2.0).abs() < 0.3);
}

#[test]
fn mouse_in_overlay_lists() {
    let mut app = app_with(6, false);
    app.exec(Command::Search("song".into())).unwrap();
    app.hit.overlay = Some(Rect::new(10, 2, 60, 20));
    app.hit.lists = vec![
        ListHit { area: Rect::new(0, 0, 100, 30), target: ListTarget::LibTracks, offset: 0, len: 6, rows: 1 },
        ListHit { area: Rect::new(12, 4, 50, 10), target: ListTarget::SearchResults, offset: 0, len: 6, rows: 1 },
    ];
    click(&mut app, 20, 6);
    let Some(Overlay::Search { state, results, .. }) = &app.overlay else { panic!("search closed") };
    assert_eq!(state.selected(), Some(2));
    let id = results[2].id;
    click(&mut app, 20, 6);
    assert!(app.overlay.is_none());
    assert_eq!(app.queue.current_track(), Some(id));
}

#[test]
fn search_overlay_flow() {
    let mut app = app_with(6, true);
    app.handle_action(Action::Search);
    typ(&mut app, "song 04");
    let Some(Overlay::Search { results, .. }) = &app.overlay else { panic!("search closed") };
    assert_eq!(results.first().map(|h| h.id), Some(4));
    // tab enqueues and keeps searching
    app.handle_event(key(KeyCode::Tab));
    assert_eq!(app.queue.tracks, vec![4]);
    assert!(app.overlay.is_some());
    // enter plays it now, after the current track, and closes
    app.queue.set(vec![0, 1], Some(0));
    app.handle_event(key(KeyCode::Enter));
    assert!(app.overlay.is_none());
    assert_eq!((app.queue.tracks.clone(), app.queue.current), (vec![0, 4, 1], Some(1)));
    if app.engine.is_some() {
        assert_eq!(playing(&app), Some(4));
    }
    // opened prefilled by the command; ctrl+n / ctrl+p move
    app.exec(Command::Search("gamma".into())).unwrap();
    assert_eq!(input_text(&app), "gamma");
    app.handle_event(ctrl('n'));
    let Some(Overlay::Search { state, results, .. }) = &app.overlay else { panic!("search closed") };
    assert_eq!(state.selected(), Some(1.min(results.len() - 1)));
    let hits: Vec<TrackId> = results.iter().map(|h| h.id).collect();
    app.handle_event(ctrl('p'));
    // alt+enter: play next; alt+a: enqueue every result; esc closes
    let alt = |code| Event::Key(KeyEvent::new(code, KeyModifiers::ALT));
    app.handle_event(alt(KeyCode::Enter));
    assert_eq!(app.queue.tracks[2], hits[0]);
    let before = app.queue.len();
    app.handle_event(alt(KeyCode::Char('a')));
    assert_eq!(&app.queue.tracks[before..], &hits[..]);
    assert!(app.overlay.is_some());
    app.handle_event(key(KeyCode::Esc));
    assert!(app.overlay.is_none());
}

#[test]
fn command_palette_history_and_completion() {
    let mut app = app_with(3, false);
    app.handle_event(key(KeyCode::Char(':')));
    assert!(matches!(app.overlay, Some(Overlay::Command { .. })));
    typ(&mut app, "next");
    app.handle_event(key(KeyCode::Enter));
    assert!(app.overlay.is_none());
    for _ in 0..2 {
        app.handle_event(key(KeyCode::Char(':')));
        typ(&mut app, "vol 30");
        app.handle_event(key(KeyCode::Enter));
    }
    assert_eq!(app.command_history, ["next", "vol 30"]);

    app.handle_event(key(KeyCode::Char(':')));
    typ(&mut app, "dr");
    app.handle_event(key(KeyCode::Up));
    assert_eq!(input_text(&app), "vol 30");
    app.handle_event(key(KeyCode::Up));
    app.handle_event(key(KeyCode::Up));
    assert_eq!(input_text(&app), "next");
    app.handle_event(key(KeyCode::Down));
    assert_eq!(input_text(&app), "vol 30");
    app.handle_event(key(KeyCode::Down));
    assert_eq!(input_text(&app), "dr");

    app.handle_event(ctrl('u'));
    typ(&mut app, "re");
    let expected = app.completions_for("re");
    app.handle_event(key(KeyCode::Tab));
    if let Some(first) = expected.first() {
        assert_eq!(input_text(&app), *first);
    }
    app.handle_event(key(KeyCode::Esc));
    assert!(app.overlay.is_none());
    app.handle_event(key(KeyCode::Char(':')));
    app.handle_event(key(KeyCode::Backspace));
    assert!(app.overlay.is_none());

    // playlist names complete for commands that take one
    app.playlists.lists.push(Playlist { name: "Road Trip".into(), ..Playlist::default() });
    // names with spaces are quoted so the parser reads them as one argument
    assert!(app.completions_for("load ro").contains(&"load \"Road Trip\"".to_string()), "{:?}", app.completions_for("load ro"));
}

#[test]
fn help_scrolls_and_closes_without_quitting() {
    let mut app = app_with(1, false);
    app.handle_event(key(KeyCode::Char('?')));
    app.handle_event(key(KeyCode::Char('j')));
    assert!(matches!(app.overlay, Some(Overlay::Help { scroll: 1 })));
    app.handle_event(key(KeyCode::Char('G')));
    assert!(matches!(app.overlay, Some(Overlay::Help { scroll: u16::MAX })));
    app.handle_event(key(KeyCode::Char('g')));
    assert!(matches!(app.overlay, Some(Overlay::Help { scroll: 0 })));
    // playback keys still work while it's open
    app.handle_event(key(KeyCode::Char('+')));
    assert_eq!(app.volume, 5);
    app.handle_event(key(KeyCode::Char('q')));
    assert!(app.overlay.is_none());
    assert!(!app.should_quit);
}

#[test]
fn playlist_picker_prompts_and_confirm() {
    let mut app = app_with(4, false);
    app.playlists.lists.push(Playlist { name: "Mix".into(), ..Playlist::default() });
    app.library_view.track_state.select(Some(1));
    let id = app.library_view.tracks[1];
    app.handle_action(Action::AddToPlaylist);
    let Some(Overlay::PickPlaylist { tracks, state }) = &app.overlay else { panic!("no picker") };
    assert_eq!((tracks.clone(), state.selected()), (vec![id], Some(1)));
    app.handle_event(key(KeyCode::Up));
    app.handle_event(key(KeyCode::Enter));
    assert!(matches!(&app.overlay, Some(Overlay::Prompt { purpose: PromptPurpose::NewPlaylist(t), .. }) if *t == vec![id]));
    app.handle_event(key(KeyCode::Esc));
    assert!(app.overlay.is_none());

    // rename is prefilled; an empty name is refused and the prompt stays open
    app.playlist_view.list_state.select(Some(Smart::ALL.len()));
    app.handle_action(Action::RenamePlaylist);
    assert!(matches!(&app.overlay, Some(Overlay::Prompt { input, purpose: PromptPurpose::RenamePlaylist(_), .. }) if input.text == "Mix"));
    app.handle_event(ctrl('u'));
    app.handle_event(key(KeyCode::Enter));
    assert!(app.overlay.is_some());
    app.handle_event(key(KeyCode::Esc));

    // deleting from the list pane asks first; smart playlists can't be deleted
    app.set_tab(Tab::Playlists);
    app.playlist_view.pane = PlPane::Lists;
    app.handle_action(Action::Remove);
    assert!(matches!(&app.overlay, Some(Overlay::Confirm { action: ConfirmAction::DeletePlaylist(_), .. })));
    app.handle_event(key(KeyCode::Esc));
    app.handle_action(Action::Top);
    app.handle_action(Action::Remove);
    assert!(app.overlay.is_none());
    assert_eq!(msg(&app), "smart playlists are read-only");

    app.handle_action(Action::SaveQueue);
    assert_eq!(msg(&app), "the queue is empty");
    app.queue.set(vec![0], Some(0));
    app.handle_action(Action::SaveQueue);
    assert!(matches!(&app.overlay, Some(Overlay::Prompt { purpose: PromptPurpose::SaveQueue, .. })));
    // saving over an existing playlist (any case) asks first
    typ(&mut app, "mix");
    app.handle_event(key(KeyCode::Enter));
    assert!(matches!(&app.overlay, Some(Overlay::Confirm { action: ConfirmAction::SaveQueueAs(n), .. }) if n == "mix"));
    app.handle_event(key(KeyCode::Char('n')));
    assert!(app.overlay.is_none() && app.playlists.lists[0].tracks.is_empty());
}

#[test]
fn plays_count_at_the_end_and_once_across_a_resume() {
    // count_play_after = 1.0: no tick sees the very end, the track ending counts it; Most
    // Played follows while it's on screen
    let mut cfg = test_config();
    cfg.playback.count_play_after = 1.0;
    let mut app = app_cfg(cfg, 3, false);
    app.set_tab(Tab::Playlists);
    app.handle_action(Action::Down);
    assert_eq!(app.selected_entry(), Some(PlaylistEntry::Smart(Smart::MostPlayed)));
    app.queue.set(vec![0, 1, 2], Some(0));
    (app.setup_track, app.counted) = (Some(0), false);
    app.on_engine_event(EngineEvent::Advanced { from: 0, to: 1 });
    app.on_engine_event(EngineEvent::Finished(1));
    assert_eq!((app.plays(0), app.plays(1), app.plays(2)), (1, 1, 0));
    assert_eq!(app.playlist_view.tracks.len(), 2);

    // a session resumed past the count point was counted before the restart
    let mut app = app_with(3, true);
    if app.engine.is_none() {
        return;
    }
    app.queue.set(vec![0], Some(0));
    app.play_queue_current(Duration::from_secs(TRACK_SECS as u64 * 6 / 10), true);
    app.tick();
    assert!(app.counted);
    app.play_queue_current(Duration::ZERO, true);
    app.tick();
    assert!(!app.counted);
}

#[test]
fn playlist_view_counts_missing_files() {
    let mut app = app_with(4, false);
    let paths = app.paths_of(&[2, 0]);
    let tracks = vec![paths[0].clone(), PathBuf::from("/nope/gone.mp3"), paths[1].clone()];
    app.playlists.lists.push(Playlist { name: "Road".into(), tracks, ..Playlist::default() });
    app.set_tab(Tab::Playlists);
    app.handle_action(Action::Bottom);
    assert_eq!(app.selected_entry(), Some(PlaylistEntry::User(0)));
    assert_eq!((app.playlist_view.tracks.clone(), app.playlist_view.missing), (vec![2, 0], 1));
    assert_eq!(app.playlist_view.rows, vec![0, 2]);
    app.handle_action(Action::Select);
    assert_eq!(app.queue.tracks, vec![2, 0]);
    app.handle_action(Action::Right);
    assert_eq!(app.playlist_view.pane, PlPane::Tracks);
    assert_eq!(app.selection(), vec![2]);
}

#[test]
fn equalizer_keys() {
    let mut app = app_with(1, false);
    app.handle_action(Action::TabEqualizer);
    assert!(app.on_eq());
    app.handle_action(Action::Right);
    assert_eq!(app.eq_view.selected, 1);
    app.handle_action(Action::Up);
    assert_eq!((app.eq.bands[0], app.eq.enabled, app.eq.preset.as_str()), (1.0, true, "custom"));
    app.handle_action(Action::Down);
    assert_eq!((app.eq.bands[0], app.eq.preset.as_str()), (0.0, "flat"));
    app.handle_action(Action::Bottom);
    assert_eq!(app.eq.bands[0], -EQ_MAX_DB);
    app.handle_action(Action::Select);
    assert_eq!(app.eq.bands[0], 0.0);
    app.handle_action(Action::Left);
    assert_eq!(app.eq_view.selected, 0);
    // Left from the preamp goes back to the pages, Right into the sliders again
    app.handle_action(Action::Left);
    assert_eq!(app.settings_view.pane, SetPane::Pages);
    app.handle_action(Action::Right);
    assert!(app.on_eq());
    app.handle_action(Action::PageUp);
    assert_eq!(app.eq.preamp_db, 3.0);
    app.handle_action(Action::EqNextPreset);
    assert_eq!(app.eq.preset, EQ_PRESETS[1].0);
    app.handle_action(Action::EqPrevPreset);
    assert_eq!(app.eq.preset, EQ_PRESETS[0].0);
    app.eq.preset = "custom".into();
    app.handle_action(Action::EqPrevPreset);
    assert_eq!(app.eq.preset, EQ_PRESETS[EQ_PRESETS.len() - 1].0);
    app.handle_action(Action::EqReset);
    assert_eq!((app.eq.preamp_db, app.eq.bands, app.eq.preset.as_str()), (0.0, [0.0; 10], "flat"));
    app.handle_action(Action::FocusPrev);
    assert_eq!(app.settings_view.pane, SetPane::Pages);
}

#[test]
fn now_playing_opens_from_the_player_bar() {
    let mut app = app_with(2, false);
    app.set_tab(Tab::Queue);
    app.hit.bar = Rect::new(0, 30, 100, 5);
    app.hit.buttons = vec![(Rect::new(90, 31, 3, 1), Action::ToggleShuffle)];
    click(&mut app, 10, 31);
    assert_eq!(app.tab, Tab::NowPlaying);
    // its buttons still do their own thing
    click(&mut app, 91, 31);
    assert_eq!(app.tab, Tab::NowPlaying);
    assert!(app.queue.shuffle);
    // a second click goes back where it was opened from, and so do the key and esc
    click(&mut app, 10, 31);
    assert_eq!(app.tab, Tab::Queue);
    app.handle_action(Action::TabNowPlaying);
    assert_eq!(app.tab, Tab::NowPlaying);
    app.handle_action(Action::Back);
    assert_eq!(app.tab, Tab::Queue);
    // it isn't in the tab bar; stepping tabs from it goes on from where it was opened
    assert!(!Tab::ALL.contains(&Tab::NowPlaying));
    app.handle_action(Action::TabNowPlaying);
    app.handle_action(Action::NextTab);
    assert_eq!(app.tab, Tab::Playlists);
}

#[test]
fn sleep_timer_cycles_and_expires() {
    let mut app = app_with(1, true);
    let seen: Vec<String> = (0..8)
        .map(|_| {
            app.handle_action(Action::SleepTimer);
            msg(&app)
        })
        .collect();
    let want = ["15", "30", "45", "60", "90"].map(|m| format!("sleep in {m} min"));
    assert_eq!(seen[..5], want);
    assert_eq!(seen[5..], ["sleep at end of track", "sleep timer off", "sleep in 15 min"]);
    app.queue.set(vec![0], Some(0));
    app.play_queue_current(Duration::ZERO, false);
    app.sleep = Some(Sleep::At(Instant::now()));
    app.tick();
    assert_eq!((app.sleep, msg(&app).as_str()), (None, "sleep timer: paused"));
    if app.engine.is_some() {
        assert_eq!(app.play_state(), PlayState::Paused);
    }
}

#[test]
fn ab_loop_cycles() {
    let mut app = app_with(1, true);
    assert!(app.exec(Command::Loop(LoopArg::A)).is_err());
    if app.engine.is_none() {
        return;
    }
    let secs = |d: Option<Duration>| d.map(|d| d.as_secs_f32().round() as u64);
    app.queue.set(vec![0], Some(0));
    app.play_queue_current(Duration::from_secs(2), true);
    app.tick();
    app.handle_action(Action::AbLoop);
    assert_eq!((secs(app.ab.0), app.ab.1), (Some(2), None));
    app.exec(Command::Seek(SeekTarget::Absolute(Duration::from_secs(1)))).unwrap();
    // before A: `:loop b` explains, the key clears (rather than failing on every press)
    assert!(app.exec(Command::Loop(LoopArg::B)).unwrap_err().contains("B must be after A"));
    app.handle_action(Action::AbLoop);
    assert_eq!(app.ab, (None, None));
    app.exec(Command::Seek(SeekTarget::Absolute(Duration::from_secs(2)))).unwrap();
    app.handle_action(Action::AbLoop);
    app.exec(Command::Seek(SeekTarget::Absolute(Duration::from_secs(5)))).unwrap();
    app.handle_action(Action::AbLoop);
    assert_eq!((secs(app.ab.0), secs(app.ab.1)), (Some(2), Some(5)));
    app.handle_action(Action::AbLoop);
    assert_eq!(app.ab, (None, None));
}

#[test]
fn gapless_preload_follows_the_queue() {
    let mut cfg = test_config();
    cfg.playback.gapless = true;
    let mut app = app_cfg(cfg, 4, true);
    if app.engine.is_none() {
        return;
    }
    let preloaded = |app: &App| app.engine.as_ref().unwrap().preloaded();
    app.queue.set(vec![0, 1, 2], Some(0));
    app.play_queue_current(Duration::ZERO, false);
    app.tick();
    assert_eq!(preloaded(&app), Some(1));
    app.queue.repeat = Repeat::One;
    app.tick();
    assert_eq!(preloaded(&app), Some(0));
    app.queue.repeat = Repeat::Off;
    app.queue.stop_after_current = true;
    app.tick();
    assert_eq!(preloaded(&app), None);
    app.queue.stop_after_current = false;
    app.sleep = Some(Sleep::EndOfTrack);
    app.tick();
    assert_eq!(preloaded(&app), None);
    app.sleep = None;
    app.tick();
    assert_eq!(preloaded(&app), Some(1));
}

#[test]
fn lyrics_offset_is_per_track() {
    let mut app = app_with(2, true);
    if app.engine.is_none() {
        return;
    }
    app.cfg.lyrics.offset_ms = 100;
    app.queue.set(vec![0, 1], Some(0));
    app.play_queue_current(Duration::ZERO, false);
    app.tick();
    app.handle_action(Action::LyricsOffsetUp);
    app.handle_action(Action::LyricsOffsetUp);
    assert_eq!((msg(&app).as_str(), app.lyrics_offset_ms), ("lyrics offset +500 ms", 600));
    app.handle_action(Action::Next);
    app.tick();
    assert_eq!(app.lyrics_offset_ms, 100);
    app.handle_action(Action::LyricsOffsetDown);
    assert_eq!(msg(&app), "lyrics offset -250 ms");
    assert_eq!(app.state.session.lyrics_offsets.len(), 2);
    app.exec(Command::LyricsOffset(Level::Reset)).unwrap();
    assert_eq!(app.state.session.lyrics_offsets.len(), 1);
}

#[test]
fn lyrics_scroll_and_follow() {
    let mut app = app_with(1, false);
    let mut lyrics = Lyrics::default();
    lyrics.synced = true;
    lyrics.lines = (0..20)
        .map(|i| crate::lyrics::LyricLine { time: Some(Duration::from_secs(i)), text: format!("line {i}"), ..Default::default() })
        .collect();
    app.lyrics = Some(lyrics);
    app.set_tab(Tab::NowPlaying);
    app.hit.lyrics = Some(Rect::new(0, 0, 40, 6));
    assert!(app.lyrics_following());
    app.handle_action(Action::Down);
    assert!(!app.lyrics_following());
    assert_eq!(app.lyrics_scroll, 1);
    app.handle_action(Action::PageDown);
    assert_eq!(app.lyrics_scroll, 7);
    app.handle_action(Action::Bottom);
    assert_eq!(app.lyrics_scroll, 19);
    // follows the song again a few seconds after the last scroll
    app.lyrics_manual = Some(Instant::now() - LYRICS_FOLLOW_AFTER);
    app.tick();
    assert!(app.lyrics_following());
    assert_eq!(app.lyrics_scroll, 0);
    app.handle_action(Action::Up);
    assert!(!app.lyrics_following());
    app.handle_action(Action::JumpToCurrent);
    assert!(app.lyrics_following());
    // the wheel scrolls three lines; a click on the panel follows again
    app.handle_event(mouse(MouseEventKind::ScrollDown, 5, 2));
    assert_eq!(app.lyrics_scroll, 3);
    click(&mut app, 5, 2);
    assert!(app.lyrics_following());
}

#[test]
fn reload_config_applies_changes() {
    let mut app = app_with(1, false);
    app.volume = 90;
    std::fs::create_dir_all(&app.paths.config_dir).unwrap();
    let config = "[ui]\ncompact = true\n[playback]\nmax_volume = 50\n[keys]\n\"F2\" = \":vol 10\"\n\"w\" = \"fly\"\n";
    std::fs::write(&app.paths.config_file, config).unwrap();
    app.handle_action(Action::ReloadConfig);
    assert!(app.compact);
    assert_eq!(app.volume, 50);
    assert_eq!(app.message.as_ref().map(|m| m.kind), Some(MsgKind::Warn));
    assert!(msg(&app).starts_with("config reloaded"));
    let f2 = KeyEvent::new(KeyCode::F(2), KeyModifiers::NONE);
    assert_eq!(app.keymap.get(&f2), Some(&Binding::Command("vol 10".into())));
    std::fs::write(&app.paths.config_file, "[ui\n").unwrap();
    assert!(app.exec(Command::ReloadConfig).is_err());
    assert!(app.compact);
    let _ = std::fs::remove_dir_all(&app.paths.config_dir);
}

#[test]
fn favorites_and_redraw_policy() {
    let mut app = app_with(3, false);
    app.handle_action(Action::ToggleFavorite);
    let first = app.describe(&[app.library_view.tracks[0]]);
    assert_eq!(msg(&app), format!("{} {first}", app.icons.favorite));

    app.tick();
    app.dirty = false;
    app.message = None;
    assert!(!app.needs_redraw());
    assert_eq!(app.frame_timeout(), IDLE_TICK);
    app.flash("hi", MsgKind::Info);
    assert!(app.needs_redraw());
    assert!(app.frame_timeout() < IDLE_TICK);
    app.dirty = false;
    app.message.as_mut().unwrap().at = Instant::now() - Duration::from_secs(1);
    assert!(!app.needs_redraw());
    app.message.as_mut().unwrap().at = Instant::now() - Duration::from_secs(10);
    app.tick();
    assert!(app.message.is_none() && app.dirty);
    app.handle_action(Action::Redraw);
    assert!(app.force_clear);
}

// ---- REVIEW regression tests (each fails on the integrated code) ----

#[test]
fn review_delete_confirmation_deletes_the_named_playlist() {
    let mut app = app_with(2, false);
    app.exec(Command::PlaylistNew("Zed".into())).unwrap();
    app.set_tab(Tab::Playlists);
    app.playlist_view.pane = PlPane::Lists;
    app.playlist_view.list_state.select(Some(Smart::ALL.len() + app.playlists.find("Zed").unwrap()));
    app.handle_action(Action::Remove);
    assert!(matches!(&app.overlay, Some(Overlay::Confirm { message, .. }) if message.contains("Zed")));
    // meanwhile, `orbit ctl playlist new Alpha` sorts in before "Zed"
    app.exec(Command::PlaylistNew("Alpha".into())).unwrap();
    app.handle_event(key(KeyCode::Char('y')));
    let left: Vec<&str> = app.playlists.lists.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(left, ["Alpha"], "the dialog asked about \"Zed\"");
}

#[test]
fn review_f_on_the_favorites_list_keeps_favorites() {
    let mut app = app_with(3, false);
    app.library_view.track_state.select(Some(0));
    app.handle_action(Action::ToggleFavorite);
    app.library_view.track_state.select(Some(1));
    app.handle_action(Action::ToggleFavorite);
    let favs = |app: &App| app.lib.all_ids().into_iter().filter(|&id| app.is_favorite(id)).count();
    assert_eq!(favs(&app), 2);
    app.set_tab(Tab::Playlists); // default: lists pane, "Favorites" selected
    assert_eq!(app.selected_entry(), Some(PlaylistEntry::Smart(Smart::Favorites)));
    app.handle_action(Action::ToggleFavorite);
    assert_eq!(favs(&app), 2, "one keypress wiped every favorite: {}", msg(&app));
}

#[test]
fn review_config_eq_preset_sets_the_bands() {
    let mut cfg = test_config();
    cfg.eq.enabled = true;
    cfg.eq.preset = "rock".into(); // bands left at their default (flat), as the docs allow
    let app = app_cfg(cfg, 1, false);
    assert_eq!(app.eq.preset, "rock");
    assert_eq!(Some(app.eq.bands), crate::dsp::eq_preset("rock"), "the EQ shows \"rock\" but is flat");
}

#[test]
fn review_session_restore_keeps_queued_files_outside_the_library() {
    let outside = fixture_dir().join("track11.wav"); // exists on disk, not in the 4-track library
    let mut cfg = test_config();
    cfg.playback.resume_session = true;
    let mut b = App::build(cfg, test_paths(), &crate::Cli::default(), None);
    b.scan = None;
    b.state.session.queue = vec![outside.clone()];
    b.state.session.current = Some(0);
    b.on_scan_done(Library::from_tracks(vec![fixture_dir().to_path_buf()], fake_tracks(4)));
    assert_eq!(b.paths_of(&b.queue.tracks), vec![outside], "the saved queue was dropped on restore");
}

#[test]
fn language_radio_needs_lyrics_online_and_keeps_to_its_rule() {
    let mut app = app_with(8, false);
    let (mut features, mut langs) = (Features::default(), Languages::default());
    let codes = [Some("ja"), Some("ja"), Some("ja"), Some("ja"), Some("ko"), Some("ko"), None, Some("en")];
    for (i, t) in app.lib.tracks.iter().enumerate() {
        features.insert(&t.path, Some(vec![i as f32; crate::radio::FEATURE_DIM]));
        langs.set(&t.path, codes[i]);
    }
    app.features = Some(features);
    app.langs = Some(langs);
    fn lang_of<'a>(app: &'a App, ids: &[TrackId]) -> Vec<Option<&'a str>> {
        ids.iter().map(|id| app.langs.as_ref().unwrap().get(&app.lib.tracks[*id].path)).collect()
    }

    // without lyrics online the rule can't be set, and a remembered one doesn't apply
    app.cfg.lyrics.online = false;
    assert!(app.exec(Command::Radio(Some(RadioLanguage::Same))).unwrap_err().contains("online = true"));
    app.state.session.radio_language = RadioLanguage::Same;
    assert_eq!(app.similar(&[0], 10).len(), 7, "any language");

    app.cfg.lyrics.online = true;
    let same = app.similar(&[0], 10);
    assert_eq!(lang_of(&app, &same), [Some("ja"); 3]);
    app.state.session.radio_language = RadioLanguage::Other;
    let mut other = lang_of(&app, &app.similar(&[0], 10));
    other.sort();
    assert_eq!(other, [Some("en"), Some("ko"), Some("ko")], "no Japanese, no unknowns");
    assert_eq!(app.similar(&[6], 10).len(), 7, "a seed of unknown language: any language");
}

#[test]
fn queue_peek_opens_where_the_queue_isnt_shown_and_jumps() {
    let mut app = app_with(6, false);
    app.queue.set(vec![0, 1, 2, 3], Some(0));
    app.tab = Tab::Queue;
    app.handle_action(Action::QueuePeek);
    assert!(app.overlay.is_none(), "the queue is on screen");
    app.tab = Tab::Library;
    app.handle_action(Action::QueuePeek);
    let selected = |app: &App| match app.overlay {
        Some(Overlay::UpNext { selected }) => Some(selected),
        _ => None,
    };
    assert_eq!(selected(&app), Some(0));
    for _ in 0..5 {
        app.handle_event(key(KeyCode::Down));
    }
    assert_eq!(selected(&app), Some(2), "three tracks up next");
    app.handle_event(key(KeyCode::Up));
    app.handle_event(key(KeyCode::Enter));
    assert_eq!((app.overlay.is_none(), app.queue.current), (true, Some(2)));
    app.handle_action(Action::QueuePeek);
    app.handle_event(key(KeyCode::Char('u')));
    assert!(app.overlay.is_none(), "its key closes it");
}

#[test]
fn tap_to_sync_lyrics() {
    let (engine, mut out) = Engine::new_detached();
    let mut app = app_cfg(test_config(), 2, false);
    app.engine = Some(engine);
    app.queue.set(vec![0], Some(0));
    app.play_queue_current(Duration::ZERO, false);
    app.tick();
    // the song opens with its first line
    app.lyrics = Some(crate::lyrics::parse_lrc("[00:00.00]zero\n[00:01.50]♪\n[00:03.00]two\n[00:05.00]three\n[00:07.00]four\n[00:08.00]five"));
    // the fixture is 8 kHz mono: a sample is 1/8 ms
    let mut play_to = |app: &App, ms: u64| {
        while app.position() < Duration::from_millis(ms) {
            out.next();
        }
    };
    let press = |app: &mut App, code: KeyCode| app.handle_event(key(code));
    let sync = |app: &App| match &app.overlay {
        Some(Overlay::SyncLyrics { line, taps, countdown, .. }) => Some((*line, taps.clone(), countdown.is_some())),
        _ => None,
    };
    let count_down = |app: &mut App| {
        if let Some(Overlay::SyncLyrics { countdown: Some(at), .. }) = &mut app.overlay {
            *at -= SYNC_COUNTDOWN;
        }
        app.tick();
    };

    app.handle_action(Action::SyncLyrics);
    assert_eq!(sync(&app), Some((0, vec![], true)));
    assert_eq!((app.play_state(), app.position()), (PlayState::Paused, Duration::ZERO), "waits at the start");
    press(&mut app, KeyCode::Char(' '));
    assert_eq!(sync(&app).unwrap().1, Vec::<i64>::new(), "no taps during the countdown");
    count_down(&mut app);
    assert_eq!((sync(&app).unwrap().2, app.play_state()), (false, PlayState::Playing));

    play_to(&app, 300);
    press(&mut app, KeyCode::Char(' '));
    assert_eq!(sync(&app), Some((2, vec![300], false)), "the instrumental break is skipped");
    press(&mut app, KeyCode::Right);
    assert_eq!(sync(&app), Some((3, vec![300], true)), "→ skips a line, with a countdown");
    assert_eq!((app.play_state(), app.position()), (PlayState::Paused, Duration::from_millis(1000)), "4 s before it");
    count_down(&mut app);
    press(&mut app, KeyCode::Char('s'));
    assert_eq!(app.speed, 0.5);
    for ms in [5400, 7500] {
        play_to(&app, ms);
        press(&mut app, KeyCode::Char(' '));
    }
    assert_eq!(sync(&app).unwrap().1, [300, 400, 500]);
    play_to(&app, 8600);
    press(&mut app, KeyCode::Char(' '));
    assert!(app.overlay.is_none(), "four taps are enough");
    assert_eq!((app.lyrics_offset_ms, app.speed), (450, 1.0), "their average, at the speed from before");

    // Esc changes nothing; r counts down again before the line
    app.handle_action(Action::SyncLyrics);
    count_down(&mut app);
    play_to(&app, 1000);
    press(&mut app, KeyCode::Char(' '));
    press(&mut app, KeyCode::Esc);
    assert_eq!((app.overlay.is_none(), app.lyrics_offset_ms), (true, 450));
    app.handle_action(Action::SyncLyrics);
    count_down(&mut app);
    press(&mut app, KeyCode::Char('r'));
    assert_eq!((sync(&app).unwrap().2, app.play_state()), (true, PlayState::Paused));

    app.overlay = None;
    app.lyrics = None;
    app.handle_action(Action::SyncLyrics);
    assert!(app.overlay.is_none() && msg(&app).contains("no lyrics"));
}

#[test]
fn review_relative_seek_with_a_huge_step_does_not_panic() {
    let (engine, _out) = Engine::new_detached();
    let mut app = app_cfg(test_config(), 2, false);
    app.engine = Some(engine);
    app.queue.set(vec![0], Some(0));
    app.play_queue_current(Duration::from_secs(1), true);
    // `seek +18446744073709549568` parses to a Duration this large
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| app.exec(Command::Seek(SeekTarget::Forward(Duration::from_secs(u64::MAX))))));
    assert!(r.is_ok(), "seek panicked");
}

/// The test app on the Settings tab, its config written to its config file (so reloads keep it),
/// with `key`'s setting selected.
fn on_setting(app: &mut App, key: &str) {
    std::fs::create_dir_all(&app.paths.config_dir).unwrap();
    std::fs::write(&app.paths.config_file, toml::to_string(&app.cfg).unwrap()).unwrap();
    app.handle_action(Action::TabSettings);
    let pages = crate::settings::pages();
    let (page, row) = pages
        .iter()
        .enumerate()
        .find_map(|(p, id)| {
            crate::settings::items(*id).iter().position(|i| matches!(i, crate::settings::Item::Option(s) if s.key == key)).map(|r| (p, r))
        })
        .unwrap();
    app.select_row(ListTarget::SetPages, page);
    app.handle_action(Action::Select); // into the page
    app.select_row(ListTarget::SetItems, row);
}

fn type_in(app: &mut App, text: &str) {
    match &mut app.overlay {
        Some(Overlay::Prompt { input, .. }) => *input = Input::with(text),
        other => panic!("no prompt: {other:?}"),
    }
    app.handle_event(key(KeyCode::Enter));
}

#[test]
fn settings_change_the_config_and_the_session() {
    let mut app = app_with(3, false);
    on_setting(&mut app, "ui.compact");
    app.handle_action(Action::Select);
    assert!(app.compact && app.cfg.ui.compact);
    assert!(std::fs::read_to_string(&app.paths.config_file).unwrap().contains("compact = true"));
    // switched back for the session only, the setting shows that, and switching it on again follows
    app.handle_action(Action::ToggleCompact);
    assert!(!app.compact);
    app.handle_action(Action::Right);
    assert!(app.compact);
    // the remove key goes back to the default, written out (the line and the comments above it stay)
    app.handle_action(Action::Remove);
    assert!(!app.cfg.ui.compact && !app.compact);
    assert!(std::fs::read_to_string(&app.paths.config_file).unwrap().contains("compact = false"));
    assert_eq!(app.settings_view.pane, SetPane::Items);

    // sliders step, and take a typed value (kept in their range)
    on_setting(&mut app, "ui.fps");
    app.handle_action(Action::Right);
    assert_eq!(app.cfg.ui.fps, 35);
    app.handle_action(Action::Select);
    type_in(&mut app, "1000 fps");
    assert_eq!(app.cfg.ui.fps, 240);
    assert!(app.overlay.is_none());

    // a choice cycles; Left on a text setting goes back to the pages instead
    on_setting(&mut app, "playback.repeat");
    app.handle_action(Action::Right);
    assert_eq!(app.cfg.playback.repeat, Repeat::All);
    on_setting(&mut app, "ui.title_format");
    app.handle_action(Action::Left);
    assert_eq!(app.settings_view.pane, SetPane::Pages);

    // the browse column's share is written as [browse, tracks]
    on_setting(&mut app, "ui.library_split");
    app.handle_action(Action::Right);
    assert_eq!(app.cfg.ui.library_split, vec![27, 73]);

    // lists are typed comma-separated
    on_setting(&mut app, "library.extensions");
    app.handle_action(Action::Select);
    type_in(&mut app, "mp3, flac,, opus ");
    assert_eq!(app.cfg.library.extensions, ["mp3", "flac", "opus"]);
}

#[test]
fn settings_bind_keys_and_colors() {
    let mut app = app_with(3, false);
    on_setting(&mut app, "ui.fps");
    let pages = crate::settings::pages();
    let playback = pages.iter().position(|p| *p == crate::settings::PageId::Keys("Playback")).unwrap();
    app.select_row(ListTarget::SetPages, playback);
    let next = app.settings_items().iter().position(|i| *i == crate::settings::Item::Key(Action::Next)).unwrap();
    app.select_row(ListTarget::SetItems, next);
    app.handle_action(Action::Select);
    assert!(matches!(app.overlay, Some(Overlay::BindKey(Action::Next))));
    app.handle_event(Event::Key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::ALT)));
    assert!(app.overlay.is_none());
    assert!(app.keymap.keys_for(Action::Next).contains(&"alt+x".to_string()));
    app.handle_action(Action::Remove);
    assert!(!app.keymap.keys_for(Action::Next).contains(&"alt+x".to_string()));

    let colors = pages.iter().position(|p| *p == crate::settings::PageId::Colors).unwrap();
    app.select_row(ListTarget::SetPages, colors);
    let accent = app.settings_items().iter().position(|i| *i == crate::settings::Item::Color("accent")).unwrap();
    app.select_row(ListTarget::SetItems, accent);
    app.handle_action(Action::Select);
    type_in(&mut app, "not a color");
    assert!(app.overlay.is_some(), "a bad color keeps the prompt open");
    type_in(&mut app, "#ff79c6");
    assert_eq!(app.theme.accent, Color::Rgb(0xff, 0x79, 0xc6));
}

#[test]
fn queue_remembers_the_group_it_plays() {
    let mut app = app_with(6, false);
    app.set_tab(Tab::Library);
    app.library_view.pane = LibPane::Groups;
    app.handle_action(Action::Select);
    let v = &app.library_view;
    let group = v.groups[v.group_state.selected().unwrap()].name.clone();
    assert_eq!(app.queue.source, Some(QueueSource::Group { mode: v.mode, name: group }));
    // kept in the session
    app.snapshot_session();
    assert_eq!(app.state.session.queue_source, app.queue.source);
    // a queue filled any other way plays from nowhere in particular
    app.exec(Command::Clear).unwrap();
    assert_eq!(app.queue.source, None);
    // and one track on its own doesn't make its group the source
    app.cfg.playback.on_select = PlayContext::Single;
    app.library_view.pane = LibPane::Tracks;
    app.handle_action(Action::Select);
    assert_eq!(app.queue.source, None);
}

#[test]
fn artist_and_album_names_lead_to_the_library() {
    let mut app = app_with(6, false);
    let t = app.lib.get(4).cloned().unwrap();
    app.set_tab(Tab::Queue);
    app.hit.links = vec![(Rect::new(10, 3, 8, 1), Link::Album(t.id)), (Rect::new(10, 2, 8, 1), Link::Artist(t.id))];
    click(&mut app, 12, 3);
    let v = &app.library_view;
    assert_eq!((app.tab, v.mode, v.pane), (Tab::Library, BrowseMode::Albums, LibPane::Tracks));
    assert_eq!(v.groups[v.group_state.selected().unwrap()].name, t.album);
    assert_eq!(v.track_state.selected().map(|i| v.tracks[i]), Some(t.id));
    app.hit.links = vec![(Rect::new(10, 2, 8, 1), Link::Artist(t.id))];
    click(&mut app, 12, 2);
    assert_eq!(app.library_view.mode, BrowseMode::Artists);
    assert!(app.library_view.tracks.contains(&t.id));
}
