# Split views (issue #16) — design

Date: 2026-12-31
Status: approved in conversation (topology: single split; one buffer per pane;
orientation togglable; approach A: flat split fields on `Layout`)

## Goal

The editor area can be split into exactly two panes, side-by-side or
stacked, each showing a different buffer, with a draggable divider.
Closes #16.

Deliberately out of scope (see "Later"): recursive split trees, more than
two panes, the same buffer visible in both panes, persisted pane layout
across restarts, startup-split config keys.

## Current state (what this builds on)

- `render::layout()` (`src/render.rs:65`) is the single geometry source
  shared by paint and mouse hit-testing; `Layout` is a flat scalar struct
  (`src/render.rs:44-63`). The editor is implicitly one rect
  `(ed_x, ed_top, ed_w, view_rows)`.
- All view state (cursor, `scroll_row/col`, selections) lives on
  `Document`; `App.docs` + `App.active` with `doc()/doc_mut()` routing to
  `docs[active]` (~100+ call sites).
- The sidebar border drag (#11) proves the divider interaction:
  `mouse_border` latch in `App::handle_mouse` (`src/app.rs:5584-5633`),
  delta → `Command::ResizeSidebar`, `Sidebar::resize` clamps.
- Frame-capture test harness (`TestBackend` + `render::draw`) exists in
  both `src/render.rs` tests and `tests/flow.rs`.

## App state

New fields on `App` (`src/app.rs`):

- `panes: [Option<usize>; 2]` — doc index per pane. `panes[0]` is
  `Some` whenever any doc exists (it is what `active` means today);
  `panes[1]` is `Some` only while split.
- `pane_focus: usize` — 0 or 1.
- `split_dir: SplitDir` — `Horizontal` (side-by-side, default) or
  `Vertical` (stacked).
- `split_at: u16` — divider position in cells from the editor area's left
  edge (Horizontal) or top edge (Vertical). Session-persisted like
  `sidebar_width` (init from default = midpoint, update on change).

Invariant, enforced by one helper `set_pane_doc(&mut self, pane: usize,
idx: usize)` plus a `collapse_split()` / `ensure_split()` pair:

1. `active == panes[pane_focus]` (synced at every mutation; this is what
   keeps the 100+ `doc()/doc_mut()` call sites untouched).
2. `panes[1]` is `Some(idx)` only if `idx != panes[0]` — a buffer never
   appears in both panes.
3. When fewer than two distinct open buffers remain, the split collapses
   (`panes[1] = None`).

Out-of-range doc indices clamp (existing style); nothing panics.

## Geometry (`src/render.rs`)

`Layout` gains `split: Option<SplitGeom>`:

```rust
pub struct SplitGeom {
    pub a: (u16, u16, u16, u16), // x, y, w, h — pane 0
    pub b: (u16, u16, u16, u16), // pane 1
    pub divider: u16,            // column (H) or row (V) of the divider cell
    pub dir: SplitDir,
}
```

`layout()` computes it after the existing `ed_x/ed_w/view_rows` math:

- Horizontal: divider column `ed_x + split_at`, clamped so each side is
  ≥ 10 columns; the divider occupies 1 column of the editor area.
- Vertical: divider row `ed_top + split_at`, each side ≥ 3 rows.
- When unsplit, `split` is `None` and the existing single-rect math is
  unchanged.

`apply_resize` (`src/render.rs:139`) reclamps `split_at` on window
resize and reclamps both panes' scroll (already loops all docs).

`App::viewport_rows()` returns the focused pane's height (today's value
when unsplit), so paging, `clamp_viewport`, and jump recentering become
pane-aware without touching their call sites.

`f.set_cursor_position`'s doc-caret branch uses the focused pane's rect.

## Commands & keys (`src/keymap.rs`)

New `Command` variants (all bindable names + palette items):

| command          | default key            | behavior |
|------------------|------------------------|----------|
| `split_toggle`   | action-mode `v`        | unsplit: create split, pane 1 shows the next buffer after the focused one, focus unchanged, status note names what landed where. Split: collapse (both buffers stay open). Requires ≥ 2 open buffers; otherwise status note `split needs 2 buffers`. |
| `split_focus`    | `Alt-w`                | toggle `pane_focus` (sync `active`). |
| `split_rotate`   | `Alt-v`                | flip `split_dir`, reclamp `split_at`. |
| `split_close`    | none                   | collapse the split (separate bindable name so remappers can bind open/close apart). |
| `resize_split(i16)` | none (drag is primary) | nudge `split_at` by delta, clamped to the same mins as the layout. |

`v`, `Alt-w`, `Alt-v` are free today (checked against the action-mode and
Alt blocks in `keymap.rs`). No new `Pending` arm; the `g` prefix is
untouched.

## Mouse (`src/app.rs::handle_mouse`)

Copy the #11 latch shape:

- New field `mouse_split: bool` beside `mouse_border`.
- `Down(Left)`: if `lay.split` is `Some` and the pointer is within ±1
  cell of `lay.split.divider` along the split axis (and inside the editor
  rows/cols), latch `mouse_split`.
- `Drag`: while latched, emit `Command::ResizeSplit(delta)` (x-delta for
  Horizontal, y-delta for Vertical).
- `Up`: clear the latch.

Divider hit wins over text-selection drag (checked before the selection
anchor path, same precedence as `mouse_border`).

## Rendering (`src/render.rs::draw`)

The editor paint block (gutter, line numbers, badges, git marks, text,
selection, bracket/find highlights) is factored into a function of a pane
rect + doc index and invoked once per visible pane. Changes:

- Divider painted as one cell of `│` (Horizontal) / `─` (Vertical) using
  the existing border/window style.
- The unfocused pane's caret cell renders dimmed (reuse the inactive
  style treatment); `set_cursor_position` fires only for the focused pane.
- Completion/action/goto dropdowns, hover popup anchor to the focused
  pane's rect (they currently anchor to the editor rect — same code,
  rect argument changes).
- Palette, toasts, sidebar, tab row, status/echo lines, terminal band:
  untouched.

Tab row: unchanged geometry (every buffer listed once). Buffers visible in
either pane get the "open" highlight; the focused pane's buffer keeps the
active highlight.

## Buffer lifecycle interplay

- `CloseBuffer` / `request_close`: closes the focused pane's buffer.
  Other pane untouched; split collapses per invariant 3; if the closed
  doc was in the focused pane and other buffers exist, that pane gets the
  next buffer (existing cycle behavior), split kept while ≥ 2 distinct
  buffers remain.
- `NextBuffer`/`PrevBuffer` (`Alt-h`/`Alt-l`) replace only the focused
  pane's doc, cycling through all `docs` (skipping the doc currently in
  the other pane to respect invariant 2).
- Tab click on a buffer shown in the other pane → focus that pane
  instead of re-showing the buffer.
- `NewBuffer`, palette file-open, goto-def: act on the focused pane
  (goto-def opening a new file replaces the focused pane's doc; the jump
  stack is path-keyed already).

## Persistence

`split_dir` and `split_at` join session-persisted UI state next to
`sidebar_width` (`src/app.rs:106` pattern). Which buffer sits in pane 1
is session-only. No new config keys.

## Error handling

All pane mutations route through the `set_pane_doc` / collapse helpers
that re-establish the invariants, so any command sequence (close, cycle,
goto, drag, resize) leaves a consistent two-slot state. No panics;
clamps everywhere.

## Testing (TDD, red first)

Gate: `cargo test --lib` (774 green baseline on this branch) plus
`cargo test --test flow --test lsp_flow`.

1. `layout()` units: split geometry H + V; min-size clamps (10 cols /
   3 rows); shrink-reclamp (extends the
   `layout_clamps_oversized_pane_on_window_shrink` style).
2. Frame capture: two buffers side-by-side render their own text on each
   side; stacked variant too.
3. `v` opens the split (next buffer → pane 1, focus unchanged); note
   when < 2 buffers; `v` again collapses.
4. `Alt-w` moves the painted caret and subsequent edits hit the other
   buffer.
5. Divider drag (`me()` Down/Drag/Up on the divider column) changes
   `split_at`; clamps at the min.
6. `Alt-l` with a split swaps only the focused pane; tab click on pane
   1's buffer focuses it (no duplication).
7. `CloseBuffer` on pane 1's buffer collapses; on pane 0's buffer keeps
   the split with the next buffer.

## Later (explicitly deferred)

- N-pane / recursive split tree: upgrade path is replacing the two-slot
  `panes` + `SplitGeom` with a rect list in `layout()`; geometry stays a
  single source, so it is a refactor, not a rewrite.
- Same buffer in both panes: needs per-pane view state (cursor/scroll/
  selections off `Document`) — a much larger refactor; only worth it if
  users actually ask.
- Session restore of pane assignment; startup-split config.
