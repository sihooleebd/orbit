//! Actions: what each key action does.

use super::*;

impl App {
    pub fn handle_action(&mut self, a: Action) {
        self.dirty = true;
        let p = &self.cfg.playback;
        let seek = Duration::from_secs(p.seek_step_secs as u64);
        let seek_large = Duration::from_secs(p.seek_step_large_secs as u64);
        let (volume_step, speed_step) = (p.volume_step as f32, p.speed_step);
        match a {
            Action::Quit => self.should_quit = true,
            Action::Help => self.overlay = Some(Overlay::Help { scroll: 0 }),
            Action::CommandPalette => self.open_command(""),
            Action::Search => self.open_search(""),
            Action::ReloadConfig => match self.reload_config() {
                Ok((msg, warned)) => self.flash(msg, if warned { MsgKind::Warn } else { MsgKind::Ok }),
                Err(e) => self.flash(e, MsgKind::Error),
            },
            Action::Redraw => self.force_clear = true,
            Action::Up | Action::Down | Action::PageUp | Action::PageDown | Action::Top | Action::Bottom => self.navigate(a),
            Action::Left | Action::Right | Action::FocusNext | Action::FocusPrev | Action::Back => self.focus_move(a),
            Action::Select => self.select(),
            Action::NextTab => self.step_tab(1),
            Action::PrevTab => self.step_tab(-1),
            Action::TabLibrary => self.set_tab(Tab::Library),
            Action::TabQueue => self.set_tab(Tab::Queue),
            Action::TabPlaylists => self.set_tab(Tab::Playlists),
            Action::TabNowPlaying => self.toggle_now_playing(),
            Action::TabEqualizer => self.open_eq(),
            Action::TabSettings => self.set_tab(Tab::Settings),
            Action::JumpToCurrent => self.jump_to_current(),
            Action::TogglePause => self.run_quiet(Command::Toggle),
            Action::Stop => self.run_quiet(Command::Stop),
            Action::Next => self.run_quiet(Command::Next),
            Action::Prev => self.run_quiet(Command::Prev),
            Action::SeekForward => self.run_quiet(Command::Seek(SeekTarget::Forward(seek))),
            Action::SeekBackward => self.run_quiet(Command::Seek(SeekTarget::Backward(seek))),
            Action::SeekForwardLarge => self.run_quiet(Command::Seek(SeekTarget::Forward(seek_large))),
            Action::SeekBackwardLarge => self.run_quiet(Command::Seek(SeekTarget::Backward(seek_large))),
            Action::VolumeUp => self.run(Command::Volume(Level::Up(volume_step))),
            Action::VolumeDown => self.run(Command::Volume(Level::Down(volume_step))),
            Action::Mute => self.run(Command::Mute(None)),
            Action::SpeedUp => self.run(Command::Speed(Level::Up(speed_step))),
            Action::SpeedDown => self.run(Command::Speed(Level::Down(speed_step))),
            Action::SpeedReset => self.run(Command::Speed(Level::Reset)),
            Action::ToggleShuffle => self.run(Command::Shuffle(None)),
            Action::CycleRepeat => self.run(Command::Repeat(None)),
            Action::ToggleStopAfter => self.run(Command::StopAfter(None)),
            Action::AbLoop => {
                let arg = match self.ab {
                    (None, _) => LoopArg::A,
                    // back before A there's no B to set: clear rather than fail on every press
                    (Some(a), None) if self.position() <= a => LoopArg::Clear,
                    (Some(_), None) => LoopArg::B,
                    _ => LoopArg::Clear,
                };
                self.run(Command::Loop(arg));
            }
            Action::SleepTimer => {
                let arg = self.next_sleep();
                self.run(Command::Sleep(arg));
            }
            Action::Enqueue => {
                let ids = self.selection();
                self.enqueue(ids, false);
            }
            Action::PlayNext => self.play_next(),
            Action::EnqueueAll => {
                let ids = self.current_list();
                self.enqueue(ids, false);
            }
            Action::Remove => match self.tab {
                Tab::Queue => self.remove_from_queue(),
                Tab::Playlists => self.remove_from_playlist(),
                Tab::Settings if self.settings_view.pane == SetPane::Items => self.settings_reset(),
                _ => {}
            },
            Action::MoveUp => self.move_selected(-1),
            Action::MoveDown => self.move_selected(1),
            Action::ClearQueue => {
                if self.queue.is_empty() {
                    self.flash("the queue is already empty", MsgKind::Info);
                } else {
                    let message = format!("Clear the queue ({})?", crate::library::plural(self.queue.len(), "track"));
                    self.overlay = Some(Overlay::Confirm { message, action: ConfirmAction::ClearQueue });
                }
            }
            Action::Radio => {
                let mut seeds = self.selection();
                if seeds.is_empty() {
                    seeds.extend(self.engine.as_ref().and_then(Engine::current));
                }
                match self.start_radio(seeds) {
                    Ok(reply) => self.flash(reply, MsgKind::Info),
                    Err(e) => self.flash(e, MsgKind::Warn),
                }
            }
            Action::ShuffleQueue => {
                if self.queue.len() < 2 {
                    self.flash("nothing to shuffle", MsgKind::Info);
                } else {
                    self.queue.shuffle_now();
                    self.queue_state.select(self.queue.current.or(Some(0)));
                    self.flash("queue shuffled", MsgKind::Info);
                }
            }
            Action::ToggleFavorite if self.tab == Tab::Playlists && self.playlist_view.pane == PlPane::Lists => {
                self.flash("open the playlist to favorite its tracks", MsgKind::Warn);
            }
            Action::ToggleFavorite => {
                let ids = self.selection();
                self.toggle_favorites(&ids);
            }
            Action::AddToPlaylist => {
                let tracks = self.selection();
                self.open_picker(tracks);
            }
            Action::EditTags => {
                let tracks = self.selection();
                self.open_tag_form(tracks);
            }
            Action::SyncLyrics => self.open_lyrics_sync(),
            Action::QueuePeek => self.toggle_queue_peek(),
            Action::FetchLyrics => match self.now_playing().cloned() {
                Some(track) => {
                    self.look_up_lyrics(&track, true);
                    self.flash("looking up lyrics on lrclib.net…", MsgKind::Info);
                }
                None => self.flash("nothing playing", MsgKind::Warn),
            },
            Action::NewPlaylist => self.open_prompt("New playlist", "", PromptPurpose::NewPlaylist(Vec::new())),
            Action::RenamePlaylist => match self.selected_entry() {
                Some(PlaylistEntry::User(i)) => {
                    let name = self.pl_name(i);
                    let path = self.playlists.lists[i].path.clone();
                    self.open_prompt("Rename playlist", &name, PromptPurpose::RenamePlaylist(path));
                }
                _ => self.flash("select one of your playlists first", MsgKind::Warn),
            },
            Action::SaveQueue => {
                if self.queue.is_empty() {
                    self.flash("the queue is empty", MsgKind::Warn);
                } else {
                    self.open_prompt("Save queue as", "", PromptPurpose::SaveQueue);
                }
            }
            Action::CycleSort => {
                let cmd = Command::Sort(self.library_view.sort.next(), Some(self.library_view.sort_desc));
                self.run(cmd);
            }
            Action::ReverseSort => {
                let cmd = Command::Sort(self.library_view.sort, Some(!self.library_view.sort_desc));
                self.run(cmd);
            }
            Action::CycleBrowseMode => self.set_browse_mode(self.library_view.mode.next()),
            Action::Rescan => self.run(Command::Rescan),
            Action::Download => self.open_command("download "),
            Action::CycleVisualizer => self.run(Command::Vis(None)),
            Action::ToggleLyrics => {
                self.show_lyrics = !self.show_lyrics;
                self.flash(format!("lyrics {}", on_off(self.show_lyrics)), MsgKind::Info);
            }
            Action::ToggleArt => {
                self.show_art = !self.show_art;
                self.flash(format!("album art {}", on_off(self.show_art)), MsgKind::Info);
            }
            Action::LyricsOffsetUp => self.run(Command::LyricsOffset(Level::Up(LYRICS_OFFSET_STEP))),
            Action::LyricsOffsetDown => self.run(Command::LyricsOffset(Level::Down(LYRICS_OFFSET_STEP))),
            Action::CycleTheme => self.run(Command::Theme(None)),
            Action::ToggleTimeDisplay => self.time_remaining = !self.time_remaining,
            Action::ToggleCompact => self.compact = !self.compact,
            Action::ToggleMiniVisualizer => {
                self.mini_vis = !self.mini_vis;
                self.flash(format!("mini visualizer {}", on_off(self.mini_vis)), MsgKind::Info);
            }
            Action::EqToggle => self.run(Command::Eq(EqArg::Toggle)),
            Action::EqNextPreset => {
                let name = self.eq_cycle(1);
                self.run(Command::Eq(EqArg::Preset(name)));
            }
            Action::EqPrevPreset => {
                let name = self.eq_cycle(-1);
                self.run(Command::Eq(EqArg::Preset(name)));
            }
            Action::EqReset => self.run(Command::Eq(EqArg::Reset)),
        }
        self.fix_selections();
    }

    /// Run a command line and flash its reply.
    pub(super) fn run_line(&mut self, line: &str) {
        match command::parse(line) {
            Ok(cmd) => self.run(cmd),
            Err(e) => self.flash(e, MsgKind::Error),
        }
    }

    pub(super) fn run(&mut self, cmd: Command) {
        match self.exec(cmd) {
            Ok(reply) if !reply.is_empty() => self.flash(reply, MsgKind::Info),
            Ok(_) => {}
            Err(e) => self.flash(e, MsgKind::Error),
        }
    }

    /// For actions whose effect is visible anyway (play/pause, skip, seek): only report problems.
    pub(super) fn run_quiet(&mut self, cmd: Command) {
        if let Err(e) = self.exec(cmd) {
            self.flash(e, MsgKind::Warn);
        }
    }

    /// Play `ids[start]` (or the whole list) as `playback.on_select` says.
    /// Enter on a group, playlist or one of their tracks. With `on_select = "list"` the list becomes
    /// the queue, and `source` (the group or playlist) is what it plays from.
    pub(super) fn activate(&mut self, ids: Vec<TrackId>, start: Option<usize>, source: Option<QueueSource>) {
        if ids.is_empty() {
            self.flash("nothing to play", MsgKind::Warn);
            return;
        }
        let start = start.filter(|i| *i < ids.len());
        let picked = match start {
            Some(i) => vec![ids[i]],
            None => ids.clone(),
        };
        match self.cfg.playback.on_select {
            PlayContext::List => {
                self.queue.set(ids, start);
                self.queue.source = source;
                if start.is_none() {
                    self.queue.next();
                }
                self.note_skip();
                self.play_queue_current(Duration::ZERO, false);
            }
            PlayContext::Single => self.play_now(&picked),
            PlayContext::Enqueue => self.enqueue(picked, true),
        }
    }

    /// Play `ids` right now, keeping the queue: they go in after the current track, first one plays.
    pub(super) fn play_now(&mut self, ids: &[TrackId]) {
        let Some(&first) = ids.first() else { return };
        self.queue.insert_next(ids);
        if self.queue.next() != Some(first)
            && let Some(i) = self.queue.tracks.iter().position(|t| *t == first)
        {
            self.queue.jump(i);
        }
        self.note_skip();
        self.play_queue_current(Duration::ZERO, false);
    }

    /// Append to the queue; with `autoplay`, start the first of them if nothing is playing.
    pub(super) fn enqueue(&mut self, ids: Vec<TrackId>, autoplay: bool) {
        if ids.is_empty() {
            self.flash("nothing selected", MsgKind::Warn);
            return;
        }
        let at = self.queue.len();
        self.queue.push(&ids);
        let what = self.describe(&ids);
        self.flash(format!("queued {what}"), MsgKind::Info);
        if autoplay && self.play_state() == PlayState::Stopped {
            self.queue.jump(at);
            self.play_queue_current(Duration::ZERO, false);
        }
    }

    /// Insert the selection after the current track; on the Queue tab, move the selected row there.
    pub(super) fn play_next(&mut self) {
        if self.tab == Tab::Queue {
            let Some(i) = self.queue_state.selected().filter(|i| *i < self.queue.len()) else { return };
            if self.queue.current == Some(i) {
                return;
            }
            let id = self.queue.tracks[i];
            self.queue.remove(i);
            self.queue.insert_next(&[id]);
            self.queue_state.select(Some(self.queue.current.map_or(0, |c| c + 1)));
            let what = self.describe(&[id]);
            self.flash(format!("next: {what}"), MsgKind::Info);
            return;
        }
        let ids = self.selection();
        if ids.is_empty() {
            self.flash("nothing selected", MsgKind::Warn);
            return;
        }
        self.queue.insert_next(&ids);
        let what = self.describe(&ids);
        self.flash(format!("next: {what}"), MsgKind::Info);
    }

    pub(super) fn remove_from_queue(&mut self) {
        let Some(i) = self.queue_state.selected().filter(|i| *i < self.queue.len()) else { return };
        let id = self.queue.tracks[i];
        let state = self.play_state();
        let playing_it = self.queue.current == Some(i) && state != PlayState::Stopped && self.is_current(id);
        let what = self.describe(&[id]);
        self.queue.remove(i);
        if playing_it {
            if self.queue.current_track().is_some() {
                self.play_queue_current(Duration::ZERO, state == PlayState::Paused);
            } else {
                self.stop_playback();
            }
        }
        self.flash(format!("removed {what}"), MsgKind::Info);
    }

    pub(super) fn remove_from_playlist(&mut self) {
        let Some(entry) = self.selected_entry() else { return };
        let idx = match entry {
            PlaylistEntry::User(idx) => idx,
            PlaylistEntry::Smart(_) => return self.flash("smart playlists are read-only", MsgKind::Warn),
        };
        if self.playlist_view.pane == PlPane::Lists {
            let message = format!("Delete playlist \"{}\"?", self.pl_name(idx));
            let path = self.playlists.lists[idx].path.clone();
            self.overlay = Some(Overlay::Confirm { message, action: ConfirmAction::DeletePlaylist(path) });
            return;
        }
        let pv = &self.playlist_view;
        let Some(sel) = pv.track_state.selected().filter(|s| *s < pv.tracks.len()) else { return };
        let what = self.describe(&[pv.tracks[sel]]);
        let row = pv.rows[sel];
        match self.playlists.remove_track(idx, row) {
            Ok(()) => {
                self.after_playlists_changed(None);
                self.flash(format!("removed {what}"), MsgKind::Info);
            }
            Err(e) => self.flash(e, MsgKind::Error),
        }
    }

    pub(super) fn move_selected(&mut self, dir: isize) {
        match self.tab {
            Tab::Queue => {
                let Some(i) = self.queue_state.selected() else { return };
                let Some(j) = i.checked_add_signed(dir).filter(|j| *j < self.queue.len()) else { return };
                self.queue.move_item(i, j);
                self.queue_state.select(Some(j));
            }
            Tab::Playlists if self.playlist_view.pane == PlPane::Tracks => {
                let Some(PlaylistEntry::User(idx)) = self.selected_entry() else {
                    return self.flash("smart playlists are read-only", MsgKind::Warn);
                };
                let pv = &self.playlist_view;
                let Some(i) = pv.track_state.selected() else { return };
                let Some(j) = i.checked_add_signed(dir).filter(|j| *j < pv.tracks.len()) else { return };
                let (from, to) = (pv.rows[i], pv.rows[j]);
                match self.playlists.move_track(idx, from, to) {
                    Ok(()) => {
                        self.after_playlists_changed(None);
                        self.playlist_view.track_state.select(Some(j));
                    }
                    Err(e) => self.flash(e, MsgKind::Error),
                }
            }
            _ => {}
        }
    }

    /// Favorite the tracks (or unfavorite them when all already are).
    pub(super) fn toggle_favorites(&mut self, ids: &[TrackId]) {
        let paths = self.paths_of(ids);
        if paths.is_empty() {
            self.flash("nothing selected", MsgKind::Warn);
            return;
        }
        let on = !paths.iter().all(|p| self.state.is_favorite(p));
        for p in &paths {
            self.state.set_favorite(p, on);
        }
        let what = self.describe(ids);
        self.favorites_changed();
        let msg = if on { format!("{} {what}", self.icons.favorite) } else { format!("unfavorited {what}") };
        self.flash(msg, MsgKind::Ok);
    }

    pub(super) fn favorites_changed(&mut self) {
        let keep = self.selected_pl_track();
        self.load_playlist_view(keep);
        self.save_state();
    }
}
