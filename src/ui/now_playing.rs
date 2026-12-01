//! Now Playing tab: album art, track details, lyrics (synced lines follow playback, karaoke style
//! with word timings), what plays next and the big visualizer. On small terminals the art goes
//! first, then the lyrics.

use std::cmp::Reverse;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Widget;

use super::text::{home_relative, marquee, truncate_spans, truncate_start, width, wrap};
use super::widgets;
use crate::app::{App, Hit, Sleep};
use crate::config::Align;
use crate::keymap::Action;
use crate::library::{Track, TrackId, fmt_duration, plural};
use crate::lyrics::Lyrics;
use crate::visualizer::{VisMode, Visualizer, band_count};

struct Plan {
    info: Rect,
    /// Art rows (the image is twice as many columns wide); 0 = no art.
    art_rows: u16,
    lyrics: Option<Rect>,
    up_next: Option<Rect>,
    vis: Option<Rect>,
}

/// Returns the number of visualizer bands shown (None when the visualizer didn't fit).
pub fn draw(f: &mut Frame, app: &mut App, area: Rect, hit: &mut Hit) -> Option<usize> {
    let plan = plan(app, area);
    let block = info_block(app, plan.info.width);
    let inner = block.inner(plan.info);
    block.render(plan.info, f.buffer_mut());
    let mut text_area = inner;
    if plan.art_rows > 0 {
        let art_w = plan.art_rows * 2;
        app.art.render(Rect::new(inner.x, inner.y, art_w.min(inner.width), plan.art_rows.min(inner.height)), f.buffer_mut(), &app.theme);
        text_area = Rect { x: inner.x + art_w + 3, width: inner.width.saturating_sub(art_w + 3), ..inner };
    }
    if let Some(rect) = plan.up_next {
        for (cell, id) in up_next(f.buffer_mut(), app, rect, None) {
            if let Some(t) = app.lib.get(id).cloned() {
                app.art.render_thumb(&t, cell, f.buffer_mut(), &app.theme);
            }
        }
    }
    let app = &*app;
    let buf = f.buffer_mut();
    details(buf, app, text_area, plan.up_next.is_none());
    if let Some(rect) = plan.lyrics {
        lyrics_pane(buf, app, rect, hit);
    }
    plan.vis.map(|rect| visualizer(buf, app, rect))
}

/// Lyrics at the side from ~72 columns (stacked under the details on tall narrow terminals), art
/// when the details still get ~28 columns, Up next when the visualizer keeps half of what's left,
/// the visualizer in what's left (if at least a few rows).
fn plan(app: &App, area: Rect) -> Plan {
    let bordered = widgets::borders(app).is_some();
    let chrome = if bordered { 2 } else { 1 };
    let side = app.show_lyrics && area.width >= 72;
    let (main, mut lyrics) = if side {
        let lw = (u32::from(area.width) * 2 / 5).clamp(30, 72) as u16;
        let gap = u16::from(!bordered);
        let [m, l] = Layout::horizontal([Constraint::Fill(1), Constraint::Length(lw)]).spacing(gap).areas(area);
        (m, Some(l))
    } else {
        (area, None)
    };
    let mut art_rows = 0;
    if app.show_art && app.now_playing().is_some() {
        let max = (main.height.saturating_sub(chrome) * 3 / 5).min(20);
        art_rows = (6..=max).rev().find(|r| main.width >= r * 2 + 3 + 4 + 28 && main.height >= r + chrome + 4).unwrap_or(0);
    }
    let mut info_h = if art_rows > 0 { art_rows + chrome } else { (11 + chrome).min(main.height) };
    let mut rest = main.height - info_h;
    let mut lyrics_h = 0;
    if app.show_lyrics && !side && rest >= 8 {
        lyrics_h = if rest >= 16 { rest * 3 / 5 } else { rest };
        rest -= lyrics_h;
    }
    let mut next_h = 0;
    if rest >= 3 * chrome + 8 && !app.queue.up_next(1).is_empty() && app.now_playing().is_some() {
        next_h = up_next_height(app, 6).min(rest / 2);
        rest -= next_h;
    }
    if rest < chrome + 2 {
        // too little for a visualizer: give the rows back
        if lyrics_h > 0 {
            lyrics_h += rest;
        } else {
            info_h += rest;
        }
        rest = 0;
    }
    let [info, lyr, next, vis] = Layout::vertical(
        [Constraint::Length(info_h), Constraint::Length(lyrics_h), Constraint::Length(next_h), Constraint::Length(rest)],
    )
    .areas(main);
    if lyrics_h > 0 {
        lyrics = Some(lyr);
    }
    Plan { info, art_rows, lyrics, up_next: (next_h > 0).then_some(next), vis: (rest > 0).then_some(vis) }
}

fn info_block(app: &App, w: u16) -> ratatui::widgets::Block<'static> {
    let q = &app.queue;
    let right = match q.current {
        Some(c) if app.now_playing().is_some() => vec![Span::styled(format!("{} / {}", c + 1, q.len()), widgets::dim(app))],
        _ => Vec::new(),
    };
    widgets::titles(widgets::panel(app, false), vec![Span::raw(format!("{} Now Playing", app.icons.track))], right, w)
}

/// Title, artist, album, genre, technical details, stats, the album, history, file and (`show_next`)
/// what's next — lower-priority lines are dropped when the area is short; vertically centered when
/// there's room to spare.
fn details(buf: &mut Buffer, app: &App, area: Rect, show_next: bool) {
    if area.is_empty() {
        return;
    }
    let Some(t) = app.now_playing() else {
        widgets::empty_state(buf, area, nothing_playing(app));
        return;
    };
    let w = area.width as usize;
    let th = &app.theme;
    let dim = widgets::dim(app);
    let fg = Style::new().fg(th.fg);
    let icon = |s: &'static str| Span::styled(format!("{s} "), Style::new().fg(th.accent2));
    let mut items: Vec<(u8, Line<'static>)> = Vec::new();
    let title = Span::styled(t.title.clone(), widgets::accent(app).add_modifier(Modifier::BOLD));
    items.push((10, Line::from(marquee(vec![title], w, app.position()))));
    items.push((9, Line::from(vec![icon(app.icons.artist), Span::styled(t.artist.clone(), Style::new().fg(th.accent2))])));
    let mut album = vec![icon(app.icons.album), Span::styled(t.album.clone(), fg)];
    if let Some(y) = t.year {
        album.push(Span::styled(format!(" · {y}"), dim));
    }
    items.push((8, Line::from(album)));
    // the language the radio sees (it tells them only with lyrics online)
    let language = app.langs.as_ref().filter(|_| app.cfg.lyrics.online).and_then(|l| l.get(&t.path)).map(crate::lang::name);
    let genre: Vec<&str> = [t.genre.as_str()].into_iter().filter(|g| !g.is_empty()).chain(language).collect();
    if !genre.is_empty() {
        items.push((5, Line::from(vec![icon(app.icons.genre), Span::styled(genre.join(" · "), dim)])));
    }
    if t.album_artist != t.artist && !t.album_artist.is_empty() {
        items.push((3, Line::from(vec![Span::styled("album by ", dim), Span::styled(t.album_artist.clone(), fg)])));
    }
    items.push((2, Line::from("")));
    items.push((6, Line::styled(tech(t), dim)));
    items.push((7, Line::from(stats(app, t))));
    if let Some(album) = album_line(app, t) {
        items.push((5, Line::styled(album, dim)));
    }
    if let Some(history) = history_line(app, t) {
        items.push((4, Line::styled(history, dim)));
    }
    items.push((1, Line::from("")));
    items.push((4, Line::styled(truncate_start(&home_relative(&t.path), w).into_owned(), dim)));
    if let Some(next) = app.queue.peek_advance().filter(|_| show_next).and_then(|id| app.track(id)).filter(|_| !app.queue.stop_after_current && app.sleep != Some(Sleep::EndOfTrack)) {
        items.push((1, Line::from("")));
        items.push((
            3,
            Line::from(vec![
                Span::styled("next  ", dim),
                Span::styled(next.title.clone(), fg),
                Span::styled(" — ", dim),
                Span::styled(next.artist.clone(), Style::new().fg(th.accent2)),
            ]),
        ));
    }
    // keep the most important lines that fit, in their original order
    let mut keep: Vec<usize> = (0..items.len()).collect();
    keep.sort_by_key(|&i| Reverse(items[i].0));
    keep.truncate(area.height as usize);
    keep.sort_unstable();
    let mut lines: Vec<Line> = keep.into_iter().map(|i| items[i].1.clone()).collect();
    while lines.last().is_some_and(|l| l.spans.is_empty()) {
        lines.pop();
    }
    let top = area.y + (area.height - lines.len() as u16) / 2;
    for (k, l) in lines.into_iter().enumerate() {
        widgets::line(buf, area.x, top + k as u16, super::text::truncate_spans(l.spans, w), area.width);
    }
}

fn nothing_playing(app: &App) -> Vec<Line<'static>> {
    let dim = widgets::dim(app);
    let key = |a: Action| app.keymap.keys_for(a).into_iter().next();
    let mut lines = vec![
        Line::styled(format!("{} Nothing playing", app.icons.track), widgets::accent(app).add_modifier(Modifier::BOLD)),
        Line::from(""),
    ];
    if let Some(k) = key(Action::Select) {
        lines.push(Line::from(vec![Span::styled("Pick a track in the Library and press ", dim), Span::styled(k, widgets::accent(app))]));
    }
    if let Some(k) = key(Action::Search) {
        lines.push(Line::from(vec![Span::styled("or search the whole library with ", dim), Span::styled(k, widgets::accent(app))]));
    }
    lines
}

/// "MP3 · 320 kbps · 44.1 kHz · stereo · 7.2 MB"
fn tech(t: &Track) -> String {
    let mut parts = Vec::new();
    if !t.format.is_empty() {
        parts.push(t.format.clone());
    }
    if let Some(b) = t.bitrate {
        parts.push(format!("{b} kbps"));
    }
    if let Some(sr) = t.sample_rate {
        parts.push(if sr % 1000 == 0 { format!("{} kHz", sr / 1000) } else { format!("{:.1} kHz", sr as f32 / 1000.0) });
    }
    match t.channels {
        Some(1) => parts.push("mono".into()),
        Some(2) => parts.push("stereo".into()),
        Some(n) => parts.push(format!("{n} ch")),
        None => {}
    }
    if t.size > 0 {
        parts.push(if t.size >= 1 << 20 { format!("{:.1} MB", t.size as f64 / (1 << 20) as f64) } else { format!("{} KB", t.size / 1024) });
    }
    parts.push(fmt_duration(t.duration));
    parts.join(" · ")
}

/// "♥ favorite · 12 plays · 2 skips"
fn stats(app: &App, t: &Track) -> Vec<Span<'static>> {
    let dim = widgets::dim(app);
    let mut v = Vec::new();
    if app.is_favorite(t.id) {
        v.push(Span::styled(format!("{} favorite", app.icons.favorite), Style::new().fg(app.theme.accent2)));
        v.push(Span::styled(" · ", dim));
    }
    let plays = app.plays(t.id);
    v.push(Span::styled(
        match plays {
            0 => "never played".to_string(),
            1 => "1 play".to_string(),
            n => format!("{n} plays"),
        },
        Style::new().fg(app.theme.fg),
    ));
    let skips = app.state.stats(&t.path).skips;
    if skips > 0 {
        v.push(Span::styled(format!(" · {}", plural(skips as usize, "skip")), dim));
    }
    v
}

/// "track 3 of 12 · disc 1 of 2 · album 48:12", counting the album's tracks in the library.
fn album_line(app: &App, t: &Track) -> Option<String> {
    let album: Vec<&Track> = app.lib.tracks.iter().filter(|o| o.album == t.album && o.album_artist == t.album_artist).collect();
    let mut parts = Vec::new();
    if let Some(n) = t.track_no {
        let on_disc = album.iter().filter(|o| o.disc_no == t.disc_no).count();
        parts.push(if on_disc > 1 { format!("track {n} of {on_disc}") } else { format!("track {n}") });
    }
    let discs = album.iter().filter_map(|o| o.disc_no).max().unwrap_or(1);
    if let Some(d) = t.disc_no.filter(|_| discs > 1) {
        parts.push(format!("disc {d} of {discs}"));
    }
    if album.len() > 1 {
        parts.push(format!("album {}", fmt_duration(album.iter().map(|o| o.duration).sum())));
    }
    (!parts.is_empty()).then(|| parts.join(" · "))
}

/// "added 2 months ago · played yesterday · ReplayGain -6.5 dB"
fn history_line(app: &App, t: &Track) -> Option<String> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let mut parts = Vec::new();
    if t.mtime > 0 {
        parts.push(format!("added {}", ago(now.saturating_sub(t.mtime))));
    }
    let last = app.state.stats(&t.path).last_played;
    if last > 0 {
        parts.push(format!("played {}", ago(now.saturating_sub(last))));
    }
    if let Some(g) = t.rg_track_gain {
        parts.push(format!("ReplayGain {g:+.1} dB"));
    }
    (!parts.is_empty()).then(|| parts.join(" · "))
}

/// "just now", "5 min ago", "3 h ago", "yesterday", "4 days ago", "2 months ago", "3 years ago"
fn ago(secs: u64) -> String {
    let (min, h, d) = (secs / 60, secs / 3600, secs / 86_400);
    match () {
        _ if min == 0 => "just now".into(),
        _ if h == 0 => format!("{min} min ago"),
        _ if d == 0 => format!("{h} h ago"),
        _ if d == 1 => "yesterday".into(),
        _ if d < 60 => format!("{d} days ago"),
        _ if d < 730 => format!("{} months ago", d / 30),
        _ => format!("{} years ago", d / 365),
    }
}

/// Rows Up next takes to list up to `max` upcoming tracks, its border included.
pub(super) fn up_next_height(app: &App, max: usize) -> u16 {
    let per_track = if app.art.has_graphics() { 2 } else { 1 };
    app.queue.up_next(max).len().max(1) as u16 * per_track + 2
}

/// The tracks that play next: with a cover each when the terminal draws images (two rows: title and
/// length, then artist and album), else one row each; `selected` (counting from the next track) is
/// highlighted and kept in view. Returns where the covers go.
pub(super) fn up_next(buf: &mut Buffer, app: &App, rect: Rect, selected: Option<usize>) -> Vec<(Rect, TrackId)> {
    let q = &app.queue;
    let upcoming: Vec<&Track> = q.up_next(q.len()).iter().filter_map(|&i| q.tracks.get(i)).filter_map(|&id| app.track(id)).collect();
    let (th, dim) = (&app.theme, widgets::dim(app));
    let left: Duration = upcoming.iter().map(|t| t.duration).sum();
    let right = vec![Span::styled(format!("{} · {} left", plural(upcoming.len(), "track"), fmt_duration(left)), dim)];
    // as a popup (with a selection) it has the focus
    let block = widgets::titles(widgets::panel(app, selected.is_some()), vec![Span::raw(format!("{} Up next", app.icons.queue))], right, rect.width);
    let inner = block.inner(rect);
    block.render(rect, buf);
    let covers = app.art.has_graphics();
    let per_track = if covers { 2 } else { 1 };
    let mut out = Vec::new();
    let fits = (inner.height / per_track).max(1) as usize;
    let first = selected.map_or(0, |s| s.saturating_sub(fits - 1));
    for (row, (k, t)) in upcoming.iter().enumerate().skip(first).take(fits).enumerate() {
        let y = inner.y + row as u16 * per_track;
        let mut x = inner.x;
        if covers && inner.width >= 30 {
            out.push((Rect::new(x, y, 4, 2), t.id));
            x += 6;
        }
        let length = fmt_duration(t.duration);
        let length_w = width(&length) as u16;
        let text_w = inner.right().saturating_sub(x + length_w + 2);
        let title = Span::styled(t.title.clone(), Style::new().fg(th.fg).add_modifier(Modifier::BOLD));
        let by = vec![Span::styled(t.artist.clone(), Style::new().fg(th.accent2)), Span::styled(" · ", dim), Span::styled(t.album.clone(), dim)];
        if covers {
            widgets::line(buf, x, y, truncate_spans(vec![title], text_w as usize), text_w);
            widgets::line(buf, x, y + 1, truncate_spans(by, text_w as usize), text_w);
        } else {
            let mut row = vec![Span::styled(format!("{:>2}  ", k + 1), dim), title, Span::styled(" — ", dim)];
            row.extend(by);
            widgets::line(buf, x, y, truncate_spans(row, text_w as usize), text_w);
        }
        buf.set_stringn(inner.right().saturating_sub(length_w), y, &length, length_w as usize, dim);
        if selected == Some(k) {
            buf.set_style(Rect::new(x, y, inner.right().saturating_sub(x), per_track), Style::new().fg(th.sel_fg).bg(th.sel_bg));
        }
    }
    out
}

fn lyrics_pane(buf: &mut Buffer, app: &App, rect: Rect, hit: &mut Hit) {
    let dim = widgets::dim(app);
    let mut right = Vec::new();
    if let Some(ly) = &app.lyrics {
        let karaoke = ly.lines.iter().any(|l| !l.words.is_empty());
        let mut parts = vec![if karaoke { "karaoke" } else if ly.synced { "synced" } else { "plain" }.to_string()];
        if !ly.source.is_empty() {
            parts.push(ly.source.clone());
        }
        if app.lyrics_offset_ms != 0 {
            parts.push(format!("{:+} ms", app.lyrics_offset_ms));
        }
        right.push(Span::styled(parts.join(" · "), dim));
    }
    let block = widgets::titles(widgets::panel(app, false), vec![Span::raw(format!("{} Lyrics", app.icons.lyrics))], right, rect.width);
    let inner = block.inner(rect);
    block.render(rect, buf);
    if inner.is_empty() {
        return;
    }
    hit.lyrics = Some(inner);
    match &app.lyrics {
        None if app.lyrics_lookup.is_some() && app.now_playing().is_some_and(|t| app.lyrics_lookup.as_ref() == Some(&t.path)) => {
            widgets::empty_state(buf, inner, vec![Line::styled("Looking up lyrics on lrclib.net…", dim)]);
        }
        None => {
            let mut lines = vec![Line::styled("No lyrics", dim)];
            if app.now_playing().is_some() && app.cfg.lyrics.enabled {
                lines.push(Line::styled("(no .lrc file or embedded lyrics found)", dim));
                if let Some(k) = app.keymap.keys_for(Action::FetchLyrics).into_iter().next() {
                    lines.push(Line::styled(format!("{k}: look them up on lrclib.net"), dim));
                }
            }
            widgets::empty_state(buf, inner, lines);
        }
        Some(ly) if ly.lines.is_empty() => widgets::empty_state(buf, inner, vec![Line::styled("No lyrics", dim)]),
        Some(ly) if ly.synced && app.lyrics_following() => follow(buf, app, inner, ly),
        Some(ly) => scrolled(buf, app, rect, inner, ly),
    }
}

/// Synced lyrics following playback: the current line centered, bold, in `lyric_active`; the
/// others in `lyric`, fading with distance. A current line with word timings fills in karaoke
/// style: what has been sung in `lyric_active`, the rest in `lyric`.
fn follow(buf: &mut Buffer, app: &App, area: Rect, ly: &Lyrics) {
    let w = area.width as usize;
    let h = area.height as i32;
    // every line of the current timestamp lights up (an original line and its translation)
    let range = ly.current_range(app.position(), app.lyrics_offset_ms);
    let active = |i: usize| range.as_ref().is_some_and(|r| r.contains(&i));
    let anchor = range.as_ref().map_or(0, |r| r.start).min(ly.lines.len() - 1);
    let text = |i: usize| {
        let t = ly.lines[i].text.trim();
        if t.is_empty() && active(i) { "♪" } else { t }
    };
    let wrapped: Vec<Vec<String>> = (0..ly.lines.len()).map(|i| wrap(text(i), w)).collect();
    let rows = |i: usize| wrapped[i].len() as i32;
    let pos = app.position();
    let mut draw = |i: usize, y: i32| {
        let style = lyric_style(app, if active(i) { 0 } else { i.abs_diff(anchor) }, active(i));
        let sung = active(i).then(|| ly.sung_chars(i, pos, app.lyrics_offset_ms)).flatten();
        let sung = sung.map(|k| sung_per_row(&wrapped[i], &ly.lines[i].text, k));
        for (r, s) in wrapped[i].iter().enumerate() {
            let yy = y + r as i32;
            if (0..h).contains(&yy) {
                let y = area.y + yy as u16;
                match &sung {
                    Some(k) => karaoke_row(buf, app, area, y, s, k[r]),
                    None => aligned(buf, app, area, y, s, style),
                }
            }
        }
    };
    let anchor_y = h / 2 - rows(anchor) / 2;
    draw(anchor, anchor_y);
    let mut y = anchor_y;
    for i in (0..anchor).rev() {
        y -= rows(i);
        if y + rows(i) <= 0 {
            break;
        }
        draw(i, y);
    }
    let mut y = anchor_y + rows(anchor);
    for i in anchor + 1..ly.lines.len() {
        if y >= h {
            break;
        }
        draw(i, y);
        y += rows(i);
    }
}

/// Plain lyrics (or synced ones the user scrolled): from lyric line `app.lyrics_scroll` on (never
/// scrolled past the last page), with a scrollbar.
fn scrolled(buf: &mut Buffer, app: &App, outer: Rect, inner: Rect, ly: &Lyrics) {
    let cur = if ly.synced { ly.current(app.position(), app.lyrics_offset_ms) } else { None };
    let wrap_w = |w: u16| {
        ly.lines.iter().enumerate().flat_map(|(i, l)| wrap(l.text.trim(), w as usize).into_iter().map(move |s| (i, s))).collect::<Vec<_>>()
    };
    let mut rows = wrap_w(inner.width);
    let (area, col) = widgets::scroll_split(app, outer, inner, rows.len() > inner.height as usize);
    if area.width != inner.width {
        rows = wrap_w(area.width);
    }
    let first = rows.iter().position(|(i, _)| *i >= app.lyrics_scroll as usize).unwrap_or(rows.len());
    let offset = first.min(rows.len().saturating_sub(area.height as usize));
    let plain = Style::new().fg(if ly.synced { app.theme.lyric } else { app.theme.fg });
    for (k, (i, s)) in rows.iter().skip(offset).take(area.height as usize).enumerate() {
        let style = if cur == Some(*i) { lyric_style(app, 0, true) } else { plain };
        aligned(buf, app, area, area.y + k as u16, s, style);
    }
    widgets::scrollbar(buf, app, col, rows.len(), offset, false);
}

fn aligned(buf: &mut Buffer, app: &App, area: Rect, y: u16, s: &str, style: Style) {
    let x = aligned_x(app, area, s);
    buf.set_stringn(x, y, s, area.right().saturating_sub(x) as usize, style);
}

fn aligned_x(app: &App, area: Rect, s: &str) -> u16 {
    match app.cfg.ui.lyrics_align {
        Align::Center => area.x + (area.width.saturating_sub(width(s) as u16)) / 2,
        Align::Left => area.x,
    }
}

/// How many characters of each row of `text` wrapped into `rows` are among its first `sung`.
fn sung_per_row(rows: &[String], text: &str, sung: usize) -> Vec<usize> {
    let chars: Vec<char> = text.chars().collect();
    let mut before = 0; // characters of the text before this row
    rows.iter()
        .map(|row| {
            let n = row.chars().count();
            let lit = sung.saturating_sub(before).min(n);
            before += n;
            if chars.get(before) == Some(&' ') {
                before += 1; // the space the row was broken at
            }
            lit
        })
        .collect()
}

/// A row of the karaoke line: its first `sung` characters lit, the rest in the plain lyric color.
fn karaoke_row(buf: &mut Buffer, app: &App, area: Rect, y: u16, s: &str, sung: usize) {
    let x = aligned_x(app, area, s);
    let split = s.char_indices().nth(sung).map_or(s.len(), |(b, _)| b);
    let (x, _) = buf.set_stringn(x, y, &s[..split], area.right().saturating_sub(x) as usize, lyric_style(app, 0, true));
    let rest = Style::new().fg(app.theme.lyric).add_modifier(Modifier::BOLD);
    buf.set_stringn(x, y, &s[split..], area.right().saturating_sub(x) as usize, rest);
}

/// `lyric_active` + bold for the current line; `lyric` for the others, blended toward the
/// background with distance (dimmed instead when the colors aren't RGB).
fn lyric_style(app: &App, distance: usize, active: bool) -> Style {
    let th = &app.theme;
    if active {
        return Style::new().fg(th.lyric_active).add_modifier(Modifier::BOLD);
    }
    let t = distance.saturating_sub(1).min(4) as f32 / 6.0;
    match blend(th.lyric, th.bg, t) {
        Some(c) => Style::new().fg(c),
        None if distance >= 3 => Style::new().fg(th.lyric).add_modifier(Modifier::DIM),
        None => Style::new().fg(th.lyric),
    }
}

/// `a` moved toward `b` by `t` (0..=1), for RGB colors.
fn blend(a: Color, b: Color, t: f32) -> Option<Color> {
    match (a, b) {
        (Color::Rgb(r1, g1, b1), Color::Rgb(r2, g2, b2)) => {
            let mix = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
            Some(Color::Rgb(mix(r1, r2), mix(g1, g2), mix(b1, b2)))
        }
        _ => None,
    }
}

/// The big visualizer, centered; returns its band count (what `app.vis_bands` should be).
fn visualizer(buf: &mut Buffer, app: &App, rect: Rect) -> usize {
    let right = vec![Span::styled(app.vis_mode.label(), widgets::accent(app))];
    let block = widgets::titles(widgets::panel(app, false), vec![Span::raw("Visualizer")], right, rect.width);
    let inner = block.inner(rect);
    block.render(rect, buf);
    let cfg = &app.cfg.visualizer;
    let n = band_count(inner.width, cfg);
    if inner.is_empty() {
        return n;
    }
    let per = (cfg.bar_width + cfg.bar_gap).max(1);
    let used = ((n as u16).saturating_mul(per)).saturating_sub(cfg.bar_gap).clamp(1, inner.width);
    let area = if cfg.bars == 0 { Rect { x: inner.x + (inner.width - used) / 2, width: used, ..inner } } else { inner };
    if !app.analyzer.active() && app.vis_mode != VisMode::Cassette {
        let base = "▁".repeat(inner.width as usize);
        buf.set_stringn(inner.x, inner.bottom() - 1, base, inner.width as usize, Style::new().fg(app.theme.border));
    }
    Visualizer { analyzer: &app.analyzer, cfg, theme: &app.theme, mode: app.vis_mode }.render(area, buf);
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blending() {
        assert_eq!(blend(Color::Rgb(200, 100, 0), Color::Rgb(0, 0, 0), 0.5), Some(Color::Rgb(100, 50, 0)));
        assert_eq!(blend(Color::Rgb(200, 100, 0), Color::Rgb(0, 0, 0), 0.0), Some(Color::Rgb(200, 100, 0)));
        assert_eq!(blend(Color::DarkGray, Color::Reset, 0.5), None);
    }

    #[test]
    fn karaoke_highlight_carries_across_wrapped_rows() {
        let text = "Never gonna give you up";
        let rows = wrap(text, 12);
        assert_eq!(rows, ["Never gonna", "give you up"]);
        let per = |k| sung_per_row(&rows, text, k);
        assert_eq!([per(0), per(5), per(11), per(12), per(15), per(23)], [[0, 0], [5, 0], [11, 0], [11, 0], [11, 3], [11, 11]]);
    }

    #[test]
    fn ago_reads_naturally() {
        let secs = [0, 59, 60, 3599, 3600, 86_399, 86_400, 172_800, 5_184_000, 63_072_000];
        let want = ["just now", "just now", "1 min ago", "59 min ago", "1 h ago", "23 h ago", "yesterday", "2 days ago", "2 months ago", "2 years ago"];
        assert_eq!(secs.map(ago), want);
    }

    #[test]
    fn tech_line() {
        let t = Track {
            format: "MP3".into(),
            bitrate: Some(320),
            sample_rate: Some(44100),
            channels: Some(2),
            size: 7 << 20,
            duration: std::time::Duration::from_secs(185),
            ..Track::default()
        };
        assert_eq!(tech(&t), "MP3 · 320 kbps · 44.1 kHz · stereo · 7.0 MB · 3:05");
    }
}
