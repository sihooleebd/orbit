//! Lists and focus: moving the selection, paging, switching panes and tabs, keeping selections valid.

use super::*;

impl App {
    pub(super) fn focus(&mut self, target: ListTarget) {
        match target {
            ListTarget::LibModes | ListTarget::LibGroups | ListTarget::LibTracks => {
                self.tab = Tab::Library;
                self.library_view.pane = match target {
                    ListTarget::LibModes => LibPane::Modes,
                    ListTarget::LibGroups => LibPane::Groups,
                    _ => LibPane::Tracks,
                };
            }
            ListTarget::Queue => self.tab = Tab::Queue,
            ListTarget::PlLists | ListTarget::PlTracks => {
                self.tab = Tab::Playlists;
                self.playlist_view.pane = if target == ListTarget::PlLists { PlPane::Lists } else { PlPane::Tracks };
            }
            ListTarget::SetPages | ListTarget::SetItems => {
                self.tab = Tab::Settings;
                self.settings_view.pane = if target == ListTarget::SetPages { SetPane::Pages } else { SetPane::Items };
            }
            ListTarget::SearchResults | ListTarget::PickPlaylist | ListTarget::Completions => {}
        }
    }

    /// The list that keyboard navigation moves in on the current tab.
    pub(super) fn focused_list(&self) -> Option<ListTarget> {
        match self.tab {
            Tab::Library => Some(match self.library_view.pane {
                LibPane::Modes => ListTarget::LibModes,
                LibPane::Groups => ListTarget::LibGroups,
                LibPane::Tracks => ListTarget::LibTracks,
            }),
            Tab::Queue => Some(ListTarget::Queue),
            Tab::Playlists => Some(match self.playlist_view.pane {
                PlPane::Lists => ListTarget::PlLists,
                PlPane::Tracks => ListTarget::PlTracks,
            }),
            Tab::Settings => Some(match self.settings_view.pane {
                SetPane::Pages => ListTarget::SetPages,
                SetPane::Items => ListTarget::SetItems,
            }),
            Tab::NowPlaying => None,
        }
    }

    pub(super) fn list_len(&self, target: ListTarget) -> usize {
        match (target, &self.overlay) {
            (ListTarget::LibModes, _) => BrowseMode::ALL.len(),
            (ListTarget::LibGroups, _) => self.library_view.groups.len(),
            (ListTarget::LibTracks, _) => self.library_view.tracks.len(),
            (ListTarget::Queue, _) => self.queue.len(),
            (ListTarget::PlLists, _) => Smart::ALL.len() + self.playlists.lists.len(),
            (ListTarget::PlTracks, _) => self.playlist_view.tracks.len(),
            (ListTarget::SetPages, _) => crate::settings::pages().len(),
            (ListTarget::SetItems, _) => self.settings_items().len(),
            (ListTarget::SearchResults, Some(Overlay::Search { results, .. })) => results.len(),
            (ListTarget::PickPlaylist, Some(Overlay::PickPlaylist { .. })) => self.playlists.lists.len() + 1,
            (ListTarget::Completions, Some(Overlay::Command { completions, .. })) => completions.len(),
            _ => 0,
        }
    }

    pub(super) fn list_selected(&self, target: ListTarget) -> Option<usize> {
        match (target, &self.overlay) {
            (ListTarget::LibModes, _) => self.library_view.mode_state.selected(),
            (ListTarget::LibGroups, _) => self.library_view.group_state.selected(),
            (ListTarget::LibTracks, _) => self.library_view.track_state.selected(),
            (ListTarget::Queue, _) => self.queue_state.selected(),
            (ListTarget::PlLists, _) => self.playlist_view.list_state.selected(),
            (ListTarget::PlTracks, _) => self.playlist_view.track_state.selected(),
            (ListTarget::SetPages, _) => self.settings_view.pages.selected(),
            (ListTarget::SetItems, _) => self.settings_view.items.selected(),
            (ListTarget::SearchResults, Some(Overlay::Search { state, .. }))
            | (ListTarget::PickPlaylist, Some(Overlay::PickPlaylist { state, .. })) => state.selected(),
            (ListTarget::Completions, Some(Overlay::Command { selected, .. })) => *selected,
            _ => None,
        }
    }

    /// Select row `i` of a list, with the side effects of moving there (mode/group/playlist reloads).
    pub(super) fn select_row(&mut self, target: ListTarget, i: usize) {
        match target {
            ListTarget::LibModes => {
                if let Some(&mode) = BrowseMode::ALL.get(i).filter(|m| **m != self.library_view.mode) {
                    self.set_browse_mode(mode);
                }
            }
            ListTarget::LibGroups => {
                if self.library_view.group_state.selected() != Some(i) {
                    self.library_view.group_state.select(Some(i));
                    self.load_group_tracks(None);
                }
            }
            ListTarget::LibTracks => self.library_view.track_state.select(Some(i)),
            ListTarget::Queue => self.queue_state.select(Some(i)),
            ListTarget::PlLists => {
                if self.playlist_view.list_state.selected() != Some(i) {
                    self.playlist_view.list_state.select(Some(i));
                    self.playlist_view.track_state = TableState::default();
                    self.load_playlist_view(None);
                }
            }
            ListTarget::PlTracks => self.playlist_view.track_state.select(Some(i)),
            ListTarget::SetPages => {
                if self.settings_view.pages.selected() != Some(i) {
                    self.settings_view.pages.select(Some(i));
                    self.settings_view.items = ListState::default().with_selected(Some(0));
                }
            }
            ListTarget::SetItems => self.settings_view.items.select(Some(i)),
            ListTarget::SearchResults | ListTarget::PickPlaylist | ListTarget::Completions => match &mut self.overlay {
                Some(Overlay::Search { state, .. } | Overlay::PickPlaylist { state, .. }) => state.select(Some(i)),
                Some(Overlay::Command { input, completions, selected, .. }) => {
                    if let Some(c) = completions.get(i) {
                        *input = Input::with(c);
                        *selected = Some(i);
                    }
                }
                _ => {}
            },
        }
    }

    pub(super) fn move_in(&mut self, target: ListTarget, delta: isize) {
        if let Some(i) = moved(self.list_selected(target), self.list_len(target), delta) {
            self.select_row(target, i);
        }
    }

    /// Visible rows of a list in the last frame (page size for PageUp/PageDown).
    pub(super) fn page(&self, target: ListTarget) -> isize {
        self.hit.lists.iter().find(|l| l.target == target).map_or(10, |l| (l.area.height / l.rows.max(1)).max(1) as isize)
    }

    pub(super) fn overlay_page(&self) -> isize {
        self.hit.overlay.map_or(10, |r| r.height.saturating_sub(2).max(1) as isize)
    }

    pub(super) fn navigate(&mut self, a: Action) {
        match self.tab {
            Tab::NowPlaying => {
                let page = self.hit.lyrics.map_or(10, |r| r.height.max(1) as isize);
                self.scroll_lyrics(nav_delta(a, page));
            }
            Tab::Settings if self.on_eq() => {
                let delta = match a {
                    Action::Up => 1.0,
                    Action::Down => -1.0,
                    Action::PageUp => 3.0,
                    Action::PageDown => -3.0,
                    Action::Top => 2.0 * EQ_MAX_DB,
                    Action::Bottom => -2.0 * EQ_MAX_DB,
                    _ => return,
                };
                self.eq_nudge(self.eq_view.selected, delta);
            }
            _ => {
                if let Some(target) = self.focused_list() {
                    self.move_in(target, nav_delta(a, self.page(target)));
                }
            }
        }
    }

    /// Left/Right/Back move between panes (clamped); FocusNext/FocusPrev cycle. On the EQ page they
    /// pick the band; on Now Playing Left/Right seek.
    pub(super) fn focus_move(&mut self, a: Action) {
        let (delta, wrap) = match a {
            Action::Left | Action::Back => (-1, false),
            Action::Right => (1, false),
            Action::FocusNext => (1, true),
            Action::FocusPrev => (-1, true),
            _ => return,
        };
        match self.tab {
            Tab::Library => {
                const PANES: [LibPane; 3] = [LibPane::Modes, LibPane::Groups, LibPane::Tracks];
                let i = PANES.iter().position(|p| *p == self.library_view.pane).unwrap_or(2);
                self.library_view.pane = PANES[step(i, PANES.len(), delta, wrap)];
            }
            Tab::Playlists => {
                const PANES: [PlPane; 2] = [PlPane::Lists, PlPane::Tracks];
                let i = PANES.iter().position(|p| *p == self.playlist_view.pane).unwrap_or(0);
                self.playlist_view.pane = PANES[step(i, PANES.len(), delta, wrap)];
            }
            // Left/Right change a switch, slider or choice; elsewhere they move between the panes
            // the EQ page: Left/Right pick the band, Left from the preamp goes back to the pages
            Tab::Settings if self.on_eq() && matches!(a, Action::Left | Action::Right) && (delta > 0 || self.eq_view.selected > 0) => {
                self.eq_view.selected = step(self.eq_view.selected, 11, delta, false);
            }
            Tab::Settings => {
                let on_items = self.settings_view.pane == SetPane::Items;
                if on_items && matches!(a, Action::Left | Action::Right) && self.settings_adjust(if a == Action::Right { 1 } else { -1 }) {
                    return;
                }
                const PANES: [SetPane; 2] = [SetPane::Pages, SetPane::Items];
                self.settings_view.pane = PANES[step(usize::from(on_items), 2, delta, wrap)];
            }
            Tab::NowPlaying if a == Action::Back => self.toggle_now_playing(),
            Tab::NowPlaying if matches!(a, Action::Left | Action::Right) => {
                let d = Duration::from_secs(self.cfg.playback.seek_step_secs as u64);
                self.run_quiet(Command::Seek(if a == Action::Right { SeekTarget::Forward(d) } else { SeekTarget::Backward(d) }));
            }
            _ => {}
        }
    }

    pub(super) fn select(&mut self) {
        match self.tab {
            Tab::Library => {
                let v = &self.library_view;
                let source = v.group_state.selected().and_then(|g| v.groups.get(g)).map(|g| QueueSource::Group { mode: v.mode, name: g.name.clone() });
                match v.pane {
                    LibPane::Modes => self.library_view.pane = LibPane::Groups,
                    LibPane::Groups => self.activate(v.tracks.clone(), None, source),
                    LibPane::Tracks => {
                        if let Some(i) = v.track_state.selected() {
                            self.activate(v.tracks.clone(), Some(i), source);
                        }
                    }
                }
            }
            Tab::Queue => {
                if let Some(i) = self.queue_state.selected().filter(|i| *i < self.queue.len()) {
                    self.queue.jump(i);
                    self.note_skip();
                    self.play_queue_current(Duration::ZERO, false);
                }
            }
            Tab::Playlists => {
                let entry = self.playlist_view.list_state.selected().and_then(|i| self.playlist_entries().get(i).copied());
                let source = match entry {
                    Some(PlaylistEntry::User(j)) => self.playlists.lists.get(j).map(|p| QueueSource::Playlist(p.path.clone())),
                    Some(PlaylistEntry::Smart(s)) => Some(QueueSource::Smart(s)),
                    None => None,
                };
                let pv = &self.playlist_view;
                match pv.pane {
                    PlPane::Lists => self.activate(pv.tracks.clone(), None, source),
                    PlPane::Tracks => {
                        if let Some(i) = pv.track_state.selected() {
                            self.activate(pv.tracks.clone(), Some(i), source);
                        }
                    }
                }
            }
            Tab::Settings if self.on_eq() => self.eq_set(self.eq_view.selected, 0.0),
            Tab::Settings => self.settings_select(),
            Tab::NowPlaying => {}
        }
    }

    pub(super) fn set_tab(&mut self, tab: Tab) {
        if tab == Tab::Playlists && self.tab != Tab::Playlists {
            let keep = self.selected_pl_track();
            self.load_playlist_view(keep);
        }
        if tab == Tab::NowPlaying && self.tab != Tab::NowPlaying {
            self.last_tab = self.tab;
        }
        self.tab = tab;
    }

    /// The tab `delta` places along the tab bar (wrapping); from Now Playing, counted from the tab it
    /// was opened from.
    pub(super) fn step_tab(&mut self, delta: isize) {
        let from = if self.tab == Tab::NowPlaying { self.last_tab } else { self.tab };
        let n = Tab::ALL.len() as isize;
        self.set_tab(Tab::from_index((from.index() as isize + delta).rem_euclid(n) as usize));
    }

    /// Now Playing isn't in the tab bar: the player bar (or its key) opens it, and closes it back to
    /// the tab it was opened from.
    pub(super) fn toggle_now_playing(&mut self) {
        if self.tab == Tab::NowPlaying {
            self.set_tab(self.last_tab);
        } else {
            self.set_tab(Tab::NowPlaying);
        }
    }

    /// A click on an artist or album name: the Library, grouped by artists or albums, on that group
    /// with the track selected.
    pub(super) fn follow_link(&mut self, link: Link) {
        let (id, mode) = match link {
            Link::Artist(id) => (id, BrowseMode::Artists),
            Link::Album(id) => (id, BrowseMode::Albums),
        };
        self.overlay = None;
        self.library_view.mode = mode;
        self.rebuild_library_view(Some(id));
        self.library_view.pane = LibPane::Tracks;
        self.set_tab(Tab::Library);
    }

    /// The Settings tab's equalizer page, focused.
    pub(super) fn open_eq(&mut self) {
        let page = crate::settings::pages().iter().position(|p| *p == crate::settings::PageId::Equalizer);
        self.select_row(ListTarget::SetPages, page.unwrap_or(0));
        self.settings_view.pane = SetPane::Items;
        self.set_tab(Tab::Settings);
    }

    /// On the equalizer page with its sliders focused (where the keys move bands and gains).
    pub fn on_eq(&self) -> bool {
        self.tab == Tab::Settings && self.settings_view.pane == SetPane::Items && self.settings_page() == crate::settings::PageId::Equalizer
    }

    pub(super) fn jump_to_current(&mut self) {
        if self.tab == Tab::NowPlaying {
            self.lyrics_manual = None;
            self.lyrics_scroll = 0;
            return;
        }
        let playing = self.engine.as_ref().and_then(|e| e.current()).or_else(|| self.queue.current_track());
        let Some(id) = playing else {
            self.flash("nothing playing", MsgKind::Warn);
            return;
        };
        match self.tab {
            Tab::Library => {
                match self.library_view.tracks.iter().position(|t| *t == id) {
                    Some(i) => self.library_view.track_state.select(Some(i)),
                    None => self.rebuild_library_view(Some(id)),
                }
                self.library_view.pane = LibPane::Tracks;
            }
            Tab::Queue => self.queue_state.select(self.queue.current),
            Tab::Playlists => match self.playlist_view.tracks.iter().position(|t| *t == id) {
                Some(i) => {
                    self.playlist_view.track_state.select(Some(i));
                    self.playlist_view.pane = PlPane::Tracks;
                }
                None => self.flash("the playing track isn't in this playlist", MsgKind::Info),
            },
            Tab::NowPlaying | Tab::Settings => {}
        }
    }

    /// Clamp every selection to its list (and select something in non-empty lists).
    pub(super) fn fix_selections(&mut self) {
        if self.queue_state.selected().is_none() {
            self.queue_state.select(self.queue.current);
        }
        clamp_selection(self.queue_state.selected_mut(), self.queue.len());
        let v = &mut self.library_view;
        clamp_selection(v.group_state.selected_mut(), v.groups.len());
        clamp_selection(v.track_state.selected_mut(), v.tracks.len());
        let entries = Smart::ALL.len() + self.playlists.lists.len();
        let pv = &mut self.playlist_view;
        clamp_selection(pv.list_state.selected_mut(), entries);
        clamp_selection(pv.track_state.selected_mut(), pv.tracks.len());
        let (pages, items) = (crate::settings::pages().len(), self.settings_items().len());
        clamp_selection(self.settings_view.pages.selected_mut(), pages);
        clamp_selection(self.settings_view.items.selected_mut(), items);
    }

    /// What queue/favorite/playlist actions apply to on the current tab.
    pub(super) fn selection(&self) -> Vec<TrackId> {
        let pick = |sel: Option<usize>, ids: &[TrackId]| sel.and_then(|i| ids.get(i).copied()).into_iter().collect();
        let (v, pv) = (&self.library_view, &self.playlist_view);
        match self.tab {
            Tab::Library => match v.pane {
                LibPane::Modes => Vec::new(),
                LibPane::Groups => v.tracks.clone(),
                LibPane::Tracks => pick(v.track_state.selected(), &v.tracks),
            },
            Tab::Queue => pick(self.queue_state.selected(), &self.queue.tracks),
            Tab::Playlists => match pv.pane {
                PlPane::Lists => pv.tracks.clone(),
                PlPane::Tracks => pick(pv.track_state.selected(), &pv.tracks),
            },
            Tab::NowPlaying => self.engine.as_ref().and_then(|e| e.current()).into_iter().collect(),
            Tab::Settings => Vec::new(),
        }
    }

    /// The whole list on screen (enqueue-all).
    pub(super) fn current_list(&self) -> Vec<TrackId> {
        match self.tab {
            Tab::Library => self.library_view.tracks.clone(),
            Tab::Playlists => self.playlist_view.tracks.clone(),
            _ => Vec::new(),
        }
    }
}
