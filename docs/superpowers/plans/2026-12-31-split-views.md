# Split Views (issue #16) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Split the editor area into two panes (side-by-side or stacked, draggable divider), each showing a different buffer.

**Architecture:** Two-slot pane model on `App` (`panes: [Option<usize>; 2]`, `pane_focus`) kept consistent with the existing `active`/`doc()` routing by a sync invariant, so the ~100 `doc()/doc_mut()` sites never change. `render::layout()` stays the single geometry source: it grows one `split: Option<SplitGeom>` field, and the existing scalar fields (`ed_x/ed_top/ed_w/view_rows/gutter_w/badge_w/git_w`) keep describing the **focused** pane, so the focused-pane paint/cursor/popup paths stay untouched; the non-focused pane is one new paint pass.

**Tech Stack:** Rust, ratatui 0.30 (`TestBackend` frame-capture tests), crossterm events.

**Spec:** `docs/superpowers/specs/2026-12-31-split-views-design.md`

## Global Constraints

- Test gates: `cargo test --lib` (774 passed baseline on this branch) and `cargo test --test flow --test lsp_flow` (14 + 31). Never bare `cargo test` (stale untracked `tests/smoke.rs` breaks it).
- Never run `cargo fmt` on whole files (HEAD is fmt-dirty; it buries diffs). Never commit the permanently-unstaged fmt-noise files (`src/search.rs`, `src/sidebar.rs`, `src/symbols.rs`, `src/syntax.rs`, `src/toast.rs`, `tests/app.rs`, `tests/symbols.rs`) or stale untracked files (`src/ui.rs`, `src/buffer.rs`, `src/commands.rs`, `tests/smoke.rs`, …).
- Commit with explicit pathspecs and verify `git show --stat` after every commit (repo has a known contaminator that reverts files/refs; re-check `grep -m1 '^version' Cargo.toml` = `0.3.7` and lib count = 774 before branching work if suspicious).
- No new dependencies, no new config keys. Deliberate shortcuts get a `ponytail:` comment naming the ceiling.
- `ResizeSplit(i16)` is a `Command` variant driven by mouse only — it is NOT a bindable name (it needs an argument) and NOT a palette item.

## Review Focus

Failure modes the spec implies but the happy-path tests won't catch; each line gets its test in the named task:

1. **Terminal pane visible + split active**: split rows must net out of the rows left after the terminal band; the status line must not drift (layout nets rows before splitting). → Task 2.
2. **No room for a split** (tiny window, lazygit overlay covering all rows): `layout()` reports `split: None`, paint shows one full-width editor, `view_rows == 0` must not panic. → Task 2.
3. **Pointer over the non-focused pane** (click or wheel): must focus that pane instead of acting on the focused one; a divider drag must not start >1 cell from the divider, and text-drag next to the divider must still work. → Task 4.
4. **Typing `v` in Edit mode inserts `v`** — the split binding is Action-mode only, and `Alt-w`/`Alt-v` must not shadow existing Alt chords. → Task 1.
5. **Close/cycle must never show one buffer in both panes**: closing a pane's buffer refills that pane or collapses; cycling skips the other pane's buffer; direct `active` moves (palette file-open) resync the slots. → Task 5.

---

### Task 1: Pane state, commands, keys

Pure model layer — no rendering changes.

**Files:**
- Modify: `src/app.rs` (App struct ~`:75-186`, ctor init ~`:595-640`, `handle_command` arms near the marks handlers added in #14)
- Modify: `src/keymap.rs` (`Command` enum after `SelectObject`/marks arms `:~785`, `lookup` action-mode block after `'m'`/`'\''` bindings, Alt block `:~1190`, `command_by_name`, `PALETTE_ITEMS`, bindable-names test list)
- Test: same files' `mod tests`

**Interfaces:**
- Consumes: nothing from other tasks.
- Produces (used by Tasks 2-5):
  - `src/app.rs`: `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum SplitDir { Horizontal, Vertical }`
  - App fields: `pub panes: [Option<usize>; 2]`, `pub pane_focus: usize`, `pub split_dir: SplitDir`, `pub split_at: u16`, `pub mouse_split: bool` (all initialized: `[Some(0), None]`, `0`, `Horizontal`, `40`, `false`)
  - App consts: `pub const SPLIT_MIN_COLS: u16 = 10;` `pub const SPLIT_MIN_ROWS: u16 = 3;` (in `src/app.rs`; Task 2's layout uses them)
  - App methods: `fn sync_active(&mut self)` (`self.active = self.panes[self.pane_focus].unwrap_or(self.active)`), `fn set_pane_doc(&mut self, pane: usize, idx: usize)` (if the other pane shows `idx`, swap slots; then `panes[pane] = Some(idx)`; `sync_active`), `fn try_open_split(&mut self)` (pane 1 gets the first doc index walking forward from `panes[pane_focus] + 1` mod `docs.len()` that differs from `panes[0]`; none → status note `"split needs 2 buffers"` and no split), `fn collapse_split(&mut self)` (`panes[1] = None; pane_focus = 0;` sync)
  - `src/keymap.rs`: `Command::SplitToggle`, `Command::SplitFocus`, `Command::SplitRotate`, `Command::SplitClose`, `Command::ResizeSplit(i16)`; bindable names `split_toggle`/`split_focus`/`split_rotate`/`split_close`; palette items for those four; bindings: Action-mode `KeyCode::Char('v') if plain => SplitToggle`, Alt block `Char('w') => SplitFocus`, `Char('v') => SplitRotate`

- [ ] **Step 1: Write failing keymap tests** (next to `mark_prefixes_capture_their_label`):

```rust
#[test]
fn split_keys_are_bound() {
    assert_eq!(
        lookup(Mode::Action, None, &key(KeyCode::Char('v'), KeyModifiers::NONE)),
        Some(Command::SplitToggle)
    );
    assert_eq!(
        lookup(Mode::Edit, None, &key(KeyCode::Char('v'), KeyModifiers::NONE)),
        Some(Command::InsertChar('v')) // Edit mode still types 'v' (Review Focus 4)
    );
    assert_eq!(
        lookup(Mode::Action, None, &key(KeyCode::Char('w'), KeyModifiers::ALT)),
        Some(Command::SplitFocus)
    );
    assert_eq!(
        lookup(Mode::Action, None, &key(KeyCode::Char('v'), KeyModifiers::ALT)),
        Some(Command::SplitRotate)
    );
    assert_eq!(command_by_name("split_toggle"), Some(Command::SplitToggle));
    assert_eq!(command_by_name("split_close"), Some(Command::SplitClose));
}
```

Also append `"split_toggle", "split_focus", "split_rotate", "split_close"` to the bindable-names list test (after `"jump_mark"`).

- [ ] **Step 2: Run to verify failure** — `cargo test --lib -- split_keys_are_bound` → compile error (no variant `SplitToggle`).
- [ ] **Step 3: Add the five `Command` variants** (after `JumpMark(char),`), the two `lookup` arms (action-mode `v` after the marks bindings; Alt-`w`/Alt-`v` inside the existing `if key.modifiers.contains(ALT)` match), the four `command_by_name` arms, and the four `PALETTE_ITEMS` entries (copy the marks items' shape).
- [ ] **Step 4: Run to verify pass** — same command → PASS; also run the bindable-names test.
- [ ] **Step 5: Write failing App model tests** (`mod tests`, near the #14 marks tests):

```rust
#[test]
fn split_toggle_model_invariants() {
    let mut app = App::new(vec![]);
    app.docs[0] = named("a.rs", "A\n");
    // one buffer: toggle notes and stays unsplit
    app.handle_command(crate::keymap::Command::SplitToggle);
    assert_eq!(app.panes, [Some(0), None]);
    assert!(app.status.as_ref().unwrap().0.contains("2 buffers"));
    app.docs.push(named("b.rs", "B\n"));
    app.handle_command(crate::keymap::Command::SplitToggle);
    assert_eq!(app.panes, [Some(0), Some(1)]);
    assert_eq!(app.active, 0); // focus stays
    app.handle_command(crate::keymap::Command::SplitFocus);
    assert_eq!(app.active, 1);
    // set_pane_doc must never show one buffer twice: opening b in the
    // focused pane swaps the slots instead (Review Focus 5)
    app.set_pane_doc(app.pane_focus, 0);
    assert_eq!(app.panes, [Some(1), Some(0)]);
    assert_eq!(app.active, 0);
    app.handle_command(crate::keymap::Command::SplitClose);
    assert_eq!(app.panes, [Some(0), None]); // collapse leaves focus at 0
    // rotate flips dir and never touches slots
    app.handle_command(crate::keymap::Command::SplitToggle);
    app.handle_command(crate::keymap::Command::SplitRotate);
    assert_eq!(app.split_dir, SplitDir::Vertical);
    // nudge clamps (upper clamp against screen width happens in layout, Task 2)
    app.handle_command(crate::keymap::Command::ResizeSplit(-500));
    assert_eq!(app.split_at, crate::app::SPLIT_MIN_COLS);
}
```

(`named(name, content)` already exists in app.rs test helpers.)

- [ ] **Step 6: Run to verify failure** — `cargo test --lib -- split_toggle_model` → FAIL (no fields).
- [ ] **Step 7: Implement fields, consts, the four methods, and the five `handle_command` arms.** Arms: `SplitToggle` → `if app.panes[1].is_some() { collapse_split() } else { try_open_split() }`; `SplitFocus` → `pane_focus ^= 1; sync_active();` (no-op note when unsplit); `SplitRotate` → flip `split_dir`; `SplitClose` → collapse; `ResizeSplit(d)` → when split, `split_at = split_at.saturating_add_signed(d).max(SPLIT_MIN_COLS)` (set the status line to `split: left|right` / `split: top|bottom` on SplitToggle open/close so users see what happened).
- [ ] **Step 8: Run gates** — `cargo test --lib` (expect 774 + 2 new passing, 0 failed) and `cargo test --test flow --test lsp_flow`.
- [ ] **Step 9: Commit** — `git add src/app.rs src/keymap.rs && git commit -m "feat: split pane state, commands and keys (#16)" && git show --stat HEAD`

---

### Task 2: Layout geometry (`layout()` stays the single source)

**Files:**
- Modify: `src/render.rs` (`Layout` struct `:44-63`, `layout()` `:65-135`, tests `:4568+` where the existing layout tests live)
- Modify: `src/app.rs` (`viewport_rows()` `:~6366`)

**Interfaces:**
- Consumes: Task 1's `App::panes/pane_focus/split_dir/split_at`, `SPLIT_MIN_COLS/ROWS`, `SplitDir`.
- Produces (used by Tasks 3-4):
  - `src/render.rs`:
    ```rust
    #[derive(Debug, Clone, Copy, PartialEq)]
    pub struct PaneGeom {
        pub x: u16, pub y: u16, pub w: u16, pub h: u16,
        pub gutter_w: u16, pub badge_w: u16, pub git_w: u16,
    }
    #[derive(Debug, Clone, Copy, PartialEq)]
    pub struct SplitGeom {
        pub other: PaneGeom, // the NON-focused pane
        pub divider: u16,    // divider column (H) / row (V), absolute
        pub dir: crate::app::SplitDir,
    }
    ```
    plus `Layout.split: Option<SplitGeom>`. Contract: when `split == Some`, the scalar fields `ed_x/ed_top/ed_w/view_rows/gutter_w/badge_w/git_w` describe the **focused** pane exactly (so all existing draw/cursor/popup code keeps working); `status_y` still marks the true bottom (`ed_top + total_view_rows + terminal_h`).
  - `pub fn clamp_split_at(at: u16, usable: u16, dir: crate::app::SplitDir) -> Option<u16>` — `None` when `usable < 2*MIN + 1` (MIN = cols or rows by dir), else `Some(at.clamp(MIN, usable - MIN - 1))`. Shared by `layout()` and `App::viewport_rows()` (single source for "is a split possible and where is the divider").
  - `pub fn focused_rows(total_view: usize, dir: SplitDir, at: u16, focused_second: bool) -> usize` — `total_view` for Horizontal; `at as usize` (top) or `total_view - at as usize - 1` (bottom) for Vertical. Shared by `layout()` and `viewport_rows()`.

- [ ] **Step 1: Write failing layout tests** (render.rs tests, after `layout_clamps_oversized_pane_on_window_shrink`):

```rust
fn split_app(dir: SplitDir, at: u16, focus: usize) -> App {
    let mut app = App::new(vec![]);
    app.docs[0] = crate::document::Document::from_str("AAAA\n");
    app.docs.push(crate::document::Document::from_str("BBBB\n"));
    app.show_line_numbers = true; // gutter_w = 3 for 1-line docs... verify against
    // the unsplit layout of the same app in the test body if numbers differ
    app.panes = [Some(0), Some(1)];
    app.split_dir = dir;
    app.split_at = at;
    app.pane_focus = focus;
    app
}

#[test]
fn split_layout_horizontal() {
    // 80 cols, no sidebar, split_at 40: pane A w=40, divider col 40, pane B w=39
    let app = split_app(SplitDir::Horizontal, 40, 0);
    let lay = layout(Rect::new(0, 0, 80, 24), &app);
    let sg = lay.split.expect("split active");
    assert_eq!(sg.dir, SplitDir::Horizontal);
    assert_eq!(sg.divider, 40);
    assert_eq!(sg.other.x, 41);
    assert_eq!(sg.other.w, 39);
    assert_eq!(sg.other.h, 22);
    // focused scalars describe pane A (focus 0)
    assert_eq!((lay.ed_x, lay.ed_w, lay.view_rows), (0, 40, 22));
    // and focus 1 swaps them
    let lay = layout(Rect::new(0, 0, 80, 24), &split_app(SplitDir::Horizontal, 40, 1));
    assert_eq!((lay.ed_x, lay.ed_w), (41, 39));
    assert_eq!(lay.split.unwrap().other.x, 0);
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
    // ... app.terminal = Some(pane with visible = true, height ~6) ...
    let lay = layout(Rect::new(0, 0, 80, 24), &app);
    assert_eq!(lay.status_y, 24 - 2); // same as unsplit
    let sg = lay.split.unwrap();
    assert_eq!(sg.divider, lay.ed_top + 5);
    // A.h + 1 + B.h == view rows left after the terminal band:
    let total = /* focused_rows both sides */ lay.view_rows + sg.other.h + 1;
    assert_eq!(total as u16, 22 - lay.terminal_h);
}
```

- [ ] **Step 2: Run to verify failure** — `cargo test --lib -- split_layout` → compile error (`split` field missing).
- [ ] **Step 3: Implement.** In `layout()`: factor the existing `gutter_w`/`badge_w`/`git_w` block into `fn pane_cols(app: &App, doc_idx: usize) -> (u16, u16, u16)` (same math, different doc); compute `total_view = base_view - terminal_h` as today. When `app.panes[1].is_some()` and `clamp_split_at(app.split_at, usable, dir)` is `Some(at)` (usable = `ed_w` for H, `total_view` for V), build A/B `PaneGeom`s (A at `ed_x`/`ed_top` with width/height `at`; B at divider+1 with the remainder; each pane's cols from `pane_cols` of its own doc — `ponytail:` recompute per frame, cheap), set `split = Some(SplitGeom { other: <non-focused geom>, divider: ed_x + at (H) / ed_top + at (V), dir })`, and overwrite the scalar fields with the **focused** pane's rect (`ed_x/ed_w` from A or B; for V, `ed_top` becomes A.y or B.y and `view_rows` the focused `h` via `focused_rows`). Otherwise `split = None` and behavior is byte-identical to today. Keep `status_y: ed_top_total + total_view + terminal_h` — computed from the UNsplit top row so the status line never moves (unchanged when unsplit).
- [ ] **Step 4: Run to verify pass** — `cargo test --lib -- split_layout` → PASS; full `cargo test --lib` — the existing `layout_is_the_single_geometry_source` and paint tests must stay green (unsplit path unchanged).
- [ ] **Step 5: viewport_rows.** Add app.rs test:

```rust
#[test]
fn viewport_rows_follows_focused_split_pane() {
    let mut app = App::new(vec![]);
    app.docs.push(named("b.rs", "B\n"));
    app.panes = [Some(0), Some(1)];
    app.split_dir = SplitDir::Vertical;
    app.split_at = 5;
    let full = app.viewport_rows(); // unsplit-height reference
    app.pane_focus = 1;
    assert_eq!(app.viewport_rows(), full - 5 - 1); // below a 5-row top pane
}
```

then change `App::viewport_rows()` to route through `render::clamp_split_at`/`focused_rows` when `panes[1].is_some()` (base = `view_height(terminal size, tabs)` as today). Keep a `ponytail:` comment that viewport_rows ignores the terminal band (pre-existing inconsistency, out of scope).

- [ ] **Step 6: Run gates, commit** — `cargo test --lib` + flow suites green → `git add src/render.rs src/app.rs && git commit -m "feat: split geometry in layout(), single source of truth (#16)"`

---

### Task 3: Paint the second pane

**Files:**
- Modify: `src/render.rs` (editor paint block `:845-959` + selection block after it; `draw()` `:577+`)
- Test: `src/render.rs` tests (frame-capture pattern: `buffer_of(app, w, h)` at `:2099` + `b[(x, y)].symbol()` indexing, as existing paint tests do)

**Interfaces:**
- Consumes: Task 2's `lay.split: Option<SplitGeom>`, `PaneGeom`.
- Produces: `fn paint_pane(buf: &mut Buffer, app: &App, g: PaneGeom, doc_idx: usize, focused: bool)` used for the non-focused pane (the focused pane calls it too, with its `PaneGeom` built from `lay`'s scalars); the divider cell (`'│'` H / `'─'` V) painted across the editor rows at `sg.divider` in the same border style the palette popup uses.

- [ ] **Step 1: Write failing frame tests** (render.rs tests):

```rust
#[test]
fn split_paints_both_buffers_side_by_side() {
    // app: doc "AAA…" left, doc "BBB…" right, H split at 20 in 80x24
    let b = buffer_of(&app, 80, 24);
    assert_eq!(&row_of(&b, 0)[0..3], "AAA"); // focused pane content at x=0
    assert_eq!(b[(21, 0)].symbol(), "│");    // divider column
    assert_eq!(b[(22, 0)].symbol(), "B");    // other pane's doc
}

#[test]
fn split_paints_stacked_and_dims_other_caret() {
    // V split at 5: doc A rows 0..4, divider row 5, doc B from row 6
    let b = buffer_of(&app, 80, 24);
    assert_eq!(b[(0, 5)].symbol(), "─");
    assert_eq!(b[(0, 6)].symbol(), "B");
    // caret cell in the non-focused pane carries the DIM modifier
    assert!(b[(caret_x, caret_y)].has_modifier(ratatui::style::Modifier::DIM));
}
```

(`row_of` = whatever row-text pattern the existing paint tests already use; if none, `[0..n].map(|x| b[(x,y)].symbol())`. The two app setups follow the existing paint tests' construction; `split_app`-style state wiring from Task 2.)

- [ ] **Step 2: Run to verify failure** — FAIL (single editor only; no divider).
- [ ] **Step 3: Implement.** Extract the per-row loop body (`:845-959`: line number, badge, git gutter, base text, syntax colors, preview ghost) into `paint_pane` parameterized purely by `g` and `doc_idx` (it reads `ed_x`/`total_gutter_w`/`y`/`avail` today — swap for `g.x`, `g.gutter_w + g.badge_w + g.git_w`, `g.y + row`, `g.w`; selection painting for the other pane extracts the same way from the selection block). In `draw()`: build the focused `PaneGeom` from `lay`'s scalars, call `paint_pane(..., focused = true)`; when `lay.split` is `Some`, call it again for `app.panes[1 - app.pane_focus]` with `focused = false`. In `paint_pane`, when `!focused`: skip cursor-line special styles (plain `line_no` gutter) and add `Modifier::DIM` to the caret cell when that doc's cursor line renders in this pane. After both panes, paint the divider glyph over the divider column/row for the editor's row span (`sg.other.y .. sg.other.y + sg.other.h` for H — both panes share it; full `ed_w` columns for V).
- [ ] **Step 4: Run to verify pass** — new frame tests PASS; full `cargo test --lib` green (single-pane frames unchanged — that's the regression net).
- [ ] **Step 5: Commit** — `git add src/render.rs && git commit -m "feat: paint both split panes with divider and dimmed inactive caret (#16)"`

---

### Task 4: Mouse — focus-on-click/wheel, divider drag

**Files:**
- Modify: `src/app.rs` (`handle_mouse` Down/Drag/Up `:~5584-5650`, `mouse_scroll` `:~6025`, `mouse_click` `Hit::Tab` arm `:~5975`)
- Test: app.rs tests (`me()` at `:~11802` / `click()` helpers exist; `border_drag_resizes_sidebar_width` `:~11917` is the drag template)

**Interfaces:**
- Consumes: Task 2's `lay.split`/`divider`, Task 1's `mouse_split` field and `ResizeSplit` handler.
- Produces: `fn focus_pane_at(&mut self, area: Rect, x: u16, y: u16)` — if a split is live, the point is inside `lay.split.other` and NOT within ±1 of the divider, set `pane_focus` to the other slot + `sync_active()`. Used by `Down` (before the anchor latch) and by the scroll branch of `handle_mouse` (before routing to `mouse_scroll`). No `Hit`/`hit_test` changes: focus flips first, hit-test re-runs `layout()` against the newly focused pane whose scalars now cover the point.

- [ ] **Step 1: Write failing mouse tests** (app.rs tests):

```rust
#[test]
fn divider_drag_resizes_split() {
    // app: two named docs, H split, split_at 40 (80x24 → divider col 40)
    app.handle_mouse(80, 24, &me(MK::Down(MouseButton::Left), 40, 5));
    assert!(app.mouse_split);
    app.handle_mouse(80, 24, &me(MK::Drag(MouseButton::Left), 45, 5));
    assert_eq!(app.split_at, 45);
    app.handle_mouse(80, 24, &me(MK::Up(MouseButton::Left), 45, 5));
    assert!(!app.mouse_split);
    // far from the divider: no latch, normal text click (Review Focus 3)
    app.handle_mouse(80, 24, &me(MK::Down(MouseButton::Left), 60, 5));
    assert!(!app.mouse_split);
}

#[test]
fn click_and_wheel_focus_the_other_pane() {
    // H split at 40, focus 0; click inside pane B at (60, 2):
    click(&mut app, 60, 2, MouseButton::Left);
    assert_eq!(app.pane_focus, 1);
    assert_eq!(app.active, 1); // and the caret lands in doc B
    // wheel over pane B while focus is back on 0: focus switches, that doc scrolls
    app.pane_focus = 0;
    app.handle_mouse(80, 24, &me(MK::ScrollDown, 60, 2));
    assert_eq!(app.pane_focus, 1);
    assert!(app.docs[1].scroll_row > 0);
}

#[test]
fn tab_click_focuses_pane_showing_that_buffer() {
    // panes [Some(0), Some(1)], focus 0; clicking doc 1's tab focuses pane 1
    // (tab row geometry: docs.len() >= 2 → tabs on)
    click(&mut app, TAB_X_OF_DOC1, 0, MouseButton::Left);
    assert_eq!(app.pane_focus, 1);
    assert_eq!(app.active, 1);
}
```

- [ ] **Step 2: Run to verify failure** — `cargo test --lib -- divider_drag_resizes_split click_and_wheel tab_click_focuses` → FAIL (no latch/focus logic).
- [ ] **Step 3: Implement.** In the Down arm: after the existing `mouse_border` latch line, add `self.mouse_split = lay.split.is_some() && (within ±1 of sg.divider along the split axis) && y within the editor's full row span` (mirror the `mouse_border` expression; sidebar check stays first — divider can't collide with the sidebar edge). Then call `self.focus_pane_at(area, x, y)` **before** the `mouse_anchor`/selection latch so anchor coordinates measure against the newly focused pane. Drag arm: if `self.mouse_split` → `handle_command(Command::ResizeSplit(x_delta))` (H) or `(y_delta)` (V), tracking last position in `mouse_last` like `mouse_border` does. Up arm: clear `mouse_split` beside `mouse_border`. Scroll branch: call `focus_pane_at` first. `Hit::Tab` arm in `mouse_click`: if split and `panes[1] == Some(doc)` → `pane_focus = 1; sync_active();` else if `panes[0] == Some(doc)` → `pane_focus = 0; sync_active();` else existing `self.active = doc` behavior (Task 5's `sync_panes` resyncs the slot on next key).
- [ ] **Step 4: Run gates** — targeted PASS, then `cargo test --lib` + flow suites green.
- [ ] **Step 5: Commit** — `git add src/app.rs && git commit -m "feat: split divider drag and cross-pane click/wheel focus (#16)"`

---

### Task 5: Buffer lifecycle (close / cycle / resync invariants)

**Files:**
- Modify: `src/app.rs` (`cycle_buffer` `:~709`, `close_active` `:~6222` — the removal path behind `request_close`; `handle_key` top)
- Test: app.rs tests

**Interfaces:**
- Consumes: Task 1's `set_pane_doc`, `collapse_split`, `sync_active`.
- Produces: `fn repair_panes_after_close(&mut self)` — after a doc is removed from `self.docs`, shift stale indices, drop dangling ones, refill an emptied pane with the first doc not shown elsewhere (keep the split while ≥ 2 distinct buffers remain), else collapse; always `sync_active()`. And `fn sync_panes(&mut self)` — called at the top of `handle_key`: when unsplit, `panes[0] = Some(active)`; when split and `active` moved behind our back (palette file-open does `self.active = …`), adopt it into the focused pane (swapping out of the other pane if it held it). `ponytail:` top-of-key resync instead of touching every `self.active =` site (~30 of them).

- [ ] **Step 1: Write failing lifecycle tests** (app.rs tests):

```rust
#[test]
fn cycle_skips_other_panes_buffer() {
    // 3 docs, split: panes [Some(0), Some(2)], focus 0
    app.handle_command(crate::keymap::Command::NextBuffer); // Alt-l
    assert_eq!(app.panes, [Some(1), Some(2)]); // NOT [Some(2), Some(2)]
    assert_eq!(app.active, 1);
    app.handle_command(crate::keymap::Command::NextBuffer); // wraps, skipping 2
    assert_eq!(app.panes, [Some(0), Some(2)]);
}

#[test]
fn close_refills_or_collapses() {
    // split panes [Some(0), Some(1)], focus 1, third doc open (idx 2):
    app.handle_command(crate::keymap::Command::CloseBuffer); // closes doc 1
    assert_eq!(app.panes[1], Some(2)); // pane refilled, split stays (indices shifted)
    app.handle_command(crate::keymap::Command::CloseBuffer); // closes doc 2
    assert_eq!(app.panes, [Some(0), None]); // <2 distinct buffers: collapse
    assert_eq!(app.pane_focus, 0);
}

#[test]
fn direct_active_moves_resync_panes() {
    // Review Focus 5: palette-style direct assignment must not leave stale slots
    let mut app = /* split with panes [Some(0), Some(1)], focus 0 */;
    app.active = 2; // like palette file-open does
    app.handle_key(action_key('v')); // SplitToggle via key → sync_panes first
    assert_eq!(app.panes[0], Some(2));
}
```

- [ ] **Step 2: Run to verify failure** — FAIL (close ignores panes; cycle ignores them; slots go stale).
- [ ] **Step 3: Implement.** `cycle_buffer`: when `panes[1].is_some()`, candidates = all doc indices except the other pane's doc; step `dir` from the focused pane's doc among candidates; `set_pane_doc(pane_focus, next)`. Unsplit: identical to today (candidate set is all docs; `set_pane_doc(0, next)` keeps `panes[0] == active`). `close_active`: after `self.docs.remove(...)`, call `repair_panes_after_close()`. `handle_key`: first line `self.sync_panes();`.
- [ ] **Step 4: Run gates** — `cargo test --lib` + flow suites; ALL existing `CloseBuffer`/`NextBuffer` tests must stay green (with `panes[1] == None` the skip set is empty and `panes[0]` mirrors `active` — unsplit behavior identical).
- [ ] **Step 5: Commit** — `git add src/app.rs && git commit -m "feat: keep pane slots consistent across buffer close and cycling (#16)"`

---

### Task 6: Docs, final gate, PR

**Files:**
- Modify: `README.md` (key tables, palette/bindable-command table)
- Modify: `docs/REFERENCE.md` (keys table, palette table, bindable-names list)

- [ ] **Step 1: README**: add a Motion-table row for `` `v` `` = "split: open/close second pane (side-by-side or stacked)"; add `split_toggle`/`split_focus`/`split_rotate`/`split_close` rows to the bindable-command table with keys `v`, `Alt-w`, `Alt-v`; one short paragraph: divider drag, click/wheel focuses a pane, panes never show the same buffer twice, `Alt-h`/`Alt-l` swap only the focused pane.
- [ ] **Step 2: REFERENCE**: mirror the same additions in the keys table, palette table, and bindable-names list.
- [ ] **Step 3: Full gates** — `cargo test --lib` (expect 774 + ~14 new, 0 failed) and `cargo test --test flow --test lsp_flow`.
- [ ] **Step 4: Commit docs, push branch, open PR** — `gh pr create --body-file` (backticks in body; zsh eats `-b`). Body: closes #16; two-pane split (H/V), `v` / `Alt-w` / `Alt-v`, divider drag, lifecycle invariants, test counts. Then STOP — the user approves and merges.

---

## Self-review notes (author, post-write)

- Spec coverage: state/commands/keys (Task 1), geometry + min-clamps + no-room fallback (Task 2), paint + divider + dimmed caret (Task 3), divider drag + cross-pane focus + tab routing (Task 4), close/cycle/collapse invariants (Task 5), docs + PR (Task 6). Spec's "Later" items (per-pane status, more panes, persistence to disk) have no tasks — correct.
- One recorded deviation from spec: `resize_split` is not a bindable name or palette item (the command takes an i16 delta only the mouse drag can supply).
- Type consistency: `SplitDir`/`SplitGeom`/`PaneGeom`/`clamp_split_at`/`focused_rows` identical across Tasks 1-4; `panes`/`pane_focus`/`split_at`/`split_dir`/`mouse_split` identical across all tasks.
- Review Focus lines 1-5 each carry a test (Tasks 2/2/4/1/5).
