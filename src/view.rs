//! The interface's state, as `App` keeps it and `ui` draws it: the tabs and their panes, the text
//! inputs, the overlay that is open, the status message, and the clickable regions the last frame
//! recorded. Plain data (and the text field's editing); `App` decides what changes it.

use std::path::PathBuf;
use std::time::Instant;

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::Rect;
use ratatui::widgets::{ListState, TableState};
use serde::{Deserialize, Serialize};

use crate::keymap::Action;
use crate::library::{BrowseMode, Group, SortKey, TrackId};
use crate::playlist::Smart;

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "kebab-case")]
pub enum Tab {
    #[default]
    Library,
    Queue,
    Playlists,
    /// Not in the tab bar: the player bar opens and closes it.
    NowPlaying,
    /// The equalizer is a page of it ("equalizer" from older configs and sessions lands here).
    #[serde(alias = "equalizer")]
    Settings,
}

impl Tab {
    /// The tabs in the tab bar, numbered from 1.
    pub const ALL: [Tab; 4] = [Tab::Library, Tab::Queue, Tab::Playlists, Tab::Settings];
    pub fn label(self) -> &'static str {
        match self {
            Tab::Library => "Library",
            Tab::Queue => "Queue",
            Tab::Playlists => "Playlists",
            Tab::NowPlaying => "Now Playing",
            Tab::Settings => "Settings",
        }
    }
    pub fn index(self) -> usize {
        Self::ALL.iter().position(|t| *t == self).unwrap_or(0)
    }
    pub fn from_index(i: usize) -> Tab {
        Self::ALL[i % Self::ALL.len()]
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LibPane {
    Modes,
    Groups,
    #[default]
    Tracks,
}

/// Library tab: [browse modes] [groups of the mode] [tracks of the group].
#[derive(Debug, Default)]
pub struct LibraryView {
    pub mode: BrowseMode,
    pub pane: LibPane,
    /// Selection over `BrowseMode::ALL`.
    pub mode_state: ListState,
    pub groups: Vec<Group>,
    pub group_state: ListState,
    /// Tracks of the selected group, sorted by `sort` / `sort_desc`.
    pub tracks: Vec<TrackId>,
    pub track_state: TableState,
    pub sort: SortKey,
    pub sort_desc: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PlPane {
    #[default]
    Lists,
    Tracks,
}

/// An entry of the playlists pane: smart playlists first, then user playlists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaylistEntry {
    Smart(Smart),
    /// Index into `app.playlists.lists`.
    User(usize),
}

#[derive(Debug, Default)]
pub struct PlaylistView {
    pub pane: PlPane,
    /// Selection over `app.playlist_entries()`.
    pub list_state: ListState,
    /// Tracks of the selected entry that exist in the library.
    pub tracks: Vec<TrackId>,
    /// Paths in the selected playlist that aren't in the library.
    pub missing: usize,
    pub track_state: TableState,
    /// For each entry of `tracks`: its index in the playlist file (differs when paths are missing).
    pub(crate) rows: Vec<usize>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SetPane {
    #[default]
    Pages,
    Items,
}

/// Settings tab: [pages] [the page's settings].
#[derive(Debug, Default)]
pub struct SettingsView {
    pub pane: SetPane,
    /// Selection over `settings::pages()`.
    pub pages: ListState,
    /// Selection over the selected page's items.
    pub items: ListState,
}

#[derive(Debug, Default)]
pub struct EqView {
    /// 0 = preamp, 1..=10 = bands 0..=9.
    pub selected: usize,
}

/// Single-line text input with a cursor (in chars).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Input {
    pub text: String,
    pub cursor: usize,
}

impl Input {
    pub fn with(text: &str) -> Input {
        Input { text: text.to_string(), cursor: text.chars().count() }
    }

    /// Insert text at the cursor (e.g. a paste); control characters become spaces.
    pub fn insert_str(&mut self, s: &str) {
        for c in s.chars() {
            let at = self.byte(self.cursor);
            self.text.insert(at, if c.is_control() { ' ' } else { c });
            self.cursor += 1;
        }
    }

    /// Editing keys: chars, backspace, delete, left/right, home/end, ctrl+a/e/u/w/k
    /// (alt/ctrl+backspace also delete a word). Returns true if the key was consumed.
    pub fn handle_key(&mut self, key: &KeyEvent) -> bool {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        let len = self.text.chars().count();
        match key.code {
            KeyCode::Char('a') if ctrl => self.cursor = 0,
            KeyCode::Char('e') if ctrl => self.cursor = len,
            KeyCode::Char('u') if ctrl => {
                let at = self.byte(self.cursor);
                self.text.replace_range(..at, "");
                self.cursor = 0;
            }
            KeyCode::Char('k') if ctrl => {
                let at = self.byte(self.cursor);
                self.text.truncate(at);
            }
            KeyCode::Char('w') if ctrl => self.delete_word(),
            KeyCode::Backspace if ctrl || alt => self.delete_word(),
            KeyCode::Char(c) if !ctrl && !alt => {
                let at = self.byte(self.cursor);
                self.text.insert(at, c);
                self.cursor += 1;
            }
            KeyCode::Backspace if self.cursor > 0 => {
                self.cursor -= 1;
                let at = self.byte(self.cursor);
                self.text.remove(at);
            }
            KeyCode::Delete if self.cursor < len => {
                let at = self.byte(self.cursor);
                self.text.remove(at);
            }
            KeyCode::Left => self.cursor = self.cursor.saturating_sub(1),
            KeyCode::Right => self.cursor = (self.cursor + 1).min(len),
            KeyCode::Home => self.cursor = 0,
            KeyCode::End => self.cursor = len,
            _ => return false,
        }
        true
    }

    /// Byte offset of char index `c`.
    fn byte(&self, c: usize) -> usize {
        self.text.char_indices().nth(c).map_or(self.text.len(), |(i, _)| i)
    }

    /// Delete the word before the cursor (and the spaces after it).
    fn delete_word(&mut self) {
        let chars: Vec<char> = self.text.chars().collect();
        let end = self.cursor.min(chars.len());
        let mut start = end;
        while start > 0 && chars[start - 1].is_whitespace() {
            start -= 1;
        }
        while start > 0 && !chars[start - 1].is_whitespace() {
            start -= 1;
        }
        self.text = chars[..start].iter().chain(&chars[end..]).collect();
        self.cursor = start;
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum PromptPurpose {
    /// Create a playlist, then add these tracks to it.
    NewPlaylist(Vec<TrackId>),
    /// Rename the user playlist saved in this file (not an index: IPC can reorder the list
    /// while the prompt is open).
    RenamePlaylist(PathBuf),
    SaveQueue,
    /// A value for this setting ("section.option").
    Setting(&'static str),
    /// A color for this `[colors]` slot.
    Color(&'static str),
}

#[derive(Clone, Debug, PartialEq)]
pub enum ConfirmAction {
    /// Delete the user playlist saved in this file.
    DeletePlaylist(PathBuf),
    ClearQueue,
    /// Save the queue over the existing playlist of this name.
    SaveQueueAs(String),
}

#[derive(Debug)]
pub enum Overlay {
    Help { scroll: u16 },
    Search { input: Input, results: Vec<crate::search::Hit>, state: ListState },
    Command { input: Input, completions: Vec<String>, selected: Option<usize>, history_pos: Option<usize> },
    /// Choose a user playlist to add `tracks` to; the list shows "+ New playlist…" first.
    PickPlaylist { tracks: Vec<TrackId>, state: ListState },
    Prompt { title: String, input: Input, purpose: PromptPurpose },
    Confirm { message: String, action: ConfirmAction },
    Tags(TagForm),
    /// Tap-to-sync for the playing track's lyrics: the line to tap for, the per-track offsets the
    /// taps so far point to (the lyrics take their average at the end), the speed from before, and
    /// when the countdown started (playback waits for it).
    SyncLyrics { line: usize, taps: Vec<i64>, speed: f32, countdown: Option<Instant> },
    /// What plays next, over the player bar; `selected` counts from the next track.
    UpNext { selected: usize },
    /// Settings: waiting for the key to bind to this action.
    BindKey(Action),
}

impl Overlay {
    /// The text field being typed in, if the overlay has one.
    pub fn input_mut(&mut self) -> Option<&mut Input> {
        match self {
            Overlay::Search { input, .. } | Overlay::Command { input, .. } | Overlay::Prompt { input, .. } => Some(input),
            Overlay::Tags(form) => form.inputs.get_mut(form.focus),
            _ => None,
        }
    }
}

/// The tag editor: one field per [`TAG_FIELDS`] entry, for one track or several (an album …).
#[derive(Debug)]
pub struct TagForm {
    pub tracks: Vec<TrackId>,
    pub inputs: Vec<Input>,
    /// Each field's value when the form opened: the one all the tracks share, else empty (then
    /// `mixed`). Only fields that differ from it are written.
    pub initial: Vec<String>,
    pub mixed: Vec<bool>,
    pub focus: usize,
}


#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MsgKind {
    Info,
    Ok,
    Warn,
    Error,
}

#[derive(Clone, Debug)]
pub struct Message {
    pub text: String,
    pub kind: MsgKind,
    pub at: Instant,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sleep {
    At(Instant),
    EndOfTrack,
}

/// Which list a click landed in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListTarget {
    LibModes,
    LibGroups,
    LibTracks,
    Queue,
    PlLists,
    PlTracks,
    SetPages,
    SetItems,
    SearchResults,
    PickPlaylist,
    Completions,
}

impl ListTarget {
    pub(crate) fn in_overlay(self) -> bool {
        matches!(self, ListTarget::SearchResults | ListTarget::PickPlaylist | ListTarget::Completions)
    }
}

/// An artist or album name on screen: a click shows it in the Library.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Link {
    Artist(TrackId),
    Album(TrackId),
}

/// A list/table body on screen: rows `i * rows ..` of the body are item `offset + i`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ListHit {
    pub area: Rect,
    pub target: ListTarget,
    pub offset: usize,
    pub len: usize,
    /// Screen rows per item (track cards take several).
    pub rows: u16,
}

/// Clickable regions recorded by `ui::draw` every frame (cleared at the start of each draw).
#[derive(Clone, Debug, Default)]
pub struct Hit {
    pub tabs: Vec<(Rect, Tab)>,
    /// The progress bar track (x within it maps to a seek position).
    pub progress: Option<Rect>,
    /// The volume indicator (click/scroll changes volume).
    pub volume: Option<Rect>,
    pub lists: Vec<ListHit>,
    /// EQ sliders: (area, EqView index: 0 = preamp, 1..=10 = bands).
    pub eq_sliders: Vec<(Rect, usize)>,
    /// Clickable icons (play/pause, next, prev, shuffle, repeat …).
    pub buttons: Vec<(Rect, Action)>,
    /// The open overlay's area; clicks outside it close the overlay.
    pub overlay: Option<Rect>,
    pub lyrics: Option<Rect>,
    /// The help overlay's real scroll limit (its lines minus one page), once drawn.
    pub help_max: Option<usize>,
    /// The player bar (popups open next to it).
    pub bar: Rect,
    /// The tab's area, between the tab bar and the player bar (the help page sits inside it).
    pub body: Rect,
    /// Artist and album names (overlays' last).
    pub links: Vec<(Rect, Link)>,
    /// Where the tab left room for the Up next popup (see `ui::dock_peek`).
    pub peek: Option<Rect>,
}
