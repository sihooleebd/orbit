//! What the overlays do: search, the command line and its completions, prompts and confirmations, the playlist picker, the tag editor, the Up next popup.

use super::*;

impl App {
    /// The tag editor for `tracks`, each field filled with the value they share.
    pub(super) fn open_tag_form(&mut self, tracks: Vec<TrackId>) {
        let values: Vec<[String; 7]> = tracks.iter().filter_map(|id| self.lib.get(*id)).map(Track::tag_values).collect();
        let Some(first) = values.first() else {
            self.flash("nothing selected", MsgKind::Warn);
            return;
        };
        let mixed: Vec<bool> = (0..TAG_FIELDS.len()).map(|i| values.iter().any(|v| v[i] != first[i])).collect();
        let initial: Vec<String> = first.iter().zip(&mixed).map(|(v, &m)| if m { String::new() } else { v.clone() }).collect();
        let inputs = initial.iter().map(|v| Input::with(v)).collect();
        self.overlay = Some(Overlay::Tags(TagForm { tracks, inputs, initial, mixed, focus: 0 }));
    }

    /// Enter in the tag editor: write the changed fields to every track, off the UI thread.
    pub(super) fn save_tag_form(&mut self) {
        let Some(Overlay::Tags(form)) = &self.overlay else { return };
        let fields: Vec<_> = TAG_FIELDS
            .iter()
            .zip(form.inputs.iter().zip(&form.initial))
            .filter(|(_, (input, initial))| input.text.trim() != initial.as_str())
            .map(|((_, key), (input, _))| (*key, input.text.trim().to_string()))
            .collect();
        let numbers = [lofty::tag::ItemKey::RecordingDate, lofty::tag::ItemKey::TrackNumber];
        if fields.iter().any(|(key, v)| numbers.contains(key) && !v.is_empty() && v.parse::<u32>().is_err()) {
            self.flash("year and track must be numbers", MsgKind::Error);
            return;
        }
        let paths: Vec<PathBuf> = form.tracks.iter().filter_map(|id| self.lib.get(*id)).map(|t| t.path.clone()).collect();
        self.overlay = None;
        if fields.is_empty() {
            self.flash("no changes", MsgKind::Info);
            return;
        }
        self.flash(format!("saving tags of {}…", crate::library::plural(paths.len(), "track")), MsgKind::Info);
        let tx = self.done_tx.clone();
        std::thread::spawn(move || {
            let errors: Vec<String> = paths
                .iter()
                .filter_map(|p| crate::library::write_tags(p, &fields).err().map(|e| format!("{}: {e}", p.file_name().unwrap_or_default().to_string_lossy())))
                .collect();
            let _ = tx.send(Done::Tags { saved: paths.len() - errors.len(), errors });
        });
    }

    /// The Up next popup over the player bar, on the tabs that don't show the queue already.
    pub(super) fn toggle_queue_peek(&mut self) {
        if matches!(self.overlay, Some(Overlay::UpNext { .. })) {
            self.overlay = None;
        } else if matches!(self.tab, Tab::Queue | Tab::NowPlaying) {
            // the queue is on screen there
        } else if self.queue.up_next(1).is_empty() {
            self.flash("nothing up next", MsgKind::Info);
        } else {
            self.overlay = Some(Overlay::UpNext { selected: 0 });
        }
    }

    pub(super) fn open_search(&mut self, text: &str) {
        self.overlay = Some(Overlay::Search { input: Input::with(text), results: Vec::new(), state: ListState::default() });
        self.refresh_overlay();
    }

    pub(super) fn search_selected(&self) -> Option<TrackId> {
        match &self.overlay {
            Some(Overlay::Search { results, state, .. }) => state.selected().and_then(|i| results.get(i)).map(|h| h.id),
            _ => None,
        }
    }

    /// Play the selected result now (keeping the queue) and close search.
    pub(super) fn search_play(&mut self) {
        let Some(id) = self.search_selected() else { return };
        self.overlay = None;
        self.play_now(&[id]);
    }

    /// Enqueue the selected result and move to the next one (search stays open).
    pub(super) fn search_enqueue(&mut self) {
        let Some(id) = self.search_selected() else { return };
        self.enqueue(vec![id], false);
        self.move_in(ListTarget::SearchResults, 1);
    }

    pub(super) fn open_command(&mut self, text: &str) {
        self.cmd_draft.clear();
        let completions = self.completions_for(text);
        self.overlay = Some(Overlay::Command { input: Input::with(text), completions, selected: None, history_pos: None });
    }

    /// Candidate lines for a partial command line, including playlist names for commands that take one.
    pub(super) fn completions_for(&self, text: &str) -> Vec<String> {
        let names: Vec<String> = self.playlists.lists.iter().map(|p| p.name.clone()).collect();
        command::complete_with(text, &names)
    }

    pub(super) fn cycle_completion(&mut self, back: bool) {
        let stale = match &self.overlay {
            Some(Overlay::Command { input, completions, .. }) if completions.is_empty() => Some(input.text.clone()),
            _ => None,
        };
        let fresh = stale.map(|t| self.completions_for(&t));
        let Some(Overlay::Command { input, completions, selected, .. }) = &mut self.overlay else { return };
        if let Some(f) = fresh {
            *completions = f;
        }
        let n = completions.len();
        if n == 0 {
            return;
        }
        let i = match (*selected, back) {
            (None, false) => 0,
            (None, true) => n - 1,
            (Some(i), false) => (i + 1) % n,
            (Some(i), true) => (i + n - 1) % n,
        };
        *selected = Some(i);
        *input = Input::with(&completions[i]);
    }

    /// Up (older) / Down (newer) through the command history; past the newest returns to the draft.
    pub(super) fn history_step(&mut self, older: bool) {
        let len = self.command_history.len();
        let Some(Overlay::Command { input, history_pos, .. }) = &mut self.overlay else { return };
        let pos = match (*history_pos, older) {
            _ if len == 0 => return,
            (None, true) => {
                self.cmd_draft = input.text.clone();
                Some(len - 1)
            }
            (None, false) => return,
            (Some(p), true) => Some(p.saturating_sub(1)),
            (Some(p), false) if p + 1 < len => Some(p + 1),
            (Some(_), false) => None,
        };
        *history_pos = pos;
        *input = Input::with(pos.map_or(self.cmd_draft.as_str(), |p| self.command_history[p].as_str()));
        let text = input.text.clone();
        let fresh = self.completions_for(&text);
        if let Some(Overlay::Command { completions, selected, .. }) = &mut self.overlay {
            *completions = fresh;
            *selected = None;
        }
    }

    pub(super) fn run_command_input(&mut self) {
        let Some(Overlay::Command { input, .. }) = self.overlay.take() else { return };
        let line = input.text.trim().to_string();
        if line.is_empty() {
            return;
        }
        self.command_history.retain(|h| *h != line);
        self.command_history.push(line.clone());
        let excess = self.command_history.len().saturating_sub(HISTORY_MAX);
        self.command_history.drain(..excess);
        self.state_dirty = true;
        // a typed `save` asks before replacing a playlist (key bindings and `orbit ctl` replace)
        if let Ok(Command::Save(name)) = command::parse(&line)
            && self.confirm_replace(&name)
        {
            return;
        }
        self.run_line(&line);
    }

    /// The playlist picker for `tracks`, on the first playlist (or "+ New playlist…" if none).
    pub(super) fn open_picker(&mut self, tracks: Vec<TrackId>) {
        if tracks.is_empty() {
            self.flash("nothing selected", MsgKind::Warn);
            return;
        }
        let row = if self.playlists.lists.is_empty() { 0 } else { 1 };
        self.overlay = Some(Overlay::PickPlaylist { tracks, state: ListState::default().with_selected(Some(row)) });
    }

    pub(super) fn open_prompt(&mut self, title: &str, text: &str, purpose: PromptPurpose) {
        self.overlay = Some(Overlay::Prompt { title: title.to_string(), input: Input::with(text), purpose });
    }

    /// Enter in a prompt: on success close it, on error keep it open so the name can be fixed.
    pub(super) fn submit_prompt(&mut self) {
        let Some(Overlay::Prompt { input, purpose, .. }) = &self.overlay else { return };
        let (name, purpose) = (input.text.trim().to_string(), purpose.clone());
        if let PromptPurpose::Setting(_) | PromptPurpose::Color(_) = purpose {
            return self.submit_setting(purpose, &name);
        }
        if name.is_empty() {
            self.flash("the name can't be empty", MsgKind::Warn);
            return;
        }
        let result = match purpose {
            PromptPurpose::NewPlaylist(ids) => self.create_playlist(&name, &ids),
            PromptPurpose::RenamePlaylist(path) => self.playlist_at(&path).and_then(|i| self.rename_playlist(i, &name)),
            PromptPurpose::SaveQueue => {
                if self.confirm_replace(&name) {
                    return;
                }
                self.save_queue_as(&name)
            }
            PromptPurpose::Setting(_) | PromptPurpose::Color(_) => return,
        };
        match result {
            Ok(msg) => {
                self.overlay = None;
                self.flash(msg, MsgKind::Ok);
            }
            Err(e) => self.flash(e, MsgKind::Error),
        }
    }

    pub(super) fn confirm(&mut self, action: ConfirmAction) {
        let result = match action {
            ConfirmAction::ClearQueue => self.exec(Command::Clear),
            ConfirmAction::DeletePlaylist(path) => self.playlist_at(&path).and_then(|i| self.delete_playlist(i)),
            ConfirmAction::SaveQueueAs(name) => self.save_queue_as(&name),
        };
        match result {
            Ok(msg) => self.flash(msg, MsgKind::Ok),
            Err(e) => self.flash(e, MsgKind::Error),
        }
    }

    /// Enter in the playlist picker: row 0 creates a new playlist, the others add to that playlist.
    pub(super) fn pick_playlist(&mut self) {
        let Some(Overlay::PickPlaylist { tracks, state }) = self.overlay.take() else { return };
        let Some(idx) = state.selected().and_then(|row| row.checked_sub(1)) else {
            self.open_prompt("New playlist", "", PromptPurpose::NewPlaylist(tracks));
            return;
        };
        let paths = self.paths_of(&tracks);
        match self.playlists.add(idx, &paths, &self.lib) {
            Ok(n) => {
                let name = self.pl_name(idx);
                let what = if n == 1 { self.describe(&tracks) } else { format!("{n} tracks") };
                self.after_playlists_changed(None);
                self.flash(format!("added {what} to \"{name}\""), MsgKind::Ok);
            }
            Err(e) => self.flash(e, MsgKind::Error),
        }
    }
}
