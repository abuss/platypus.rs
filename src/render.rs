use ratatui::Frame;

use crate::app::{App, SplitDir};

/// Keep cursor visible in a no-wrap viewport; returns new (scroll_row, scroll_col).
/// `area` is the viewport area (rows, cols), `scroll` the current scroll.
pub fn clamp_scroll(
    cursor_row: usize,
    cursor_col: usize,
    area: (u16, u16),
    scroll: (usize, usize),
) -> (usize, usize) {
    let rows = area.0 as usize;
    let cols = area.1 as usize;
    let (mut sr, mut sc) = scroll;
    if rows == 0 {
        sr = 0;
    } else if cursor_row < sr {
        sr = cursor_row;
    } else if cursor_row >= sr + rows {
        sr = cursor_row + 1 - rows;
    }
    if cols == 0 {
        sc = 0;
    } else if cursor_col < sc {
        sc = cursor_col;
    } else if cursor_col >= sc + cols {
        sc = cursor_col + 1 - cols;
    }
    (sr, sc)
}

/// Rows the editor viewport actually paints: total height minus the status
/// row, the echo row, and the tab row (when >=2 buffers). The single source
/// of truth — draw(), apply_resize(), App::viewport_rows() and the scroll
/// clamp all derive from here so they cannot drift apart.
pub fn view_height(total_h: u16, tabs_on: bool) -> usize {
    (total_h as usize).saturating_sub(2 + tabs_on as usize)
}

/// The full-screen geometry for one frame: tab row, sidebar split, gutter
/// columns, editor viewport. draw() and mouse hit-testing both consume this,
/// so the two can never diverge (the scroll-height bug class, 2026-11-05).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Layout {
    pub tabs_on: bool,
    pub ed_top: u16,
    pub view_rows: usize,
    /// sidebar width as drawn; the editor content starts at this column
    pub ed_x: u16,
    pub ed_w: u16,
    /// line-number column incl. its trailing space
    pub gutter_w: u16,
    /// git gutter column, 1 when the doc is in a repo and enabled (#13)
    pub git_w: u16,
    /// diagnostic badge column (2 when the doc has any diagnostic)
    pub badge_w: u16,
    pub status_y: u16,
    /// terminal pane start row (0 when no terminal)
    pub terminal_y: u16,
    /// terminal pane height (0 when hidden or no terminal)
    pub terminal_h: u16,
    /// Split-view geometry (#16). When `Some`, the scalar fields above
    /// (`ed_x/ed_top/ed_w/view_rows/gutter_w/badge_w/git_w`) describe the
    /// FOCUSED pane exactly, so all draw/cursor/popup code keeps working;
    /// `other` carries the non-focused pane. `status_y` still marks the
    /// true bottom row.
    pub split: Option<SplitGeom>,
}

/// One pane of a split: full rect plus that pane's own gutter columns —
/// each pane shows a different doc, so each sizes its own gutter (#16).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PaneGeom {
    pub x: u16,
    pub y: u16,
    pub w: u16,
    pub h: u16,
    pub gutter_w: u16,
    pub badge_w: u16,
    pub git_w: u16,
}

/// The split part of `Layout`: the NON-focused pane plus divider position.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SplitGeom {
    pub other: PaneGeom, // the NON-focused pane
    pub divider: u16,    // divider column (H) / row (V), absolute
    pub dir: crate::app::SplitDir,
}

/// Is a split possible in `usable` cells, and where does the divider go?
/// `None` when two minimum panes + divider don't fit. Shared by layout()
/// and App::viewport_rows() — single source for "can we split, where" (#16).
pub fn clamp_split_at(at: u16, usable: u16, dir: crate::app::SplitDir) -> Option<u16> {
    let min = match dir {
        SplitDir::Horizontal => crate::app::SPLIT_MIN_COLS,
        SplitDir::Vertical => crate::app::SPLIT_MIN_ROWS,
    };
    if usable < 2 * min + 1 {
        None
    } else {
        Some(at.clamp(min, usable - min - 1))
    }
}

/// Height of the focused pane when `total_view` editor rows are split
/// (Horizontal leaves it alone; Vertical uses `at` for the top pane).
/// Shared by layout() and App::viewport_rows() (#16).
pub fn focused_rows(total_view: usize, dir: SplitDir, at: u16, focused_second: bool) -> usize {
    match dir {
        SplitDir::Horizontal => total_view,
        SplitDir::Vertical => {
            if focused_second {
                total_view.saturating_sub(at as usize + 1)
            } else {
                at as usize
            }
        }
    }
}

/// (gutter_w, badge_w, git_w) for doc `doc_idx` — the width math that used
/// to sit inline in layout(), now reusable per split pane. Recomputed per
/// frame per pane: cheap, no caching needed (ponytail: revisit only if
/// profiling ever blames it).
fn pane_cols(app: &App, doc_idx: usize) -> (u16, u16, u16) {
    let doc = &app.docs[doc_idx];
    let gutter_w = if app.show_line_numbers {
        let max_line = doc.rope.len_lines().saturating_sub(1);
        max_line.to_string().len().max(2) as u16 + 1 // +1 for space after gutter
    } else {
        0
    };
    // badge column stays reserved for ANY diagnostic, so text never shifts
    // while scrolling (spec 2026-11-04, gutter stability)
    let badge_w: u16 = if doc.lsp_diags.is_empty() { 0 } else { 2 };
    // git gutter column (#13): stable once we know the doc lives in a repo
    // (branch_cache is refreshed every frame), so text never shifts later
    let git_w: u16 = if app.config.editor.git_gutter
        && doc
            .path
            .as_ref()
            .and_then(|p| app.branch_cache.get(p))
            .map(|b| b.is_some())
            .unwrap_or(false)
    {
        1
    } else {
        0
    };
    (gutter_w, badge_w, git_w)
}

pub fn layout(area: ratatui::layout::Rect, app: &crate::app::App) -> Layout {
    // a tab row costs one row only when there are at least two buffers to show
    let tabs_on = app.docs.len() >= 2;
    let ed_top_total: u16 = if tabs_on { 1 } else { 0 };
    let mut ed_top = ed_top_total;
    // lazygit overlay (issue #53) outranks everything: it covers EVERY view
    // row and the editor area goes to zero. A shell pane underneath — visible
    // or not — just waits for the overlay to close.
    // Terminal pane: visible rows directly above the status bar
    let base_view = view_height(area.height, tabs_on);
    let (terminal_h, terminal_y) = if app.git_pane.as_ref().is_some_and(|g| g.visible) {
        (base_view as u16, ed_top)
    } else if let Some(term) = &app.terminal {
        if term.visible {
            let max_h = (area.height.saturating_sub(2)) / 2;
            let h = term.height.min(max_h).max(1);
            let y = area.height.saturating_sub(2 + h);
            (h, y)
        } else {
            (0, 0)
        }
    } else {
        (0, 0)
    };
    // Editor rows: total minus status(1) + echo(1) + tab row + terminal
    let total_view = base_view.saturating_sub(terminal_h as usize);
    let mut view_rows = total_view;
    // sidebar occupies the left edge; the editor gets what is left over
    let mut ed_x = app
        .sidebar
        .as_ref()
        .map(|s| s.width.min(area.width.saturating_sub(1)))
        .unwrap_or(0);
    let mut ed_w = area.width.saturating_sub(ed_x);
    // per-doc gutter columns; the unsplit editor shows the active doc
    let (mut gutter_w, mut badge_w, mut git_w) = pane_cols(app, app.active);
    // Split geometry (#16): when a second pane is open, the scalar fields
    // above are overwritten with the FOCUSED pane's rect (draw/cursor/popup
    // code stays pane-agnostic) and the other pane travels in `split`.
    let mut split = None;
    if let Some(i_b) = app.panes[1] {
        let dir = app.split_dir;
        let i_a = app.panes[0].unwrap_or(app.active);
        // Stale-slot tolerance (#16): close_buffer never repairs pane slots
        // (that is Task 5's job), so either slot can hold a doc index past
        // the end of `docs`. Treat that as no split — never index it.
        if app.docs.get(i_a).is_some() && app.docs.get(i_b).is_some() {
            let usable = match dir {
                SplitDir::Horizontal => ed_w,
                SplitDir::Vertical => total_view as u16,
            };
            if let Some(at) = clamp_split_at(app.split_at, usable, dir) {
                let second = app.pane_focus == 1;
                let (aw, ah, bw, bh) = match dir {
                    SplitDir::Horizontal => {
                        (at, total_view as u16, ed_w - at - 1, total_view as u16)
                    }
                    SplitDir::Vertical => (
                        ed_w,
                        at,
                        ed_w,
                        (total_view as u16).saturating_sub(at + 1),
                    ),
                };
                let (ag, ab, agt) = pane_cols(app, i_a);
                let (bg, bb, bgt) = pane_cols(app, i_b);
                let a = PaneGeom {
                    x: ed_x,
                    y: ed_top,
                    w: aw,
                    h: ah,
                    gutter_w: ag,
                    badge_w: ab,
                    git_w: agt,
                };
                let b = PaneGeom {
                    x: if dir == SplitDir::Horizontal {
                        ed_x + at + 1
                    } else {
                        ed_x
                    },
                    y: if dir == SplitDir::Vertical {
                        ed_top + at + 1
                    } else {
                        ed_top
                    },
                    w: bw,
                    h: bh,
                    gutter_w: bg,
                    badge_w: bb,
                    git_w: bgt,
                };
                let divider = if dir == SplitDir::Horizontal {
                    ed_x + at
                } else {
                    ed_top + at
                };
                let focused = if second { b } else { a };
                ed_x = focused.x;
                ed_w = focused.w;
                ed_top = focused.y;
                view_rows = focused_rows(total_view, dir, at, second);
                gutter_w = focused.gutter_w;
                badge_w = focused.badge_w;
                git_w = focused.git_w;
                split = Some(SplitGeom {
                    other: if second { a } else { b },
                    divider,
                    dir,
                });
            }
        }
    }
    // status_y never moves: computed from the UNsplit top row + row budget
    Layout {
        tabs_on,
        ed_top,
        view_rows,
        ed_x,
        ed_w,
        gutter_w,
        git_w,
        badge_w,
        status_y: ed_top_total + total_view as u16 + terminal_h,
        terminal_y,
        terminal_h,
        split,
    }
}

/// After a terminal size change: recompute every doc's scroll so the cursor
/// stays visible; degenerate sizes clamp to (0,0).
pub fn apply_resize(app: &mut crate::app::App, size: (u16, u16)) {
    app.last_size = size;
    // Compute editor width accounting for sidebar (same as draw does)
    let sidebar_x = app
        .sidebar
        .as_ref()
        .map(|s| s.width.min(size.0.saturating_sub(1)))
        .unwrap_or(0);
    // Match layout()'s terminal_h formula exactly so scroll clamping and
    // painting can never disagree about how many editor rows are visible.
    if let Some(menu) = &mut app.palette_menu {
        crate::app::keep_palette_selection_visible(menu, size.1);
    }
    let terminal_h = if app.git_pane.as_ref().is_some_and(|g| g.visible) {
        view_height(size.1, app.docs.len() >= 2) as u16
    } else {
        app.terminal
            .as_ref()
            .filter(|t| t.visible)
            .map(|t| t.height.min(((size.1.saturating_sub(2)) / 2).max(1)))
            .unwrap_or(0)
    };
    let vh = view_height(size.1, app.docs.len() >= 2).saturating_sub(terminal_h as usize) as u16;
    let view = (vh, size.0.saturating_sub(sidebar_x));
    for doc in app.docs.iter_mut() {
        doc.cursor = doc.cursor.min(doc.rope.len_chars());
        let row = doc.rope.char_to_line(doc.cursor);
        let col = doc.cursor - doc.rope.line_to_char(row);
        (doc.scroll_row, doc.scroll_col) =
            clamp_scroll(row, col, view, (doc.scroll_row, doc.scroll_col));
    }
    // Resize terminal pane cols to match screen width; clamp height to half the screen.
    if let Some(term) = &mut app.terminal {
        let max_h = ((size.1.saturating_sub(2)) / 2).max(3);
        let new_h = term.height.min(max_h).max(3);
        term.resize(size.0, new_h);
    }
    // The lazygit overlay keeps its full-view-row geometry on resize (issue #53).
    if let Some(git) = &mut app.git_pane {
        let tabs = if app.docs.len() >= 2 { 1 } else { 0 };
        let h = size.1.saturating_sub(2 + tabs).max(3);
        git.resize(size.0, h);
    }
}

/// Cell-safe char: control chars (e.g. a TAB in a filename or pasted
/// palette input) would flush to the TTY raw and be re-expanded there,
/// desyncing every later paint (2026-11-05 overlap bug). UI strings map
/// them to a space; the editor loop expands tabs deliberately instead.
fn cell_safe(ch: char) -> char {
    if ch.is_control() { ' ' } else { ch }
}

/// Char-index -> display-column table for one line (tab-expansion aware;
/// same 8-col stop rule the editor loop paints with). None = no tabs, so
/// display col == char col (fast path for the common case). Entry i is the
/// display column of char i; the last entry is the line's display width.
fn display_map(chars: &[char]) -> Option<Vec<u32>> {
    chars.iter().any(|c| *c == '\t').then(|| {
        let mut map = Vec::with_capacity(chars.len() + 1);
        let mut d = 0u32;
        for &ch in chars {
            map.push(d);
            if ch == '\t' {
                d += 8 - (d % 8);
            } else {
                d += 1;
            }
        }
        map.push(d);
        map
    })
}

fn dcol(map: &Option<Vec<u32>>, col: usize) -> usize {
    match map {
        None => col,
        Some(m) => m[col.min(m.len() - 1)] as usize,
    }
}

/// Paint char-column style spans (tree-sitter syntax or captured preview
/// styles) onto one editor line row.
#[allow(clippy::too_many_arguments)]
fn paint_line_spans(
    buf: &mut ratatui::buffer::Buffer,
    ed_x: u16,
    gutter_w: u16,
    y: u16,
    line_start: usize,
    avail: usize,
    dmap: &Option<Vec<u32>>,
    line_idx: usize,
    spans: &[crate::syntax::FrameSpan],
) {
    for span in spans {
        if span.line != line_idx {
            continue;
        }
        let a = dcol(dmap, span.col).max(line_start);
        let b = dcol(dmap, span.end_col).min(line_start + avail);
        for d in a..b {
            buf[(ed_x + (d - line_start) as u16 + gutter_w, y)].set_style(span.style);
        }
    }
}

/// Visible chars of a rope line (newline stripped) — input for display_map.
fn line_chars(doc: &crate::document::Document, line_idx: usize) -> Vec<char> {
    if line_idx >= doc.rope.len_lines() {
        return Vec::new();
    }
    doc.rope
        .line(line_idx)
        .chars()
        .take_while(|c| *c != '\n')
        .collect()
}

/// Paint one editor pane: base colors, gutter columns, text, syntax spans
/// and selection for doc `doc_idx` inside `g` (#16). This is exactly what
/// draw() used to do inline for the single editor, parameterized purely by
/// the pane's geometry so both halves of a split get the same treatment.
/// `focused` picks the caret story: the focused pane owns the hardware
/// cursor, so an unfocused pane dims its caret cell and drops the
/// cursor-line gutter emphasis instead.
fn paint_pane(
    buf: &mut ratatui::buffer::Buffer,
    app: &App,
    g: PaneGeom,
    doc_idx: usize,
    focused: bool,
) {
    let doc = match app.docs.get(doc_idx) {
        Some(d) => d,
        None => return, // stale pane slot: nothing to paint
    };
    let gutters = g.gutter_w + g.badge_w + g.git_w;
    let avail = (g.w as usize).saturating_sub(gutters as usize);
    let cur_row = doc.rope.char_to_line(doc.cursor.min(doc.rope.len_chars()));

    // base fg/bg for the whole pane area (gutter incl., cells past EOL);
    // everything below patches on top. Style::default() in dark = no-op.
    buf.set_style(
        ratatui::layout::Rect {
            x: g.x,
            y: g.y,
            width: g.w,
            height: g.h,
        },
        app.palette.default,
    );

    for row in 0..g.h as usize {
        let y = row as u16 + g.y; // content rows start below the tab row when shown
        let line_idx = doc.scroll_row + row;
        if line_idx >= doc.rope.len_lines() {
            break;
        }

        // draw line number in gutter
        if g.gutter_w > 0 {
            let lineno_str = (line_idx + 1).to_string();
            for (i, ch) in lineno_str.chars().enumerate() {
                let cell = &mut buf[(g.x + g.badge_w + g.git_w + i as u16, y)];
                cell.set_char(ch);
                cell.set_style(app.palette.line_no);
                if focused && line_idx == cur_row {
                    cell.set_style(app.palette.current_line_no);
                }
            }
        }

        // draw badge (severity char + space) for worst diagnostic on this line
        if g.badge_w > 0 {
            if let Some(worst) = doc
                .lsp_diags
                .iter()
                .filter(|d| d.line == line_idx)
                .min_by_key(|d| d.severity)
            {
                let (ch, style) = match worst.severity {
                    1 => ('E', app.palette.diag_error),
                    2 => ('W', app.palette.diag_warn),
                    3 => ('I', app.palette.diag_info),
                    _ => ('H', app.palette.diag_hint),
                };
                buf[(g.x, y)].set_char(ch).set_style(style);
                buf[(g.x + 1, y)].set_char(' ');
            }
        }

        // git gutter mark (#13): colored bar left of the line number.
        // Deleted boundary marks at EOF land on a row past the doc and stay
        // invisible — the row simply does not exist.
        if g.git_w > 0 {
            if let Some(m) = doc.git_marks.iter().find(|m| m.line0 == line_idx) {
                let color = match m.kind {
                    crate::git::MarkKind::Added => ratatui::style::Color::Green,
                    crate::git::MarkKind::Modified => ratatui::style::Color::Yellow,
                    crate::git::MarkKind::Deleted => ratatui::style::Color::Red,
                };
                buf[(g.x + g.badge_w, y)]
                    .set_char('▍')
                    .set_style(ratatui::style::Style::default().fg(color));
            }
        }

        let line = doc.rope.line(line_idx);
        // Tabs are EXPANDED into cells here, never passed through: a raw '\t'
        // flushes as a real TAB, the terminal jumps to the next 8-col stop
        // while the app counted one cell, and every later diff frame paints
        // at wrong columns — the "text overlap/scramble" on tab-indented Go
        // (2026-11-05). Spans/selection/caret/find map through the same
        // per-line table so their colors and positions follow the text.
        let vis: Vec<char> = line.chars().take_while(|c| *c != '\n').collect();
        let dmap = display_map(&vis);
        let s = dcol(&dmap, doc.scroll_col.min(vis.len()));
        {
            let mut d0 = 0u32; // display column of the current char's first cell
            for &ch in &vis {
                let cells = if ch == '\t' { 8 - (d0 % 8) } else { 1 };
                for k in 0..cells {
                    let d = (d0 + k) as usize;
                    if d >= s && (d - s) < avail {
                        buf[(g.x + (d - s) as u16 + gutters, y)].set_char(if ch == '\t' {
                            ' '
                        } else {
                            ch
                        });
                    }
                }
                d0 += cells;
            }
        }

        // paint syntax frame spans for this line
        if let Some(syntax) = &doc.syntax {
            paint_line_spans(buf, g.x, gutters, y, s, avail, &dmap, line_idx, syntax.spans());
        }
        // preview buffers carry glow's colors as captured style ranges; once
        // the buffer is edited the coords no longer match the render, so drop
        // them (they come back on the next :preview re-render)
        if !doc.dirty {
            paint_line_spans(
                buf,
                g.x,
                gutters,
                y,
                s,
                avail,
                &dmap,
                line_idx,
                &doc.preview_styles,
            );
        }
    }

    // selection: blue background over the visible part of the range
    if let Some((sel_start, sel_end)) = doc.selection() {
        for row in 0..g.h as usize {
            let y = row as u16 + g.y;
            let line_idx = doc.scroll_row + row;
            if line_idx >= doc.rope.len_lines() {
                break;
            }
            let line_start = doc.rope.line_to_char(line_idx);
            let line_end = if line_idx + 1 < doc.rope.len_lines() {
                doc.rope.line_to_char(line_idx + 1)
            } else {
                doc.rope.len_chars()
            };
            let from = sel_start.max(line_start);
            let to = sel_end.min(line_end);
            let vis = line_chars(doc, line_idx);
            let dmap = display_map(&vis);
            let s = dcol(&dmap, doc.scroll_col.min(vis.len()));
            for off in from..to {
                let d = dcol(&dmap, off - line_start);
                if d >= s && (d - s) < avail {
                    buf[(g.x + ((d - s) as u16) + gutters, y)].set_style(app.palette.selection);
                }
            }
        }
    }

    // Inactive pane: no hardware cursor, so mark its caret cell with DIM.
    if !focused
        && cur_row >= doc.scroll_row
        && cur_row < doc.scroll_row + g.h as usize
        && avail > 0
    {
        let line_start = doc.rope.line_to_char(cur_row);
        let vis = line_chars(doc, cur_row);
        let dmap = display_map(&vis);
        let s = dcol(&dmap, doc.scroll_col.min(vis.len()));
        let d = dcol(&dmap, (doc.cursor - line_start).min(vis.len()));
        if d >= s && (d - s) < avail {
            buf[(
                g.x + (d - s) as u16 + gutters,
                g.y + (cur_row - doc.scroll_row) as u16,
            )]
                .set_style(
                    ratatui::style::Style::default().add_modifier(ratatui::style::Modifier::DIM),
                );
        }
    }
}

/// Command-palette popup geometry — shared by render_palette and the click
/// hit-testing (#11) so a click always lands on what was painted.
pub(crate) struct PopGeom {
    pub(crate) x0: u16,
    pub(crate) y0: u16,
    pub(crate) w: u16,
    pub(crate) h: u16,
    pub(crate) show_n: usize,
}

fn palette_filter_line(menu: &crate::app::PaletteMenu) -> String {
    match menu.kind {
        crate::app::PaletteKind::Help(context) => {
            let label = match context {
                crate::app::HelpContext::Edit => "Edit",
                crate::app::HelpContext::Action => "Action",
                crate::app::HelpContext::Prompt => "Prompt",
                crate::app::HelpContext::Sidebar => "Sidebar",
                crate::app::HelpContext::Terminal => "Terminal",
            };
            if menu.filter.is_empty() {
                format!("Help: {label}")
            } else {
                format!("Help: {label} > {}", menu.filter)
            }
        }
        _ => format!("> {}", menu.filter),
    }
}

fn row_hint(it: &crate::app::PaletteRow, keys: &crate::keymap::KeyMap) -> String {
    match it.cmd {
        Some(c) => crate::keymap::key_hint(c, keys, it.default_hint),
        None => it.default_hint.map(|s| s.to_string()),
    }
    .unwrap_or_default()
}

fn fit_column(text: &str, width: usize) -> String {
    let mut value: String = text.chars().take(width).collect();
    value.extend(std::iter::repeat_n(' ', width.saturating_sub(value.chars().count())));
    value
}

fn palette_row_line(
    it: &crate::app::PaletteRow,
    keys: &crate::keymap::KeyMap,
    inner_w: usize,
    kind: crate::app::PaletteKind,
) -> String {
    let hint = row_hint(it, keys);
    if matches!(kind, crate::app::PaletteKind::Recent) {
        let name: String = it.name.chars().take(40).collect();
        let desc: String = it.desc.chars().take(28).collect();
        return format!("{:<16}{:<28}{}", name, desc, hint);
    }
    let name_w = inner_w * 35 / 100;
    let desc_w = inner_w * 50 / 100;
    let hint_w = inner_w - name_w - desc_w;
    format!(
        "{}{}{}",
        fit_column(&it.name, name_w),
        fit_column(&it.desc, desc_w),
        fit_column(&hint, hint_w)
    )
}

pub(crate) fn popup_geom(
    area: ratatui::layout::Rect,
    app: &App,
    menu: &crate::app::PaletteMenu,
) -> PopGeom {
    let show_n = crate::app::palette_window_rows(area.height, menu.kind).min(menu.rows.len());
    // Height: border-top + filter + rows + border-bottom
    let h = (show_n as u16 + 3)
        .min(area.height.saturating_sub(2))
        .max(3)
        .min(area.height);
    let (w, y0) = if matches!(menu.kind, crate::app::PaletteKind::Recent) {
        let mut content_w = palette_filter_line(menu).chars().count();
        for it in menu.rows[menu.top..].iter().take(show_n) {
            let name: String = it.name.chars().take(40).collect();
            let desc: String = it.desc.chars().take(28).collect();
            let hint = row_hint(it, &app.config.keys);
            content_w = content_w.max(format!("{:<16}{:<28}{}", name, desc, hint).chars().count());
        }
        let w = (content_w as u16 + 2)
            .min(area.width.saturating_sub(2))
            .max(4)
            .min(area.width);
        (w, (area.height.saturating_sub(h)) / 2)
    } else {
        let w = ((area.width as u32 * 50 / 100) as u16)
            .max(4)
            .min(area.width);
        // Top-center, with one row of breathing room when it fits.
        (w, u16::from(h < area.height))
    };
    PopGeom {
        x0: (area.width.saturating_sub(w)) / 2,
        y0,
        w,
        h,
        show_n,
    }
}

fn render_palette(buf: &mut ratatui::buffer::Buffer, area: ratatui::layout::Rect, app: &App) {
    let menu = match &app.palette_menu {
        Some(m) => m,
        None => return,
    };

    let g = popup_geom(area, app, menu);
    let (pop_w, pop_h, x0, y0, show_n) = (g.w, g.h, g.x0, g.y0, g.show_n);

    let inner_w = (pop_w.saturating_sub(2)) as usize;
    let row_strings: Vec<String> = menu.rows[menu.top..]
        .iter()
        .take(show_n)
        .map(|it| palette_row_line(it, &app.config.keys, inner_w, menu.kind))
        .collect();
    let filter_line = palette_filter_line(menu);

    let sel_style = app.palette.palette_sel;

    // Draw border
    let x1 = x0 + pop_w.saturating_sub(1);
    let y1 = y0 + pop_h.saturating_sub(1);
    // top row
    if y0 < area.height && x0 < area.width {
        buf[(x0, y0)].reset();
        buf[(x0, y0)]
            .set_char('┌')
            .set_style(ratatui::style::Style::default());
    }
    for x in (x0 + 1)..x1 {
        if y0 < area.height && x < area.width {
            buf[(x, y0)].reset();
            buf[(x, y0)]
                .set_char('─')
                .set_style(ratatui::style::Style::default());
        }
    }
    if y0 < area.height && x1 < area.width {
        buf[(x1, y0)].reset();
        buf[(x1, y0)]
            .set_char('┐')
            .set_style(ratatui::style::Style::default());
    }
    // bottom row
    if y1 < area.height && x0 < area.width {
        buf[(x0, y1)].reset();
        buf[(x0, y1)]
            .set_char('└')
            .set_style(ratatui::style::Style::default());
    }
    for x in (x0 + 1)..x1 {
        if y1 < area.height && x < area.width {
            buf[(x, y1)].reset();
            buf[(x, y1)]
                .set_char('─')
                .set_style(ratatui::style::Style::default());
        }
    }
    if y1 < area.height && x1 < area.width {
        buf[(x1, y1)].reset();
        buf[(x1, y1)]
            .set_char('┘')
            .set_style(ratatui::style::Style::default());
    }
    // sides
    for y in (y0 + 1)..y1 {
        if y < area.height && x0 < area.width {
            buf[(x0, y)].reset();
            buf[(x0, y)]
                .set_char('│')
                .set_style(ratatui::style::Style::default());
        }
        if y < area.height && x1 < area.width {
            buf[(x1, y)].reset();
            buf[(x1, y)]
                .set_char('│')
                .set_style(ratatui::style::Style::default());
        }
    }

    // Filter line (y0 + 1)
    let fy = y0 + 1;
    if fy < area.height {
        let inner_w = (pop_w.saturating_sub(2)) as usize;
        for (i, ch) in filter_line.chars().map(cell_safe).take(inner_w).enumerate() {
            let x = x0 + 1 + i as u16;
            if x < x1 {
                buf[(x, fy)].reset();
                buf[(x, fy)]
                    .set_char(ch)
                    .set_style(ratatui::style::Style::default());
            }
        }
        // clear remainder
        for i in filter_line.chars().count()..inner_w {
            let x = x0 + 1 + i as u16;
            if x < x1 {
                buf[(x, fy)].reset();
                buf[(x, fy)]
                    .set_char(' ')
                    .set_style(ratatui::style::Style::default());
            }
        }
    }

    // Item rows starting at y0+2
    for (idx, row_str) in row_strings.iter().enumerate() {
        let ry = y0 + 2 + idx as u16;
        if ry >= y1 || ry >= area.height {
            break;
        }
        let style = if menu.top + idx == menu.sel {
            sel_style
        } else {
            ratatui::style::Style::default()
        };
        let inner_w = (pop_w.saturating_sub(2)) as usize;
        for (i, ch) in row_str.chars().map(cell_safe).take(inner_w).enumerate() {
            let x = x0 + 1 + i as u16;
            if x < x1 {
                buf[(x, ry)].reset();
                buf[(x, ry)].set_char(ch).set_style(style);
            }
        }
        // clear remainder
        for i in row_str.chars().count()..inner_w {
            let x = x0 + 1 + i as u16;
            if x < x1 {
                buf[(x, ry)].reset();
                buf[(x, ry)].set_char(' ').set_style(style);
            }
        }
    }
}

/// One rendered tab row: the text plus each label's char span within it
/// (span k covers buffer lo + k). The active label ends with its '×'.
/// Shared by draw() and the tab-row click hit-testing (#11).
pub struct TabLine {
    pub text: String,
    pub lo: usize,
    pub spans: Vec<(usize, usize)>,
}

pub fn tab_line(app: &App, width: u16) -> TabLine {
    let labels: Vec<String> = app
        .docs
        .iter()
        .enumerate()
        .map(|(i, d)| {
            let name = doc_display(d);
            let plus = if d.dirty { "+" } else { "" };
            if i == app.active {
                // Helix-style close affordance; wired to clicks by hit_test (#11)
                format!("[{name}{plus}] ×")
            } else {
                format!("{name}{plus}")
            }
        })
        .collect();
    let full = labels.join(" ");
    // (text, lo, hi) — lo/hi are the label indices rendered in the window
    let (text, lo, hi) = if full.chars().count() <= width as usize {
        let hi = labels.len().saturating_sub(1);
        (full, 0usize, hi)
    } else {
        // too many/too wide: window around the active buffer, '…' marks clipping
        let n = labels.len();
        let budget = (width as usize).saturating_sub(4); // room for the two markers
        let (mut lo, mut hi) = (app.active, app.active);
        let mut used = labels[app.active].chars().count();
        loop {
            if hi + 1 < n && used + labels[hi + 1].chars().count() + 1 <= budget {
                hi += 1;
                used += labels[hi].chars().count() + 1;
                continue;
            }
            match lo.checked_sub(1) {
                Some(l) if used + labels[l].chars().count() + 1 <= budget => {
                    lo = l;
                    used += labels[l].chars().count() + 1;
                }
                _ => break,
            }
        }
        let mut s = labels[lo..=hi].join(" ");
        if lo > 0 {
            s.insert_str(0, "… ");
        }
        if hi + 1 < n {
            s.push_str(" …");
        }
        (s, lo, hi)
    };
    let mut spans = Vec::new();
    let mut pos = if lo > 0 { "… ".chars().count() } else { 0 };
    for i in lo..=hi {
        let len = labels[i].chars().count();
        spans.push((pos, pos + len));
        pos += len + 1;
    }
    TabLine { text, lo, spans }
}

fn draw_terminal(
    buf: &mut ratatui::buffer::Buffer,
    pane: &crate::terminal::TerminalPane,
    area: ratatui::layout::Rect,
) {
    use ratatui::style::{Color, Modifier, Style};
    let grid = pane.draw();
    for (row_idx, row) in grid.iter().enumerate() {
        let y = area.y + row_idx as u16;
        if y >= area.y + area.height {
            break;
        }
        for (col_idx, cell) in row.iter().enumerate() {
            let x = area.x + col_idx as u16;
            if x >= area.x + area.width {
                break;
            }
            let ch = if cell.ch.is_control() { ' ' } else { cell.ch };
            let mut style = Style::default();
            if cell.fg != Color::Reset {
                style = style.fg(cell.fg);
            }
            if cell.bg != Color::Reset {
                style = style.bg(cell.bg);
            }
            // attrs: bit 0 = bold, bit 1 = italic, bit 2 = underline
            if cell.attrs & 1 != 0 {
                style = style.add_modifier(Modifier::BOLD);
            }
            if cell.attrs & 2 != 0 {
                style = style.add_modifier(Modifier::ITALIC);
            }
            if cell.attrs & 4 != 0 {
                style = style.add_modifier(Modifier::UNDERLINED);
            }
            buf[(x, y)].set_char(ch).set_style(style);
        }
    }
}

pub fn draw(f: &mut Frame, app: &App) {
    let area = f.area();
    // ALL geometry comes from layout() — the single source shared with mouse
    // hit-testing (#11), so clicks can never disagree with what was painted.
    let lay = layout(area, app);
    let tabs_on = lay.tabs_on;
    let ed_top = lay.ed_top;
    let view_rows = lay.view_rows;
    let ed_x = lay.ed_x;
    let ed_w = lay.ed_w;
    let gutter_w = lay.gutter_w;
    let git_w = lay.git_w;
    let badge_w = lay.badge_w;
    let doc = app.doc();
    let total_gutter_w = gutter_w + badge_w + git_w;

    // The prompt input lives on the bottom echo line (Helix-style command
    // line); prompt_cursor_col marks where the caret belongs in that string.
    // The replace walkthrough keeps its prompt alive for key routing but shows
    // its step hint (status) on the echo line instead of the find prompt.
    let (prompt_line, prompt_cursor_col): (Option<String>, usize) = if app.replace.is_some() {
        (None, 0)
    } else {
        use crate::prompt::PromptKind::*;
        match &app.prompt {
            None => (None, 0),
            Some(pr) => {
                let (label, cursor_at) = match pr.kind {
                    Find => {
                        let active = |s: String, on: bool| if on { format!("[{s}]") } else { s };
                        let pat_on = pr.field == crate::prompt::PromptField::Pattern;
                        let mut label = format!("find > {}", active(pr.line.clone(), pat_on));
                        let pat_end = label.len();
                        if pr.field == crate::prompt::PromptField::Replace || !pr.replace.is_empty()
                        {
                            label.push_str(&format!(
                                " | replace > {}",
                                active(pr.replace.clone(), !pat_on)
                            ));
                        }
                        let at = if pat_on { pat_end } else { label.len() };
                        (label, at)
                    }
                    SaveAs => {
                        let label = format!("save as > {}", pr.line);
                        let end = label.len();
                        (label, end)
                    }
                    Rename => {
                        // issue #10: prefilled with the current identifier, while
                        // naming the old value before the editable new value.
                        let label = match app.word_at_caret() {
                            Some(old) => {
                                let full = format!("rename '{}' → {}", old, pr.line);
                                if full.chars().count() <= area.width as usize {
                                    full
                                } else {
                                    let fixed = format!("rename '…' → {}", pr.line);
                                    let fixed_len = fixed.chars().count();
                                    let old_budget =
                                        (area.width as usize).saturating_sub(fixed_len);
                                    if old_budget == 0 {
                                        fixed
                                    } else {
                                        let keep = old_budget.saturating_sub(1);
                                        let prefix: String = old.chars().take(keep).collect();
                                        format!("rename '{}…' → {}", prefix, pr.line)
                                    }
                                }
                            }
                            None => format!("rename > {}", pr.line),
                        };
                        let end = label.len();
                        (label, end)
                    }
                    ConfirmQuit => {
                        let (label, at) = if app.quit_after_confirm {
                            let count = app.docs.iter().filter(|d| d.dirty).count();
                            let choice = match pr.choice {
                                crate::prompt::Choice::Save => "SAVE ALL",
                                crate::prompt::Choice::Discard => "DISCARD ALL",
                                crate::prompt::Choice::Cancel => "CANCEL",
                            };
                            let noun = if count == 1 { "buffer" } else { "buffers" };
                            let label = format!(
                                "quit {count} unsaved {noun}: {choice} (Tab cycles, Enter confirms, Esc cancels)"
                            );
                            let at = label.find(choice).unwrap_or(0);
                            (label, at)
                        } else {
                            let name = app
                                .doc()
                                .path
                                .as_deref()
                                .and_then(|p| p.file_name())
                                .and_then(|n| n.to_str())
                                .unwrap_or("unnamed buffer");
                            let choice = match pr.choice {
                                crate::prompt::Choice::Save => "SAVE",
                                crate::prompt::Choice::Discard => "DISCARD",
                                crate::prompt::Choice::Cancel => "CANCEL",
                            };
                            let label = format!(
                                "close {name}: unsaved changes: {choice} (Tab cycles, Enter confirms, Esc cancels)"
                            );
                            let at = label.find(choice).unwrap_or(0);
                            (label, at)
                        };
                        (label, at)
                    }
                    ConfirmReload => {
                        let name = app
                            .reload_pending
                            .and_then(|idx| app.docs.get(idx).and_then(|d| d.path.clone()))
                            .as_deref()
                            .and_then(|p| p.file_name())
                            .and_then(|n| n.to_str())
                            .map(str::to_owned)
                            .unwrap_or_else(|| {
                                app.doc()
                                    .path
                                    .as_deref()
                                    .and_then(|p| p.file_name())
                                    .and_then(|n| n.to_str())
                                    .unwrap_or("unnamed buffer")
                                    .to_string()
                            });
                        let choice = match pr.choice {
                            crate::prompt::Choice::Save => "KEEP MINE",
                            crate::prompt::Choice::Discard => "RELOAD",
                            crate::prompt::Choice::Cancel => "CANCEL",
                        };
                        let label = format!(
                            "reload {name}: unsaved changes: {choice} (Tab cycles, Enter confirms, Esc cancels)"
                        );
                        let at = label.find(choice).unwrap_or(0);
                        (label, at)
                    }
                    Command => {
                        let label = format!(":> {}", pr.line);
                        let end = label.len();
                        (label, end)
                    }
                };
                let mut label = label;
                if let Some(hint) = app.esc_hint() {
                    label.push_str(&format!("  |  {hint}"));
                }
                (Some(label), cursor_at)
            }
        }
    };

    // cursor position (before the buffer borrow below)
    let cur_row = doc.rope.char_to_line(doc.cursor.min(doc.rope.len_chars()));
    if app.prompt.is_some() && app.replace.is_none() {
        // The caret belongs on the echo line at the prompt's input position.
        let echo_y = lay.status_y + 1;
        if echo_y < area.height {
            let col = prompt_cursor_col.min(area.width.saturating_sub(1) as usize) as u16;
            let _ = f.set_cursor_position((col, echo_y));
        }
    } else if let Some(git) = app.git_pane.as_ref().filter(|g| g.visible) {
        // The lazygit overlay owns the keyboard: park the caret on its
        // emulator cursor (same viewport-relative trick as the shell pane).
        if lay.terminal_h > 0 {
            let (cx, cy) = git.emulator.cursor();
            let x = cx.min(area.width.saturating_sub(1));
            let y = (lay.terminal_y + cy).min(lay.terminal_y + lay.terminal_h - 1);
            f.set_cursor_position((x, y));
        }
    } else if app
        .terminal
        .as_ref()
        .is_some_and(|t| t.visible && lay.terminal_h > 0)
    {
        // Terminal owns the keys while visible: park the caret on the
        // emulator's cursor inside the pane (the vt100 cursor is already
        // viewport-relative, so it stays correct after scrolling). While
        // scrolled back there is no live caret: not calling
        // set_cursor_position hides the hardware cursor (ratatui default).
        let term = app.terminal.as_ref().unwrap();
        if term.view_scroll() == 0 {
            let (cx, cy) = term.emulator.cursor();
            let x = cx.min(area.width.saturating_sub(1));
            let y = (lay.terminal_y + cy).min(lay.terminal_y + lay.terminal_h - 1);
            let _ = f.set_cursor_position((x, y));
        }
    } else if app.sidebar.as_ref().is_some_and(|sb| {
        sb.mode != crate::sidebar::SidebarMode::TreeBrowser || !sb.input.is_empty()
    }) && ed_x > 0
    {
        // The sidebar owns the keyboard while its filter row is up: park the
        // caret just past the typed text instead of in the document.
        let sb = app.sidebar.as_ref().unwrap();
        let col = (2 + sb.input.chars().count()).min(ed_x.saturating_sub(1) as usize) as u16;
        let _ = f.set_cursor_position((col, ed_top));
    } else if cur_row >= doc.scroll_row && cur_row < doc.scroll_row + view_rows {
        let line_start = doc.rope.line_to_char(cur_row);
        let cur_col = doc.cursor - line_start;
        let vis = line_chars(&doc, cur_row);
        let dmap = display_map(&vis);
        let s = dcol(&dmap, doc.scroll_col.min(vis.len()));
        let d = dcol(&dmap, cur_col.min(vis.len()));
        let avail = (ed_w as usize).saturating_sub(total_gutter_w as usize);
        if d >= s && (d - s) < avail {
            let _ = f.set_cursor_position((
                ed_x + (d - s) as u16 + total_gutter_w,
                (cur_row - doc.scroll_row) as u16 + ed_top,
            ));
        }
    }

    let buf = f.buffer_mut();

    if tabs_on {
        // labels, windowing and char spans live in tab_line() so the click
        // hit-testing for this row (#11) sees the exact same layout
        let tl = tab_line(app, area.width);
        for (x, ch) in tl
            .text
            .chars()
            .map(cell_safe)
            .take(area.width as usize)
            .enumerate()
        {
            let is_active = tl
                .spans
                .iter()
                .enumerate()
                .any(|(k, &(s, e))| tl.lo + k == app.active && x >= s && x < e);
            let style = if is_active {
                app.palette.tab_active
            } else {
                app.palette.tab_inactive
            };
            buf[(x as u16, 0)].set_char(ch).set_style(style);
        }
    }

    if let Some(sidebar) = &app.sidebar {
        render_sidebar(
            buf,
            ratatui::layout::Rect {
                x: 0,
                y: ed_top,
                width: ed_x,
                height: view_rows as u16,
            },
            sidebar,
            app.palette.sidebar_sel,
            app.palette.sidebar_dir,
            app.config.sidebar.icons,
        );
    }

    // One paint pass per pane (#16): the focused pane first — it keeps the
    // hardware cursor and the cursor-line gutter emphasis — then, when a
    // split is open, the other pane with its own rect and gutter widths.
    paint_pane(
        buf,
        app,
        PaneGeom {
            x: ed_x,
            y: ed_top,
            w: ed_w,
            h: view_rows as u16,
            gutter_w,
            badge_w,
            git_w,
        },
        app.active,
        true,
    );
    if let Some(sg) = lay.split {
        let other = app.panes[1 - app.pane_focus].unwrap_or(app.active);
        paint_pane(buf, app, sg.other, other, false);
        // divider line, in the plain style the palette popup border uses
        let style = ratatui::style::Style::default();
        match sg.dir {
            SplitDir::Horizontal => {
                for y in sg.other.y..sg.other.y + sg.other.h {
                    buf[(sg.divider, y)].set_char('│').set_style(style);
                }
            }
            SplitDir::Vertical => {
                for x in sg.other.x..sg.other.x + sg.other.w {
                    buf[(x, sg.divider)].set_char('─').set_style(style);
                }
            }
        }
    }

    // completion / code-action dropdown overlay: paint after syntax and
    // selection (transient overlay). Shared paint; rows are preformatted text,
    // cap is the painted block width.
    // Search underline paints after this; menu cells may get underline on overlap — acceptable.
    let menu_data = app
        .completion
        .as_ref()
        .map(|m| {
            (
                m.items
                    .iter()
                    .map(|i| format!("{} {}", i.kind_letter, i.label))
                    .collect::<Vec<String>>(),
                m.sel,
                20 + 2,
            )
        })
        .or_else(|| {
            app.code_actions.as_ref().map(|m| {
                (
                    m.items
                        .iter()
                        .map(|i| i.title.clone())
                        .collect::<Vec<String>>(),
                    m.sel,
                    60 + 2,
                )
            })
        })
        .or_else(|| {
            // #78: goto picker — file:line per hit (plain Locations carry no name).
            app.goto_menu.as_ref().map(|m| {
                (
                    m.items
                        .iter()
                        .map(|i| {
                            let name = i
                                .path
                                .file_name()
                                .map(|n| n.to_string_lossy().into_owned())
                                .unwrap_or_else(|| i.path.display().to_string());
                            format!("{name}:{}", i.line + 1)
                        })
                        .collect::<Vec<String>>(),
                    m.sel,
                    40 + 2,
                )
            })
        });
    if let Some((items, sel, cap)) = &menu_data {
        // Compute cursor display position
        let doc = app.doc();
        let cur_row = doc.rope.char_to_line(doc.cursor.min(doc.rope.len_chars()));
        if cur_row >= doc.scroll_row && cur_row < doc.scroll_row + view_rows {
            let line_start = doc.rope.line_to_char(cur_row);
            let cur_col = doc.cursor - line_start;
            let vis = line_chars(doc, cur_row);
            let dmap = display_map(&vis);
            let s = dcol(&dmap, doc.scroll_col.min(vis.len()));
            let d = dcol(&dmap, cur_col.min(vis.len()));
            let avail = (ed_w as usize).saturating_sub(total_gutter_w as usize);
            let disp_col = ed_x + (d - s).min(avail.saturating_sub(1)) as u16 + total_gutter_w;
            let menu_top = (cur_row - doc.scroll_row) as u16 + ed_top + 1;
            let avail_rows = (view_rows as u16).saturating_sub(menu_top - ed_top);
            let n_rows = items.len().min(10).min(avail_rows as usize) as u16;
            let sel_style = app.palette.completion_sel;
            for i in 0..n_rows {
                let text = &items[i as usize];
                let avail_w = area.width.saturating_sub(disp_col) as usize;
                let y = menu_top + i;
                if y >= area.height {
                    break;
                }
                for (x, ch) in text.chars().map(cell_safe).take(avail_w).enumerate() {
                    let cell = &mut buf[(disp_col + x as u16, y)];
                    cell.reset();
                    cell.set_char(ch);
                    if i as usize == *sel {
                        cell.set_style(sel_style);
                    } else {
                        // #40: menu_bg rectangle so the dropdown reads as its own area
                        cell.set_style(app.palette.menu_bg);
                    }
                }
                // Clear remainder of menu row (in case prior content shows through)
                let text_w = text.chars().count().min(avail_w);
                let menu_w = avail_w.min(*cap);
                for x in text_w..menu_w {
                    let cell = &mut buf[(disp_col + x as u16, y)];
                    cell.reset();
                    cell.set_char(' ');
                    if i as usize == *sel {
                        cell.set_style(sel_style);
                    } else {
                        cell.set_style(app.palette.menu_bg);
                    }
                }
            }
        }
    }

    // Hover popup overlay (issue #10): a menu_bg rectangle of pre-wrapped
    // lines anchored at the caret, flipped above it when the editor has no
    // room below. Drawn with the dropdown precedent's mechanics: no border,
    // menu_bg rectangle, default fg.
    if let Some(hp) = &app.hover
        && let Some(doc) = app.docs.get(hp.doc_idx)
    {
        let cur_row = doc.rope.char_to_line(doc.cursor.min(doc.rope.len_chars()));
        if cur_row >= doc.scroll_row && cur_row < doc.scroll_row + view_rows {
            let line_start = doc.rope.line_to_char(cur_row);
            let cur_col = doc.cursor - line_start;
            let vis = line_chars(doc, cur_row);
            let dmap = display_map(&vis);
            let s = dcol(&dmap, doc.scroll_col.min(vis.len()));
            let d = dcol(&dmap, cur_col.min(vis.len()));
            let avail = (ed_w as usize).saturating_sub(total_gutter_w as usize);
            let disp_col = ed_x + (d - s).min(avail.saturating_sub(1)) as u16 + total_gutter_w;
            let caret_y = (cur_row - doc.scroll_row) as u16 + ed_top;
            let below = (area.height.saturating_sub(caret_y + 1) as usize) >= hp.lines.len();
            let n = hp.lines.len().min(crate::app::HOVER_MAX_LINES) as u16;
            let y0 = if below {
                caret_y + 1
            } else {
                caret_y.saturating_sub(n.max(1))
            };
            let widest = hp
                .lines
                .iter()
                .map(|l| l.chars().count())
                .max()
                .unwrap_or(0) as u16
                + 1;
            for (i, line) in hp
                .lines
                .iter()
                .enumerate()
                .take(crate::app::HOVER_MAX_LINES)
            {
                let y = y0 + i as u16;
                if y >= area.height {
                    break;
                }
                let avail_w = area.width.saturating_sub(disp_col) as usize;
                for (x, ch) in line.chars().map(cell_safe).take(avail_w).enumerate() {
                    let cell = &mut buf[(disp_col + x as u16, y)];
                    cell.reset();
                    cell.set_char(ch);
                    cell.set_style(app.palette.menu_bg);
                }
                // Clear the block remainder so doc content doesn't bleed
                // through beside shorter rows.
                let text_w = line.chars().count().min(avail_w);
                for x in text_w..(widest as usize).min(avail_w) {
                    let cell = &mut buf[(disp_col + x as u16, y)];
                    cell.reset();
                    cell.set_char(' ');
                    cell.set_style(app.palette.menu_bg);
                }
            }
        }
    }

    render_palette(buf, area, app);

    // draw terminal pane if visible; the lazygit overlay wins the area (issue #53)
    if let Some(git) = &app.git_pane {
        if git.visible && lay.terminal_h > 0 {
            let term_area = ratatui::layout::Rect {
                x: 0,
                y: lay.terminal_y,
                width: area.width,
                height: lay.terminal_h,
            };
            draw_terminal(buf, git, term_area);
        }
    } else if let Some(term) = &app.terminal {
        if term.visible && lay.terminal_h > 0 {
            let term_area = ratatui::layout::Rect {
                x: 0,
                y: lay.terminal_y,
                width: area.width,
                height: lay.terminal_h,
            };
            draw_terminal(buf, term, term_area);
        }
    }

    // matching bracket: reuse find's underline, paint both bracket cells
    if let Some((a, b)) = crate::document::matching_bracket_pair(&doc.rope, doc.cursor) {
        let bracket_style = app.palette.find_match;
        for off in [a, b] {
            let line_idx = doc.rope.char_to_line(off);
            if line_idx < doc.scroll_row || line_idx >= doc.scroll_row + view_rows {
                continue;
            }
            let line_start = doc.rope.line_to_char(line_idx);
            let vis = line_chars(&doc, line_idx);
            let dmap = display_map(&vis);
            let s = dcol(&dmap, doc.scroll_col.min(vis.len()));
            let d = dcol(&dmap, (off - line_start).min(vis.len()));
            if d >= s && (d - s) < (ed_w as usize).saturating_sub(total_gutter_w as usize) {
                buf[(
                    ed_x + ((d - s) as u16) + total_gutter_w,
                    (line_idx - doc.scroll_row) as u16 + ed_top,
                )]
                    .set_style(bracket_style);
            }
        }
    }

    // live find highlight: the prompt's keystrokes already updated
    // doc.search_matches (live_find_search), so render just paints them
    if let Some(pr) = &app.prompt {
        if pr.kind == crate::prompt::PromptKind::Find {
            // ponytail: one char_to_line per matched char per frame; fine for
            // realistic match counts, intersect per-visible-line if a pattern
            // like .* over a 100k-line doc ever shows up in daily use.
            let term_style = app.palette.find_match;
            for &(start, end) in doc.search_matches.iter() {
                for off in start..end {
                    let line_idx = doc.rope.char_to_line(off);
                    if line_idx < doc.scroll_row || line_idx >= doc.scroll_row + view_rows {
                        continue;
                    }
                    let line_start = doc.rope.line_to_char(line_idx);
                    let vis = line_chars(&doc, line_idx);
                    let dmap = display_map(&vis);
                    let s = dcol(&dmap, doc.scroll_col.min(vis.len()));
                    let d = dcol(&dmap, (off - line_start).min(vis.len()));
                    if d >= s && (d - s) < (ed_w as usize).saturating_sub(total_gutter_w as usize) {
                        buf[(
                            ed_x + ((d - s) as u16) + total_gutter_w,
                            (line_idx - doc.scroll_row) as u16 + ed_top,
                        )]
                            .set_style(term_style);
                    }
                }
            }
        }
    }

    let mut left = match app.mode {
        crate::app::Mode::Edit => format!(" EDIT{} ", if app.doc().dirty { "+" } else { "" }),
        crate::app::Mode::Action => format!(" ACTION{} ", if app.doc().dirty { "+" } else { "" }),
    };
    // status_mode covers the mode word (incl. dirty '+' and trailing space)
    let mode_cells = match app.mode {
        crate::app::Mode::Edit => {
            if app.doc().dirty {
                7
            } else {
                6
            }
        }
        crate::app::Mode::Action => {
            if app.doc().dirty {
                9
            } else {
                8
            }
        }
    };
    if let Some(sidebar) = &app.sidebar {
        use crate::sidebar::SidebarMode;
        match sidebar.mode {
            SidebarMode::TreeBrowser => left.push_str("[tree] "),
            SidebarMode::FuzzyPicker => left.push_str("[picker] "),
            SidebarMode::SearchResults => {
                let trunc = if sidebar.search_truncated() { "+" } else { "" };
                left.push_str(&format!(
                    "[search {}{}{}] ",
                    sidebar.search_hit_count(),
                    trunc,
                    if app.search_job.is_some() { "…" } else { "" }
                ));
            }
            SidebarMode::Diagnostics => left.push_str("[diagnostics] "),
            SidebarMode::FileSymbols => left.push_str("[file symbols] "),
            SidebarMode::WorkspaceSymbols => left.push_str("[workspace symbols] "),
        }
    }
    // Everything but the mode/tag leads the RIGHT side (issue #56): the bar is
    // left = mode+tag, center = breadcrumb, right = this block + pos/pct/diag.
    // Terminal status: show when pane exists and is visible OR exited.
    // Hidden-and-alive keeps the bar quiet (per task-7 ruling). The lazygit
    // overlay owns the bar while visible (issue #53).
    let mut right_ext = String::new();
    if let Some(git) = &app.git_pane {
        if git.visible {
            right_ext.push_str("  ");
            right_ext.push_str(&git.status_line());
        }
    } else if let Some(term) = &app.terminal {
        if term.visible || term.exited {
            right_ext.push_str("  ");
            right_ext.push_str(&term.status_line());
        }
    }
    if !tabs_on {
        // buffers live in the tab row when it is shown; status keeps them only for single-buffer sessions
        for (i, d) in app.docs.iter().enumerate() {
            if i > 0 {
                right_ext.push(' ');
            }
            let name = doc_display(d);
            if i == app.active {
                right_ext.push('[');
                right_ext.push_str(&name);
                if d.dirty {
                    right_ext.push('+');
                }
                right_ext.push(']');
            } else {
                right_ext.push_str(&name);
                if d.dirty {
                    right_ext.push('+');
                }
            }
        }
    }
    if let Some(b) = &app.active_branch {
        right_ext.push_str("  git(");
        right_ext.push_str(b);
        right_ext.push(')');
    }
    if let Some(lang) = crate::syntax::language_for(app.doc().path.as_deref()) {
        right_ext.push_str("  ");
        right_ext.push_str(lang);
    }
    // file-format indicator: line ending + encoding (platypus only reads UTF-8)
    right_ext.push_str(
        if app.doc().line_ending == crate::document::LineEnding::CRLF {
            "  CRLF utf-8"
        } else {
            "  LF utf-8"
        },
    );
    // right-aligned segments: selection count OR line:col, then document percent
    let doc = app.doc();
    let sel_chars: usize = doc
        .selections
        .iter()
        .filter_map(|s| s.range())
        .map(|(a, b)| b - a)
        .sum();
    let cursor = doc.cursor.min(doc.rope.len_chars()); // safety net: never trust callers to have remapped
    let cur_line = doc.rope.char_to_line(cursor);
    let pos = if sel_chars > 0 {
        format!("{sel_chars} selected")
    } else {
        format!(
            "{}:{}",
            cur_line + 1,
            cursor - doc.rope.line_to_char(cur_line) + 1
        )
    };
    let n_lines = doc.rope.len_lines();
    // ropey counts a phantom empty line after a trailing newline — exclude it
    let last_real = if n_lines > 1
        && doc
            .rope
            .line(n_lines - 1)
            .as_str()
            .is_none_or(|s| s.is_empty())
    {
        n_lines - 2
    } else {
        n_lines.saturating_sub(1)
    };
    let pct = if cur_line == 0 {
        "Top".to_string()
    } else if cur_line >= last_real {
        "Bot".to_string()
    } else {
        format!("{}%", cur_line * 100 / last_real.max(1))
    };
    // Diagnostic counts appended after percent (only when non-zero)
    let n_errors: usize = doc.lsp_diags.iter().filter(|d| d.severity == 1).count();
    let n_warns: usize = doc.lsp_diags.iter().filter(|d| d.severity == 2).count();
    let diag_suffix = {
        let mut s = String::new();
        if n_errors > 0 {
            s.push_str(&format!(" {n_errors}E"));
        }
        if n_warns > 0 {
            s.push_str(&format!(" {n_warns}W"));
        }
        s
    };
    let right_core = format!("{pos} {pct}{diag_suffix}");
    // Full right = ext + core; when even that pushes the core off-screen,
    // the ext segments drop (right side core always wins, as before).
    let right_ext_trim = right_ext.trim_start().to_string();
    let right_full = if right_ext_trim.is_empty() {
        right_core.clone()
    } else {
        format!("{right_ext_trim}  {right_core}")
    };
    // Echo line: prompt input while active, else transient messages
    // (status message, then a diagnostic message when the cursor sits on one).
    let echo: String = match &prompt_line {
        Some(l) => l.clone(),
        None => {
            let mut e = String::new();
            // a waiting two-key prefix outranks even the status message:
            // the menu is only visible for the moment it matters (#94)
            if let Some(hint) = app
                .pending_hint()
                .filter(|_| app.replace.is_none() && app.prompt.is_none())
            {
                e.push_str(hint);
            } else if let Some((msg, _)) = &app.status {
                e.push_str(msg);
            } else if app.replace.is_none() {
                if let Some(hint) = app.esc_hint() {
                    e.push_str(hint);
                }
            }
            if app.replace.is_some()
                && e.chars().count() > area.width as usize
                && let Some(marker) = e.find("(y/n")
            {
                let suffix: String = e[marker..].chars().collect();
                let budget = (area.width as usize).saturating_sub(suffix.chars().count() + 1);
                if budget > 1 {
                    let prefix: String = e.chars().take(budget - 1).collect();
                    e = format!("{prefix}… {suffix}");
                } else {
                    e = suffix;
                }
            }
            let cur_diag_line = doc.rope.char_to_line(doc.cursor.min(doc.rope.len_chars()));
            if let Some(d) = doc.lsp_diags.iter().find(|d| d.line == cur_diag_line) {
                if !e.is_empty() {
                    e.push_str("  ");
                }
                e.push_str(&format!("{}:{}: {}", d.line + 1, d.start + 1, d.message));
            }
            e
        }
    };
    let echo_err = prompt_line.is_none()
        && app
            .status
            .as_ref()
            .map(|(_, is_err)| *is_err)
            .unwrap_or(false);
    let status_y = lay.status_y;
    let echo_y = status_y + 1; // last terminal row: echo/command line
    if status_y < area.height {
        let w = area.width as usize;
        // left: mode word (+ sidebar tag)
        for (x, ch) in left
            .chars()
            .take_while(|c| !c.is_control())
            .take(w)
            .enumerate()
        {
            let cell = &mut buf[(x as u16, status_y)];
            cell.set_char(ch).set_style(app.palette.status_bar);
            if x < mode_cells {
                cell.set_style(app.palette.status_mode);
            }
        }
        // right-aligned: full block if it fits, else just the core
        let right_str: &str = if right_full.chars().count() + 1 < w {
            &right_full
        } else {
            &right_core
        };
        let right_w = right_str.chars().count();
        if right_w <= w {
            let rx = (w - right_w) as u16;
            for (i, ch) in right_str.chars().enumerate() {
                buf[(rx + i as u16, status_y)]
                    .set_char(ch)
                    .set_style(app.palette.status_bar);
            }
        }
        // center breadcrumb (#56): fits the gap between left and right,
        // clipping HEAD segments so the deepest symbol always survives.
        let bc = app.doc().breadcrumb();
        let left_end = left.chars().count().min(w);
        let right_start = w.saturating_sub(right_w);
        if !bc.is_empty() && right_start > left_end + 2 {
            let avail = right_start - left_end - 2;
            let mut segs: Vec<&str> = bc.split(" \u{25b8} ").collect();
            let total = |segs: &[&str]| -> usize {
                segs.iter().map(|s| s.chars().count()).sum::<usize>()
                    + 3 * segs.len().saturating_sub(1)
            };
            while total(&segs) > avail && segs.len() > 1 {
                segs.remove(0);
            }
            let bc_w = total(&segs);
            if bc_w <= avail {
                let joined = segs.join(" \u{25b8} ");
                let mut x = (w - bc_w) / 2;
                if x < left_end + 1 {
                    x = left_end + 1;
                }
                if x + bc_w <= right_start {
                    for (i, ch) in joined.chars().enumerate() {
                        buf[((x + i) as u16, status_y)]
                            .set_char(ch)
                            .set_style(app.palette.status_bar)
                            .set_style(app.palette.breadcrumbs);
                    }
                }
            }
        }
        // Fill remaining cells with status_bar style (covers gaps between left and right)
        for x in 0..(w as u16).min(area.width) {
            let cell = &mut buf[(x, status_y)];
            if cell.style() == ratatui::style::Style::default() {
                cell.set_style(app.palette.status_bar);
            }
        }
    }
    // Echo line: full-width status_bar backdrop; prompt text, messages
    // (errors in diag_error color).
    if echo_y < area.height {
        let echo_fg = if echo_err {
            app.palette
                .diag_error
                .fg
                .unwrap_or(ratatui::style::Color::Red)
        } else {
            app.palette
                .status_bar
                .fg
                .unwrap_or(ratatui::style::Color::Reset)
        };
        for x in 0..area.width {
            buf[(x, echo_y)].set_style(app.palette.status_bar);
        }
        for (x, ch) in echo
            .chars()
            .take_while(|c| !c.is_control())
            .take(area.width as usize)
            .enumerate()
        {
            let cell = &mut buf[(x as u16, echo_y)];
            cell.set_char(ch)
                .set_style(app.palette.status_bar)
                .set_fg(echo_fg);
        }
    }

    // Toasts (issue #104): transient one-line overlays, right-aligned one row
    // above the status line, oldest stacking upward. Painted last so they
    // outrank every other overlay; expiry is toast::pump in the main loop.
    for (i, t) in app.toasts.iter().enumerate() {
        let y = lay.status_y.saturating_sub((app.toasts.len() - i) as u16);
        if y == 0 || y >= lay.status_y {
            continue;
        }
        let text: String = t.text.chars().take((area.width - 1) as usize).collect();
        let x = area.width.saturating_sub(text.chars().count() as u16 + 1);
        for (dx, ch) in text.chars().enumerate() {
            let cell = &mut buf[((x + dx as u16).min(area.width - 1), y)];
            cell.set_char(ch).set_style(app.palette.menu_bg);
        }
    }
}

/// Status/tab-row display name for a document: file name, or full path if it
/// has none (unsaved buffer → "[No name]").
fn doc_display(d: &crate::document::Document) -> String {
    d.path
        .as_ref()
        .map(|p| {
            p.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| p.display().to_string())
        })
        .unwrap_or_else(|| "[No name]".to_string())
}

/// Sidebar rows: tree rows indented by depth with +/- dir markers, or the
/// picker's filter line plus its ranked results. Writes straight into the
/// buffer, like the rest of this module.
/// Filter-row + scroll-window math for the sidebar, shared by render_sidebar
/// and click hit-testing (#11). Returns (header rows above the list, first
/// visible global item index, list capacity in rows).
fn sidebar_view(sidebar: &crate::sidebar::Sidebar, rows: usize) -> (usize, usize, usize) {
    use crate::sidebar::SidebarMode;
    // Tree/picker: filter row appears when typing (picker always). Search mode
    // ALWAYS has the query row — it IS the input.
    let header = if sidebar.mode != SidebarMode::TreeBrowser || !sidebar.input.is_empty() {
        1
    } else {
        0
    };
    let capacity = rows.saturating_sub(header);
    // keep the cursor row on screen by scrolling the list head
    let head = if sidebar.cursor >= capacity {
        sidebar.cursor + 1 - capacity
    } else {
        0
    };
    (header, head, capacity)
}

fn diagnostic_fg(severity: Option<u8>) -> Option<ratatui::style::Color> {
    use ratatui::style::Color;
    match severity {
        Some(1) => Some(Color::Red),
        Some(2) => Some(Color::Yellow),
        Some(3) | Some(4) => Some(Color::DarkGray),
        _ => None,
    }
}

fn render_sidebar(
    buf: &mut ratatui::buffer::Buffer,
    area: ratatui::layout::Rect,
    sidebar: &crate::sidebar::Sidebar,
    sel_style: ratatui::style::Style,
    dir_style: ratatui::style::Style,
    icons: bool,
) {
    use crate::sidebar::SidebarMode;
    let rows = area.height as usize;
    if area.width == 0 || rows == 0 {
        return;
    }
    let picker = sidebar.mode == SidebarMode::FuzzyPicker;
    let search = sidebar.mode == SidebarMode::SearchResults;
    let diagnostics = sidebar.mode == SidebarMode::Diagnostics;
    let symbols = matches!(
        sidebar.mode,
        SidebarMode::FileSymbols | SidebarMode::WorkspaceSymbols
    );

    // Symbol rendering: shares scroll/header math with hit-testing.
    if symbols {
        let (header, head, capacity) = sidebar_view(sidebar, rows);
        let total = sidebar.symbol_total_count();
        let shown = sidebar.visible_count();
        let status = if sidebar.input.is_empty() {
            format!("> {shown}/{total} symbols")
        } else {
            format!("> {} ({shown}/{total})", sidebar.input)
        };
        for (x, ch) in status
            .chars()
            .map(cell_safe)
            .take(area.width as usize)
            .enumerate()
        {
            buf[(area.x + x as u16, area.y)].set_char(ch);
        }
        if shown == 0 {
            let hint = if sidebar.input.is_empty() {
                "no symbols"
            } else {
                "no matches"
            };
            if header < rows {
                for (x, ch) in hint
                    .chars()
                    .map(cell_safe)
                    .take(area.width as usize)
                    .enumerate()
                {
                    buf[(area.x + x as u16, area.y + header as u16)].set_char(ch);
                }
            }
            return;
        }

        let sel_style = ratatui::style::Style::default().bg(ratatui::style::Color::DarkGray);

        for i in 0..capacity {
            let row = head + i;
            let Some(symbol) = sidebar.symbol_at_row(row) else {
                break;
            };
            // Determine style based on symbol kind and selection
            let kind_color = match symbol.kind {
                12 | 6 => ratatui::style::Color::LightCyan, // Function/Method
                5 | 23 => ratatui::style::Color::LightGreen, // Class/Struct
                11 => ratatui::style::Color::LightMagenta,  // Enum
                13 => ratatui::style::Color::LightYellow,   // Variable
                8 => ratatui::style::Color::LightRed,       // Property
                9 => ratatui::style::Color::LightBlue,      // Interface
                2 => ratatui::style::Color::Cyan,           // Module
                14 => ratatui::style::Color::Yellow,        // Constant
                _ => ratatui::style::Color::Reset,
            };
            let mut line_style = if row == sidebar.cursor {
                sel_style
            } else {
                ratatui::style::Style::default()
            };
            if kind_color != ratatui::style::Color::Reset {
                line_style = line_style.fg(kind_color);
            }
            let y = area.y + header as u16 + i as u16;
            let text = format!(
                "{} {} @ {}:{}",
                crate::symbols::symbol_kind_icon(symbol.kind),
                symbol.name,
                symbol.range.0 + 1,
                symbol.range.1 + 1
            );

            for (x, ch) in text
                .chars()
                .map(cell_safe)
                .take(area.width as usize)
                .enumerate()
            {
                let cell = &mut buf[(area.x + x as u16, y)];
                cell.set_char(ch);
                // Apply combined style (selection + kind color)
                cell.set_style(line_style);
            }
        }
        return;
    }
    if diagnostics {
        let (header, head, capacity) = sidebar_view(sidebar, rows);
        let total = sidebar.diagnostic_count();
        let shown = sidebar.visible_count();
        let status = if sidebar.input.is_empty() {
            format!("> {shown}/{total} diagnostics")
        } else {
            format!("> {} ({shown}/{total})", sidebar.input)
        };
        for (x, ch) in status
            .chars()
            .map(cell_safe)
            .take(area.width as usize)
            .enumerate()
        {
            buf[(area.x + x as u16, area.y)].set_char(ch);
        }
        if shown == 0 {
            let hint = if sidebar.input.is_empty() {
                "no diagnostics"
            } else {
                "no matches"
            };
            if header < rows {
                for (x, ch) in hint
                    .chars()
                    .map(cell_safe)
                    .take(area.width as usize)
                    .enumerate()
                {
                    buf[(area.x + x as u16, area.y + header as u16)].set_char(ch);
                }
            }
            return;
        }

        for i in 0..capacity {
            let row = head + i;
            let Some(label) = sidebar.diagnostic_label(row) else {
                break;
            };
            let severity = sidebar.diagnostic_at_row(row).map(|d| d.severity);
            let mut line_style = if row == sidebar.cursor {
                sel_style
            } else {
                ratatui::style::Style::default()
            };
            if let Some(color) = diagnostic_fg(severity) {
                line_style = line_style.fg(color);
            }
            let y = area.y + header as u16 + i as u16;
            for (x, ch) in label
                .chars()
                .map(cell_safe)
                .take(area.width as usize)
                .enumerate()
            {
                let cell = &mut buf[(area.x + x as u16, y)];
                cell.set_char(ch);
                cell.set_style(line_style);
            }
        }
        return;
    }
    // header/scroll-window math shared with hit_test via sidebar_view()
    let (header, head, capacity) = sidebar_view(sidebar, rows);
    let items = sidebar.visible_items();
    let ranges = sidebar.match_ranges();

    if header > 0 {
        let text = format!("> {}", sidebar.input);
        for (x, ch) in text
            .chars()
            .map(cell_safe)
            .take(area.width as usize)
            .enumerate()
        {
            buf[(area.x + x as u16, area.y)].set_char(ch);
        }
    } else if items.is_empty() {
        for (x, ch) in "no files".chars().take(area.width as usize).enumerate() {
            buf[(area.x + x as u16, area.y)].set_char(ch);
        }
    }
    if search && items.is_empty() && header > 0 {
        // empty search: hint under the query row
        let hint = if sidebar.input.is_empty() {
            "type to search…"
        } else {
            "no matches"
        };
        for (x, ch) in hint
            .chars()
            .map(cell_safe)
            .take(area.width as usize)
            .enumerate()
        {
            buf[(area.x + x as u16, area.y + 1)].set_char(ch);
        }
    }

    // Tree connector prefixes ("│  "-style guides + ├─/└─), one per row.
    let prefixes: Vec<String> = if picker || search {
        vec![String::new(); items.len()]
    } else {
        tree_connectors(&items)
    };

    // keep the cursor row on screen by scrolling the list head
    for (i, item) in items.iter().skip(head).take(capacity).enumerate() {
        let gi = head + i; // global row index (ranges/prefixes alignment)
        let y = area.y + (header + i) as u16;
        let is_root_dot = sidebar.root_dot().is_some_and(|rd| item.path == rd);
        let fname = item
            .path
            .file_name()
            .map(|x| x.to_string_lossy().into_owned())
            .unwrap_or_default();
        let name = if is_root_dot {
            "..".to_string()
        } else if search {
            // "name:line text…" label from the hit (see Sidebar::search_label)
            sidebar.search_label(gi).unwrap_or_default()
        } else if item.is_dir {
            format!("{fname}/")
        } else {
            fname.clone()
        };
        // #icons: a Nerd Font kind glyph before each name (config-off for
        // terminals without one); dirs/root_dot use the folder glyph.
        let icon = icons.then(|| {
            if is_root_dot || item.is_dir {
                crate::theme::DIR_ICON
            } else {
                crate::theme::file_icon(&fname).0
            }
        });
        let kind_fg = if item.is_dir || is_root_dot {
            None
        } else {
            crate::theme::file_icon(&fname).1
        };
        let prefix = prefixes.get(gi).map(|p| p.as_str()).unwrap_or("");
        let icon_part = icon.map(|g| format!("{g} ")).unwrap_or_default();
        let text = format!("{prefix}{icon_part}{name}");
        for (x, ch) in text
            .chars()
            .map(cell_safe)
            .take(area.width as usize)
            .enumerate()
        {
            let cell = &mut buf[(area.x + x as u16, y)];
            cell.set_char(ch);
            if item.is_dir || is_root_dot {
                cell.set_style(dir_style);
            } else if let Some(c) = kind_fg {
                cell.set_fg(c);
            }
        }
        // Underline the filter-hit bytes inside the name (byte offsets map
        // onto the char cells covering them; name starts after the prefix
        // and — with icons on — the glyph + space).
        if let Some(hits) = ranges.get(gi) {
            if !hits.is_empty() {
                let lead = prefix.chars().count() + icon.map(|_| 2).unwrap_or(0) as usize;
                let prefix_chars = lead as u16;
                let mut byte_idx = 0usize;
                for (ci, ch) in name.chars().enumerate() {
                    let ch_len = ch.len_utf8();
                    let hit = (byte_idx..byte_idx + ch_len).any(|b| hits.contains(&b));
                    if hit {
                        buf[(area.x + prefix_chars + ci as u16, y)].set_style(
                            ratatui::style::Style::default()
                                .add_modifier(ratatui::style::Modifier::UNDERLINED),
                        );
                    }
                    byte_idx += ch_len;
                }
            }
        }
        if gi == sidebar.cursor {
            for x in 0..area.width {
                buf[(area.x + x, y)].set_style(sel_style);
            }
        }
    }
}

/// Connector prefix per tree row, computed from the flat visible list:
/// ancestor-guide columns ("│ " while that ancestor has later siblings, else
/// "  ") plus the row's own branch ("├─ " / "└─ "). depth-0 rows get "".
fn tree_connectors(items: &[&crate::tree::TreeItem]) -> Vec<String> {
    fn has_more_at(items: &[&crate::tree::TreeItem], i: usize, level: usize) -> bool {
        for j in (i + 1)..items.len() {
            let d = items[j].depth;
            if d < level {
                return false;
            }
            if d == level {
                return true;
            }
        }
        false
    }
    items
        .iter()
        .enumerate()
        .map(|(i, it)| {
            if it.depth == 0 {
                return String::new();
            }
            let mut p = String::new();
            for l in 1..it.depth {
                p.push_str(if has_more_at(items, i, l) {
                    "│ "
                } else {
                    "  "
                });
            }
            p.push_str(if has_more_at(items, i, it.depth) {
                "├─ "
            } else {
                "└─ "
            });
            p
        })
        .collect()
}

/// Inverse of display_map: a click's display column -> char index in the
/// line. Clicks inside a tab's expansion or past EOL land on the tab char /
/// line end respectively.
fn char_at_col(chars: &[char], target: usize) -> usize {
    let mut d = 0usize;
    for (i, &ch) in chars.iter().enumerate() {
        if d >= target {
            return i;
        }
        if ch == '\t' {
            let w = 8 - d % 8;
            if target < d + w {
                return i; // click inside the tab's blank: it covers this char
            }
            d += w;
        } else {
            d += 1;
        }
    }
    chars.len() // past EOL -> line end
}

/// What a screen coordinate refers to; hit_test and draw() share layout(),
/// tab_line(), popup_geom() and sidebar_view() so this can never drift from
/// the painted frame.
#[derive(Debug, PartialEq)]
pub enum Hit {
    Nothing,
    Tab {
        doc: usize,
        close: bool,
    },
    /// global index into PaletteMenu.rows
    PaletteRow(usize),
    PaletteOutside,
    SidebarHeader,
    /// global row index into Sidebar::visible_items()
    SidebarRow(usize),
    /// row/char position in the active document
    EditorCell {
        row: usize,
        col: usize,
    },
}

pub fn hit_test(area: ratatui::layout::Rect, app: &App, x: u16, y: u16) -> Hit {
    let lay = layout(area, app);

    // The palette popup is topmost: it owns any click it covers, and clicks
    // outside it report PaletteOutside so the caller can dismiss it.
    if let Some(menu) = &app.palette_menu {
        let g = popup_geom(area, app, menu);
        if x < g.x0 || x >= g.x0 + g.w || y < g.y0 || y >= g.y0 + g.h {
            return Hit::PaletteOutside;
        }
        if y >= g.y0 + 2 && (y - g.y0 - 2) < g.show_n as u16 {
            return Hit::PaletteRow(menu.top + (y - g.y0 - 2) as usize);
        }
        return Hit::Nothing; // border or filter row
    }

    if lay.tabs_on && y == 0 {
        let tl = tab_line(app, area.width);
        for (k, &(s, e)) in tl.spans.iter().enumerate() {
            if (x as usize) >= s && (x as usize) < e {
                let doc = tl.lo + k;
                // the active label's last char is its '×' close affordance
                let close = doc == app.active && (x as usize) == e - 1;
                return Hit::Tab { doc, close };
            }
        }
        return Hit::Nothing; // gap between labels
    }

    let in_view = y >= lay.ed_top && ((y - lay.ed_top) as usize) < lay.view_rows;

    // Clicks in the terminal pane area are no-ops in Phase 1 (not editor cells)
    if lay.terminal_h > 0 && y >= lay.terminal_y && y < lay.terminal_y + lay.terminal_h {
        return Hit::Nothing;
    }
    if let Some(sb) = &app.sidebar {
        if x < lay.ed_x && in_view {
            let (header, head, capacity) = sidebar_view(sb, lay.view_rows);
            let rel = (y - lay.ed_top) as usize;
            if rel < header {
                return Hit::SidebarHeader;
            }
            let gi = head + (rel - header);
            if rel - header < capacity && gi < sb.visible_items().len() {
                return Hit::SidebarRow(gi);
            }
            return Hit::Nothing; // past the end of the list
        }
    }

    if x >= lay.ed_x && in_view {
        let gutter = (lay.gutter_w + lay.badge_w + lay.git_w) as usize;
        let rel = (x - lay.ed_x) as usize;
        if rel < gutter {
            return Hit::Nothing; // line-number / badge columns
        }
        let doc = app.doc();
        let row = doc.scroll_row + (y - lay.ed_top) as usize;
        if row >= doc.rope.len_lines() {
            return Hit::Nothing;
        }
        let chars = line_chars(doc, row);
        let map = display_map(&chars);
        let start = dcol(&map, doc.scroll_col.min(chars.len()));
        Hit::EditorCell {
            row,
            col: char_at_col(&chars, start + (rel - gutter)),
        }
    } else {
        Hit::Nothing
    }
}

/// Cell under the pointer for selection DRAGS (unlike hit_test's strict
/// EditorCell): coordinates clamp into the editor viewport, so a drag past
/// an edge grabs that edge's cell instead of dropping the selection.
pub fn editor_cell(
    area: ratatui::layout::Rect,
    app: &App,
    x: u16,
    y: u16,
) -> Option<(usize, usize)> {
    let lay = layout(area, app);
    if lay.view_rows == 0 {
        return None;
    }
    let doc = app.doc();
    let gutter = (lay.gutter_w + lay.badge_w + lay.git_w) as usize;
    let rel = ((x.max(lay.ed_x) - lay.ed_x) as usize).max(gutter);
    let y = y.clamp(lay.ed_top, lay.ed_top + lay.view_rows as u16 - 1);
    let row =
        (doc.scroll_row + (y - lay.ed_top) as usize).min(doc.rope.len_lines().saturating_sub(1));
    let chars = line_chars(doc, row);
    let map = display_map(&chars);
    let start = dcol(&map, doc.scroll_col.min(chars.len()));
    // same mapping as hit_test's EditorCell: start is already the DISPLAY col
    // of scroll_col, so the click target is start + (rel - gutter)
    Some((row, char_at_col(&chars, start + (rel - gutter))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{App, Mode, SplitDir};
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use ratatui::backend::TestBackend;
    use ratatui::layout::Rect;

    fn key(code: KeyCode, mods: KeyModifiers) -> KeyEvent {
        KeyEvent::new(code, mods)
    }

    fn buffer_of(app: &App, w: u16, h: u16) -> ratatui::buffer::Buffer {
        let mut term = ratatui::Terminal::new(TestBackend::new(w, h)).unwrap();
        term.draw(|f| draw(f, app)).unwrap();
        term.backend().buffer().clone()
    }

    fn row_string(buf: &ratatui::buffer::Buffer, y: u16, w: u16) -> String {
        (0..w)
            .map(|x| buf[(x, y)].symbol().chars().next().unwrap_or(' '))
            .collect()
    }

    #[test]
    fn syntax_highlight_follows_tab_expanded_text() {
        // Spans are char-columns, text is drawn at tab-EXPANDED display cols;
        // without mapping, keywords sit 7 cells left of their cells per tab
        // (the 2026-11-05 "keyword has no color / two colors" report).
        use ratatui::style::Color;
        let mut app = App::new(vec![]);
        app.docs[0] = crate::document::Document::from_str("func main() {\n\t\treturn true\n}\n");
        app.docs[0].path = Some(std::path::PathBuf::from("/tmp/t.go"));
        app.show_line_numbers = false;
        app.ensure_syntax(22);
        let buf = buffer_of(&app, 80, 24);
        let r = row_string(&buf, 1, 80);
        let c = r.find("return").expect("'return' must be rendered");
        for i in 0..6u16 {
            assert_eq!(
                buf[(c as u16 + i, 1)].fg,
                Color::LightMagenta,
                "keyword cell at x={} must be colored (row={:?})",
                c as u16 + i,
                r
            );
        }
        // and the indent must NOT carry the keyword's color
        assert_ne!(
            buf[(0, 1)].fg,
            Color::LightMagenta,
            "stale span painted the indent"
        );
    }

    #[test]
    fn selection_and_caret_follow_tab_expanded_text() {
        use ratatui::style::Color;
        let mut app = App::new(vec![]);
        app.docs[0] = crate::document::Document::from_str("\treturn true\n");
        app.show_line_numbers = false;
        // select char range 0..7: the TAB (8 display cells) plus "retur"
        app.doc_mut().selections = vec![crate::document::Selection { anchor: 0, head: 7 }];
        let buf = buffer_of(&app, 80, 24);
        let r = row_string(&buf, 0, 80);
        let c = r.find("return").expect("rendered");
        // chars 1..7 of the source are inside "return": its first 6 cells
        // ("return" is chars 1-6) must carry the selection background
        for i in 0..6u16 {
            assert_eq!(
                buf[(c as u16 + i, 0)].bg,
                Color::Blue,
                "selection drift at x={} (row={:?})",
                c as u16 + i,
                r
            );
        }
    }

    #[test]
    fn filename_with_a_tab_never_leaks_control_chars() {
        // A raw \t cell flushes as a real TAB and the terminal re-expands it,
        // desyncing all later paints (2026-11-05 overlap bug). Same hazard
        // as the editor-loop fix, for tree rows / palette filter input.
        use crate::tree::TreeItem;
        let items = vec![TreeItem {
            path: std::path::PathBuf::from("we\tird.rs"),
            is_dir: false,
            depth: 0,
        }];
        let mut app = App::new(vec![]);
        app.sidebar = Some(crate::sidebar::Sidebar::new_tree(items, 20));
        app.sidebar.as_mut().unwrap().input = "a\tb".into();
        let buf = buffer_of(&app, 80, 24);
        for y in 0..24 {
            for x in 0..80 {
                let s = buf[(x, y)].symbol();
                assert!(
                    s.chars().all(|c| !c.is_control()),
                    "control char {:?} leaked into cell ({x},{y})",
                    s
                );
            }
        }
    }

    #[test]
    fn tab_in_content_expands_and_never_reaches_the_buffer() {
        // Regression: a raw \t cell got flushed to the TTY as a real TAB —
        // the terminal expanded it to the next 8-col stop while the app
        // counted one column, so later diff frames wrote at wrong x and
        // text overlapped (garbled tab-indented Go, screenshot 2026-11-05).
        let mut app = App::new(vec![]);
        app.docs[0] = crate::document::Document::from_str("\tsamlib\n");
        app.show_line_numbers = false;
        let buf = buffer_of(&app, 80, 24);
        for y in 0..24 {
            for x in 0..80 {
                assert_ne!(
                    buf[(x, y)].symbol(),
                    "\t",
                    "raw TAB leaked into cell ({x},{y})"
                );
            }
        }
        assert_eq!(
            buf[(8, 0)].symbol(),
            "s",
            "'s' must sit at the 8-col tab stop"
        );
        assert_eq!(buf[(0, 0)].symbol(), " ");
    }

    fn doc_app_with_selection(content: &str) -> App {
        let mut app = App::new(vec![]);
        app.docs[0] = crate::document::Document::from_str(content);
        app.show_line_numbers = false;
        // Select first 3 chars
        app.docs[0].selections = vec![crate::document::Selection { anchor: 0, head: 3 }];
        app
    }

    #[test]
    fn dark_chrome_unchanged() {
        use crate::document::Diag;
        use ratatui::style::{Color, Modifier};

        // --- selection: bg Blue ---
        let app = doc_app_with_selection("hello world\n");
        let buf = buffer_of(&app, 80, 24);
        assert_eq!(buf[(0u16, 0u16)].bg, Color::Blue, "dark: selection bg Blue");

        // --- status row: fg/bg Reset; the mode-word block is intentionally
        // REVERSED (richer status line #8), every other status cell plain ---
        assert_eq!(buf[(0u16, 22u16)].fg, Color::Reset, "dark: status fg Reset");
        assert_eq!(buf[(0u16, 22u16)].bg, Color::Reset, "dark: status bg Reset");
        assert_eq!(
            buf[(0u16, 22u16)].modifier,
            Modifier::REVERSED,
            "dark: mode block intentionally REVERSED (#8)"
        );
        assert!(
            buf[(20u16, 22u16)].modifier.is_empty(),
            "dark: status non-mode cells no modifiers"
        );

        // --- find match: UNDERLINED modifier ---
        {
            use crate::prompt::{Prompt, PromptKind};
            let mut app2 = App::new(vec![]);
            app2.docs[0] = crate::document::Document::from_str("hello world\n");
            app2.show_line_numbers = false;
            app2.prompt = Some(Prompt::new(PromptKind::Find, "hel".into()));
            app2.docs[0].set_search("hel").unwrap();
            let buf2 = buffer_of(&app2, 80, 24);
            assert!(
                buf2[(0u16, 0u16)].modifier.contains(Modifier::UNDERLINED),
                "dark: find match UNDERLINED"
            );
        }

        // --- diagnostic badges: E→Red, W→Yellow, I→DarkGray, H→DarkGray ---
        {
            let mut app3 = App::new(vec![]);
            app3.docs[0] = crate::document::Document::from_str("a\nb\nc\nd\n");
            app3.show_line_numbers = false;
            app3.docs[0].lsp_diags = vec![
                Diag {
                    line: 0,
                    start: 0,
                    end: 1,
                    severity: 1,
                    message: "e".into(),
                },
                Diag {
                    line: 1,
                    start: 0,
                    end: 1,
                    severity: 2,
                    message: "w".into(),
                },
                Diag {
                    line: 2,
                    start: 0,
                    end: 1,
                    severity: 3,
                    message: "i".into(),
                },
                Diag {
                    line: 3,
                    start: 0,
                    end: 1,
                    severity: 4,
                    message: "h".into(),
                },
            ];
            let buf3 = buffer_of(&app3, 80, 24);
            assert_eq!(buf3[(0u16, 0u16)].fg, Color::Red, "dark: E badge fg Red");
            assert_eq!(
                buf3[(0u16, 1u16)].fg,
                Color::Yellow,
                "dark: W badge fg Yellow"
            );
            assert_eq!(
                buf3[(0u16, 2u16)].fg,
                Color::DarkGray,
                "dark: I badge fg DarkGray"
            );
            assert_eq!(
                buf3[(0u16, 3u16)].fg,
                Color::DarkGray,
                "dark: H badge fg DarkGray"
            );
        }

        // --- completion menu selected row: bg Blue ---
        {
            use crate::app::{CompItem, CompMenu};
            let mut app4 = App::new(vec![]);
            app4.docs[0] = crate::document::Document::from_str("hello\n");
            app4.show_line_numbers = false;
            app4.completion = Some(CompMenu {
                items: vec![CompItem {
                    label: "foo".into(),
                    kind_letter: 'f',
                    text_edit: None,
                    insert: "foo".into(),
                    snippet: false,
                }],
                sel: 0,
                doc_idx: 0,
                edit_gen: 0,
            });
            let buf4 = buffer_of(&app4, 80, 24);
            // menu row is at y=1 (below cursor on row 0), selected → bg Blue
            assert_eq!(
                buf4[(0u16, 1u16)].bg,
                Color::Blue,
                "dark: completion sel row bg Blue"
            );
        }

        // --- dropdown background rectangle (#40): unselected rows AND the
        // padding past item text get menu_bg (dark built-in DarkGray) ---
        {
            use crate::app::{CompItem, CompMenu};
            let mut app5 = App::new(vec![]);
            app5.docs[0] = crate::document::Document::from_str("hello\n");
            app5.show_line_numbers = false;
            app5.completion = Some(CompMenu {
                items: vec![
                    CompItem {
                        label: "foo".into(),
                        kind_letter: 'f',
                        text_edit: None,
                        insert: "foo".into(),
                        snippet: false,
                    },
                    CompItem {
                        label: "bar".into(),
                        kind_letter: 'f',
                        text_edit: None,
                        insert: "bar".into(),
                        snippet: false,
                    },
                ],
                sel: 0,
                doc_idx: 0,
                edit_gen: 0,
            });
            let buf5 = buffer_of(&app5, 80, 24);
            assert_eq!(
                buf5[(0u16, 1u16)].bg,
                Color::Blue,
                "selected row keeps completion_sel"
            );
            assert_eq!(
                buf5[(0u16, 2u16)].bg,
                Color::DarkGray,
                "unselected row gets menu_bg (dark built-in)"
            );
            assert_eq!(
                buf5[(5u16, 2u16)].bg,
                Color::DarkGray,
                "padding past the text is part of the rectangle"
            );
            // the editor background behind the menu region (below the menu) is NOT repainted
            assert_eq!(
                buf5[(0u16, 4u16)].bg,
                Color::Reset,
                "menu region ends at the last row"
            );

            use crate::app::{ActionMenu, CodeActionItem};
            let mut app5b = App::new(vec![]);
            app5b.docs[0] = crate::document::Document::from_str("hello\n");
            app5b.show_line_numbers = false;
            app5b.code_actions = Some(ActionMenu {
                items: vec![
                    CodeActionItem {
                        title: "act a".into(),
                        edit: None,
                    },
                    CodeActionItem {
                        title: "act b".into(),
                        edit: None,
                    },
                ],
                sel: 0,
                doc_idx: 0,
                edit_gen: 0,
            });
            let buf5b = buffer_of(&app5b, 80, 24);
            assert_eq!(
                buf5b[(0u16, 1u16)].bg,
                Color::Blue,
                "action menu selected row unchanged"
            );
            assert_eq!(
                buf5b[(0u16, 2u16)].bg,
                Color::DarkGray,
                "action menu unselected row gets menu_bg"
            );
        }
        {
            // fg must NOT bleed through from syntax-highlighted text under the menu
            use crate::app::{CompItem, CompMenu};
            let mut app6 = doc_app_named("t.rs", "q\n    fn foo\n");
            app6.ensure_syntax(22);
            app6.completion = Some(CompMenu {
                items: vec![CompItem {
                    label: "foo".into(),
                    kind_letter: 'f',
                    text_edit: None,
                    insert: "foo".into(),
                    snippet: false,
                }],
                sel: 0,
                doc_idx: 0,
                edit_gen: 0,
            });
            let buf6 = buffer_of(&app6, 80, 24);
            assert_eq!(
                buf6[(4u16, 1u16)].fg,
                Color::Reset,
                "dropdown cells must not inherit syntax fg from the text below"
            );
        }

        // --- palette popup: same no-bleed rule (issue #40 follow-up) ---
        {
            let mut app7 = doc_app_named("p.rs", &"    fn foo\n".repeat(20));
            app7.ensure_syntax(22);
            app7.handle_command(crate::keymap::Command::CommandPalette);
            let buf7 = buffer_of(&app7, 40, 24);
            let menu = app7.palette_menu.as_ref().unwrap();
            let g = popup_geom(Rect::new(0, 0, 40, 24), &app7, menu);
            // Every sampled point is inside the popup, never the left border.
            let x = g.x0 + 1;
            for y in [g.y0 + 1, g.y0 + 2, g.y0 + 7, g.y0 + g.h - 2] {
                assert_eq!(
                    buf7[(x, y)].fg,
                    Color::Reset,
                    "palette cell ({x},{y}) must not inherit syntax fg from the text below"
                );
            }
            assert_ne!(
                buf7[(x, g.y0 + 2)].symbol(),
                "│",
                "sanity: sampled coordinate is inside the first row"
            );
        }

        // --- code action menu: title painted, selected row bg Blue ---
        {
            use crate::app::{ActionMenu, CodeActionItem};
            let mut app4b = App::new(vec![]);
            app4b.docs[0] = crate::document::Document::from_str("hello\n");
            app4b.show_line_numbers = false;
            app4b.code_actions = Some(ActionMenu {
                items: vec![CodeActionItem {
                    title: "mock: organize imports".into(),
                    edit: None,
                }],
                sel: 0,
                doc_idx: 0,
                edit_gen: 0,
            });
            let buf4b = buffer_of(&app4b, 80, 24);
            assert_eq!(
                buf4b[(0u16, 1u16)].symbol(),
                "m",
                "dark: action title painted below cursor"
            );
            assert_eq!(
                buf4b[(0u16, 1u16)].bg,
                Color::Blue,
                "dark: action sel row bg Blue"
            );
        }

        // --- sidebar cursor row: bg Blue ---
        {
            use crate::sidebar::Sidebar;
            use crate::tree::TreeItem;
            let mut app5 = App::new(vec![]);
            app5.docs[0] = crate::document::Document::from_str("x\n");
            app5.show_line_numbers = false;
            let items = vec![
                TreeItem {
                    path: std::path::PathBuf::from("a.rs"),
                    is_dir: false,
                    depth: 0,
                },
                TreeItem {
                    path: std::path::PathBuf::from("b.rs"),
                    is_dir: false,
                    depth: 0,
                },
            ];
            app5.sidebar = Some(Sidebar::new_tree(items, 15));
            // sidebar.cursor=0 → row 0 of sidebar (y=0) should have bg Blue
            let buf5 = buffer_of(&app5, 80, 24);
            assert_eq!(
                buf5[(0u16, 0u16)].bg,
                Color::Blue,
                "dark: sidebar cursor row bg Blue"
            );
        }

        // --- tab row labels: Style::default() (dark has no tab styling) ---
        {
            let dir = std::env::temp_dir()
                .join(format!("platypus-dark-tabs-{:?}", std::thread::current().id()));
            std::fs::create_dir_all(&dir).unwrap();
            let a = dir.join("x.rs");
            let b = dir.join("y.rs");
            std::fs::write(&a, "x\n").unwrap();
            std::fs::write(&b, "y\n").unwrap();
            let mut app6 = App::new(vec![a, b]);
            app6.show_line_numbers = false;
            let buf6 = buffer_of(&app6, 80, 24);
            // dark: tab_active = Style::default(), no BOLD
            assert!(
                !buf6[(0u16, 0u16)].modifier.contains(Modifier::BOLD),
                "dark: active tab no BOLD"
            );
            assert_eq!(
                buf6[(0u16, 0u16)].fg,
                Color::Reset,
                "dark: active tab fg Reset"
            );
            std::fs::remove_dir_all(&dir).ok();
        }
    }

    #[test]
    fn dark_syntax_span_via_palette() {
        // Syntax on, default (dark) config: `fn` keyword cell must have fg LightMagenta
        use ratatui::style::Color;
        let mut app = App::new(vec![]);
        app.docs[0] = crate::document::Document::from_str("fn main() {}\n");
        app.docs[0].path = Some(std::path::PathBuf::from("/tmp/t.rs")); // trigger rust syntax
        app.show_line_numbers = false;
        app.ensure_syntax(22);
        let buf = buffer_of(&app, 80, 24);
        // `fn` is at col 0-1; after syntax painting the cell should have LightMagenta fg
        assert_eq!(
            buf[(0u16, 0u16)].fg,
            Color::LightMagenta,
            "dark syntax: `fn` keyword must be LightMagenta via stored palette"
        );
    }

    #[test]
    fn narrow_terminal_no_panic() {
        // Terminal narrower than the two tab labels: must not panic, must not index out of bounds
        let dir =
            std::env::temp_dir().join(format!("platypus-narrow-{:?}", std::thread::current().id()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("longname_a.rs");
        let b = dir.join("longname_b.rs");
        std::fs::write(&a, "x\n").unwrap();
        std::fs::write(&b, "y\n").unwrap();
        let mut app = App::new(vec![a, b]);
        app.show_line_numbers = false;
        // Width 5 is narrower than either label; must not panic
        let buf = buffer_of(&app, 5, 5);
        // Just assert it rendered something (no panic is the real test)
        let _ = buf[(0u16, 0u16)].symbol();
        // Status row (y=4) also must not panic
        let _ = buf[(0u16, 4u16)].symbol();
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn palette_render_selected_row_and_hint() {
        use ratatui::style::Color;
        let mut app = App::new(vec![]);
        app.handle_command(crate::keymap::Command::CommandPalette);
        for c in "save".chars() {
            app.handle_palette_key(&key(KeyCode::Char(c), KeyModifiers::NONE));
        }
        let buf = buffer_of(&app, 80, 24);
        // find a cell with palette_sel bg (Blue in dark theme)
        let blue = (0..80u16)
            .flat_map(|x| (0..24u16).map(move |y| (x, y)))
            .find(|(x, y)| buf[(*x, *y)].bg == Color::Blue);
        assert!(
            blue.is_some(),
            "a palette_sel (Blue) selected row must be painted"
        );
        let row_y = blue.unwrap().1;
        let row_text: String = (0..80u16)
            .map(|x| buf[(x, row_y)].symbol().chars().next().unwrap_or(' '))
            .collect();
        assert!(
            row_text.contains("save") && row_text.contains("C-s"),
            "row shows name + hint: {row_text:?}"
        );
    }

    #[test]
    fn help_popup_renders_context_title() {
        let mut app = App::new(vec![]);
        app.mode = crate::app::Mode::Action;
        app.handle_command(crate::keymap::Command::Help);
        let menu = app.palette_menu.as_ref().unwrap();
        let g = popup_geom(ratatui::layout::Rect::new(0, 0, 80, 24), &app, menu);
        assert_eq!((g.x0, g.y0, g.w), (20, 1, 40));
        let buf = buffer_of(&app, 80, 24);
        let mut rendered = String::new();
        for y in 0..24u16 {
            for x in 0..80u16 {
                rendered.push(buf[(x, y)].symbol().chars().next().unwrap_or(' '));
            }
            rendered.push('\n');
        }
        assert!(
            rendered.contains("Help: Action"),
            "help title painted: {rendered:?}"
        );
        assert!(
            rendered.contains("Esc") && rendered.contains("Edit mode"),
            "context row painted"
        );
    }

    #[test]
    fn palette_popup_is_wide_tall_and_top_centered() {
        let mut app = App::new(vec![]);
        app.handle_command(crate::keymap::Command::CommandPalette);
        let menu = app.palette_menu.as_ref().unwrap();
        let g = popup_geom(ratatui::layout::Rect::new(0, 0, 80, 24), &app, menu);
        assert_eq!((g.x0, g.y0), (20, 1));
        assert_eq!((g.w, g.h), (40, 19));
        assert_eq!(g.show_n, 16);
    }

    #[test]
    fn palette_columns_follow_available_width() {
        let mut app = App::new(vec![]);
        app.palette_menu = Some(crate::app::PaletteMenu {
            filter: String::new(),
            sel: 0,
            top: 0,
            kind: crate::app::PaletteKind::Commands,
            rows: vec![crate::app::PaletteRow {
                name: "name".into(),
                desc: "description".into(),
                cmd: None,
                path: None,
                default_hint: Some("key"),
            }],
        });
        let buf = buffer_of(&app, 100, 24);
        let g = popup_geom(Rect::new(0, 0, 100, 24), &app, app.palette_menu.as_ref().unwrap());
        let row: String = (g.x0 + 1..g.x0 + g.w - 1)
            .map(|x| buf[(x, g.y0 + 2)].symbol().chars().next().unwrap_or(' '))
            .collect();
        assert!(row.starts_with("name"));
        assert!(row[16..].starts_with("description"), "{row:?}");
        assert!(row[40..].starts_with("key"), "{row:?}");
    }

    #[test]
    fn recent_popup_keeps_its_compact_geometry() {
        let app = App::new(vec![]);
        let row = crate::app::PaletteRow {
            name: String::new(),
            desc: String::new(),
            cmd: None,
            path: None,
            default_hint: None,
        };
        let menu = crate::app::PaletteMenu {
            filter: String::new(),
            sel: 0,
            top: 0,
            kind: crate::app::PaletteKind::Recent,
            rows: vec![row; 20],
        };
        let g = popup_geom(ratatui::layout::Rect::new(0, 0, 80, 24), &app, &menu);
        assert_eq!((g.y0, g.show_n), (5, 10));
        assert!(g.w < 64);
    }

    #[test]
    fn help_popup_geometry_clamps_to_tiny_terminal() {
        let mut app = App::new(vec![]);
        app.mode = crate::app::Mode::Action;
        app.handle_command(crate::keymap::Command::Help);
        let menu = app.palette_menu.as_ref().unwrap();
        let g = popup_geom(ratatui::layout::Rect::new(0, 0, 1, 1), &app, menu);
        assert!(g.w <= 1);
        assert!(g.h <= 1);
    }

    #[test]
    fn palette_render_narrow_no_panic() {
        let mut app = App::new(vec![]);
        app.handle_command(crate::keymap::Command::CommandPalette);
        let buf = buffer_of(&app, 8, 6);
        let _ = buf[(0u16, 0u16)].symbol();
    }

    #[test]
    fn light_theme_recolors() {
        // Light theme: selection bg == LightGray (Gray), status bar fg Black bg Gray
        let cfg = crate::config::from_str("[editor]\ntheme=\"light\"\n").unwrap();
        let mut app = App::new_with_config(vec![], cfg);
        app.show_line_numbers = false;
        app.docs[0] = crate::document::Document::from_str("hello world\n");
        app.docs[0].selections = vec![crate::document::Selection { anchor: 0, head: 3 }];
        let buf = buffer_of(&app, 80, 24);
        assert_eq!(
            buf[(0u16, 0u16)].bg,
            ratatui::style::Color::Gray,
            "light palette: selected cell bg must be Gray"
        );
        // Status bar (row 23) first cell: fg Black, bg Gray
        assert_eq!(
            buf[(0u16, 22u16)].fg,
            ratatui::style::Color::Black,
            "light: status bar fg must be Black"
        );
        assert_eq!(
            buf[(0u16, 22u16)].bg,
            ratatui::style::Color::Gray,
            "light: status bar bg must be Gray"
        );
    }

    #[test]
    fn config_override_cell() {
        // [theme.ui] selection with bg override → selected cell bg == Rgb(255,0,0)
        let cfg =
            crate::config::from_str("[theme.ui]\nselection = { bg = \"#ff0000\" }\n").unwrap();
        let mut app = App::new_with_config(vec![], cfg);
        app.show_line_numbers = false;
        app.docs[0] = crate::document::Document::from_str("hello world\n");
        app.docs[0].selections = vec![crate::document::Selection { anchor: 0, head: 3 }];
        let buf = buffer_of(&app, 80, 24);
        assert_eq!(
            buf[(0u16, 0u16)].bg,
            ratatui::style::Color::Rgb(255, 0, 0),
            "config override: selected cell bg must be #ff0000"
        );
    }

    #[test]
    fn preview_styles_paint_and_vanish_when_dirty() {
        use crate::syntax::FrameSpan;
        let mut app = App::new(vec![]);
        app.show_line_numbers = false;
        app.docs[0] = crate::document::Document::from_str("red text\n");
        app.docs[0].preview_styles = vec![FrameSpan {
            line: 0,
            col: 0,
            end_col: 3,
            style: ratatui::style::Style::default().fg(ratatui::style::Color::Red),
        }];
        let buf = buffer_of(&app, 80, 24);
        assert_eq!(
            buf[(0u16, 0u16)].fg,
            ratatui::style::Color::Red,
            "preview style must paint"
        );
        assert_ne!(
            buf[(3u16, 0u16)].fg,
            ratatui::style::Color::Red,
            "end_col is exclusive"
        );
        // edited buffer: captured coords no longer match the render, drop them
        app.docs[0].dirty = true;
        let buf = buffer_of(&app, 80, 24);
        assert_ne!(
            buf[(0u16, 0u16)].fg,
            ratatui::style::Color::Red,
            "stale styles must vanish when dirty"
        );
    }

    #[test]
    fn default_role_paints_text_area() {
        // [theme.ui] default paints the editor area's base fg/bg; syntax spans
        // patch fg on top while keeping the default bg.
        let cfg = crate::config::from_str(
            "[theme.ui]\ndefault = { fg = \"#cdd6f4\", bg = \"#1e1e2e\" }\n",
        )
        .unwrap();
        let mut app = App::new_with_config(vec![], cfg);
        app.show_line_numbers = false;
        app.docs[0] = crate::document::Document::from_str("fn main() {}\n");
        app.docs[0].path = Some(std::path::PathBuf::from("/tmp/t.rs")); // trigger rust syntax
        app.show_line_numbers = false;
        app.ensure_syntax(22);
        let buf = buffer_of(&app, 80, 24);
        // cell past end-of-line inside the editor area still gets base colors
        assert_eq!(
            buf[(40u16, 0u16)].bg,
            ratatui::style::Color::Rgb(0x1e, 0x1e, 0x2e),
            "default bg must paint empty editor-area cells"
        );
        assert_eq!(
            buf[(40u16, 0u16)].fg,
            ratatui::style::Color::Rgb(0xcd, 0xd6, 0xf4),
            "default fg must paint empty editor-area cells"
        );
        // keyword cell: syntax fg wins, default bg survives
        assert_eq!(
            buf[(0u16, 0u16)].fg,
            ratatui::style::Color::LightMagenta,
            "syntax fg must patch on top of default"
        );
        assert_eq!(
            buf[(0u16, 0u16)].bg,
            ratatui::style::Color::Rgb(0x1e, 0x1e, 0x2e),
            "default bg must survive under syntax spans"
        );
    }

    #[test]
    fn current_line_number_emphasized_in_gutter() {
        // cursor on display row 1 → that gutter number carries BOLD|UNDERLINED,
        // its neighbors stay plain.
        let mut app = App::new(vec![]);
        app.show_line_numbers = true;
        app.docs[0] = crate::document::Document::from_str("a\nb\nc\n");
        app.docs[0].cursor = 2; // start of line 2 ("b") → line_idx 1
        let buf = buffer_of(&app, 80, 24);
        let cur = buf[(0u16, 1u16)].style();
        assert!(
            cur.add_modifier
                .contains(ratatui::style::Modifier::BOLD | ratatui::style::Modifier::UNDERLINED),
            "cursor-line number must be emphasized, got {cur:?}"
        );
        for row in [0u16, 2] {
            let s = buf[(0u16, row)].style();
            assert!(
                !s.add_modifier.contains(ratatui::style::Modifier::BOLD)
                    && !s
                        .add_modifier
                        .contains(ratatui::style::Modifier::UNDERLINED),
                "non-cursor gutter row {row} must stay plain, got {s:?}"
            );
        }
    }

    #[test]
    fn line_no_role_paints_gutter_numbers() {
        let mut app = App::new(vec![]);
        app.show_line_numbers = true;
        app.docs[0] = crate::document::Document::from_str("a\nb\nc\n");
        app.palette.line_no = ratatui::style::Style::default().bg(ratatui::style::Color::Red);
        let buf = buffer_of(&app, 80, 24);
        for row in [0u16, 1, 2] {
            assert_eq!(
                buf[(0u16, row)].bg,
                ratatui::style::Color::Red,
                "gutter number on row {row} must carry line_no style"
            );
        }
        assert_ne!(
            buf[(30u16, 0u16)].bg,
            ratatui::style::Color::Red,
            "line_no must not bleed past the gutter"
        );
    }

    /// Buffer + TestBackend for a frame (for backend state like the terminal
    /// cursor position).
    fn buffer_terminal(app: &App, w: u16, h: u16) -> (ratatui::buffer::Buffer, TestBackend) {
        let mut term = ratatui::Terminal::new(TestBackend::new(w, h)).unwrap();
        term.draw(|f| draw(f, app)).unwrap();
        (term.backend().buffer().clone(), term.backend().clone())
    }

    /// (x, y) of the first occurrence of `needle` on buffer row `line`.
    fn line_of_row(buf: &ratatui::buffer::Buffer, line: usize, needle: &str) -> Option<(u16, u16)> {
        for x in 0..buf.area.width {
            let mut ok = true;
            for (i, ch) in needle.chars().enumerate() {
                if buf[(x + i as u16, line as u16)].symbol() != ch.to_string() {
                    ok = false;
                    break;
                }
            }
            if ok {
                return Some((x, line as u16));
            }
        }
        None
    }

    #[test]
    fn prompt_renders_on_echo_line_not_status_bar() {
        use crate::prompt::{Prompt, PromptKind};
        let mut app = doc_app("hello world\n");
        app.prompt = Some(Prompt::new(PromptKind::Find, "foo".into()));
        let buf = buffer_of(&app, 80, 24);
        let echo = row_string(&buf, 23, 80);
        assert!(
            echo.contains("find > [foo]"),
            "prompt on echo line: {echo:?}"
        );
        assert!(
            echo.contains("Esc: cancel prompt"),
            "prompt names Esc cancellation: {echo:?}"
        );
        let status = row_string(&buf, 22, 80);
        assert!(
            status.starts_with(" EDIT"),
            "status bar keeps its segments: {status:?}"
        );
        assert!(
            !status.contains("find"),
            "prompt must leave the status bar: {status:?}"
        );
        std::fs::remove_dir_all(app.doc().path.as_ref().unwrap().parent().unwrap()).ok();
    }

    #[test]
    fn esc_hint_renders_for_edit_and_action_selection_contexts() {
        let mut app = doc_app("hello\n");
        app.mode = crate::app::Mode::Edit;
        let echo = row_string(&buffer_of(&app, 80, 24), 23, 80);
        assert!(
            echo.contains("Esc: enter Action mode"),
            "edit mode hint: {echo:?}"
        );

        app.mode = crate::app::Mode::Action;
        app.doc_mut().selections.clear();
        let echo = row_string(&buffer_of(&app, 80, 24), 23, 80);
        assert!(
            echo.contains("Esc: enter Edit mode"),
            "action mode hint: {echo:?}"
        );

        app.doc_mut()
            .selections
            .push(crate::document::Selection { anchor: 0, head: 5 });
        let echo = row_string(&buffer_of(&app, 80, 24), 23, 80);
        assert!(
            echo.contains("Esc: clear selection"),
            "selection hint: {echo:?}"
        );
        std::fs::remove_dir_all(app.doc().path.as_ref().unwrap().parent().unwrap()).ok();
    }

    #[test]
    fn save_as_and_command_prompts_render_on_echo_line() {
        use crate::prompt::{Prompt, PromptKind};
        let mut app = doc_app("x\n");
        app.prompt = Some(Prompt::new(PromptKind::SaveAs, "out.txt".into()));
        let mut echo = row_string(&buffer_of(&app, 80, 24), 23, 80);
        assert!(
            echo.contains("save as > out.txt"),
            "save-as prompt on echo line: {echo:?}"
        );
        app.prompt = Some(Prompt::new(PromptKind::Command, "w".into()));
        echo = row_string(&buffer_of(&app, 80, 24), 23, 80);
        assert!(
            echo.starts_with(":> w"),
            "command prompt on echo line: {echo:?}"
        );
        std::fs::remove_dir_all(app.doc().path.as_ref().unwrap().parent().unwrap()).ok();
    }

    #[test]
    fn rename_prompt_renders_prefilled_on_echo_line() {
        // issue #10: Helix-style rename — the echo prompt starts with the
        // current identifier so the user only edits what changes.
        use crate::prompt::{Prompt, PromptKind};
        let mut app = doc_app("greet\n");
        app.prompt = Some(Prompt::new(PromptKind::Rename, "greet".into()));
        let echo = row_string(&buffer_of(&app, 80, 24), 23, 80);
        assert!(
            echo.contains("rename 'greet' → greet"),
            "prefilled rename prompt names old and new: {echo:?}"
        );
        std::fs::remove_dir_all(app.doc().path.as_ref().unwrap().parent().unwrap()).ok();
    }

    #[test]
    fn rename_prompt_truncates_long_old_name_but_keeps_new_name() {
        use crate::prompt::{Prompt, PromptKind};
        let long = "a".repeat(80);
        let mut app = doc_app(&format!("{long}\n"));
        app.prompt = Some(Prompt::new(PromptKind::Rename, "new".into()));
        let echo = row_string(&buffer_of(&app, 40, 24), 23, 40);
        assert!(echo.contains('…'), "long old name is truncated: {echo:?}");
        assert!(
            echo.trim_end().ends_with("→ new"),
            "new name stays visible: {echo:?}"
        );
        std::fs::remove_dir_all(app.doc().path.as_ref().unwrap().parent().unwrap()).ok();
    }

    #[test]
    fn replace_flow_status_keeps_key_legend_at_narrow_width() {
        use crate::prompt::{Prompt, PromptField, PromptKind};
        let mut app = doc_app("aaaaaaaaaaaaaaaabbbbbbbbbbbbbbbb\n");
        let mut p = Prompt::new(PromptKind::Find, "aaaaaaaaaaaaaaaaaaaaaaaa".into());
        p.replace = "bbbbbbbbbbbbbbbbbbbbbbbb".into();
        p.field = PromptField::Replace;
        app.prompt = Some(p);
        app.replace = Some(crate::app::ReplaceFlow {
            next: 0,
            done: 0,
            a_armed: false,
        });
        app.status = Some((
            "replace 'aaaaaaaaaaaaaaaaaaaaaaaa' → 'bbbbbbbbbbbbbbbbbbbbbbbb' at 1:1? [0 done, 2 left] (y/n, a=all, e=stop, Esc)".into(),
            false,
        ));
        let echo = row_string(&buffer_of(&app, 40, 24), 23, 40);
        assert!(echo.contains("a=all"), "legend stays visible: {echo:?}");
        assert!(echo.contains("Esc"), "stop key stays visible: {echo:?}");
        std::fs::remove_dir_all(app.doc().path.as_ref().unwrap().parent().unwrap()).ok();
    }

    #[test]
    fn rename_prompt_falls_back_when_no_word_is_under_the_caret() {
        use crate::prompt::{Prompt, PromptKind};
        let mut app = doc_app("");
        app.prompt = Some(Prompt::new(PromptKind::Rename, "new".into()));
        let echo = row_string(&buffer_of(&app, 80, 24), 23, 80);
        assert!(
            echo.contains("rename > new"),
            "no old word, plain prompt: {echo:?}"
        );
        std::fs::remove_dir_all(app.doc().path.as_ref().unwrap().parent().unwrap()).ok();
    }

    #[test]
    fn hover_popup_paints_at_caret_and_clears_when_closed() {
        // issue #10: the hover block is drawn as an overlay near the caret
        // and must vanish completely once closed.
        let mut app = doc_app("let greet = 1\n");
        app.hover = Some(crate::app::HoverPopup {
            lines: vec!["def greet()".into(), "DOCSNEEDLE hover body".into()],
            doc_idx: 0,
            edit_gen: app.docs[0].edit_gen,
        });
        let paint: String = (0..24)
            .map(|y| row_string(&{ buffer_of(&app, 80, 24) }, y, 80))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            paint.contains("def greet()"),
            "hover lines painted: {paint:?}"
        );
        assert!(
            paint.contains("DOCSNEEDLE hover body"),
            "all lines painted: {paint:?}"
        );
        app.hover = None;
        let cleared: String = (0..24)
            .map(|y| row_string(&{ buffer_of(&app, 80, 24) }, y, 80))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            !cleared.contains("DOCSNEEDLE"),
            "closed popup leaves no residue: {cleared:?}"
        );
        std::fs::remove_dir_all(app.doc().path.as_ref().unwrap().parent().unwrap()).ok();
    }

    #[test]
    fn confirm_prompt_renders_on_echo_line() {
        use crate::prompt::{Choice, Prompt, PromptKind};
        let mut app = doc_app("x\n");
        app.doc_mut().dirty = true;
        let mut p = Prompt::new(PromptKind::ConfirmQuit, String::new());
        p.choice = Choice::Save;
        app.prompt = Some(p);
        let echo = row_string(&buffer_of(&app, 80, 24), 23, 80);
        assert!(
            echo.contains("close doc.txt")
                && echo.contains("unsaved changes")
                && echo.contains("SAVE"),
            "close prompt names target: {echo:?}"
        );

        app.quit_after_confirm = true;
        app.docs.push(crate::document::Document::empty());
        app.docs[1].dirty = true;
        let mut p = Prompt::new(PromptKind::ConfirmQuit, String::new());
        p.choice = Choice::Save;
        app.prompt = Some(p);
        let echo = row_string(&buffer_of(&app, 80, 24), 23, 80);
        assert!(
            echo.contains("quit 2 unsaved buffers") && echo.contains("SAVE ALL"),
            "quit prompt names count and save-all: {echo:?}"
        );

        let mut p = Prompt::new(PromptKind::ConfirmReload, String::new());
        p.choice = Choice::Save;
        app.prompt = Some(p);
        let echo = row_string(&buffer_of(&app, 80, 24), 23, 80);
        assert!(
            echo.contains("reload doc.txt") && echo.contains("KEEP MINE"),
            "reload prompt names target and keep-mine: {echo:?}"
        );
        std::fs::remove_dir_all(app.doc().path.as_ref().unwrap().parent().unwrap()).ok();
    }

    #[test]
    fn echo_line_error_messages_use_diag_error_color() {
        let mut app = doc_app("x\n");
        app.status = Some(("saved".to_string(), false));
        let buf = buffer_of(&app, 80, 24);
        let (x, y) = line_of_row(&buf, 23, "saved").expect("info message on echo line (row 23)");
        let expected = app
            .palette
            .status_bar
            .fg
            .unwrap_or(ratatui::style::Color::Reset);
        assert_eq!(
            buf[(x, y)].fg,
            expected,
            "info message uses the status_bar fg"
        );

        app.status = Some(("boom".to_string(), true));
        let buf = buffer_of(&app, 80, 24);
        let (x, y) = line_of_row(&buf, 23, "boom").expect("error message on echo line");
        assert_eq!(
            buf[(x, y)].fg,
            ratatui::style::Color::Red,
            "error messages use diag_error fg"
        );
        std::fs::remove_dir_all(app.doc().path.as_ref().unwrap().parent().unwrap()).ok();
    }

    #[test]
    fn terminal_cursor_sits_on_echo_line_during_prompt() {
        use crate::prompt::{Prompt, PromptKind};
        let mut app = doc_app("hello world\nsecond line\n");
        app.prompt = Some(Prompt::new(PromptKind::Find, "foo".into()));
        let (buf, backend) = buffer_terminal(&app, 80, 24);
        let pos = backend.cursor_position();
        let (cx, cy) = (pos.x, pos.y);
        assert_eq!(
            cy, 23,
            "caret must sit on the echo line during prompts, got y={cy}"
        );
        let want = line_of_row(&buf, 23, "[foo]")
            .map(|(x, _)| (x + "[foo]".chars().count() as u16) as usize)
            .expect("bracketed pattern on echo line");
        assert_eq!(
            cx as usize, want,
            "caret must sit right after the active field text"
        );
        std::fs::remove_dir_all(app.doc().path.as_ref().unwrap().parent().unwrap()).ok();
    }

    #[test]
    fn terminal_cursor_lands_in_terminal_pane() {
        use crate::terminal::Vt100Emulator;
        let mut app = doc_app("hello world\n");
        app.handle_command(crate::keymap::Command::ToggleTerminal);
        let h = {
            let pane = app.terminal.as_mut().expect("terminal opened");
            // deterministic emulator: known bytes → known cursor (3,0)
            pane.emulator = Box::new(Vt100Emulator::new(80, pane.height));
            pane.emulator.write(b"abc");
            pane.height
        };
        // layout() geometry mirrored: pane occupies rows directly above status+echo
        let h = h.min((24 - 2) / 2).max(1);
        let pane_y = 24 - 2 - h;
        let (_, backend) = buffer_terminal(&app, 80, 24);
        let pos = backend.cursor_position();
        assert_eq!(
            (pos.x, pos.y),
            (3, pane_y),
            "caret must track the emulator cursor inside the terminal pane, got ({},{})",
            pos.x,
            pos.y
        );
        std::fs::remove_dir_all(app.doc().path.as_ref().unwrap().parent().unwrap()).ok();
    }

    #[test]
    fn status_mode_block_dirty_marker_and_format() {
        use ratatui::style::Modifier;
        let mut app = App::new(vec![]);
        app.docs[0] = crate::document::Document::from_str("a\nb\n"); // loader detects CRLF; set the field directly here
        app.docs[0].line_ending = crate::document::LineEnding::CRLF;
        let buf = buffer_of(&app, 80, 24);
        // mode block " EDIT " (cols 0..6) carries REVERSE; col 6 (past block) does not
        for x in 0..6u16 {
            assert!(
                buf[(x, 22u16)].modifier.contains(Modifier::REVERSED),
                "mode block REVERSE at col {x}"
            );
        }
        assert!(
            !buf[(6u16, 22u16)].modifier.contains(Modifier::REVERSED),
            "block ends after ' EDIT '"
        );
        // file-format indicator on the left
        let row: String = (0..80u16)
            .map(|x| buf[(x, 22u16)].symbol().chars().next().unwrap_or(' '))
            .collect();
        assert!(
            row.contains("CRLF utf-8"),
            "expected format indicator, got {row:?}"
        );
        // dirty → '+' right after EDIT, inside the styled block
        app.docs[0].dirty = true;
        let buf2 = buffer_of(&app, 80, 24);
        assert_eq!(
            buf2[(5u16, 22u16)].symbol(),
            "+",
            "dirty marker after mode word"
        );
        assert!(
            buf2[(5u16, 22u16)].modifier.contains(Modifier::REVERSED),
            "dirty '+' inside block"
        );
        // clean doc shows LF
        let mut app2 = App::new(vec![]);
        app2.docs[0] = crate::document::Document::from_str("a\nb\n");
        let buf3 = buffer_of(&app2, 80, 24);
        let row3: String = (0..80u16)
            .map(|x| buf3[(x, 22u16)].symbol().chars().next().unwrap_or(' '))
            .collect();
        assert!(
            row3.contains("LF utf-8") && !row3.contains("CRLF"),
            "LF indicator for unix newlines, got {row3:?}"
        );
    }

    #[test]
    fn tab_active_styled() {
        // Two docs, light theme → active label cell has BOLD, inactive does not
        let dir =
            std::env::temp_dir().join(format!("platypus-tab-style-{:?}", std::thread::current().id()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("aa.rs");
        let b = dir.join("bb.rs");
        std::fs::write(&a, "x\n").unwrap();
        std::fs::write(&b, "y\n").unwrap();
        let cfg = crate::config::from_str("[editor]\ntheme=\"light\"\n").unwrap();
        let mut app = App::new_with_config(vec![a.clone(), b.clone()], cfg);
        app.show_line_numbers = false;
        // #9 layout: active label carries a visual close affordance "×" and
        // the joined row "[aa.rs] × bb.rs" (15 chars) is LEFT-aligned (user
        // preference 2026-11-05). Active span = cols 0..9 (incl. the ' ×').
        let buf = buffer_of(&app, 80, 24);
        assert_eq!(
            buf[(0u16, 0u16)].symbol(),
            "[",
            "row must start at the left edge"
        );
        assert!(
            buf[(0u16, 0u16)]
                .modifier
                .contains(ratatui::style::Modifier::BOLD),
            "active tab must be BOLD"
        );
        assert_eq!(
            buf[(8u16, 0u16)].symbol(),
            "×",
            "active label must show close affordance"
        );
        assert!(
            buf[(8u16, 0u16)]
                .modifier
                .contains(ratatui::style::Modifier::BOLD),
            "close '×' belongs to the active span"
        );
        // inactive label 'b' starts after "[aa.rs] × " → col 10, must NOT be BOLD
        assert_eq!(
            buf[(10u16, 0u16)].symbol(),
            "b",
            "inactive label follows the active one"
        );
        assert!(
            !buf[(10u16, 0u16)]
                .modifier
                .contains(ratatui::style::Modifier::BOLD),
            "inactive tab must NOT be BOLD"
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn render_survives_out_of_range_cursor() {
        // defense in depth: even if a caller leaves the cursor past the end,
        // the status bar must clamp instead of panicking the frame
        let dir =
            std::env::temp_dir().join(format!("platypus-t3r-oob-{:?}", std::thread::current().id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("tiny.txt");
        std::fs::write(&p, "z\n").unwrap();
        let mut app = App::new(vec![p.clone()]);
        app.doc_mut().cursor = 999;
        let buf = buffer_of(&app, 80, 24);
        assert!(
            row_string(&buf, 22, 80).contains("EDIT"),
            "frame rendered without panic"
        );
        std::fs::remove_file(&p).ok();
    }

    #[test]
    fn renders_visible_lines_and_status_bar() {
        let dir = std::env::temp_dir().join(format!("platypus-t3r-{:?}", std::thread::current().id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("file.txt");
        std::fs::write(&p, "alpha\nbeta\ngamma\n").unwrap();
        let mut app = App::new(vec![p.clone()]);
        app.show_line_numbers = false; // disable for test
        let buf = buffer_of(&app, 80, 24);
        assert_eq!(row_string(&buf, 0, 80).trim_end(), "alpha");
        assert_eq!(row_string(&buf, 1, 80).trim_end(), "beta");
        assert_eq!(row_string(&buf, 2, 80).trim_end(), "gamma");
        let status = row_string(&buf, 22, 80);
        assert!(status.contains("EDIT"), "status must show mode: {status:?}");
        assert!(
            status.contains("file.txt"),
            "status must show path: {status:?}"
        );
        std::fs::remove_file(&p).ok();
    }

    #[test]
    fn find_prompt_underlines_live_matches() {
        use crate::prompt::{Prompt, PromptKind};
        use ratatui::style::Modifier;
        let dir = std::env::temp_dir().join(format!("platypus-t8f-{:?}", std::thread::current().id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("find.txt");
        std::fs::write(&p, "hello ell\n").unwrap();
        let mut app = App::new(vec![p.clone()]);
        app.show_line_numbers = false; // disable for test
        app.prompt = Some(Prompt::new(PromptKind::Find, "ell".into()));
        // the live-search keystroke path fills search_matches; render paints those
        app.doc_mut().set_search("ell").unwrap();
        let buf = buffer_of(&app, 80, 24);
        assert!(
            buf[(1, 0)].modifier.contains(Modifier::UNDERLINED),
            "match 'ell' at 1 underlined"
        );
        assert!(
            buf[(6, 0)].modifier.contains(Modifier::UNDERLINED),
            "match at 6 underlined"
        );
        assert!(
            !buf[(0, 0)].modifier.contains(Modifier::UNDERLINED),
            "'h' not underlined"
        );
        std::fs::remove_file(&p).ok();
    }

    #[test]
    fn matching_brackets_are_underlined_at_both_ends() {
        use ratatui::style::Modifier;
        let mut app = doc_app("(foo)\n");
        app.doc_mut().cursor = 0;
        let buf = buffer_of(&app, 40, 10);
        assert!(buf[(0, 0)].modifier.contains(Modifier::UNDERLINED));
        assert!(buf[(4, 0)].modifier.contains(Modifier::UNDERLINED));
        assert!(
            !buf[(1, 0)].modifier.contains(Modifier::UNDERLINED),
            "only bracket cells"
        );
        app.doc_mut().cursor = 4;
        let buf = buffer_of(&app, 40, 10);
        assert!(buf[(0, 0)].modifier.contains(Modifier::UNDERLINED));
        assert!(buf[(4, 0)].modifier.contains(Modifier::UNDERLINED));
    }

    #[test]
    fn find_prompt_status_shows_both_fields_with_the_active_one_bracketed() {
        use crate::prompt::{Prompt, PromptField, PromptKind};
        let mut app = doc_app("hello world\n");
        let mut p = Prompt::new(PromptKind::Find, "wor".into());
        p.replace = "WWW".into();
        p.field = PromptField::Replace;
        app.prompt = Some(p);
        let status = row_string(&buffer_of(&app, 80, 24), 23, 80);
        assert!(
            status.contains("find > wor"),
            "pattern field shown: {status:?}"
        );
        assert!(
            status.contains("replace > [WWW]"),
            "active replace value bracketed: {status:?}"
        );
        std::fs::remove_dir_all(app.doc().path.as_ref().unwrap().parent().unwrap()).ok();
    }

    #[test]
    fn replace_flow_shows_status_instead_of_find_prompt() {
        use crate::prompt::{Prompt, PromptField, PromptKind};
        let mut app = doc_app("foo foo\n");
        let mut p = Prompt::new(PromptKind::Find, "foo".into());
        p.replace = "bar".into();
        p.field = PromptField::Replace;
        app.prompt = Some(p);
        app.replace = Some(crate::app::ReplaceFlow {
            next: 0,
            done: 0,
            a_armed: false,
        });
        app.status = Some((
            "replace 'foo' → 'bar' at 1:1? [0 done, 2 left] (y/n, a=all, e=stop, Esc)".into(),
            false,
        ));
        let echo = row_string(&buffer_of(&app, 80, 24), 23, 80);
        assert!(
            echo.contains("replace 'foo' → 'bar'"),
            "walkthrough hint visible: {echo:?}"
        );
        assert!(
            !echo.contains("find >"),
            "find prompt must not hide the walkthrough: {echo:?}"
        );
        std::fs::remove_dir_all(app.doc().path.as_ref().unwrap().parent().unwrap()).ok();
    }

    #[test]
    fn selection_painted_with_blue_bg() {
        use crate::document::Selection;
        use ratatui::style::Color;
        let dir = std::env::temp_dir().join(format!("platypus-t5s-{:?}", std::thread::current().id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("sel.txt");
        std::fs::write(&p, "hello\n").unwrap();
        let mut app = App::new(vec![p.clone()]);
        app.show_line_numbers = false; // disable for test
        app.doc_mut()
            .selections
            .push(Selection { anchor: 1, head: 3 });
        let buf = buffer_of(&app, 80, 24);
        assert_eq!(buf[(0, 0)].bg, Color::Reset);
        assert_eq!(buf[(1, 0)].bg, Color::Blue, "'e' selected");
        assert_eq!(buf[(2, 0)].bg, Color::Blue, "'l' selected");
        assert_eq!(buf[(3, 0)].bg, Color::Reset);
        std::fs::remove_file(&p).ok();
    }

    #[test]
    fn clamp_scroll_follows_cursor_down() {
        // cursor row 30 in a 20-row window starting at scroll 0 -> window ends at row 30
        assert_eq!(clamp_scroll(30, 0, (20, 80), (0, 0)), (11, 0));
        // cursor already visible: no change
        assert_eq!(clamp_scroll(5, 0, (20, 80), (0, 0)), (0, 0));
    }

    #[test]
    fn line_numbers_gutter_renders_when_enabled() {
        let dir = std::env::temp_dir().join(format!("platypus-tln-{:?}", std::thread::current().id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("lineno.txt");
        std::fs::write(&p, "line 1\nline 2\nline 3\n").unwrap();
        let mut app = App::new(vec![p.clone()]);
        app.show_line_numbers = true;
        let buf = buffer_of(&app, 80, 24);
        // gutter width for 3 lines: 1 digit + 1 space = 2
        let row0 = row_string(&buf, 0, 80);
        assert!(
            row0.starts_with("1 "),
            "line 1 should have '1 ' in gutter, got: {row0:?}"
        );
        let row1 = row_string(&buf, 1, 80);
        assert!(
            row1.starts_with("2 "),
            "line 2 should have '2 ' in gutter, got: {row1:?}"
        );
        std::fs::remove_file(&p).ok();
    }

    #[test]
    fn clamp_scroll_follows_cursor_right() {
        assert_eq!(clamp_scroll(0, 95, (20, 80), (0, 0)), (0, 16));
    }

    #[test]
    fn resize_with_sidebar_open_clamps_scroll_to_the_narrower_editor() {
        let mut app = doc_app(&"x".repeat(100)); // long line to allow cursor at column 70
        app.sidebar = Some(crate::sidebar::Sidebar::new_tree(
            vec![sb_item("a.rs", false, 0)],
            40,
        ));
        app.doc_mut().cursor = 70; // position in long line, scrolled right
        apply_resize(&mut app, (80, 24));
        // editor width is 80-40=40; the cursor column must fit inside that
        let d = app.doc();
        let line_start = d.rope.line_to_char(0);
        let cursor_col = d.cursor - line_start;
        assert!(
            cursor_col >= d.scroll_col && cursor_col - d.scroll_col < 40,
            "scroll window must follow the shrunken editor width (40); cursor_col={}, scroll_col={}",
            cursor_col,
            d.scroll_col
        );
        assert!(
            d.scroll_col >= 31,
            "cursor col 70 must be visible in width 40: {}",
            d.scroll_col
        );
        std::fs::remove_dir_all(app.doc().path.as_ref().unwrap().parent().unwrap()).ok();
    }

    fn sb_item(path: &str, is_dir: bool, depth: usize) -> crate::tree::TreeItem {
        crate::tree::TreeItem {
            path: std::path::PathBuf::from(path),
            is_dir,
            depth,
        }
    }

    /// Unique temp dir per call: tests run in parallel threads and each one
    /// remove_dir_all's its own, so sharing a name by (pid, text.len) made
    /// siblings' files vanish mid-render (flaky).
    fn doc_app(text: &str) -> App {
        doc_app_named("doc.txt", text)
    }

    /// Like doc_app but with a custom filename (needed for extension detection).
    fn doc_app_named(filename: &str, text: &str) -> App {
        static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("platypus-sbrender-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join(filename);
        std::fs::write(&p, text).unwrap();
        let mut app = App::new(vec![p]);
        app.show_line_numbers = false;
        app
    }

    #[test]
    fn sidebar_tree_rows_render_in_the_left_pane_and_shift_the_editor() {
        let mut app = doc_app("hello\n");
        app.sidebar = Some(crate::sidebar::Sidebar::new_tree(
            vec![sb_item("src", true, 0), sb_item("src/main.rs", false, 1)],
            20,
        ));
        let buf = buffer_of(&app, 80, 24);
        assert_eq!(
            row_string(&buf, 0, 20).trim_end(),
            format!("{} src/", crate::theme::DIR_ICON),
            "collapsed dir row shows icon + slash"
        );
        assert_eq!(
            row_string(&buf, 1, 20).trim_end(),
            "",
            "child hidden while dir collapsed"
        );
        // char-based (a PUA icon cell is 3 UTF-8 bytes, so byte slices desync)
        let shifted: String = row_string(&buf, 0, 80).chars().skip(20).take(5).collect();
        assert_eq!(&shifted, "hello", "editor starts right of the sidebar");
        std::fs::remove_dir_all(app.doc().path.as_ref().unwrap().parent().unwrap()).ok();
    }

    #[test]
    fn sidebar_empty_tree_says_no_files() {
        let mut app = doc_app("x\n");
        app.sidebar = Some(crate::sidebar::Sidebar::new_tree(vec![], 20));
        let buf = buffer_of(&app, 80, 24);
        assert_eq!(row_string(&buf, 0, 20).trim_end(), "no files");
        std::fs::remove_dir_all(app.doc().path.as_ref().unwrap().parent().unwrap()).ok();
    }

    #[test]
    fn tree_rows_use_connectors_and_dir_slash() {
        use std::path::PathBuf;
        let mut app = doc_app("x\n");
        let items = vec![
            sb_item("src", true, 0),
            sb_item("src/a.rs", false, 1),
            sb_item("src/sub", true, 1),
            sb_item("src/sub/deep.rs", false, 2),
            sb_item("top", true, 0),
        ];
        app.sidebar = Some(crate::sidebar::Sidebar::new_tree(items, 40));
        let sb = app.sidebar.as_mut().unwrap();
        sb.expand_path(&PathBuf::from("src"));
        sb.expand_path(&PathBuf::from("src/sub"));
        let buf = buffer_of(&app, 80, 24);
        let r0 = row_string(&buf, 0, 20);
        assert!(
            r0.starts_with(&format!("{} src/", crate::theme::DIR_ICON)),
            "top-level dir gets icon + slash: {r0:?}"
        );
        let r1 = row_string(&buf, 1, 20);
        assert!(
            r1.starts_with("├─ \u{e68b} a.rs"),
            "first sibling ├─ + kind icon: {r1:?}"
        );
        let r2 = row_string(&buf, 2, 20);
        assert!(
            r2.starts_with(&format!("└─ {} sub/", crate::theme::DIR_ICON)),
            "last sibling └─: {r2:?}"
        );
        let r3 = row_string(&buf, 3, 20);
        assert!(
            r3.starts_with("  └─ \u{e68b} deep.rs"),
            "nested under a last-child parent: {r3:?}"
        );
        let r4 = row_string(&buf, 4, 20);
        assert!(
            r4.starts_with(&format!("{} top/", crate::theme::DIR_ICON)),
            "next top-level row: {r4:?}"
        );
        std::fs::remove_dir_all(app.doc().path.as_ref().unwrap().parent().unwrap()).ok();
    }

    #[test]
    fn tree_with_nested_sibling_shows_pipe_guide() {
        use std::path::PathBuf;
        let mut app = doc_app("x\n");
        let items = vec![
            sb_item("src", true, 0),
            sb_item("src/sub", true, 1),
            sb_item("src/sub/deep.rs", false, 2),
            sb_item("src/other", true, 1),
            sb_item("top", true, 0),
        ];
        app.sidebar = Some(crate::sidebar::Sidebar::new_tree(items, 40));
        app.sidebar
            .as_mut()
            .unwrap()
            .expand_path(&PathBuf::from("src"));
        app.sidebar
            .as_mut()
            .unwrap()
            .expand_path(&PathBuf::from("src/sub"));
        let buf = buffer_of(&app, 80, 24);
        let r2 = row_string(&buf, 2, 20);
        assert!(
            r2.starts_with("│ └─ \u{e68b} deep.rs"),
            "guide pipe while the ancestor's dir still has siblings: {r2:?}"
        );
        std::fs::remove_dir_all(app.doc().path.as_ref().unwrap().parent().unwrap()).ok();
    }

    #[test]
    fn tree_filter_shows_header_and_underlines_name_hits() {
        use ratatui::style::Modifier;
        use std::path::PathBuf;
        let mut app = doc_app("x\n");
        let items = vec![sb_item("src", true, 0), sb_item("src/main.rs", false, 1)];
        app.sidebar = Some(crate::sidebar::Sidebar::new_tree(items, 30));
        app.sidebar
            .as_mut()
            .unwrap()
            .expand_path(&PathBuf::from("src"));
        app.sidebar.as_mut().unwrap().filter_items("ain");
        let buf = buffer_of(&app, 80, 24);
        assert!(
            row_string(&buf, 0, 20).starts_with("> ain"),
            "filter line shows for the tree too: {:?}",
            row_string(&buf, 0, 20)
        );
        // rows: [src (ancestor), src/main.rs]; with icons on the name starts
        // after "└─ " + glyph + space at x=5; "ain" hits bytes 1..=3 → x 6..=8
        for x in 6..=8u16 {
            assert!(
                buf[(x, 2u16)].modifier.contains(Modifier::UNDERLINED),
                "x={x} must be underlined"
            );
        }
        assert!(
            !buf[(5u16, 2u16)].modifier.contains(Modifier::UNDERLINED),
            "'m' stays plain"
        );
        std::fs::remove_dir_all(app.doc().path.as_ref().unwrap().parent().unwrap()).ok();
    }

    #[test]
    fn sidebar_dirs_are_bold_and_root_dot_leads() {
        use ratatui::style::Modifier;
        let root =
            std::env::temp_dir().join(format!("platypus-sbrender-{:?}", std::thread::current().id()));
        std::fs::create_dir_all(&root).unwrap();
        let mut app = doc_app("x\n");
        let items = vec![
            crate::tree::TreeItem {
                path: root.join("a.rs"),
                is_dir: false,
                depth: 0,
            },
            crate::tree::TreeItem {
                path: root.join("adir"),
                is_dir: true,
                depth: 0,
            },
        ];
        app.sidebar = Some(crate::sidebar::Sidebar::new_tree(items, 30));
        let buf = buffer_of(&app, 80, 24);
        assert!(
            row_string(&buf, 0, 10).contains(".."),
            "the .. row leads absolute trees"
        );
        assert!(
            buf[(0u16, 0u16)].modifier.contains(Modifier::BOLD),
            ".. is styled like a dir"
        );
        assert!(
            !buf[(0u16, 1u16)].modifier.contains(Modifier::BOLD),
            "file names stay plain"
        );
        assert!(
            buf[(0u16, 2u16)].modifier.contains(Modifier::BOLD),
            "dir names carry the sidebar_dir style"
        );
        assert!(row_string(&buf, 2, 10).contains("adir/"), "dir slash");
        std::fs::remove_dir_all(&root).ok();
        std::fs::remove_dir_all(app.doc().path.as_ref().unwrap().parent().unwrap()).ok();
    }

    #[test]
    fn sidebar_file_rows_carry_kind_glyph_and_color() {
        use ratatui::style::Modifier;
        let root =
            std::env::temp_dir().join(format!("platypus-sbicon-{:?}", std::thread::current().id()));
        std::fs::create_dir_all(&root).unwrap();
        let mut app = doc_app("x\n");
        let items = vec![
            crate::tree::TreeItem {
                path: root.join("a.rs"),
                is_dir: false,
                depth: 0,
            },
            crate::tree::TreeItem {
                path: root.join("notes.zzz"),
                is_dir: false,
                depth: 0,
            },
            crate::tree::TreeItem {
                path: root.join("adir"),
                is_dir: true,
                depth: 0,
            },
        ];
        app.sidebar = Some(crate::sidebar::Sidebar::new_tree(items, 30));
        let buf = buffer_of(&app, 80, 24);
        // rows: ".." then the items; icon + space precede every name
        assert_eq!(
            buf[(0u16, 0u16)].symbol(),
            crate::theme::DIR_ICON.to_string(),
            ".. row is a folder"
        );
        assert!(
            buf[(0u16, 0u16)].modifier.contains(Modifier::BOLD),
            ".. keeps dir style"
        );
        let (rust_glyph, rust_color) = crate::theme::file_icon("a.rs");
        assert_eq!(
            buf[(0u16, 1u16)].symbol(),
            rust_glyph.to_string(),
            "file row starts with its kind icon"
        );
        assert_eq!(
            buf[(0u16, 1u16)].fg,
            rust_color.unwrap(),
            "the icon carries the kind color"
        );
        assert_eq!(
            buf[(2u16, 1u16)].symbol(),
            "a",
            "the name starts after icon + space"
        );
        assert_eq!(
            buf[(0u16, 2u16)].symbol(),
            "\u{f016}",
            "unknown kinds get the generic glyph"
        );
        assert!(
            !buf[(0u16, 2u16)].modifier.contains(Modifier::BOLD),
            "files stay plain"
        );
        assert_eq!(
            buf[(0u16, 3u16)].symbol(),
            crate::theme::DIR_ICON.to_string(),
            "dirs get the folder icon"
        );
        assert!(
            buf[(0u16, 3u16)].modifier.contains(Modifier::BOLD),
            "the dir icon carries sidebar_dir"
        );
        std::fs::remove_dir_all(&root).ok();
        std::fs::remove_dir_all(app.doc().path.as_ref().unwrap().parent().unwrap()).ok();
    }

    #[test]
    fn sidebar_icons_config_off_restores_plain_rows() {
        let root =
            std::env::temp_dir().join(format!("platypus-sbicon-off-{:?}", std::thread::current().id()));
        std::fs::create_dir_all(&root).unwrap();
        let mut app = doc_app("x\n");
        app.config.sidebar.icons = false;
        let items = vec![
            crate::tree::TreeItem {
                path: root.join("a.rs"),
                is_dir: false,
                depth: 0,
            },
            crate::tree::TreeItem {
                path: root.join("adir"),
                is_dir: true,
                depth: 0,
            },
        ];
        app.sidebar = Some(crate::sidebar::Sidebar::new_tree(items, 30));
        let buf = buffer_of(&app, 80, 24);
        assert_eq!(
            row_string(&buf, 1, 30).trim_end(),
            "a.rs",
            "no glyph when icons are off"
        );
        assert_eq!(
            row_string(&buf, 2, 30).trim_end(),
            "adir/",
            "dirs plain too"
        );
        for y in 0..4 {
            for x in 0..20 {
                let ch = buf[(x as u16, y as u16)]
                    .symbol()
                    .chars()
                    .next()
                    .unwrap_or(' ');
                assert!(
                    !(('\u{e000}'..='\u{f8ff}').contains(&ch)),
                    "no Nerd Font glyph at ({x},{y}): U+{:X}",
                    ch as u32
                );
            }
        }
        std::fs::remove_dir_all(&root).ok();
        std::fs::remove_dir_all(app.doc().path.as_ref().unwrap().parent().unwrap()).ok();
    }

    #[test]
    fn picker_shows_its_filter_line_above_the_results() {
        let mut app = doc_app("x\n");
        let mut sidebar = crate::sidebar::Sidebar::new_picker(vec![sb_item("a.rs", false, 0)], 20);
        sidebar.input = "a".into();
        app.sidebar = Some(sidebar);
        let buf = buffer_of(&app, 80, 24);
        assert_eq!(row_string(&buf, 0, 20).trim_end(), "> a", "filter line");
        assert_eq!(
            row_string(&buf, 1, 20).trim_end(),
            "\u{e68b} a.rs",
            "result under the filter line (with kind icon)"
        );
        std::fs::remove_dir_all(app.doc().path.as_ref().unwrap().parent().unwrap()).ok();
    }

    #[test]
    fn sidebar_cursor_row_is_highlighted() {
        use ratatui::style::Color;
        let mut app = doc_app("x\n");
        let mut sidebar = crate::sidebar::Sidebar::new_picker(
            vec![sb_item("a.rs", false, 0), sb_item("b.rs", false, 0)],
            20,
        );
        sidebar.cursor = 1;
        app.sidebar = Some(sidebar);
        let buf = buffer_of(&app, 80, 24);
        assert_eq!(
            buf[(0, 2)].bg,
            Color::Blue,
            "second result (row 1) highlighted"
        );
        assert_eq!(buf[(0, 1)].bg, Color::Reset, "first result not highlighted");
        std::fs::remove_dir_all(app.doc().path.as_ref().unwrap().parent().unwrap()).ok();
    }

    #[test]
    fn diagnostics_sidebar_rows_paint_severity_and_message() {
        use crate::document::Diag;
        let mut app = doc_app("line 0\nline 1\nline 2\n");
        app.doc_mut().lsp_diags = vec![Diag {
            line: 2,
            start: 1,
            end: 2,
            severity: 2,
            message: "bad".into(),
        }];

        let mut sb = crate::sidebar::Sidebar::new_diagnostics(30);
        sb.set_diags(app.doc().lsp_diags.clone());
        app.sidebar = Some(sb);

        let buf = buffer_of(&app, 80, 24);
        let row = row_string(&buf, 1, 30);
        assert!(row.contains("W 3:2 bad"), "diagnostic row paints: {row:?}");
        std::fs::remove_dir_all(app.doc().path.as_ref().unwrap().parent().unwrap()).ok();
    }

    #[test]
    fn diagnostics_sidebar_rows_use_severity_colors() {
        use crate::document::Diag;
        use ratatui::style::Color;
        let mut app = doc_app("line 0\nline 1\nline 2\n");
        app.doc_mut().lsp_diags = vec![
            Diag {
                line: 2,
                start: 1,
                end: 2,
                severity: 1,
                message: "bad".into(),
            },
            Diag {
                line: 2,
                start: 3,
                end: 4,
                severity: 2,
                message: "warn".into(),
            },
        ];

        let mut sb = crate::sidebar::Sidebar::new_diagnostics(30);
        sb.set_diags(app.doc().lsp_diags.clone());
        app.sidebar = Some(sb);

        let buf = buffer_of(&app, 80, 24);
        assert_eq!(
            buf[(0, 1)].fg,
            Color::Red,
            "error diagnostic row uses the error color"
        );
        assert_eq!(
            buf[(0, 2)].fg,
            Color::Yellow,
            "warning diagnostic row uses the warning color"
        );
        std::fs::remove_dir_all(app.doc().path.as_ref().unwrap().parent().unwrap()).ok();
    }

    #[test]
    fn status_bar_reports_the_open_sidebar_mode() {
        let mut app = doc_app("x\n");
        app.sidebar = Some(crate::sidebar::Sidebar::new_tree(vec![], 20));
        let status = row_string(&buffer_of(&app, 80, 24), 22, 80);
        assert!(
            status.contains("[tree]"),
            "status should name the sidebar mode: {status:?}"
        );
        std::fs::remove_dir_all(app.doc().path.as_ref().unwrap().parent().unwrap()).ok();
    }

    #[test]
    fn git_gutter_marks_draw_bar_left_of_lineno_and_shift_text() {
        let mut app = doc_app("keep\nchanged\n");
        app.show_line_numbers = true;
        let p = app.doc().path.clone().unwrap();
        app.branch_cache.insert(p, Some("main".to_string())); // repo confirmed
        app.doc_mut().git_marks = vec![crate::git::GitMark {
            kind: crate::git::MarkKind::Modified,
            line0: 1,
        }];
        let buf = buffer_of(&app, 80, 24);
        assert_eq!(
            buf[(0, 1)].symbol(),
            "▍",
            "gutter bar marks the modified row"
        );
        assert_eq!(
            buf[(0, 1)].fg,
            ratatui::style::Color::Yellow,
            "modified = yellow"
        );
        assert_eq!(
            buf[(1, 0)].symbol(),
            "1",
            "line number shifted right by the git column"
        );
        assert_eq!(
            buf[(4, 0)].symbol(),
            "k",
            "text shifted by git_w + 3-wide lineno"
        );
        assert_eq!(
            buf[(0, 0)].symbol(),
            " ",
            "unmarked row keeps the git column blank"
        );
        std::fs::remove_dir_all(app.doc().path.as_ref().unwrap().parent().unwrap()).ok();
    }

    #[test]
    fn tiny_terminal_with_sidebar_renders_without_panic() {
        let mut app = doc_app("x\n");
        app.sidebar = Some(crate::sidebar::Sidebar::new_tree(
            vec![sb_item("a.rs", false, 0)],
            50,
        ));
        let buf = buffer_of(&app, 12, 3);
        let _ = buf[(0, 0)].symbol();
        std::fs::remove_dir_all(app.doc().path.as_ref().unwrap().parent().unwrap()).ok();
    }

    #[test]
    fn empty_doc_one_column_terminal_renders_without_panic() {
        let app = App::new(vec![]);
        let buf = buffer_of(&app, 1, 1);
        assert_eq!(*buf.area(), ratatui::layout::Rect::new(0, 0, 1, 1));
        let _ = buf[(0, 0)].symbol();
        assert_eq!(app.mode, Mode::Edit);
    }

    #[test]
    fn keyword_cells_carry_the_palette_color() {
        let mut app = doc_app_named("t.rs", "fn main() {}\n");
        app.ensure_syntax(24);
        let buf = buffer_of(&app, 80, 24);
        // 'f' of "fn" keyword should have LightMagenta color from syntax highlighting
        let ed_x = 0u16; // no sidebar
        let gutter_w = 0u16; // no line numbers
        let cell = &buf[(ed_x + gutter_w, 0)];
        assert_eq!(
            cell.fg,
            ratatui::style::Color::LightMagenta,
            "first char 'f' of 'fn' should be LightMagenta"
        );
        std::fs::remove_dir_all(app.doc().path.as_ref().unwrap().parent().unwrap()).ok();
    }

    #[test]
    fn keyword_cells_under_find_prompt_keep_color_with_underline_added() {
        use crate::prompt::{Prompt, PromptKind};
        use ratatui::style::Modifier;
        let mut app = doc_app_named("t.rs", "fn main() {}\n");
        app.ensure_syntax(24);
        // Open Find prompt and search for "fn"
        app.prompt = Some(Prompt::new(PromptKind::Find, "fn".into()));
        app.doc_mut().set_search("fn").unwrap();
        let buf = buffer_of(&app, 80, 24);
        let ed_x = 0u16;
        // 'f' should have both LightMagenta (syntax) AND underline (find)
        let cell = &buf[(ed_x, 0)];
        assert_eq!(
            cell.fg,
            ratatui::style::Color::LightMagenta,
            "syntax color kept under find"
        );
        assert!(
            cell.modifier.contains(Modifier::UNDERLINED),
            "find underline added on top"
        );
        std::fs::remove_dir_all(app.doc().path.as_ref().unwrap().parent().unwrap()).ok();
    }

    #[test]
    fn keyword_cells_with_horizontal_scroll() {
        let mut app = doc_app_named("t.rs", "let x = 42; fn main() {}\n");
        app.ensure_syntax(24);
        // Scroll right so that the "fn" keyword is visible but not at column 0
        app.doc_mut().scroll_col = 12; // scroll past "let x = 42; "
        let buf = buffer_of(&app, 80, 24);
        let ed_x = 0u16;
        // "fn" should now appear at buffer column 0 (but it's at char col 12 in the doc)
        assert_eq!(
            buf[(ed_x, 0)].fg,
            ratatui::style::Color::LightMagenta,
            "keyword color painted after horizontal scroll"
        );
        std::fs::remove_dir_all(app.doc().path.as_ref().unwrap().parent().unwrap()).ok();
    }

    #[test]
    fn plain_text_document_has_no_syntax_styles() {
        let mut app = doc_app_named("plain.txt", "hello world\n");
        app.ensure_syntax(24);
        let buf = buffer_of(&app, 80, 24);
        let ed_x = 0u16;
        // Plain text should have no syntax highlighting - fg should be Reset
        for col in 0..11 {
            let cell = &buf[(ed_x + col, 0)];
            assert_eq!(
                cell.fg,
                ratatui::style::Color::Reset,
                "char at column {col} should have default fg"
            );
        }
        std::fs::remove_dir_all(app.doc().path.as_ref().unwrap().parent().unwrap()).ok();
    }

    #[test]
    fn status_bar_shows_line_col_and_percent_right_aligned() {
        let mut app = doc_app_named("pos.txt", "a\nb\nc\nd\ne"); // 5 lines, no trailing NL
        app.doc_mut().cursor = 4; // line 3 col 1 (char 'c': a=0 \n=1 b=2 \n=3 c=4)
        let buf = buffer_of(&app, 80, 24);
        let status = row_string(&buf, 22, 80);
        assert!(status.contains("3:1"), "line:col missing: {status:?}");
        assert!(
            status.trim_end().ends_with("3:1 50%"),
            "right side misaligned: {status:?}"
        );
        std::fs::remove_dir_all(app.doc().path.as_ref().unwrap().parent().unwrap()).ok();
    }

    #[test]
    fn status_bar_top_bot_and_selection_replace_position() {
        let mut app = doc_app_named("tb.txt", "a\nb\nc\nd\ne");
        let status_at = |app: &mut App| {
            let buf = buffer_of(app, 80, 24);
            row_string(&buf, 22, 80)
        };
        app.doc_mut().cursor = 0;
        assert!(status_at(&mut app).trim_end().ends_with("1:1 Top"));
        app.doc_mut().cursor = 8; // last line ('e')
        assert!(status_at(&mut app).trim_end().ends_with("5:1 Bot"));
        app.doc_mut().selections = vec![crate::document::Selection { anchor: 0, head: 4 }];
        let s = status_at(&mut app);
        assert!(s.contains("4 selected"), "selection count missing: {s:?}");
        assert!(
            !s.contains("5:1"),
            "line:col must hide during selection: {s:?}"
        );
        std::fs::remove_dir_all(app.doc().path.as_ref().unwrap().parent().unwrap()).ok();
    }

    #[test]
    fn status_bar_narrow_width_keeps_right_side_and_mode() {
        let mut app = doc_app_named("narrow.txt", "a\nb\nc\nd\ne");
        app.status = Some(("a fairly long status message".to_string(), false));
        let buf = buffer_of(&app, 20, 24);
        let status = row_string(&buf, 22, 20);
        assert!(
            status.starts_with(" EDIT"),
            "mode must survive truncation: {status:?}"
        );
        assert!(
            status.ends_with("1:1 Top"),
            "right side must stay pinned: {status:?}"
        );
        assert!(
            !status.contains("fairly"),
            "messages no longer share the status bar: {status:?}"
        );
        let echo = row_string(&buf, 23, 20);
        assert!(
            echo.starts_with("a fairly long"),
            "message lives on the echo line: {echo:?}"
        );
        std::fs::remove_dir_all(app.doc().path.as_ref().unwrap().parent().unwrap()).ok();
    }

    #[test]
    fn status_bar_shows_branch_and_language() {
        let mut app = doc_app_named("t.rs", "fn main() {}\n");
        app.active_branch = Some("feat-x".to_string());
        let buf = buffer_of(&app, 80, 24);
        let status = row_string(&buf, 22, 80);
        assert!(status.contains("git(feat-x)"), "branch missing: {status:?}");
        assert!(status.contains("rust"), "language missing: {status:?}");
        // .txt files: language segment absent
        let app2 = doc_app_named("plain.txt", "x");
        let status2 = row_string(&buffer_of(&app2, 80, 24), 22, 80);
        assert!(
            !status2.contains("rust"),
            "plain file must not show a language: {status2:?}"
        );
        std::fs::remove_dir_all(app.doc().path.as_ref().unwrap().parent().unwrap()).ok();
        std::fs::remove_dir_all(app2.doc().path.as_ref().unwrap().parent().unwrap()).ok();
    }

    #[test]
    fn tab_row_lists_buffers_and_shifts_editor_down() {
        let dir = std::env::temp_dir().join(format!("platypus-tabs-{:?}", std::thread::current().id()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("a.rs");
        let b = dir.join("b.rs");
        std::fs::write(&a, "first\n").unwrap();
        std::fs::write(&b, "second\n").unwrap();
        let mut app = App::new(vec![a.clone(), b.clone()]); // active = 0
        app.show_line_numbers = false;
        let buf = buffer_of(&app, 80, 24);
        let row0 = row_string(&buf, 0, 80);
        assert!(
            row0.contains("[a.rs]") && row0.contains("b.rs"),
            "tab row: {row0:?}"
        );
        assert_eq!(
            row_string(&buf, 1, 80).trim_end(),
            "first",
            "editor must shift down one row"
        );
        let status = row_string(&buf, 22, 80);
        assert!(status.starts_with(" EDIT"), "status kept mode: {status:?}");
        assert!(
            !status.contains("[a.rs]"),
            "status right block must not duplicate the tab row's buffer labels (the breadcrumb showing the active file's name is intended): {status:?}"
        );
        assert!(
            row_string(&buf, 23, 80).contains("Esc: enter Action mode"),
            "echo line names Esc in its otherwise free state"
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn tab_row_windows_active_into_view_when_overflowing() {
        let dir =
            std::env::temp_dir().join(format!("platypus-tabswide-{:?}", std::thread::current().id()));
        std::fs::create_dir_all(&dir).unwrap();
        let paths: Vec<_> = (0..8)
            .map(|i| {
                let p = dir.join(format!("buffer0{i}.rs"));
                std::fs::write(&p, "x\n").unwrap();
                p
            })
            .collect();
        let mut app = App::new(paths);
        while app.active < 7 {
            app.handle_command(crate::keymap::Command::NextBuffer);
        }
        let buf = buffer_of(&app, 60, 24);
        let row0 = row_string(&buf, 0, 60);
        assert!(
            row0.contains("[buffer07.rs]"),
            "active buffer must stay visible: {row0:?}"
        );
        assert!(row0.contains('…'), "clipped end marker missing: {row0:?}");
        std::fs::remove_dir_all(&dir).ok();
    }

    // ── Task 5: diagnostics UX tests ─────────────────────────────────────────

    #[test]
    fn no_diags_gutter_bytes_identical_to_baseline() {
        // With no diagnostics, badge_w=0, rendering must be byte-identical to before Task 5.
        let mut app = doc_app("line one\nline two\nline three\n");
        app.show_line_numbers = true;
        // No lsp_diags set → badge_w = 0.
        let buf = buffer_of(&app, 80, 24);
        let row0 = row_string(&buf, 0, 80);
        assert!(
            row0.starts_with("1 "),
            "gutter must start with line number when no diags: {row0:?}"
        );
        assert!(
            row0.contains("line one"),
            "content must follow gutter: {row0:?}"
        );
    }

    #[test]
    fn badge_appears_when_diag_on_visible_line() {
        use crate::document::Diag;
        use ratatui::style::Color;
        let mut app = doc_app("line one\nline two\nline three\n");
        app.show_line_numbers = false;
        // Add a diag on line 1 (0-based)
        app.doc_mut().lsp_diags = vec![Diag {
            line: 1,
            start: 0,
            end: 4,
            severity: 1,
            message: "err".into(),
        }];
        let buf = buffer_of(&app, 80, 24);
        // Row 1 should have 'E' badge at col 0 with red color
        assert_eq!(buf[(0, 1)].symbol(), "E", "badge char 'E' on error line");
        assert_eq!(buf[(0, 1)].fg, Color::Red, "error badge is red");
        // Row 0 has no diag: badge cell is space
        assert_ne!(buf[(0, 0)].symbol(), "E", "no badge on clean line");
        // Text should be shifted by 2
        assert_eq!(
            buf[(2, 0)].symbol(),
            "l",
            "text starts at col 2 (badge_w=2)"
        );
    }

    #[test]
    fn badge_column_reserved_even_when_diag_offscreen() {
        // Gutter stability spec (2026-11-04): the badge column is reserved for
        // ANY diag in the document — the text must not jump sideways when
        // scrolling into or out of a diagnostic.
        use crate::document::Diag;
        let mut app = doc_app("line one\nline two\n");
        app.show_line_numbers = false;
        // Put diag at line 40 (not visible in a 24-row window starting at 0).
        app.doc_mut().lsp_diags = vec![Diag {
            line: 40,
            start: 0,
            end: 1,
            severity: 1,
            message: "x".into(),
        }];
        let buf = buffer_of(&app, 80, 24);
        assert_eq!(
            buf[(0, 0)].symbol(),
            " ",
            "badge column stays reserved (blank here)"
        );
        assert_eq!(
            buf[(2, 0)].symbol(),
            "l",
            "text starts at col 2 even with the diag off-screen"
        );
    }

    #[test]
    fn status_count_errors_and_warnings() {
        use crate::document::Diag;
        let mut app = doc_app_named("t.rs", "fn main() {}\nlet x = 1;\nlet y = 2;\n");
        app.doc_mut().lsp_diags = vec![
            Diag {
                line: 0,
                start: 0,
                end: 1,
                severity: 1,
                message: "e1".into(),
            },
            Diag {
                line: 1,
                start: 0,
                end: 1,
                severity: 1,
                message: "e2".into(),
            },
            Diag {
                line: 2,
                start: 0,
                end: 1,
                severity: 2,
                message: "w1".into(),
            },
        ];
        let buf = buffer_of(&app, 80, 24);
        let status = row_string(&buf, 22, 80);
        assert!(status.contains("2E"), "error count missing: {status:?}");
        assert!(status.contains("1W"), "warning count missing: {status:?}");
    }

    #[test]
    fn status_count_absent_when_no_diags() {
        let app = doc_app_named("t.rs", "fn main() {}\n");
        let buf = buffer_of(&app, 80, 24);
        let status = row_string(&buf, 22, 80);
        assert!(
            !status.contains('E') || status.contains("EDIT"),
            "no E count when no diags: {status:?}"
        );
        // The right side should NOT have trailing E or W count suffixes
        let trimmed = status.trim_end();
        assert!(
            trimmed.ends_with("Top")
                || trimmed.ends_with("Bot")
                || trimmed
                    .chars()
                    .last()
                    .map(|c| c.is_ascii_digit())
                    .unwrap_or(false),
            "status right side must end with percent/Top/Bot when no diags: {trimmed:?}"
        );
    }

    #[test]
    fn status_cursor_on_diag_line_shows_message() {
        use crate::document::Diag;
        let mut app = doc_app_named("t.rs", "fn main() {}\nlet x = 1;\n");
        app.doc_mut().lsp_diags = vec![Diag {
            line: 0,
            start: 3,
            end: 7,
            severity: 1,
            message: "expected ;".into(),
        }];
        app.doc_mut().cursor = 0; // on line 0
        let buf = buffer_of(&app, 120, 24);
        let echo = row_string(&buf, 23, 120); // diag messages live on the echo line
        assert!(
            echo.contains("expected ;"),
            "diag message on echo line: {echo:?}"
        );
        assert!(
            echo.contains("1:4"),
            "diag line:col should appear: {echo:?}"
        );
    }

    // ── Task 7: terminal pane layout & drawing ────────────────────────────────

    #[test]
    fn layout_without_terminal_areas_unchanged() {
        // Regression: adding terminal=None must not change any existing geometry.
        let mut app = App::new(vec![]);
        app.docs[0] = crate::document::Document::from_str("a\nb\n");
        app.show_line_numbers = false;
        let a = ratatui::layout::Rect::new(0, 0, 80, 24);
        let lay = layout(a, &app);
        assert_eq!(lay.view_rows, 22, "no terminal: all rows to editor");
        assert_eq!(lay.ed_top, 0);
        assert_eq!(lay.status_y, 22);
        assert_eq!(lay.terminal_h, 0, "no terminal: terminal_h = 0");
    }

    #[test]
    fn terminal_pane_shrinks_editor_area() {
        // Without PTY available the test is vacuous; with PTY it verifies geometry.
        use crate::terminal::TerminalPane;
        let cwd = std::env::temp_dir();
        match TerminalPane::new(8, 80, cwd) {
            Ok(mut pane) => {
                pane.visible = true;
                let mut app = App::new(vec![]);
                app.docs[0] = crate::document::Document::from_str("x\n");
                app.show_line_numbers = false;
                let a = ratatui::layout::Rect::new(0, 0, 80, 24);
                let baseline = layout(a, &app);
                app.terminal = Some(pane);
                let lay = layout(a, &app);
                assert!(
                    lay.view_rows < baseline.view_rows,
                    "editor must shrink when terminal visible"
                );
                assert!(lay.terminal_h > 0, "terminal_h must be > 0");
                assert_eq!(
                    lay.view_rows + lay.terminal_h as usize + 2,
                    24,
                    "rows must sum to screen height: view_rows={} terminal_h={}",
                    lay.view_rows,
                    lay.terminal_h
                );
            }
            Err(_) => {} // PTY unavailable — skip
        }
    }

    #[test]
    #[ignore]
    fn status_bar_shows_shell_when_terminal_visible() {
        use crate::terminal::TerminalPane;
        let cwd = std::env::temp_dir();
        match TerminalPane::new(10, 80, cwd) {
            Ok(mut pane) => {
                pane.visible = true;
                let mut app = App::new(vec![]);
                app.docs[0] = crate::document::Document::from_str("x\n");
                app.show_line_numbers = false;
                app.terminal = Some(pane);
                let buf = buffer_of(&app, 80, 24);
                let status = row_string(&buf, 22, 80);
                assert!(
                    status.contains("shell:") || status.contains("shell exited"),
                    "status must contain shell info when terminal visible: {status:?}"
                );
            }
            Err(_) => {}
        }
    }

    // --- breadcrumb center segment (#56) ---

    fn breadcrumb_app() -> App {
        use crate::syntax::SyntaxState;
        let src = "fn alpha() {\n    let a = 1;\n}\n\nfn beta() {\n    let b = 2;\n}\n";
        let thread_id = std::thread::current().id();
        let dir = std::env::temp_dir().join(format!("platypus-bcr-{:?}", thread_id));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        let p = dir.join("sub/x.rs");
        std::fs::write(&p, src).unwrap();
        let mut doc = crate::document::Document::open(&p).unwrap();
        let mut st = SyntaxState::build("rust", src, &crate::theme::Palette::dark()).unwrap();
        let view: Vec<(usize, usize, usize)> = (0..doc.rope.len_lines())
            .map(|i| (i, doc.rope.line_to_byte(i), doc.rope.line_to_byte(i + 1)))
            .collect();
        st.refresh(&[], &view);
        doc.syntax = Some(st);
        doc.cursor = src.find("let b").unwrap(); // inside fn beta
        let mut app = App::new(vec![]);
        app.docs[0] = doc;
        app
    }

    #[test]
    fn breadcrumb_centered_between_mode_and_right_side() {
        let app = breadcrumb_app();
        let buf = buffer_of(&app, 100, 24);
        let row = row_string(&buf, 22, 100);
        assert!(
            row.starts_with(" EDIT"),
            "mode word stays leftmost: {row:?}"
        );
        let bc = "sub \u{25b8} x.rs \u{25b8} fn beta"; // '▸'
        let idx = row.find(bc).unwrap_or(usize::MAX);
        assert!(idx > 5, "breadcrumb sits AFTER the left side: {row:?}");
        let right_core_start = row.rfind("83%").expect("right core pinned");
        assert!(
            idx + bc.len() < right_core_start,
            "breadcrumb stays LEFT of the right side: {row:?}"
        );
        // built-in breadcrumbs fg (DarkGray) painted on the breadcrumb cells
        assert_eq!(
            buf[(idx as u16, 22u16)].style().fg,
            Some(ratatui::style::Color::DarkGray),
            "breadcrumbs role applied"
        );
    }

    #[test]
    fn breadcrumb_narrow_clips_head_keeps_deepest_symbol() {
        let app = breadcrumb_app();
        let buf = buffer_of(&app, 30, 24);
        let row = row_string(&buf, 22, 30);
        assert!(row.starts_with(" EDIT"), "mode survives narrow: {row:?}");
        assert!(row.contains("fn beta"), "deepest segment survives: {row:?}");
        assert!(
            !row.contains("sub \u{25b8}"),
            "head segments clipped: {row:?}"
        );
    }

    #[test]
    fn scratch_buffer_has_no_breadcrumb() {
        let mut app = App::new(vec![]);
        app.docs[0] = crate::document::Document::from_str("hi\n");
        let buf = buffer_of(&app, 100, 24);
        let row = row_string(&buf, 22, 100);
        assert!(
            !row.contains('\u{b8}'),
            "no path, no tree, no breadcrumb: {row:?}"
        );
    }

    #[test]
    fn status_bar_silent_when_terminal_hidden() {
        use crate::terminal::TerminalPane;
        let cwd = std::env::temp_dir();
        match TerminalPane::new(10, 80, cwd) {
            Ok(mut pane) => {
                pane.visible = false;
                let mut app = App::new(vec![]);
                app.docs[0] = crate::document::Document::from_str("x\n");
                app.show_line_numbers = false;
                app.terminal = Some(pane);
                let buf = buffer_of(&app, 80, 24);
                let status = row_string(&buf, 22, 80);
                assert!(
                    !status.contains("shell:") && !status.contains("shell exited"),
                    "status must be silent when terminal hidden: {status:?}"
                );
            }
            Err(_) => {}
        }
    }

    #[test]
    fn terminal_layout_arithmetic() {
        // Direct arithmetic test: no PTY needed.
        // base_view = view_height(30, false) = 28
        // terminal_h = min(5, (30-2)/2=14) = 5
        // view_rows = 28 - 5 = 23
        let base = view_height(30, false);
        assert_eq!(base, 28);
        let term_h: usize = 5_usize.min((30usize.saturating_sub(2)) / 2);
        assert_eq!(term_h, 5);
        let view_rows = base.saturating_sub(term_h);
        assert_eq!(view_rows, 23);
        assert_eq!(view_rows + term_h + 2, 30, "all rows accounted for");
    }

    #[test]
    fn apply_resize_scroll_clamp_honors_visible_terminal_height() {
        // Regression: apply_resize used to clamp scroll against base view_rows,
        // ignoring the terminal pane. With a visible 10-row pane on a 24-row
        // screen, real editor rows = 24-2-10 = 12. A cursor at row 13 (0-based)
        // must become visible after resize, i.e. scroll_row <= 13 < scroll_row+12.
        use crate::terminal::TerminalPane;
        let cwd = std::env::temp_dir();
        match TerminalPane::new(10, 80, cwd) {
            Ok(mut pane) => {
                pane.visible = true;
                // Build a doc with 40 lines; put cursor on row 13.
                let content: String = (0..40).map(|i| format!("line{i}\n")).collect();
                let mut app = App::new(vec![]);
                app.docs[0] = crate::document::Document::from_str(&content);
                app.show_line_numbers = false;
                app.docs[0].cursor = app.docs[0].rope.line_to_char(13);
                app.terminal = Some(pane);
                apply_resize(&mut app, (80, 24));
                let doc = &app.docs[0];
                // layout() gives view_rows = 24-2-10=12 for a 10-row visible pane.
                // Cursor row 13 must be visible: scroll_row <= 13 < scroll_row + 12.
                let a = ratatui::layout::Rect::new(0, 0, 80, 24);
                let lay = layout(a, &app);
                assert!(doc.scroll_row <= 13, "scroll_row must be <= cursor row");
                assert!(
                    doc.scroll_row + lay.view_rows > 13,
                    "cursor row 13 must be inside the shrunken editor (view_rows={}, scroll_row={})",
                    lay.view_rows,
                    doc.scroll_row
                );
            }
            Err(_) => {} // PTY unavailable — skip
        }
    }

    #[test]
    fn layout_clamps_oversized_pane_on_window_shrink() {
        // Screen shrinks from 30→10 rows; pane height was 14 (more than half of 30).
        // After resize to height=10: max_h = (10-2)/2 = 4; pane clamped to max(3,4)=4.
        // Editor must still get at least 1 visible row.
        use crate::terminal::TerminalPane;
        let cwd = std::env::temp_dir();
        match TerminalPane::new(14, 80, cwd) {
            Ok(mut pane) => {
                pane.visible = true;
                let mut app = App::new(vec![]);
                app.show_line_numbers = false;
                app.terminal = Some(pane);
                // First size: 30 rows (pane height 14 fits within half=14)
                apply_resize(&mut app, (80, 30));
                // Shrink to 10 rows — pane height must clamp, editor must survive
                apply_resize(&mut app, (80, 10));
                let area = ratatui::layout::Rect::new(0, 0, 80, 10);
                let lay = layout(area, &app);
                assert!(
                    lay.view_rows >= 1,
                    "editor must have >= 1 row after shrink (view_rows={})",
                    lay.view_rows
                );
                assert!(
                    lay.terminal_h >= 1,
                    "terminal pane must still show (terminal_h={})",
                    lay.terminal_h
                );
                // total must not exceed screen height
                assert!(
                    lay.ed_top as usize + lay.view_rows + lay.terminal_h as usize + 2 <= 10,
                    "layout exceeds screen: ed_top={} view_rows={} terminal_h={}",
                    lay.ed_top,
                    lay.view_rows,
                    lay.terminal_h
                );
            }
            Err(_) => {} // PTY unavailable — skip
        }
    }

    // ── Task 2: split geometry (#16) ─────────────────────────────────────────

    fn split_app(dir: SplitDir, at: u16, focus: usize) -> App {
        let mut app = App::new(vec![]);
        app.docs[0] = crate::document::Document::from_str("AAAA\n");
        app.docs.push(crate::document::Document::from_str("BBBB\n"));
        app.show_line_numbers = true; // gutter_w = 3 for 1-line docs
        app.panes = [Some(0), Some(1)];
        app.split_dir = dir;
        app.split_at = at;
        app.pane_focus = focus;
        app
    }

    #[test]
    fn split_layout_horizontal() {
        // 80 cols, no sidebar, split_at 40: pane A w=40, divider col 40, pane B w=39.
        // 25 rows (not 24): the split needs two buffers, which turns the tab
        // row on, so a 24-row screen nets 21 view rows, not the 22 below.
        let app = split_app(SplitDir::Horizontal, 40, 0);
        let lay = layout(Rect::new(0, 0, 80, 25), &app);
        let sg = lay.split.expect("split active");
        assert_eq!(sg.dir, SplitDir::Horizontal);
        assert_eq!(sg.divider, 40);
        assert_eq!(sg.other.x, 41);
        assert_eq!(sg.other.w, 39);
        assert_eq!(sg.other.h, 22);
        // focused scalars describe pane A (focus 0)
        assert_eq!((lay.ed_x, lay.ed_w, lay.view_rows), (0, 40, 22));
        // and focus 1 swaps them
        let lay = layout(Rect::new(0, 0, 80, 25), &split_app(SplitDir::Horizontal, 40, 1));
        assert_eq!((lay.ed_x, lay.ed_w), (41, 39));
        assert_eq!(lay.split.unwrap().other.x, 0);
    }

    #[test]
    fn split_layout_stale_pane_slot_falls_back_unsplit() {
        // Closing a buffer with the split open can leave a doc index past the
        // end of `docs` in a pane slot (close_buffer does not repair slots —
        // that is Task 5's job). Until then layout() must tolerate it: no
        // split and full-width fallback, never an index-out-of-bounds panic.
        let mut app = split_app(SplitDir::Horizontal, 40, 0);
        app.panes = [Some(0), Some(4)]; // docs.len() == 2 -> slot 1 is stale
        let lay = layout(Rect::new(0, 0, 80, 24), &app);
        assert!(lay.split.is_none(), "stale slot must fall back to unsplit");
        assert_eq!((lay.ed_x, lay.ed_w, lay.view_rows, lay.ed_top), (0, 80, 21, 1));
    }

    #[test]
    fn split_layout_min_and_none() {
        // split_at far too small/large clamps to the mins (10 cols per side)
        let lay = layout(Rect::new(0, 0, 80, 24), &split_app(SplitDir::Horizontal, 2, 0));
        assert_eq!(lay.split.unwrap().divider, 10);
        let lay = layout(Rect::new(0, 0, 80, 24), &split_app(SplitDir::Horizontal, 79, 0));
        assert_eq!(lay.split.unwrap().divider, 80 - 10 - 1);
        // too narrow for two 10-col panes + divider -> no split at all (Review Focus 2)
        let lay = layout(Rect::new(0, 0, 20, 24), &split_app(SplitDir::Horizontal, 40, 0));
        assert!(lay.split.is_none());
        assert_eq!(lay.ed_w, 20); // full-width editor fallback
    }

    #[test]
    fn split_layout_with_terminal_keeps_status_row() {
        // rows are netted BEFORE splitting; status stays put (Review Focus 1).
        // Terminal construction follows terminal_pane_shrinks_editor_area's
        // match-on-Ok pattern; skip the test (return) when PTY is unavailable.
        let mut app = split_app(SplitDir::Vertical, 5, 0);
        use crate::terminal::TerminalPane;
        match TerminalPane::new(6, 80, std::env::temp_dir()) {
            Ok(mut pane) => {
                pane.visible = true;
                app.terminal = Some(pane);
            }
            Err(_) => return, // PTY unavailable — skip
        }
        let lay = layout(Rect::new(0, 0, 80, 24), &app);
        assert_eq!(lay.status_y, 24 - 2); // same as unsplit
        let sg = lay.split.unwrap();
        assert_eq!(sg.divider, lay.ed_top + 5);
        // A.h + 1 + B.h == view rows left after the terminal band:
        // (22 - ed_top) is the tab-row-netted view budget; ed_top is 1 here
        // because the split needs two buffers, which turns the tab row on.
        let total = lay.view_rows + sg.other.h as usize + 1;
        assert_eq!(total as u16, (22 - lay.ed_top) - lay.terminal_h);
    }

    // ── Task 3: painting both panes (#16) ───────────────────────────────────

    #[test]
    fn split_paints_both_buffers_side_by_side() {
        // doc 0 "AAAA" left, doc 1 "BBBB" right; H split at 20 in 80x24.
        // Two buffers turn the tab row on, so editor row 0 paints at y=1,
        // the divider column is x=20 and the right pane starts at x=21.
        let mut app = split_app(SplitDir::Horizontal, 20, 0);
        app.show_line_numbers = false; // keep content flush with each pane's x
        let b = buffer_of(&app, 80, 24);
        assert_eq!(&row_string(&b, 1, 4), "AAAA"); // focused pane content at x=0
        assert_eq!(b[(20, 1)].symbol(), "│"); // divider column
        assert_eq!(b[(21, 1)].symbol(), "B"); // other pane's doc
        // and each pane keeps its own width: pane A's cells up to the divider
        // stay blank, never bleed through the divider
        assert_eq!(b[(19, 1)].symbol(), " ");
    }

    #[test]
    fn split_paints_stacked_and_dims_other_caret() {
        // V split at 5: pane A rows 1..5, divider row 6, pane B from row 7.
        let mut app = split_app(SplitDir::Vertical, 5, 0);
        app.show_line_numbers = false;
        app.docs[1].cursor = 1; // caret on doc 1's first line, col 1
        let b = buffer_of(&app, 80, 24);
        assert_eq!(b[(0, 6)].symbol(), "─");
        assert_eq!(b[(0, 7)].symbol(), "B");
        // the non-focused pane's caret cell carries DIM instead of a hardware cursor
        assert!(
            b[(1, 7)].style().add_modifier.contains(ratatui::style::Modifier::DIM),
            "inactive caret must be dimmed, got {:?}",
            b[(1, 7)].style()
        );
        // focused pane's caret cell stays undimmed
        assert!(
            !b[(0, 1)]
                .style()
                .add_modifier
                .contains(ratatui::style::Modifier::DIM),
            "focused caret must not be dimmed"
        );
    }
}

#[cfg(test)]
mod mouse_tests {
    use super::*;
    use crate::app::App;
    use crate::document::{Diag, Document};
    use crate::tree::TreeItem;
    use ratatui::layout::Rect;

    fn named_doc(name: &str, content: &str) -> Document {
        let mut d = Document::from_str(content);
        d.path = Some(std::path::PathBuf::from(name));
        d
    }

    fn tall_content() -> String {
        (0..40).map(|i| format!("line{i}\n")).collect()
    }

    #[test]
    fn layout_is_the_single_geometry_source() {
        let mut app = App::new(vec![]);
        app.docs[0] = Document::from_str("a\nb\nc\nd\n");
        let a = Rect::new(0, 0, 80, 24);
        let l = layout(a, &app);
        assert!(!l.tabs_on);
        assert_eq!((l.ed_top, l.view_rows, l.ed_x, l.ed_w), (0, 22, 0, 80));
        assert_eq!(l.gutter_w, 3); // 4 lines -> width 2 + trailing space
        assert_eq!(l.badge_w, 0);
        assert_eq!(l.status_y, 22);
        // a second buffer costs the top row
        app.docs.push(Document::from_str("x\n"));
        let l = layout(a, &app);
        assert!(l.tabs_on);
        assert_eq!((l.ed_top, l.view_rows, l.ed_w), (1, 21, 80));
        // the sidebar eats width from the left
        app.sidebar = Some(crate::sidebar::Sidebar::new_tree(vec![], 30));
        let l = layout(a, &app);
        assert_eq!((l.ed_x, l.ed_w), (30, 50));
        // diagnostics reserve the badge column
        app.docs[0].lsp_diags = vec![Diag {
            line: 0,
            start: 0,
            end: 1,
            severity: 1,
            message: "e".into(),
        }];
        let l = layout(a, &app);
        assert_eq!(l.badge_w, 2);
        // a too-wide sidebar cannot eat the last column
        app.sidebar.as_mut().unwrap().width = 200;
        let l = layout(a, &app);
        assert_eq!((l.ed_x, l.ed_w), (79, 1));
    }

    #[test]
    fn char_at_col_maps_display_click_to_char() {
        let chars: Vec<char> = "\treturn".chars().collect();
        assert_eq!(char_at_col(&chars, 0), 0); // tab start
        assert_eq!(char_at_col(&chars, 3), 0); // inside the tab's expansion
        assert_eq!(char_at_col(&chars, 8), 1); // 'r' begins at display col 8
        assert_eq!(char_at_col(&chars, 99), chars.len()); // past EOL -> line end
        assert_eq!(char_at_col(&"abc".chars().collect::<Vec<char>>(), 2), 2);
    }

    #[test]
    fn hit_test_editor_cell_maps_through_gutter_badge_and_scroll() {
        let mut app = App::new(vec![]);
        app.docs[0] = Document::from_str(&tall_content());
        let a = Rect::new(0, 0, 80, 24);
        // gutter is 3 wide: click at x=5 -> char col 2 of scroll_row + y
        assert_eq!(hit_test(a, &app, 5, 2), Hit::EditorCell { row: 2, col: 2 });
        // gutter clicks are ignored
        assert_eq!(hit_test(a, &app, 1, 2), Hit::Nothing);
        // vertical scroll shifts rows
        app.doc_mut().scroll_row = 10;
        assert_eq!(hit_test(a, &app, 5, 2), Hit::EditorCell { row: 12, col: 2 });
        // horizontal scroll shifts cols
        app.doc_mut().scroll_col = 2;
        assert_eq!(hit_test(a, &app, 5, 2), Hit::EditorCell { row: 12, col: 4 });
        // the badge column also shifts content
        app.doc_mut().scroll_row = 0;
        app.doc_mut().scroll_col = 0;
        app.doc_mut().lsp_diags = vec![Diag {
            line: 0,
            start: 0,
            end: 1,
            severity: 1,
            message: "e".into(),
        }];
        assert_eq!(hit_test(a, &app, 5, 2), Hit::EditorCell { row: 2, col: 0 });
        // status and echo rows are never editor cells
        assert_eq!(hit_test(a, &app, 40, 22), Hit::Nothing);
        assert_eq!(hit_test(a, &app, 40, 23), Hit::Nothing);
    }

    #[test]
    fn hit_test_editor_cell_respects_tab_row_offset() {
        let mut app = App::new(vec![]);
        app.docs[0] = named_doc("one.rs", &tall_content());
        app.docs.push(named_doc("two.rs", "b\n"));
        let a = Rect::new(0, 0, 80, 24);
        // row 0 is the tab row; the first editor row sits at y=1
        assert_eq!(hit_test(a, &app, 5, 1), Hit::EditorCell { row: 0, col: 2 });
    }

    #[test]
    fn hit_test_tab_row_activate_and_close() {
        let mut app = App::new(vec![]);
        app.docs[0] = named_doc("one.rs", "a\n");
        app.docs.push(named_doc("two.rs", "b\n"));
        app.active = 1;
        let a = Rect::new(0, 0, 80, 24);
        // labels: "one.rs" at 0..6, "[two.rs] ×" at 7..17 (× at col 16)
        assert_eq!(
            hit_test(a, &app, 2, 0),
            Hit::Tab {
                doc: 0,
                close: false
            }
        );
        assert_eq!(
            hit_test(a, &app, 8, 0),
            Hit::Tab {
                doc: 1,
                close: false
            }
        );
        assert_eq!(
            hit_test(a, &app, 16, 0),
            Hit::Tab {
                doc: 1,
                close: true
            }
        );
        // the gap between labels is Nothing
        assert_eq!(hit_test(a, &app, 6, 0), Hit::Nothing);
    }

    #[test]
    fn tab_line_windows_labels_and_spans_map_to_buffers() {
        let mut app = App::new(vec![]);
        app.docs.clear();
        for i in 0..10 {
            app.docs.push(named_doc(&format!("{i}.rs"), "a\n"));
        }
        app.active = 9;
        let tl = tab_line(&app, 30);
        assert!(
            tl.text.starts_with('…'),
            "clipped window marker: {:?}",
            tl.text
        );
        assert!(tl.lo > 0);
        assert_eq!(tl.spans[0].0, 2, "first span starts after '… '");
        // span k corresponds to buffer lo + k
        let last = tl.spans.last().unwrap();
        assert_eq!(tl.lo + tl.spans.len() - 1, 9);
        assert!(
            last.1 <= 30 + 1,
            "window stays inside the width: {:?}",
            tl.text
        );
    }

    #[test]
    fn hit_test_sidebar_rows_follow_header_and_scroll_head() {
        let mut app = App::new(vec![]);
        app.docs[0] = named_doc("c.rs", &tall_content());
        let items: Vec<TreeItem> = (0..30)
            .map(|i| TreeItem {
                path: format!("f{i}.rs").into(),
                is_dir: false,
                depth: 0,
            })
            .collect();
        app.sidebar = Some(crate::sidebar::Sidebar::new_tree(items, 20));
        let a = Rect::new(0, 0, 80, 24);
        assert_eq!(hit_test(a, &app, 5, 3), Hit::SidebarRow(3));
        // the filter row leads while the tree filter has text
        app.sidebar.as_mut().unwrap().input = "f".into();
        assert_eq!(hit_test(a, &app, 5, 0), Hit::SidebarHeader);
        assert_eq!(hit_test(a, &app, 5, 3), Hit::SidebarRow(2));
        app.sidebar.as_mut().unwrap().input.clear();
        // a cursor below capacity scrolls the head: 22 rows, cursor 25 -> head 4
        app.sidebar.as_mut().unwrap().cursor = 25;
        assert_eq!(hit_test(a, &app, 5, 0), Hit::SidebarRow(4));
        // past the item list is Nothing
        assert_eq!(hit_test(a, &app, 5, 25), Hit::Nothing);
        // the editor keeps its own geometry with the sidebar open
        assert_eq!(hit_test(a, &app, 25, 3), Hit::EditorCell { row: 3, col: 2 });
    }

    #[test]
    fn hit_test_palette_popup_inside_and_outside() {
        let mut app = App::new(vec![]);
        app.handle_command(crate::keymap::Command::CommandPalette);
        let a = Rect::new(0, 0, 80, 24);
        let menu = app.palette_menu.as_ref().unwrap();
        let g = popup_geom(a, &app, menu);
        assert_eq!(hit_test(a, &app, g.x0, g.y0), Hit::Nothing); // border
        assert_eq!(hit_test(a, &app, g.x0 + 1, g.y0 + 1), Hit::Nothing); // filter row
        assert_eq!(hit_test(a, &app, g.x0 + 1, g.y0 + 2), Hit::PaletteRow(0));
        assert_eq!(
            hit_test(a, &app, g.x0 + 1, g.y0 + 1 + g.show_n as u16),
            Hit::PaletteRow(g.show_n - 1)
        );
        assert_eq!(
            hit_test(a, &app, g.x0 + 1, g.y0 + 2 + g.show_n as u16),
            Hit::Nothing
        ); // bottom border
        assert_eq!(hit_test(a, &app, 0, 0), Hit::PaletteOutside);
    }

    #[test]
    fn git_overlay_layout_covers_whole_editor_area() {
        let Ok(pane) =
            crate::terminal::TerminalPane::spawn(22, 80, std::env::temp_dir(), "lazygit", &[])
        else {
            return; // lazygit unavailable in this environment
        };
        let mut app = crate::app::App::new(vec![]);
        app.git_pane = Some(pane);
        let a = ratatui::layout::Rect::new(0, 0, 80, 24);
        let lay = layout(a, &app);
        assert_eq!(lay.view_rows, 0, "the overlay replaces the editor view");
        assert_eq!(
            lay.terminal_h, 22,
            "the overlay owns every view row (24 - status - echo)"
        );
        assert_eq!(lay.status_y, 22, "status line stays put under the overlay");
    }

    #[test]
    fn apply_resize_resizes_git_overlay() {
        let Ok(pane) =
            crate::terminal::TerminalPane::spawn(22, 80, std::env::temp_dir(), "lazygit", &[])
        else {
            return;
        };
        let mut app = crate::app::App::new(vec![]);
        app.git_pane = Some(pane);
        apply_resize(&mut app, (100, 50));
        assert_eq!(
            app.git_pane.as_ref().unwrap().height,
            48,
            "rows - 2 (no tab row: single buffer)"
        );
    }
}
