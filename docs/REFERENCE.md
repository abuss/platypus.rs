# platypus — User Reference

The complete reference for **platypus** (the platypus TUI editor): key bindings,
commands, and every configuration option. This file is the canonical user
documentation; it is written against the code (`src/keymap.rs`, `src/app.rs`,
`src/config.rs`, `src/theme.rs`) — if the README and this file disagree, this
file wins.

Table of contents: [Starting platypus](#starting-platypus) ·
[Modes](#modes) · [Keys](#keys) · [Commands](#commands) ·
[Remapping keys](#remapping-keys-keys) · [Configuration](#configuration) ·
[Themes](#themes) · [Feature notes](#feature-notes)

---

## Starting platypus

```sh
platypus [files...]          # open files (nonexistent paths open empty buffers)
platypus <dir>               # open and browse a directory (tree sidebar at that root)
platypus                     # no args: recent-files picker if history exists, else empty buffer
```

- **Bracketed paste** inserts text verbatim (newlines/tabs intact) as one undo step.
- Closing a dirty buffer (`:q`, tab `×`) names the target and prompts: save / discard / cancel.
- Quitting (`Ctrl-Q`) names the dirty-buffer count and prompts: SAVE ALL / DISCARD ALL / CANCEL.
  SAVE ALL aborts on the first save failure and leaves the buffers intact.
- External changes to open files are detected (mtime poll) and name the file, prompting:
  KEEP MINE / RELOAD / CANCEL.

### Environment variables

| Var | Effect |
|---|---|
| `PLATYPUS_CONFIG=/path/config.toml` | Config file location override. If set and the file is missing, platypus exits 1 with an error — never silently defaults. |
| `XDG_CONFIG_HOME` | Config dir base: `$XDG_CONFIG_HOME/platypus/config.toml` (default `~/.config/platypus/config.toml`). Theme files live in `themes/` next to it. |
| `XDG_DATA_HOME` | Recent-files store: `$XDG_DATA_HOME/platypus/recent.json` (default `~/.local/share/...`). |
| `COLORTERM=truecolor` | Read: 24-bit hex theme colors are used when present. |
| `PLATYPUS_PANIC=1` | Dev switch: panic right after terminal init (verifies terminal restore). |
| `TERM` / kitty protocol | See [kitty-protocol notes](#kitty-protocol-vs-legacy-terminals). |

---

## Modes

- **Edit** (default): every printable key inserts text. The caret always
  types — mode can never trap your keystrokes.
- **Action**: navigation and editing verbs. `Esc` from Edit enters it;
  `Esc` returns to Edit (with a selection active, the first `Esc` only
  clears the selection). The echo/status line names the next `Esc` action,
  such as enter/leave a mode, clear a selection, cancel a prompt, or close a
  popup. The status bar shows `EDIT` / `ACTION`.
- **Prompts**, **the sidebar**, **popups**, and **the terminal pane** each
  own the keyboard while visible; global Ctrl chords stay global
  (save/quit/undo/etc.) in every one of them.

---

## Keys

### Global Ctrl chords (all modes, including sidebar/prompts/terminal pane)

| Key | Action |
|---|---|
| `Ctrl-S` | save |
| `Ctrl-N` | new buffer (open-or-create; prompts for a name on save) |
| `Ctrl-Q` | quit (dirty count; SAVE ALL / DISCARD ALL / CANCEL) |
| `Ctrl-Z` / `Ctrl-Y` | undo / redo |
| `Ctrl-C` / `Ctrl-X` / `Ctrl-V` | copy / cut / paste (CUA; `Ctrl-C` is deliberately **not** quit) |
| `Ctrl-W` / `Ctrl-Shift-W` | word forward / word back (`Ctrl-Shift-W` needs a kitty-protocol terminal) |
| `Ctrl-F` / `Ctrl-Shift-F` | find prompt / global workspace search (`Ctrl-Shift-F` needs kitty; legacy sends plain `Ctrl-F`) |
| `Ctrl-P` | fuzzy file picker (whole-tree lookup) |
| `Ctrl-B` | tree sidebar (toggle; browse lazily) |
| `Ctrl-T` | command palette |
| `Ctrl-O` | suspend platypus to the shell (`fg` to return) |
| `Ctrl-G` then `d` / `o` / `g` | goto definition / jump back / open the lazygit overlay (two-step, works from any mode) |
| `Ctrl-Space` (or `Ctrl-@`) | LSP completion menu |
| `Ctrl-]` | LSP goto definition (kitty spelling; legacy terminals: `Ctrl-5` — both map from byte `0x1d`) |
| `Ctrl-\` | toggle embedded terminal pane |
| `Ctrl-<` / `Ctrl->` | buffer start / buffer end (kitty-protocol terminals; some terminals report the `Ctrl-4`/`Ctrl-6` spellings for the same chords) |
| `Ctrl-.` | LSP code actions (kitty-protocol terminals only; on legacy terminals the byte means buffer-end — use `:codeaction` or the palette) |
| `Ctrl-A` / `Ctrl-E` | line start / line end (**Edit mode** only, like readline) |

### Alt chords

| Key | Action |
|---|---|
| `Alt-H` / `Alt-L` | previous / next buffer (wraps; also with sidebar open) |
| `Alt-W` / `Alt-V` | split: focus the other pane / flip side-by-side ↔ stacked |
| `Alt-F` | global workspace search (`rg`) |
| `Alt-←` / `Alt-→` | shrink / grow sidebar (10–50 cols) — ignored when closed |
| `Alt-↑` / `Alt-↓` | grow / shrink terminal pane (when open) |
| `Alt-Enter` | **sidebar**: make the selected dir the new tree root |
| `Alt--` then a char | **action mode**: select inside an object (see [text objects](#two-step-verbs)) |

> `Alt-[` / `Alt-]` are deliberately never bindable: terminals send those as
> `ESC[` / `ESC]`, the CSI/OSC sequence prefixes — the keys never arrive.

### Edit mode

| Key | Action |
|---|---|
| any printable | insert (a typed char replaces an active selection) |
| `Enter` / `Tab` / `Shift-Tab` / `Backspace` / `Delete` | newline / indent or completion / outdent / backspace / delete |
| `←↑↓→` | move; hold `Shift` to extend the selection |
| `Home` / `End` | line start / end (`Shift` extends) |
| `PageUp` / `PageDown` | page (Shift extends) |
| `Esc` | enter Action mode |

Auto-close: typing `(` / `[` / `{` auto-inserts the closing bracket and
parks the caret inside; typing the closing bracket skips over an adjacent
auto-inserted one. Auto-indent: `Enter` after `{` or `[` indents the new
line and closes the block. ⚠️ Auto-close operates unconditionally; a future
enhancement (issue) could check tree-sitter scope to avoid pairs inside
strings/comments.

### Action mode

| Key | Action |
|---|---|
| `←↑↓→` / `Home` `End` / `PageUp` `PageDown` | move (`Shift` = extend selection) |
| `w` / `b` | word forward / back |
| `Space` | start char-wise selection |
| `x` / `X` | select line / expand selection by one line |
| `y` / `p` / `P` / `d` / `c` | yank / paste after / paste before / delete selection / change (delete + enter Edit) |
| `u` / `U` | undo / redo |
| `/` | find prompt · `n` / `N` next / previous match |
| `%` | jump to matching bracket (`()[]{}` pairs; pairs within viewport highlight) |
| `v` | split: open/close a second pane (side-by-side or stacked) |
| `?` | show context-sensitive keybindings for the current mode/context |
| `g` then `d` / `o` / `g` | goto definition / jump back / open the lazygit overlay |
| `f` / `F` then a char | jump to char right / left |
| `m` / `'` then a char | set a named mark at the cursor / jump to it (mark jumps return via `g o`) |
| `Alt--` then a char | select inside object: `(` `)` `[` `]` `{` `}` or any repeated delimiter (`"` `'` etc.) — the innermost pair around the caret, on the current line |
| `[` / `]` | previous / next LSP diagnostic |
| `:` | colon-command prompt |
| `Esc` | back to Edit mode |

`h/j/k/l` are intentionally **not** bound — arrows are the motion keys.

Split views need two buffers: `v` opens a second pane showing a *different*
buffer, `Alt-V` flips it side-by-side ↔ stacked, `Alt-W` swaps keyboard focus,
`v` again closes it. Drag the `│`/`─` divider to resize; a click or wheel
inside the other pane focuses it, and clicking a buffer's tab focuses the pane
showing it. The panes never show the same buffer twice — `Alt-H` / `Alt-L`
cycle only the focused pane and skip the other pane's buffer, and closing a
pane's buffer refills it or collapses the split.

### Two-step verbs

`f`/`F` (jump char), `g` (goto: `d` def, `o` back, `g` lazygit), `Alt--`
(object), `m` (set mark), `'` (jump mark) wait for one more key; while waiting, the echo line lists the valid
second keys; any other key quietly cancels. `Ctrl-G`
from any mode is the same goto prefix.

### While the sidebar is open (tree / picker / search)

| Key | Action |
|---|---|
| `↑` `↓` `PageUp` `PageDown` `Home` `End` | move the row cursor |
| any printable char | live filter (subsequence scoring) |
| `Backspace` | edit filter |
| `Enter` | open the selected file (and close); on a dir, toggle it; on the `..` row, re-root one level up |
| `Tab` | toggle the selected dir |
| `→` / `←` | expand / collapse-or-parent |
| `Alt-Enter` | re-root the tree at the selected dir (also moves the editor's cwd) |
| `Ctrl-R` | rescan the tree (tree keeps expansions + cursor) |
| `Esc` | first press clears the filter, second closes the sidebar |

Global Ctrl chords still work with the sidebar up: `Ctrl-B`/`Ctrl-P` switch
modes, `Ctrl-S` `Ctrl-N` `Ctrl-Z` `Ctrl-Y` `Ctrl-W` `Ctrl-Q` `Ctrl-T`
`Ctrl-O` `Ctrl-F`(`Ctrl-Shift-F`) as usual. Clicking the editor closes the
sidebar; the wheel scrolls the row cursor; drag the border to resize.

Re-opening the tree restores your last expansions and cursor (same root);
`:cd`/re-root starts a fresh tree. The tree filter matches only **loaded**
rows (open lists the root level; expanding lists that level) — whole-tree
lookup is the picker (`Ctrl-P`).

### Prompts (find/replace, save-as, `:` commands, confirms)

| Key | Action |
|---|---|
| printable / `Backspace` | edit |
| `Enter` | submit (or step) |
| `Esc` | cancel |
| `↑` / `↓` | search/command history |
| `Tab` | find prompt: switch pattern/replacement; confirm prompts: cycle save/discard/cancel |
| `Ctrl-G` / `Ctrl-C` / `Ctrl-Q` | cancel (never quit mid-prompt) |

Find is a **regex** with live underline preview; a broken pattern keeps the
last good matches and shows the error. With a replacement set, platypus walks
matches one at a time and names pattern → replacement, the match position,
and progress in the echo line: `y` replace+next · `n` skip · `a` replace all
(press twice: first shows the remaining-match count, second applies; any
other key disarms) · `e` replace one and stop. Completion points at the configured
undo key. `$1` / `${name}` expand capture groups; `$$` is a literal `$`.

### Popup menus

- **Command palette** (`Ctrl-T`): type to filter (subsequence), `↑`/`↓` or
  `Tab`/`BackTab` select, `Enter` run, `Esc` close. Hints reflect your `[keys]` remaps.
- **Completion** (`Ctrl-Space`): `Tab` down / `BackTab` up / `↑↓` /
  `Enter` accept / `Esc` close. The list is filtered client-side against
  the word before the caret; typing while open re-requests fresh items.
  Accepting a snippet expansion selects its first placeholder; `Tab` /
  `Shift-Tab` then walk the tab stops (placeholder repeats mirror what
  you type), `Esc` or `Tab` past the last stop ends it (`#77`).
- **Code actions** (`Ctrl-.` / `:codeaction` / palette): same keyboard as
  completion.
- In Edit mode, Shift-Tab removes one configured indent level from the current
  line or selected lines in one undo batch; a leading tab removes one tab.
- Recent-files and goto pickers reuse the palette widget (type to filter,
  Enter opens).

### Terminal pane (`Ctrl-\`)

All keys route to the shell except: `Ctrl-\` toggle, `Ctrl-Q` quit,
`Ctrl-O` suspend, `Alt-↑/↓` resize, `PageUp`/`PageDown` scroll the
2000-row scrollback. `:term` also toggles. The shell keeps its cwd,
history and scrollback across hiding.

### Lazygit overlay (`Ctrl-G g`)

While the overlay is visible it owns the **entire keyboard** — Esc,
PgUp/PgDn, `Alt-*`, `Ctrl-C` all go to lazygit. Only exceptions:
`Ctrl-\` **hides** it (lazygit keeps running; `Ctrl-G g` brings it back —
`Ctrl-\` never *opens* the overlay), `Ctrl-Q` quit, `Ctrl-O` suspend.
Quitting lazygit (`q`) **auto-closes the overlay**. Full behavior in the
feature notes ("Lazygit overlay").

### kitty-protocol vs legacy terminals

Shift-modified Ctrl chords (`Ctrl-Shift-W`, `Ctrl-Shift-F`) and `Ctrl-.`
(code actions) need a kitty-protocol terminal (kitty, foot, WezTerm,
Ghostty). Legacy terminals send the same byte as the unshifted chord, so
buffer-end there is `Ctrl-.`, and the byte for `Ctrl-,` is byte-identical
to `Ctrl-\` (0x1c) — on legacy terminals it is the terminal-pane toggle,
never buffer navigation. `Ctrl-]` arrives as `Ctrl-5` on legacy terminals.
`key_debug = true` echoes readable chords (e.g. `Ctrl-6 (legacy Ctrl-. /
Ctrl-^ byte)`) in the status bar to triage what your terminal actually
sends.

The first time platypus sees each legacy spelling in a session, it also shows
a one-line status note explaining what the byte triggers and the fallback
for the shadowed action:

| You pressed | Legacy byte arrives as | platypus runs | Fallback for what you meant |
|---|---|---|---|
| `Ctrl-.` (code actions) | `Ctrl-6` (0x1e) | buffer end | `:codeaction` or the command palette (kitty-protocol terminals only) |
| `Ctrl-\` (terminal toggle) | `Ctrl-4` (0x1c) | terminal pane toggle | — already works; note that `Ctrl-,` (buffer start) is unreachable via chord here, use `gg`/`Home` |
| `Ctrl-,` (buffer start) | `Ctrl-4` (0x1c) | terminal pane toggle | same as above |
| `Ctrl-]` (go to definition) | `Ctrl-5` (0x1d) | go to definition | — already works |

---

## Commands

### Colon commands (type `:` — echo line at the bottom)

| Command | Action |
|---|---|
| `:q` | close active buffer (prompts if dirty) |
| `:w` | save |
| `:wq` | save and close |
| `:w <path>` | save as (also `save_as` palette / prompt) |
| `:e <path>` | open a file by name (nonexistent paths open empty buffers) |
| `:cd` | print the current directory |
| `:cd <dir>` | change platypus's cwd **and re-root the tree sidebar** there (`~` expands; LSP servers keep their old root until files reload) |
| `:term` | toggle the embedded terminal pane |
| `:git` | open the lazygit overlay (needs `lazygit` on PATH) |
| `:preview` | markdown preview (built-in) |
| `:format` | format the buffer via `[formatting]` or the LSP server |
| `:codeaction` | LSP code-action picker for the selection/caret |
| `:diagnostics` | list LSP diagnostics for the current buffer |
| `:recent` | recent-files picker |
| `:help` | context-sensitive keybindings for the current mode/context |

An unknown command prints `unknown command: <x>` in the echo line.

### Command palette (`Ctrl-T`) — every command, name and default key

| Name | Description | Default key |
|---|---|---|
| `save` | save current buffer | `C-s` |
| `save_as` | save with a new file name | — |
| `new_buffer` | add a new empty buffer | `C-n` |
| `close_buffer` | close active buffer | — |
| `next_buffer` | switch to next buffer | `A-l` |
| `prev_buffer` | switch to previous buffer | `A-h` |
| `undo` | undo last edit | `C-z` |
| `redo` | redo last undone edit | `C-y` |
| `find` | search (regex, live preview) | `C-f` |
| `open_file` | fuzzy file picker | `C-p` |
| `file_tree` | browse project files | `C-b` |
| `global_search` | search project (rg) | `A-f` |
| `markdown_preview` | preview markdown | — |
| `match_bracket` | jump to the matching bracket | `%` |
| `split_toggle` | split the view / close the split | `v` |
| `split_focus` | focus the other split pane | `A-w` |
| `split_rotate` | flip split direction (side-by-side / stacked) | `A-v` |
| `split_close` | close the split | — |
| `help` | show context-sensitive keybindings | `?` |
| `format_document` | format buffer via configured formatter or language server | — |
| `recent_files` | open a recently opened file | — |
| `check_for_updates` | check GitHub for a newer platypus release | — |
| `update_platypus` | download, verify (sha256) and install the latest release | — |
| `code_action` | apply a code action from the language server | `C-.` |
| `diagnostics` | list LSP diagnostics for the current buffer | — |
| `toggle_terminal` | show/hide terminal pane | `C-\` |
| `lazygit` | open lazygit git UI overlay | `C-g g` |
| `goto_definition` | jump to definition (LSP) | `C-]` |
| `jump_back` | jump back in nav stack | — |
| `next_diagnostic` | next LSP diagnostic | `]` (action mode) |
| `prev_diagnostic` | previous LSP diagnostic | `[` (action mode) |
| `refresh_syntax` | reparse tree-sitter for the current buffer | — |
| `restart_lsp` | restart the LSP server for the current file's language | — |
| `lsp_status` | show LSP server state + install hints per language | — |
| `yank` | copy selection (or line) | `C-c` |
| `paste` | paste at cursor | `C-v` |
| `command_mode` | colon commands (`:q` `:w` `:wq`) | `:` |
| `quit` | exit (prompts to save if dirty) | `C-q` |

`refresh_syntax` fixes stale highlighting after bulk edits; `restart_lsp`
is the fix when LSP looks wedged or after a `:cd`; `lsp_status` toasts one
line per language of open buffers — running, installed, disabled, or missing
with the install command for built-in defaults.

---

## Remapping keys (`[keys]`)

```toml
[keys]
"C-Space" = "select_line"   # overlay a binding
"C-x"     = "none"          # unbind (Nop — no fallthrough)
"x"       = "none"          # unbind an action-mode verb
```

- **Spec format:** `[C-][A-][S-]<key>` — `<key>` is a single character or a
  named token: `Space Enter Tab Esc Backspace Delete Up Down Left Right Home
  End PageUp PageDown` (case-insensitive token).
- For `[S-]`, platypus canonicalizes to the physical unshifted base key: `S-9`,
  `S-(`, and terminal reports of `9+SHIFT` or `(+SHIFT` match the same binding.
  Terminals that report the base glyph still insert/type the US-QWERTY shifted
  glyph (`Shift+9` inserts `(`, `Shift+a` inserts `A`).
- Bindings apply over the built-in tables (including global Ctrl chords);
  palette hints follow your remaps.
- **Bindable names** (string → command, exactly as the palette names them
  plus these extras): `select_line expand_line begin_select_char jump_char
  jump_char_back object_prefix set_mark jump_mark split_toggle split_focus
  split_rotate split_close yank paste_after paste_before paste
  delete_selection change help find find_next find_prev save undo redo
  refresh_syntax restart_lsp lsp_status quit suspend command_palette save_as
  new_buffer close_buffer next_buffer prev_buffer open_sidebar_tree
  open_sidebar_picker global_search markdown_preview format_document
  recent_files code_action diagnostics resize_sidebar.grow resize_sidebar.shrink
  check_for_updates update_platypus
  toggle_terminal lazygit resize_terminal.grow resize_terminal.shrink indent
  insert_newline backspace delete enter_action_mode enter_edit_mode
  prev_diagnostic next_diagnostic completion goto_def jump_back`
  plus every motion as `move.<name>` and selection-extending as
  `move.<name>.extend`, where `<name>` is one of:
  `left right up down pageup pagedown word_next word_prev line_start
  line_end buffer_start buffer_end`.
  Example: `"C-Home" = "move.buffer_start"`.
- Runtime-internal actions (jump targets, object chars, sidebar row moves,
  prompt keys, `insert_char`, `nop`) are not bindable by design.
- Never bind `Alt-[` / `Alt-]` (arrive as escape-sequence prefixes, not keys).

---

## Configuration

File: `$XDG_CONFIG_HOME/platypus/config.toml` (default
`~/.config/platypus/config.toml`; `PLATYPUS_CONFIG` overrides, and a missing
override file is an error). All sections and keys are optional — anything
absent keeps its default. A typo'd key is reported by name with a suggestion
and line number at startup; cosmetic numbers are clamped silently; a broken
theme never crashes the editor.

### `[editor]`

| Key | Type / default | Meaning |
|---|---|---|
| `line_numbers` | bool / `true` | gutter with line numbers (gutter width auto-scales with line count) |
| `indent_width` | int / `2` | Tab width (chars); clamped to ≤ 8 |
| `syntax` | bool / `true` | tree-sitter syntax highlighting |
| `theme` | string / `"dark"` | palette name: `"dark"`, `"light"`, or a `themes/<name>.toml` file |
| `key_debug` | bool / `false` | echo each key as a readable chord in the status bar (binding triage) |
| `git_gutter` | bool / `true` | diff-marker column left of the gutter (see git notes) |
| `terminal_height` | int / `10` | terminal pane height in rows (clamped 3 … (rows−2)/2) |
| `format_on_save` | bool / `false` | run the formatter after every save (`:w`, `Ctrl-S`) |
| `completion_trigger` | `off` / `dot` / `typing`, default `off` | auto-open the completion menu while typing: `dot` after `.` and member words, `typing` on any word char (`#103`) |

### `[sidebar]`

| Key | Type / default | Meaning |
|---|---|---|
| `width` | int / `32` | initial sidebar width in columns (clamped 10–50) |
| `ignore` | list of gitignore-style patterns / `[]` | extra paths to skip during scans (matched root-relative; e.g. `"dist"`, `"*.min.js"`) |
| `icons` | bool / `true` | Nerd Font file-type icons per sidebar row (set `false` on terminals without a Nerd Font) |

Scans also honor the root's `.gitignore` and always skip the defaults:
`.git`, `node_modules`, `target`, `__pycache__`, `.egg-info`.

### `[ui]`

| Key | Type / default | Meaning |
|---|---|---|
| `mouse` | bool / `true` | capture clicks/wheel/drags. `false` leaves the mouse to the terminal (native drag-select still works) |

### `[update]`

| Key | Type / default | Meaning |
|---|---|---|
| `check` | bool / `false` | opt-in phone-home: once per session at startup, query GitHub releases and toast when a newer `platypus` exists. Never contacts the network unless this is on; `:check_for_updates` and `:update_platypus` work regardless (`#107`) |

### `[lsp]` — language servers

```toml
[lsp]
rust = "rust-analyzer"            # string → whitespace-split argv
python = ["ruff", "server"]       # array → exact argv (args may contain spaces)
toml = false                      # disable this language's server entirely
```

`false`, `""`, and `[]` all mean disabled. A missing key attempts the
built-in default; a missing binary prints one note per session — for built-in
defaults it names the install command (`no clangd for c — install: sudo apt
install clangd`), custom commands get `no server for <lang>`. Use `lsp_status`
to see per-language server state. `window/showMessage` text from servers surfaces as `lsp: …`.

Built-in defaults: rust `rust-analyzer` · c `clangd` · toml `taplo lsp stdio`
· markdown `marksman` · bash `bash-language-server start` · json
`vscode-json-language-server --stdio` · python `pylsp` · go `gopls` · lua
`lua-language-server`.

### `[formatting]` — external formatters

Same value semantics as `[lsp]`; **no built-in defaults** — a key's presence
overrides the LSP `textDocument/formatting` path: the whole buffer is piped
to the command's stdin and stdout replaces it as one undo step (UI never
blocks; a non-zero exit leaves the buffer untouched and reports stderr).

```toml
[lsp]        python = "pylsp"          # intelligence
[formatting] python = "ruff format -"  # formatting
             rust = false              # no formatting for rust at all
```

### `[theme.ui]` / `[theme.syntax]`

Live theme overrides (highest precedence, see [Themes](#themes)):

```toml
[theme.ui]
status_bar = { fg = "white", bg = "#1e1e2e" }
selection  = { bg = "dark-gray" }

[theme.syntax]
keyword = { fg = "#89b4fa", bold = true }
comment = "dark-gray"
```

---

## Themes

Two built-in palettes, `dark` (default) and `light`, plus per-user theme
files in the **`themes/`** directory next to the config
(`~/.config/platypus/themes/<name>.toml`), selected with
`[editor] theme = "<name>"`.

Precedence (later layers win): built-in dark base → theme file →
`[theme.ui]`/`[theme.syntax]` config overrides.

### Theme file format

```toml
[ui]
default         = { fg = "white", bg = "black" }  # base editor text fg/bg
line_no         = "#45475a"
current_line_no = { bold = true, underline = true }
status_mode     = { fg = "black", bg = "white" }  # the EDIT/ACTION word
status_bar      = { fg = "white", bg = "blue" }
tab_active      = { bold = true }
tab_inactive    = "dark-gray"
selection       = { bg = "#005f87" }
completion_sel  = { bg = "blue" }                 # menu highlight
menu_bg         = { bg = "dark-gray" }            # dropdown rectangle
sidebar_sel     = { bg = "blue" }
sidebar_dir     = { bold = true }                 # dir names + folder icons
find_match      = { underline = true }
diag_error      = "red"
diag_warn       = "yellow"
diag_info       = "dark-gray"
diag_hint       = "dark-gray"
palette_sel     = { bg = "blue" }
breadcrumbs     = "dark-gray"                     # center status segment

[syntax]
# scope names match tree-sitter node types; longest prefix wins
keyword  = "#ff0000"
function = { fg = "cyan", bold = true }
comment  = { fg = "dark-gray", italic = true }
```

Unknown keys are reported (`unknown theme ui key: …`), bad color values are
noted, a broken theme file falls back to the dark base — never a crash.

### Color grammar

| Form | Example | Meaning |
|---|---|---|
| Named | `"red"` | black white red green yellow blue magenta cyan |
| Bright | `"bright-red"` | bright variants; `light-*` is an alias for `bright-*` |
| Dark alias | `"dark-cyan"` / `"dark-yellow"` | xterm Cyan / Yellow (not bright) |
| Gray | `"gray"` / `"grey"` / `"dark-gray"` | gray tones |
| Reset | `"reset"` | terminal default |
| Hex | `"#005f87"` | 24-bit RGB (needs `COLORTERM=truecolor` for true emission) |
| Index | `240` | xterm 256-color index (integer form) |

A bare string/integer sets the foreground; use a table
`{ fg, bg, bold, italic, underline }` and omit what you don't want to
override — each key merges onto the base palette.

### Syntax scope names (built-in base)

`keyword` `function` `function.method` `method` `conditional` `repeat`
`type` `type.builtin` `string` `char` `number` `constant`
`boolean` `comment` `property` `field` `variable` `operator` `parameter`
`error` — plus any tree-sitter scope, addressable by longest-prefix match
(e.g. `function.method.call`).

File-type sidebar icon colors (the kind accents on tree rows) are built in,
not theme roles.

---

## Feature notes

### Buffers, tabs, status line

- Tab row appears only with **2+ buffers**: `[name+] ×` marks the active
  buffer (`+` = dirty, `×` click to close). `Alt-h`/`Alt-l` cycle with wrap.
- Status bar (second-to-last row), three segments:
  **left** = mode word + sidebar tag; **center** = breadcrumb — last two path
  segments + enclosing symbol from tree-sitter, `src ▸ app.rs ▸ fn
  handle_command` (max 3 innermost; path-only without a tree, hidden for
  scratch; narrow terminals clip from the head so the deepest symbol survives);
  **right** = buffers (single-buffer sessions), `git(main)`, language, file
  format, then pinned at the far right: `line:col` (or `N selected`), doc
  position `42%`/`Top`/`Bot`, diagnostic counts `2E 1W`.
- Echo line (last row): prompts, transient messages, the diagnostic message
  under the cursor.
- Toasts: transient one-line overlays right-aligned one row above the status
  bar (e.g. `saved`, `reloaded file.rs`), lasting ~2s and stacking up to 3 —
  feedback that the recomputed status line can't overwrite.

### Search & replace

`/` find prompt (regex, live underlines), `n`/`N` cycle. To replace: type
the pattern, `Tab` **before** Enter to switch to the replacement field, type
the replacement, then Enter → match-by-match walk (`y`/`n`/`a`/`e` above)
with pattern → replacement and progress in the echo line, plus the
configured undo key on completion. Enter with the replacement field still
empty is just a plain find — no replace options appear.
`$1` / `${name}` capture-group expansion in the replacement,
`$$` literal `$`.

### Bracket pairs

`%` (action mode) jumps to the matching bracket in `()[]{}` pairs; both
the bracket under the cursor and its match highlight with an underline
(reuses the find-match style). Matching works across lines and windows;
no match returns no-op. Applies to the entire buffer, not just the viewport.

### Global search (`Alt-F`)

Runs `rg` (must be on PATH) in the sidebar root, streams hits live; type to
narrow (re-runs), Enter/click jumps to `file:line:col`. Smart-case, respects
gitignore semantics via rg itself.

### File sidebar

- **Tree (`Ctrl-B`)**: lazy per-directory scan — open lists the root level,
  first expand lists that level (cached; `Ctrl-R` rescans keeping
  expansions + cursor); re-rooting via `..` row (Enter / Alt+Enter on
  parents) or `Alt+Enter` on any dir (also moves cwd, like `:cd`).
  Connectors `├─ └─ │`, dirs end `/`, and every row carries a Nerd Font
  kind icon + per-kind color (`[sidebar] icons = false` to disable).
- **Picker (`Ctrl-P`)**: full-tree fuzzy scan (ranks every path), remembers
  its filter text across close/reopen.
- **Search (`Alt-F`)**: see global search.
- Filter: subsequence match, hit bytes underlined; tree filter matches
  loaded rows plus their ancestors.

### Git gutter (`[editor] git_gutter`)

Marker column left of the line-number gutter against `HEAD`: `+` added,
`~` changed, `-` deleted (badge column), with counts reflected in
diagnostics-free status. Branch name in the status bar (resolved per path,
cached; detached HEAD shows the short SHA).

### LSP

Diagnostics (gutter badges + counts + message under cursor, `[`/`]`
navigate), completion (`Ctrl-Space`, client-side filtering, live re-request
while typing; see `[editor] completion_trigger` to auto-open it while
typing), goto definition (`Ctrl-]`, `g d` / `Ctrl-G d`; jump back
`g o`; when a result has several locations, a picker lists them as
`file:line` — `Tab`/`↑↓` select, `Enter` jumps, `Esc` closes), code actions
(`Ctrl-.` kitty / `:codeaction` / palette; applies
`textDocument/codeAction` edits incl. multi-doc `documentChanges`), hover
and rename are on the roadmap. One server per (language, root), lazily
spawned, full-text sync.

### Markdown preview (`:preview`)

Renders the active `.md` buffer with platypus's built-in markdown renderer
(pulldown-cmark, no external binary) into a preview buffer; headings,
emphasis, lists, code, quotes, tables — styled with buffer spans.
Re-previewing the same file replaces its preview instead of stacking.

### Recently opened files

Every opened path is recorded (canonical, newest-first, cap 25) in
`$XDG_DATA_HOME/platypus/recent.json`; `:recent` / palette opens the picker;
launching platypus with no arguments opens it when history exists.

### Mouse

Click places the caret; drag selects; Shift+click extends; Shift+drag does
the terminal's native selection. Tab click switches, `×` closes; sidebar row
click = Enter; border drag resizes the sidebar; wheel scrolls editor /
sidebar / palette. `[ui] mouse = false` hands the mouse back to the terminal.
With a split open (`v`), press-drag the `│`/`─` divider to resize the panes,
and a click or wheel inside the other pane focuses it.

### Split views (`v` · palette `split_toggle`)

`v` splits the editor area into two panes showing **different** buffers
(requires two open buffers; with one the echo line says
`split needs 2 buffers`). The second pane opens side-by-side; `Alt-V`
flips it to stacked, `Alt-W` swaps keyboard focus, and `v` again — or
palette `split_close` — closes the split. Drag the `│`/`─` divider to
resize panes; a click or wheel over the **unfocused** pane focuses it
before acting, and clicking a buffer's tab focuses the pane showing it.

The panes never show the same buffer twice: `Alt-H` / `Alt-L` cycle only
the focused pane's buffer and skip the other pane's, and closing a pane's
buffer refills that pane from the buffers not on display — collapsing the
split once fewer than two distinct buffers remain.

Current limits: at most two panes; editing, the hardware cursor,
find/bracket-match highlights, and the completion/hover/rename popups all
apply to the **focused** pane only (the other pane renders read-only with a
dimmed caret); split direction and pane widths are not persisted across
sessions.

### Lazygit overlay (`Ctrl-G g` · `:git` · palette `lazygit`)

A full-screen overlay running **lazygit** (needs it on PATH) over the
whole editor area — tab row and status bar stay (`lazygit: <dir>`). It
runs at the tree root; files lazygit touched hit the external-change
detection (reload / keep mine / cancel). Quitting lazygit closes the
overlay by itself; `Ctrl-\` hides a live overlay (`Ctrl-G g` re-reveals —
one process, re-running the command never respawns). Missing `lazygit` →
status error, no pane. Remappable/unbindable via `[keys]` name `lazygit`.

### Suspend

`Ctrl-O` (or legacy action-mode `!`) stops platypus, hands the real terminal to
your shell; `fg` resumes (re-enters alt-screen, repaints, re-announces the
kitty keyboard flags).

### Syntax highlighting

tree-sitter grammars out of the box: **Rust** `.rs` · **TOML** `.toml` ·
**Markdown** `.md` · **JSON** `.json` · **C** `.c` `.h` · **Bash** `.sh`
`.bash` · **Python** `.py` `.pyi` · **Go** `.go` · **Lua** `.lua`.
Unmapped scopes render default fg and are themeable by name.
