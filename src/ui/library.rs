//! Library tab: [browse: the modes, then the groups of the mode] [tracks of the group]. The modes
//! and the groups are lists of their own (h/l move between them and on to the tracks); they share a
//! column because the modes are only a handful. Narrow terminals show the focused column only.

use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Widget;

use super::text::{fit_spans, home_relative, truncate_start, width};
use super::tracks::{self, Gutter, TrackList};
use super::widgets::{self, Sel};
use crate::app::App;
use crate::view::{Hit, LibPane, LibraryView, ListHit, ListTarget};
use crate::keymap::Action;
use crate::library::{BrowseMode, fmt_duration, plural};
use crate::queue::QueueSource;

pub fn draw(f: &mut Frame, app: &mut App, area: Rect, hit: &mut Hit) {
    let (browse_col, tracks_col) = visible_columns(&app.library_view, area.width);
    let rects: Vec<Rect> = if browse_col && tracks_col {
        let gap = u16::from(widgets::borders(app).is_none());
        Layout::horizontal([Constraint::Length(browse_width(app, area.width)), Constraint::Fill(1)]).spacing(gap).split(area).to_vec()
    } else {
        vec![area]
    };
    let mut rects = rects;
    if let Some(last) = rects.last_mut() {
        *last = super::dock_peek(app, *last, hit);
    }
    let mut rects = rects.into_iter();
    if browse_col {
        browse(f.buffer_mut(), app, rects.next().unwrap_or(area), hit);
    }
    if tracks_col {
        let focused = app.library_view.pane == LibPane::Tracks;
        track_list(f.buffer_mut(), app, rects.next().unwrap_or(area), focused, hit);
    }
}

/// (browse column, tracks column): both from 50 columns, else the focused one.
fn visible_columns(v: &LibraryView, width: u16) -> (bool, bool) {
    let on_tracks = v.pane == LibPane::Tracks;
    if width >= 50 { (true, true) } else { (!on_tracks, on_tracks) }
}

/// From `ui.library_split`: [browse, tracks] in percent (of an older [modes, groups, tracks], the
/// last two); at least 24 cells, at most half.
fn browse_width(app: &App, width: u16) -> u16 {
    let (b, t) = match app.cfg.ui.library_split[..] {
        [.., b, t] => (u32::from(b.max(1)), u32::from(t.max(1))),
        _ => (26, 74),
    };
    ((u32::from(width) * b / (b + t)) as u16).max(24).min(width / 2)
}

fn mode_icon(app: &App, m: BrowseMode) -> &'static str {
    let i = &app.icons;
    match m {
        BrowseMode::Folders => i.folder,
        BrowseMode::Artists => i.artist,
        BrowseMode::Albums => i.album,
        BrowseMode::Genres => i.genre,
        BrowseMode::Years => i.year,
        BrowseMode::Tracks => i.track,
    }
}

/// The browse column: the modes, a divider naming the mode and its group count, then the groups.
/// When the column is short the modes fold away, unless they have the focus (then the groups do).
fn browse(buf: &mut Buffer, app: &mut App, rect: Rect, hit: &mut Hit) {
    let pane = app.library_view.pane;
    let block = widgets::titles(widgets::panel(app, pane != LibPane::Tracks), vec![Span::raw("Browse")], Vec::new(), rect.width);
    let inner = block.inner(rect);
    block.render(rect, buf);
    let n = BrowseMode::ALL.len() as u16;
    let modes_h = if inner.height >= n + 4 || pane == LibPane::Modes { n.min(inner.height) } else { 0 };
    if modes_h > 0 {
        modes(buf, app, rect, Rect { height: modes_h, ..inner }, pane == LibPane::Modes, hit);
    }
    let rest = Rect { y: inner.y + modes_h, height: inner.height - modes_h, ..inner };
    if rest.height >= 2 {
        divider(buf, app, Rect { height: 1, ..rest }, pane == LibPane::Groups);
        groups(buf, app, rect, Rect { y: rest.y + 1, height: rest.height - 1, ..rest }, pane == LibPane::Groups, hit);
    }
}

/// "─ ◉ Artists · 42 ──────"
fn divider(buf: &mut Buffer, app: &App, area: Rect, focused: bool) {
    let v = &app.library_view;
    let w = area.width as usize;
    buf.set_stringn(area.x, area.y, "─".repeat(w), w, Style::new().fg(app.theme.border));
    let label = format!(" {} {} · {} ", mode_icon(app, v.mode), v.mode.label(), v.groups.len());
    let style = if focused { widgets::accent(app).add_modifier(Modifier::BOLD) } else { widgets::dim(app) };
    buf.set_stringn(area.x + 1, area.y, label, w.saturating_sub(2), style);
}

fn modes(buf: &mut Buffer, app: &mut App, outer: Rect, area: Rect, focused: bool, hit: &mut Hit) {
    let v = &mut app.library_view;
    let selected = v.mode_state.selected().or_else(|| BrowseMode::ALL.iter().position(|m| *m == v.mode));
    let len = BrowseMode::ALL.len();
    let offset = widgets::scroll_offset(v.mode_state.offset(), selected, len, area.height as usize, 0);
    *v.mode_state.offset_mut() = offset;
    let app = &*app;
    let body = widgets::list(buf, app, outer, area, len, offset, focused, |buf, i, row| {
        let m = BrowseMode::ALL[i];
        let sel = Sel::of(selected == Some(i), focused);
        let current = m == app.library_view.mode;
        let name_style = if current { widgets::accent(app) } else { Style::new().fg(app.theme.fg) };
        let spans = vec![
            Span::styled(mode_icon(app, m), Style::new().fg(app.theme.accent2)),
            Span::raw(" "),
            Span::styled(m.label(), sel.main(app, name_style)),
        ];
        widgets::draw_row(buf, app, row, None, spans, sel);
    });
    hit.lists.push(ListHit { area: body, target: ListTarget::LibModes, offset, len, rows: 1 });
}

fn groups(buf: &mut Buffer, app: &mut App, rect: Rect, inner: Rect, focused: bool, hit: &mut Hit) {
    let v = &mut app.library_view;
    let (len, selected) = (v.groups.len(), v.group_state.selected());
    let margin = app.cfg.ui.scroll_margin as usize;
    let offset = widgets::scroll_offset(v.group_state.offset(), selected, len, inner.height as usize, margin);
    *v.group_state.offset_mut() = offset;
    let app = &*app;
    if len == 0 {
        let msg = if app.scan_progress.is_some() { "Scanning…" } else { "Nothing here" };
        widgets::empty_state(buf, inner, vec![Line::styled(msg, widgets::dim(app))]);
        return;
    }
    let playing = app.now_playing().map(|t| t.id);
    let groups = &app.library_view.groups;
    let body = widgets::list(buf, app, rect, inner, len, offset, focused, |buf, i, row| {
        let g = &groups[i];
        let sel = Sel::of(selected == Some(i), focused);
        let content = row.width.saturating_sub(2) as usize;
        // folders: the tree's lines (their start goes first when deep in a narrow column)
        let guide = g.tree.as_ref().map_or("", |t| t.guide.as_str());
        let guide = truncate_start(guide, content.saturating_sub(8));
        let content = content.saturating_sub(width(&guide));
        // the name comes first (up to 16 cells); the detail gets what's left
        let label = g.label();
        let detail = fit_detail(&g.detail, content.saturating_sub(width(label).min(16) + 1));
        let dw = width(&detail);
        let name_w = content.saturating_sub(if dw > 0 { dw + 1 } else { 0 });
        // a folder is told apart by its end: "…/ALI/Unknown Album"
        let name = if app.library_view.mode == BrowseMode::Folders { truncate_start(label, name_w) } else { label.into() };
        let mut spans = vec![Span::styled(guide, Style::new().fg(app.theme.border))];
        spans.extend(fit_spans(vec![Span::styled(name, sel.main(app, Style::new().fg(app.theme.fg)))], name_w, false));
        if dw > 0 {
            spans.push(Span::raw(" "));
            spans.push(Span::styled(detail, widgets::dim(app)));
        }
        // the playing marker on the group the queue plays as a whole, not on every group the track is in
        let from_here = matches!(&app.queue.source, Some(QueueSource::Group { mode, name }) if *mode == app.library_view.mode && *name == g.name);
        let marker = playing
            .filter(|id| from_here && g.tracks.contains(id))
            .map(|_| Span::styled(app.icons.playing_marker, Style::new().fg(app.theme.playing)));
        widgets::draw_row(buf, app, row, marker, spans, sel);
    });
    hit.lists.push(ListHit { area: body, target: ListTarget::LibGroups, offset, len, rows: 1 });
}

/// The group's "·"-separated detail with trailing parts dropped until it fits in `max` cells
/// ("2019 · 12 tracks · 48:02" -> "2019 · 12 tracks" -> "2019").
fn fit_detail(detail: &str, max: usize) -> String {
    let mut parts: Vec<&str> = detail.split(" · ").filter(|p| !p.is_empty()).collect();
    while !parts.is_empty() && width(&parts.join(" · ")) > max {
        parts.pop();
    }
    parts.join(" · ")
}

fn track_list(buf: &mut Buffer, app: &mut App, rect: Rect, focused: bool, hit: &mut Hit) {
    let v = &app.library_view;
    let group = v.group_state.selected().and_then(|i| v.groups.get(i));
    let name = group.map(|g| g.label().to_string()).unwrap_or_else(|| v.mode.label().to_string());
    let len = v.tracks.len();
    let info = format!(" · {} · {}", plural(len, "track"), fmt_duration(app.lib.total_duration(&v.tracks)));
    let left = vec![Span::raw(name), Span::styled(info, widgets::dim(app).remove_modifier(Modifier::BOLD))];
    let arrow = if v.sort_desc { "↓" } else { "↑" };
    let right = vec![Span::styled(format!("{} {arrow}", v.sort.label()), widgets::dim(app))];
    let block = widgets::titles(widgets::panel(app, focused), left, right, rect.width);
    let inner = block.inner(rect);
    let (margin, fits) = (app.cfg.ui.scroll_margin as usize, tracks::visible(app, inner));
    let v = &mut app.library_view;
    let offset = widgets::scroll_offset(v.track_state.offset(), v.track_state.selected(), len, fits, margin);
    *v.track_state.offset_mut() = offset;
    block.render(rect, buf);
    if len == 0 {
        widgets::empty_state(buf, inner, empty_library(app, inner.width as usize));
        return;
    }
    let app = &*app;
    let v = &app.library_view;
    let table = TrackList {
        ids: &v.tracks,
        offset,
        selected: v.track_state.selected(),
        focused,
        gutter: Gutter::Playing,
        sort: Some((v.sort, v.sort_desc)),
    };
    let body = tracks::draw(buf, app, rect, inner, &table, &mut hit.links);
    hit.lists.push(ListHit { area: body, target: ListTarget::LibTracks, offset, len, rows: tracks::item_rows(app, inner) });
}

/// Placeholder for an empty track list: scan progress, "no music found" with where to configure
/// music folders, or an empty group.
fn empty_library(app: &App, w: usize) -> Vec<Line<'static>> {
    let dim = widgets::dim(app);
    let accent = widgets::accent(app).add_modifier(Modifier::BOLD);
    if let Some((done, total)) = app.scan_progress {
        let mut lines = vec![Line::styled(format!("{} Scanning your music…", app.icons.track), accent)];
        const W: usize = 24;
        if let Some(filled) = (done.min(total) * W).checked_div(total) {
            lines.push(Line::from(""));
            lines.push(Line::from(vec![
                Span::styled("━".repeat(filled), widgets::accent(app)),
                Span::styled("─".repeat(W - filled), Style::new().fg(app.theme.progress_bg)),
            ]));
            lines.push(Line::styled(format!("{done} of {total} files"), dim));
        }
        return lines;
    }
    if !app.lib.is_empty() {
        return vec![Line::styled("Nothing in this group", dim)];
    }
    let fg = Style::new().fg(app.theme.fg);
    let mut lines = vec![Line::styled(format!("{} No music found", app.icons.track), accent), Line::from("")];
    let dirs = &app.cfg.library.dirs;
    if dirs.is_empty() {
        lines.push(Line::styled("No music folders are configured.", dim));
    } else {
        lines.push(Line::styled("orbit looked for music in", dim));
        lines.extend(dirs.iter().map(|d| Line::styled(d.clone(), fg)));
    }
    lines.push(Line::from(""));
    lines.push(Line::styled("Add folders to  dirs = [...]  under [library] in", dim));
    lines.push(Line::styled(truncate_start(&home_relative(&app.paths.config_file), w).into_owned(), fg));
    if let Some(k) = app.keymap.keys_for(Action::Rescan).into_iter().next() {
        lines.push(Line::from(vec![
            Span::styled("then press ", dim),
            Span::styled(k, widgets::accent(app)),
            Span::styled(" to rescan", dim),
        ]));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn narrow_terminals_show_the_focused_column() {
        let view = |pane| LibraryView { pane, ..LibraryView::default() };
        assert_eq!(visible_columns(&view(LibPane::Tracks), 80), (true, true));
        assert_eq!(visible_columns(&view(LibPane::Modes), 50), (true, true));
        assert_eq!(visible_columns(&view(LibPane::Tracks), 40), (false, true));
        assert_eq!(visible_columns(&view(LibPane::Groups), 40), (true, false));
    }

    #[test]
    fn group_detail_drops_trailing_parts() {
        assert_eq!(fit_detail("2019 · 12 tracks · 48:02", 30), "2019 · 12 tracks · 48:02");
        assert_eq!(fit_detail("2019 · 12 tracks · 48:02", 17), "2019 · 12 tracks");
        assert_eq!(fit_detail("2019 · 12 tracks · 48:02", 6), "2019");
        assert_eq!(fit_detail("2019 · 12 tracks · 48:02", 3), "");
        assert_eq!(fit_detail("", 10), "");
    }
}
