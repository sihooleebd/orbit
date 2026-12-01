//! The Settings tab: what each setting shows and changing it. A change is written to config.toml
//! and the config reloaded; the settings orbit also keeps per session (the compact layout, the
//! theme, the sort …) show and take effect at once.

use toml::Value as V;

use super::*;
use crate::keymap::Key;
use crate::settings::{self as catalog, Control, Item, PageId, Setting, Unit};

impl App {
    pub fn settings_page(&self) -> PageId {
        let pages = catalog::pages();
        pages[self.settings_view.pages.selected().unwrap_or(0).min(pages.len() - 1)]
    }

    pub fn settings_items(&self) -> Vec<Item> {
        catalog::items(self.settings_page())
    }

    fn settings_item(&self) -> Option<Item> {
        self.settings_view.items.selected().and_then(|i| self.settings_items().get(i).copied())
    }

    /// What a setting shows: what's in effect for the ones that also change per session, else the
    /// config's value. `cfg` is `self.cfg` as TOML (`catalog::defaults` shape).
    pub fn setting_value(&self, cfg: &toml::Table, s: &Setting) -> V {
        let lv = &self.library_view;
        let named = |v: Result<V, toml::ser::Error>| v.unwrap_or_else(|_| V::String(String::new()));
        match s.key {
            "ui.compact" => V::Boolean(self.compact),
            "ui.show_art" => V::Boolean(self.show_art),
            "ui.show_lyrics" => V::Boolean(self.show_lyrics),
            "ui.mini_visualizer" => V::Boolean(self.mini_vis),
            "ui.time_display" => V::String(if self.time_remaining { "remaining" } else { "elapsed" }.into()),
            "ui.theme" => V::String(self.theme.name.clone()),
            "ui.sort" => named(V::try_from(lv.sort)),
            "ui.sort_desc" => V::Boolean(lv.sort_desc),
            "ui.browse_mode" => named(V::try_from(lv.mode)),
            "visualizer.mode" => named(V::try_from(self.vis_mode)),
            "ui.library_split" => V::Integer(catalog::split_share(&self.cfg.ui.library_split)),
            "ipc.socket" => V::String(self.cfg.ipc.socket.clone().unwrap_or_default()),
            key => catalog::lookup(cfg, key).cloned().unwrap_or(V::Boolean(false)),
        }
    }

    fn current(&self, s: &Setting) -> V {
        let cfg = toml::Table::try_from(&self.cfg).unwrap_or_default();
        self.setting_value(&cfg, s)
    }

    /// Enter: flip a switch or step a choice; a slider, text or list asks for a value, a color too,
    /// and a key waits for the key to bind.
    pub(super) fn settings_select(&mut self) {
        if self.settings_view.pane == SetPane::Pages {
            self.settings_view.pane = SetPane::Items;
            return;
        }
        match self.settings_item() {
            Some(Item::Option(s)) => match s.control {
                Control::Toggle | Control::Choice(_) | Control::Theme => {
                    self.settings_adjust(1);
                }
                Control::Slider { min, max, unit, zero, .. } => {
                    let v = catalog::number(&self.current(s));
                    let scale = if unit == Unit::Fraction { 100.0 } else { 1.0 };
                    let title = format!("{}, {} to {}", s.label, catalog::format(min, unit, None), catalog::format(max, unit, None));
                    let title = match zero {
                        Some(z) => format!("{title} (0 = {z})"),
                        None => title,
                    };
                    self.open_prompt(&title, &catalog::format(v * scale, Unit::Plain, None), PromptPurpose::Setting(s.key));
                }
                Control::Text => {
                    let v = catalog::shown(s, &self.current(s));
                    self.open_prompt(s.label, &v, PromptPurpose::Setting(s.key));
                }
                Control::List => {
                    let v = catalog::shown(s, &self.current(s));
                    self.open_prompt(&format!("{}, separated by commas", s.label), &v, PromptPurpose::Setting(s.key));
                }
            },
            Some(Item::Color(slot)) => {
                let now = self.cfg.colors.get(slot).cloned().unwrap_or_default();
                let title = format!("{} color (#rrggbb, rgb(r, g, b), a name or 0-255; empty = the theme's)", catalog::color_label(slot));
                self.open_prompt(&title, &now, PromptPurpose::Color(slot));
            }
            Some(Item::Key(a)) => self.overlay = Some(Overlay::BindKey(a)),
            None => {}
        }
    }

    /// Left/Right on a switch, slider or choice. False for the rest (Left then goes back a pane).
    pub(super) fn settings_adjust(&mut self, delta: i32) -> bool {
        let Some(Item::Option(s)) = self.settings_item() else { return false };
        let cur = self.current(s);
        let new = match s.control {
            Control::Toggle => V::Boolean(!cur.as_bool().unwrap_or(false)),
            Control::Slider { min, max, step, .. } => {
                let v = catalog::number(&cur);
                let next = catalog::step(v, min, max, step, f64::from(delta));
                if next == v {
                    return true;
                }
                catalog::typed(s.key, next)
            }
            Control::Choice(choices) => {
                let values: Vec<&str> = choices.iter().map(|c| c.0).collect();
                let next = cycle(&values, &catalog::raw(&cur), delta);
                match cur {
                    V::Integer(_) => V::Integer(next.parse().unwrap_or(0)),
                    _ => V::String(next.to_string()),
                }
            }
            Control::Theme => V::String(cycle(&theme::names(), &catalog::raw(&cur), delta).to_string()),
            Control::Text | Control::List => return false,
        };
        self.change_setting(s, Some(new));
        true
    }

    /// The remove key: back to the default, written out on the option's own line (removing the
    /// line would take the comment above it along).
    pub(super) fn settings_reset(&mut self) {
        match self.settings_item() {
            Some(Item::Option(s)) => {
                let default = catalog::default_value(&catalog::defaults(), s);
                self.change_setting(s, Some(default));
            }
            Some(Item::Color(slot)) => self.change_color(slot, None),
            Some(Item::Key(a)) => self.change_keys(format!("{}: default keys", a.description()), |d| catalog::reset_keys(d, a)),
            None => {}
        }
    }

    /// Enter in a setting's or a color's prompt. It stays open when the value doesn't fit.
    pub(super) fn submit_setting(&mut self, purpose: PromptPurpose, text: &str) {
        let text = text.trim();
        match purpose {
            PromptPurpose::Setting(key) => {
                let Some(s) = catalog::find(key) else { return };
                let value = match s.control {
                    Control::Slider { min, max, step, unit, .. } => {
                        let n = text.trim_end_matches(|c: char| !c.is_ascii_digit() && c != '.').trim();
                        let Ok(n) = n.parse::<f64>() else {
                            self.flash(format!("{}: type a number", s.label), MsgKind::Warn);
                            return;
                        };
                        let n = if unit == Unit::Fraction { n / 100.0 } else { n };
                        catalog::typed(s.key, catalog::snap(n, min, max, step))
                    }
                    Control::List => V::Array(text.split(',').map(str::trim).filter(|t| !t.is_empty()).map(|t| V::String(t.into())).collect()),
                    _ => V::String(text.to_string()),
                };
                self.overlay = None;
                self.change_setting(s, Some(value));
            }
            PromptPurpose::Color(slot) => {
                let color = (!text.is_empty()).then(|| text.to_string());
                if let Some(c) = &color {
                    let one = std::collections::BTreeMap::from([(slot.to_string(), c.clone())]);
                    if let Some(w) = Theme::from_config(&self.theme.name, &one).1.into_iter().next() {
                        self.flash(w, MsgKind::Warn);
                        return;
                    }
                }
                self.overlay = None;
                self.change_color(slot, color);
            }
            _ => {}
        }
    }

    /// A key press while a key is being bound: esc cancels, backspace unbinds the action's keys,
    /// anything else becomes one of its keys.
    pub(super) fn bind_key_key(&mut self, key: &KeyEvent) -> bool {
        let Some(Overlay::BindKey(a)) = self.overlay else { return false };
        if matches!(key.code, KeyCode::Modifier(_)) {
            return true;
        }
        self.overlay = None;
        match key.code {
            KeyCode::Esc => {}
            KeyCode::Backspace => {
                let km = self.keymap.clone();
                self.change_keys(format!("{}: no keys", a.description()), |d| catalog::unbind(d, a, &km));
            }
            _ => {
                let k = Key::from_event(key);
                let was = match self.keymap.binding(&k) {
                    Some(Binding::Action(b)) if *b != a => format!(" (was {})", b.description().to_lowercase()),
                    Some(Binding::Command(c)) => format!(" (was :{c})"),
                    _ => String::new(),
                };
                self.change_keys(format!("{} {}{was}", k.display(), a.description().to_lowercase()), |d| catalog::bind(d, k, a));
            }
        }
        true
    }

    fn change_setting(&mut self, s: &Setting, value: Option<V>) {
        let value = match (s.key, value) {
            ("ui.library_split", Some(V::Integer(b))) => Some(V::Array(vec![V::Integer(b), V::Integer(100 - b)])),
            ("ipc.socket", Some(V::String(t))) if t.is_empty() => None,
            (_, v) => v,
        };
        match catalog::write(&self.paths.config_file, s.key, value).and_then(|()| self.reload_config()) {
            Ok((msg, true)) => {
                self.follow_setting(s.key);
                self.flash(msg, MsgKind::Warn);
            }
            Ok(_) => {
                self.follow_setting(s.key);
                let shown = catalog::shown(s, &self.current(s));
                self.flash(format!("{}: {shown}", s.label), MsgKind::Ok);
            }
            Err(e) => self.flash(e, MsgKind::Error),
        }
    }

    fn change_color(&mut self, slot: &'static str, color: Option<String>) {
        let what = format!("{}: {}", catalog::color_label(slot), color.as_deref().unwrap_or("the theme's"));
        self.save_and_reload(what, |d| catalog::set(d, &format!("colors.{slot}"), color.map(V::String)));
    }

    fn change_keys(&mut self, what: String, f: impl FnOnce(&mut toml_edit::DocumentMut) -> Result<(), String>) {
        self.save_and_reload(what, f);
    }

    fn save_and_reload(&mut self, what: String, f: impl FnOnce(&mut toml_edit::DocumentMut) -> Result<(), String>) {
        match catalog::edit(&self.paths.config_file, f).and_then(|()| self.reload_config()) {
            Ok((msg, true)) => self.flash(msg, MsgKind::Warn),
            Ok(_) => self.flash(what, MsgKind::Ok),
            Err(e) => self.flash(e, MsgKind::Error),
        }
    }

    /// The session follows a changed setting even where the config value didn't change (it was
    /// toggled away from it for the session).
    fn follow_setting(&mut self, key: &str) {
        let ui = &self.cfg.ui;
        let (sort, desc, mode) = (ui.sort, ui.sort_desc, ui.browse_mode);
        match key {
            "ui.compact" => self.compact = ui.compact,
            "ui.show_art" => self.show_art = ui.show_art,
            "ui.show_lyrics" => self.show_lyrics = ui.show_lyrics,
            "ui.mini_visualizer" => self.mini_vis = ui.mini_visualizer,
            "ui.time_display" => self.time_remaining = ui.time_display == TimeDisplay::Remaining,
            "visualizer.mode" => self.vis_mode = self.cfg.visualizer.mode,
            "ui.theme" => {
                self.theme = Theme::from_config(&ui.theme, &self.cfg.colors).0;
                self.theme_override = None;
                self.state_dirty = true;
                self.refresh_accent();
            }
            "ui.sort" | "ui.sort_desc" => self.set_sort(sort, desc),
            "ui.browse_mode" => self.set_browse_mode(mode),
            _ => {}
        }
    }
}

/// The value `delta` places from `cur` in `values`, wrapping (the first when `cur` isn't one).
fn cycle<'a>(values: &[&'a str], cur: &str, delta: i32) -> &'a str {
    let n = values.len() as i32;
    let i = values.iter().position(|v| *v == cur).map_or(0, |i| (i as i32 + delta).rem_euclid(n));
    values.get(i as usize).copied().unwrap_or_default()
}
