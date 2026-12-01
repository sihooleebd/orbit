//! Input: keys (and the keys of each overlay) and the mouse.

use super::*;

impl App {
    pub fn handle_event(&mut self, ev: Event) {
        match ev {
            Event::Key(key) if key.kind != KeyEventKind::Release => {
                self.dirty = true;
                self.handle_key(&key);
            }
            Event::Mouse(m) if self.cfg.ui.mouse && m.kind != MouseEventKind::Moved => {
                self.dirty = true;
                self.handle_mouse(m);
            }
            Event::Paste(text) => {
                self.dirty = true;
                if let Some(input) = self.overlay.as_mut().and_then(Overlay::input_mut) {
                    input.insert_str(&text);
                    self.refresh_overlay();
                }
            }
            Event::Resize(..) | Event::FocusGained => self.dirty = true,
            _ => return,
        }
        self.fix_selections();
    }

    pub(super) fn handle_key(&mut self, key: &KeyEvent) {
        if self.overlay.is_some() {
            if self.overlay_key(key) {
                return;
            }
            // keys the overlay doesn't use: playback / view keys and :command bindings still work
            match self.keymap.get(key).cloned() {
                Some(Binding::Action(a)) if matches!(a.category(), "Playback" | "View") => self.handle_action(a),
                Some(Binding::Command(c)) => self.run_line(&c),
                _ => {}
            }
            return;
        }
        match self.keymap.get(key).cloned() {
            Some(Binding::Action(a)) => self.handle_action(a),
            Some(Binding::Command(c)) => self.run_line(&c),
            None => {}
        }
    }

    /// Keys for the open overlay. Returns false for keys it doesn't use.
    pub(super) fn overlay_key(&mut self, key: &KeyEvent) -> bool {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if ctrl && key.code == KeyCode::Char('c') {
            self.overlay = None;
            return true;
        }
        let action = match self.keymap.get(key) {
            Some(Binding::Action(a)) => Some(*a),
            _ => None,
        };
        match self.overlay {
            Some(Overlay::Help { .. }) => self.help_key(key, action),
            Some(Overlay::Search { .. }) => self.search_key(key, ctrl),
            Some(Overlay::Command { .. }) => self.command_key(key, ctrl),
            Some(Overlay::Prompt { .. }) => self.prompt_key(key),
            Some(Overlay::Confirm { .. }) => self.confirm_key(key),
            Some(Overlay::PickPlaylist { .. }) => self.pick_key(key, action),
            Some(Overlay::Tags(_)) => self.tags_key(key),
            Some(Overlay::SyncLyrics { .. }) => self.sync_key(key, action),
            Some(Overlay::UpNext { .. }) => self.peek_key(key, action),
            Some(Overlay::BindKey(_)) => self.bind_key_key(key),
            None => false,
        }
    }

    pub(super) fn help_key(&mut self, key: &KeyEvent, action: Option<Action>) -> bool {
        let page = self.overlay_page();
        let delta = match (key.code, action) {
            (KeyCode::Esc | KeyCode::Char('q' | '?'), _) | (_, Some(Action::Back | Action::Help | Action::Quit)) => {
                self.overlay = None;
                return true;
            }
            (KeyCode::Up, _) => -1,
            (KeyCode::Down, _) => 1,
            (KeyCode::PageUp, _) => -page,
            (KeyCode::PageDown, _) => page,
            (KeyCode::Home, _) => isize::MIN,
            (KeyCode::End, _) => isize::MAX,
            (_, Some(a @ (Action::Up | Action::Down | Action::PageUp | Action::PageDown | Action::Top | Action::Bottom))) => {
                nav_delta(a, page)
            }
            _ => return false,
        };
        self.scroll_help(delta);
        true
    }

    /// The help renderer clamps `scroll` to the real (wrapped) line count on every draw.
    pub(super) fn scroll_help(&mut self, delta: isize) {
        if let Some(Overlay::Help { scroll }) = &mut self.overlay {
            *scroll = (*scroll as isize).saturating_add(delta).clamp(0, u16::MAX as isize) as u16;
        }
    }

    /// Enter plays now, Tab / ctrl+a enqueue; alt+Enter plays next, alt+a enqueues every result,
    /// alt+f favorites and alt+p adds the result to a playlist.
    pub(super) fn search_key(&mut self, key: &KeyEvent, ctrl: bool) -> bool {
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        match key.code {
            KeyCode::Esc => self.overlay = None,
            KeyCode::Enter if alt => {
                if let Some(id) = self.search_selected() {
                    self.queue.insert_next(&[id]);
                    let what = self.describe(&[id]);
                    self.flash(format!("next: {what}"), MsgKind::Info);
                    self.move_in(ListTarget::SearchResults, 1);
                }
            }
            KeyCode::Enter => self.search_play(),
            KeyCode::Tab => self.search_enqueue(),
            KeyCode::Char('a') if ctrl => self.search_enqueue(),
            KeyCode::Char('a') if alt => {
                if let Some(Overlay::Search { results, .. }) = &self.overlay {
                    let ids = results.iter().map(|h| h.id).collect();
                    self.enqueue(ids, false);
                }
            }
            KeyCode::Char('f') if alt => {
                if let Some(id) = self.search_selected() {
                    self.toggle_favorites(&[id]);
                }
            }
            KeyCode::Char('p') if alt => {
                let tracks = self.search_selected().into_iter().collect();
                self.open_picker(tracks);
            }
            KeyCode::Up => self.move_in(ListTarget::SearchResults, -1),
            KeyCode::Char('p') if ctrl => self.move_in(ListTarget::SearchResults, -1),
            KeyCode::Down => self.move_in(ListTarget::SearchResults, 1),
            KeyCode::Char('n') if ctrl => self.move_in(ListTarget::SearchResults, 1),
            KeyCode::PageUp => self.move_in(ListTarget::SearchResults, -self.page(ListTarget::SearchResults)),
            KeyCode::PageDown => self.move_in(ListTarget::SearchResults, self.page(ListTarget::SearchResults)),
            _ => return self.edit_overlay_input(key),
        }
        true
    }

    pub(super) fn command_key(&mut self, key: &KeyEvent, ctrl: bool) -> bool {
        let empty = matches!(&self.overlay, Some(Overlay::Command { input, .. }) if input.text.is_empty());
        match key.code {
            KeyCode::Esc => self.overlay = None,
            KeyCode::Backspace if empty => self.overlay = None,
            KeyCode::Enter => self.run_command_input(),
            KeyCode::Tab => self.cycle_completion(false),
            KeyCode::BackTab => self.cycle_completion(true),
            KeyCode::Up => self.history_step(true),
            KeyCode::Char('p') if ctrl => self.history_step(true),
            KeyCode::Down => self.history_step(false),
            KeyCode::Char('n') if ctrl => self.history_step(false),
            _ => return self.edit_overlay_input(key),
        }
        true
    }

    pub(super) fn prompt_key(&mut self, key: &KeyEvent) -> bool {
        match key.code {
            KeyCode::Esc => self.overlay = None,
            KeyCode::Enter => self.submit_prompt(),
            _ => return self.edit_overlay_input(key),
        }
        true
    }

    /// Tab / ↓ and shift+Tab / ↑ move between fields, Enter saves, Esc cancels.
    pub(super) fn tags_key(&mut self, key: &KeyEvent) -> bool {
        let Some(Overlay::Tags(form)) = &mut self.overlay else { return false };
        let n = form.inputs.len();
        match key.code {
            KeyCode::Esc => self.overlay = None,
            KeyCode::Enter => self.save_tag_form(),
            KeyCode::Tab | KeyCode::Down => form.focus = (form.focus + 1) % n,
            KeyCode::BackTab | KeyCode::Up => form.focus = (form.focus + n - 1) % n,
            _ => return self.edit_overlay_input(key),
        }
        true
    }

    /// ↑ ↓ pick a track, Enter plays it, Esc (or the key that opened the popup) closes it.
    pub(super) fn peek_key(&mut self, key: &KeyEvent, action: Option<Action>) -> bool {
        let upcoming = self.queue.up_next(self.queue.len());
        let Some(Overlay::UpNext { selected }) = &mut self.overlay else { return false };
        match (key.code, action) {
            (KeyCode::Esc, _) | (_, Some(Action::Back | Action::Quit | Action::QueuePeek)) => self.overlay = None,
            (KeyCode::Up, _) | (_, Some(Action::Up)) => *selected = selected.saturating_sub(1),
            (KeyCode::Down, _) | (_, Some(Action::Down)) => *selected = (*selected + 1).min(upcoming.len().saturating_sub(1)),
            (KeyCode::Enter, _) | (_, Some(Action::Select)) => {
                let pick = upcoming.get(*selected).copied();
                self.overlay = None;
                if let Some(i) = pick {
                    self.queue.jump(i);
                    self.note_skip();
                    self.play_queue_current(Duration::ZERO, false);
                }
            }
            _ => return false,
        }
        true
    }

    /// y / Enter confirms, n / Esc cancels; every other key is swallowed.
    pub(super) fn confirm_key(&mut self, key: &KeyEvent) -> bool {
        match key.code {
            KeyCode::Char('y' | 'Y') | KeyCode::Enter => {
                if let Some(Overlay::Confirm { action, .. }) = self.overlay.take() {
                    self.confirm(action);
                }
            }
            KeyCode::Char('n' | 'N') | KeyCode::Esc => self.overlay = None,
            _ => {}
        }
        true
    }

    pub(super) fn pick_key(&mut self, key: &KeyEvent, action: Option<Action>) -> bool {
        let page = self.page(ListTarget::PickPlaylist);
        match (key.code, action) {
            (KeyCode::Esc, _) | (_, Some(Action::Back | Action::Quit)) => self.overlay = None,
            (KeyCode::Enter, _) | (_, Some(Action::Select)) => self.pick_playlist(),
            (KeyCode::Up, _) => self.move_in(ListTarget::PickPlaylist, -1),
            (KeyCode::Down, _) => self.move_in(ListTarget::PickPlaylist, 1),
            (_, Some(a @ (Action::Up | Action::Down | Action::PageUp | Action::PageDown | Action::Top | Action::Bottom))) => {
                self.move_in(ListTarget::PickPlaylist, nav_delta(a, page))
            }
            _ => return false,
        }
        true
    }

    /// Text editing for the overlay's input; refreshes results/completions when the text changes.
    pub(super) fn edit_overlay_input(&mut self, key: &KeyEvent) -> bool {
        let Some(input) = self.overlay.as_mut().and_then(Overlay::input_mut) else { return false };
        let before = input.text.clone();
        if !input.handle_key(key) {
            return false;
        }
        if input.text != before {
            self.refresh_overlay();
        }
        true
    }

    /// Recompute what depends on the overlay's text: search results, command completions.
    pub(super) fn refresh_overlay(&mut self) {
        let text = match &mut self.overlay {
            Some(Overlay::Search { input, results, state }) => {
                *results = self.searcher.search(&self.lib, &input.text, SEARCH_LIMIT);
                state.select((!results.is_empty()).then_some(0));
                return;
            }
            Some(Overlay::Command { input, .. }) => input.text.clone(),
            _ => return,
        };
        let fresh = self.completions_for(&text);
        if let Some(Overlay::Command { completions, selected, history_pos, .. }) = &mut self.overlay {
            *completions = fresh;
            *selected = None;
            *history_pos = None;
        }
    }

    pub(super) fn handle_mouse(&mut self, m: MouseEvent) {
        let pos = Position::new(m.column, m.row);
        let dir = match m.kind {
            MouseEventKind::ScrollUp => -1,
            MouseEventKind::ScrollDown => 1,
            _ => 0,
        };
        if let MouseEventKind::Up(_) = m.kind {
            self.drag = None;
        }
        if self.overlay.is_some() {
            let inside = self.hit.overlay.is_none_or(|r| r.contains(pos));
            match m.kind {
                MouseEventKind::Down(MouseButton::Left) if inside => {
                    // the Up next popup's names (its links come last, over whatever is under it)
                    let up_next = matches!(self.overlay, Some(Overlay::UpNext { .. }));
                    match self.hit.links.iter().rev().find(|(r, _)| r.contains(pos)) {
                        Some(&(_, link)) if up_next => self.follow_link(link),
                        _ => self.click_list(pos),
                    }
                }
                MouseEventKind::Down(_) if !inside => self.overlay = None,
                MouseEventKind::ScrollUp | MouseEventKind::ScrollDown if inside => {
                    if matches!(self.overlay, Some(Overlay::Help { .. })) {
                        self.scroll_help(dir * WHEEL_LINES);
                    } else if let Some((target, _)) = self.list_at(pos) {
                        self.move_in(target, dir);
                    }
                }
                _ => {}
            }
            return;
        }
        match m.kind {
            MouseEventKind::Down(MouseButton::Left) => self.click(pos),
            MouseEventKind::Drag(MouseButton::Left) => self.drag_to(pos),
            MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => self.wheel(pos, dir),
            _ => {}
        }
    }

    pub(super) fn click(&mut self, pos: Position) {
        if let Some(&(_, tab)) = self.hit.tabs.iter().find(|(r, _)| r.contains(pos)) {
            self.set_tab(tab);
        } else if let Some(&(_, action)) = self.hit.buttons.iter().find(|(r, _)| r.contains(pos)) {
            self.handle_action(action);
        } else if self.hit.progress.is_some_and(|r| r.contains(pos)) {
            self.drag = Some(Drag::Progress);
            self.drag_to(pos);
        } else if self.hit.volume.is_some_and(|r| r.contains(pos)) {
            self.drag = Some(Drag::Volume);
            self.drag_to(pos);
        } else if let Some(&(_, i)) = self.hit.eq_sliders.iter().find(|(r, _)| r.contains(pos)) {
            self.drag = Some(Drag::Eq(i));
            self.drag_to(pos);
        } else if self.hit.lyrics.is_some_and(|r| r.contains(pos)) {
            // back to following the song
            self.lyrics_manual = None;
            self.lyrics_scroll = 0;
        } else if let Some(&(_, link)) = self.hit.links.iter().rev().find(|(r, _)| r.contains(pos)) {
            self.follow_link(link);
        } else if self.hit.bar.contains(pos) {
            // the rest of the player bar opens and closes Now Playing
            self.toggle_now_playing();
        } else {
            self.click_list(pos);
        }
    }

    /// Continue a press on the progress bar, volume or an EQ slider (x/y clamped to the widget).
    pub(super) fn drag_to(&mut self, pos: Position) {
        match self.drag {
            Some(Drag::Progress) => {
                if let Some(r) = self.hit.progress {
                    let x = pos.x.clamp(r.x, r.right().saturating_sub(1)) - r.x;
                    let _ = self.seek(SeekTarget::Percent(x as f32 * 100.0 / r.width.max(1) as f32));
                }
            }
            Some(Drag::Volume) => {
                if let Some(r) = self.hit.volume {
                    let x = pos.x.clamp(r.x, r.right().saturating_sub(1)) - r.x;
                    let frac = x as f32 / r.width.saturating_sub(1).max(1) as f32;
                    let reply = self.set_volume(Level::Set(frac * max_volume(&self.cfg) as f32));
                    self.flash(reply, MsgKind::Info);
                }
            }
            Some(Drag::Eq(i)) => {
                if let Some(&(r, _)) = self.hit.eq_sliders.iter().find(|(_, j)| *j == i) {
                    let y = pos.y.clamp(r.y, r.bottom().saturating_sub(1)) - r.y;
                    let db = EQ_MAX_DB - 2.0 * EQ_MAX_DB * y as f32 / r.height.saturating_sub(1).max(1) as f32;
                    self.eq_view.selected = i;
                    self.eq_set(i, (db * 2.0).round() / 2.0);
                }
            }
            None => {}
        }
    }

    pub(super) fn wheel(&mut self, pos: Position, dir: isize) {
        let up = dir < 0;
        if self.hit.tabs.iter().any(|(r, _)| r.contains(pos)) {
            self.step_tab(if up { -1 } else { 1 });
        } else if self.hit.volume.is_some_and(|r| r.contains(pos)) {
            let step = self.cfg.playback.volume_step as f32;
            self.run(Command::Volume(if up { Level::Up(step) } else { Level::Down(step) }));
        } else if self.hit.progress.is_some_and(|r| r.contains(pos)) {
            let d = Duration::from_secs(self.cfg.playback.seek_step_secs as u64);
            self.run_quiet(Command::Seek(if up { SeekTarget::Forward(d) } else { SeekTarget::Backward(d) }));
        } else if let Some(&(_, i)) = self.hit.eq_sliders.iter().find(|(r, _)| r.contains(pos)) {
            self.eq_view.selected = i;
            self.eq_nudge(i, if up { 1.0 } else { -1.0 });
        } else if self.hit.lyrics.is_some_and(|r| r.contains(pos)) {
            self.scroll_lyrics(dir * WHEEL_LINES);
        } else if let Some((target, _)) = self.list_at(pos) {
            self.move_in(target, dir);
        }
    }

    /// The topmost list under `pos` (overlay lists while an overlay is open) and the item there.
    pub(super) fn list_at(&self, pos: Position) -> Option<(ListTarget, Option<usize>)> {
        let overlay = self.overlay.is_some();
        self.hit.lists.iter().rev().filter(|l| l.target.in_overlay() == overlay).find(|l| l.area.contains(pos)).map(|l| {
            let i = l.offset + ((pos.y - l.area.y) / l.rows.max(1)) as usize;
            (l.target, (i < l.len).then_some(i))
        })
    }

    /// Click in a list: focus it and select the row; a second click on the same row activates it.
    pub(super) fn click_list(&mut self, pos: Position) {
        let Some((target, item)) = self.list_at(pos) else { return };
        self.focus(target);
        let Some(i) = item else { return };
        self.select_row(target, i);
        let now = Instant::now();
        let double = self.last_click.is_some_and(|(at, t, j)| t == target && j == i && now.duration_since(at) <= DOUBLE_CLICK);
        self.last_click = if double { None } else { Some((now, target, i)) };
        if double {
            match target {
                ListTarget::SearchResults => self.search_play(),
                ListTarget::PickPlaylist => self.pick_playlist(),
                ListTarget::Completions => self.run_command_input(),
                _ => self.select(),
            }
        }
    }
}
