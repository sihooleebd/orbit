//! Commands: the `:` language (also over IPC and key bindings), carried out against the app.

use super::*;

impl App {
    pub(super) fn serve_ipc(&mut self) {
        let Some(requests) = self.ipc.as_mut().map(|s| s.poll()) else { return };
        for req in requests {
            let reply = match command::parse(&req.line) {
                // a remote `help` lists the commands instead of opening the help screen
                Ok(Command::Help) => command::COMMANDS.iter().map(|(usage, desc)| format!("{usage:<44} {desc}")).collect::<Vec<_>>().join("\n"),
                Ok(cmd) => self.exec(cmd).unwrap_or_else(|e| format!("error: {e}")),
                Err(e) => format!("error: {e}"),
            };
            req.reply(&reply);
        }
    }

    /// Run a command (palette, key binding, IPC). Ok(reply) is shown/sent; Err(message) is an error.
    pub fn exec(&mut self, cmd: Command) -> Result<String, String> {
        self.dirty = true;
        match cmd {
            Command::Play(None) | Command::Toggle => match (self.play_state(), &cmd) {
                (PlayState::Paused, _) => {
                    self.engine_do(Engine::resume);
                    Ok(self.playing_reply())
                }
                (PlayState::Playing, Command::Toggle) => {
                    self.engine_do(Engine::pause);
                    Ok("paused".into())
                }
                (PlayState::Playing, _) => Ok(self.playing_reply()),
                (PlayState::Stopped, _) => self.start_playback(),
            },
            Command::Play(Some(what)) => self.play_target(&what),
            Command::Pause => {
                if self.play_state() == PlayState::Stopped {
                    return Err("nothing playing".into());
                }
                self.engine_do(Engine::pause);
                Ok("paused".into())
            }
            Command::Stop => {
                self.stop_playback();
                Ok("stopped".into())
            }
            Command::Next => self.skip_next(),
            Command::Prev => self.skip_prev(),
            Command::Seek(target) => self.seek(target),
            Command::Volume(level) => Ok(self.set_volume(level)),
            Command::Mute(on) => {
                self.muted = on.unwrap_or(!self.muted);
                self.push_volume();
                Ok(if self.muted { "muted".into() } else { format!("unmuted, volume {}%", self.volume) })
            }
            Command::Speed(level) => self.set_speed(level),
            Command::Shuffle(on) => {
                let on = on.unwrap_or(!self.queue.shuffle);
                self.queue.set_shuffle(on);
                self.apply_engine_settings(); // replaygain "auto" follows shuffle
                Ok(format!("shuffle {}", on_off(on)))
            }
            Command::Repeat(mode) => {
                self.queue.repeat = mode.unwrap_or(self.queue.repeat.next());
                Ok(format!("repeat {}", self.queue.repeat.label()))
            }
            Command::StopAfter(on) => {
                self.queue.stop_after_current = on.unwrap_or(!self.queue.stop_after_current);
                Ok(format!("stop after current {}", on_off(self.queue.stop_after_current)))
            }
            Command::Sleep(arg) => self.set_sleep(arg),
            Command::Loop(arg) => self.set_loop(arg),
            Command::Eq(arg) => self.eq_command(arg),
            Command::Theme(name) => self.set_theme(name),
            Command::Vis(mode) => {
                self.vis_mode = mode.unwrap_or(self.vis_mode.next());
                Ok(format!("visualizer {}", self.vis_mode.label()))
            }
            Command::Sort(key, desc) => {
                let desc = desc.unwrap_or(self.library_view.sort_desc);
                self.set_sort(key, desc);
                Ok(format!("sort {}{}", key.label(), if desc { " (desc)" } else { "" }))
            }
            Command::View(mode) => {
                self.set_browse_mode(mode);
                Ok(format!("view {}", mode.label().to_lowercase()))
            }
            Command::Goto(tab) => {
                self.set_tab(tab);
                Ok(String::new())
            }
            Command::GotoEq => {
                self.open_eq();
                Ok(String::new())
            }
            Command::Add(paths) => self.enqueue_paths(&paths),
            Command::Clear => {
                self.queue.clear();
                self.stop_playback();
                Ok("queue cleared".into())
            }
            Command::Save(name) => self.save_queue_as(&name),
            Command::Load(name) => self.load_playlist(&name),
            Command::PlaylistNew(name) => self.create_playlist(&name, &[]),
            Command::PlaylistDelete(name) => {
                let idx = self.find_playlist(&name)?;
                self.delete_playlist(idx)
            }
            Command::PlaylistRename(old, new) => {
                let idx = self.find_playlist(&old)?;
                self.rename_playlist(idx, &new)
            }
            Command::Search(text) => {
                self.open_search(&text);
                Ok(String::new())
            }
            Command::Rescan => {
                if self.scan.is_some() && !self.scan_quiet {
                    return Err("already scanning".into());
                }
                self.rescan(false);
                Ok("rescanning…".into())
            }
            Command::Radio(rule) => {
                if let Some(rule) = rule {
                    if rule != RadioLanguage::Any && !self.cfg.lyrics.online {
                        return Err("the language radio tells languages by lyrics: set online = true under [lyrics]".into());
                    }
                    self.state.session.radio_language = rule;
                    self.state_dirty = true;
                }
                let seeds = self.engine.as_ref().and_then(Engine::current).into_iter().collect();
                self.start_radio(seeds)
            }
            Command::Download(url, folder) => self.start_download(&url, folder),
            Command::LyricsOffset(level) => self.set_lyrics_offset(level),
            Command::Favorite(on) => {
                let Some((path, title)) = self.now_playing().map(|t| (t.path.clone(), t.title.clone())) else {
                    return Err("nothing playing".into());
                };
                let on = on.unwrap_or(!self.state.is_favorite(&path));
                self.state.set_favorite(&path, on);
                self.favorites_changed();
                Ok(if on { format!("{} {title}", self.icons.favorite) } else { format!("unfavorited {title}") })
            }
            Command::Status(format) => Ok(self.status(format.as_deref())),
            Command::ReloadConfig => self.reload_config().map(|(msg, _)| msg),
            Command::Help => {
                self.overlay = Some(Overlay::Help { scroll: 0 });
                Ok(String::new())
            }
            Command::Quit => {
                self.should_quit = true;
                Ok(String::new())
            }
        }
    }

    pub(super) fn engine_do(&mut self, f: fn(&mut Engine)) {
        if let Some(e) = self.engine.as_mut() {
            f(e);
        }
    }

    pub(super) fn playing_reply(&self) -> String {
        self.now_playing().map_or_else(|| "stopped".into(), |t| format!("playing {} - {}", t.title, t.artist))
    }

    /// "Title - Artist" for one track, "N tracks" otherwise.
    pub(super) fn describe(&self, ids: &[TrackId]) -> String {
        match ids {
            [id] => self.lib.get(*id).map_or_else(|| "1 track".into(), |t| format!("{} - {}", t.title, t.artist)),
            _ => format!("{} tracks", ids.len()),
        }
    }

    /// `play <x>`: an existing file/folder replaces the queue; otherwise play the best search match.
    pub(super) fn play_target(&mut self, what: &str) -> Result<String, String> {
        self.need_engine()?;
        let path = absolute(config::expand_tilde(what));
        if path.exists() {
            let ids = self.lib.add_paths(std::slice::from_ref(&path), &self.cfg.library);
            if ids.is_empty() {
                return Err(format!("no playable files in {what}"));
            }
            self.library_changed();
            let what = self.describe(&ids);
            self.replace_queue_and_play(ids);
            if self.play_state() == PlayState::Stopped {
                return Err(format!("couldn't play {what}"));
            }
            return Ok(format!("playing {what}"));
        }
        let hit = self.searcher.search(&self.lib, what, 1).into_iter().next();
        let id = hit.map(|h| h.id).ok_or_else(|| format!("no match for \"{what}\""))?;
        self.play_now(&[id]);
        Ok(self.playing_reply())
    }

    pub(super) fn enqueue_paths(&mut self, paths: &[String]) -> Result<String, String> {
        let (found, missing): (Vec<PathBuf>, Vec<PathBuf>) =
            paths.iter().map(|p| absolute(config::expand_tilde(p))).partition(|p| p.exists());
        let ids = self.lib.add_paths(&found, &self.cfg.library);
        if ids.is_empty() {
            return Err(match missing.first() {
                Some(p) => format!("no such file or folder: {}", p.display()),
                None => "no playable files found".into(),
            });
        }
        self.library_changed();
        self.queue.push(&ids);
        Ok(format!("added {}", self.describe(&ids)))
    }

    pub(super) fn set_theme(&mut self, name: Option<String>) -> Result<String, String> {
        let names = theme::names();
        let name = match name.map(|n| n.trim().to_string()) {
            Some(n) if theme::builtin(&n.to_lowercase()).is_some() => n.to_lowercase(),
            Some(n) if n.eq_ignore_ascii_case(&self.cfg.ui.theme) => self.cfg.ui.theme.clone(),
            Some(n) => return Err(format!("unknown theme \"{n}\" ({})", names.join(", "))),
            None => {
                let i = names.iter().position(|n| *n == self.theme.name).map_or(0, |i| i + 1);
                names.get(i % names.len().max(1)).map_or_else(|| self.cfg.ui.theme.clone(), |n| n.to_string())
            }
        };
        let (theme, warnings) = Theme::from_config(&name, &self.cfg.colors);
        self.theme = theme;
        self.refresh_accent();
        self.theme_override = Some(name.clone());
        self.state_dirty = true;
        Ok(match warnings.first() {
            Some(w) => format!("theme {name} ({w})"),
            None => format!("theme {name}"),
        })
    }

    pub(super) fn status(&self, format: Option<&str>) -> String {
        let track = self.now_playing();
        match (format, track) {
            (None, None) => format!("stopped, volume {}%", self.volume),
            (format, track) => notify::format(format.unwrap_or(DEFAULT_STATUS), track, &self.status_extras()),
        }
    }

    /// Placeholder values for status / title / notification formats.
    pub(super) fn status_extras(&self) -> Vec<(&'static str, String)> {
        let state = self.play_state();
        let (pos, dur) = (self.position(), self.duration().unwrap_or_default());
        let (label, icon) = match state {
            PlayState::Playing => ("playing", self.icons.play),
            PlayState::Paused => ("paused", self.icons.pause),
            PlayState::Stopped => ("stopped", self.icons.stop),
        };
        let mut extras = vec![
            ("state", label.to_string()),
            ("icon", icon.to_string()),
            ("position", fmt_duration(pos)),
            ("remaining", fmt_duration(dur.saturating_sub(pos))),
            ("duration", fmt_duration(dur)),
            ("volume", self.volume.to_string()),
            ("muted", on_off(self.muted).to_string()),
            ("speed", format!("{:.2}", self.speed)),
            ("shuffle", on_off(self.queue.shuffle).to_string()),
            ("repeat", self.queue.repeat.label().to_string()),
            ("queue", format!("{}/{}", self.queue.current.map_or(0, |c| c + 1), self.queue.len())),
        ];
        if self.now_playing().is_none() {
            for key in ["title", "artist", "album", "album_artist", "year", "genre", "track", "file"] {
                extras.push((key, String::new()));
            }
        }
        extras
    }

    /// Re-read the config file and apply it live. Ok((reply, had_warnings)).
    pub(super) fn reload_config(&mut self) -> Result<(String, bool), String> {
        let (new, mut warnings) = Config::load_with_warnings(&self.paths.config_file).map_err(|e| e.to_string())?;
        let old = std::mem::replace(&mut self.cfg, new);
        let theme_name = if self.cfg.ui.theme != old.ui.theme {
            self.theme_override = None;
            self.cfg.ui.theme.clone()
        } else {
            self.theme.name.clone()
        };
        let (theme, w) = Theme::from_config(&theme_name, &self.cfg.colors);
        self.theme = theme;
        warnings.extend(w);
        let (keymap, w) = Keymap::new(&self.cfg.keys);
        self.keymap = keymap;
        warnings.extend(w);
        warnings.dedup();
        let mut seen = std::collections::HashSet::new();
        warnings.retain(|w| seen.insert(w.clone()));
        self.icons = theme::icons(self.cfg.ui.icons);
        // runtime toggles follow the config only where the config itself changed
        let (ui, old_ui) = (&self.cfg.ui, &old.ui);
        if ui.compact != old_ui.compact {
            self.compact = ui.compact;
        }
        if ui.show_art != old_ui.show_art {
            self.show_art = ui.show_art;
        }
        if ui.show_lyrics != old_ui.show_lyrics {
            self.show_lyrics = ui.show_lyrics;
        }
        if ui.mini_visualizer != old_ui.mini_visualizer {
            self.mini_vis = ui.mini_visualizer;
        }
        if ui.time_display != old_ui.time_display {
            self.time_remaining = ui.time_display == TimeDisplay::Remaining;
        }
        if self.cfg.visualizer.mode != old.visualizer.mode {
            self.vis_mode = self.cfg.visualizer.mode;
        }
        if self.cfg.eq != old.eq {
            self.eq = config_eq(&self.cfg);
        }
        let (sort, desc, mode) = (self.cfg.ui.sort, self.cfg.ui.sort_desc, self.cfg.ui.browse_mode);
        if (sort, desc) != (old.ui.sort, old.ui.sort_desc) {
            self.set_sort(sort, desc);
        }
        if mode != old.ui.browse_mode {
            self.set_browse_mode(mode);
        }
        self.volume = self.volume.min(max_volume(&self.cfg));
        if let Some(track) = self.now_playing().cloned() {
            self.lyrics_offset_ms = self.effective_lyrics_offset(&track);
        }
        self.refresh_accent();
        self.apply_engine_settings();
        if self.cfg.ipc != old.ipc {
            // drop the old server first: that removes its socket so the new one can bind
            self.ipc = None;
            self.ipc = bind_ipc(&self.cfg, &self.paths).unwrap_or_else(|e| {
                warnings.push(e);
                None
            });
        }
        if self.cfg.library != old.library {
            self.rescan(false);
        }
        self.start_languages(); // lyrics online may have been turned on
        let reply = match warnings.as_slice() {
            [] => "config reloaded".to_string(),
            [w] => format!("config reloaded, {w}"),
            [w, rest @ ..] => format!("config reloaded, {w} (+{} more)", rest.len()),
        };
        Ok((reply, !warnings.is_empty()))
    }
}
