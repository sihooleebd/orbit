//! Settings tab: the pages on the left; on the right the page's settings, each with a control drawn
//! for its kind of value (a switch, a slider with its unit, a named choice with a preview of it,
//! swatches for colors, the bound keys), and what the selected one does underneath. A dot marks
//! what differs from the default.

use std::collections::BTreeMap;

use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::Span;
use ratatui::widgets::Widget;

use super::text::{home_relative, spans_width, truncate, truncate_spans, truncate_start, width, wrap};
use super::widgets::{self, Sel};
use crate::app::App;
use crate::keymap::{Action, Keymap};
use crate::settings::{self, Control, Item, PageId, Setting, Unit};
use crate::theme;
use crate::view::{Hit, ListHit, ListTarget, SetPane};

/// What a draw needs to know about values: the config as TOML, the defaults, the default keys.
struct Values {
    cfg: toml::Table,
    defaults: toml::Table,
    keys: Keymap,
}

impl Values {
    fn changed(&self, app: &App, item: Item) -> bool {
        match item {
            Item::Option(s) => app.setting_value(&self.cfg, s) != settings::default_value(&self.defaults, s),
            Item::Color(slot) => app.cfg.colors.contains_key(slot),
            Item::Key(a) => {
                let (mut now, mut was) = (app.keymap.keys_for(a), self.keys.keys_for(a));
                now.sort();
                was.sort();
                now != was
            }
        }
    }
}

pub fn draw(buf: &mut Buffer, app: &mut App, area: Rect, hit: &mut Hit) {
    let pane = app.settings_view.pane;
    let (pages, items) = if area.width < 60 {
        match pane {
            SetPane::Pages => (Some(area), None),
            SetPane::Items => (None, Some(area)),
        }
    } else {
        let w = (u32::from(area.width) * 22 / 100).clamp(22, 28) as u16;
        let gap = u16::from(widgets::borders(app).is_none());
        let [l, r] = Layout::horizontal([Constraint::Length(w), Constraint::Fill(1)]).spacing(gap).areas(area);
        (Some(l), Some(r))
    };
    let (pages, items) = match items {
        Some(r) => (pages, Some(super::dock_peek(app, r, hit))),
        None => (pages.map(|l| super::dock_peek(app, l, hit)), None),
    };
    let values = Values {
        cfg: toml::Table::try_from(&app.cfg).unwrap_or_default(),
        defaults: settings::defaults(),
        keys: Keymap::new(&BTreeMap::new()).0,
    };
    if let Some(rect) = pages {
        page_list(buf, app, rect, pane == SetPane::Pages, &values, hit);
    }
    match items {
        Some(rect) if app.settings_page() == PageId::Equalizer => super::eq::draw(buf, app, rect, pane == SetPane::Items, hit),
        Some(rect) => item_list(buf, app, rect, pane == SetPane::Items, &values, hit),
        None => {}
    }
}

fn page_list(buf: &mut Buffer, app: &mut App, rect: Rect, focused: bool, values: &Values, hit: &mut Hit) {
    let block = widgets::titles(widgets::panel(app, focused), vec![Span::raw(format!("{} Settings", app.icons.settings))], Vec::new(), rect.width);
    let inner = block.inner(rect);
    block.render(rect, buf);
    let pages = settings::pages();
    let len = pages.len();
    let st = &mut app.settings_view.pages;
    let selected = st.selected();
    let offset = widgets::scroll_offset(st.offset(), selected, len, inner.height as usize, 0);
    *st.offset_mut() = offset;
    let app = &*app;
    let body = widgets::list(buf, app, rect, inner, len, offset, focused, |buf, i, row| {
        let page = pages[i];
        let sel = Sel::of(selected == Some(i), focused);
        let changed = settings::items(page).into_iter().filter(|it| values.changed(app, *it)).count();
        let name = settings::page_name(page);
        let content = row.width.saturating_sub(2) as usize;
        // the key pages read as a second group: the category in the normal color, "keys" quieter
        let mut spans = match page {
            PageId::Keys(cat) => vec![Span::styled(cat, sel.main(app, Style::new().fg(app.theme.fg))), Span::styled(" keys", widgets::dim(app))],
            _ => vec![Span::styled(name, sel.main(app, Style::new().fg(app.theme.fg)))],
        };
        // how many settings differ from their defaults; for the equalizer, whether it's on
        let detail = match page {
            PageId::Equalizer if app.eq.enabled => Some(Span::styled("on", Style::new().fg(app.theme.ok))),
            _ if changed > 0 => Some(Span::styled(format!("•{changed}"), Style::new().fg(app.theme.accent2))),
            _ => None,
        };
        if let Some(d) = detail {
            let pad = content.saturating_sub(spans_width(&spans) + d.width());
            spans.push(Span::raw(" ".repeat(pad)));
            spans.push(d);
        }
        widgets::draw_row(buf, app, row, None, spans, sel);
    });
    hit.lists.push(ListHit { area: body, target: ListTarget::SetPages, offset, len, rows: 1 });
}

fn item_list(buf: &mut Buffer, app: &mut App, rect: Rect, focused: bool, values: &Values, hit: &mut Hit) {
    let page = app.settings_page();
    let items = app.settings_items();
    let path = home_relative(&app.paths.config_file);
    let right_w = (rect.width as usize).saturating_sub(width(&settings::page_name(page)) + 12);
    let right = if right_w >= 12 { vec![Span::styled(truncate_start(&path, right_w).into_owned(), widgets::dim(app))] } else { Vec::new() };
    let block = widgets::titles(widgets::panel(app, focused), vec![Span::raw(settings::page_name(page))], right, rect.width);
    let inner = block.inner(rect);
    block.render(rect, buf);
    let len = items.len();
    let selected = app.settings_view.items.selected();

    // what the selected setting does, under a rule at the bottom
    let about = selected.and_then(|i| items.get(i)).map(|it| about(app, *it, values)).unwrap_or_default();
    let text_w = inner.width.saturating_sub(4) as usize;
    let mut lines = if inner.height >= 8 && text_w >= 10 { wrap(&about, text_w) } else { Vec::new() };
    lines.truncate(3);
    let foot = if lines.is_empty() { 0 } else { lines.len() as u16 + 1 };
    let list_area = Rect { height: inner.height - foot, ..inner };

    let margin = app.cfg.ui.scroll_margin as usize;
    let st = &mut app.settings_view.items;
    let offset = widgets::scroll_offset(st.offset(), selected, len, list_area.height as usize, margin);
    *st.offset_mut() = offset;
    let app = &*app;
    // the controls make a column right after the page's longest label, not at the far edge, so
    // the eye doesn't travel across a wide terminal from a label to its value
    let longest = items.iter().map(|it| width(&label(*it))).max().unwrap_or(0).min(40);
    let body = widgets::list(buf, app, rect, list_area, len, offset, focused, |buf, i, row| {
        let item = items[i];
        let sel = Sel::of(selected == Some(i), focused);
        let content = row.width.saturating_sub(3) as usize;
        let (label_w, ctrl_w) = if content >= longest + 3 + 24 {
            (longest + 3, (content - longest - 3).min(38))
        } else {
            let ctrl_w = (content * 45 / 100).clamp(10.min(content), 40);
            (content.saturating_sub(ctrl_w + 1), ctrl_w)
        };
        let label = label(item);
        let marker = values.changed(app, item).then(|| Span::styled("•", Style::new().fg(app.theme.accent2)));
        let label = vec![Span::styled(truncate(&label, label_w).into_owned(), sel.main(app, Style::new().fg(app.theme.fg)))];
        widgets::draw_row(buf, app, row, marker, label, sel);
        let ctrl = truncate_spans(control(app, item, values, sel, ctrl_w), ctrl_w);
        let w = spans_width(&ctrl);
        let ctrl = if sel == Sel::Focused { on_selection(app, ctrl) } else { ctrl };
        // right-aligned in its column, so slider values and switches line up
        let x = row.x + 2 + (label_w + ctrl_w - w) as u16;
        widgets::line(buf, x, row.y, ctrl, w as u16);
    });
    hit.lists.push(ListHit { area: body, target: ListTarget::SetItems, offset, len, rows: 1 });

    if foot > 0 {
        let y = list_area.bottom();
        let w = inner.width as usize;
        buf.set_stringn(inner.x, y, "─".repeat(w), w, Style::new().fg(app.theme.border));
        for (k, l) in lines.into_iter().enumerate() {
            buf.set_stringn(inner.x + 2, y + 1 + k as u16, l, text_w, widgets::dim(app));
        }
    }
}

fn label(item: Item) -> String {
    match item {
        Item::Option(s) => s.label.to_string(),
        Item::Color(slot) => settings::color_label(slot).to_string(),
        Item::Key(a) => a.description().to_string(),
    }
}

/// On the focused selection the control takes the selection's text color, but swatches keep theirs.
fn on_selection<'a>(app: &App, spans: Vec<Span<'a>>) -> Vec<Span<'a>> {
    spans
        .into_iter()
        .map(|s| if s.content.starts_with('█') { s } else { s.style(Style::new().fg(app.theme.sel_fg).add_modifier(Modifier::BOLD)) })
        .collect()
}

fn control(app: &App, item: Item, values: &Values, sel: Sel, w: usize) -> Vec<Span<'static>> {
    let fg = Style::new().fg(app.theme.fg);
    let dim = widgets::dim(app);
    match item {
        Item::Option(s) => {
            let v = app.setting_value(&values.cfg, s);
            match s.control {
                Control::Toggle if v.as_bool() == Some(true) => vec![Span::styled("● on", widgets::accent(app))],
                Control::Toggle => vec![Span::styled("○ off", dim)],
                Control::Slider { min, max, unit, zero, .. } => slider(app, settings::number(&v), min, max, unit, zero, w),
                Control::Choice(_) | Control::Theme => {
                    let mut spans = preview(app, s, &settings::raw(&v));
                    let label = settings::shown(s, &v);
                    if sel == Sel::Focused {
                        spans.push(Span::styled(format!("‹ {label} ›"), fg));
                    } else {
                        spans.push(Span::styled(label, fg));
                    }
                    spans
                }
                Control::Text | Control::List => match settings::shown(s, &v) {
                    t if t.is_empty() => vec![Span::styled(if s.key == "ipc.socket" { "default" } else { "none" }, dim)],
                    t => vec![Span::styled(t, fg)],
                },
            }
        }
        Item::Color(slot) => {
            let mut spans = swatch(app, slot);
            spans.push(Span::raw(" "));
            spans.push(match app.cfg.colors.get(slot) {
                Some(c) => Span::styled(c.clone(), fg),
                None => Span::styled("theme", dim),
            });
            spans
        }
        Item::Key(a) => match app.keymap.keys_for(a) {
            keys if keys.is_empty() => vec![Span::styled("none", dim)],
            keys => vec![Span::styled(keys.join("  "), Style::new().fg(app.theme.accent2).add_modifier(Modifier::BOLD))],
        },
    }
}

/// "━━━━●──── 70%": the track gets what the value leaves of `w`.
fn slider(app: &App, v: f64, min: f64, max: f64, unit: Unit, zero: Option<&str>, w: usize) -> Vec<Span<'static>> {
    let text = settings::format(v, unit, zero);
    let vw = [settings::format(min, unit, None), settings::format(max, unit, None), text.clone()].iter().map(|t| width(t)).max().unwrap_or(0);
    let track = w.saturating_sub(vw + 1).min(14);
    let value = Span::styled(format!("{text:>vw$}"), Style::new().fg(app.theme.fg));
    if track < 4 {
        return vec![value];
    }
    let frac = if max > min { ((v - min) / (max - min)).clamp(0.0, 1.0) } else { 0.0 };
    let filled = (frac * (track - 1) as f64).round() as usize;
    vec![
        Span::styled("━".repeat(filled), widgets::accent(app)),
        Span::styled("●", widgets::accent(app)),
        Span::styled("─".repeat(track - 1 - filled), Style::new().fg(app.theme.border)),
        Span::raw(" "),
        value,
    ]
}

/// What a choice looks like, ahead of its name: the theme's colors, an icon set's icons, a border's
/// corner, a progress bar's fill.
fn preview(app: &App, s: &Setting, value: &str) -> Vec<Span<'static>> {
    let a2 = Style::new().fg(app.theme.accent2);
    let sample = |t: &str| vec![Span::styled(t.to_string(), a2), Span::raw("  ")];
    match s.key {
        "ui.theme" => match theme::builtin(value) {
            Some(t) => {
                let mut v: Vec<Span> = [t.bg, t.accent, t.accent2].into_iter().map(|c| Span::styled("█", Style::new().fg(c))).collect();
                v.extend((0..4).map(|k| Span::styled("█", Style::new().fg(t.gradient_at(k as f32 / 3.0)))));
                v.push(Span::raw("  "));
                v
            }
            None => Vec::new(),
        },
        "ui.icons" => {
            let set = toml::Value::String(value.into()).try_into().unwrap_or_default();
            let i = theme::icons(set);
            sample(&format!("{} {} {}", i.play, i.favorite, i.eq))
        }
        "ui.border" => match value {
            "rounded" => sample("╭─╮"),
            "plain" => sample("┌─┐"),
            "double" => sample("╔═╗"),
            "thick" => sample("┏━┓"),
            _ => Vec::new(),
        },
        "ui.progress" => match value {
            "line" => sample("━━━●──"),
            "block" => sample("███░░░"),
            "segments" => sample("▰▰▰▱▱▱"),
            "dots" => sample("⣿⣿⣿⣀⣀⣀"),
            "gradient" => {
                let mut v: Vec<Span> = (0..6).map(|k| Span::styled("━", Style::new().fg(app.theme.gradient_at(k as f32 / 5.0)))).collect();
                v.push(Span::raw("  "));
                v
            }
            _ => Vec::new(),
        },
        _ => Vec::new(),
    }
}

/// The slot's color in the theme in use (four steps of it for the gradient).
fn swatch(app: &App, slot: &str) -> Vec<Span<'static>> {
    let colors: Vec<Color> = if slot == "gradient" {
        (0..4).map(|k| app.theme.gradient_at(k as f32 / 3.0)).collect()
    } else {
        app.theme.slot(slot).into_iter().flat_map(|c| [c, c]).collect()
    };
    colors.into_iter().map(|c| Span::styled("█", Style::new().fg(c))).collect()
}

fn about(app: &App, item: Item, values: &Values) -> String {
    let key = |a: Action| app.keymap.keys_for(a).into_iter().next().unwrap_or_else(|| a.name().to_string());
    match item {
        Item::Option(s) => {
            let default = settings::shown(s, &settings::default_value(&values.defaults, s));
            let default = if default.is_empty() { "empty".to_string() } else { default };
            if values.changed(app, item) {
                format!("{} Default: {default} ({} resets).", s.about, key(Action::Remove))
            } else {
                s.about.to_string()
            }
        }
        Item::Color(slot) => format!(
            "The theme's {} color, or a color of your own: {} to set one (#rrggbb, rgb(r, g, b), a name or 0-255), {} to go back to the theme's.",
            settings::color_label(slot).to_lowercase(),
            key(Action::Select),
            key(Action::Remove)
        ),
        Item::Key(a) => {
            let defaults = values.keys.keys_for(a);
            let defaults = if defaults.is_empty() { "none".to_string() } else { defaults.join(", ") };
            format!(
                "{} adds a key: press it next (backspace there clears them all). {} goes back to the default ({defaults}).",
                key(Action::Select),
                key(Action::Remove)
            )
        }
    }
}
