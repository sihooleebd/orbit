//! Playlists: the list of playlists, and creating, renaming, deleting and loading them.

use super::*;

impl App {
    pub(super) fn pl_name(&self, idx: usize) -> String {
        self.playlists.lists.get(idx).map_or_else(String::new, |p| p.name.clone())
    }

    /// The current index of the user playlist saved in `path`.
    pub(super) fn playlist_at(&self, path: &std::path::Path) -> Result<usize, String> {
        self.playlists.lists.iter().position(|p| p.path == path).ok_or_else(|| "that playlist no longer exists".into())
    }

    pub(super) fn find_playlist(&self, name: &str) -> Result<usize, String> {
        self.playlists.find(name).ok_or_else(|| format!("no playlist \"{name}\""))
    }

    pub(super) fn selected_entry(&self) -> Option<PlaylistEntry> {
        self.playlist_view.list_state.selected().and_then(|i| self.playlist_entries().get(i).copied())
    }

    pub(super) fn create_playlist(&mut self, name: &str, ids: &[TrackId]) -> Result<String, String> {
        let idx = self.playlists.create(name)?;
        let paths = self.paths_of(ids);
        let added = if paths.is_empty() { 0 } else { self.playlists.add(idx, &paths, &self.lib)? };
        let name = self.pl_name(idx);
        self.after_playlists_changed(Some(&name));
        Ok(match added {
            0 => format!("created \"{name}\""),
            1 => format!("created \"{name}\" with {}", self.describe(ids)),
            n => format!("created \"{name}\" with {n} tracks"),
        })
    }

    pub(super) fn rename_playlist(&mut self, idx: usize, name: &str) -> Result<String, String> {
        let old = self.pl_name(idx);
        self.playlists.rename(idx, name)?;
        self.after_playlists_changed(Some(name));
        Ok(format!("renamed \"{old}\" to \"{name}\""))
    }

    pub(super) fn delete_playlist(&mut self, idx: usize) -> Result<String, String> {
        let name = self.pl_name(idx);
        self.playlists.delete(idx)?;
        self.playlist_view.track_state = TableState::default();
        self.after_playlists_changed(None);
        Ok(format!("deleted \"{name}\""))
    }

    pub(super) fn save_queue_as(&mut self, name: &str) -> Result<String, String> {
        if self.queue.is_empty() {
            return Err("the queue is empty".into());
        }
        let paths = self.paths_of(&self.queue.tracks);
        let verb = if self.playlists.find(name).is_some() { "replaced" } else { "saved" };
        let idx = self.playlists.save_as(name, &paths, &self.lib)?;
        let name = self.pl_name(idx);
        self.after_playlists_changed(Some(&name));
        Ok(format!("{verb} \"{name}\" ({})", crate::library::plural(paths.len(), "track")))
    }

    /// Saving the queue over an existing playlist asks first. True when the question is open.
    pub(super) fn confirm_replace(&mut self, name: &str) -> bool {
        let Some(idx) = self.playlists.find(name).filter(|_| !self.queue.is_empty()) else { return false };
        let message =
            format!("Replace playlist \"{}\" with the queue ({})?", self.pl_name(idx), crate::library::plural(self.queue.len(), "track"));
        self.overlay = Some(Overlay::Confirm { message, action: ConfirmAction::SaveQueueAs(name.to_string()) });
        true
    }

    /// `load <name>`: a user playlist (or a smart playlist by label) replaces the queue and plays.
    pub(super) fn load_playlist(&mut self, name: &str) -> Result<String, String> {
        let (ids, source): (Vec<TrackId>, _) = match Smart::ALL.iter().find(|s| s.label().eq_ignore_ascii_case(name.trim())) {
            Some(kind) => (self.smart_tracks(*kind), QueueSource::Smart(*kind)),
            None => {
                let idx = self.find_playlist(name)?;
                let paths = self.playlists.lists[idx].tracks.clone();
                if self.add_outside(&paths) {
                    self.library_changed();
                }
                (paths.iter().filter_map(|p| self.lib.find(p)).collect(), QueueSource::Playlist(self.playlists.lists[idx].path.clone()))
            }
        };
        if ids.is_empty() {
            return Err(format!("\"{name}\" has no playable tracks"));
        }
        let n = ids.len();
        self.replace_queue_and_play(ids);
        self.queue.source = Some(source);
        Ok(format!("loaded \"{name}\" ({})", crate::library::plural(n, "track")))
    }

    /// Reload the playlists pane (selecting playlist `select` if given) and save.
    pub(super) fn after_playlists_changed(&mut self, select: Option<&str>) {
        if let Some(i) = select.and_then(|name| self.playlists.find(name)) {
            let row = Smart::ALL.len() + i;
            if self.playlist_view.list_state.selected() != Some(row) {
                self.playlist_view.list_state.select(Some(row));
                self.playlist_view.track_state = TableState::default();
            }
        }
        let keep = self.selected_pl_track();
        self.load_playlist_view(keep);
        self.save_state();
    }

    pub(super) fn selected_pl_track(&self) -> Option<TrackId> {
        let pv = &self.playlist_view;
        pv.track_state.selected().and_then(|i| pv.tracks.get(i)).copied()
    }

    /// Load the tracks of the selected playlist entry, keeping `keep` (else the row index) selected.
    pub(super) fn load_playlist_view(&mut self, keep: Option<TrackId>) {
        let entries = self.playlist_entries();
        let sel = self.playlist_view.list_state.selected().unwrap_or(0).min(entries.len().saturating_sub(1));
        self.playlist_view.list_state.select((!entries.is_empty()).then_some(sel));
        let (mut tracks, mut rows, mut missing) = (Vec::new(), Vec::new(), 0);
        match entries.get(sel) {
            Some(PlaylistEntry::Smart(kind)) => {
                tracks = self.smart_tracks(*kind);
                rows = (0..tracks.len()).collect();
            }
            Some(PlaylistEntry::User(i)) => {
                let paths = self.playlists.lists.get(*i).map(|p| p.tracks.clone()).unwrap_or_default();
                if self.add_outside(&paths) {
                    self.library_changed();
                }
                for (row, path) in paths.iter().enumerate() {
                    match self.lib.find(path) {
                        Some(id) => {
                            tracks.push(id);
                            rows.push(row);
                        }
                        None => missing += 1,
                    }
                }
            }
            None => {}
        }
        let pv = &mut self.playlist_view;
        let i = keep.and_then(|id| tracks.iter().position(|t| *t == id)).or(pv.track_state.selected()).unwrap_or(0);
        pv.track_state.select((!tracks.is_empty()).then(|| i.min(tracks.len() - 1)));
        pv.tracks = tracks;
        pv.rows = rows;
        pv.missing = missing;
    }
}
