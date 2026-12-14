# Tab Behavior Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [x]`) syntax for tracking.

**Goal:** Make Tab consistent and discoverable across editor, prompts, menus, sidebar, and terminal contexts.

**Architecture:** Keep routing owner-based. Add one private identifier-end helper for Smart Tab, keep PromptCycle limited to fields that visibly change, add forward/backward palette cycling, and add one document-batch outdent command for BackTab.

**Tech Stack:** Rust, crossterm, ropey, ratatui.

**Spec:** GitHub issue #93 and the Tab behavior review findings from this session.

## Global Constraints

- Preserve existing Tab behavior unless explicitly changed: find/confirm prompts cycle visibly, completion/code-action menus cycle, sidebar toggles, and terminal/lazygit receive Tab.
- Smart Tab completion remains LSP-gated and triggers only at the end of an identifier word.
- Outdent is one undo batch for the affected buffer, preserving existing per-buffer undo behavior.
- No global cross-buffer undo or extra confirmation modal.

## Review Focus

- Caret in the middle of `alpha` must indent, while the caret at the end must request completion; pin this in Task 1.
- Tab in Save As, Rename, and command prompts must not mutate hidden confirm choice state; pin this in Task 2.
- Palette Tab/BackTab must wrap and keep the selected row visible; pin this in Task 2.
- Outdent must remove only the leading indentation and undo all selected-line changes in one step; pin this in Task 3.
- Sidebar, terminal, lazygit, and existing completion behavior must remain unchanged; pin regression coverage in Tasks 2-3.

---

### Task 1: Smart Tab identifier boundary

**Files:**
- Modify: `src/app.rs` (`Indent` branch and a private `caret_is_at_identifier_word_end` helper)
- Test: `src/app.rs` unit tests near indent/config tests
- Test: `tests/lsp_flow.rs` `test_smart_tab_on_identifier_triggers_completion`

**Interfaces:**
- Consumes: `Document::cursor`, `Rope::char`, `Rope::len_chars`
- Produces: private `App::caret_is_at_identifier_word_end(&self) -> bool`

- [x] **Step 1: Write the failing unit test.** Add `tab_completion_requires_identifier_word_end` next to indent tests:

```rust
let mut app = App::new(vec![]);
app.doc_mut().rope = ropey::Rope::from_str("alpX");
app.doc_mut().cursor = 3;
assert!(!app.caret_is_at_identifier_word_end());
app.doc_mut().cursor = 4;
assert!(app.caret_is_at_identifier_word_end());
```

- [x] **Step 2: Run the failing test.**

Run: `cargo test tab_completion_requires_identifier_word_end -- --nocapture`
Expected: compile failure or assertion failure because `caret_is_at_identifier_word_end` is missing.

- [x] **Step 3: Implement the helper and use it in `Indent`.**

Add private `fn caret_is_at_identifier_word_end(&self) -> bool` in `impl App`.
It is true only when `doc.cursor > 0`, the previous character is alphanumeric or `_`, and the next character (if present) is not alphanumeric or `_`.
In `Indent`, replace the previous-char-only check with this helper.

- [x] **Step 4: Update the LSP flow test.** In `tests/lsp_flow.rs`, keep `test_smart_tab_on_identifier_triggers_completion` for end-of-word and add `test_tab_middle_of_identifier_indents`:

```rust
// With mock-config LSP and file "alpX"
app.docs[0].cursor = 3; // after alp, before X
let before_gen = app.docs[0].edit_gen;
app.handle_command(Command::Indent);
assert!(app.completion.is_none());
assert_ne!(app.docs[0].edit_gen, before_gen);
assert_eq!(app.docs[0].rope.to_string(), "alp  X");
```

- [x] **Step 5: Run targeted tests.**

Run: `cargo test tab_completion_requires_identifier_word_end`
Expected: PASS.

Run: `cargo test test_smart_tab_on_identifier_triggers_completion`
Expected: PASS.

Run: `cargo test test_tab_middle_of_identifier_indents`
Expected: PASS.

- [x] **Step 6: Commit.**

```bash
git add src/app.rs tests/lsp_flow.rs
git commit -m "fix: smart Tab only completes at identifier ends (#93)"
```

### Task 2: Prompt and palette Tab routing

**Files:**
- Modify: `src/app.rs` (`PromptCycle` and `handle_palette_key`)
- Test: `src/app.rs` prompt/palette unit tests
- Test: `src/keymap.rs` if BackTab/Pallette key routing is needed
- Modify: `README.md`, `docs/REFERENCE.md`

**Interfaces:**
- `PromptCycle` consumes `PromptKind::{Find, ConfirmQuit, ConfirmReload}` only
- `handle_palette_key` handles `KeyCode::Tab` and `KeyCode::BackTab` with wrapping

- [x] **Step 1: Write failing prompt test.** Add `tab_does_not_change_choice_for_text_prompts`:

```rust
for kind in [PromptKind::SaveAs, PromptKind::Rename, PromptKind::Command] {
    let mut app = App::new(vec![]);
    app.prompt = Some(Prompt::new(kind, String::new()));
    app.handle_command(Command::PromptCycle);
    assert_eq!(app.prompt.as_ref().unwrap().choice, Choice::Cancel);
}
```

- [x] **Step 2: Run and confirm RED.**

Run: `cargo test tab_does_not_change_choice_for_text_prompts -- --nocapture`
Expected: FAIL because text prompts currently cycle `choice`.

- [x] **Step 3: Add palette Tab tests.** Add to existing palette/completion test module:

```rust
fn palette_tab_cycles_forward_wrapping() {
    let mut app = App::new(vec![]);
    app.palette_menu = Some(PaletteMenu {
        filter: String::new(), sel: 0, top: 0,
        kind: PaletteKind::Commands,
        rows: vec![
            PaletteRow { name: "a".into(), desc: String::new(), cmd: None, path: None, default_hint: None },
            PaletteRow { name: "b".into(), desc: String::new(), cmd: None, path: None, default_hint: None },
            PaletteRow { name: "c".into(), desc: String::new(), cmd: None, path: None, default_hint: None },
        ],
    });
    app.handle_palette_key(&key(KeyCode::Tab, KeyModifiers::NONE));
    assert_eq!(app.palette_menu.as_ref().unwrap().sel, 1);
    app.handle_palette_key(&key(KeyCode::Tab, KeyModifiers::NONE));
    app.handle_palette_key(&key(KeyCode::Tab, KeyModifiers::NONE));
    assert_eq!(app.palette_menu.as_ref().unwrap().sel, 0);
}

fn palette_backtab_cycles_backward_wrapping() {
    let mut app = App::new(vec![]);
    app.palette_menu = Some(PaletteMenu {
        filter: String::new(), sel: 0, top: 0,
        kind: PaletteKind::Commands,
        rows: vec![
            PaletteRow { name: "a".into(), desc: String::new(), cmd: None, path: None, default_hint: None },
            PaletteRow { name: "b".into(), desc: String::new(), cmd: None, path: None, default_hint: None },
            PaletteRow { name: "c".into(), desc: String::new(), cmd: None, path: None, default_hint: None },
        ],
    });
    app.handle_palette_key(&key(KeyCode::BackTab, KeyModifiers::SHIFT));
    assert_eq!(app.palette_menu.as_ref().unwrap().sel, 2);
}
```

Use existing palette test utilities; do not add mock-only production helpers.

- [x] **Step 4: Run palette tests and confirm RED.**

Run: `cargo test palette_tab_cycles_forward_wrapping -- --nocapture`
Expected: FAIL because Tab is swallowed.

Run: `cargo test palette_backtab_cycles_backward_wrapping -- --nocapture`
Expected: FAIL because BackTab is swallowed.

- [x] **Step 5: Implement prompt routing.** In `PromptCycle`, change the non-`Find` branch to cycle only `ConfirmQuit` and `ConfirmReload`; Save As, Rename, and Command leave `choice` unchanged.

- [x] **Step 6: Implement palette routing.** In `handle_palette_key`, handle `KeyCode::Tab` with `(sel + 1) % n` and `KeyCode::BackTab` with `(sel + n - 1) % n`, where `n = m.rows.len()` and no movement occurs for `n == 0`. Preserve existing scroll-window clamping after selection changes.

- [x] **Step 7: Update docs.** README/reference: Tab moves palette rows forward, BackTab backward, Tab cycles confirm choices and find fields, and Tab in Save As/Rename/command prompts inserts no choice change.

- [x] **Step 8: Run targeted tests.**

Run: `cargo test tab_does_not_change_choice_for_text_prompts`
Expected: PASS.

Run: `cargo test palette_`
Expected: PASS.

Run: `cargo test prompt_and_sidebar_ignore_the_overlay`
Expected: PASS.

- [x] **Step 9: Commit.**

```bash
git add src/app.rs src/keymap.rs README.md docs/REFERENCE.md
git commit -m "fix: make Tab consistent in prompts and palettes (#93)"
```

### Task 3: Shift-Tab outdent

**Files:**
- Modify: `src/keymap.rs` (`Outdent` enum value and Edit-mode BackTab mapping)
- Modify: `src/app.rs` (`Outdent` command handler)
- Test: `src/app.rs` unit tests near indent and selection tests
- Test: `src/keymap.rs` key routing tests
- Modify: `README.md`, `docs/REFERENCE.md`

**Interfaces:**
- Produces: `Command::Outdent`
- Produces: private `App::outdent(&mut self)`
- Consumes: `Document::selection() -> Option<(usize, usize)>`, `Document::apply_text_edits(Vec<(usize, usize, String)>) -> usize`

- [x] **Step 1: Write failing keymap test.** Add `backtab_maps_to_outdent_in_edit_mode`:

```rust
assert_eq!(
    lookup(Mode::Edit, None, &key(KeyCode::BackTab, KeyModifiers::SHIFT)),
    Some(Command::Outdent)
);
```

- [x] **Step 2: Run and confirm RED.**

Run: `cargo test backtab_maps_to_outdent_in_edit_mode -- --nocapture`
Expected: FAIL because `Command::Outdent` is missing.

- [x] **Step 3: Add failing outdent tests.** Add to `src/app.rs` tests:

```rust
fn shift_tab_outdents_current_line() {
    let mut app = App::new(vec![]);
    app.doc_mut().rope = Rope::from_str("    alpha\n");
    app.doc_mut().cursor = 7;
    app.handle_command(Command::Outdent);
    assert_eq!(app.doc().rope.to_string(), "alpha\n");
}

fn shift_tab_outdents_selection_as_one_undo_batch() {
    let mut app = App::new(vec![]);
    app.doc_mut().rope = Rope::from_str("  a\n  b\n");
    app.doc_mut().selections = vec![Selection { anchor: 0, head: 7 }];
    app.doc_mut().cursor = 7;
    app.handle_command(Command::Outdent);
    assert_eq!(app.doc().rope.to_string(), "a\nb\n");
    app.doc_mut().undo();
    assert_eq!(app.doc().rope.to_string(), "  a\n  b\n");
}

fn shift_tab_removes_one_tab() {
    let mut app = App::new(vec![]);
    app.doc_mut().rope = Rope::from_str("\talpha\n");
    app.doc_mut().cursor = 1;
    app.handle_command(Command::Outdent);
    assert_eq!(app.doc().rope.to_string(), "alpha\n");
}
```

- [x] **Step 4: Run tests and confirm RED.**

Run: `cargo test shift_tab_outdents -- --nocapture`
Expected: compile failure or no behavior because `Outdent` is missing.

- [x] **Step 5: Implement keymap mapping.** Add `Outdent` to `Command`, map `KeyCode::BackTab` to `Outdent` in Edit mode, add `command_by_name("outdent") -> Some(Command::Outdent)`, and add a keymap test asserting the name resolves.

- [x] **Step 6: Implement `App::outdent`.** Determine line range:

- With an active selection, use the first and last selected line, inclusive.
- Without a selection, use the line containing the cursor.
- For each line, if it starts with `\t`, remove one character; otherwise remove up to `indent_width` leading space characters.
- Build `(start, end, String::new())` edits and call `Document::apply_text_edits` once.
- No-op if no line has removable indentation.

- [x] **Step 7: Add palette/help documentation.** README/reference: Tab indents or triggers completion; Shift-Tab outdents the current line or selection as one undo batch; Tab/BackTab cycle completion, code-action, and palette rows where applicable.

- [x] **Step 8: Run targeted tests.**

Run: `cargo test backtab_maps_to_outdent_in_edit_mode`
Expected: PASS.

Run: `cargo test shift_tab_outdents`
Expected: PASS.

Run: `cargo test tab_cycles_sel_forward_wrapping`
Expected: PASS.

Run: `cargo test backtab_cycles_sel_backward_wrapping`
Expected: PASS.

- [x] **Step 9: Commit.**

```bash
git add src/keymap.rs src/app.rs README.md docs/REFERENCE.md
git commit -m "feat: add Shift-Tab outdent behavior (#93)"
```

### Task 4: Full verification and PR

**Files:**
- Modify only files changed by Tasks 1-3

- [x] **Step 1: Run the full suite.**

Run: `cargo test`
Expected: all unit and integration suites pass, with 22 or fewer ignored tests.

- [x] **Step 2: Run formatting/lint where available.**

Run: `cargo fmt --check`
Expected: no formatting drift introduced beyond existing baseline.

Run: `cargo clippy --all-targets -- -D warnings`
Expected: report existing repo-wide lint debt without feature-related warnings if any.

- [x] **Step 3: Commit documentation or formatting changes.**

Only commit feature files; do not reformat unrelated files.

- [x] **Step 4: Branch/test/PR workflow.**

Push `feat/tab-behavior`, open a PR titled `Make Tab behavior contextually consistent (#93)`, and stop for merge approval.
