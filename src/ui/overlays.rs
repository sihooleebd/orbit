//! Overlays drawn over everything: help, search, the command line, the playlist picker, prompts,
//! confirmations and the tag editor. Each records its area in `hit.overlay` (clicks outside close it).

use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, Widget};

use super::centered;
use super::text::{fit, fit_spans, highlight, home_relative, slice_spans, spans_width, truncate, truncate_spans, truncate_start, width, wrap};
use super::widgets::{self, Sel};
use crate::app::{App, SYNC_COUNTDOWN, SYNC_TAPS};
use crate::view::{Hit, Input, ListHit, ListTarget, Overlay};
use crate::command::{COMMANDS, usage_for};
use crate::keymap::Action;
use crate::library::{TAG_FIELDS, fmt_duration, plural};

pub fn draw(f: &mut Frame, app: &mut App, hit: &mut Hit) {
    let area = f.area();
    if area.width < 4 || area.height < 3 {
        return;
    }
    match app.overlay {
        None => {}
        Some(Overlay::Help { .. }) => help(f.buffer_mut(), app, area, hit),
        Some(Overlay::Search { .. }) => search(f, app, area, hit),
        Some(Overlay::Command { .. }) => command(f, app, area, hit),
        Some(Overlay::PickPlaylist { .. }) => pick_playlist(f.buffer_mut(), app, area, hit),
        Some(Overlay::Prompt { .. }) => prompt(f, app, area, hit),
        Some(Overlay::Confirm { .. }) => confirm(f.buffer_mut(), app, area, hit),
        Some(Overlay::Tags(_)) => tags(f, app, area, hit),
        Some(Overlay::SyncLyrics { .. }) => sync_lyrics(f.buffer_mut(), app, area, hit),
        Some(Overlay::UpNext { selected }) => queue_peek(f.buffer_mut(), app, area, selected, hit),
        Some(Overlay::BindKey(action)) => bind_key(f.buffer_mut(), app, area, action, hit),
    }
}

/// The popup frame (titles, borders per config); `inner` of a popup at `rect`.
fn frame(app: &App, rect: Rect, left: Vec<Span<'static>>, right: Vec<Span<'static>>, bottom: Vec<Span<'static>>) -> Block<'static> {
    let block = widgets::titles(widgets::popup(app), left, right, rect.width).style(Style::new().fg(app.theme.fg).bg(app.theme.bg));
    widgets::titles_at(block, Vec::new(), bottom, rect.width, true)
}

/// Inner area of a popup frame at `rect`.
fn frame_inner(app: &App, rect: Rect) -> Rect {
    widgets::popup(app).inner(rect)
}

fn show(buf: &mut Buffer, block: Block<'static>, rect: Rect) {
    Clear.render(rect, buf);
    block.render(rect, buf);
}

/// Draws `input` on one row, scrolled so the cursor stays visible; returns the cursor cell.
fn input_line(buf: &mut Buffer, rect: Rect, input: &Input, style: Style) -> Position {
    let avail = rect.width as usize;
    if avail == 0 {
        return rect.as_position();
    }
    let before: String = input.text.chars().take(input.cursor).collect();
    let cursor = width(&before);
    let start = (cursor + 1).saturating_sub(avail);
    let spans = slice_spans(&[Span::styled(input.text.as_str(), style)], start, avail);
    widgets::line(buf, rect.x, rect.y, spans, rect.width);
    Position::new(rect.x + (cursor - start).min(avail.saturating_sub(1)) as u16, rect.y)
}

fn first_key(app: &App, a: Action) -> Option<String> {
    app.keymap.keys_for(a).into_iter().next()
}

/// Settings: waiting for the key to bind to `action`.
fn bind_key(buf: &mut Buffer, app: &App, area: Rect, action: Action, hit: &mut Hit) {
    let rect = centered(area, 52, 7);
    let inner = frame_inner(app, rect);
    let bottom = vec![Span::styled("esc cancel · backspace clear", widgets::dim(app))];
    show(buf, frame(app, rect, vec![Span::raw("Bind a key")], Vec::new(), bottom), rect);
    let w = inner.width;
    let keys = app.keymap.keys_for(action);
    let now = if keys.is_empty() { "no keys yet".to_string() } else { format!("now: {}", keys.join(", ")) };
    let lines = [
        Line::styled(truncate(action.description(), w as usize).into_owned(), Style::new().fg(app.theme.fg).add_modifier(Modifier::BOLD)),
        Line::styled(truncate(&now, w as usize).into_owned(), widgets::dim(app)),
        Line::from(""),
        Line::styled("Press the key", widgets::accent(app)),
    ];
    for (k, l) in lines.iter().enumerate().take(inner.height as usize) {
        let x = inner.x + w.saturating_sub(l.width() as u16) / 2;
        buf.set_line(x, inner.y + k as u16, l, w);
    }
    hit.overlay = Some(rect);
}

fn help(buf: &mut Buffer, app: &mut App, area: Rect, hit: &mut Hit) {
    // a page over the tab, not a screen of its own: the tab bar and the player bar stay in view and
    // it keeps the same margin on every side (six columns, three rows: cells are twice as tall as
    // wide), less where the tab is small
    let body = hit.body;
    let (mx, my) = if body.width >= 60 && body.height >= 18 { (6, 3) } else { (2, 1) };
    let rect = if body.width >= 30 && body.height >= 10 {
        Rect::new(body.x + mx, body.y + my, body.width - 2 * mx, body.height - 2 * my)
    } else {
        centered(area, area.width.saturating_sub(2), area.height.saturating_sub(2))
    };
    let inner = frame_inner(app, rect);
    // without borders the scrollbar takes the last column
    let text_w = inner.width.saturating_sub(u16::from(widgets::borders(app).is_none()));
    let lines = help_lines(app, text_w as usize);
    let max = lines.len().saturating_sub(inner.height as usize);
    let scroll = match &mut app.overlay {
        Some(Overlay::Help { scroll }) => {
            *scroll = (*scroll).min(max as u16);
            *scroll as usize
        }
        _ => 0,
    };
    let app = &*app;
    let shown = scroll + (inner.height as usize).min(lines.len());
    let right = vec![Span::styled(format!("{}–{} of {}", (scroll + 1).min(shown), shown, lines.len()), widgets::dim(app))];
    let mut bottom = Vec::new();
    if let (Some(up), Some(down)) = (first_key(app, Action::Up), first_key(app, Action::Down)) {
        bottom.push(Span::styled(format!("{up}/{down} scroll · "), widgets::dim(app)));
    }
    let close = first_key(app, Action::Back).unwrap_or_else(|| "esc".into());
    bottom.push(Span::styled(format!("{close} close"), widgets::dim(app)));
    let title = match first_key(app, Action::Help) {
        Some(k) => format!("{k} Help — keys & commands"),
        None => "Help — keys & commands".into(),
    };
    show(buf, frame(app, rect, vec![Span::raw(title)], right, bottom), rect);
    for (k, line) in lines.into_iter().skip(scroll).take(inner.height as usize).enumerate() {
        // set_line, not widgets::line: headings and the logo are styled as whole lines
        buf.set_line(inner.x, inner.y + k as u16, &line, text_w);
    }
    let (_, col) = widgets::scroll_split(app, rect, inner, max > 0);
    widgets::scrollbar(buf, app, col, max + inner.height as usize, scroll, true);
    hit.overlay = Some(rect);
    hit.help_max = Some(max);
}

/// Keys by category (with each action's config name, for `[keys]`), custom `:command` bindings,
/// the command reference and mouse support.
fn help_lines(app: &App, w: usize) -> Vec<Line<'static>> {
    let th = &app.theme;
    let dim = widgets::dim(app);
    let fg = Style::new().fg(th.fg);
    let key_style = Style::new().fg(th.accent2).add_modifier(Modifier::BOLD);
    let head = |s: &str| Line::styled(s.to_string(), widgets::accent(app).add_modifier(Modifier::BOLD));
    let key_w = 18.min(w / 3);
    let name_w = Action::ALL.iter().map(|a| a.name().len()).max().unwrap_or(0);
    let names = w >= key_w + name_w + 40;
    let desc_w = w.saturating_sub(4 + key_w + if names { name_w + 2 } else { 0 });

    const LOGO: [&str; 5] = [
        r"   ____  ____  ____  __________",
        r"  / __ \/ __ \/ __ )/  _/_  __/",
        r" / / / / /_/ / __  |/ /  / /   ",
        r"/ /_/ / _, _/ /_/ // /  / /    ",
        r"\____/_/ |_/_____/___/ /_/     ",
    ];
    let mut lines = Vec::new();
    if w >= LOGO[0].len() + 2 {
        for (i, row) in LOGO.iter().enumerate() {
            lines.push(Line::styled(format!("  {row}"), Style::new().fg(th.gradient_at(i as f32 / (LOGO.len() - 1) as f32))));
        }
        lines.push(Line::from(""));
    }
    lines.push(Line::from(vec![
        Span::styled(format!("  orbit {}", env!("CARGO_PKG_VERSION")), widgets::accent(app).add_modifier(Modifier::BOLD)),
        Span::styled(" · a terminal music player · by ", dim),
        Span::styled("Benjamin Lee", Style::new().fg(th.accent2)),
    ]));
    lines.push(Line::from(""));
    lines.extend([
        Line::from(vec![
            Span::styled("config  ", dim),
            Span::styled(truncate_start(&home_relative(&app.paths.config_file), w.saturating_sub(8)).into_owned(), fg),
        ]),
        Line::styled("Rebind in [keys]:  \"ctrl+n\" = \"next\"   \"F1\" = \":vol 30\"   \"x\" = \"none\"", dim),
    ]);
    let mut cats: Vec<&str> = Vec::new();
    for a in Action::ALL {
        if !cats.contains(&a.category()) {
            cats.push(a.category());
        }
    }
    for cat in cats {
        lines.push(Line::from(""));
        lines.push(head(cat));
        for a in Action::ALL.iter().filter(|a| a.category() == cat) {
            let keys = app.keymap.keys_for(*a);
            let (k, ks) = if keys.is_empty() { ("—".to_string(), dim) } else { (keys.join(", "), key_style) };
            let mut spans = vec![
                Span::raw("  "),
                Span::styled(fit(&k, key_w, false), ks),
                Span::raw("  "),
                Span::styled(fit(a.description(), desc_w, false), fg),
            ];
            if names {
                spans.push(Span::raw("  "));
                spans.push(Span::styled(fit(a.name(), name_w, true), dim));
            }
            lines.push(Line::from(spans));
        }
    }
    let custom = app.keymap.command_bindings();
    if !custom.is_empty() {
        lines.push(Line::from(""));
        lines.push(head("Custom bindings"));
        for (k, c) in custom {
            lines.push(Line::from(vec![
                Span::raw("  "),
                Span::styled(fit(&k, key_w, false), key_style),
                Span::raw("  "),
                Span::styled(format!(":{c}"), fg),
            ]));
        }
    }
    lines.push(Line::from(""));
    lines.push(head("Commands"));
    let cmd_w = COMMANDS.iter().map(|(u, _)| width(u) + 1).max().unwrap_or(0).min(w * 2 / 5);
    for (usage, desc) in COMMANDS {
        let usage = format!(":{usage}");
        let desc = truncate(desc, w.saturating_sub(cmd_w + 4)).into_owned();
        if width(&usage) <= cmd_w {
            lines.push(Line::from(vec![
                Span::raw("  "),
                Span::styled(fit(&usage, cmd_w, false), key_style),
                Span::raw("  "),
                Span::styled(desc, fg),
            ]));
        } else {
            lines.push(Line::from(vec![Span::raw("  "), Span::styled(truncate(&usage, w.saturating_sub(2)).into_owned(), key_style)]));
            lines.push(Line::from(vec![Span::raw(" ".repeat(cmd_w + 4)), Span::styled(desc, fg)]));
        }
    }
    lines.push(Line::from(""));
    lines.push(head("Mouse"));
    for (what, how) in [
        ("tabs, buttons", "click (the state icons in the tab bar too)"),
        ("player bar", "click to open Now Playing, again to go back"),
        ("artist, album", "click a name to open it in the Library"),
        ("progress bar", "click to seek"),
        ("volume", "click or scroll"),
        ("lists", "click to select, scroll to move"),
        ("EQ sliders", "click to set a band"),
    ] {
        lines.push(Line::from(vec![
            Span::raw("  "),
            Span::styled(fit(what, key_w, false), key_style),
            Span::raw("  "),
            Span::styled(truncate(how, w.saturating_sub(key_w + 4)).into_owned(), fg),
        ]));
    }
    lines
}

fn search(f: &mut Frame, app: &mut App, area: Rect, hit: &mut Hit) {
    let w = area.width.saturating_sub(4).clamp(area.width.min(20), 110);
    let h = area.height.saturating_sub(2).min(26);
    let rect = Rect::new(area.x + (area.width - w) / 2, area.y + (area.height - h) / 4, w, h);
    let inner = frame_inner(app, rect);
    let sep = u16::from(inner.height >= 4);
    let list = Rect { y: inner.y + 1 + sep, height: inner.height.saturating_sub(1 + sep), ..inner };
    let Some(Overlay::Search { results, state, .. }) = &mut app.overlay else { return };
    let len = results.len();
    let offset = widgets::scroll_offset(state.offset(), state.selected(), len, list.height as usize, 2);
    *state.offset_mut() = offset;
    let app = &*app;
    let Some(Overlay::Search { input, results, state }) = &app.overlay else { return };
    let dim = widgets::dim(app);
    let right = match (input.text.trim().is_empty(), len) {
        (true, _) => Vec::new(),
        (false, 0) => vec![Span::styled("no matches", Style::new().fg(app.theme.warn))],
        (false, n) => vec![Span::styled(plural(n, "result"), dim)],
    };
    let bottom = vec![Span::styled("↑↓ select · enter play · esc close", dim)];
    let buf = f.buffer_mut();
    show(buf, frame(app, rect, vec![Span::raw(format!("{} Search", app.icons.search))], right, bottom), rect);
    if inner.is_empty() {
        return;
    }

    let prompt = format!("{} ", app.icons.search);
    let pw = width(&prompt) as u16;
    buf.set_stringn(inner.x, inner.y, &prompt, inner.width as usize, widgets::accent(app).add_modifier(Modifier::BOLD));
    let field = Rect { x: inner.x + pw, width: inner.width.saturating_sub(pw), height: 1, ..inner };
    if input.text.is_empty() {
        buf.set_stringn(field.x, field.y, "title, artist or album — all words must match", field.width as usize, dim);
    }
    let cursor = input_line(buf, field, input, Style::new().fg(app.theme.fg).add_modifier(Modifier::BOLD));
    f.set_cursor_position(cursor);
    let buf = f.buffer_mut();
    if sep > 0 {
        buf.set_stringn(inner.x, inner.y + 1, "─".repeat(inner.width as usize), inner.width as usize, Style::new().fg(app.theme.border));
    }
    if list.is_empty() {
        hit.overlay = Some(rect);
        return;
    }
    let selected = state.selected();
    let hl = widgets::accent(app).add_modifier(Modifier::BOLD | Modifier::UNDERLINED);
    let body = widgets::list(buf, app, rect, list, len, offset, true, |buf, i, row| {
        let r = &results[i];
        let Some(t) = app.track(r.id) else { return };
        let is_hl = |c: usize| r.matched.contains(&(c as u32));
        let content = row.width.saturating_sub(2) as usize;
        let dur_w = 6;
        let tw = content.saturating_sub(dur_w) * 9 / 20;
        let aw = content.saturating_sub(dur_w) * 3 / 10;
        let alw = content.saturating_sub(dur_w + tw + aw + 2);
        let (tc, ac) = (t.title.chars().count(), t.artist.chars().count());
        let mut spans = fit_spans(highlight(&t.title, 0, is_hl, Style::new().fg(app.theme.fg), hl), tw, false);
        spans.push(Span::raw(" "));
        spans.extend(fit_spans(highlight(&t.artist, tc + 1, is_hl, Style::new().fg(app.theme.accent2), hl), aw, false));
        spans.push(Span::raw(" "));
        spans.extend(fit_spans(highlight(&t.album, tc + ac + 2, is_hl, dim, hl), alw, false));
        spans.push(Span::styled(fit(&fmt_duration(t.duration), dur_w, true), dim));
        let marker = app.is_current(t.id).then(|| Span::styled(app.icons.playing_marker, Style::new().fg(app.theme.playing)));
        widgets::draw_row(buf, app, row, marker, spans, Sel::of(selected == Some(i), true));
    });
    hit.lists.push(ListHit { area: body, target: ListTarget::SearchResults, offset, len, rows: 1 });
    if len == 0 && !input.text.trim().is_empty() {
        widgets::empty_state(buf, list, vec![Line::styled("No matches", dim)]);
    }
    hit.overlay = Some(rect);
}

/// The ":" line replaces the status line; completions pop up above it.
fn command(f: &mut Frame, app: &App, area: Rect, hit: &mut Hit) {
    let Some(Overlay::Command { input, completions, selected, history_pos }) = &app.overlay else { return };
    let th = &app.theme;
    let dim = widgets::dim(app);
    let y = area.bottom() - 1;
    let line_rect = Rect::new(area.x, y, area.width, 1);
    let buf = f.buffer_mut();
    Clear.render(line_rect, buf);
    buf.set_style(line_rect, Style::new().fg(th.fg).bg(th.bg));
    buf.set_stringn(area.x, y, ":", 1, widgets::accent(app).add_modifier(Modifier::BOLD));

    // hint on the right: history position, or the usage of the command being typed
    let mut hint: Vec<String> = history_pos.map(|i| format!("history {}/{}", i + 1, app.command_history.len())).into_iter().collect();
    hint.extend(usage_for(&input.text).map(|(u, d)| format!("{u}  —  {d}")));
    let hint = hint.join("  ·  ");
    let text_w = width(&input.text) as u16 + 2;
    let hint_w = (width(&hint) as u16).min(area.width.saturating_sub(text_w + 4));
    let field_w = area.width.saturating_sub(1 + if hint_w >= 8 { hint_w + 2 } else { 0 });
    if hint_w >= 8 {
        let hint = truncate(&hint, hint_w as usize);
        buf.set_stringn(area.right() - hint_w, y, hint, hint_w as usize, dim);
    }
    let cursor = input_line(buf, Rect::new(area.x + 1, y, field_w, 1), input, Style::new().fg(th.fg));
    f.set_cursor_position(cursor);

    let mut overlay = line_rect;
    let n = completions.len();
    let chrome = 2;
    let room = y.saturating_sub(area.y);
    if n > 0 && room > chrome {
        let rows = (n as u16).min(10).min(room - chrome);
        let desc = |c: &str| usage_for(c).map(|(_, d)| *d).unwrap_or("");
        let cw = completions.iter().map(|c| width(c)).max().unwrap_or(0);
        let dw = completions.iter().map(|c| width(desc(c))).max().unwrap_or(0);
        let w = ((cw + dw + 4 + 4) as u16).clamp(24.min(area.width), area.width.min(96));
        let rect = Rect::new(area.x, y - rows - chrome, w, rows + chrome);
        let block = widgets::popup(app).style(Style::new().fg(th.fg).bg(th.bg));
        let inner = block.inner(rect);
        show(f.buffer_mut(), block, rect);
        let offset = widgets::scroll_offset(0, *selected, n, inner.height as usize, 0);
        let body = widgets::list(f.buffer_mut(), app, rect, inner, n, offset, true, |buf, i, row| {
            let c = &completions[i];
            let content = row.width.saturating_sub(2) as usize;
            let cw = cw.min(content);
            let mut spans = fit_spans(vec![Span::styled(c.as_str(), Style::new().fg(th.accent2))], cw, false);
            spans.push(Span::raw("  "));
            spans.push(Span::styled(desc(c), dim));
            widgets::draw_row(buf, app, row, None, spans, Sel::of(*selected == Some(i), true));
        });
        hit.lists.push(ListHit { area: body, target: ListTarget::Completions, offset, len: n, rows: 1 });
        overlay = overlay.union(rect);
    }
    hit.overlay = Some(overlay);
}

fn pick_playlist(buf: &mut Buffer, app: &mut App, area: Rect, hit: &mut Hit) {
    let len = app.playlists.lists.len() + 1;
    let chrome = 2;
    let rect = centered(area, 56, len as u16 + chrome);
    let inner = frame_inner(app, rect);
    let Some(Overlay::PickPlaylist { state, .. }) = &mut app.overlay else { return };
    let offset = widgets::scroll_offset(state.offset(), state.selected(), len, inner.height as usize, 1);
    *state.offset_mut() = offset;
    let app = &*app;
    let Some(Overlay::PickPlaylist { tracks, state }) = &app.overlay else { return };
    let left = vec![Span::raw(format!("Add {} to…", plural(tracks.len(), "track")))];
    let bottom = vec![Span::styled("enter add · esc cancel", widgets::dim(app))];
    show(buf, frame(app, rect, left, Vec::new(), bottom), rect);
    let selected = state.selected();
    let body = widgets::list(buf, app, rect, inner, len, offset, true, |buf, i, row| {
        let sel = Sel::of(selected == Some(i), true);
        let spans = if i == 0 {
            vec![Span::styled("+ New playlist…", sel.main(app, widgets::accent(app)))]
        } else {
            let p = &app.playlists.lists[i - 1];
            let detail = if p.external { format!("read-only · {}", p.tracks.len()) } else { p.tracks.len().to_string() };
            let content = row.width.saturating_sub(2) as usize;
            let name_w = content.saturating_sub(width(&detail) + 1);
            let name_style = if p.external { widgets::dim(app) } else { Style::new().fg(app.theme.fg) };
            let mut s = fit_spans(
                vec![
                    Span::styled(app.icons.playlist, widgets::accent(app)),
                    Span::raw(" "),
                    Span::styled(p.name.as_str(), sel.main(app, name_style)),
                ],
                name_w,
                false,
            );
            s.push(Span::raw(" "));
            s.push(Span::styled(detail, widgets::dim(app)));
            s
        };
        widgets::draw_row(buf, app, row, None, spans, sel);
    });
    hit.lists.push(ListHit { area: body, target: ListTarget::PickPlaylist, offset, len, rows: 1 });
    hit.overlay = Some(rect);
}

fn prompt(f: &mut Frame, app: &App, area: Rect, hit: &mut Hit) {
    let Some(Overlay::Prompt { title, input, .. }) = &app.overlay else { return };
    let chrome = 2;
    let rect = centered(area, area.width.saturating_sub(4).clamp(area.width.min(24), 64), 3 + chrome);
    let bottom = vec![Span::styled("enter confirm · esc cancel", widgets::dim(app))];
    let block = frame(app, rect, vec![Span::raw(title.clone())], Vec::new(), bottom);
    let inner = block.inner(rect);
    show(f.buffer_mut(), block, rect);
    if inner.is_empty() {
        return;
    }
    let buf = f.buffer_mut();
    buf.set_stringn(inner.x, inner.y + 1, "›", 1, widgets::accent(app).add_modifier(Modifier::BOLD));
    let field = Rect::new(inner.x + 2, inner.y + 1, inner.width.saturating_sub(2), 1);
    let cursor = input_line(buf, field, input, Style::new().fg(app.theme.fg).add_modifier(Modifier::BOLD));
    buf.set_style(Rect { y: field.y, ..field }, Style::new().add_modifier(Modifier::UNDERLINED));
    f.set_cursor_position(cursor);
    hit.overlay = Some(rect);
}

fn confirm(buf: &mut Buffer, app: &App, area: Rect, hit: &mut Hit) {
    let Some(Overlay::Confirm { message, .. }) = &app.overlay else { return };
    let chrome = 2;
    let w = area.width.saturating_sub(4).clamp(area.width.min(24), 60);
    let text_w = w.saturating_sub(4) as usize;
    let lines = wrap(message, text_w);
    let rect = centered(area, w, lines.len() as u16 + 2 + chrome);
    let title = vec![Span::styled("Confirm", Style::new().fg(app.theme.warn).add_modifier(Modifier::BOLD))];
    let block = frame(app, rect, title, Vec::new(), Vec::new());
    let inner = block.inner(rect);
    show(buf, block, rect);
    let fg = Style::new().fg(app.theme.fg);
    for (k, l) in lines.iter().take(inner.height as usize).enumerate() {
        let lw = width(l) as u16;
        buf.set_stringn(inner.x + inner.width.saturating_sub(lw) / 2, inner.y + k as u16, l, inner.width as usize, fg);
    }
    let key = Style::new().fg(app.theme.sel_fg).bg(app.accent()).add_modifier(Modifier::BOLD);
    let buttons = vec![
        Span::styled(" y ", key),
        Span::styled(" yes", fg),
        Span::raw("      "),
        Span::styled(" n ", Style::new().fg(app.theme.sel_fg).bg(app.theme.dim).add_modifier(Modifier::BOLD)),
        Span::styled(" no", fg),
    ];
    let bw = spans_width(&buttons) as u16;
    if inner.height > 0 {
        let y = inner.bottom() - 1;
        widgets::line(buf, inner.x + inner.width.saturating_sub(bw) / 2, y, truncate_spans(buttons, inner.width as usize), inner.width);
    }
    hit.overlay = Some(rect);
}

/// The tag editor: a label and a value per field; fields the tracks disagree on read "(mixed)"
/// until typed in.
fn tags(f: &mut Frame, app: &App, area: Rect, hit: &mut Hit) {
    let Some(Overlay::Tags(form)) = &app.overlay else { return };
    const LABEL_W: u16 = 14;
    let rect = centered(area, area.width.saturating_sub(4).clamp(area.width.min(30), 72), form.inputs.len() as u16 + 2 + 2);
    let title = match form.tracks.len() {
        1 => "Edit tags".to_string(),
        n => format!("Edit tags · {}", plural(n, "track")),
    };
    let bottom = vec![Span::styled("tab next · enter save · esc cancel", widgets::dim(app))];
    let block = frame(app, rect, vec![Span::raw(title)], Vec::new(), bottom);
    let inner = block.inner(rect);
    show(f.buffer_mut(), block, rect);
    hit.overlay = Some(rect);
    let fg = Style::new().fg(app.theme.fg);
    for (i, ((label, _), input)) in TAG_FIELDS.iter().zip(&form.inputs).enumerate() {
        let y = inner.y + 1 + i as u16;
        if y >= inner.bottom() {
            break;
        }
        let focused = i == form.focus;
        let buf = f.buffer_mut();
        let label_style = if focused { widgets::accent(app).add_modifier(Modifier::BOLD) } else { widgets::dim(app) };
        buf.set_stringn(inner.x + 1, y, label, LABEL_W as usize, label_style);
        let field = Rect::new(inner.x + 1 + LABEL_W, y, inner.width.saturating_sub(LABEL_W + 2), 1);
        if focused {
            let cursor = input_line(buf, field, input, fg.add_modifier(Modifier::BOLD));
            buf.set_style(field, Style::new().add_modifier(Modifier::UNDERLINED));
            f.set_cursor_position(cursor);
        } else if input.text.is_empty() && form.mixed[i] {
            buf.set_stringn(field.x, y, "(mixed)", field.width as usize, widgets::dim(app).add_modifier(Modifier::ITALIC));
        } else {
            buf.set_stringn(field.x, y, truncate(&input.text, field.width as usize), field.width as usize, fg);
        }
    }
}

/// Up next next to the player bar: in the room the tab left for it (see `ui::dock_peek`), else (a
/// tab too short to make room) floating over the bar's right end.
fn queue_peek(buf: &mut Buffer, app: &mut App, area: Rect, selected: usize, hit: &mut Hit) {
    let rect = match hit.peek {
        Some(rect) => rect,
        None => {
            let bar = hit.bar;
            let above = bar.y > area.y;
            let room = if above { bar.y.saturating_sub(area.y + 1) } else { area.bottom().saturating_sub(bar.bottom() + 1) };
            let (w, h) = (area.width.saturating_sub(2).min(56), super::now_playing::up_next_height(app, 4).min(room));
            if w < 24 || h < 3 {
                return;
            }
            let y = if above { bar.y - h } else { bar.bottom() };
            Rect::new(bar.right().max(area.x + w).saturating_sub(w), y, w, h)
        }
    };
    Clear.render(rect, buf);
    buf.set_style(rect, Style::new().fg(app.theme.fg).bg(app.theme.bg));
    super::now_playing::up_next(buf, app, rect, Some(selected), &mut hit.links);
    hit.overlay = Some(rect);
}

/// Tap-to-sync: while playback waits, a 3-2-1 countdown and the line to listen for; then that line,
/// the one after it, and the taps so far.
fn sync_lyrics(buf: &mut Buffer, app: &App, area: Rect, hit: &mut Hit) {
    let (Some(Overlay::SyncLyrics { line, taps, countdown, .. }), Some(ly)) = (&app.overlay, &app.lyrics) else { return };
    let (dim, accent) = (widgets::dim(app), widgets::accent(app).add_modifier(Modifier::BOLD));
    let rect = centered(area, area.width.saturating_sub(4).clamp(area.width.min(30), 64), 9 + 2);
    let right = vec![Span::styled(format!("{} of {SYNC_TAPS} taps", taps.len()), dim)];
    let bottom = vec![Span::styled("space tap · → skip · r retry · s ½ speed · esc cancel", dim)];
    let block = frame(app, rect, vec![Span::raw("Sync lyrics")], right, bottom);
    let inner = block.inner(rect);
    show(buf, block, rect);
    hit.overlay = Some(rect);
    let w = inner.width as usize;
    let mut put = |dy: u16, s: &str, style: Style| {
        if dy < inner.height {
            let s = truncate(s, w);
            buf.set_stringn(inner.x + inner.width.saturating_sub(width(&s) as u16) / 2, inner.y + dy, &s, w, style);
        }
    };
    let text = |i: usize| ly.lines.get(i).map_or("", |l| l.text.as_str());
    match countdown {
        Some(at) => {
            let left = SYNC_COUNTDOWN.saturating_sub(at.elapsed());
            put(1, "Get ready to tap space the moment this line starts", dim);
            let n = (left.as_secs_f32().ceil() as usize).clamp(1, 3);
            for (dy, row) in DIGITS[n - 1].iter().enumerate() {
                put(3 + dy as u16, row, accent);
            }
            let bar = (w * 2 / 3).max(1);
            let filled = (bar as f32 * left.as_secs_f32() / SYNC_COUNTDOWN.as_secs_f32()).round() as usize;
            put(6, &format!("{}{}", "━".repeat(filled), " ".repeat(bar - filled.min(bar))), widgets::accent(app));
            put(8, text(*line), Style::new().fg(app.theme.fg).add_modifier(Modifier::BOLD));
        }
        None => {
            put(1, "Tap space the moment this line starts", dim);
            put(3, text(*line), accent);
            if let Some(next) = ly.next_sung(line + 1) {
                put(4, text(next), dim);
            }
            let dots: Vec<&str> = (0..SYNC_TAPS).map(|i| if i < taps.len() { "●" } else { "○" }).collect();
            let half = (app.speed - 0.5).abs() < f32::EPSILON;
            put(7, &format!("{}{}", dots.join(" "), if half { "   ½ speed" } else { "" }), widgets::accent(app));
        }
    }
}

/// 1, 2, 3 in block characters, three rows high.
const DIGITS: [[&str; 3]; 3] = [["▄█ ", " █ ", "▄█▄"], ["▀▀█", "█▀▀", "▀▀▀"], ["▀▀█", " ▀█", "▀▀▀"]];
