# platypus Phase 0 (MVP) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build `platypus`, a ~3–5k-line single-crate Rust terminal editor where edit mode is home and Esc enters a slim selection-first action mode, per the spec.

**Architecture:** Single crate, 8–9 focused modules (`app`, `document`, `undo`, `keymap`, `prompt`, `render`, `input`, `watch`, `main`). Immediate-mode rendering from ropey buffers; keymap is data (`key → Command`) looked up per mode; every tick is poll → decode → Command → mutate → redraw.

**Tech Stack:** Rust (edition 2021, stable), ratatui + crossterm, ropey, `libc` (SIGTSTP only). std for everything else, including file watching (mtime polling).

**Spec:** `docs/superpowers/specs/2026-11-01-platypus-phase0-design.md`

## Global Constraints

- Deps limited to: `ratatui`, `crossterm`, `ropey`, `libc` (signal calls only). No async, no worker threads, no other crates.
- UTF-8 only: files that don't decode as UTF-8 refuse to open with a clear error.
- Positions (cursor, selection anchor/head, edits) are ropey **char offsets** (`usize`), never byte offsets.
- Keybindings exactly as the spec's tables (Global Ctrl, Edit mode, Action mode). `Ctrl-\` stays unbound (reserved).
- Soft wrap: out of scope — no-wrap, horizontal scroll follows cursor.
- Single selection per document in Phase 0, stored as `selections: Vec<Selection>`.
- Unit tests live in `#[cfg(test)] mod tests` per module; the one flow test in `tests/flow.rs`.
- Commit after every task's passing step set; conventional commit messages.

## Review Focus

Failure modes the spec implies but no task headline tests exercise — each pinned by a test in the named task:

1. Opening a binary/non-UTF-8 file → clean error message, no panic, no partial buffer (Task 1).
2. Save failure (e.g. EACCES) → error in status bar, buffer stays dirty, nothing lost (Task 1).
3. External mtime change while buffer is dirty → confirm prompt offered, **not** silent reload (Task 10).
4. Render at degenerate sizes: 1-column terminal, empty document, cursor past EOL → clamped, no panic (Task 3).
5. Panic while terminal is in raw mode → terminal restored before the panic prints (Task 11; manual check with exact command, not automatable cheaply).

---

### Task 1: Cargo scaffold + Document file IO

**Files:**
- Create: `Cargo.toml`, `src/main.rs` (empty `fn main` placeholder for now), `src/document.rs`
- Test: `src/document.rs` inline tests

**Interfaces:**
- Consumes: nothing.
- Produces: `document::Document { rope: ropey::Rope, path: Option<PathBuf>, dirty: bool, line_ending: LineEnding }`; `enum LineEnding { LF, CRLF }`; `enum OpenError { Io(String), NotUtf8 }`; `Document::empty() -> Document`, `Document::open(path: &Path) -> Result<Document, OpenError>`, `Document::save(&mut self) -> Result<(), String>`, `Document::insert(&mut self, at: usize, text: &str)`, `Document::remove(&mut self, from: usize, len: usize)`, `Document::slice(&self, from: usize, len: usize) -> String`.

- [ ] **Step 1:** `cargo init --name platypus`; add deps `ratatui`, `crossterm`, `ropey` (latest stable); empty `src/main.rs`. Commit scaffold.
- [ ] **Step 2:** Write failing tests in `document.rs`: open valid file yields exact rope text; CRLF file → `line_ending == CRLF` and text normalized to `\n` in the rope, CRLF restored on save round-trip; `OpenError::NotUtf8` for a file containing `0xFF` bytes; save to a read-only path returns `Err` and leaves `dirty == true` (create temp file, `chmod 0o444`); `insert`/`remove` set `dirty` and `slice` returns the substring.
- [ ] **Step 3:** Run `cargo test document` — verify failures above are compile/"not implemented" failures.
- [ ] **Step 4:** Implement `document.rs` per Interfaces. `open`: read bytes, `String::from_utf8` → map err to `NotUtf8`, detect `\r\n` presence before normalizing to `\n`, build `Rope`. `save`: re-apply `line_ending`, write atomically-enough (`write` to the path), on error return message string. ropey insert/remove take byte offsets — remember offsets are **chars**; convert with `rope.byte_to_char`/`char_to_byte` internally so the public API stays char-based.
- [ ] **Step 5:** `cargo test` passes. Commit.

### Task 2: Undo history

**Files:**
- Modify: `src/document.rs`, `src/undo.rs` (create)
- Test: `src/undo.rs` inline tests

**Interfaces:**
- Consumes: `Document.rope`.
- Produces: `undo::Change { at: usize, inserted: String, removed: String }` with `Change::apply(&self, rope: &mut Rope)` and `Change::invert(&self) -> Change`; `undo::History { fn push(&mut self, c: Change), fn undo(&mut self, rope: &mut Rope) -> Option<Change>, fn redo(&mut self, rope: &mut Rope) -> Option<Change> }` (push clears the redo stack); `Document::edit(&mut self, at: usize, insert: &str, remove_len: usize)` — the only edit path from here on (rewires `insert`/`remove` to it), records history, sets `dirty`; `Document::undo(&mut self) -> bool`, `Document::redo(&mut self) -> bool` (also: cursor clamping stays in later tasks; here just rope correctness).

- [ ] **Step 1:** Failing tests: `Change` apply/invert round-trip on a rope ("hello" insert at 5, invert removes); `History::undo/redo` sequences; push-then-push clears redo (undo, push new change, redo → `None`).
- [ ] **Step 2:** Run — fail. **Step 3:** Implement `undo.rs`; `Change::apply`: `rope.remove(at, removed.chars().count())` then `rope.insert(at, &inserted)` (order: remove first — offsets in `Change` are pre-state; if `removed` is empty skip it).
- [ ] **Step 4:** Rewire `Document::insert/remove` to call `edit`; add `Document::edit/undo/redo`; existing Task-1 tests still pass. **Step 5:** `cargo test`; commit.

### Task 3: App state + minimal render (viewport, status bar)

**Files:**
- Create: `src/app.rs`, `src/render.rs`
- Test: both inline; render tests use ratatui `TestBackend`

**Interfaces:**
- Consumes: `Document`.
- Produces: `app::Mode { Edit, Action }`; `app::App { docs: Vec<Document>, active: usize, mode: Mode, status: Option<(String, bool)>, // (msg, is_error); fn new(path: Option<PathBuf>) -> App; fn doc(&self) -> &Document; fn doc_mut(&mut self) -> &mut Document }`; per-doc viewport fields added to `Document`: `scroll_row: usize, scroll_col: usize`; `render::draw(f: &mut Frame, app: &App)`; pure helper `render::clamp_scroll(cursor_row: usize, cursor_col: usize, area: (u16, u16), scroll: (usize, usize)) -> (usize, usize)` (viewport keeps cursor visible; no wrap).

- [ ] **Step 1:** Failing render tests (TestBackend, 24×80): doc with 3 visible lines renders their text at rows 0..2 and status bar on the last row contains the file path and mode name `EDIT`; `clamp_scroll`: cursor at row 30 in a 20-row area → scroll_row becomes 11 (cursor on last visible row); 1-column area + empty doc + cursor offset 0 → no panic, renders one cell.
- [ ] **Step 2:** Run — fail. **Step 3:** Implement `app.rs` (plain state) and `render.rs`: `draw` = vertical split [viewport, 1-row status]; viewport renders lines `scroll_row..scroll_row+height`, each column-sliced at `scroll_col..` (chars, not bytes); `clamp_scroll` = simple follow (if cursor above/below or left/right of window, scroll just enough).
- [ ] **Step 4:** `main.rs`: `ratatui::init()` / run one `terminal.draw(|f| draw(f, &app))` / `ratatui::restore()` so `cargo run -- somefile` visibly opens. **Step 5:** `cargo test` + eyeball `cargo run`. Commit.

### Task 4: Keymap core + Edit-mode typing/motion loop

**Files:**
- Create: `src/keymap.rs`, `src/input.rs`; modify `src/main.rs` (event loop), `src/app.rs`
- Test: `keymap.rs` inline tests

**Interfaces:**
- Produces: `keymap::Command` enum with at least: `InsertChar(char) InsertNewline Indent Backspace Delete GoToLineStart GoToLineEnd Move(Motion, Select) Save Undo Redo Find Open CloseBuffer Quit Suspend Nop` (later tasks extend: selection ops, `Motion::WordForward/WordBackward`, object/char-jump commands — extend the enum then, don't pre-declare); `keymap::Motion { Left Right Up Down PageUp PageDown Home End }`; `keymap::Select { Move, Extend }`; `keymap::lookup(mode: Mode, key: &KeyEvent) -> Option<Command>`; `app::App::handle_command(cmd: Command)` handling the commands above (typing into doc, motion incl. cursor clamping to rope length and line bounds, save/undo/redo wiring, `Nop`); event loop: `crossterm::event::poll(10ms)` → `read()` → `lookup(app.mode, &key)` → `handle_command` → redraw.
- Edit mode bindings exactly from spec: printable → `InsertChar` (except bound Ctrls), Enter/Tab/Backspace/Delete/arrows/Home/End/PgUp/PgDn, Ctrl-A/Ctrl-E line bounds, global Ctrls. Action mode in this task: arrows/Home/End/Pg keys only (full action keymap lands Tasks 5–8).

- [ ] **Step 1:** Failing keymap tests: in Edit mode `Char('a')` → `InsertChar('a')`, `Ctrl-S` → `Save` in **both** modes, `Ctrl-A` → `GoToLineStart` in Edit only; unbound key in Action mode (e.g. `Char('q')` for now) → `None`.
- [ ] **Step 2:** Run — fail. **Step 3:** Implement `lookup` as static tables per mode + a Ctrl-prefix table (match on `KeyCode::Char` + `Modifiers::CONTROL`). **Step 4:** Wire the loop in `main.rs`/`input.rs`; implement `handle_command` for the listed commands: editing goes through `Document::edit` (so undo records typing); motion = char-offset moves with helper `fn line_bounds(rope: &Rope, off: usize) -> (usize, usize)`; cursor is `Document.cursor: usize` (add field; `Selection` struct arrives Task 5 — cursor alone for now) and every move clamps to `0..=rope.len_chars()` and to the line's extent for Up/Down (remember desired column? keep it simple: recompute line, clamp column — note `// ponytail:` comment for simple-column-up behavior).
- [ ] **Step 5:** Add app-level test: `app.handle_command(InsertChar('x'))` ×3 at offset 2 inserts, then `Undo` reverts. `cargo test`; commit.

### Task 5: Selection + Action-mode entry

**Files:**
- Modify: `src/document.rs` (`cursor: usize` → add `pub selections: Vec<Selection>`), `src/keymap.rs`, `src/app.rs`, `src/render.rs`; test inline.

**Interfaces:**
- Produces: `document::Selection { anchor: usize, head: usize }` (head == cursor always; helpers `Selection::range(&self) -> (usize, usize)` normalized, `bool is_empty()`); `App.select_active: bool` state — when true, motions extend; new `Command`s: `BeginSelectChar` (Space in Action), `SelectLine` (`x`), `ExpandLine` (`X`), and `Select { Move, Extend, Line }` variants for motions (`X` semantics: grow selection to whole next line); `App::selection() -> Option<(usize, usize)>`; Esc keymap rule: Edit → Action with selection cleared; Action → cancel selection staying in Action, second Esc → Edit (spec's Prompt mode arrives Task 8; this two-step is its precursor).
- Action keymap now also binds: `Shift+arrows` (works in Edit mode too) → `Move(motion, Extend)`; `Space`, `x`, `X`, `/`, `y`, `c`, `d`, `p`, `P`, `w`, `b`, `f`, `F`, `u`, `U`, `:` → bind what Task 4's enum can express; ops the enum lacks yet bind to their *upcoming* commands — to keep this task compilable, add the Command variants but `handle_command` returns `Nop`-equivalent for ones owned by Tasks 6–7 (comment each with owning task).
- Render: selection painted as reversed background on `selection.range()` intersected with the visible slice; cursor shape: `SetCursorStyle::SteadyBar` Edit / `SteadyBlock` Action (via `frame.set_cursor_style` when cursor is drawn).

- [ ] **Step 1:** Failing tests: Shift+Right in Edit extends `selections[0]` (anchor stays); Space in Action sets `select_active`; Esc in Action with active selection clears selection but mode stays Action; Esc again → Edit; `clamp`/`range` normalization (head < anchor).
- [ ] **Step 2:** Fail → **Step 3:** Implement (document holds `cursor` + at most one `Selection` inside the Vec; keep `cursor` as the single source of truth head).
- [ ] **Step 4:** Failing render test: selection over "el" in "hello" renders those 2 cells reversed at the right columns in a TestBackend buffer. Implement in `render.rs`. **Step 5:** `cargo test`; commit.

### Task 6: Action-mode motions + textobjects + char jump

**Files:** `src/keymap.rs`, `src/app.rs`, `src/document.rs` (motion helpers); test inline.

**Interfaces:**
- Produces: `Motion::WordForward WordBackward` (word = maximal run of `char::is_alphanumeric() || c == '_'`, skip run then land on start of next run — std-only); `Command::JumpToChar { backward: bool }` (`f`/`F`: enter a one-key capture state `App.pending_jump: Option<Command>`; next printable char = the target char on current line right/left of cursor; no match → no move); `Command::SelectObject(ObjectKind)` for `Alt+-` then `"` `'` `(` `[` `{` — implement as two-step prefix: `lookup` sees `Alt+-` → sets `app.pending_prefix = true` (testable pure fn `lookup_with_prefix(mode, pending, key)`); textobject algorithm (line-scan, Phase-0 heuristic): search outward from cursor on the current line for nearest pair char surrounding cursor; quotes = nearest pair of that char on the line (pairing: scan left for a quote, match next same quote right; if none no-op); brackets = depth-aware scan for `(`/`)`, `[`/`]`, `{`/`}`; selection = **inside** of the pair.
- Bindings land in Action mode only.

- [ ] **Step 1:** Failing tests: on `"let x = foo(bar, baz)"` cursor at `x`: `w` lands at start of `=`, `b` back to `x`; `f` + `)` lands on the `)`; `Alt+- (` with cursor inside `bar` selects `bar` (range in doc); unmatched quote char → selection unchanged.
- [ ] **Step 2:** Fail → **Step 3:** Implement (word/jump/object helpers as `document.rs` fns: `word_next(rope, off) -> usize` etc.). **Step 4:** `cargo test`; commit.

### Task 7: Selection ops — yank/paste/delete/change

**Files:** `src/app.rs`, `src/keymap.rs` (+ clipboard `App.clipboard: String`); test inline.

**Interfaces:**
- Produces: `Command::Yank PasteAfter PasteBefore Delete Change`; behavior (all act on `selection.range()`, then clear selection, cursor = end of result): `Yank` = clipboard := slice; `Delete` = `edit(range.0, "", range.1-range.0)`; `Yank`+`Delete` on a selection also copies (i.e. `d` copies in this editor — one fewer key); `PasteAfter` = insert `" " + clipboard` when clipboard lacks trailing structure? **No** — plain insert at `range.1` (or cursor+1 when no selection); `PasteBefore` = insert at `range.0` (cursor when no selection); `Change` = Delete then `mode = Edit`; undoable as single `Change`s (paste of N chars = one `edit` call each).

- [ ] **Step 1:** Failing tests: yank→delete→paste sequence on known text ends at exact final string (e.g. yank "bar" in "foo(bar)" select `bar`, `p` → "foo(barbar)"); `c` on selection enters Edit mode and text deleted; empty clipboard paste = no-op; all operations single-undoable (`undo` restores original line in one step — one `Change` per op).
- [ ] **Step 2:** Fail → **Step 3:** Implement. **Step 4:** `cargo test`; commit.

### Task 8: Prompt mini-modal + find

**Files:** `src/prompt.rs`, `src/app.rs`, `src/keymap.rs`, `src/render.rs`, `src/document.rs`; test inline.

**Interfaces:**
- Produces: `prompt::PromptKind { Open, SaveAs, Find, ConfirmQuit, ConfirmReload }`; `prompt::Prompt { kind: PromptKind, line: String, history: Vec<String> }` with `fn input(&mut self, key: KeyEvent) -> PromptResult`, `enum PromptResult { Keep, Commit(String), Cancel, ConfirmChoice(Choice) }` (Ctrl-Q/Ctrl-C prompts cycle choice save/discard/cancel — Enter = current choice); Prompt captures its own printable keys; Esc → `Cancel`, Enter → `Commit(line)`; Up/Down history.
- App: `App.prompt: Option<Prompt>` — while set, `lookup` runs the **edit-mode** table with Ctrl-keys only + `Command::PromptSubmit PromptCancel PromptBackspace PromptHistoryUp PromptHistoryDown` routing into the prompt; status bar row shows `prompt.line` when active (reuse status row — no extra frame layer in Phase 0).
- Find: `Document.search: Option<String>` + `Document.search_matches: Vec<usize>` (recomputed on term change, literal `str::find` loop over a line-joined String of the doc — `// ponytail:` full-doc String rebuild per search; revisit if 100k-line docs feel slow); `Document::search_next(&mut self, dir: Forward|Backward) -> bool` sets selection to the next match; Ctrl-F and `/` open Find prompt (prefilled from active selection when present); `n`/`N` cycle; live highlight: while Find prompt open, matched substrings in view render underlined.

- [ ] **Step 1:** Failing tests: prompt input round-trip (chars, Backspace, history); App-level: Ctrl-F, type "ell", Enter on doc "hello ell" → selection covers first "ell"; `n` advances to second; `N` returns; selection-prefill: select "ell" then `/` opens prompt with line "ell"; Esc cancels without moving cursor.
- [ ] **Step 2:** Fail → **Step 3:** Implement. **Step 4:** `cargo test`; commit.

### Task 9: Buffers, open/save-as, quit with dirty confirm

**Files:** `src/app.rs`, `src/keymap.rs`, `src/document.rs` (add `Document::save_as(&mut self, path: &Path)`); test inline.

**Interfaces:**
- Produces: Ctrl-P → Open prompt → `e <path>` opens buffer at end, activates; `:` command prompt reuses Find prompt UI with `Command::ColonCommand(String)` split on first space (`w [path]` = save/save-as, `q` = close with confirm, `wq`, `e path` = open); Ctrl-W close: empty-unmodified unamed buffer → quit if last doc else remove doc and activate neighbor; dirty → `ConfirmQuit` prompt with choices **save / discard / cancel**; Ctrl-Q quits immediately only if no dirty doc, else confirm first (cancel aborts quit entirely); tab-bar in status: `name[+]` for dirty, active doc bracketed.
- `App::close_active(&mut self, discard: bool)`, `App::quit_requested(&mut self) -> Option<Prompt>` (finds first dirty).

- [ ] **Step 1:** Failing tests: open 2 paths via `App::new(vec![a,b])`-style ctor change → `docs.len()==2`, tab bar text contains both names; close dirty via discard → doc gone, file on disk unchanged; cancel keeps doc + dirty; `:w newpath` writes and sets `path` + clears dirty.
- [ ] **Step 2:** Fail → **Step 3:** Implement. **Step 4:** `cargo test`; commit.

### Task 10: File watching + reload flow

**Files:** `src/watch.rs`, `src/app.rs`; test inline (watch fns pure; fs test on temp files).

**Interfaces:**
- Produces: `watch::changed_paths(docs: &[Document], now_cache: &mut HashMap<PathBuf, SystemTime>) -> Vec<PathBuf>` (poll every tick if >1s since last poll; main loop calls it); `App::handle_external_change(&mut self, doc_idx: usize)` — clean buffer → reload from disk keeping `path`, **keeping `history`**, resetting selection into rope bounds; dirty → `ConfirmReload` prompt (keep mine = rebaseline mtime, reload = load new contents into a **new rope but keep the History stack**, cancel = leave dirty and re-arm). Undo after reload restores pre-external edit (spec requirement; test it).
- Review Focus 3 pinned here.

- [ ] **Step 1:** Failing tests: mtime bump on temp file detected once (cache updates); clean auto-reload shows new text; dirty confirm path: choice reload → doc rope = new contents, then `undo()` restores the **pre-save local** edit; cancel → rope untouched.
- [ ] **Step 2:** Fail → **Step 3:** Implement; wire into tick loop in `main.rs`. **Step 4:** `cargo test`; commit.

### Task 11: Suspend, panic hook, resize safety

**Files:** `src/main.rs`, `src/watch.rs` or new `src/terminal.rs` (tiny helper module — fold into `main.rs` if <40 lines); manual check step.

**Interfaces:**
- Produces: `Command::Suspend` handler: `ratatui::restore()` (disable raw + leave alt screen) → `libc::kill(libc::getpid(), libc::SIGTSTP)` → on resume: `ratatui::init()`, force redraw, force mtime re-check (external edits during suspend go through Task 10 flow); panic hook installed in `main` **before** `ratatui::init`: default hook first prints, wrapper calls `terminal::restore()`; Resize event handling: recompute areas + clamp scroll and cursor (clamp fn from render reused) — assert no panic at 1×1.
- Review Focus 5 lands here.

- [ ] **Step 1:** Failing test: a `resize(app, 1, 1)` fn (extract layout-recompute from draw into `render::apply_resize(app, size)`) clamps cursor into rope and scroll in-bounds — no panic at 1 col. **Step 2:** Fail → **Step 3:** Implement resize + suspend + hook.
- [ ] **Step 4:** **Manual verification (Review Focus 5):** add `if env var PLATYPUS_PANIC == "1" { panic!("injected") }` right after `ratatui::init()` in main (keep it, harmless dev switch — document in README step of Task 12); run `PLATYPUS_PANIC=1 cargo run`; verify the panic message appears and the shell prompt returns with raw mode **off** (typing echoes normally, no control-char garbage). Record the check in the commit message.
- [ ] **Step 5:** `cargo test`; commit.

### Task 12: Flow test, perf smoke, README + punch-list

**Files:** `tests/flow.rs`, `README.md`

- [ ] **Step 1:** Write `tests/flow.rs`: build `App` on a temp file, feed the event **decode layer** directly (`lookup` + `handle_command` sequences — crossterm can't inject stdin; state-level flow test stands in for the spec's event-injection test, note the deviation in the test header comment): type "hello world", Esc, select word via `w`+Space logic — concretely: `Select` + motions to select "world", `Yank`, `Change` → Edit, type "!", Esc, `w w` past, `PasteAfter` — assert saved temp file bytes match the expected exact string including line ending.
- [ ] **Step 2:** Run `cargo test` — passes or reveals a real bug (fix it, that's the point).
- [ ] **Step 3:** Perf smoke (manual): `seq 1 100000 | sed 's/^/line /' > /tmp/big.txt` (or `yes | head -100000 | nl`), `cargo run --release -- /tmp/big.txt` → open + arrow-hold scrolling feels instant. Record result in README "acceptance" note.
- [ ] **Step 4:** README.md: build/run, the three keymap tables verbatim from spec, `PLATYPUS_PANIC=1` dev switch, and create `PUNCHLIST.md` (empty, header only) — the week-one keymap-irritation log from the spec's acceptance protocol.
- [ ] **Step 5:** `cargo test` all green; `cargo build --release`; final commit.

---

## Self-review notes (author, inline)

- Spec coverage: modes/keymap (T3–T9), multi-buffer (T9), undo incl. reload survival (T2, T10), suspend (T11), watch (T10), UTF-8/line-endings/save-failure (T1), render clamp (T3, T11), cursor shape/mode indicator (T3, T5), find (T8), tests+acceptance (T12). Deviation from spec: integration test is state-level not event-injection (crossterm limitation) — noted in T12.
- Names/signatures consistent: `Document::edit` everywhere post-T2; `Selection.range()` used by T5/7/8; `PromptResult` shared by T8/9/10.
- Proportion: ~12 tasks, snippets are signatures + assertions, no full bodies.
