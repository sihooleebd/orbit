//! Playback: starting, skipping and seeking tracks, what the engine reports (a track started, ended, failed), play counts, the sleep timer, and the equalizer.

use super::*;

impl App {
    pub(super) fn on_engine_event(&mut self, ev: EngineEvent) {
        self.dirty = true;
        match ev {
            // several loads in one frame (fast skipping): only the last one still plays
            EngineEvent::Started(id) if self.is_current(id) => self.on_started(id),
            EngineEvent::Started(_) => {}
            EngineEvent::Advanced { from, to } => {
                self.count_ended(from);
                if self.queue.advance() != Some(to)
                    && let Some(i) = self.queue.tracks.iter().position(|t| *t == to)
                {
                    self.queue.jump(i);
                }
                self.on_started(to);
            }
            EngineEvent::Finished(from) => {
                self.count_ended(from);
                self.on_finished();
            }
            EngineEvent::Error { track, message } => {
                self.flash(message, MsgKind::Error);
                if track.is_some() && self.play_state() == PlayState::Stopped {
                    self.skip_failed(false);
                }
            }
        }
    }

    /// A track began: art, lyrics, accent, notification, title; restart play counting.
    pub(super) fn on_started(&mut self, id: TrackId) {
        let Some(track) = self.lib.get(id).cloned() else { return };
        // resumed past the count point (session restore, rescan): it was counted getting there
        let start = std::mem::take(&mut self.load_start);
        let at = self.cfg.playback.count_play_after.clamp(0.0, 1.0);
        self.counted = !start.is_zero() && self.duration().is_some_and(|d| start.as_secs_f32() >= at * d.as_secs_f32());
        self.set_ab(None, None);
        if self.setup_track != Some(id) {
            self.setup_track = Some(id);
            if matches!(self.overlay, Some(Overlay::SyncLyrics { .. })) {
                self.end_sync(false); // its line belongs to the previous track's lyrics
            }
            self.art.set_track(Some(&track)); // its cover arrives in `tick`
            self.lyrics = crate::lyrics::load(&track, &self.cfg.lyrics);
            self.lyrics_offset_ms = self.effective_lyrics_offset(&track);
            self.lyrics_scroll = 0;
            self.lyrics_manual = None;
            let code = self.lyrics.as_ref().and_then(|l| lang::detect(&l.plain_text()));
            self.note_language(&track.path, code);
            let l = &self.cfg.lyrics;
            // one lookup at a time: skipping through tracks doesn't start one per track
            let idle = self.lyrics_lookup.is_none();
            if self.lyrics.is_none() && l.enabled && l.online && idle && self.lyrics_looked_up.insert(track.path.clone()) {
                self.look_up_lyrics(&track, false);
            }
            if self.cfg.notifications.enabled && self.play_state() == PlayState::Playing {
                let extras = self.status_extras();
                let n = &self.cfg.notifications;
                notify::notify(&notify::format(&n.title, Some(&track), &extras), &notify::format(&n.body, Some(&track), &extras));
            }
        }
        self.update_title();
    }

    pub(super) fn on_finished(&mut self) {
        if self.sleep == Some(Sleep::EndOfTrack) {
            self.sleep = None;
            self.clear_track_view();
            self.flash("sleep timer: stopped", MsgKind::Info);
            return;
        }
        let stop_after = self.queue.stop_after_current;
        if self.queue.advance().is_some() {
            self.play_queue_current(Duration::ZERO, false);
        } else {
            self.clear_track_view();
            if stop_after {
                self.flash("stopped after current track", MsgKind::Info);
            }
        }
    }

    /// Count a play once enough of the track was heard; forget old failures once a track plays.
    pub(super) fn track_progress(&mut self) {
        if self.play_state() != PlayState::Playing {
            return;
        }
        let pos = self.position();
        if self.failures > 0 && pos >= Duration::from_secs(1) {
            self.failures = 0;
        }
        if self.counted {
            return;
        }
        let Some(dur) = self.duration().filter(|d| !d.is_zero()) else { return };
        if pos.as_secs_f32() >= self.cfg.playback.count_play_after.clamp(0.0, 1.0) * dur.as_secs_f32() {
            if let Some(id) = self.now_playing().map(|t| t.id) {
                self.count_play(id);
            }
            self.counted = true;
        }
    }

    /// Record a play of `id`; the smart playlists (Most Played …) follow if they're on screen.
    pub(super) fn count_play(&mut self, id: TrackId) {
        self.counted = true;
        let Some(path) = self.lib.get(id).map(|t| t.path.clone()) else { return };
        self.state.record_play(&path);
        self.state_dirty = true;
        if self.tab == Tab::Playlists {
            let keep = self.selected_pl_track();
            self.load_playlist_view(keep);
        }
    }

    /// A track that played to its end counts even when no tick saw it past `count_play_after`
    /// (1.0, or the last moments of a short track before the gapless switch).
    pub(super) fn count_ended(&mut self, id: TrackId) {
        if !self.counted && self.setup_track == Some(id) {
            self.count_play(id);
        }
    }

    pub(super) fn check_sleep(&mut self) {
        let Some(Sleep::At(at)) = self.sleep else {
            self.sleep_shown = None;
            return;
        };
        let left = at.saturating_duration_since(Instant::now());
        if left.is_zero() {
            self.sleep = None;
            self.sleep_shown = None;
            if let Some(e) = self.engine.as_mut() {
                e.pause();
            }
            self.flash("sleep timer: paused", MsgKind::Info);
        } else if self.sleep_shown != Some(left.as_secs()) {
            self.sleep_shown = Some(left.as_secs());
            self.dirty = true;
        }
    }

    /// Gapless: keep the engine's preload equal to what the queue will play next.
    pub(super) fn sync_preload(&mut self) {
        let Some(engine) = self.engine.as_mut() else { return };
        let want = if self.cfg.playback.gapless && engine.state() != PlayState::Stopped && self.sleep != Some(Sleep::EndOfTrack)
        {
            self.queue.peek_advance()
        } else {
            None
        };
        if want == engine.preloaded() || (want.is_some() && want == self.preload_failed) {
            return;
        }
        match want.and_then(|id| self.lib.get(id)) {
            Some(track) => self.preload_failed = engine.preload(track).err().and(want),
            None => engine.cancel_preload(),
        }
    }

    pub(super) fn update_title(&mut self) {
        let title = if self.cfg.ui.terminal_title {
            self.now_playing().map(|t| notify::format(&self.cfg.ui.title_format, Some(t), &self.status_extras()))
        } else {
            None
        };
        if title != self.last_title {
            notify::set_terminal_title(title.as_deref().unwrap_or(""));
            self.last_title = title;
        }
    }

    /// Load the queue's current track. A failure is reported and skips ahead (giving up after
    /// MAX_FAILURES in a row).
    pub(super) fn play_queue_current(&mut self, start: Duration, paused: bool) {
        let Some(id) = self.queue.current_track() else { return };
        if self.engine.is_none() {
            self.flash("no audio output", MsgKind::Error);
            return;
        }
        self.load_start = start;
        let result = match (self.engine.as_mut(), self.lib.get(id)) {
            (Some(e), Some(t)) => e.load(t, start, paused).map_err(|err| format!("can't play {}: {err}", t.title)),
            _ => Err("track is not in the library".to_string()),
        };
        if let Err(msg) = result {
            self.flash(msg, MsgKind::Error);
            self.skip_failed(paused);
        }
    }

    pub(super) fn skip_failed(&mut self, paused: bool) {
        self.failures += 1;
        if self.failures >= MAX_FAILURES {
            self.failures = 0;
            self.stop_playback();
            self.flash(format!("stopped: {MAX_FAILURES} tracks in a row failed to play"), MsgKind::Error);
        } else if self.queue.next().is_some() {
            self.play_queue_current(Duration::ZERO, paused);
        } else {
            self.stop_playback();
        }
    }

    pub(super) fn stop_playback(&mut self) {
        if let Some(e) = self.engine.as_mut() {
            e.stop();
        }
        self.clear_track_view();
    }

    /// Forget the per-track display state (nothing is playing any more).
    pub(super) fn clear_track_view(&mut self) {
        self.set_ab(None, None);
        self.setup_track = None;
        self.lyrics = None;
        self.lyrics_scroll = 0;
        self.lyrics_manual = None;
        self.art.set_track(None);
        self.cover_accent = None;
    }

    /// The user leaves the playing track before it counted as played: record a skip.
    pub(super) fn note_skip(&mut self) {
        if self.counted || self.play_state() == PlayState::Stopped {
            return;
        }
        if let Some(path) = self.now_playing().map(|t| t.path.clone()) {
            self.state.record_skip(&path);
            self.state_dirty = true;
        }
        self.counted = true;
    }

    pub(super) fn need_engine(&self) -> Result<(), String> {
        self.engine.as_ref().map(|_| ()).ok_or_else(|| "no audio output".to_string())
    }

    pub(super) fn start_playback(&mut self) -> Result<String, String> {
        self.need_engine()?;
        if self.queue.is_empty() {
            return Err("the queue is empty".into());
        }
        if self.queue.current_track().is_none() {
            self.queue.next();
        }
        self.play_queue_current(Duration::ZERO, false);
        Ok(self.playing_reply())
    }

    pub(super) fn skip_next(&mut self) -> Result<String, String> {
        self.need_engine()?;
        if self.queue.next().is_none() {
            return Err("end of the queue".into());
        }
        self.note_skip();
        self.play_queue_current(Duration::ZERO, false);
        Ok(self.playing_reply())
    }

    pub(super) fn skip_prev(&mut self) -> Result<String, String> {
        self.need_engine()?;
        let loaded = self.play_state() != PlayState::Stopped;
        if loaded && self.position() > Duration::from_secs(self.cfg.playback.prev_restarts_after_secs as u64) {
            return self.restart();
        }
        if self.queue.prev().is_none() {
            return if loaded { self.restart() } else { Err("start of the queue".into()) };
        }
        self.note_skip();
        self.play_queue_current(Duration::ZERO, false);
        Ok(self.playing_reply())
    }

    pub(super) fn restart(&mut self) -> Result<String, String> {
        self.seek(SeekTarget::Absolute(Duration::ZERO)).map(|_| "restarted".to_string())
    }

    /// Replace the queue with `ids` and start it (from a random track when shuffling).
    pub(super) fn replace_queue_and_play(&mut self, ids: Vec<TrackId>) {
        self.queue.set(ids, None);
        self.queue.next();
        self.note_skip();
        self.play_queue_current(Duration::ZERO, false);
    }

    pub(super) fn seek(&mut self, target: SeekTarget) -> Result<String, String> {
        if self.play_state() == PlayState::Stopped {
            return Err("nothing playing".into());
        }
        let (pos, dur) = (self.position(), self.duration().unwrap_or_default());
        let mut to = match target {
            SeekTarget::Absolute(d) => d,
            SeekTarget::Forward(d) => pos.saturating_add(d),
            SeekTarget::Backward(d) => pos.saturating_sub(d),
            SeekTarget::Percent(p) => dur.mul_f64(if p.is_finite() { (p as f64 / 100.0).clamp(0.0, 1.0) } else { 0.0 }),
        };
        if !dur.is_zero() {
            to = to.min(dur);
        }
        if let Some(e) = self.engine.as_mut() {
            e.seek(to).map_err(|e| format!("can't seek: {e}"))?;
        }
        Ok(format!("{} / {}", fmt_duration(to), fmt_duration(dur)))
    }

    pub(super) fn set_volume(&mut self, level: Level) -> String {
        let v = match level {
            Level::Set(x) => x,
            Level::Up(x) => self.volume as f32 + x,
            Level::Down(x) => self.volume as f32 - x,
            Level::Reset => self.cfg.playback.volume as f32,
        };
        self.volume = v.round().clamp(0.0, max_volume(&self.cfg) as f32) as u8;
        self.muted = false;
        self.push_volume();
        format!("volume {}%", self.volume)
    }

    pub(super) fn push_volume(&mut self) {
        if let Some(e) = self.engine.as_mut() {
            e.set_volume(self.volume, self.muted);
        }
    }

    pub(super) fn set_speed(&mut self, level: Level) -> Result<String, String> {
        let s = match level {
            Level::Set(x) => x,
            Level::Up(x) => self.speed + x,
            Level::Down(x) => self.speed - x,
            Level::Reset => 1.0,
        };
        if !s.is_finite() {
            return Err("invalid speed".into());
        }
        self.speed = (s.clamp(0.25, 4.0) * 100.0).round() / 100.0;
        if let Some(e) = self.engine.as_mut() {
            e.set_speed(self.speed);
        }
        Ok(format!("speed {:.2}x", self.speed))
    }

    pub(super) fn next_sleep(&self) -> SleepArg {
        match self.sleep {
            None => SleepArg::Minutes(SLEEP_STEPS[0]),
            Some(Sleep::EndOfTrack) => SleepArg::Off,
            Some(Sleep::At(_)) => {
                SLEEP_STEPS.iter().find(|m| **m > self.sleep_minutes).map_or(SleepArg::EndOfTrack, |m| SleepArg::Minutes(*m))
            }
        }
    }

    pub(super) fn set_sleep(&mut self, arg: SleepArg) -> Result<String, String> {
        self.sleep_minutes = 0;
        match arg {
            SleepArg::Minutes(0) | SleepArg::Off => {
                self.sleep = None;
                Ok("sleep timer off".into())
            }
            SleepArg::Minutes(m) => {
                let at = Instant::now().checked_add(Duration::from_secs(m as u64 * 60)).ok_or("that's too long")?;
                self.sleep = Some(Sleep::At(at));
                self.sleep_minutes = m;
                Ok(format!("sleep in {m} min"))
            }
            SleepArg::EndOfTrack => {
                self.sleep = Some(Sleep::EndOfTrack);
                Ok("sleep at end of track".into())
            }
        }
    }

    pub(super) fn set_loop(&mut self, arg: LoopArg) -> Result<String, String> {
        if arg != LoopArg::Clear && self.play_state() == PlayState::Stopped {
            return Err("nothing playing".into());
        }
        let pos = self.position();
        match arg {
            LoopArg::A => {
                let b = self.ab.1.filter(|b| *b > pos);
                self.set_ab(Some(pos), b);
                Ok(format!("loop A {}", fmt_duration(pos)))
            }
            LoopArg::B => {
                let a = self.ab.0.unwrap_or(Duration::ZERO);
                if pos <= a {
                    return Err(format!("B must be after A ({})", fmt_duration(a)));
                }
                self.set_ab(Some(a), Some(pos));
                Ok(format!("loop {} - {}", fmt_duration(a), fmt_duration(pos)))
            }
            LoopArg::Clear => {
                self.set_ab(None, None);
                Ok("loop off".into())
            }
        }
    }

    pub(super) fn set_ab(&mut self, a: Option<Duration>, b: Option<Duration>) {
        if self.ab == (a, b) {
            return;
        }
        self.ab = (a, b);
        if let Some(e) = self.engine.as_mut() {
            e.set_ab_loop(a, b);
        }
    }

    pub(super) fn eq_value(&self, idx: usize) -> f32 {
        if idx == 0 { self.eq.preamp_db } else { self.eq.bands.get(idx - 1).copied().unwrap_or(0.0) }
    }

    /// Set preamp (0) or band (1..=10) and switch the EQ on. Bands matching a preset take its name.
    pub(super) fn eq_set(&mut self, idx: usize, db: f32) {
        let db = if db.is_finite() { db.clamp(-EQ_MAX_DB, EQ_MAX_DB) } else { 0.0 };
        match idx {
            0 => self.eq.preamp_db = db,
            1..=10 => {
                self.eq.bands[idx - 1] = db;
                self.eq.preset = EQ_PRESETS.iter().find(|(_, b)| *b == self.eq.bands).map_or("custom", |(n, _)| n).to_string();
            }
            _ => return,
        }
        self.eq.enabled = true;
        self.apply_eq();
    }

    pub(super) fn eq_nudge(&mut self, idx: usize, delta: f32) {
        self.eq_set(idx, self.eq_value(idx) + delta);
    }

    pub(super) fn apply_eq(&mut self) {
        if let Some(e) = self.engine.as_mut() {
            e.set_eq(&self.eq);
        }
    }

    /// The preset `dir` steps from the current one (custom -> first / last).
    pub(super) fn eq_cycle(&self, dir: isize) -> String {
        let n = EQ_PRESETS.len() as isize;
        let next = match EQ_PRESETS.iter().position(|(name, _)| *name == self.eq.preset) {
            Some(i) => (i as isize + dir).rem_euclid(n),
            None if dir > 0 => 0,
            None => n - 1,
        };
        EQ_PRESETS[next as usize].0.to_string()
    }

    pub(super) fn eq_command(&mut self, arg: EqArg) -> Result<String, String> {
        match arg {
            EqArg::On | EqArg::Off | EqArg::Toggle => {
                self.eq.enabled = match arg {
                    EqArg::On => true,
                    EqArg::Off => false,
                    _ => !self.eq.enabled,
                };
                self.apply_eq();
                Ok(format!("eq {}", on_off(self.eq.enabled)))
            }
            EqArg::Preset(name) => {
                let Some((canon, bands)) = EQ_PRESETS.iter().find(|(n, _)| n.eq_ignore_ascii_case(name.trim())) else {
                    let names: Vec<&str> = EQ_PRESETS.iter().map(|(n, _)| *n).collect();
                    return Err(format!("unknown preset \"{name}\" ({})", names.join(", ")));
                };
                self.eq.preset = canon.to_string();
                self.eq.bands = *bands;
                self.eq.enabled = true;
                self.apply_eq();
                Ok(format!("eq preset {canon}"))
            }
            EqArg::Band(n, db) => {
                if !(1..=10).contains(&n) {
                    return Err("band must be 1-10".into());
                }
                self.eq_set(n, db);
                Ok(format!("eq {} {:+.1} dB", band_label(n), self.eq.bands[n - 1]))
            }
            EqArg::Preamp(db) => {
                self.eq_set(0, db);
                Ok(format!("eq preamp {:+.1} dB", self.eq.preamp_db))
            }
            EqArg::Reset => {
                self.eq.bands = [0.0; 10];
                self.eq.preamp_db = 0.0;
                self.eq.preset = "flat".into();
                self.apply_eq();
                Ok("eq reset".into())
            }
        }
    }
}
