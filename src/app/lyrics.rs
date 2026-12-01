//! Lyrics: looking them up online, their timing offsets, scrolling, and tap-to-sync.

use super::*;

impl App {
    /// Tap-to-sync (see `sync_key`): pause a few seconds before the first sung line (as shown now,
    /// or at the start when the song opens with it), count down, then play on.
    pub(super) fn open_lyrics_sync(&mut self) {
        let Some(first) = self.lyrics.as_ref().filter(|l| l.synced).and_then(|l| l.next_sung(0)) else {
            let why = if self.lyrics.is_some() { "these lyrics have no timing to fix" } else { "no lyrics to sync" };
            self.flash(why, MsgKind::Warn);
            return;
        };
        self.overlay = Some(Overlay::SyncLyrics { line: first, taps: Vec::new(), speed: self.speed, countdown: None });
        self.sync_cue(first);
    }

    /// Back to `SYNC_PREROLL` before `line` starts (as shown now), paused for the countdown.
    pub(super) fn sync_cue(&mut self, line: usize) {
        let Some(start) = self.shown_start(line) else { return };
        let _ = self.exec(Command::Pause);
        let _ = self.exec(Command::Seek(SeekTarget::Absolute(Duration::from_millis((start - SYNC_PREROLL).max(0) as u64))));
        if let Some(Overlay::SyncLyrics { line: target, countdown, .. }) = &mut self.overlay {
            *target = line;
            *countdown = Some(Instant::now());
        }
    }

    /// When line `i` starts in playback time, with the lyrics' current offsets.
    pub(super) fn shown_start(&self, i: usize) -> Option<i64> {
        let ly = self.lyrics.as_ref()?;
        Some(ly.lines.get(i)?.time?.as_millis() as i64 + i64::from(ly.offset_ms) + i64::from(self.lyrics_offset_ms))
    }

    /// Sync keys: space when the shown line starts, → skips to the next line and r goes back before
    /// this one (both with a countdown), s plays at half speed, Enter finishes with the taps so far,
    /// Esc changes nothing. Other keys work as usual.
    pub(super) fn sync_key(&mut self, key: &KeyEvent, action: Option<Action>) -> bool {
        let Some(Overlay::SyncLyrics { line, countdown, .. }) = &self.overlay else { return false };
        let (line, counting) = (*line, countdown.is_some());
        match (key.code, action) {
            (KeyCode::Char(' '), _) if !counting => self.sync_tap(line),
            (KeyCode::Char(' '), _) => {}
            (_, Some(Action::Right)) => match self.lyrics.as_ref().and_then(|l| l.next_sung(line + 1)) {
                Some(next) => self.sync_cue(next),
                None => self.end_sync(true),
            },
            (KeyCode::Char('r'), _) => self.sync_cue(line),
            (KeyCode::Char('s'), _) => {
                let half = (self.speed - 0.5).abs() > f32::EPSILON;
                let back = match &self.overlay {
                    Some(Overlay::SyncLyrics { speed, .. }) if !half => *speed,
                    _ => 0.5,
                };
                let _ = self.exec(Command::Speed(Level::Set(back)));
            }
            (KeyCode::Enter, _) => self.end_sync(true),
            (KeyCode::Esc, _) => self.end_sync(false),
            _ => return false,
        }
        true
    }

    /// Space: the shown line starts now. After `SYNC_TAPS` taps (or no line left) the lyrics take
    /// their average.
    pub(super) fn sync_tap(&mut self, line: usize) {
        let pos = self.position().as_millis() as i64;
        let Some(ly) = &self.lyrics else { return };
        let Some(t) = ly.lines.get(line).and_then(|l| l.time) else { return };
        // the per-track offset that makes this line start now, on top of the file's and the config's
        let own = pos - t.as_millis() as i64 - i64::from(ly.offset_ms) - i64::from(self.cfg.lyrics.offset_ms);
        let next = ly.next_sung(line + 1);
        let Some(Overlay::SyncLyrics { line, taps, .. }) = &mut self.overlay else { return };
        taps.push(own);
        let done = taps.len() >= SYNC_TAPS || next.is_none();
        if let Some(next) = next {
            *line = next;
        }
        if done {
            self.end_sync(true);
        }
    }

    /// Close tap-to-sync: with `keep` the lyrics take the taps' average (none: nothing changes),
    /// and the speed and playing state from before come back either way.
    pub(super) fn end_sync(&mut self, keep: bool) {
        let Some(Overlay::SyncLyrics { taps, speed, countdown, .. }) = self.overlay.take() else { return };
        if (self.speed - speed).abs() > f32::EPSILON {
            let _ = self.exec(Command::Speed(Level::Set(speed)));
        }
        if countdown.is_some() {
            let _ = self.exec(Command::Play(None));
        }
        if !keep || taps.is_empty() {
            self.flash("lyrics timing unchanged", MsgKind::Info);
            return;
        }
        let average = taps.iter().sum::<i64>() as f64 / taps.len() as f64;
        let _ = self.set_lyrics_offset(Level::Set(average.round() as f32));
        self.flash(format!("lyrics synced: {:+} ms from {}", average.round(), crate::library::plural(taps.len(), "tap")), MsgKind::Ok);
    }

    /// The countdown is over: play.
    pub(super) fn sync_countdown(&mut self) {
        if let Some(Overlay::SyncLyrics { countdown, .. }) = &mut self.overlay
            && countdown.is_some_and(|at| at.elapsed() >= SYNC_COUNTDOWN)
        {
            *countdown = None;
            let _ = self.exec(Command::Play(None));
        }
    }

    /// Look up `track`'s lyrics on lrclib.net in the background (see `drain_done`).
    pub(super) fn look_up_lyrics(&mut self, track: &Track, asked: bool) {
        self.lyrics_lookup = Some(track.path.clone());
        let (tx, track) = (self.done_tx.clone(), track.clone());
        std::thread::spawn(move || {
            let result = crate::lyrics::fetch(&track);
            let _ = tx.send(Done::Lyrics { path: track.path, result, asked });
        });
    }

    pub(super) fn effective_lyrics_offset(&self, track: &Track) -> i32 {
        let own = self.state.session.lyrics_offsets.get(&*track.path.to_string_lossy()).copied().unwrap_or(0);
        self.cfg.lyrics.offset_ms.saturating_add(own)
    }

    pub(super) fn scroll_lyrics(&mut self, delta: isize) {
        let Some(lyrics) = &self.lyrics else { return };
        let height = self.hit.lyrics.map_or(10, |r| r.height.max(1) as usize);
        let base = if self.lyrics_following() {
            lyrics.current(self.position(), self.lyrics_offset_ms).unwrap_or(0).saturating_sub(height / 2)
        } else {
            self.lyrics_scroll as usize
        };
        let max = lyrics.lines.len().saturating_sub(1).min(u16::MAX as usize) as isize;
        let synced = lyrics.synced;
        self.lyrics_scroll = (base as isize).saturating_add(delta).clamp(0, max) as u16;
        if synced {
            self.lyrics_manual = Some(Instant::now());
        }
    }

    pub(super) fn set_lyrics_offset(&mut self, level: Level) -> Result<String, String> {
        let Some(track) = self.now_playing().cloned() else { return Err("nothing playing".into()) };
        let key = track.path.to_string_lossy().to_string();
        let offsets = &mut self.state.session.lyrics_offsets;
        let cur = offsets.get(&key).copied().unwrap_or(0) as f32;
        let new = match level {
            Level::Set(v) => v,
            Level::Up(v) => cur + v,
            Level::Down(v) => cur - v,
            Level::Reset => 0.0,
        };
        let new = if new.is_finite() { new.round().clamp(-600_000.0, 600_000.0) as i32 } else { 0 };
        if new == 0 {
            offsets.remove(&key);
        } else {
            offsets.insert(key, new);
        }
        self.lyrics_offset_ms = self.effective_lyrics_offset(&track);
        self.state_dirty = true;
        Ok(format!("lyrics offset {new:+} ms"))
    }
}
