//! The library: its view (browse mode, groups, sort), scans and rescans, and the session saved between runs.

use super::*;

impl App {
    pub(super) fn drain_scan(&mut self) {
        loop {
            let Some(msg) = self.scan.as_ref().map(|rx| rx.try_recv()) else { return };
            match msg {
                Ok(ScanMsg::Progress { done, total }) => self.scan_progress = (!self.scan_quiet).then_some((done, total)),
                Ok(ScanMsg::Done(lib)) => self.on_scan_done(lib),
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    self.scan = None;
                    self.scan_progress = None;
                    self.last_scan = Instant::now(); // the background check waits before trying again
                    self.flash("library scan failed", MsgKind::Error);
                }
            }
            self.dirty = true;
        }
    }

    /// Rescan the music folders now, or right after the scan that's running. A `quiet` scan shows
    /// no progress and, when no file changed, changes nothing.
    pub(super) fn rescan(&mut self, quiet: bool) {
        if self.scan.is_some() {
            // it may have passed the change already
            self.rescan_pending = true;
            self.scan_quiet &= quiet;
            return;
        }
        self.scan = Some(crate::library::spawn_scan(self.cfg.library.clone(), self.paths.library_cache.clone(), false));
        self.scan_quiet = quiet;
        self.scan_progress = (!quiet).then_some((0, 0));
    }

    /// The background check for added, removed and changed files (library.rescan_every_secs).
    // ponytail: polls with a full walk (only changed files are read); FS events (the notify crate)
    // if huge or network-mounted libraries make that walk costly.
    pub(super) fn auto_rescan(&mut self) {
        let every = Duration::from_secs(self.cfg.library.rescan_every_secs.into());
        if self.scan.is_none() && self.scanned && (self.rescan_pending || (!every.is_zero() && self.last_scan.elapsed() >= every)) {
            self.rescan_pending = false;
            self.rescan(true);
        }
    }

    pub(super) fn selected_lib_track(&self) -> Option<TrackId> {
        let v = &self.library_view;
        v.track_state.selected().and_then(|i| v.tracks.get(i)).copied()
    }

    pub(super) fn set_browse_mode(&mut self, mode: BrowseMode) {
        let keep = self.selected_lib_track();
        self.library_view.mode = mode;
        self.rebuild_library_view(keep);
    }

    pub(super) fn set_sort(&mut self, key: SortKey, desc: bool) {
        let keep = self.selected_lib_track();
        self.library_view.sort = key;
        self.library_view.sort_desc = desc;
        self.load_group_tracks(keep);
    }

    /// Tracks were added to the library: regroup, keeping the selection.
    pub(super) fn library_changed(&mut self) {
        let keep = self.selected_lib_track();
        self.rebuild_library_view(keep);
    }

    /// Recompute the groups of the current mode and select the group holding `keep` (else the one
    /// with the previous group's name, else the first).
    pub(super) fn rebuild_library_view(&mut self, keep: Option<TrackId>) {
        let v = &mut self.library_view;
        let prev = v.group_state.selected().and_then(|i| v.groups.get(i)).map(|g| g.name.clone());
        v.mode_state.select(BrowseMode::ALL.iter().position(|m| *m == v.mode));
        v.groups = self.lib.groups(v.mode);
        // the last group holding it: in the folder tree, the deepest folder (its parents hold it too)
        let g = keep
            .and_then(|id| v.groups.iter().rposition(|g| g.tracks.contains(&id)))
            .or_else(|| prev.and_then(|name| v.groups.iter().position(|g| g.name == name)))
            .unwrap_or(0);
        v.group_state = ListState::default().with_selected((!v.groups.is_empty()).then_some(g));
        self.load_group_tracks(keep);
    }

    /// Load and sort the selected group's tracks, selecting `keep` (else the first).
    pub(super) fn load_group_tracks(&mut self, keep: Option<TrackId>) {
        let v = &self.library_view;
        let mut tracks = v.group_state.selected().and_then(|g| v.groups.get(g)).map(|g| g.tracks.clone()).unwrap_or_default();
        let (lib, state) = (&self.lib, &self.state);
        lib.sort(&mut tracks, v.sort, v.sort_desc, &|id| lib.get(id).map_or(0, |t| state.plays(&t.path)));
        let i = keep.and_then(|id| tracks.iter().position(|t| *t == id)).unwrap_or(0);
        let v = &mut self.library_view;
        v.track_state = TableState::default().with_selected((!tracks.is_empty()).then_some(i));
        v.tracks = tracks;
    }

    pub(super) fn on_scan_done(&mut self, scanned: Library) {
        self.scan = None;
        self.scan_progress = None;
        self.last_scan = Instant::now();
        let quiet = std::mem::take(&mut self.scan_quiet);
        // against the last scan, not `lib`: that also holds queued files from outside the folders
        let fingerprint = files_fingerprint(&scanned);
        if quiet && fingerprint == self.scan_fingerprint {
            return;
        }
        self.scan_fingerprint = fingerprint;
        let old = std::mem::replace(&mut self.lib, Library::empty());
        self.lib = self.adopt_library(scanned, &old);
        let lib = &self.lib;
        let map = |id: TrackId| old.get(id).and_then(|t| lib.find(&t.path));
        let keep_lib = self.selected_lib_track().and_then(map);
        let keep_pl = self.selected_pl_track().and_then(map);
        self.queue.remap(&map);
        self.setup_track = self.setup_track.and_then(map);
        if let Some(
            Overlay::PickPlaylist { tracks, .. }
            | Overlay::Prompt { purpose: PromptPurpose::NewPlaylist(tracks), .. }
            | Overlay::Tags(TagForm { tracks, .. }),
        ) = &mut self.overlay
        {
            *tracks = tracks.iter().filter_map(|t| map(*t)).collect();
        }
        self.preload_failed = None;
        self.last_click = None;
        // don't hide a startup warning (config, keys, audio) behind the track count
        if !quiet && !self.message.as_ref().is_some_and(|m| matches!(m.kind, MsgKind::Warn | MsgKind::Error)) {
            self.flash(crate::library::plural(self.lib.len(), "track"), MsgKind::Ok);
        }
        self.fix_engine_ids(&old);
        if !self.scanned {
            self.scanned = true;
            if !self.cli_paths.is_empty() {
                self.play_cli_paths();
            } else if self.resume && self.queue.is_empty() && self.play_state() == PlayState::Stopped {
                self.restore_queue();
            }
            // forget play counts of files that are gone, so state.json doesn't grow forever
            // (prune keeps files that still exist outside the library, and whole missing folders)
            let lib = &self.lib;
            if self.state.prune(|p| lib.find(p).is_some() || p.exists()) > 0 {
                self.state_dirty = true;
            }
        }
        self.rebuild_library_view(keep_lib);
        self.load_playlist_view(keep_pl);
        if matches!(self.overlay, Some(Overlay::Search { .. })) {
            self.refresh_overlay();
        }
        self.start_analysis();
        self.start_languages();
    }

    /// Build the new library so playback continues: tracks the queue or engine still use that the
    /// scan didn't find (added from outside the music folders) are kept, and the playing / preloaded
    /// tracks keep their ids (the engine refers to them by id).
    pub(super) fn adopt_library(&self, scanned: Library, old: &Library) -> Library {
        let engine_ids: Vec<TrackId> =
            self.engine.as_ref().map(|e| [e.current(), e.preloaded()].into_iter().flatten().collect()).unwrap_or_default();
        let mut extra: Vec<Track> = Vec::new();
        for t in self.queue.tracks.iter().chain(&engine_ids).filter_map(|id| old.get(*id)) {
            if scanned.find(&t.path).is_none() && !extra.iter().any(|e| e.path == t.path) && t.path.exists() {
                extra.push(t.clone());
            }
        }
        let same_id = |id: &TrackId| old.get(*id).map(|t| &t.path) == scanned.get(*id).map(|t| &t.path);
        if extra.is_empty() && engine_ids.iter().all(same_id) {
            return scanned;
        }
        let roots = scanned.roots;
        let mut tracks = scanned.tracks;
        tracks.extend(extra);
        for id in engine_ids {
            let Some(path) = old.get(id).map(|t| &t.path) else { continue };
            if let Some(j) = tracks.iter().position(|t| &t.path == path).filter(|_| id < tracks.len()) {
                tracks.swap(j, id);
            }
        }
        Library::from_tracks(roots, tracks)
    }

    /// After a rescan: if the engine's ids no longer point at the same files, fix that.
    pub(super) fn fix_engine_ids(&mut self, old: &Library) {
        let same = |id: TrackId, lib: &Library| old.get(id).map(|t| &t.path) == lib.get(id).map(|t| &t.path);
        let Some(engine) = self.engine.as_mut() else { return };
        if engine.preloaded().is_some_and(|p| !same(p, &self.lib)) {
            engine.cancel_preload();
        }
        let Some(cur) = engine.current().filter(|c| !same(*c, &self.lib)) else { return };
        let (pos, paused) = (engine.position(), engine.state() == PlayState::Paused);
        match old.get(cur).and_then(|t| self.lib.find(&t.path)).and_then(|id| self.lib.get(id)) {
            // ponytail: reloads (brief gap) in the rare case the id couldn't be kept; an
            // Engine::remap would avoid it.
            Some(track) => {
                self.load_start = pos;
                if let Err(e) = engine.load(track, pos, paused) {
                    self.flash(format!("can't continue {}: {e}", track.title), MsgKind::Error);
                }
            }
            None => {
                self.stop_playback();
                self.flash("the playing file is gone", MsgKind::Warn);
            }
        }
    }

    pub(super) fn play_cli_paths(&mut self) {
        let paths: Vec<PathBuf> = std::mem::take(&mut self.cli_paths).into_iter().map(absolute).collect();
        let ids = self.lib.add_paths(&paths, &self.cfg.library);
        if ids.is_empty() {
            self.flash("nothing playable in the given paths", MsgKind::Warn);
            return;
        }
        self.replace_queue_and_play(ids);
    }

    /// Read files that exist but aren't in the library (played or added from outside the music
    /// folders) so a saved queue or playlist can use them. Only once the first scan is in: it
    /// finds everything else. True when tracks were added.
    /// ponytail: reads on the UI thread, fine for a few files; a playlist of thousands of tracks
    /// outside the music folders would stall its first view (read them in the scan thread then).
    pub(super) fn add_outside(&mut self, paths: &[PathBuf]) -> bool {
        if !self.scanned {
            return false;
        }
        let outside: Vec<PathBuf> = paths.iter().filter(|p| self.lib.find(p).is_none() && p.is_file()).cloned().collect();
        !outside.is_empty() && !self.lib.add_paths(&outside, &self.cfg.library).is_empty()
    }

    /// Saved queue paths -> ids (missing files dropped); the current track resumes where it was.
    pub(super) fn restore_queue(&mut self) {
        let saved = self.state.session.queue.clone();
        if self.add_outside(&saved) {
            self.library_changed();
        }
        let s = &self.state.session;
        let mut ids = Vec::with_capacity(s.queue.len());
        // saved queue index -> index in `ids` (None: the file is gone)
        let mut new_index = Vec::with_capacity(s.queue.len());
        let mut current = None;
        for (i, path) in s.queue.iter().enumerate() {
            if s.current == Some(i) {
                // the saved current track, or the next one that still exists
                current = Some(ids.len());
            }
            let found = self.lib.find(path);
            new_index.push(found.map(|_| ids.len()));
            ids.extend(found);
        }
        let order: Vec<usize> = s.order.iter().filter_map(|&i| new_index.get(i).copied().flatten()).collect();
        let exact = s.current.and_then(|i| s.queue.get(i)).is_some_and(|p| self.lib.find(p).is_some());
        let start = if exact && self.cfg.playback.resume_position {
            Duration::try_from_secs_f64(s.position_secs).unwrap_or_default()
        } else {
            Duration::ZERO
        };
        if ids.is_empty() {
            return;
        }
        let current = current.filter(|c| *c < ids.len());
        self.queue.set(ids, current);
        self.queue.restore_order(order);
        self.queue.source = self.state.session.queue_source.clone();
        if self.queue.current_track().is_some() {
            self.play_queue_current(start, !self.cfg.playback.autoplay);
        }
    }

    /// Copy the live session into `state.session`.
    pub(super) fn snapshot_session(&mut self) {
        let playing_current = self.queue.current_track().is_some_and(|id| self.is_current(id));
        let position = if playing_current { self.position().as_secs_f64() } else { 0.0 };
        let queue: Vec<PathBuf> = self.paths_of(&self.queue.tracks);
        let order = if self.queue.shuffle { self.queue.play_order() } else { Vec::new() };
        let s = &mut self.state.session;
        // before the first scan the queue isn't restored yet: keep the saved one
        if self.scanned {
            s.queue = queue;
            s.current = self.queue.current;
            s.position_secs = position;
            s.order = order;
            s.queue_source = self.queue.source.clone();
        }
        s.shuffle = Some(self.queue.shuffle);
        s.repeat = Some(self.queue.repeat);
        s.volume = Some(self.volume);
        s.muted = self.muted;
        s.speed = self.speed;
        // the EQ and view settings only where they differ from the config, so config edits apply
        s.eq = (self.eq != self.cfg.eq).then(|| self.eq.clone());
        let ui = &self.cfg.ui;
        let differs = |now: bool, cfg: bool| (now != cfg).then_some(now);
        s.tab = (self.tab != ui.default_tab).then_some(self.tab);
        s.browse_mode = (self.library_view.mode != ui.browse_mode).then_some(self.library_view.mode);
        s.theme = self.theme_override.clone();
        s.theme_base = self.theme_override.as_ref().map(|_| ui.theme.clone());
        s.vis_mode = (self.vis_mode != self.cfg.visualizer.mode).then_some(self.vis_mode);
        s.command_history = self.command_history.clone();
        s.compact = differs(self.compact, ui.compact);
        s.show_art = differs(self.show_art, ui.show_art);
        s.show_lyrics = differs(self.show_lyrics, ui.show_lyrics);
        s.mini_visualizer = differs(self.mini_vis, ui.mini_visualizer);
        s.time_remaining = differs(self.time_remaining, ui.time_display == TimeDisplay::Remaining);
    }

    pub(super) fn save_state(&mut self) {
        self.snapshot_session();
        if let Err(e) = self.state.save(&self.paths.state_file) {
            self.flash(format!("can't save state: {e}"), MsgKind::Warn);
        }
        self.state_dirty = false;
        self.last_save = Instant::now();
    }
}
