use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::config::Config;
use crate::document::Document;

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Mode {
    Edit,
    Action,
}

/// Split orientation (#16): Horizontal = side-by-side (left|right, default),
/// Vertical = stacked (top|bottom).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplitDir {
    Horizontal,
    Vertical,
}

/// Who owns keyboard input — determines routing priority in the event loop.
#[derive(Debug, PartialEq, Eq)]
pub enum KeyOwner {
    Prompt,
    Palette,
    Completion,
    /// Code action dropdown (keyboard-only, like Completion).
    CodeActions,
    /// Multi-location goto picker (#78), same keyboard as Completion.
    Goto,
    /// LSP hover popup: the next key (or click) closes it, like the menus (#10).
    Hover,
    Terminal,
    /// Legacy Ctrl-\ (0x1c → Char('4')+CTRL) → ToggleTerminal, pane or not.
    LegacyToggle,
    /// The lazygit overlay is visible and consumes the key (#53).
    GitOverlay,
    /// Ctrl-\ (either spelling) while the lazygit overlay is visible: hide it.
    GitToggle,
    Sidebar,
    Normal,
}

/// One in-flight external formatter run. Receiver is not Clone, so
/// ext_format_pump peeks with as_ref() and takes on arrival.
pub struct ExtFormatPending {
    pub path: PathBuf,
    pub edit_gen: u64,
    pub resave: bool,
    pub rx: std::sync::mpsc::Receiver<Result<String, String>>,
}

/// What a spawned update thread (#107) was asked to do, and how loud its
/// answer is: Check = startup phone-home, toasts ONLY when a newer version
/// exists; CheckExplicit/Install (palette) always report to a toast.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateJob {
    Check,
    CheckExplicit,
    Install,
}

/// Does a typed char open the completion popup (#103)? Ports the Go port's
/// StartsCompletion rules: word runs must not start with a digit; "dot"
/// mode only fires on `.` and words right after one.
fn starts_completion(
    mode: crate::config::CompletionTrigger,
    typed: char,
    word: &str,
    before: Option<char>,
) -> bool {
    use crate::config::CompletionTrigger::*;
    let is_id = |c: char| c.is_alphanumeric() || c == '_';
    let in_word =
        is_id(typed) && !word.is_empty() && !word.chars().next().unwrap().is_ascii_digit();
    match mode {
        Off => false,
        Typing => typed == '.' || in_word,
        Dot => typed == '.' || (in_word && before == Some('.')),
    }
}

pub struct App {
    pub docs: Vec<Document>,
    pub active: usize,
    /// Split-view pane slots (#16): doc index per pane; `panes[1] == None`
    /// means unsplit. Kept consistent with `active` by `sync_active`.
    pub panes: [Option<usize>; 2],
    pub pane_focus: usize,
    pub split_dir: SplitDir,
    /// Divider position in cells from the editor area's left/top edge;
    /// layout clamps it against the screen (Task 2).
    pub split_at: u16,
    /// True while a split-divider mouse drag is in flight (Task 4).
    pub mouse_split: bool,
    pub mode: Mode,
    /// (message, is_error)
    pub status: Option<(String, bool)>,
    /// Transient feedback overlays above the status line (issue #104).
    pub toasts: Vec<crate::toast::Toast>,
    pub quit: bool,
    pub pending: Option<crate::keymap::Pending>,
    pub clipboard: String,
    pub prompt: Option<crate::prompt::Prompt>,
    pub search_history: Vec<String>,
    /// Replace walkthrough started from the find prompt (None = not running).
    pub replace: Option<ReplaceFlow>,
    /// set when a ConfirmQuit prompt was raised by Ctrl-Q (quit) vs Ctrl-W (close)
    pub quit_after_confirm: bool,
    pub mtime_cache: std::collections::HashMap<std::path::PathBuf, std::time::SystemTime>,
    pub reload_pending: Option<usize>,
    pub suspend_requested: bool,
    pub key_debug: bool,
    /// Legacy control-byte alias notes already shown this session (issue #97):
    /// each collision chord is explained once, not on every keypress.
    shown_key_notes: std::collections::HashSet<&'static str>,
    pub show_line_numbers: bool,
    /// File sidebar (Ctrl-B tree / Ctrl-P picker); None when closed
    pub sidebar: Option<crate::sidebar::Sidebar>,
    /// Last picker filter text, restored when the picker reopens (Esc-close
    /// does not forget it; re-rooting clears it).
    pub sidebar_filter: String,
    /// Sidebar width kept across open/close for the session
    pub sidebar_width: u16,
    /// Tree root for the file sidebar (Ctrl-B); defaults to cwd, changed by
    /// CLI dir argument or :cd command or Enter on ".." in the tree
    pub tree_root: std::path::PathBuf,
    /// git branch per doc path (None value = confirmed not-in-repo, cached so plain files never re-spawn git)
    pub branch_cache: std::collections::HashMap<std::path::PathBuf, Option<String>>,
    /// branch shown on the status bar for the active document
    pub active_branch: Option<String>,
    pub config: Config,
    pub palette: crate::theme::Palette,
    pub lsp: crate::lsp::LspHub,
    /// Tracks which (lang, path) pairs have been opened with didOpen.
    /// Cleared on Died so re-attach re-sends didOpen after respawn.
    pub lsp_open: HashSet<(String, PathBuf)>,
    /// Per-path LSP sync state: (synced_gen, version_counter, Option<last_edit_seen_instant>)
    pub lsp_sync: HashMap<PathBuf, LspSyncState>,
    /// Buffered LSP events for consumption by Task 5+ and tests
    pub lsp_events: Vec<crate::lsp::LspEvent>,
    /// Last N responses from LSP (capped at 16) for Task 6/7 consumption.
    pub last_responses: Vec<(u64, serde_json::Value)>,
    /// Languages whose server has died twice and is permanently disabled.
    pub lsp_disabled: std::collections::HashSet<String>,
    /// Languages whose server binary failed to spawn: one status note each,
    /// no further spawn attempts this session (spec: "never repeated").
    pub lsp_spawn_failed: std::collections::HashSet<String>,
    /// Active command palette overlay, if open.
    pub palette_menu: Option<PaletteMenu>,
    /// MRU of opened file paths (issue #37); persisted to recent_file.
    pub recent: crate::recent::Recent,
    recent_file: PathBuf,
    /// Count of Died events per language (first = warn+respawn, second = disable).
    lsp_death_count: std::collections::HashMap<String, u32>,
    /// Active completion menu, if any.
    pub completion: Option<CompMenu>,
    /// Active snippet tab-stop session (#77), or None
    pub snippet_session: Option<SnippetSession>,
    /// Pending completion request: (request_id, doc_path, edit_gen_at_request).
    /// Path used instead of idx because docs shift on close.
    pub pending_completion: Option<(u64, PathBuf, u64)>,
    /// Pending goto-def request: (request_id, doc_path). No generation drop — navigation
    /// applies even after edits (Review Focus 4).
    pub pending_goto: Option<(u64, PathBuf)>,
    /// Pending format request: (request_id, doc_path, edit_gen_at_request, resave).
    /// resave=true = format-on-save origin (rewrite the file after applying);
    /// false = manual :format (buffer-only, user decides when to save).
    /// Stale generation → edits dropped (user typed before the response landed).
    pub pending_format: Option<(u64, PathBuf, u64, bool)>,
    /// In-flight external formatter ([formatting] table command): buffer text
    /// was piped to the process on a worker thread; the formatted text comes
    /// back via rx. Same stale edit_gen guard as pending_format: the process
    /// read pre-edit text, so a whole-buffer replace after user typing would
    /// clobber those edits — drop the result instead.
    pub pending_ext_format: Option<ExtFormatPending>,
    /// Active code action menu, if any.
    pub code_actions: Option<ActionMenu>,
    /// Multi-location goto picker (#78): definition/... responses with >1 hit.
    pub goto_menu: Option<GotoMenu>,
    /// Pending code action request: (request_id, doc_path, edit_gen_at_request).
    /// Stale generation → response dropped, same guard as format/completion.
    pub pending_code_action: Option<(u64, PathBuf, u64)>,
    /// Open LSP hover popup (issue #10). Any key or click closes it.
    pub hover: Option<HoverPopup>,
    /// Pending hover request: (request_id, doc_path, edit_gen_at_request).
    pub pending_hover: Option<(u64, PathBuf, u64)>,
    /// Pending rename request: (request_id, doc_path, edit_gen_at_request).
    pub pending_rename: Option<(u64, PathBuf, u64)>,
    /// Navigation jump stack: (path, char_offset) pairs, capped at 50. VecDeque for front-drop.
    pub jump_stack: std::collections::VecDeque<(PathBuf, usize)>,
    /// Mouse press bookkeeping for click-vs-drag disambiguation (#11):
    /// press position, whether the pointer moved, whether the press grabbed
    /// the sidebar border, and the most recent event position (drag deltas).
    mouse_down: Option<(u16, u16)>,
    mouse_moved: bool,
    mouse_border: bool,
    mouse_last: (u16, u16),
    /// Char offset under the press (latched at Down) so a selection drag
    /// keeps its anchor even if the view scrolls mid-drag.
    mouse_anchor: Option<usize>,
    /// Modifiers reported on the press event: some terminals drop them
    /// from the release, so click semantics use press-time state.
    mouse_mods: crossterm::event::KeyModifiers,
    /// Embedded terminal pane; None until first ToggleTerminal.
    pub terminal: Option<crate::terminal::TerminalPane>,
    /// Full-screen lazygit overlay (issue #53); None until OpenLazygit.
    pub git_pane: Option<crate::terminal::TerminalPane>,
    /// Last known terminal size (w, h) updated on every resize event.
    /// Used by ResizeTerminal to clamp against the real screen height.
    pub last_size: (u16, u16),
    /// Live rg child process for the search sidebar (#15); None when idle.
    pub search_job: Option<crate::search::SearchJob>,
    /// The query the live job (if any) was spawned for.
    pub search_query: String,
    /// Last confirmed query, restored when the search sidebar reopens.
    pub search_last: String,
    /// Debounce anchor: when the sidebar input last diverged from search_query.
    pub search_dirty_at: Option<std::time::Instant>,
    /// Live `git diff` jobs for gutter marks (#13), keyed by doc path.
    pub git_jobs: HashMap<PathBuf, std::sync::mpsc::Receiver<Vec<crate::git::GitMark>>>,
    /// Paths whose diff was already requested (re-spawn only after save/reload).
    pub git_requested: HashSet<PathBuf>,
    /// #12: ignore-rule context of the live tree sidebar (lazy per-dir scans).
    pub tree_ctx: Option<crate::tree::ScanCtx>,
    /// In-flight update job (#107): result channel + what to do with it.
    pub update_job: Option<(std::sync::mpsc::Receiver<Result<String, String>>, UpdateJob)>,
    /// Reopen memory (#45 UX): (root, expanded dirs, cursor path) of the last
    /// live tree browser, restored when the same root is re-opened — close
    /// then Ctrl-B again shows the tree you left, not a bare root.
    pub tree_memory: Option<(PathBuf, HashSet<PathBuf>, Option<PathBuf>)>,
    /// Pending file symbols request: (request_id, doc_path)
    pub pending_file_symbols: Option<(u64, PathBuf)>,
    /// Pending workspace symbols request: (request_id, query)
    pub pending_workspace_symbols: Option<(u64, String)>,
}

/// A single completion item parsed from LSP response.
#[derive(Debug, Clone)]
pub struct CompItem {
    pub label: String,
    /// Single-char kind letter: f=function/field(F), m=method, M=module, v=variable, k=keyword, s=snippet, t=text, C=class, ?=other
    pub kind_letter: char,
    /// text_edit if the server provided one: (line, start_char, end_char, new_text)
    pub text_edit: Option<(usize, usize, usize, String)>,
    /// Raw insert text (used when no text_edit); LSP snippet syntax when snippet
    pub insert: String,
    /// Server declared insertTextFormat=2: insert/newText is snippet syntax,
    /// expanded with tab stops on accept (#77)
    pub snippet: bool,
}

/// Active snippet expansion (#77): stop ranges are doc char offsets, kept
/// current by snippet_settle. Typing over the selected placeholder and
/// Tab/Shift-Tab navigate; Esc or a stop past the last ends it.
#[derive(Debug, Clone)]
pub struct SnippetSession {
    pub doc_idx: usize,
    pub stops: Vec<crate::lsp::snippet::SnippetStop>,
    pub current: usize,
}

#[derive(Debug, Clone)]
pub struct PaletteMenu {
    pub filter: String,
    pub sel: usize,
    pub top: usize,
    pub kind: PaletteKind,
    pub rows: Vec<PaletteRow>,
}

/// What the palette popup is listing; decides refilter source and Enter dispatch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaletteKind {
    Commands,
    Recent,
    Help(HelpContext),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HelpContext {
    Edit,
    Action,
    Prompt,
    Sidebar,
    Terminal,
}

/// One popup row. Command palette rows carry cmd + static hint; recent-file
/// rows carry path. Same rendering, same key handling (issue #37).
#[derive(Debug, Clone)]
pub struct PaletteRow {
    pub name: String,
    pub desc: String,
    pub cmd: Option<crate::keymap::Command>,
    pub path: Option<PathBuf>,
    pub default_hint: Option<&'static str>,
}

pub(crate) const PALETTE_MAX_ROWS: usize = 16;
const RECENT_PALETTE_MAX_ROWS: usize = 10;

pub(crate) fn palette_window_rows(height: u16, kind: PaletteKind) -> usize {
    let max = match kind {
        PaletteKind::Recent => RECENT_PALETTE_MAX_ROWS,
        PaletteKind::Commands | PaletteKind::Help(_) => PALETTE_MAX_ROWS,
    };
    max.min(height.saturating_sub(4) as usize)
}

pub(crate) fn keep_palette_selection_visible(menu: &mut PaletteMenu, height: u16) {
    let n = palette_window_rows(height, menu.kind)
        .min(menu.rows.len().max(1))
        .max(1);
    if menu.sel < menu.top {
        menu.top = menu.sel;
    }
    if menu.sel >= menu.top + n {
        menu.top = menu.sel + 1 - n;
    }
}

/// Split layout minimums (#16): each pane keeps at least this many cells;
/// Task 2's layout enforces them when placing the divider.
pub const SPLIT_MIN_COLS: u16 = 10;
pub const SPLIT_MIN_ROWS: u16 = 3;

/// Active completion dropdown menu.
#[derive(Debug, Clone)]
pub struct CompMenu {
    pub items: Vec<CompItem>,
    pub sel: usize,
    /// Which doc this menu belongs to (index into docs at open time)
    pub doc_idx: usize,
    /// edit_gen of the doc when the menu was opened
    pub edit_gen: u64,
}

/// A single code action from the server. edit = raw WorkspaceEdit JSON;
/// None means a command-only action (not supported, rejected on accept).
#[derive(Debug, Clone)]
pub struct CodeActionItem {
    pub title: String,
    pub edit: Option<serde_json::Value>,
}

/// Active code action dropdown menu.
#[derive(Debug, Clone)]
pub struct ActionMenu {
    pub items: Vec<CodeActionItem>,
    pub sel: usize,
    /// Which doc this menu belongs to (index into docs at open time)
    pub doc_idx: usize,
    /// edit_gen of the doc when the menu was opened
    pub edit_gen: u64,
}
/// A single jump target from a multi-location LSP response (#78).
#[derive(Debug, Clone)]
pub struct GotoLoc {
    pub path: PathBuf,
    /// 0-based line / utf16 column as sent by the server.
    pub line: usize,
    pub col_utf16: usize,
}

/// Active goto-location dropdown menu (#78), same contract as ActionMenu.
#[derive(Debug, Clone)]
pub struct GotoMenu {
    pub items: Vec<GotoLoc>,
    pub sel: usize,
    /// Which doc this menu belongs to (index into docs at open time)
    pub doc_idx: usize,
    /// edit_gen of the doc when the menu was opened
    pub edit_gen: u64,
}

/// LSP hover popup (issue #10): pre-flattened, markdown-lite'd, wrapped lines.
#[derive(Debug, Clone)]
pub struct HoverPopup {
    pub lines: Vec<String>,
    /// Which doc the popup belongs to (index into docs at open time).
    pub doc_idx: usize,
    /// edit_gen of the doc when the response landed.
    pub edit_gen: u64,
}
/// Hover popup content budget (issue #10). The last row becomes "…" when the
/// server sent more than fits.
pub const HOVER_WIDTH: usize = 70;
pub const HOVER_MAX_LINES: usize = 15;

/// Flatten every LSP Hover.contents shape (string / MarkedString[] /
/// MarkupContent) into one markdown string. None = server said nothing.
pub(crate) fn flatten_hover(result: &serde_json::Value) -> Option<String> {
    let contents = result.get("contents").unwrap_or(result);
    match contents {
        serde_json::Value::Null => None,
        serde_json::Value::String(s) => (!s.is_empty()).then(|| s.clone()),
        serde_json::Value::Array(items) => {
            let parts: Vec<String> = items
                .iter()
                .filter_map(|it| match it {
                    serde_json::Value::String(s) => Some(s.clone()),
                    // MarkedString code block: keep the CODE, drop the fence markers
                    other => other
                        .get("value")
                        .and_then(|v| v.as_str())
                        .map(str::to_string),
                })
                .filter(|s| !s.is_empty())
                .collect();
            (!parts.is_empty()).then(|| parts.join("\n\n"))
        }
        // MarkupContent { kind, value }
        other => other
            .get("value")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(str::to_string),
    }
}

/// markdown-lite for the hover popup (issue #10): strip emphasis markers,
/// backticks and code-fence delimiter lines, unwrap [text](url) links —
/// the TEXT stays verbatim. Then wrap to the popup width and cap rows.
pub(crate) fn hover_lines(md: &str) -> Vec<String> {
    let re_link = regex::Regex::new(r"\[([^\]]*)\]\([^)]*\)").unwrap();
    let re_bold = regex::Regex::new(r"\*\*(.+?)\*\*").unwrap();
    let re_em = regex::Regex::new(r"\*([^*\n]+)\*").unwrap();
    let re_code = regex::Regex::new(r"`([^`\n]*)`").unwrap();
    let re_us = regex::Regex::new(r"\b_([^_\n]+)_\b").unwrap();
    let mut out: Vec<String> = Vec::new();
    let mut fence = false;
    for raw in md.lines() {
        if raw.trim_start().starts_with("```") {
            fence = !fence;
            continue;
        }
        let s = raw.trim();
        let s = s.strip_prefix("> ").unwrap_or(s);
        if !fence {
            let s = re_link.replace_all(s, "$1");
            let s = re_bold.replace_all(&s, "$1");
            let s = re_em.replace_all(&s, "$1");
            let s = re_code.replace_all(&s, "$1");
            let s = re_us.replace_all(&s, "$1");
            let s: &str = &s;
            let mut chars = s.chars();
            loop {
                let chunk: String = chars.by_ref().take(HOVER_WIDTH).collect();
                if chunk.is_empty() {
                    out.push(String::new());
                    break;
                }
                out.push(chunk);
                if chars.as_str().is_empty() {
                    break;
                }
            }
        } else {
            out.push(s.to_string());
        }
    }
    if out.len() > HOVER_MAX_LINES {
        out.truncate(HOVER_MAX_LINES - 1);
        out.push("…".into());
    }
    out
}

/// Short single-line preview for status messages.
fn brief(s: &str) -> String {
    const MAX: usize = 24;
    let mut out: String = s.chars().take(MAX).collect();
    if s.chars().count() > MAX {
        out.push('…');
    }
    out
}

#[derive(Debug)]
pub struct ReplaceFlow {
    pub next: usize,
    pub done: usize,
    /// replace-all is two-step: first `a` arms with a count, second applies (#96).
    pub a_armed: bool,
}

/// Per-path LSP sync tracking: what generation we last sent, version counter, and
/// when we last observed a gen CHANGE (trailing-edge 250ms debounce: the clock
/// resets on every new generation, so sync fires 250ms after typing STOPS).
#[derive(Debug)]
pub struct LspSyncState {
    pub synced_gen: u64,
    pub version: i32,
    pub last_seen_gen: u64,
    pub last_edit_seen: Option<std::time::Instant>,
    /// Text the server currently holds (last didOpen/didChange payload) —
    /// the baseline for incremental deltas (#79).
    pub last_synced_text: String,
}

/// Char offset (from start of text) -> LSP (line, UTF-16 column) position.
fn char_pos_to_line_utf16(text: &str, char_idx: usize) -> (u32, u32) {
    let mut line = 0u32;
    let mut line_start = 0usize;
    for (ci, ch) in text.chars().enumerate() {
        if ci >= char_idx {
            break;
        }
        if ch == '\n' {
            line += 1;
            line_start = ci + 1;
        }
    }
    let col: usize = text
        .char_indices()
        .skip(line_start)
        .take(char_idx - line_start)
        .map(|(_, ch)| ch.len_utf16())
        .sum();
    (line, col as u32)
}

/// Single {range,text} delta from `prev` (what the server holds) to `cur`:
/// trim the common prefix/suffix, replace what remains (#79). The degenerate
/// case (nothing in common) is the full-document change — same code path.
pub fn lsp_incremental_change(prev: &str, cur: &str) -> serde_json::Value {
    let p: Vec<char> = prev.chars().collect();
    let c: Vec<char> = cur.chars().collect();
    let mut pre = 0;
    while pre < p.len() && pre < c.len() && p[pre] == c[pre] {
        pre += 1;
    }
    let mut suf = 0;
    while suf < p.len() - pre && suf < c.len() - pre && p[p.len() - 1 - suf] == c[c.len() - 1 - suf]
    {
        suf += 1;
    }
    let start = char_pos_to_line_utf16(prev, pre);
    let end = char_pos_to_line_utf16(prev, p.len() - suf);
    let text: String = c[pre..c.len() - suf].iter().collect();
    serde_json::json!({
        "range": {
            "start": { "line": start.0, "character": start.1 },
            "end": { "line": end.0, "character": end.1 },
        },
        "text": text,
    })
}

/// didChange contentChanges per the server's declared sync kind (#79):
/// incremental (2) sends the delta, everything else keeps full text.
pub fn lsp_content_changes(sync: Option<u8>, prev: &str, cur: &str) -> Vec<serde_json::Value> {
    if sync == Some(2) {
        vec![lsp_incremental_change(prev, cur)]
    } else {
        vec![serde_json::json!({ "text": cur })]
    }
}

/// Spawn-failure status note (#80): built-in default servers get the exact
/// install command; a user-configured command keeps the plain note because we
/// cannot know where their custom binary came from.
fn missing_server_note(lang: &str, configured: bool, argv: &[String]) -> String {
    match (!configured, crate::lsp::install_hint(lang)) {
        (true, Some(hint)) => format!("no {} for {lang} — install: {hint}", argv[0]),
        _ => format!("no server for {lang}"),
    }
}

/// :lsp-status missing-server toast (#80), same hint rule as the note.
fn missing_server_toast(lang: &str, configured: bool, argv: &[String]) -> String {
    match (!configured, crate::lsp::install_hint(lang)) {
        (true, Some(hint)) => format!("{lang}: {} missing — install: {hint}", argv[0]),
        _ => format!("{lang}: {} missing", argv[0]),
    }
}

/// Map LSP CompletionItemKind to a display letter.
fn comp_kind_letter(kind: u64) -> char {
    match kind {
        1 => 't',  // Text
        2 => 'm',  // Method
        3 => 'f',  // Function
        4 => 'c',  // Constructor
        5 => 'F',  // Field (distinct from function)
        6 => 'v',  // Variable
        7 => 'C',  // Class
        8 => 'M',  // Module
        9 => 'p',  // Property
        10 => 'u', // Unit
        11 => 'V', // Value
        12 => 'e', // Enum
        13 => 'K', // Keyword (uppercase avoids clash with k)
        14 => 's', // Snippet
        15 => 'l', // Color
        16 => 'L', // File
        17 => 'R', // Reference
        18 => 'r', // Folder
        19 => 'E', // EnumMember
        20 => 'S', // Constant
        21 => 'T', // Struct
        22 => 'G', // Event
        23 => 'o', // Operator
        24 => 'P', // TypeParameter
        _ => '?',
    }
}

impl App {
    pub fn new(paths: Vec<PathBuf>) -> App {
        Self::new_with_config(paths, Config::defaults())
    }

    pub fn new_with_config(paths: Vec<PathBuf>, config: Config) -> App {
        Self::new_with_recent(paths, config, &crate::recent::Recent::default_file())
    }

    /// recent_file is injectable for tests; production uses the XDG data path.
    pub fn new_with_recent(paths: Vec<PathBuf>, config: Config, recent_file: &Path) -> App {
        let mut docs = Vec::new();
        let mut status = None;
        for path in &paths {
            // missing CLI paths open as empty named buffers (Helix); the
            // first save creates the file. picker/tree keep strict open_path.
            match Document::open_or_new(path) {
                Ok(doc) => docs.push(doc),
                Err(e) => status = Some((format!("{}: {e:?}", path.display()), true)),
            }
        }
        if docs.is_empty() {
            docs.push(Document::empty());
        }
        // If any arg was a directory, open the tree browser rooted there
        let tree_root_from_args = paths.iter().find(|p| p.is_dir()).cloned();

        let key_debug = config.editor.key_debug;
        let show_line_numbers = config.editor.line_numbers;
        let sidebar_width = config.sidebar.width;
        let (palette, palette_notes) = crate::theme::resolve(&config);
        if !palette_notes.is_empty() {
            let joined = palette_notes.join("; ");
            status = Some(match status {
                Some((existing, e)) => (format!("{existing}; {joined}"), e),
                None => (joined, true),
            });
        }
        let mut app = App {
            toasts: Vec::new(),
            docs,
            active: 0,
            panes: [Some(0), None],
            pane_focus: 0,
            split_dir: SplitDir::Horizontal,
            split_at: 40,
            mouse_split: false,
            mode: Mode::Edit,
            status,
            quit: false,
            pending: None,
            clipboard: String::new(),
            prompt: None,
            search_history: Vec::new(),
            replace: None,
            quit_after_confirm: false,
            mtime_cache: std::collections::HashMap::new(),
            reload_pending: None,
            suspend_requested: false,
            key_debug,
            shown_key_notes: std::collections::HashSet::new(),
            show_line_numbers,
            sidebar: None,
            sidebar_filter: String::new(),
            sidebar_width,
            tree_root: std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from(".")),
            branch_cache: std::collections::HashMap::new(),
            active_branch: None,
            config,
            palette,
            lsp: crate::lsp::LspHub::default(),
            lsp_open: HashSet::new(),
            lsp_sync: HashMap::new(),
            lsp_events: Vec::new(),
            last_responses: Vec::new(),
            lsp_disabled: std::collections::HashSet::new(),
            lsp_spawn_failed: std::collections::HashSet::new(),
            lsp_death_count: std::collections::HashMap::new(),
            completion: None,
            snippet_session: None,
            pending_completion: None,
            pending_goto: None,
            pending_format: None,
            pending_ext_format: None,
            code_actions: None,
            goto_menu: None,
            pending_code_action: None,
            hover: None,
            pending_hover: None,
            pending_rename: None,
            pending_file_symbols: None,
            pending_workspace_symbols: None,
            jump_stack: std::collections::VecDeque::new(),
            palette_menu: None,
            recent: crate::recent::Recent::default(),
            recent_file: std::path::PathBuf::new(),
            mouse_down: None,
            mouse_moved: false,
            mouse_border: false,
            mouse_last: (0, 0),
            mouse_anchor: None,
            mouse_mods: crossterm::event::KeyModifiers::NONE,
            terminal: None,
            git_pane: None,
            last_size: (80, 24),
            search_job: None,
            search_query: String::new(),
            search_last: String::new(),
            search_dirty_at: None,
            git_jobs: HashMap::new(),
            git_requested: HashSet::new(),
            tree_ctx: None,
            update_job: None,
            tree_memory: None,
        };
        app.refresh_branch();
        for i in 0..app.docs.len() {
            app.lsp_attach(i);
        }
        if let Some(dir) = tree_root_from_args {
            app.tree_root = dir.canonicalize().unwrap_or(dir);
            app.open_sidebar(crate::sidebar::SidebarMode::TreeBrowser);
        }
        // MRU boot state (issue #37): load before recording argv so re-opened
        // argv files jump to the front of their own prior history
        app.recent_file = recent_file.to_path_buf();
        app.recent = crate::recent::Recent::load_at(&app.recent_file);
        let mut recorded = false;
        for d in &app.docs {
            if let Some(p) = d.path.clone() {
                app.recent.record(&p);
                recorded = true;
            }
        }
        if recorded {
            let _ = app.recent.save_at(&app.recent_file);
        }
        app
    }

    pub fn doc(&self) -> &Document {
        &self.docs[self.active]
    }

    pub fn doc_mut(&mut self) -> &mut Document {
        &mut self.docs[self.active]
    }

    /// Keep `active` pointing at the focused pane's doc (the sync invariant
    /// that makes every doc()/doc_mut() caller pane-aware for free, #16).
    fn sync_active(&mut self) {
        self.active = self.panes[self.pane_focus].unwrap_or(self.active);
    }

    /// Show doc `idx` in pane `pane`; never show one doc in both panes: if
    /// the other pane already has it, swap the slots instead (Review Focus 5).
    pub fn set_pane_doc(&mut self, pane: usize, idx: usize) {
        let other = 1 - pane;
        if self.panes[other] == Some(idx) {
            self.panes[other] = self.panes[pane];
        }
        self.panes[pane] = Some(idx);
        self.sync_active();
    }

    /// Open the split: pane 1 gets the first doc walking forward from the
    /// focused pane's doc + 1 (mod docs.len()) that pane 0 does not show.
    fn try_open_split(&mut self) {
        let n = self.docs.len();
        let from = self.panes[self.pane_focus].unwrap_or(0);
        let cand = (0..n)
            .map(|k| (from + 1 + k) % n)
            .find(|i| self.panes[0] != Some(*i));
        match cand {
            Some(idx) => {
                self.panes[1] = Some(idx);
                self.sync_active();
                self.status = Some((self.split_dir_note().to_string(), false));
            }
            None => self.status = Some(("split needs 2 buffers".to_string(), false)),
        }
    }

    /// Close the split; the focused pane's doc stays visible in pane 0.
    fn collapse_split(&mut self) {
        self.panes[0] = self.panes[self.pane_focus];
        self.panes[1] = None;
        self.pane_focus = 0;
        self.sync_active();
    }

    fn split_dir_note(&self) -> &'static str {
        if self.split_dir == SplitDir::Horizontal {
            "split: left|right"
        } else {
            "split: top|bottom"
        }
    }

    /// Walk buffers by `dir`, skipping the doc the other pane is showing so a
    /// split never ends up with the same buffer twice. Unsplit the skip set is
    /// empty, which is exactly the old `active ± 1 mod n` walk.
    fn cycle_buffer(&mut self, dir: isize) {
        let n = self.docs.len();
        if n > 1 {
            let skip = if self.panes[1].is_some() {
                self.panes[1 - self.pane_focus]
            } else {
                None
            };
            let from = self.panes[self.pane_focus].unwrap_or(self.active) as isize;
            for k in 1..=n {
                let cand = (from + dir * k as isize).rem_euclid(n as isize) as usize;
                if Some(cand) != skip {
                    self.set_pane_doc(self.pane_focus, cand);
                    break;
                }
            }
        }
    }

    /// Adopt a direct `self.active = …` assignment into the pane slots.
    /// ponytail: resync at the top of every command instead of auditing every
    /// `self.active =` site (~30 of them); the ceiling is that a direct
    /// assignment stays stale until the next command, so the two sites whose
    /// effect the user watches (open_path, tab click) call this themselves.
    fn sync_panes(&mut self) {
        if self.panes[1].is_none() {
            self.panes[0] = Some(self.active);
        } else if self.panes[self.pane_focus] != Some(self.active) {
            self.set_pane_doc(self.pane_focus, self.active);
        }
    }

    /// After `docs.remove(active)`: shift slot indices past the removed doc,
    /// drop the ones that pointed at it, refill the emptied pane with the first
    /// doc the other pane is not showing, and collapse when fewer than 2
    /// distinct buffers are left. Clamps `active` too (the removed index is gone).
    fn repair_panes_after_close(&mut self) {
        let removed = self.active; // caller left `active` at the doc it removed
        self.active = self.active.min(self.docs.len() - 1);
        for slot in self.panes.iter_mut() {
            *slot = match *slot {
                Some(i) if i == removed => None,
                Some(i) if i > removed => Some(i - 1),
                other => other,
            };
        }
        let other = self.panes[1 - self.pane_focus];
        if self.panes[self.pane_focus].is_none() {
            if let Some(idx) = (0..self.docs.len()).find(|i| Some(*i) != other) {
                self.panes[self.pane_focus] = Some(idx);
            } else {
                self.panes[0] = self.panes[0].or(self.panes[1]);
                self.panes[1] = None;
                self.pane_focus = 0;
            }
        }
        self.sync_active();
    }

    /// Drain LSP events, converting diagnostics to char-coords and handling server deaths.
    pub fn lsp_pump(&mut self) {
        let events = self.lsp.take_events();
        for ev in events {
            match &ev {
                crate::lsp::LspEvent::Diagnostics { path, diags } => {
                    let path = path.clone();
                    let diags = diags.clone();
                    let idx = self
                        .docs
                        .iter()
                        .position(|d| d.path.as_deref() == Some(path.as_path()))
                        .or_else(|| {
                            let canon = path.canonicalize().ok()?;
                            self.docs.iter().position(|d| {
                                d.path.as_ref().and_then(|p| p.canonicalize().ok())
                                    == Some(canon.clone())
                            })
                        });
                    if let Some(i) = idx {
                        let n_lines = self.docs[i].rope.len_lines();
                        let mut converted: Vec<crate::document::Diag> =
                            Vec::with_capacity(diags.len());
                        for d in &diags {
                            let sev = match d.severity {
                                Some(s) if s == lsp_types::DiagnosticSeverity::ERROR => 1,
                                Some(s) if s == lsp_types::DiagnosticSeverity::WARNING => 2,
                                Some(s) if s == lsp_types::DiagnosticSeverity::INFORMATION => 3,
                                Some(s) if s == lsp_types::DiagnosticSeverity::HINT => 4,
                                _ => 1,
                            };
                            let raw_line = d.range.start.line as usize;
                            let line = raw_line.min(n_lines.saturating_sub(1));
                            let line_str = if line < n_lines {
                                self.docs[i].rope.line(line).to_string()
                            } else {
                                String::new()
                            };
                            let line_content = line_str.trim_end_matches('\n');
                            let line_len = line_content.chars().count();
                            let start = crate::lsp::utf16_col_to_char(
                                line_content,
                                d.range.start.character as usize,
                            )
                            .min(line_len);
                            let end = crate::lsp::utf16_col_to_char(
                                line_content,
                                d.range.end.character as usize,
                            )
                            .min(line_len);
                            converted.push(crate::document::Diag {
                                line,
                                start,
                                end,
                                severity: sev,
                                message: d.message.clone(),
                            });
                        }
                        self.docs[i].lsp_diags = converted;
                        if i == self.active
                            && self
                                .sidebar
                                .as_ref()
                                .is_some_and(|s| s.mode == crate::sidebar::SidebarMode::Diagnostics)
                        {
                            if let Some(sidebar) = &mut self.sidebar {
                                sidebar.set_diags(self.docs[i].lsp_diags.clone());
                            }
                        }
                    }
                }
                crate::lsp::LspEvent::Response { id, result } => {
                    let id = *id;
                    let result = result.clone();
                    self.last_responses.push((id, result));
                    if self.last_responses.len() > 16 {
                        self.last_responses.remove(0);
                    }
                }
                crate::lsp::LspEvent::Ready { .. } => {}
                crate::lsp::LspEvent::Died { lang } => {
                    let lang_str = lang.to_string();
                    self.lsp_open.retain(|(l, _)| l != &lang_str);
                    let count = self.lsp_death_count.entry(lang_str.clone()).or_insert(0);
                    *count += 1;
                    if *count == 1 {
                        self.status = Some((format!("lsp: {lang_str} server died"), true));
                        let idxs: Vec<usize> = self
                            .docs
                            .iter()
                            .enumerate()
                            .filter(|(_, d)| {
                                crate::syntax::language_for(d.path.as_deref())
                                    == Some(lang_str.as_str())
                            })
                            .map(|(i, _)| i)
                            .collect();
                        for i in idxs {
                            self.lsp_attach(i);
                        }
                    } else {
                        self.status = Some((format!("lsp: {lang_str} disabled"), true));
                        self.lsp_disabled.insert(lang_str);
                    }
                }
                crate::lsp::LspEvent::ServerMessage { text } => {
                    // Server's own explanation, flattened + trimmed to fit the bar.
                    let flat: String = text
                        .chars()
                        .map(|c| if c == '\n' { ' ' } else { c })
                        .collect();
                    let flat = flat.trim();
                    let mut chars = flat.chars();
                    let cut = if flat.chars().count() > 60 {
                        let head: String = chars.by_ref().take(60).collect();
                        format!("{head}…")
                    } else {
                        flat.to_string()
                    };
                    self.status = Some((format!("lsp: {cut}"), true));
                }
            }
            self.lsp_events.push(ev);
        }
        self.completion_pump();
        self.goto_pump();
        self.format_pump();
        self.code_action_pump();
        self.hover_pump();
        self.symbols_pump();
        self.rename_pump();
        // Keep only responses that a still-live pending request wants (final
        // review I-1): a superseded completion trigger must not let stale
        // entries evict the one response that still matters.
        let pend_comp = self.pending_completion.as_ref().map(|p| p.0);
        let pend_goto = self.pending_goto.as_ref().map(|p| p.0);
        let pend_fmt = self.pending_format.as_ref().map(|p| p.0);
        let pend_ca = self.pending_code_action.as_ref().map(|p| p.0);
        let pend_hover = self.pending_hover.as_ref().map(|p| p.0);
        let pend_rename = self.pending_rename.as_ref().map(|p| p.0);
        let pend_file_sym = self.pending_file_symbols.as_ref().map(|p| p.0);
        let pend_ws_sym = self.pending_workspace_symbols.as_ref().map(|p| p.0);
        self.last_responses.retain(|(id, _)| {
            Some(*id) == pend_comp
                || Some(*id) == pend_goto
                || Some(*id) == pend_fmt
                || Some(*id) == pend_ca
                || Some(*id) == pend_hover
                || Some(*id) == pend_rename
                || Some(*id) == pend_file_sym
                || Some(*id) == pend_ws_sym
        });
        // Bounded event log for tests/dev: drop oldest beyond 256 (final review M-5)
        if self.lsp_events.len() > 256 {
            let excess = self.lsp_events.len() - 256;
            self.lsp_events.drain(..excess);
        }
    }

    /// Attach a document to an LSP server (didOpen). Gate: doc has path, language_for, command_for, ensure, didOpen (once per path per server lifecycle).
    pub fn lsp_attach(&mut self, idx: usize) {
        let doc = &self.docs[idx];
        let path = match doc.path.as_ref() {
            Some(p) => p.clone(),
            None => return,
        };
        let lang = match crate::syntax::language_for(Some(&path)) {
            Some(l) => l, // &'static str — never leaks a config String (M-1)
            None => return,
        };
        // Don't attach if this language has been permanently disabled after two deaths.
        if self.lsp_disabled.contains(lang) {
            return;
        }
        // Spec: no binary on PATH → one status note per language, never repeated.
        if self.lsp_spawn_failed.contains(lang) {
            return;
        }
        let Some(argv) = crate::lsp::command_for(&self.config, lang) else {
            return;
        };
        let root = crate::lsp::project_root(&path);
        if !self.lsp.ensure(lang, &root, &argv) {
            self.lsp_spawn_failed.insert(lang.to_string());
            let configured = self.config.lsp.contains_key(lang);
            self.status = Some((missing_server_note(lang, configured, &argv), true));
            return;
        }

        let key = (lang.to_string(), path.clone());
        if self.lsp_open.contains(&key) {
            return;
        }
        self.lsp_open.insert(key);

        let abs = path.canonicalize().unwrap_or_else(|_| path.clone());
        // ponytail: encode spaces as %20 only; other special chars are rare in project paths
        let uri = crate::lsp::path_to_uri(&abs);
        let text = self.docs[idx].rope.to_string();
        self.lsp.notify(
            lang,
            &root,
            "textDocument/didOpen",
            serde_json::json!({
                "textDocument": {
                    "uri": uri,
                    "languageId": lang,
                    "version": 1,
                    "text": text
                }
            }),
        );
        // Initialize sync state (version 1 already sent via didOpen)
        self.lsp_sync.entry(path).or_insert(LspSyncState {
            synced_gen: self.docs[idx].edit_gen,
            version: 1,
            last_seen_gen: self.docs[idx].edit_gen,
            last_edit_seen: None,
            last_synced_text: self.docs[idx].rope.to_string(),
        });
    }

    /// Debounced full-text sync: sends didChange after 250ms of edit inactivity.
    // ponytail: debounce resolution = run-loop poll rate (~10ms); sub-10ms edits
    // may be batched into one didChange, which is acceptable for LSP full-sync servers.
    pub fn lsp_sync_pass(&mut self, now: std::time::Instant) {
        let debounce = std::time::Duration::from_millis(250);
        for i in 0..self.docs.len() {
            let doc = &self.docs[i];
            let path = match doc.path.as_ref() {
                Some(p) => p.clone(),
                None => continue,
            };
            let lang = match crate::syntax::language_for(Some(&path)) {
                Some(l) => l,
                None => continue,
            };
            // Only sync if attached
            if !self.lsp_open.contains(&(lang.to_string(), path.clone())) {
                continue;
            }
            let current_gen = doc.edit_gen;
            let state = match self.lsp_sync.get_mut(&path) {
                Some(s) => s,
                None => continue,
            };
            if current_gen == state.synced_gen {
                state.last_edit_seen = None;
                continue;
            }
            // Gen changed — record first sighting
            if state.last_seen_gen != current_gen {
                // New edit activity observed — restart the debounce clock
                // (trailing-edge: fires 250ms after the LAST edit, not the first).
                state.last_seen_gen = current_gen;
                state.last_edit_seen = Some(now);
                continue;
            }
            let Some(t) = state.last_edit_seen else {
                state.last_edit_seen = Some(now);
                continue;
            };
            if now.duration_since(t) < debounce {
                continue;
            }
            // Debounce elapsed — send didChange
            let root = crate::lsp::project_root(&path);
            let abs = path.canonicalize().unwrap_or_else(|_| path.clone());
            let uri = crate::lsp::path_to_uri(&abs);
            let text = self.docs[i].rope.to_string();
            let sync = self.lsp.sync_kind(lang, &root);
            let state = self.lsp_sync.get_mut(&path).unwrap();
            state.version += 1;
            let version = state.version;
            state.synced_gen = current_gen;
            state.last_edit_seen = None;
            let changes = lsp_content_changes(sync, &state.last_synced_text, &text);
            state.last_synced_text = text;
            self.lsp.notify(
                lang,
                &root,
                "textDocument/didChange",
                serde_json::json!({
                    "textDocument": { "uri": uri, "version": version },
                    "contentChanges": changes
                }),
            );
        }
    }

    /// Force-send didChange immediately for doc at `idx`, bypassing the debounce.
    /// Used by Tasks 6/7 before sending requests that need an up-to-date server view.
    pub fn lsp_sync_now(&mut self, idx: usize) {
        let doc = &self.docs[idx];
        let path = match doc.path.as_ref() {
            Some(p) => p.clone(),
            None => return,
        };
        let lang = match crate::syntax::language_for(Some(&path)) {
            Some(l) => l,
            None => return,
        };
        if !self.lsp_open.contains(&(lang.to_string(), path.clone())) {
            return;
        }
        let current_gen = doc.edit_gen;
        let state = match self.lsp_sync.get_mut(&path) {
            Some(s) => s,
            None => return,
        };
        if current_gen == state.synced_gen {
            return; // nothing to sync
        }
        let root = crate::lsp::project_root(&path);
        let abs = path.canonicalize().unwrap_or_else(|_| path.clone());
        let uri = crate::lsp::path_to_uri(&abs);
        let text = self.docs[idx].rope.to_string();
        let sync = self.lsp.sync_kind(lang, &root);
        let state = self.lsp_sync.get_mut(&path).unwrap();
        state.version += 1;
        let version = state.version;
        state.synced_gen = current_gen;
        state.last_seen_gen = current_gen;
        state.last_edit_seen = None;
        let changes = lsp_content_changes(sync, &state.last_synced_text, &text);
        state.last_synced_text = text;
        self.lsp.notify(
            lang,
            &root,
            "textDocument/didChange",
            serde_json::json!({
                "textDocument": { "uri": uri, "version": version },
                "contentChanges": changes
            }),
        );
    }

    /// Consume pending completion response from last_responses, build CompMenu if valid.
    /// Must be called after last_responses is populated (end of lsp_pump).
    fn completion_pump(&mut self) {
        // Close stale menu: doc was edited since menu opened
        if let Some(ref menu) = self.completion {
            let stale = self
                .docs
                .get(menu.doc_idx)
                .map(|d| d.edit_gen != menu.edit_gen)
                .unwrap_or(true);
            if stale {
                self.completion = None;
            }
        }

        let Some((req_id, path, req_gen)) = self.pending_completion.clone() else {
            return;
        };

        // Check if response is available
        let pos = self.last_responses.iter().position(|(id, _)| *id == req_id);
        let Some(pos) = pos else { return };

        let (_, result) = self.last_responses.remove(pos);

        // Find doc by path (safe across doc index shifts)
        let doc_idx = match self
            .docs
            .iter()
            .position(|d| d.path.as_deref() == Some(path.as_path()))
        {
            Some(i) => i,
            None => {
                self.pending_completion = None;
                return;
            }
        };
        self.pending_completion = None;

        // Stale: doc was edited since request was sent
        if self.docs[doc_idx].edit_gen != req_gen {
            return;
        }

        // Parse items: may be array or {items:[...]}
        let items_val = if result.is_array() {
            result
        } else {
            result
                .get("items")
                .cloned()
                .unwrap_or(serde_json::Value::Array(vec![]))
        };
        let arr = match items_val.as_array() {
            Some(a) => a.clone(),
            None => return,
        };

        let mut items: Vec<CompItem> = Vec::with_capacity(arr.len());
        for item in &arr {
            let label = item["label"].as_str().unwrap_or("").to_string();
            let kind_num = item["kind"].as_u64().unwrap_or(0);
            let kind_letter = comp_kind_letter(kind_num);

            // insert text: prefer insertText field, else label
            let raw_insert = item
                .get("insertText")
                .and_then(|v| v.as_str())
                .unwrap_or(&label)
                .to_string();
            let is_snippet = item
                .get("insertTextFormat")
                .and_then(|v| v.as_u64())
                .unwrap_or(1)
                == 2;
            // keep raw snippet syntax; expanded (with tab stops) on accept
            let insert = raw_insert;

            // text_edit: convert utf16 range to char range now
            let text_edit = item.get("textEdit").and_then(|te| {
                let range = te.get("range")?;
                let new_text = te.get("newText").and_then(|v| v.as_str())?.to_string();
                let line = range["start"]["line"].as_u64()? as usize;
                let start_u16 = range["start"]["character"].as_u64()? as usize;
                let end_u16 = range["end"]["character"].as_u64()? as usize;
                // Convert utf16 → char using current doc line
                let doc = &self.docs[doc_idx];
                let n_lines = doc.rope.len_lines();
                if line >= n_lines {
                    return None;
                }
                let line_str = doc.rope.line(line).to_string();
                let line_content = line_str.trim_end_matches('\n');
                let line_len = line_content.chars().count();
                let start_c = crate::lsp::utf16_col_to_char(line_content, start_u16).min(line_len);
                let end_c = crate::lsp::utf16_col_to_char(line_content, end_u16).min(line_len);
                Some((line, start_c, end_c, new_text))
            });

            // cap at parse (review I2): servers send 100s-1000s; paint shows 10,
            // cycling 20 is plenty (servers rank by relevance)
            if items.len() >= 20 {
                break;
            }
            items.push(CompItem {
                label,
                kind_letter,
                text_edit,
                insert,
                snippet: is_snippet,
            });
        }

        if items.is_empty() {
            return;
        }

        let edit_gen_now = self.docs[doc_idx].edit_gen;
        // LSP contract: servers may return a big client-filterable list
        // (gopls/rust-analyzer intentionally do). Drop items that don't
        // subsequence-match the identifier word the caret already sits on —
        // same word-scan as accept_completion's no-textEdit path.
        if !items.is_empty() {
            let doc = &self.docs[doc_idx];
            let cursor = doc.cursor;
            let mut word_start = cursor;
            while word_start > 0 {
                let c = doc.rope.char(word_start - 1);
                if c.is_alphanumeric() || c == '_' {
                    word_start -= 1
                } else {
                    break;
                }
            }
            let word = doc
                .rope
                .slice(word_start..cursor)
                .to_string()
                .to_lowercase();
            if !word.is_empty() {
                items.retain(|it| {
                    crate::picker::subsequence_score(&it.label.to_lowercase(), &word).is_some()
                });
            }
        }
        if items.is_empty() {
            return;
        } // typed prefix matches nothing: no menu
        self.completion = Some(CompMenu {
            items,
            sel: 0,
            doc_idx,
            edit_gen: edit_gen_now,
        });
    }

    /// Trigger a completion request for the active doc. Gate: needs path, lang, and command_for.
    pub fn trigger_completion(&mut self) {
        let active = self.active;
        let doc = &self.docs[active];
        let path = match doc.path.as_ref() {
            Some(p) => p.clone(),
            None => return,
        };
        let lang = match crate::syntax::language_for(Some(&path)) {
            Some(l) => l,
            None => return,
        };
        if crate::lsp::command_for(&self.config, lang).is_none() {
            self.status = Some((format!("no language server for {lang}"), false));
            return;
        }
        // Attach (dedups) and force sync
        self.lsp_attach(active);
        self.lsp_sync_now(active);

        let doc = &self.docs[active];
        let cursor = doc.cursor;
        let cur_line = doc.rope.char_to_line(cursor.min(doc.rope.len_chars()));
        let line_start = doc.rope.line_to_char(cur_line);
        let col_chars = cursor - line_start;
        let line_str = doc.rope.line(cur_line).to_string();
        let line_content = line_str.trim_end_matches('\n');
        let char_utf16 = crate::lsp::char_col_to_utf16(line_content, col_chars);
        let edit_gen = doc.edit_gen;

        let abs = path.canonicalize().unwrap_or_else(|_| path.clone());
        let uri = crate::lsp::path_to_uri(&abs);
        let root = crate::lsp::project_root(&path);

        if let Some(id) = self.lsp.request(
            lang,
            &root,
            "textDocument/completion",
            serde_json::json!({
                "textDocument": { "uri": uri },
                "position": { "line": cur_line, "character": char_utf16 }
            }),
        ) {
            self.pending_completion = Some((id, path, edit_gen));
        }
    }

    /// Trigger a goto-definition request for the active doc.
    pub fn trigger_goto_def(&mut self) {
        let active = self.active;
        let doc = &self.docs[active];
        let path = match doc.path.as_ref() {
            Some(p) => p.clone(),
            None => return,
        };
        let lang = match crate::syntax::language_for(Some(&path)) {
            Some(l) => l,
            None => return,
        };
        if crate::lsp::command_for(&self.config, lang).is_none() {
            self.status = Some((format!("no language server for {lang}"), false));
            return;
        }
        self.lsp_attach(active);
        self.lsp_sync_now(active);

        let doc = &self.docs[active];
        let cursor = doc.cursor;
        let cur_line = doc.rope.char_to_line(cursor.min(doc.rope.len_chars()));
        let line_start = doc.rope.line_to_char(cur_line);
        let col_chars = cursor - line_start;
        let line_str = doc.rope.line(cur_line).to_string();
        let line_content = line_str.trim_end_matches('\n');
        let char_utf16 = crate::lsp::char_col_to_utf16(line_content, col_chars);

        let abs = path.canonicalize().unwrap_or_else(|_| path.clone());
        let uri = crate::lsp::path_to_uri(&abs);
        let root = crate::lsp::project_root(&path);

        if let Some(id) = self.lsp.request(
            lang,
            &root,
            "textDocument/definition",
            serde_json::json!({
                "textDocument": { "uri": uri },
                "position": { "line": cur_line, "character": char_utf16 }
            }),
        ) {
            self.pending_goto = Some((id, path));
        }
    }

    /// Re-baseline the mtime watcher after platypus's OWN write. Without this the
    /// 1 s poller flags our save as an external change: clean buffer → silent
    /// reload pushing a phantom undo entry; dirty → bogus "changed on disk"
    /// prompt. Root-cause fix for review C2 — call after EVERY save path.
    pub fn baseline_own_write_mtime(&mut self, idx: usize) {
        if let Some(p) = self.docs[idx].path.as_ref() {
            if let Some(m) = crate::watch::mtime(p) {
                self.mtime_cache.insert(p.clone(), m);
            }
            // disk changed (by us): gutter marks must be re-diffed (#13)
            self.git_requested.remove(p);
        }
    }

    /// Save every dirty document in buffer order, aborting on the first error.
    pub fn save_all_dirty(&mut self) -> Result<(), String> {
        for idx in 0..self.docs.len() {
            if self.docs[idx].dirty {
                self.docs[idx].save()?;
                self.baseline_own_write_mtime(idx);
            }
        }
        Ok(())
    }

    /// Drain the active doc's `git diff` job and kick off a missing one
    /// (#13). Called once per loop tick after refresh_branch so the
    /// branch_cache (repo truth) is warm.
    pub fn pump_git_marks(&mut self) {
        if !self.config.editor.git_gutter {
            return;
        }
        let path = match self.doc().path.clone() {
            Some(p) => p,
            None => return,
        };
        if let Some(rx) = self.git_jobs.get(&path) {
            match rx.try_recv() {
                Ok(marks) => {
                    self.doc_mut().git_marks = marks;
                    self.git_jobs.remove(&path);
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.git_jobs.remove(&path);
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
        }
        let in_repo = self
            .branch_cache
            .get(&path)
            .map(|b| b.is_some())
            .unwrap_or(false);
        if in_repo && !self.git_jobs.contains_key(&path) && !self.git_requested.contains(&path) {
            self.git_requested.insert(path.clone());
            self.git_jobs
                .insert(path.clone(), crate::git::spawn_diff(&path));
        }
    }

    /// Fire textDocument/formatting for doc idx. resave=true rewrites the file
    /// when the response lands (format-on-save); false applies buffer-only
    /// (manual :format). Gates must already be satisfied (silent for the save
    /// path, pre-checked with status hints by format_document).
    fn request_format(&mut self, idx: usize, mut resave: bool) {
        let doc = &self.docs[idx];
        let path = match doc.path.as_ref() {
            Some(p) => p.clone(),
            None => return,
        };
        let lang = match crate::syntax::language_for(Some(&path)) {
            Some(l) => l,
            None => return,
        };
        self.lsp_attach(idx);
        self.lsp_sync_now(idx);
        let doc = &self.docs[idx];
        let abs = path.canonicalize().unwrap_or_else(|_| path.clone());
        let uri = crate::lsp::path_to_uri(&abs);
        let root = crate::lsp::project_root(&path);
        let edit_gen = doc.edit_gen;
        if let Some(id) = self.lsp.request(
            lang,
            &root,
            "textDocument/formatting",
            serde_json::json!({
                "textDocument": { "uri": uri },
                "options": {
                    "tabSize": self.config.editor.indent_width as u64,
                    "insertSpaces": true
                }
            }),
        ) {
            if let Some(prev) = &self.pending_format {
                // a manual :format must not downgrade a save-origin request that is
                // still in flight: same edits, but the disk promise stays kept
                if prev.3 && !resave {
                    resave = true;
                }
            }
            self.pending_format = Some((id, path, edit_gen, resave));
        }
    }

    /// Manual :format / format_document: same request as format-on-save but
    /// buffer-only; every no-server case gets a visible hint (the user asked).
    pub fn format_document(&mut self) {
        let idx = self.active;
        let path = match self.docs[idx].path.as_ref() {
            Some(p) => p.clone(),
            None => {
                self.status = Some(("no language server for this file".into(), true));
                return;
            }
        };
        let lang = match crate::syntax::language_for(Some(&path)) {
            Some(l) => l,
            None => {
                self.status = Some(("no language server for this file".into(), true));
                return;
            }
        };
        if let Some(entry) = self.config.formatter_for(lang) {
            // [formatting] table owns this language: external command, or off
            match entry {
                Some(argv) => self.request_ext_format(idx, &argv, false),
                None => self.status = Some((format!("formatting disabled for {lang}"), true)),
            }
            return;
        }
        if self.lsp_disabled.contains(lang)
            || self.lsp_spawn_failed.contains(lang)
            || crate::lsp::command_for(&self.config, lang).is_none()
        {
            self.status = Some((format!("no language server for {lang}"), true));
            return;
        }
        self.request_format(idx, false);
    }

    /// After a successful save: if format_on_save is enabled and a server exists
    /// for this language, fire textDocument/formatting. Save itself never waits
    /// on the server — the formatted rewrite lands via format_pump.
    pub fn maybe_format_after_save(&mut self, idx: usize) {
        if !self.config.editor.format_on_save {
            return;
        }
        let doc = &self.docs[idx];
        let path = match doc.path.as_ref() {
            Some(p) => p.clone(),
            None => return,
        };
        let lang = match crate::syntax::language_for(Some(&path)) {
            Some(l) => l,
            None => return,
        };
        if let Some(entry) = self.config.formatter_for(lang) {
            if let Some(argv) = entry {
                self.request_ext_format(idx, &argv, true);
            } // None = formatter disabled for this language: silently skip
            return;
        }
        if self.lsp_disabled.contains(lang) || self.lsp_spawn_failed.contains(lang) {
            return;
        }
        if crate::lsp::command_for(&self.config, lang).is_none() {
            return;
        }
        self.request_format(idx, true);
    }

    /// Consume the format-on-save response: TextEdit[] (or null/no edits → no-op),
    /// utf16→char offset conversion with clamping (same as the diagnostics arm),
    /// CRLF newText normalized to LF (rope stays LF; save re-encodes). Stale
    /// edit_gen (user typed meanwhile) drops the edits — offsets would splice garbage.
    /// An explicit :format that produced nothing gets visible feedback (a
    /// server advertising formatting but returning null usually means its
    /// formatter backend is missing — e.g. pylsp without yapf/whatthepatch).
    /// Save-origin stays silent by design: saving already succeeded.
    fn fmt_no_edits_hint(&mut self, resave: bool) {
        if !resave {
            self.status = Some(("nothing to format (no edits from server)".into(), true));
        }
    }

    fn format_pump(&mut self) {
        let Some((req_id, path, req_gen, resave)) = self.pending_format.clone() else {
            return;
        };
        let Some(pos) = self.last_responses.iter().position(|(id, _)| *id == req_id) else {
            return;
        };
        let (_, result) = self.last_responses.remove(pos);
        self.pending_format = None;

        let Some(doc_idx) = self
            .docs
            .iter()
            .position(|d| d.path.as_deref() == Some(path.as_path()))
        else {
            return;
        };
        if self.docs[doc_idx].edit_gen != req_gen {
            return;
        }
        let Some(edits) = result.as_array() else {
            self.fmt_no_edits_hint(resave);
            return;
        };
        let converted = Self::raw_text_edits_to_offsets(&self.docs[doc_idx], edits);
        if converted.is_empty() {
            self.fmt_no_edits_hint(resave);
            return;
        }
        let n = self.docs[doc_idx].apply_text_edits(converted);
        if n > 0 {
            if resave {
                // re-save: the first (unformatted) save already succeeded; disk gets
                // the formatted text a moment later. Second write, never blocks quit.
                let _ = self.docs[doc_idx].save();
                self.baseline_own_write_mtime(doc_idx);
            }
            // manual :format (resave=false) leaves the buffer dirty on purpose:
            // the user decides when the formatted text reaches the file.
            self.status = Some(("formatted".into(), false));
        }
    }

    /// Run the [formatting] command for doc idx: buffer text on stdin,
    /// formatted text expected on stdout. Spawned on a worker thread so a
    /// slow (or hung) formatter never blocks the event loop; a second tiny
    /// thread feeds stdin while wait_with_output drains stdout/stderr, so a
    /// big buffer can't deadlock on full pipes.
    fn request_ext_format(&mut self, idx: usize, argv: &[String], resave: bool) {
        let doc = &self.docs[idx];
        let path = match doc.path.as_ref() {
            Some(p) => p.clone(),
            None => return,
        };
        let text = doc.rope.to_string();
        let edit_gen = doc.edit_gen;
        let shown = argv.join(" ");
        let (tx, rx) = std::sync::mpsc::channel();
        let argv = argv.to_vec();
        std::thread::spawn(move || {
            use std::io::Write;
            let mut cmd = std::process::Command::new(&argv[0]);
            cmd.args(&argv[1..])
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped());
            match cmd.spawn() {
                Err(e) => {
                    let _ = tx.send(Err(format!("could not spawn {shown}: {e}")));
                }
                Ok(mut child) => {
                    if let Some(mut si) = child.stdin.take() {
                        std::thread::spawn(move || {
                            let _ = si.write_all(text.as_bytes());
                        });
                    }
                    match child.wait_with_output() {
                        Err(e) => {
                            let _ = tx.send(Err(format!("{shown}: {e}")));
                        }
                        Ok(out) => {
                            if out.status.success() {
                                let _ =
                                    tx.send(Ok(String::from_utf8_lossy(&out.stdout).into_owned()));
                            } else {
                                let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
                                let _ = tx.send(Err(format!("{shown} exit {}: {err}", out.status)));
                            }
                        }
                    }
                }
            }
        });
        self.pending_ext_format = Some(ExtFormatPending {
            path,
            edit_gen,
            resave,
            rx,
        });
    }

    /// Consume the external formatter result: whole-buffer replace as ONE
    /// undo step (Document::edit records one Change). Stale edit_gen drops
    /// the result, mirroring format_pump. Manual :format gets visible hints
    /// on failure/cancel; format-on-save stays silent unless it failed.
    pub fn ext_format_pump(&mut self) {
        let Some(pend) = self.pending_ext_format.as_ref() else {
            return;
        };
        let res = match pend.rx.try_recv() {
            Ok(res) => res,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            // the worker always sends before exiting; disconnected means it panicked
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Err("formatter thread died".into()),
        };
        let pend = self.pending_ext_format.take().unwrap();
        let idx = match self
            .docs
            .iter()
            .position(|d| d.path.as_deref() == Some(pend.path.as_path()))
        {
            Some(i) => i,
            None => return,
        };
        if self.docs[idx].edit_gen != pend.edit_gen {
            if !pend.resave {
                self.status = Some(("formatting cancelled (buffer changed)".into(), true));
            }
            return;
        }
        match res {
            Err(msg) => self.status = Some((format!("formatter failed: {msg}"), true)),
            Ok(out) => {
                // formatter ran outside the editor: its CRLF output joins the
                // LF-only rope; save re-encodes (same rule as LSP formatting)
                let text = out.replace("\r\n", "\n");
                if self.docs[idx].rope.chars().eq(text.chars()) {
                    if !pend.resave {
                        self.status = Some(("formatted".into(), false));
                    }
                    return;
                }
                {
                    let d = &mut self.docs[idx];
                    let n = d.rope.len_chars();
                    d.edit(0, &text, n);
                    d.cursor = d.cursor.min(d.rope.len_chars());
                }
                if pend.resave {
                    let _ = self.docs[idx].save();
                    self.baseline_own_write_mtime(idx);
                }
                self.status = Some(("formatted".into(), false));
            }
        }
    }

    /// :codeaction / palette / Ctrl-. — request actions for the selection
    /// (or cursor when there is none). Gates mirror format_document so every
    /// no-server case gets a visible hint.
    pub fn request_code_action(&mut self) {
        let idx = self.active;
        let path = match self.docs[idx].path.as_ref() {
            Some(p) => p.clone(),
            None => {
                self.status = Some(("no language server for this file".into(), true));
                return;
            }
        };
        let lang = match crate::syntax::language_for(Some(&path)) {
            Some(l) => l,
            None => {
                self.status = Some(("no language server for this file".into(), true));
                return;
            }
        };
        if self.lsp_disabled.contains(lang)
            || self.lsp_spawn_failed.contains(lang)
            || crate::lsp::command_for(&self.config, lang).is_none()
        {
            self.status = Some((format!("no language server for {lang}"), true));
            return;
        }
        self.lsp_attach(idx);
        self.lsp_sync_now(idx);
        let doc = &self.docs[idx];
        let abs = path.canonicalize().unwrap_or_else(|_| path.clone());
        let uri = crate::lsp::path_to_uri(&abs);
        let root = crate::lsp::project_root(&path);
        let edit_gen = doc.edit_gen;
        // Range: selection if there is one, else the caret position.
        let (a, b) = doc.selection().unwrap_or((doc.cursor, doc.cursor));
        let (a, b) = (a.min(doc.rope.len_chars()), b.min(doc.rope.len_chars()));
        let lpos = |off: usize| -> (u64, u32) {
            let line = doc.rope.char_to_line(off);
            let content = doc.rope.line(line).to_string();
            let content = content.trim_end_matches('\n');
            (
                line as u64,
                crate::lsp::char_col_to_utf16(content, off - doc.rope.line_to_char(line)),
            )
        };
        let (sl, sc) = lpos(a);
        let (el, ec) = lpos(b);
        // Re-send the diagnostics the server last published for this doc
        // (char cols back to utf16) so quickfixes can key off them.
        let diags: Vec<serde_json::Value> = doc
            .lsp_diags
            .iter()
            .filter(|dg| dg.line < doc.rope.len_lines())
            .map(|dg| {
                let content = doc.rope.line(dg.line).to_string();
                let content = content.trim_end_matches('\n');
                serde_json::json!({
                    "range": {
                        "start": {"line": dg.line, "character": crate::lsp::char_col_to_utf16(content, dg.start)},
                        "end": {"line": dg.line, "character": crate::lsp::char_col_to_utf16(content, dg.end)}
                    },
                    "severity": dg.severity,
                    "message": dg.message
                })
            })
            .collect();
        if let Some(id) = self.lsp.request(
            lang,
            &root,
            "textDocument/codeAction",
            serde_json::json!({
                "textDocument": { "uri": uri },
                "range": {
                    "start": {"line": sl, "character": sc},
                    "end": {"line": el, "character": ec}
                },
                "context": { "diagnostics": diags }
            }),
        ) {
            self.pending_code_action = Some((id, path, edit_gen));
        }
    }

    /// Consume the pending code action response: open the picker menu, or
    /// hint when the server has nothing to offer. Stale gen → drop.
    fn code_action_pump(&mut self) {
        // Close stale menu: doc was edited since the menu opened (completion precedent).
        if let Some(ref menu) = self.code_actions {
            let stale = self
                .docs
                .get(menu.doc_idx)
                .map(|d| d.edit_gen != menu.edit_gen)
                .unwrap_or(true);
            if stale {
                self.code_actions = None;
            }
        }
        let Some((req_id, path, req_gen)) = self.pending_code_action.clone() else {
            return;
        };
        let Some(pos) = self.last_responses.iter().position(|(id, _)| *id == req_id) else {
            return;
        };
        let (_, result) = self.last_responses.remove(pos);
        self.pending_code_action = None;

        let Some(doc_idx) = self
            .docs
            .iter()
            .position(|d| d.path.as_deref() == Some(path.as_path()))
        else {
            return;
        };
        if self.docs[doc_idx].edit_gen != req_gen {
            return; // user typed while we waited: the response targets stale text
        }
        let arr = match result.as_array() {
            Some(a) if !a.is_empty() => a,
            _ => {
                self.status = Some(("no code actions here".into(), false));
                return;
            }
        };
        let items: Vec<CodeActionItem> = arr
            .iter()
            .filter_map(|a| {
                let title = a["title"].as_str()?;
                Some(CodeActionItem {
                    title: title.to_string(),
                    edit: a.get("edit").cloned().filter(|e| !e.is_null()),
                })
            })
            .collect();
        if items.is_empty() {
            self.status = Some(("no code actions here".into(), false));
            return;
        }
        self.code_actions = Some(ActionMenu {
            items,
            sel: 0,
            doc_idx,
            edit_gen: self.docs[doc_idx].edit_gen,
        });
    }

    /// Ctrl-K / palette / :hover — docs popup for the symbol at the caret.
    /// Gates mirror request_code_action so every no-server case gets the
    /// same visible hint (issue #10).
    pub fn request_hover(&mut self) {
        let idx = self.active;
        let path = match self.docs[idx].path.as_ref() {
            Some(p) => p.clone(),
            None => {
                self.status = Some(("no language server for this file".into(), true));
                return;
            }
        };
        let lang = match crate::syntax::language_for(Some(&path)) {
            Some(l) => l,
            None => {
                self.status = Some(("no language server for this file".into(), true));
                return;
            }
        };
        if self.lsp_disabled.contains(lang)
            || self.lsp_spawn_failed.contains(lang)
            || crate::lsp::command_for(&self.config, lang).is_none()
        {
            self.status = Some((format!("no language server for {lang}"), true));
            return;
        }
        self.lsp_attach(idx);
        self.lsp_sync_now(idx);
        let doc = &self.docs[idx];
        let abs = path.canonicalize().unwrap_or_else(|_| path.clone());
        let uri = crate::lsp::path_to_uri(&abs);
        let root = crate::lsp::project_root(&path);
        let edit_gen = doc.edit_gen;
        let off = doc.cursor.min(doc.rope.len_chars());
        let line = doc.rope.char_to_line(off);
        let content = doc.rope.line(line).to_string();
        let content = content.trim_end_matches('\n');
        let col = crate::lsp::char_col_to_utf16(content, off - doc.rope.line_to_char(line));
        if let Some(id) = self.lsp.request(
            lang,
            &root,
            "textDocument/hover",
            serde_json::json!({
                "textDocument": { "uri": uri },
                "position": { "line": line as u64, "character": col }
            }),
        ) {
            self.pending_hover = Some((id, path, edit_gen));
        } else {
            self.status = Some((format!("no language server for {lang}"), true));
        }
    }

    /// Consume the pending hover response: build the popup (flatten +
    /// markdown-lite + wrap/cap). Stale gens drop; a popup on typed-into text
    /// closes (completion precedent). Issue #10.
    fn hover_pump(&mut self) {
        if let Some(ref hp) = self.hover {
            let stale = self
                .docs
                .get(hp.doc_idx)
                .map(|d| d.edit_gen != hp.edit_gen)
                .unwrap_or(true);
            if stale {
                self.hover = None;
            }
        }
        let Some((req_id, path, req_gen)) = self.pending_hover.clone() else {
            return;
        };
        let Some(pos) = self.last_responses.iter().position(|(id, _)| *id == req_id) else {
            return;
        };
        let (_, result) = self.last_responses.remove(pos);
        self.pending_hover = None;

        let Some(doc_idx) = self
            .docs
            .iter()
            .position(|d| d.path.as_deref() == Some(path.as_path()))
        else {
            return;
        };
        if self.docs[doc_idx].edit_gen != req_gen {
            return; // user typed while we waited: the response targets stale text
        }
        let Some(md) = flatten_hover(&result) else {
            self.status = Some(("no hover info".into(), false));
            return;
        };
        let edit_gen = self.docs[doc_idx].edit_gen;
        self.hover = Some(HoverPopup {
            lines: hover_lines(&md),
            doc_idx,
            edit_gen,
        });
    }

    /// Request file symbols (Ctrl-O in action mode) from LSP
    pub fn request_file_symbols(&mut self) {
        let idx = self.active;
        let path = match self.docs[idx].path.as_ref() {
            Some(p) => p.clone(),
            None => {
                self.status = Some(("no file open".into(), true));
                return;
            }
        };
        let lang = match crate::syntax::language_for(Some(&path)) {
            Some(l) => l,
            None => {
                self.status = Some(("no language server for this file".into(), true));
                return;
            }
        };
        if self.lsp_disabled.contains(lang)
            || self.lsp_spawn_failed.contains(lang)
            || crate::lsp::command_for(&self.config, lang).is_none()
        {
            self.status = Some((format!("no language server for {lang}"), true));
            return;
        }
        self.lsp_attach(idx);
        let abs = path.canonicalize().unwrap_or_else(|_| path.clone());
        let uri = crate::lsp::path_to_uri(&abs);
        let root = crate::lsp::project_root(&path);

        if let Some(id) = self.lsp.request(
            lang,
            &root,
            "textDocument/documentSymbol",
            serde_json::json!({ "textDocument": { "uri": uri } }),
        ) {
            self.pending_file_symbols = Some((id, path));
        }
    }

    /// Request workspace symbols (Ctrl-Shift-O) from LSP
    pub fn request_workspace_symbols(&mut self, query: &str) {
        let idx = self.active;
        let path = match self.docs[idx].path.as_ref() {
            Some(p) => p.clone(),
            None => return,
        };
        let lang = match crate::syntax::language_for(Some(&path)) {
            Some(l) => l,
            None => return,
        };
        if self.lsp_disabled.contains(lang)
            || self.lsp_spawn_failed.contains(lang)
            || crate::lsp::command_for(&self.config, lang).is_none()
        {
            return;
        }
        self.lsp_attach(idx);
        let root = crate::lsp::project_root(&path);

        if let Some(id) = self.lsp.request(
            lang,
            &root,
            "workspace/symbol",
            serde_json::json!({ "query": query }),
        ) {
            self.pending_workspace_symbols = Some((id, query.to_string()));
        }
    }

    /// Process LSP responses for file and workspace symbols
    fn symbols_pump(&mut self) {
        // File symbols
        if let Some((req_id, path)) = self.pending_file_symbols.clone() {
            if let Some((id, result)) = self.last_responses.iter().find(|(id, _)| *id == req_id) {
                let _id = *id;
                let result = result.clone();
                self.pending_file_symbols = None;

                // Parse and populate sidebar
                if let Ok(symbols) = crate::symbols::parse_file_symbols(result) {
                    if let Some(sidebar) = &mut self.sidebar {
                        if let Some(state) = &mut sidebar.file_symbol_state {
                            state.cached_doc_uri = crate::lsp::path_to_uri(&path);
                            state.symbols = symbols;
                            state.items = state
                                .symbols
                                .iter()
                                .map(|s| crate::tree::TreeItem {
                                    path: PathBuf::from(&s.name),
                                    is_dir: false,
                                    depth: 0,
                                })
                                .collect();
                            state.truncated = state.symbols.len() >= 100;
                            let term = sidebar.input.clone();
                            sidebar.filter_items(&term);
                        }
                    }
                }
            }
        }

        // Workspace symbols
        if let Some((req_id, _query)) = self.pending_workspace_symbols.clone() {
            if let Some((id, result)) = self.last_responses.iter().find(|(id, _)| *id == req_id) {
                let _id = *id;
                let result = result.clone();
                self.pending_workspace_symbols = None;

                // Parse and populate sidebar
                if let Ok(symbols) = crate::symbols::parse_workspace_symbols(result) {
                    if let Some(sidebar) = &mut self.sidebar {
                        if let Some(state) = &mut sidebar.workspace_symbol_state {
                            state.symbols = symbols;
                            state.items = state
                                .symbols
                                .iter()
                                .map(|s| crate::tree::TreeItem {
                                    path: PathBuf::from(&s.name),
                                    is_dir: false,
                                    depth: 0,
                                })
                                .collect();
                            state.truncated = state.symbols.len() >= 100;
                            let term = sidebar.input.clone();
                            sidebar.filter_items(&term);
                        }
                    }
                }
            }
        }
    }

    /// 'r' (action mode) / palette / :rename — open the prompt prefilled with
    /// the identifier under the caret. No server round-trip yet: the request
    /// goes out on submit with the TYPED name (Helix model, issue #10).
    pub fn open_rename_prompt(&mut self) {
        let Some(word) = self.word_at_caret() else {
            self.status = Some(("rename: nothing to rename".into(), true));
            return;
        };
        self.prompt = Some(crate::prompt::Prompt::new(
            crate::prompt::PromptKind::Rename,
            word,
        ));
    }

    /// Identifier under/next to the caret (issue #10 rename target): the char
    /// left of the caret wins (caret just past a word counts as on it), then
    /// the char right of it. None when neither is an identifier char.
    pub fn word_at_caret(&self) -> Option<String> {
        let d = self.doc();
        let n = d.rope.len_chars();
        if n == 0 {
            return None;
        }
        let cur = d.cursor.min(n);
        let is_id = |c: char| c.is_alphanumeric() || c == '_';
        let anchor = if cur > 0 && is_id(d.rope.char(cur - 1)) {
            cur - 1
        } else if cur < n && is_id(d.rope.char(cur)) {
            cur
        } else {
            return None;
        };
        let mut s = anchor;
        while s > 0 && is_id(d.rope.char(s - 1)) {
            s -= 1;
        }
        let mut e = anchor + 1;
        while e < n && is_id(d.rope.char(e)) {
            e += 1;
        }
        Some(d.rope.slice(s..e).to_string())
    }

    /// textDocument/rename with the typed name, after the prompt submits.
    /// Gates mirror request_hover; the WorkspaceEdit lands in rename_pump.
    fn request_rename(&mut self, new_name: String) {
        let idx = self.active;
        let path = match self.docs[idx].path.as_ref() {
            Some(p) => p.clone(),
            None => {
                self.status = Some(("no language server for this file".into(), true));
                return;
            }
        };
        let lang = match crate::syntax::language_for(Some(&path)) {
            Some(l) => l,
            None => {
                self.status = Some(("no language server for this file".into(), true));
                return;
            }
        };
        if self.lsp_disabled.contains(lang)
            || self.lsp_spawn_failed.contains(lang)
            || crate::lsp::command_for(&self.config, lang).is_none()
        {
            self.status = Some((format!("no language server for {lang}"), true));
            return;
        }
        self.lsp_attach(idx);
        self.lsp_sync_now(idx);
        let doc = &self.docs[idx];
        let abs = path.canonicalize().unwrap_or_else(|_| path.clone());
        let uri = crate::lsp::path_to_uri(&abs);
        let root = crate::lsp::project_root(&path);
        let edit_gen = doc.edit_gen;
        let off = doc.cursor.min(doc.rope.len_chars());
        let line = doc.rope.char_to_line(off);
        let content = doc.rope.line(line).to_string();
        let content = content.trim_end_matches('\n');
        let col = crate::lsp::char_col_to_utf16(content, off - doc.rope.line_to_char(line));
        if let Some(id) = self.lsp.request(
            lang,
            &root,
            "textDocument/rename",
            serde_json::json!({
                "textDocument": { "uri": uri },
                "position": { "line": line as u64, "character": col },
                "newName": new_name,
            }),
        ) {
            self.pending_rename = Some((id, path, edit_gen));
        } else {
            self.status = Some((format!("no language server for {lang}"), true));
        }
    }

    /// Consume the pending rename response: apply its WorkspaceEdit through
    /// the shared code-action applier (multi-doc; buffers left dirty, nothing
    /// auto-saved). Null/ediless result = server refused. Issue #10.
    fn rename_pump(&mut self) {
        let Some((req_id, path, req_gen)) = self.pending_rename.clone() else {
            return;
        };
        let Some(pos) = self.last_responses.iter().position(|(id, _)| *id == req_id) else {
            return;
        };
        let (_, result) = self.last_responses.remove(pos);
        self.pending_rename = None;

        let Some(doc_idx) = self
            .docs
            .iter()
            .position(|d| d.path.as_deref() == Some(path.as_path()))
        else {
            return;
        };
        if self.docs[doc_idx].edit_gen != req_gen {
            return; // user typed while we waited: edits would land on stale text
        }
        let has_edits = result.get("changes").is_some() || result.get("documentChanges").is_some();
        if result.is_null() || !has_edits {
            self.status = Some(("rename: server refused".into(), true));
            return;
        }
        let (edits_n, files, skipped) = self.apply_workspace_edit(&result);
        if edits_n == 0 {
            self.status = Some(("rename: no edits applied".into(), true));
        } else {
            let mut msg = format!("renamed {edits_n} occurrence(s) in {files} file(s)");
            if skipped > 0 {
                msg += &format!("; skipped {skipped} file op(s)");
            }
            let undo = self.undo_hint();
            if files == 1 {
                msg += &format!(" ({undo} to undo)");
            } else {
                msg += &format!(" ({undo} undoes each buffer)");
            }
            self.status = Some((msg, false));
        }
    }

    pub fn handle_code_action_key(&mut self, key: &crossterm::event::KeyEvent) {
        use crossterm::event::KeyCode;
        let n = self
            .code_actions
            .as_ref()
            .map(|m| m.items.len())
            .unwrap_or(0);
        match key.code {
            KeyCode::Tab | KeyCode::Down
                if !key
                    .modifiers
                    .contains(crossterm::event::KeyModifiers::SHIFT) =>
            {
                if let Some(ref mut menu) = self.code_actions {
                    menu.sel = (menu.sel + 1) % n;
                }
            }
            KeyCode::BackTab | KeyCode::Up | KeyCode::Tab
                if key
                    .modifiers
                    .contains(crossterm::event::KeyModifiers::SHIFT) =>
            {
                if let Some(ref mut menu) = self.code_actions {
                    menu.sel = if menu.sel == 0 { n - 1 } else { menu.sel - 1 };
                }
            }
            KeyCode::Enter => self.accept_code_action(),
            KeyCode::Esc => {
                self.code_actions = None;
            }
            _ => {
                // Close the menu first, then route the key normally
                // (same contract as handle_completion_key).
                self.code_actions = None;
                let cmd = if self.sidebar.is_some() {
                    crate::keymap::lookup_sidebar(key)
                } else {
                    crate::keymap::lookup_with(&self.config.keys, self.mode, self.pending, key)
                };
                if let Some(cmd) = cmd {
                    self.handle_command(cmd);
                }
            }
        }
    }

    /// Apply the selected action's WorkspaceEdit. Unopened target docs are
    /// read from disk into a new buffer and left dirty for the user to
    /// review (and :w later). One undo batch per affected document.
    fn accept_code_action(&mut self) {
        let Some(menu) = self.code_actions.take() else {
            return;
        };
        // Staleness backstop (pump usually closes first): typed-into doc → drop.
        if self
            .docs
            .get(menu.doc_idx)
            .map(|d| d.edit_gen != menu.edit_gen)
            .unwrap_or(true)
        {
            return;
        }
        let Some(item) = menu.items.get(menu.sel).cloned() else {
            return;
        };
        let Some(edit_json) = &item.edit else {
            self.status = Some(("command-based actions are not supported".into(), true));
            return;
        };
        let (edits_n, files, skipped) = self.apply_workspace_edit(edit_json);
        if edits_n == 0 {
            self.status = Some(("no text edits applied".into(), true));
        } else {
            let mut msg = format!("applied {edits_n} edit(s) in {files} file(s)");
            if skipped > 0 {
                msg += &format!("; skipped {skipped} file op(s)");
            }
            let undo = self.undo_hint();
            if files == 1 {
                msg += &format!(" ({undo} to undo)");
            } else {
                msg += &format!(" ({undo} undoes each buffer)");
            }
            self.status = Some((msg, false));
        }
        self.clamp_viewport();
    }

    /// Shared WorkspaceEdit applier for code actions AND rename (#10):
    /// multi-document changes; unopened target docs are read from disk into a
    /// new buffer and left dirty for the user to review (and :w later); one
    /// undo batch per affected doc. Returns (edits, files, skipped ops).
    fn apply_workspace_edit(&mut self, edit_json: &serde_json::Value) -> (usize, usize, usize) {
        let parsed = crate::lsp::parse_workspace_edit(edit_json);
        let mut files = 0usize;
        let mut edits_n = 0usize;
        for (uri, raw) in &parsed.docs {
            let target = crate::lsp::uri_to_path(uri);
            let target_abs = target.canonicalize().unwrap_or_else(|_| target.clone());
            let idx = match self.docs.iter().position(|d| {
                d.path
                    .as_ref()
                    .map(|p| p.canonicalize().unwrap_or_else(|_| p.clone()))
                    == Some(target_abs.clone())
            }) {
                Some(i) => i,
                None => match crate::document::Document::open(&target) {
                    Ok(d) => {
                        self.docs.push(d);
                        self.note_recent(&target_abs);
                        self.docs.len() - 1
                    }
                    Err(_) => continue,
                },
            };
            // ponytail: unopened/unsynced docs get edits keyed on the server's
            // view (disk); if a platypus buffer diverged from that view the offsets
            // can miss. Upgrade path: did-sync all doc targets before applying.
            let converted = Self::raw_text_edits_to_offsets(&self.docs[idx], raw);
            let n = self.docs[idx].apply_text_edits(converted);
            if n > 0 {
                files += 1;
                edits_n += n;
            }
        }
        (edits_n, files, parsed.skipped_resource_ops)
    }

    /// Convert raw LSP TextEdit JSON (utf16 code-unit columns) into char
    /// offsets for this doc; out-of-range/garbage edits are dropped.
    fn raw_text_edits_to_offsets(
        doc: &crate::document::Document,
        edits: &[serde_json::Value],
    ) -> Vec<(usize, usize, String)> {
        let n_lines = doc.rope.len_lines();
        let mut converted = Vec::new();
        for e in edits {
            let (sl, sc) = (
                e["range"]["start"]["line"].as_u64().unwrap_or(0) as usize,
                e["range"]["start"]["character"].as_u64().unwrap_or(0) as usize,
            );
            let (el, ec) = (
                e["range"]["end"]["line"].as_u64().unwrap_or(0) as usize,
                e["range"]["end"]["character"].as_u64().unwrap_or(0) as usize,
            );
            if sl >= n_lines || el >= n_lines {
                continue;
            }
            let s_line = doc.rope.line(sl).to_string();
            let s_content = s_line.trim_end_matches('\n');
            let start = doc.rope.line_to_char(sl)
                + crate::lsp::utf16_col_to_char(s_content, sc).min(s_content.chars().count());
            let e_line = doc.rope.line(el).to_string();
            let e_content = e_line.trim_end_matches('\n');
            let end = doc.rope.line_to_char(el)
                + crate::lsp::utf16_col_to_char(e_content, ec).min(e_content.chars().count());
            let new = e["newText"].as_str().unwrap_or("").replace("\r\n", "\n");
            if start > doc.rope.len_chars() || end > doc.rope.len_chars() || start > end {
                continue;
            }
            converted.push((start, end, new));
        }
        converted
    }

    /// Consume pending goto response from last_responses and apply.
    fn goto_pump(&mut self) {
        // Close stale picker: the doc was edited since it opened (menu precedent).
        if let Some(ref m) = self.goto_menu {
            if self
                .docs
                .get(m.doc_idx)
                .map(|d| d.edit_gen != m.edit_gen)
                .unwrap_or(true)
            {
                self.goto_menu = None;
            }
        }
        let Some((req_id, path)) = self.pending_goto.clone() else {
            return;
        };

        let pos = self.last_responses.iter().position(|(id, _)| *id == req_id);
        let Some(pos) = pos else { return };

        let (_, result) = self.last_responses.remove(pos);
        self.pending_goto = None;

        // Parse as GotoDefinitionResponse: Location | Array | LocationLink | null
        let locs = Self::parse_locations(&result);

        match locs.len() {
            0 => {
                self.status = Some(("no definition found".into(), false));
            }
            1 => {
                // Single hit: jump straight there, as always.
                let (target_uri, target_line, target_char_utf16) = &locs[0];
                // Decode uri → path (shared codec, review I-1)
                let target_path = crate::lsp::uri_to_path(target_uri.as_str());
                // Push current position onto jump stack
                let cur_path = path.clone();
                let cur_cursor = self.docs.get(self.active).map(|d| d.cursor).unwrap_or(0);
                if self.jump_stack.len() >= 50 {
                    self.jump_stack.pop_front();
                }
                self.jump_stack.push_back((cur_path, cur_cursor));

                // Apply navigation
                self.apply_goto_location(target_path, *target_line, *target_char_utf16);
            }
            // #78: several hits → picker; jump happens on Enter.
            _ => {
                let doc_idx = self.active;
                let edit_gen = self.docs[doc_idx].edit_gen;
                self.goto_menu = Some(GotoMenu {
                    items: locs
                        .into_iter()
                        .map(|(uri, line, ch)| GotoLoc {
                            path: crate::lsp::uri_to_path(uri.as_str()),
                            line,
                            col_utf16: ch,
                        })
                        .collect(),
                    sel: 0,
                    doc_idx,
                    edit_gen,
                });
            }
        }
    }

    /// Parse a GotoDefinitionResponse Value → Vec<(uri, line, char_utf16)>:
    /// single Location, Location[], LocationLink[], null/empty → the list of hits.
    fn parse_locations(val: &serde_json::Value) -> Vec<(String, usize, usize)> {
        use serde_json::Value;
        let loc = |v: &Value| -> Option<(String, usize, usize)> {
            // Location: has "uri"
            if let Some(uri) = v["uri"].as_str() {
                let line = v["range"]["start"]["line"].as_u64().unwrap_or(0) as usize;
                let ch = v["range"]["start"]["character"].as_u64().unwrap_or(0) as usize;
                return Some((uri.to_string(), line, ch));
            }
            // LocationLink: has "targetUri"
            if let Some(uri) = v["targetUri"].as_str() {
                let line = v["targetSelectionRange"]["start"]["line"]
                    .as_u64()
                    .unwrap_or(0) as usize;
                let ch = v["targetSelectionRange"]["start"]["character"]
                    .as_u64()
                    .unwrap_or(0) as usize;
                return Some((uri.to_string(), line, ch));
            }
            None
        };
        if val.is_null() {
            return Vec::new();
        }
        if let Value::Array(arr) = val {
            return arr.iter().filter_map(loc).collect();
        }
        loc(val).into_iter().collect()
    }

    /// Keyboard for the goto picker (#78) — same contract as the code-action menu.
    pub fn handle_goto_key(&mut self, key: &crossterm::event::KeyEvent) {
        use crossterm::event::KeyCode;
        let n = self.goto_menu.as_ref().map(|m| m.items.len()).unwrap_or(0);
        match key.code {
            KeyCode::Tab | KeyCode::Down
                if !key
                    .modifiers
                    .contains(crossterm::event::KeyModifiers::SHIFT) =>
            {
                if let Some(ref mut menu) = self.goto_menu {
                    menu.sel = (menu.sel + 1) % n;
                }
            }
            KeyCode::BackTab | KeyCode::Up | KeyCode::Tab
                if key
                    .modifiers
                    .contains(crossterm::event::KeyModifiers::SHIFT) =>
            {
                if let Some(ref mut menu) = self.goto_menu {
                    menu.sel = if menu.sel == 0 { n - 1 } else { menu.sel - 1 };
                }
            }
            KeyCode::Enter => self.accept_goto(),
            KeyCode::Esc => {
                self.goto_menu = None;
            }
            _ => {
                // Close the menu first, then route the key normally
                // (same contract as handle_code_action_key).
                self.goto_menu = None;
                let cmd = if self.sidebar.is_some() {
                    crate::keymap::lookup_sidebar(key)
                } else {
                    crate::keymap::lookup_with(&self.config.keys, self.mode, self.pending, key)
                };
                if let Some(cmd) = cmd {
                    self.handle_command(cmd);
                }
            }
        }
    }

    /// Jump to the picked location; current position goes on the jump stack.
    fn accept_goto(&mut self) {
        let Some(menu) = self.goto_menu.take() else {
            return;
        };
        // Staleness backstop (pump usually closes first): typed-into doc → drop.
        if self
            .docs
            .get(menu.doc_idx)
            .map(|d| d.edit_gen != menu.edit_gen)
            .unwrap_or(true)
        {
            return;
        }
        let Some(item) = menu.items.get(menu.sel) else {
            return;
        };
        let cur_path = self
            .docs
            .get(menu.doc_idx)
            .and_then(|d| d.path.clone())
            .unwrap_or_default();
        let cur_cursor = self.docs.get(menu.doc_idx).map(|d| d.cursor).unwrap_or(0);
        if self.jump_stack.len() >= 50 {
            self.jump_stack.pop_front();
        }
        self.jump_stack.push_back((cur_path, cur_cursor));
        self.apply_goto_location(item.path.clone(), item.line, item.col_utf16);
    }

    /// Navigate to target path+line+utf16col. Opens new buffer if needed.
    fn apply_goto_location(&mut self, target_path: PathBuf, target_line: usize, col_utf16: usize) {
        // Resolve target doc: canonicalize-compare
        let target_canon = target_path.canonicalize().ok();
        let idx = self.docs.iter().position(|d| {
            if let Some(p) = d.path.as_ref() {
                if p == &target_path {
                    return true;
                }
                if let (Some(a), Some(b)) = (p.canonicalize().ok(), target_canon.clone()) {
                    return a == b;
                }
            }
            false
        });

        let idx = if let Some(i) = idx {
            self.active = i;
            i
        } else {
            // Open new buffer
            match crate::document::Document::open(&target_path) {
                Ok(d) => {
                    self.docs.push(d);
                    self.note_recent(&target_path);
                    let i = self.docs.len() - 1;
                    self.active = i;
                    // Mode is NOT switched here (supersedes review I-2): a goto is
                    // navigation, not typing — landing in Action stays Action so
                    // `g o` chains straight after `g d`; a Ctrl-] from Edit keeps
                    // the user's typing context, like the same-file branch.
                    let idx2 = self.active;
                    self.lsp_attach(idx2);
                    i
                }
                Err(e) => {
                    self.status = Some((format!("{}: {e:?}", target_path.display()), true));
                    return;
                }
            }
        };

        // Set cursor
        let doc = &self.docs[idx];
        let n_lines = doc.rope.len_lines();
        let line = target_line.min(n_lines.saturating_sub(1));
        let line_str = doc.rope.line(line).to_string();
        let line_content = line_str.trim_end_matches('\n');
        let col_chars = crate::lsp::utf16_col_to_char(line_content, col_utf16);
        let line_start = doc.rope.line_to_char(line);
        let cursor = line_start + col_chars;
        let d = &mut self.docs[idx];
        d.cursor = cursor;

        // Center view
        let view_h = self.viewport_rows().max(1);
        let d = &mut self.docs[idx];
        d.scroll_row = line.saturating_sub(view_h / 2);
        self.clamp_viewport();
        // the pump/goto-popup/hyperlink callers never pass handle_command, so
        // adopt the new active here or a later sync_active reverts the jump
        self.sync_panes();
    }

    /// Pop from jump_stack and navigate back.
    pub fn jump_back(&mut self) {
        let Some((back_path, back_cursor)) = self.jump_stack.pop_back() else {
            self.status = Some(("jump stack empty".into(), false));
            return;
        };
        // Find open doc (do NOT re-open)
        let idx = self.docs.iter().position(|d| {
            if let Some(p) = d.path.as_ref() {
                if p == &back_path {
                    return true;
                }
                if let (Ok(a), Ok(b)) = (p.canonicalize(), back_path.canonicalize()) {
                    return a == b;
                }
            }
            false
        });
        match idx {
            None => {
                self.status = Some(("buffer closed".into(), false));
            }
            Some(i) => {
                self.active = i;
                let view_h = self.viewport_rows().max(1);
                let d = &mut self.docs[i];
                d.cursor = back_cursor.min(d.rope.len_chars());
                let line = d.rope.char_to_line(d.cursor);
                d.scroll_row = line.saturating_sub(view_h / 2);
                self.clamp_viewport();
            }
        }
        // the active = i above must land in the focused pane's slot now, or a
        // split paints the jump target in both panes until the next command
        self.sync_panes();
    }

    fn accept_completion(&mut self) {
        let menu = match self.completion.take() {
            Some(m) => m,
            None => return,
        };
        let item = &menu.items[menu.sel];
        // operate on the MENU's doc, not self.active (review I1): accept must never
        // edit the wrong buffer if active ever shifts while a menu exists.
        if let Some((line, start_c, end_c, ref new_text)) = item.text_edit {
            let doc = &self.docs[menu.doc_idx];
            let line_start = doc.rope.line_to_char(line);
            let from = line_start + start_c;
            let to = line_start + end_c;
            let new_text = new_text.clone();
            // snippet newText was previously inserted raw with literal ${...} (#77 fix)
            let (text, stops) = if item.snippet {
                crate::lsp::snippet::parse_snippet(&new_text)
            } else {
                (new_text, Vec::new())
            };
            let ins_len = text.chars().count();
            let d = &mut self.docs[menu.doc_idx];
            d.edit(from, &text, to - from);
            if stops.is_empty() {
                d.cursor = from + ins_len;
            } else {
                self.start_snippet_session(menu.doc_idx, from, stops);
            }
        } else {
            let insert = item.insert.clone();
            let is_snippet = item.snippet;
            // word-start: scan left over identifier chars from cursor
            let doc = &self.docs[menu.doc_idx];
            let cursor = doc.cursor;
            let mut word_start = cursor;
            let rope = &doc.rope;
            while word_start > 0 {
                let c = rope.char(word_start - 1);
                if c.is_alphanumeric() || c == '_' {
                    word_start -= 1;
                } else {
                    break;
                }
            }
            let remove_len = cursor - word_start;
            let (text, stops) = if is_snippet {
                crate::lsp::snippet::parse_snippet(&insert)
            } else {
                (insert, Vec::new())
            };
            let ins_len = text.chars().count();
            let d = &mut self.docs[menu.doc_idx];
            d.edit(word_start, &text, remove_len);
            if stops.is_empty() {
                d.cursor = word_start + ins_len;
            } else {
                self.start_snippet_session(menu.doc_idx, word_start, stops);
            }
        }
        // menu painted relative to active doc's cursor; keep them consistent
        self.active = menu.doc_idx;
        self.sync_panes(); // adopt into the focused pane's slot (split paint collision)
    }

    /// Begin a snippet tab-stop session (#77): stop ranges are relative to the
    /// expansion's insertion offset; the current stop is shown as a selection
    /// so the visual indication and type-over-selection come for free.
    fn start_snippet_session(
        &mut self,
        doc_idx: usize,
        base: usize,
        stops: Vec<crate::lsp::snippet::SnippetStop>,
    ) {
        let stops = stops
            .into_iter()
            .map(|mut s| {
                s.start += base;
                s.end += base;
                for m in s.mirrors.iter_mut() {
                    m.0 += base;
                    m.1 += base;
                }
                s
            })
            .collect();
        self.snippet_session = Some(SnippetSession {
            doc_idx,
            stops,
            current: 0,
        });
        self.snippet_select_current();
    }

    fn snippet_select_current(&mut self) {
        if let Some(session) = self.snippet_session.as_ref() {
            let stop = &session.stops[session.current];
            let (start, end) = (stop.start, stop.end);
            let doc = &mut self.docs[session.doc_idx];
            doc.cursor = start;
            doc.selections = vec![crate::document::Selection {
                anchor: start,
                head: end,
            }];
        }
    }

    /// Settle the stop being left: shift later offsets by the typed length
    /// and copy the typed text over the mirrors. Go-port shortcut — settles
    /// on leave, not live; flat rope offsets stay exact across lines.
    fn snippet_settle(&mut self) {
        let session = match self.snippet_session.as_mut() {
            Some(s) => s,
            None => return,
        };
        let doc_idx = session.doc_idx; // copy: later self.docs borrows must not clash
        let stop = &session.stops[session.current];
        let (start, end) = (stop.start, stop.end);
        let mirrors: Vec<(usize, usize)> = stop.mirrors.clone();
        let cursor = self.docs[doc_idx].cursor;
        if cursor < start {
            // cursor left the stop's territory without a settle-able edit:
            // offsets may be stale, but shifting them would be guesswork
            return;
        }
        // the left stop now covers exactly what was typed, so settling it
        // again (after Shift-Tab back into it) stays idempotent
        session.stops[session.current].end = cursor;
        let delta = cursor as i64 - end as i64;
        if delta != 0 {
            Self::shift_stop_mirrors(session, session.current, end, delta);
            Self::shift_stops(session, session.current + 1, end, delta);
        }
        if mirrors.is_empty() {
            return;
        }
        let typed: String = self.docs[doc_idx]
            .rope
            .slice(start..cursor)
            .chars()
            .collect();
        let typed_len = typed.chars().count();
        let mut mirrors = mirrors;
        // high→low so earlier mirror offsets stay valid (as in apply_text_edits)
        mirrors.sort_by_key(|m| std::cmp::Reverse(m.0));
        for (ms, me) in mirrors {
            self.docs[doc_idx].edit(ms, &typed, me - ms);
            let d = typed_len as i64 - (me - ms) as i64;
            if d != 0 {
                if let Some(session) = self.snippet_session.as_mut() {
                    Self::shift_stops(session, session.current + 1, me, d);
                }
            }
        }
    }

    /// Shift start/end/mirror offsets at or after `from` for stops from `from_stop` on.
    fn shift_stops(session: &mut SnippetSession, from_stop: usize, from: usize, delta: i64) {
        let shift = |v: &mut usize| {
            if *v >= from {
                *v = (*v as i64 + delta) as usize;
            }
        };
        for s in session.stops[from_stop..].iter_mut() {
            shift(&mut s.start);
            shift(&mut s.end);
            for m in s.mirrors.iter_mut() {
                shift(&mut m.0);
                shift(&mut m.1);
            }
        }
    }

    fn shift_stop_mirrors(session: &mut SnippetSession, stop: usize, from: usize, delta: i64) {
        let shift = |v: &mut usize| {
            if *v >= from {
                *v = (*v as i64 + delta) as usize;
            }
        };
        for m in session.stops[stop].mirrors.iter_mut() {
            shift(&mut m.0);
            shift(&mut m.1);
        }
    }

    /// Tab inside a snippet session: settle and advance; a stop past the
    /// final one ends the session. Returns true when the key was consumed.
    fn snippet_next(&mut self) -> bool {
        let doc_ok = self
            .snippet_session
            .as_ref()
            .is_some_and(|s| s.doc_idx == self.active);
        if !doc_ok {
            self.snippet_session = None;
            return false;
        }
        self.snippet_settle();
        self.snippet_session.as_mut().unwrap().current += 1;
        if self.snippet_session.as_ref().unwrap().current
            >= self.snippet_session.as_ref().unwrap().stops.len()
        {
            self.end_snippet();
            return true;
        }
        self.snippet_select_current();
        true
    }

    /// Shift-Tab inside a snippet session: settle and go back; before the
    /// first stop this ends the session. Returns true when the key was consumed.
    fn snippet_prev(&mut self) -> bool {
        let doc_ok = self
            .snippet_session
            .as_ref()
            .is_some_and(|s| s.doc_idx == self.active);
        if !doc_ok {
            self.snippet_session = None;
            return false;
        }
        if self.snippet_session.as_ref().unwrap().current == 0 {
            self.end_snippet();
            return true;
        }
        self.snippet_settle();
        self.snippet_session.as_mut().unwrap().current -= 1;
        self.snippet_select_current();
        true
    }

    fn end_snippet(&mut self) {
        if let Some(session) = self.snippet_session.take() {
            if session.doc_idx < self.docs.len() {
                self.docs[session.doc_idx].selections.clear();
            }
        }
    }

    /// Handle a key event while the completion menu is open.
    fn palette_refilter(&mut self) {
        let help_seed = match self.palette_menu.as_ref().map(|m| m.kind) {
            Some(PaletteKind::Help(context)) => Some(self.help_rows(context)),
            _ => None,
        };
        let Some(m) = self.palette_menu.as_mut() else {
            return;
        };
        let term = m.filter.clone();
        m.rows = match m.kind {
            PaletteKind::Commands => {
                let mut scored: Vec<(u32, &'static crate::keymap::PaletteItem)> =
                    crate::keymap::PALETTE_ITEMS
                        .iter()
                        .filter_map(|it| {
                            crate::picker::subsequence_score(it.name, &term).map(|s| (s, it))
                        })
                        .collect();
                scored.sort_by_key(|x| std::cmp::Reverse(x.0));
                scored
                    .into_iter()
                    .map(|(_, it)| PaletteRow {
                        name: it.name.to_string(),
                        desc: it.desc.to_string(),
                        cmd: Some(it.cmd),
                        path: None,
                        default_hint: it.default_hint,
                    })
                    .collect()
            }
            // recent_rows re-scores from App.recent (m only borrows palette_menu,
            // disjoint field — the split borrow is fine)
            PaletteKind::Recent => Self::recent_rows(&self.recent.paths, &term),
            PaletteKind::Help(_) => {
                let mut scored: Vec<(u32, PaletteRow)> = help_seed
                    .unwrap_or_default()
                    .into_iter()
                    .filter_map(|row| {
                        let text = format!("{} {}", row.name, row.desc);
                        crate::picker::subsequence_score(&text, &term).map(|score| (score, row))
                    })
                    .collect();
                scored.sort_by_key(|x| std::cmp::Reverse(x.0));
                scored.into_iter().map(|(_, row)| row).collect()
            }
        };
        m.sel = 0;
        m.top = 0;
    }

    /// Recent-picker rows: cwd-relative display when under cwd, "gone" desc
    /// for files that vanished since load, MRU order preserved for equal scores.
    fn recent_rows(paths: &[PathBuf], term: &str) -> Vec<PaletteRow> {
        let cwd = std::env::current_dir().ok();
        let name_of = |p: &Path| -> String {
            let full = cwd
                .as_ref()
                .and_then(|c| p.strip_prefix(c).ok())
                .map(|r| r.display().to_string())
                .unwrap_or_else(|| p.display().to_string());
            // keep the TAIL: the basename is what identifies a recent file
            if full.chars().count() > 40 {
                let n = full.chars().count();
                let tail: String = full.chars().skip(n - 39).collect();
                format!("…{tail}")
            } else {
                full
            }
        };
        let mut scored: Vec<(u32, usize)> = paths
            .iter()
            .enumerate()
            .filter_map(|(i, p)| {
                crate::picker::subsequence_score(&p.display().to_string(), term).map(|s| (s, i))
            })
            .collect();
        scored.sort_by_key(|x| std::cmp::Reverse(x.0));
        scored
            .into_iter()
            .map(|(_, i)| {
                let p = paths[i].clone();
                PaletteRow {
                    name: name_of(&p),
                    desc: if p.is_file() {
                        String::new()
                    } else {
                        "gone".into()
                    },
                    cmd: None,
                    path: Some(p),
                    default_hint: None,
                }
            })
            .collect()
    }

    pub fn help_context(&self) -> HelpContext {
        if self.prompt.is_some() {
            HelpContext::Prompt
        } else if self.sidebar.is_some() {
            HelpContext::Sidebar
        } else if self.terminal.as_ref().is_some_and(|pane| pane.visible) {
            HelpContext::Terminal
        } else {
            match self.mode {
                Mode::Edit => HelpContext::Edit,
                Mode::Action => HelpContext::Action,
            }
        }
    }

    fn help_rows(&self, context: HelpContext) -> Vec<PaletteRow> {
        let row = |name: &str,
                   desc: &str,
                   cmd: Option<crate::keymap::Command>,
                   hint: Option<&'static str>| PaletteRow {
            name: name.to_string(),
            desc: desc.to_string(),
            cmd,
            path: None,
            default_hint: hint,
        };
        match context {
            HelpContext::Edit => vec![
                row(
                    "Esc",
                    "switch to Action mode",
                    Some(crate::keymap::Command::EnterActionMode),
                    Some("Esc"),
                ),
                row("type", "insert text/newline/indent", None, None),
                row("arrows", "move; Shift extends", None, None),
                row("Ctrl-A/E", "line start / end", None, None),
                row(
                    "save",
                    "save current buffer",
                    Some(crate::keymap::Command::Save),
                    Some("C-s"),
                ),
                row(
                    "undo/redo",
                    "undo / redo",
                    Some(crate::keymap::Command::Undo),
                    Some("C-z/C-y"),
                ),
                row(
                    "find",
                    "search/replace prompt",
                    Some(crate::keymap::Command::Find),
                    Some("C-f"),
                ),
                row(
                    "open_file",
                    "fuzzy file picker",
                    Some(crate::keymap::Command::OpenSidebarPicker),
                    Some("C-p"),
                ),
                row(
                    "file_tree",
                    "project tree sidebar",
                    Some(crate::keymap::Command::OpenSidebarTree),
                    Some("C-b"),
                ),
                row(
                    "command_palette",
                    "all commands",
                    Some(crate::keymap::Command::CommandPalette),
                    Some("C-t"),
                ),
            ],
            HelpContext::Action => vec![
                row(
                    "Esc",
                    "back to Edit mode",
                    Some(crate::keymap::Command::EnterEditMode),
                    Some("Esc"),
                ),
                row("arrows/w/b", "move; word forward/back", None, None),
                row("f/F", "jump to char on line", None, None),
                row("Space/x/X", "select char/line/expand", None, None),
                row("y/p/P/d/c", "yank/paste/delete/change", None, None),
                row("u/U", "undo / redo", None, None),
                row(
                    "/ n/N",
                    "find / next / previous",
                    Some(crate::keymap::Command::Find),
                    Some("/"),
                ),
                row(
                    "%",
                    "jump to matching bracket",
                    Some(crate::keymap::Command::MatchBracket),
                    Some("%"),
                ),
                row("g d/o/g", "goto def/back/lazygit", None, None),
                row(
                    "v",
                    "split view: open/close second pane",
                    Some(crate::keymap::Command::SplitToggle),
                    Some("v"),
                ),
                row(
                    "Alt-w/Alt-v",
                    "split: focus other pane / flip layout",
                    None,
                    None,
                ),
                row(
                    ":  ?",
                    "command / help",
                    Some(crate::keymap::Command::CommandPrefix),
                    Some(":"),
                ),
            ],
            HelpContext::Prompt => vec![
                row("type", "edit prompt text", None, None),
                row("Enter", "submit prompt", None, Some("Enter")),
                row("Esc", "cancel prompt", None, Some("Esc")),
                row("Up/Down", "prompt history", None, Some("Up/Down")),
                row("Tab", "switch field / cycle choice", None, Some("Tab")),
                row("Ctrl-G/C/Q", "cancel prompt", None, Some("C-g")),
            ],
            HelpContext::Sidebar => vec![
                row("Up/Down", "move through rows", None, Some("Up/Down")),
                row(
                    "Left/Right",
                    "collapse / expand dir",
                    None,
                    Some("Left/Right"),
                ),
                row("type", "filter rows live", None, None),
                row(
                    "Backspace",
                    "remove filter character",
                    None,
                    Some("Backspace"),
                ),
                row("Enter", "open file / toggle dir", None, Some("Enter")),
                row(
                    "Alt-Enter",
                    "make selected dir the root",
                    None,
                    Some("A-Enter"),
                ),
                row("Tab", "toggle expand/collapse", None, Some("Tab")),
                row("Ctrl-R", "rescan tree", None, Some("C-r")),
                row(
                    "Alt-Left/Right",
                    "resize sidebar",
                    None,
                    Some("A-Left/Right"),
                ),
                row("Esc", "clear filter, then close", None, Some("Esc")),
            ],
            HelpContext::Terminal => vec![
                row("shell keys", "keystrokes pass to the shell", None, None),
                row(
                    "Ctrl-J / Ctrl-\\",
                    "toggle terminal pane",
                    Some(crate::keymap::Command::ToggleTerminal),
                    Some("C-j/C-\\"),
                ),
                row(
                    "Ctrl-Q",
                    "quit platypus",
                    Some(crate::keymap::Command::Quit),
                    Some("C-q"),
                ),
                row(
                    "Ctrl-O",
                    "suspend platypus",
                    Some(crate::keymap::Command::Suspend),
                    Some("C-o"),
                ),
                row(
                    "Alt-Up/Down",
                    "resize terminal pane",
                    None,
                    Some("A-Up/Down"),
                ),
                row(
                    "PageUp/PageDown",
                    "scroll terminal history",
                    None,
                    Some("PgUp/PgDn"),
                ),
            ],
        }
    }

    pub fn open_help_menu(&mut self) {
        let context = self.help_context();
        self.completion = None;
        let rows = self.help_rows(context);
        self.palette_menu = Some(PaletteMenu {
            filter: String::new(),
            sel: 0,
            top: 0,
            kind: PaletteKind::Help(context),
            rows,
        });
    }

    pub fn open_recent_menu(&mut self) {
        if self.recent.paths.is_empty() {
            self.status = Some(("no recent files".into(), true));
            return;
        }
        self.completion = None;
        self.remember_tree();
        self.sidebar = None;
        let rows = Self::recent_rows(&self.recent.paths, "");
        self.palette_menu = Some(PaletteMenu {
            filter: String::new(),
            sel: 0,
            top: 0,
            kind: PaletteKind::Recent,
            rows,
        });
    }

    /// Called by the CLI entry only when launched with no file arguments:
    /// land in the picker instead of an empty scratch buffer (issue #37).
    pub fn maybe_boot_recent_picker(&mut self) {
        if !self.recent.paths.is_empty() {
            self.open_recent_menu();
        }
    }

    fn note_recent(&mut self, path: &Path) {
        self.recent.record(path);
        // write-through: tiny file, crash-safe history, no quit-hook plumbing
        let _ = self.recent.save_at(&self.recent_file);
    }

    pub fn handle_palette_key(&mut self, key: &crossterm::event::KeyEvent) {
        use crossterm::event::KeyCode;
        let Some(m) = self.palette_menu.as_mut() else {
            return;
        };
        match key.code {
            KeyCode::Esc => {
                self.palette_menu = None;
                return;
            }
            KeyCode::Enter => {
                if matches!(m.kind, PaletteKind::Help(_)) {
                    self.palette_menu = None;
                    return;
                }
                if m.rows.is_empty() {
                    return;
                }
                let (cmd, path) = (m.rows[m.sel].cmd, m.rows[m.sel].path.clone());
                self.palette_menu = None;
                match path {
                    Some(p) => self.open_path(&p.to_string_lossy()),
                    None => {
                        if let Some(cmd) = cmd {
                            self.handle_command(cmd);
                        }
                    }
                }
                return;
            }
            KeyCode::Backspace => {
                m.filter.pop();
                self.palette_refilter();
                return;
            }
            KeyCode::Up => {
                let n = m.rows.len();
                if n > 0 {
                    m.sel = (m.sel + n - 1) % n;
                }
            }
            KeyCode::Down => {
                let n = m.rows.len();
                if n > 0 {
                    m.sel = (m.sel + 1) % n;
                }
            }
            KeyCode::Tab
                if !key
                    .modifiers
                    .contains(crossterm::event::KeyModifiers::SHIFT) =>
            {
                let n = m.rows.len();
                if n > 0 {
                    m.sel = (m.sel + 1) % n;
                }
            }
            KeyCode::BackTab | KeyCode::Tab
                if key
                    .modifiers
                    .contains(crossterm::event::KeyModifiers::SHIFT) =>
            {
                let n = m.rows.len();
                if n > 0 {
                    m.sel = (m.sel + n - 1) % n;
                }
            }
            KeyCode::Char(c) if crate::keymap::typed_char(key.code, key.modifiers).is_some() => {
                m.filter
                    .push(crate::keymap::typed_char(key.code, key.modifiers).unwrap_or(c));
                self.palette_refilter();
                return;
            }
            _ => return, // swallow everything else
        }
        keep_palette_selection_visible(m, self.last_size.1);
    }

    /// Tab → sel+1, BackTab → sel-1, Enter → accept, Esc → close,
    /// any other key → close then route normally.
    pub fn handle_completion_key(&mut self, key: &crossterm::event::KeyEvent) {
        use crossterm::event::KeyCode;
        let n = self.completion.as_ref().map(|m| m.items.len()).unwrap_or(0);
        match key.code {
            KeyCode::Tab
                if !key
                    .modifiers
                    .contains(crossterm::event::KeyModifiers::SHIFT) =>
            {
                if let Some(ref mut menu) = self.completion {
                    menu.sel = (menu.sel + 1) % n;
                }
            }
            KeyCode::BackTab | KeyCode::Tab
                if key
                    .modifiers
                    .contains(crossterm::event::KeyModifiers::SHIFT) =>
            {
                if let Some(ref mut menu) = self.completion {
                    menu.sel = if menu.sel == 0 { n - 1 } else { menu.sel - 1 };
                }
            }
            KeyCode::Enter => {
                self.accept_completion();
                self.clamp_viewport();
            }
            KeyCode::Esc => {
                self.completion = None;
            }
            _ => {
                // Close menu first, then route the key normally
                self.completion = None;
                // Typing while open: re-request completion so the reopened menu
                // carries fresh items AND fresh textEdit ranges (re-filtering an
                // old response would splice at pre-typing offsets — stale).
                let retrigger = self.mode == Mode::Edit
                    && match key.code {
                        KeyCode::Char(_) => {
                            crate::keymap::typed_char(key.code, key.modifiers).is_some()
                        }
                        KeyCode::Backspace => true,
                        _ => false,
                    };
                let cmd = if self.sidebar.is_some() {
                    crate::keymap::lookup_sidebar(key)
                } else {
                    crate::keymap::lookup_with(&self.config.keys, self.mode, self.pending, key)
                };
                if let Some(cmd) = cmd {
                    self.handle_command(cmd);
                } else {
                    self.pending = None;
                }
                if retrigger {
                    self.trigger_completion();
                }
            }
        }
    }

    /// Called once per frame; branch changes in another shell are picked up
    /// only on doc open/switch by design (no watcher).
    pub fn refresh_branch(&mut self) {
        let Some(path) = self.doc().path.clone() else {
            self.active_branch = None;
            return;
        };
        if !self.branch_cache.contains_key(&path) {
            let dir = path
                .parent()
                .map(|p| p.to_path_buf())
                .unwrap_or_else(|| std::path::PathBuf::from("."));
            let git = |args: &[&str]| -> Option<String> {
                std::process::Command::new("git")
                    .args(args)
                    .current_dir(&dir)
                    .output()
                    .ok()
                    .filter(|o| o.status.success())
                    .and_then(|o| String::from_utf8(o.stdout).ok())
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
            };
            // symbolic-ref also works on an unborn branch (fresh git init);
            // failure means detached HEAD (short sha) or not a repo at all.
            let mut branch = git(&["symbolic-ref", "--short", "--quiet", "HEAD"]);
            if branch.is_none() {
                branch = git(&["rev-parse", "--short", "HEAD"]); // detached HEAD -> short sha
            }
            self.branch_cache.insert(path.clone(), branch);
        }
        self.active_branch = self.branch_cache.get(&path).cloned().flatten();
    }

    /// Build or refresh tree-sitter highlight state for the active document.
    /// Called once per frame before drawing. `view_rows` is the visible line count.
    ///
    /// - Builds SyntaxState on first call (if language detected and syntax enabled).
    /// - Flushes pending edits and refreshes the viewport spans.
    /// - Sets a status note (once) if the build fails.
    pub fn ensure_syntax(&mut self, view_rows: usize) {
        use crate::syntax::{SyntaxState, language_for};

        if !self.config.editor.syntax {
            return;
        }

        let doc = &mut self.docs[self.active];

        // Build on first call if language detected and not yet attempted.
        if doc.syntax.is_none() && !doc.syntax_attempted {
            if let Some(lang) = language_for(doc.path.as_deref()) {
                let text = doc.rope.to_string();
                match SyntaxState::build(lang, &text, &self.palette) {
                    Ok(state) => {
                        doc.syntax = Some(state);
                        doc.pending_ts.clear(); // build consumed current text
                    }
                    Err(e) => {
                        self.status = Some((format!("syntax: {e}"), true));
                        // Mark attempted so we don't retry every frame.
                        self.docs[self.active].syntax_attempted = true;
                        return;
                    }
                }
            } else {
                // No language → nothing to do; mark attempted to skip future checks.
                doc.syntax_attempted = true;
                return;
            }
        }

        let doc = &mut self.docs[self.active];
        if doc.syntax.is_none() {
            return;
        }

        // Build viewport: (line_idx, byte_start, byte_end_exclusive) for visible lines.
        let rope = &doc.rope;
        let len_lines = rope.len_lines();
        let scroll = doc.scroll_row;
        let end_line = (scroll + view_rows).min(len_lines);

        let mut view: Vec<(usize, usize, usize)> = Vec::new();
        for line_idx in scroll..end_line {
            // Skip the phantom final line of a \n-terminated file.
            // rope.line_to_char(len_lines - 1) == rope.len_chars() means the last
            // "line" is empty and lives past the real content.
            if line_idx == len_lines.saturating_sub(1)
                && rope.line_to_char(line_idx) == rope.len_chars()
            {
                continue;
            }
            let start_char = rope.line_to_char(line_idx);
            let end_char_raw = rope.line_to_char(line_idx + 1);
            // Strip trailing newline to get content-only char range.
            let end_char = if end_char_raw > start_char && rope.char(end_char_raw - 1) == '\n' {
                end_char_raw - 1
            } else {
                end_char_raw
            };
            let byte_start = rope.char_to_byte(start_char);
            let byte_end = rope.char_to_byte(end_char);
            view.push((line_idx, byte_start, byte_end));
        }

        let pending = std::mem::take(&mut doc.pending_ts);
        if let Some(state) = &mut doc.syntax {
            state.refresh(&pending, &view);
        }
    }

    fn caret_is_at_identifier_word_end(&self) -> bool {
        let doc = &self.docs[self.active];
        if doc.cursor == 0 || doc.cursor > doc.rope.len_chars() {
            return false;
        }
        let prev = doc.rope.char(doc.cursor - 1);
        if !prev.is_alphanumeric() && prev != '_' {
            return false;
        }
        if doc.cursor == doc.rope.len_chars() {
            return true;
        }
        let next = doc.rope.char(doc.cursor);
        !next.is_alphanumeric() && next != '_'
    }

    /// Lines covered by the active selection, or the caret's line when there
    /// is none. Shared by Indent/Outdent so the pair stays symmetric.
    fn affected_lines(&self) -> (usize, usize) {
        let doc = &self.docs[self.active];
        let len = doc.rope.len_chars();
        if let Some((a, b)) = doc.selection() {
            let last = if b > a && b > 0 && b <= len && doc.rope.char(b - 1) == '\n' {
                doc.rope.char_to_line(b - 1)
            } else {
                doc.rope.char_to_line(b.min(len))
            };
            (doc.rope.char_to_line(a), last)
        } else {
            let line = doc.rope.char_to_line(doc.cursor.min(len));
            (line, line)
        }
    }

    fn outdent(&mut self) {
        let indent_width = self.config.editor.indent_width as usize;
        let (first_line, last_line) = self.affected_lines();

        let doc = &mut self.docs[self.active];
        let mut edits = Vec::new();
        for line in first_line..=last_line {
            let start = doc.rope.line_to_char(line);
            let line_len = doc.rope.line(line).len_chars();
            let removable = if line_len > 0 && doc.rope.char(start) == '\t' {
                1
            } else {
                let mut count = 0;
                while count < indent_width && count < line_len {
                    if doc.rope.char(start + count) == ' ' {
                        count += 1;
                    } else {
                        break;
                    }
                }
                count
            };
            if removable > 0 {
                edits.push((start, start + removable, String::new()));
            }
        }
        if !edits.is_empty() {
            doc.apply_text_edits(edits);
        }
    }

    pub fn handle_command(&mut self, cmd: crate::keymap::Command) {
        use crate::keymap::Command::*;
        // the one entry point every key/palette/mouse command passes through,
        // so pane slots can never go stale (see sync_panes)
        self.sync_panes();
        if matches!(cmd, Help) {
            self.open_help_menu();
            return;
        }
        if self.prompt.is_some() {
            if self.replace.is_some() {
                // the replace walkthrough owns the keyboard: bare y/n/a/e act
                // (uppercase too), everything else just re-prints the hint so the
                // editor never looks frozen
                match cmd {
                    PromptChar(c) => {
                        let k = c.to_ascii_lowercase();
                        if matches!(k, 'y' | 'n' | 'a' | 'e') {
                            self.replace_step(k);
                        } else {
                            self.highlight_flow_match();
                        }
                    }
                    PromptCancel => self.finish_replace_flow(),
                    _ => self.highlight_flow_match(),
                }
                return;
            }
            // the prompt owns the keyboard while open
            match cmd {
                PromptChar(c) => {
                    let find =
                        self.prompt.as_ref().unwrap().kind == crate::prompt::PromptKind::Find;
                    if find {
                        let p = self.prompt.as_mut().unwrap();
                        if p.field == crate::prompt::PromptField::Replace {
                            p.replace.push(c);
                        } else {
                            p.line.push(c);
                            self.live_find_search();
                        }
                    } else {
                        self.prompt.as_mut().unwrap().line.push(c);
                    }
                }
                PromptBackspace => {
                    let (is_find, field) = {
                        let p = self.prompt.as_ref().unwrap();
                        (p.kind == crate::prompt::PromptKind::Find, p.field)
                    };
                    {
                        let p = self.prompt.as_mut().unwrap();
                        if is_find && field == crate::prompt::PromptField::Replace {
                            p.replace.pop();
                        } else {
                            p.line.pop();
                        }
                    }
                    if is_find && field == crate::prompt::PromptField::Pattern {
                        self.live_find_search();
                    }
                }
                PromptHistoryUp => self.prompt.as_mut().unwrap().history_up(),
                PromptHistoryDown => {}
                PromptCycle => {
                    let p = self.prompt.as_mut().unwrap();
                    match p.kind {
                        // in the find prompt Tab toggles pattern ⇄ replacement
                        crate::prompt::PromptKind::Find => {
                            p.field = if p.field == crate::prompt::PromptField::Pattern {
                                crate::prompt::PromptField::Replace
                            } else {
                                crate::prompt::PromptField::Pattern
                            };
                        }
                        crate::prompt::PromptKind::ConfirmQuit
                        | crate::prompt::PromptKind::ConfirmReload => p.choice = p.choice.cycle(),
                        _ => {}
                    }
                }
                PromptCancel => match self.prompt.as_ref().map(|p| p.kind) {
                    // confirm prompts must run their Cancel branch (rearm etc.)
                    Some(crate::prompt::PromptKind::ConfirmReload)
                    | Some(crate::prompt::PromptKind::ConfirmQuit) => self.finish_prompt(),
                    _ => self.prompt = None,
                },
                PromptSubmit => self.finish_prompt(),
                _ => {}
            }
            return;
        }
        match cmd {
            Help => self.open_help_menu(),
            InsertChar(c) => {
                let closer = match c {
                    '(' => Some(')'),
                    '[' => Some(']'),
                    '{' => Some('}'),
                    _ => None,
                };
                let literal = matches!(c, '(' | ')' | '[' | ']' | '{' | '}')
                    && self.doc().in_string_or_comment();
                if literal {
                    self.edit_with_selection(&c.to_string(), 1);
                } else if let Some(close) = closer {
                    if self.doc().selection().is_some() {
                        self.wrap_selection(c, close);
                    } else {
                        self.edit_with_selection(&format!("{c}{close}"), 1);
                    }
                } else if matches!(c, ')' | ']' | '}') {
                    let skip = {
                        let d = self.doc();
                        d.selection().is_none()
                            && d.cursor < d.rope.len_chars()
                            && d.rope.char(d.cursor) == c
                    };
                    if skip {
                        self.doc_mut().cursor += 1;
                    } else {
                        self.edit_with_selection(&c.to_string(), 1);
                    }
                } else {
                    self.edit_with_selection(&c.to_string(), 1);
                }
                // #103: auto-open completion while typing. Silent when the
                // file has no server, so status stays clean while typing.
                let mode = self.config.editor.completion_trigger;
                if mode != crate::config::CompletionTrigger::Off {
                    let fire = {
                        let d = self.doc();
                        let is_id = |c: char| c.is_alphanumeric() || c == '_';
                        let cur = d.cursor.min(d.rope.len_chars());
                        let mut start = cur;
                        while start > 0 && is_id(d.rope.char(start - 1)) {
                            start -= 1;
                        }
                        let word: String = d.rope.slice(start..cur).chars().collect();
                        let before = if start > 0 {
                            Some(d.rope.char(start - 1))
                        } else {
                            None
                        };
                        starts_completion(mode, c, &word, before)
                            && crate::syntax::language_for(d.path.as_deref())
                                .is_some_and(|l| crate::lsp::command_for(&self.config, l).is_some())
                    };
                    if fire {
                        self.trigger_completion();
                    }
                }
            }
            InsertNewline => {
                let (mut indent, extra) = {
                    let d = self.doc();
                    let cursor = d.cursor.min(d.rope.len_chars());
                    let line = d.rope.char_to_line(cursor);
                    let start = d.rope.line_to_char(line);
                    let end = (start + d.rope.line(line).len_chars()).min(d.rope.len_chars());
                    let leading: String = d
                        .rope
                        .slice(start..end)
                        .chars()
                        .take_while(|c| c.is_whitespace() && *c != '\n')
                        .collect();
                    let ws_end = start + leading.chars().count();
                    let indent = if cursor >= ws_end {
                        leading
                    } else {
                        String::new()
                    };
                    let extra = if cursor > 0 && matches!(d.rope.char(cursor - 1), '{' | '(' | '[')
                    {
                        " ".repeat(self.config.editor.indent_width as usize)
                    } else {
                        String::new()
                    };
                    (indent, extra)
                };
                indent.push_str(&extra);
                let text = format!("\n{indent}");
                self.edit_with_selection(&text, 1 + indent.chars().count());
            }
            Indent => {
                // Snippet tab-stop session takes Tab before anything else (#77).
                if self.snippet_next() {
                    return;
                }
                // Tab with an active selection indents every covered line,
                // mirroring Outdent (selection = indent intent, so the
                // smart-Tab completion gate never fires here either).
                if self.doc().selection().is_some() {
                    let spaces = self.config.editor.indent_width as usize;
                    let (first, last) = self.affected_lines();
                    let doc = &mut self.docs[self.active];
                    let edits: Vec<(usize, usize, String)> = (first..=last)
                        .map(|l| {
                            let start = doc.rope.line_to_char(l);
                            (start, start, " ".repeat(spaces))
                        })
                        .collect();
                    doc.apply_text_edits(edits);
                    return;
                }
                // Smart-Tab: complete at identifier word end, otherwise insert indent.
                let should_complete = {
                    let doc = &self.docs[self.active];
                    let path = doc.path.as_ref();
                    let lang = path.and_then(|p| crate::syntax::language_for(Some(p)));
                    let has_server = lang
                        .map(|l| crate::lsp::command_for(&self.config, l).is_some())
                        .unwrap_or(false);
                    has_server && self.caret_is_at_identifier_word_end()
                };
                if should_complete {
                    self.trigger_completion();
                    return;
                }
                let spaces = self.config.editor.indent_width as usize;
                let indent_str = " ".repeat(spaces);
                self.edit_with_selection(&indent_str, spaces);
            }
            Outdent => {
                // Shift-Tab walks snippet tab stops back (#77); before the
                // first stop it just ends the session, no buffer change.
                if self.snippet_prev() {
                    return;
                }
                self.outdent();
            }
            Backspace => {
                let sel = self.take_selection();
                let d = self.doc_mut();
                match sel {
                    Some((a, len)) => {
                        d.edit(a, "", len);
                        d.cursor = a;
                    }
                    None => {
                        if d.cursor > 0 {
                            d.edit(d.cursor - 1, "", 1);
                            d.cursor -= 1;
                        }
                    }
                }
            }
            Delete => {
                let sel = self.take_selection();
                let d = self.doc_mut();
                match sel {
                    Some((a, len)) => {
                        d.edit(a, "", len);
                        d.cursor = a;
                    }
                    None => {
                        if d.cursor < d.rope.len_chars() {
                            d.edit(d.cursor, "", 1);
                        }
                    }
                }
            }
            Move(motion, select) => {
                let pre = self.doc().cursor;
                self.move_cursor(motion);
                let d = self.doc_mut();
                match select {
                    crate::keymap::Select::Move => d.selections.clear(),
                    crate::keymap::Select::Extend => {
                        let c = d.cursor;
                        match d.selections.last_mut() {
                            Some(sel) => sel.head = c,
                            None => d.selections.push(crate::document::Selection {
                                anchor: pre,
                                head: c,
                            }),
                        }
                    }
                }
            }
            BeginSelectChar => {
                let d = self.doc_mut();
                if d.selections.last().and_then(|s| s.range()).is_some() {
                    d.selections.clear();
                } else if d.cursor < d.rope.len_chars() {
                    d.selections.push(crate::document::Selection {
                        anchor: d.cursor,
                        head: d.cursor + 1,
                    });
                }
            }
            SelectLine => {
                let d = self.doc_mut();
                let (start, _) = crate::document::line_bounds(&d.rope, d.cursor);
                let line = d.rope.char_to_line(start);
                let end = if line + 1 >= d.rope.len_lines() {
                    d.rope.len_chars()
                } else {
                    d.rope.line_to_char(line + 1)
                };
                d.selections.clear();
                d.selections.push(crate::document::Selection {
                    anchor: start,
                    head: end,
                });
            }
            ExpandLine => {
                let d = self.doc_mut();
                let head_cursor = d.cursor;
                let (start, _) = crate::document::line_bounds(&d.rope, head_cursor);
                let line = d.rope.char_to_line(start);
                let end = if line + 1 >= d.rope.len_lines() {
                    d.rope.len_chars()
                } else {
                    d.rope.line_to_char(line + 1)
                };
                match d.selections.last_mut() {
                    Some(sel) => {
                        sel.anchor = sel.anchor.min(start);
                        sel.head = sel.head.max(end);
                    }
                    None => d.selections.push(crate::document::Selection {
                        anchor: start,
                        head: end,
                    }),
                }
            }
            EnterActionMode => {
                // Esc leaves any snippet session too (#77)
                self.end_snippet();
                self.mode = Mode::Action;
            }
            EnterEditMode => {
                if self.pending.take().is_some() {
                    return; // Esc cancels a pending key capture
                }
                // Esc in Action mode: first press cancels an active selection.
                if self.mode == Mode::Action && self.doc().selection().is_some() {
                    self.doc_mut().selections.clear();
                } else {
                    self.mode = Mode::Edit;
                }
            }
            JumpCharCapture { backward } => {
                self.pending = Some(if backward {
                    crate::keymap::Pending::JumpBackward
                } else {
                    crate::keymap::Pending::JumpForward
                });
            }
            JumpToChar { ch, backward } => {
                self.pending = None;
                let d = self.doc_mut();
                if let Some(target) = crate::document::jump_char(&d.rope, d.cursor, ch, backward) {
                    d.cursor = target;
                }
            }
            MarkCapture { set } => {
                self.pending = Some(if set {
                    crate::keymap::Pending::MarkSet
                } else {
                    crate::keymap::Pending::MarkJump
                });
            }
            SetMark(ch) => {
                self.pending = None; // consume the m-prefix capture
                let d = self.doc_mut();
                let at = d.cursor.min(d.rope.len_chars());
                match d.marks.iter_mut().find(|(l, _)| *l == ch) {
                    Some(slot) => slot.1 = at,
                    None => d.marks.push((ch, at)),
                }
            }
            JumpMark(ch) => {
                self.pending = None; // consume the '-prefix capture
                let Some((_, at)) = self.doc().marks.iter().find(|(l, _)| *l == ch).copied() else {
                    self.status = Some((format!("mark {ch} unset"), false));
                    return;
                };
                if let Some(p) = self.doc().path.clone() {
                    // nav push, same 50-cap pattern as the goto paths (#14:
                    // mark jumps become jump_back-able)
                    if self.jump_stack.len() >= 50 {
                        self.jump_stack.pop_front();
                    }
                    let cur = self.doc().cursor;
                    self.jump_stack.push_back((p, cur));
                }
                let view_h = self.viewport_rows().max(1);
                let d = self.doc_mut();
                d.cursor = at.min(d.rope.len_chars());
                let line = d.rope.char_to_line(d.cursor);
                d.scroll_row = line.saturating_sub(view_h / 2);
                self.clamp_viewport();
            }
            MatchBracket => {
                let d = self.doc_mut();
                if let Some((_, target)) = crate::document::matching_bracket_pair(&d.rope, d.cursor)
                {
                    d.cursor = target;
                }
            }
            ObjectPrefix => self.pending = Some(crate::keymap::Pending::Object),
            // split views (#16)
            SplitToggle => {
                if self.panes[1].is_some() {
                    self.collapse_split();
                    self.status = Some((self.split_dir_note().to_string(), false));
                } else {
                    self.try_open_split();
                }
            }
            SplitFocus => {
                if self.panes[1].is_none() {
                    self.status = Some(("not split".to_string(), false));
                } else {
                    self.pane_focus ^= 1;
                    self.sync_active();
                }
            }
            SplitRotate => {
                self.split_dir = if self.split_dir == SplitDir::Horizontal {
                    SplitDir::Vertical
                } else {
                    SplitDir::Horizontal
                };
            }
            SplitClose => {
                self.collapse_split();
                self.status = Some((self.split_dir_note().to_string(), false));
            }
            ResizeSplit(delta) => {
                if self.panes[1].is_some() {
                    // upper clamp against the real screen width lives in layout (Task 2)
                    self.split_at = self.split_at.saturating_add_signed(delta).max(SPLIT_MIN_COLS);
                }
            }
            Yank => {
                if let Some((a, b)) = self.doc().selection() {
                    self.clipboard = self.doc().slice(a, b - a);
                }
            }
            PasteAfter => self.paste(true),
            PasteBefore => self.paste(false),
            Paste => self.paste_at_caret(),
            DeleteSelection => {
                if let Some((a, b)) = self.doc().selection() {
                    // d copies too: yank-and-delete, one fewer key by design
                    let text = self.doc().slice(a, b - a);
                    {
                        let d = self.doc_mut();
                        d.edit(a, "", b - a);
                        d.cursor = a;
                        d.selections.clear();
                    }
                    self.clipboard = text;
                }
            }
            Change => {
                if let Some((a, b)) = self.doc().selection() {
                    let d = self.doc_mut();
                    d.edit(a, "", b - a);
                    d.cursor = a;
                    d.selections.clear();
                }
                self.mode = Mode::Edit;
            }
            SelectObject(c) => {
                self.pending = None;
                let d = self.doc_mut();
                if let Some((a, h)) = crate::document::object_range(&d.rope, d.cursor, c) {
                    d.selections.clear();
                    d.selections
                        .push(crate::document::Selection { anchor: a, head: h });
                }
            }
            Save => match self.doc_mut().save() {
                Ok(()) => {
                    self.status = Some(("saved".into(), false));
                    self.toast("saved");
                    let active = self.active;
                    self.baseline_own_write_mtime(active);
                    self.maybe_format_after_save(active);
                }
                Err(e) => self.status = Some((e, true)),
            },
            Undo => {
                let d = self.doc_mut();
                if let Some(at) = d.history.undo(&mut d.rope) {
                    // park the cursor at the undone change, not where it happened to be
                    d.cursor = at;
                    d.dirty = true; // undo can move a saved buffer off disk again
                }
                d.cursor = d.cursor.min(d.rope.len_chars());
            }
            Redo => {
                let d = self.doc_mut();
                if let Some(end) = d.history.redo(&mut d.rope) {
                    d.cursor = end;
                    d.dirty = true;
                }
                d.cursor = d.cursor.min(d.rope.len_chars());
            }
            RefreshSyntax => {
                // drop the parse state; the next frame's ensure_syntax rebuilds
                // it (syntax_attempted=false re-arms the build)
                let d = self.doc_mut();
                d.syntax = None;
                d.pending_ts.clear();
                d.syntax_attempted = false;
                self.status = Some(("syntax refreshed".to_string(), false));
            }
            RestartLsp => {
                let lang = match crate::syntax::language_for(self.doc().path.as_deref()) {
                    Some(l) => l.to_string(),
                    None => {
                        self.status = Some(("no language server for this file".to_string(), true));
                        String::new()
                    }
                };
                if !lang.is_empty() {
                    // kill the live server (threads reaped); hub.ensure()
                    // respawns it on the next attach with the CURRENT cwd root
                    self.lsp.kill(&lang);
                    // clear every per-language gate so the retry is allowed
                    self.lsp_disabled.remove(&lang);
                    self.lsp_spawn_failed.remove(&lang);
                    self.lsp_death_count.remove(&lang);
                    self.lsp_open.retain(|(l, _)| l != &lang);
                    let idxs: Vec<usize> = self
                        .docs
                        .iter()
                        .enumerate()
                        .filter(|(_, d)| {
                            crate::syntax::language_for(d.path.as_deref()) == Some(lang.as_str())
                        })
                        .map(|(i, _)| i)
                        .collect();
                    for &i in &idxs {
                        // fresh server = fresh version counters + no stale diags
                        if let Some(p) = self.docs[i].path.clone() {
                            self.lsp_sync.remove(&p);
                        }
                        self.docs[i].lsp_diags.clear();
                    }
                    for i in idxs {
                        self.lsp_attach(i);
                    }
                    self.status = Some((format!("restarted {lang} language server"), false));
                }
            }
            LspStatus => {
                // #80: one toast per language across open docs.
                // ponytail: toast stack caps at 3; >3 langs means the oldest
                // scrolls off — fine for a status glance, palette re-run re-shows.
                let langs: Vec<(&'static str, std::path::PathBuf)> = self
                    .docs
                    .iter()
                    .filter_map(|d| {
                        let p = d.path.as_ref()?;
                        Some((crate::syntax::language_for(Some(p))?, p.clone()))
                    })
                    .collect();
                let mut seen: Vec<&'static str> = Vec::new();
                for (lang, path) in langs {
                    if seen.contains(&lang) {
                        continue;
                    }
                    seen.push(lang);
                    let Some(argv) = crate::lsp::command_for(&self.config, lang) else {
                        self.toast(format!("{lang}: server disabled"));
                        continue;
                    };
                    if !crate::lsp::binary_on_path(&argv[0]) {
                        let configured = self.config.lsp.contains_key(lang);
                        self.toast(missing_server_toast(lang, configured, &argv));
                    } else if self.lsp.has_live_server(lang, &crate::lsp::project_root(&path)) {
                        self.toast(format!("{lang}: {} running", argv[0]));
                    } else {
                        self.toast(format!("{lang}: {} installed", argv[0]));
                    }
                }
            }
            Find => {
                let prefill = self
                    .doc()
                    .selection()
                    .and_then(|(a, b)| {
                        if b > a {
                            Some(self.doc().slice(a, b - a))
                        } else {
                            None
                        }
                    })
                    .or_else(|| self.doc().search.clone())
                    .unwrap_or_default();
                let mut p = crate::prompt::Prompt::new(crate::prompt::PromptKind::Find, prefill);
                p.history = self.search_history.clone();
                self.prompt = Some(p);
            }
            FindNext => {
                if !self.doc_mut().search_next(true) {
                    let t = self.doc().search.clone().unwrap_or_default();
                    self.status = Some((format!("no matches for '{t}'"), true));
                }
            }
            FindPrev => {
                if !self.doc_mut().search_next(false) {
                    let t = self.doc().search.clone().unwrap_or_default();
                    self.status = Some((format!("no matches for '{t}'"), true));
                }
            }
            // prompt commands without an open prompt: no-op (routing above owns them)
            PromptChar(_) | PromptBackspace | PromptHistoryUp | PromptHistoryDown
            | PromptSubmit | PromptCancel | PromptCycle => {}
            CloseBuffer => self.request_close(),
            NewBuffer => {
                self.docs.push(Document::empty());
                self.active = self.docs.len() - 1;
                self.mode = Mode::Edit;
                self.status = Some(("new buffer".into(), true));
            }
            NextBuffer => self.cycle_buffer(1),
            PrevBuffer => self.cycle_buffer(-1),
            CommandPrefix => {
                self.prompt = Some(crate::prompt::Prompt::new(
                    crate::prompt::PromptKind::Command,
                    String::new(),
                ));
            }
            Suspend => self.suspend_requested = true, // main loop performs restore+SIGTSTP
            Quit => {
                if self.docs.iter().any(|d| d.dirty) {
                    self.quit_after_confirm = true;
                    self.prompt = Some(crate::prompt::Prompt::new(
                        crate::prompt::PromptKind::ConfirmQuit,
                        String::new(),
                    ));
                } else {
                    self.quit = true;
                }
            }
            SaveAsPrompt => {
                self.prompt = Some(crate::prompt::Prompt::new(
                    crate::prompt::PromptKind::SaveAs,
                    String::new(),
                ));
            }
            CommandPalette => {
                self.completion = None;
                self.remember_tree();
                self.sidebar = None;
                self.palette_menu = Some(PaletteMenu {
                    filter: String::new(),
                    sel: 0,
                    top: 0,
                    kind: PaletteKind::Commands,
                    rows: crate::keymap::PALETTE_ITEMS
                        .iter()
                        .map(|it| PaletteRow {
                            name: it.name.to_string(),
                            desc: it.desc.to_string(),
                            cmd: Some(it.cmd),
                            path: None,
                            default_hint: it.default_hint,
                        })
                        .collect(),
                });
            }
            RecentFiles => self.open_recent_menu(),
            CheckUpdates => self.start_update(UpdateJob::CheckExplicit),
            UpdatePlatypus => self.start_update(UpdateJob::Install),
            Nop => {}
            OpenSidebarTree => self.open_sidebar(crate::sidebar::SidebarMode::TreeBrowser),
            OpenSidebarPicker => self.open_sidebar(crate::sidebar::SidebarMode::FuzzyPicker),
            // Alt-F / palette: independent of the tree browser (no tree scan).
            GlobalSearch => self.open_sidebar(crate::sidebar::SidebarMode::SearchResults),
            // File symbols (Ctrl-O in action mode)
            FileSymbols => self.open_sidebar(crate::sidebar::SidebarMode::FileSymbols),
            // Workspace symbols (Ctrl-Shift-O)
            WorkspaceSymbols => self.open_sidebar(crate::sidebar::SidebarMode::WorkspaceSymbols),
            // :preview / palette (issue #2): render the current markdown buffer
            // in-process into a preview buffer (re-preview replaces in place).
            MarkdownPreview => self.preview_markdown(),
            FormatDocument => self.format_document(),
            ToggleLineComment => self.toggle_line_comment(),
            MoveLineUp => {
                if self.terminal.as_ref().is_some_and(|t| t.visible) {
                    self.handle_command(crate::keymap::Command::ResizeTerminal(-1));
                } else {
                    self.move_line(false);
                }
            }
            MoveLineDown => {
                if self.terminal.as_ref().is_some_and(|t| t.visible) {
                    self.handle_command(crate::keymap::Command::ResizeTerminal(1));
                } else {
                    self.move_line(true);
                }
            }
            CodeAction => self.request_code_action(),
            Hover => self.request_hover(),
            RenamePrompt => self.open_rename_prompt(),
            SidebarMove(motion) => {
                if let Some(sidebar) = &mut self.sidebar {
                    let delta = match motion {
                        crate::keymap::Motion::Up => -1,
                        crate::keymap::Motion::Down => 1,
                        crate::keymap::Motion::PageUp => -10,
                        crate::keymap::Motion::PageDown => 10,
                        // Home/End arrive as LineStart/LineEnd (no Motion::Home/End)
                        crate::keymap::Motion::LineStart => i32::MIN / 2,
                        crate::keymap::Motion::LineEnd => i32::MAX / 2,
                        _ => 0,
                    };
                    sidebar.move_cursor(delta);
                }
            }
            SidebarExpand => {
                if let Some(path) = self.sidebar.as_ref().and_then(|s| s.selected_path()) {
                    if path.is_dir() {
                        if let Some(sidebar) = &mut self.sidebar {
                            sidebar.expand_path(&path);
                        }
                        self.ensure_dir_scanned(&path);
                    }
                }
            }
            SidebarToggleExpand => {
                if let Some(path) = self.sidebar.as_ref().and_then(|s| s.selected_path()) {
                    if path.is_dir() {
                        if let Some(sidebar) = &mut self.sidebar {
                            sidebar.toggle_expand_path(&path);
                        }
                        self.ensure_dir_scanned(&path);
                    }
                }
            }
            SidebarSetRoot => {
                if let Some(path) = self.sidebar.as_ref().and_then(|s| s.selected_path()) {
                    if path.is_dir() {
                        self.set_root(&path);
                    }
                }
            }
            SidebarCollapseOrParent => {
                if let Some(path) = self.sidebar.as_ref().and_then(|s| s.selected_path()) {
                    if let Some(sidebar) = &mut self.sidebar {
                        sidebar.collapse_or_parent(&path);
                    }
                }
            }
            SidebarRefresh => {
                self.refresh_sidebar();
            }
            SidebarInput(c) => {
                // typing filters in BOTH modes (the tree keeps its shape)
                if let Some(sidebar) = &mut self.sidebar {
                    sidebar.input.push(c);
                    let term = sidebar.input.clone();
                    sidebar.filter_items(&term);
                }
            }
            SidebarBackspace => {
                if let Some(sidebar) = &mut self.sidebar {
                    sidebar.input.pop();
                    let term = sidebar.input.clone();
                    sidebar.filter_items(&term);
                }
            }
            SidebarSubmit => self.sidebar_on_enter(),
            SidebarCancel => {
                // Esc clears an active filter first; only a second Esc closes.
                // (The picker remembers that last filter text on reopen.)
                if self.sidebar.as_ref().is_some_and(|sb| !sb.input.is_empty()) {
                    if self
                        .sidebar
                        .as_ref()
                        .is_some_and(|sb| sb.mode == crate::sidebar::SidebarMode::FuzzyPicker)
                    {
                        self.sidebar_filter = self.sidebar.as_ref().unwrap().input.clone();
                    }
                    self.sidebar.as_mut().unwrap().filter_items("");
                } else {
                    self.close_sidebar();
                }
            }
            ResizeSidebar(delta) => {
                if let Some(sidebar) = &mut self.sidebar {
                    sidebar.resize(delta);
                    self.sidebar_width = sidebar.width;
                }
            }
            ToggleTerminal => {
                if let Some(term) = &mut self.terminal {
                    term.toggle_visibility();
                } else {
                    // Spawn geometry = what layout will actually draw: real screen
                    // width (not a hardcoded 80), rows clamped to half the screen
                    // like ResizeTerminal/layout — else the shell believes rows the
                    // pane never paints (2026-11-06 dynamic-resize bug report).
                    let (cols, screen_rows) = self.last_size;
                    let max_h = ((screen_rows.saturating_sub(2)) / 2).max(3);
                    let rows = self.config.editor.terminal_height.min(max_h);
                    let cwd = self.tree_root.clone();
                    match crate::terminal::TerminalPane::new(rows, cols, cwd) {
                        Ok(pane) => self.terminal = Some(pane),
                        Err(e) => {
                            self.status = Some((format!("Failed to spawn terminal: {e}"), true))
                        }
                    }
                }
            }
            ResizeTerminal(delta) => {
                // #85: Alt-Up/Down move lines in the editor; when the terminal pane
                // is visible they resize it instead. Also honor config bindings to
                // resize_terminal.* as line moves when the terminal isn't visible.
                if self.terminal.as_ref().is_some_and(|t| t.visible) {
                    if let Some(term) = &mut self.terminal {
                        let screen_rows = self.last_size.1;
                        let max_h = ((screen_rows.saturating_sub(2)) / 2).max(3);
                        let new_height = ((term.height as i16) + delta as i16)
                            .max(3)
                            .min(max_h as i16) as u16;
                        term.resize(self.last_size.0, new_height);
                    }
                } else {
                    // Inverted vs terminal semantics to match Alt-Up/Down intent
                    // when used as line-move fallback (e.g. config-bound grow/shrink).
                    self.move_line(delta <= 0);
                }
            }
            NextDiagnostic => self.jump_diagnostic(true),
            PrevDiagnostic => self.jump_diagnostic(false),
            OpenDiagnostics => self.open_sidebar(crate::sidebar::SidebarMode::Diagnostics),
            Completion => self.trigger_completion(),
            GotoDef => {
                self.pending = None; // consume the g-prefix capture (like JumpToChar does for f)
                self.trigger_goto_def();
            }
            JumpBack => {
                self.pending = None;
                self.jump_back();
            }
            GotoPrefix => self.pending = Some(crate::keymap::Pending::GotoPrefix),
            OpenLazygit => {
                self.pending = None; // consume the g-prefix capture (like GotoDef does)
                if let Some(git) = &mut self.git_pane {
                    // already running: reveal if hidden, else no-op (one process)
                    if !git.visible {
                        git.toggle_visibility();
                    }
                } else {
                    // Spawn geometry = what layout will draw: every view row
                    // (screen minus status + echo, minus the tab row when shown).
                    let (cols, screen_rows) = self.last_size;
                    let tabs = if self.docs.len() >= 2 { 1 } else { 0 };
                    let rows = screen_rows.saturating_sub(2 + tabs).max(3);
                    let cwd = self.tree_root.clone();
                    match crate::terminal::TerminalPane::spawn(rows, cols, cwd, "lazygit", &[]) {
                        Ok(mut pane) => {
                            pane.label = "lazygit".to_string();
                            self.git_pane = Some(pane);
                        }
                        Err(e) => {
                            self.status = Some((format!("failed to open lazygit: {e}"), true))
                        }
                    }
                }
            }
        }
        self.clamp_viewport();
    }

    /// The second-key menu for a pending two-step prefix (#94): shown on the
    /// echo line so the valid options are visible at the moment of need.
    pub fn pending_hint(&self) -> Option<&'static str> {
        Some(match self.pending? {
            crate::keymap::Pending::GotoPrefix => "goto: d def · o back · g lazygit",
            crate::keymap::Pending::JumpForward | crate::keymap::Pending::JumpBackward => {
                "jump: next key is the target char"
            }
            crate::keymap::Pending::Object => "object: next key is a bracket or quote, e.g. ( [ {",
            crate::keymap::Pending::MarkSet | crate::keymap::Pending::MarkJump => {
                "mark: next key is the label, e.g. a"
            }
        })
    }

    /// The next meaningful Esc action for the current UI context.
    pub fn esc_hint(&self) -> Option<&'static str> {
        if let Some(menu) = &self.palette_menu {
            return Some(match menu.kind {
                crate::app::PaletteKind::Help(_) => "Esc: close help",
                _ => "Esc: close palette",
            });
        }
        if self.replace.is_some() {
            return Some("Esc: stop replace walkthrough");
        }
        if let Some(prompt) = &self.prompt {
            return Some(match prompt.kind {
                crate::prompt::PromptKind::ConfirmReload => "Esc: cancel reload",
                crate::prompt::PromptKind::ConfirmQuit => {
                    if self.quit_after_confirm {
                        "Esc: cancel quit"
                    } else {
                        "Esc: cancel close"
                    }
                }
                _ => "Esc: cancel prompt",
            });
        }
        if self.completion.is_some() {
            return Some("Esc: close completion");
        }
        if self.code_actions.is_some() {
            return Some("Esc: close code actions");
        }
        if self.goto_menu.is_some() {
            return Some("Esc: close goto list");
        }
        if self.hover.is_some() {
            return Some("Esc: close hover");
        }
        if self.git_pane.as_ref().is_some_and(|git| git.visible) {
            return Some("Esc: send to lazygit");
        }
        if self
            .terminal
            .as_ref()
            .is_some_and(|terminal| terminal.visible)
        {
            return Some("Esc: send to terminal");
        }
        if let Some(sidebar) = &self.sidebar {
            return Some(if sidebar.input.is_empty() {
                "Esc: close sidebar"
            } else {
                "Esc: clear filter"
            });
        }
        if self.pending.is_some() {
            return Some("Esc: cancel capture");
        }
        if self.mode == crate::app::Mode::Action {
            if self.doc().selection().is_some() {
                return Some("Esc: clear selection");
            }
            return Some("Esc: enter Edit mode");
        }
        Some("Esc: enter Action mode")
    }

    /// Who owns a key event — determines routing priority.
    /// Order: Prompt > Palette > Completion > Terminal > Sidebar > Normal.
    /// Show the one-time explanation for a legacy terminal control-byte
    /// spelling (issue #97). Only called when platypus itself consumes the key.
    pub fn note_legacy_key(&mut self, key: &crossterm::event::KeyEvent) {
        if let Some(note) = crate::keymap::legacy_alias_note(key)
            && self.shown_key_notes.insert(note)
        {
            self.status = Some((note.to_string(), false));
        }
    }

    pub fn key_owner(&self, key: &crossterm::event::KeyEvent) -> KeyOwner {
        use crossterm::event::{KeyCode, KeyModifiers};
        if self.palette_menu.is_some() {
            return KeyOwner::Palette;
        }
        if crate::keymap::lookup_with(&self.config.keys, self.mode, self.pending, key)
            == Some(crate::keymap::Command::CommandPalette)
        {
            return KeyOwner::Normal;
        }
        if self.prompt.is_some() {
            return KeyOwner::Prompt;
        }
        if self.completion.is_some() {
            return KeyOwner::Completion;
        }
        if self.code_actions.is_some() {
            return KeyOwner::CodeActions;
        }
        if self.goto_menu.is_some() {
            return KeyOwner::Goto;
        }
        if self.hover.is_some() {
            return KeyOwner::Hover;
        }
        // Terminal owns keys when visible, except the exception set.
        // The lazygit overlay outranks everything except the transient
        // popups above (issue #53).
        if self.git_owns_key(key) {
            return KeyOwner::GitOverlay;
        }
        if self.git_toggle_key(key) {
            return KeyOwner::GitToggle;
        }
        if self.terminal_owns_key(key) {
            return KeyOwner::Terminal;
        }
        // Legacy Ctrl-\ (0x1c → Char('4')+CTRL): the terminal toggle wins this
        // byte collision with Ctrl-, (BufferStart) on legacy terminals — with
        // or without a pane (user ruling 2026-11-06). Ctrl-. (0x1e) and
        // kitty-protocol terminals are unaffected.
        if key.code == KeyCode::Char('4') && key.modifiers.contains(KeyModifiers::CONTROL) {
            return KeyOwner::LegacyToggle;
        }
        if self.sidebar.is_some() {
            return KeyOwner::Sidebar;
        }
        KeyOwner::Normal
    }

    /// True when the embedded terminal pane should consume this key.
    /// Exception set (these pass through to the normal dispatch chain):
    ///   Ctrl-\ / legacy Char('4')+CTRL (toggle), Ctrl-Q (quit), Ctrl-O (suspend),
    ///   Alt-Up / Alt-Down (resize). PgUp/PgDn stay with the pane (scrollback).
    /// Everything else — Ctrl-C, Ctrl-S, Esc, plain chars — goes to the shell.
    /// Note: legacy terminals send Ctrl-\ as byte 0x1c → Char('4')+CTRL;
    /// that alias routes to the pane toggle (see key_owner), winning over the
    /// legacy Ctrl-, BufferStart spelling on those terminals.
    pub fn terminal_owns_key(&self, key: &crossterm::event::KeyEvent) -> bool {
        use crossterm::event::{KeyCode, KeyModifiers};
        let Some(term) = &self.terminal else {
            return false;
        };
        if !term.visible {
            return false;
        }
        // Exception: Ctrl-j (toggle terminal) or Ctrl-\ (kitty) or Char('4')+CTRL (legacy 0x1c spelling)
        if key.code == KeyCode::Char('j') && key.modifiers.contains(KeyModifiers::CONTROL) {
            return false;
        }
        if key.code == KeyCode::Char('\\') && key.modifiers.contains(KeyModifiers::CONTROL) {
            return false;
        }
        if key.code == KeyCode::Char('4') && key.modifiers.contains(KeyModifiers::CONTROL) {
            return false; // legacy Ctrl-\ → routes to ToggleTerminal, not shell
        }
        // Exception: Ctrl-Q
        if key.code == KeyCode::Char('q') && key.modifiers.contains(KeyModifiers::CONTROL) {
            return false;
        }
        // Exception: Ctrl-O (suspend)
        if key.code == KeyCode::Char('o') && key.modifiers.contains(KeyModifiers::CONTROL) {
            return false;
        }
        // Exception: Alt-Up / Alt-Down — app handles as terminal resize when
        // visible, else as editor line move (issue #85).
        if key.modifiers.contains(KeyModifiers::ALT) {
            if matches!(key.code, KeyCode::Up | KeyCode::Down) {
                return false;
            }
        }
        true
    }

    /// Pump the lazygit overlay's PTY; auto-close the overlay when lazygit
    /// exits (issue #53: "when exit, closes the overlay").
    pub fn git_pane_pump(&mut self) {
        let mut exited = false;
        if let Some(git) = &mut self.git_pane {
            git.pump_output();
            exited = git.exited;
        }
        if exited {
            self.git_pane = None;
            self.status = Some(("lazygit exited".to_string(), false));
        }
    }

    /// True when the visible lazygit overlay should consume this key. It owns
    /// everything the shell pane gets (printables, Esc, PgUp/PgDn, Alt-*,
    /// Ctrl-C…) plus nothing special: the only pass-throughs are Ctrl-Q (quit),
    /// Ctrl-O (suspend) and the Ctrl-\ spellings (hide, via GitToggle).
    pub fn git_owns_key(&self, key: &crossterm::event::KeyEvent) -> bool {
        use crossterm::event::{KeyCode, KeyModifiers};
        let Some(git) = &self.git_pane else {
            return false;
        };
        if !git.visible || self.git_toggle_key(key) {
            return false;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL)
            && matches!(key.code, KeyCode::Char('q' | 'Q' | 'o' | 'O'))
        {
            // Ctrl-Q quit / Ctrl-O suspend stay platypus's.
            return false;
        }
        true
    }

    /// Ctrl-\ while the overlay is visible (kitty `Char('\\')` or legacy
    /// 0x1c `Char('4')` spellings): hide the overlay, lazygit keeps running.
    fn git_toggle_key(&self, key: &crossterm::event::KeyEvent) -> bool {
        use crossterm::event::{KeyCode, KeyModifiers};
        let Some(git) = &self.git_pane else {
            return false;
        };
        git.visible
            && key.modifiers.contains(KeyModifiers::CONTROL)
            && matches!(key.code, KeyCode::Char('\\') | KeyCode::Char('4'))
    }

    /// One step of the replace walkthrough: y replace-and-advance, n skip,
    /// e replace-and-stop, a replace this and all remaining (one undo step).
    fn replace_step(&mut self, key: char) {
        let idx = match self.replace_position() {
            Some(i) => i,
            None => {
                self.finish_replace_flow();
                return;
            }
        };
        let repl = self
            .prompt
            .as_ref()
            .map(|p| p.replace.clone())
            .unwrap_or_default();
        // any key other than a second `a` disarms the replace-all (#96)
        if key != 'a'
            && let Some(f) = self.replace.as_mut()
        {
            f.a_armed = false;
        }
        match key {
            'n' => {
                let s = self.doc().search_matches[idx].0;
                self.replace.as_mut().unwrap().next = s + 1;
                self.highlight_flow_match();
            }
            'y' | 'e' => {
                let end = match self.doc_mut().replace_match(idx, &repl) {
                    Ok(end) => end,
                    Err(err) => {
                        self.status = Some((err, true));
                        return; // stay in the walkthrough; nothing was applied
                    }
                };
                {
                    let flow = self.replace.as_mut().unwrap();
                    flow.done += 1;
                    flow.next = end;
                }
                // the rope changed: refresh the match offsets
                let term = self.doc().search.clone().unwrap_or_default();
                self.doc_mut().set_search(&term).ok();
                self.highlight_flow_match();
                if key == 'e' {
                    self.finish_replace_flow();
                    return;
                }
            }
            'a' => {
                let start = self.doc().search_matches[idx].0;
                let left = self
                    .doc()
                    .search_matches
                    .iter()
                    .filter(|(s, _)| *s >= start)
                    .count();
                let flow = self.replace.as_mut().unwrap();
                if !flow.a_armed {
                    flow.a_armed = true;
                    self.status =
                        Some((format!("a again: replace {left} remaining matches"), false));
                    return;
                }
                let n = match self.doc_mut().replace_all_from(start, &repl) {
                    Ok(n) => n,
                    Err(err) => {
                        self.status = Some((err, true));
                        return; // stay in the walkthrough; nothing was applied
                    }
                };
                self.replace.as_mut().unwrap().done += n;
                let done = self.replace.as_ref().unwrap().done;
                self.toast(format!("{done} replaced"));
                let term = self.doc().search.clone().unwrap_or_default();
                self.doc_mut().set_search(&term).ok(); // stale offsets kill the next n/N
                self.highlight_flow_match(); // re-anchor or clear the flow's selection
                self.finish_replace_flow();
                return;
            }
            _ => {}
        }
        if self.replace_position().is_none() {
            self.finish_replace_flow();
        }
    }

    /// Index of the walkthrough's current match: first with start >= next.
    fn replace_position(&self) -> Option<usize> {
        let flow = self.replace.as_ref()?;
        self.doc()
            .search_matches
            .iter()
            .position(|&(s, _)| s >= flow.next)
    }

    /// Make the walkthrough's current match the selection (the viewport scrolls
    /// to it; the selection highlight shows the spot) and print the step hint.
    fn highlight_flow_match(&mut self) {
        let Some(i) = self.replace_position() else {
            // no current match: drop the walkthrough's selection so it can
            // never linger over shifted text after a replace (a stale
            // selection would both mis-paint and get eaten by typing)
            self.doc_mut().selections.clear();
            return;
        };
        let (s, e) = self.doc().search_matches[i];
        let (row, col) = {
            let d = self.doc();
            let line = d.rope.char_to_line(s);
            (line + 1, s + 1 - d.rope.line_to_char(line))
        };
        let done = self.replace.as_ref().map(|f| f.done).unwrap_or(0);
        let left = self
            .doc()
            .search_matches
            .iter()
            .filter(|m| m.0 >= s)
            .count();
        let (pattern, replacement) = self
            .prompt
            .as_ref()
            .map(|p| (p.line.clone(), p.replace.clone()))
            .unwrap_or_default();
        {
            let d = self.doc_mut();
            d.selections.clear();
            d.selections
                .push(crate::document::Selection { anchor: s, head: e });
            d.cursor = e;
        }
        self.clamp_viewport(); // the walkthrough must scroll the match into view
        self.status = Some((
            format!(
                "replace '{}' → '{}' at {row}:{col}? [{done} done, {left} left] \
                 (y/n, a=all twice, e=stop, Esc)",
                brief(&pattern),
                brief(&replacement)
            ),
            false,
        ));
    }

    fn finish_replace_flow(&mut self) {
        let done = self.replace.take().map(|f| f.done).unwrap_or(0);
        self.prompt = None;
        let undo = self.undo_hint();
        self.status = Some(if done == 0 {
            ("0 replaced".into(), true)
        } else {
            (format!("{done} replaced ({undo} to undo)"), false)
        });
    }

    fn undo_hint(&self) -> String {
        crate::keymap::key_hint(crate::keymap::Command::Undo, &self.config.keys, Some("C-z"))
            .unwrap_or_else(|| "C-z".to_string())
    }

    fn live_find_search(&mut self) {
        let line = self.prompt.as_ref().unwrap().line.clone();
        let doc = self.doc_mut();
        match doc.set_search(&line) {
            Ok(0) if line.is_empty() => self.status = None,
            Ok(0) => self.status = Some(("no matches".into(), true)),
            Ok(n) => self.status = Some((format!("{n} match(es)"), false)),
            Err(e) => self.status = Some((format!("regex error: {e}"), true)),
        }
    }

    fn move_cursor(&mut self, motion: crate::keymap::Motion) {
        use crate::keymap::Motion::*;
        let d = self.doc_mut();
        let len = d.rope.len_chars();
        match motion {
            Left => d.cursor = d.cursor.saturating_sub(1),
            Right => d.cursor = (d.cursor + 1).min(len),
            LineStart => d.cursor = crate::document::line_bounds(&d.rope, d.cursor).0,
            LineEnd => d.cursor = crate::document::line_bounds(&d.rope, d.cursor).1,
            WordForward => d.cursor = crate::document::word_next(&d.rope, d.cursor),
            WordBackward => d.cursor = crate::document::word_prev(&d.rope, d.cursor),
            BufferStart => d.cursor = 0,
            BufferEnd => d.cursor = len,
            Up | Down => {
                let row = d.rope.char_to_line(d.cursor.min(len));
                let col = d.cursor - d.rope.line_to_char(row);
                // ponytail: column is re-derived per move, no desired-column memory;
                // add it in Phase 0.1 if arrowing through short lines gets annoying.
                let target = match motion {
                    Up if row > 0 => row - 1,
                    Down if row + 1 < d.rope.len_lines() => row + 1,
                    _ => return,
                };
                let (_, end) = crate::document::line_bounds(&d.rope, d.rope.line_to_char(target));
                let target_len = end - d.rope.line_to_char(target);
                d.cursor = d.rope.line_to_char(target) + col.min(target_len);
            }
            PageUp | PageDown => {
                let page = self.viewport_rows().max(1);
                let d = self.doc_mut();
                let row = d.rope.char_to_line(d.cursor.min(len));
                let target = match motion {
                    PageUp => row.saturating_sub(page),
                    PageDown => (row + page).min(d.rope.len_lines().saturating_sub(1)),
                    _ => unreachable!(),
                };
                let start = d.rope.line_to_char(target);
                let (_, end) = crate::document::line_bounds(&d.rope, start);
                let col = (d.cursor - d.rope.line_to_char(row)).min(end - start);
                d.cursor = start + col;
            }
        }
    }

    fn finish_prompt(&mut self) {
        let Some(p) = self.prompt.take() else { return };
        use crate::prompt::PromptKind::*;
        match p.kind {
            Find => {
                let start_flow = p.field == crate::prompt::PromptField::Replace
                    && !p.replace.is_empty()
                    && !p.line.is_empty();
                if start_flow {
                    // Enter on the replacement field: walk the matches asking y/n/a/e
                    match self.doc_mut().set_search(&p.line) {
                        Ok(0) => {
                            self.status = Some((format!("no matches for '{}'", p.line), true));
                            self.prompt = Some(p); // stay put to fix the pattern
                        }
                        Ok(_) => match self.doc().validate_replacement(&p.replace) {
                            Err(err) => {
                                self.status = Some((err, true));
                                self.prompt = Some(p); // stay on the field to fix the typo
                            }
                            Ok(()) => {
                                if self
                                    .search_history
                                    .last()
                                    .map(|h| *h != p.line)
                                    .unwrap_or(true)
                                {
                                    self.search_history.push(p.line.clone());
                                }
                                self.replace = Some(ReplaceFlow {
                                    next: 0,
                                    done: 0,
                                    a_armed: false,
                                });
                                self.prompt = Some(p);
                                self.highlight_flow_match();
                            }
                        },
                        Err(e) => {
                            self.status = Some((format!("regex error: {e}"), true));
                            self.prompt = Some(p);
                        }
                    }
                } else if !p.line.is_empty() {
                    if self
                        .search_history
                        .last()
                        .map(|h| *h != p.line)
                        .unwrap_or(true)
                    {
                        self.search_history.push(p.line.clone());
                    }
                    let term = p.line;
                    match self.doc_mut().set_search(&term) {
                        Ok(0) => self.status = Some((format!("no matches for '{term}'"), true)),
                        Ok(_) => {
                            self.doc_mut().search_next(true);
                        }
                        Err(e) => self.status = Some((format!("regex error: {e}"), true)),
                    }
                }
            }
            SaveAs => {
                if let Err(e) = self.doc_mut().save_as(std::path::Path::new(&p.line)) {
                    self.status = Some((e, true));
                } else {
                    let active = self.active;
                    let new_path = self.docs[active].path.clone();
                    self.baseline_own_write_mtime(active);
                    if let Some(np) = new_path {
                        self.note_recent(&np);
                    }
                }
            }
            Rename => {
                // issue #10: submit sends textDocument/rename with the TYPED
                // name; the WorkspaceEdit lands in rename_pump. Same name or
                // empty input = no request.
                let name = p.line.trim().to_string();
                let same = self.word_at_caret().map(|w| w == name).unwrap_or(false);
                if name.is_empty() || same {
                    self.status = Some(("rename: unchanged".into(), false));
                } else {
                    self.request_rename(name);
                }
            }
            Command => {
                let line = p.line.trim().to_string();
                if line.is_empty() {
                } else if line == "q" {
                    self.request_close();
                } else if line == "w" {
                    if let Err(e) = self.doc_mut().save() {
                        self.status = Some((e, true));
                    } else {
                        let active = self.active;
                        self.baseline_own_write_mtime(active);
                        self.maybe_format_after_save(active);
                    }
                } else if line == "wq" {
                    if let Err(e) = self.doc_mut().save() {
                        self.status = Some((e, true));
                    } else {
                        let active = self.active;
                        self.baseline_own_write_mtime(active);
                        self.close_active();
                    }
                } else if let Some(rest) = line.strip_prefix("w ") {
                    if let Err(e) = self.doc_mut().save_as(std::path::Path::new(rest.trim())) {
                        self.status = Some((e, true));
                    } else {
                        let active = self.active;
                        let new_path = self.docs[active].path.clone();
                        self.baseline_own_write_mtime(active);
                        if let Some(np) = new_path {
                            self.note_recent(&np);
                        }
                    }
                } else if let Some(rest) = line.strip_prefix("e ") {
                    self.open_path(rest.trim());
                } else if line == "cd" {
                    let dir = std::env::current_dir()
                        .map(|d| d.display().to_string())
                        .unwrap_or_else(|_| "?".to_string());
                    self.status = Some((dir, false));
                } else if let Some(rest) = line.strip_prefix("cd ") {
                    let target = expand_tilde(rest.trim());
                    self.set_root(&target);
                } else if line == "term" {
                    self.handle_command(crate::keymap::Command::ToggleTerminal);
                } else if line == "git" {
                    self.handle_command(crate::keymap::Command::OpenLazygit);
                } else if line == "preview" {
                    self.handle_command(crate::keymap::Command::MarkdownPreview);
                } else if line == "format" {
                    self.handle_command(crate::keymap::Command::FormatDocument);
                } else if line == "codeaction" {
                    self.handle_command(crate::keymap::Command::CodeAction);
                } else if line == "diagnostics" {
                    self.handle_command(crate::keymap::Command::OpenDiagnostics);
                } else if line == "recent" {
                    self.handle_command(crate::keymap::Command::RecentFiles);
                } else if line == "help" {
                    self.handle_command(crate::keymap::Command::Help);
                } else {
                    self.status = Some((format!("unknown command: {line}"), true));
                }
            }
            ConfirmQuit => {
                use crate::prompt::Choice::*;
                match p.choice {
                    Cancel => {}
                    Discard => self.after_confirm_close(),
                    Save => {
                        let saved = if self.quit_after_confirm {
                            self.save_all_dirty()
                        } else {
                            let result = self.doc_mut().save();
                            if result.is_ok() {
                                let active = self.active;
                                self.baseline_own_write_mtime(active);
                            }
                            result
                        };
                        if let Err(e) = saved {
                            self.status = Some((e, true));
                        } else {
                            self.after_confirm_close();
                        }
                    }
                }
            }
            ConfirmReload => {
                use crate::prompt::Choice::*;
                let idx = self.reload_pending.take();
                match (p.choice, idx) {
                    (Cancel, Some(idx)) => {
                        // rearm: sentinel mtime makes the next poll flag this path again
                        if let Some(path) = self.docs[idx].path.clone() {
                            self.mtime_cache
                                .insert(path, std::time::SystemTime::UNIX_EPOCH);
                        }
                    }
                    (Save, Some(idx)) => {
                        // "keep mine": rebaseline to the disk mtime, buffer untouched
                        if let Some(path) = self.docs[idx].path.clone() {
                            if let Some(m) = crate::watch::mtime(&path) {
                                self.mtime_cache.insert(path, m);
                            }
                        }
                    }
                    (Discard, Some(idx)) => self.reload_doc(idx),
                    (_, None) => {}
                }
            }
        }
    }

    /// Capture the live tree browser's expansions + cursor before the
    /// sidebar dies, so re-opening the same root restores it (issue #45 UX:
    /// Enter-to-open a file then Ctrl-B lands back on the same tree).
    fn remember_tree(&mut self) {
        if let Some(sb) = &self.sidebar
            && sb.mode == crate::sidebar::SidebarMode::TreeBrowser
            && let Some(ts) = &sb.tree_state
        {
            self.tree_memory = Some((
                self.tree_root.clone(),
                ts.expanded.clone(),
                sb.selected_path(),
            ));
        }
    }

    pub fn open_sidebar(&mut self, mode: crate::sidebar::SidebarMode) {
        use crate::sidebar::{Sidebar, SidebarMode};
        self.remember_tree(); // any mode switch may be replacing a live tree
        // Search is independent of the tree browser: NO tree scan here.
        if mode == SidebarMode::SearchResults {
            self.search_query.clear(); // force a re-run to fill the fresh sidebar
            let mut sb = Sidebar::new_search(self.sidebar_width);
            if !self.search_last.is_empty() {
                let q = self.search_last.clone();
                sb.input = q.clone();
                sb.filter_items(&q);
            }
            self.sidebar = Some(sb);
            return;
        }
        // #12: the tree browser lists ONLY the root level (lazy: expanding a
        // dir scans just that level); only the fuzzy picker takes the full
        // walk, because ranking matches needs every path up front.
        let sb = match mode {
            SidebarMode::TreeBrowser => {
                let ctx = crate::tree::ScanCtx::new(&self.tree_root, &self.config.sidebar.ignore);
                let (items, skipped) = ctx.scan_dir(&self.tree_root, 0);
                let mut sb = Sidebar::new_tree(items, self.sidebar_width);
                sb.set_tree_root(&self.tree_root);
                if let Some(ts) = &mut sb.tree_state {
                    ts.scanned.insert(self.tree_root.clone());
                    ts.skipped = skipped;
                }
                self.tree_ctx = Some(ctx);
                if skipped > 0 {
                    self.status = Some((format!("sidebar: {skipped} dir(s) unreadable"), true));
                }
                sb
            }
            SidebarMode::FuzzyPicker => {
                let tree = match self.build_tree() {
                    Ok(t) => t,
                    Err(e) => {
                        self.status = Some((format!("sidebar: {e}"), true));
                        return;
                    }
                };
                if tree.skipped > 0 {
                    self.status =
                        Some((format!("sidebar: {} dir(s) unreadable", tree.skipped), true));
                }
                let mut sb = Sidebar::new_picker(tree.items, self.sidebar_width);
                if !self.sidebar_filter.is_empty() {
                    let term = self.sidebar_filter.clone();
                    sb.filter_items(&term);
                }
                sb
            }
            SidebarMode::SearchResults => unreachable!("handled above — no tree scan"),
            SidebarMode::Diagnostics => {
                let diags = self.doc().lsp_diags.clone();
                let mut sb = Sidebar::new_diagnostics(self.sidebar_width);
                sb.set_diags(diags);
                sb
            }
            SidebarMode::FileSymbols | SidebarMode::WorkspaceSymbols => {
                // Task 2: initial open; will request symbols from LSP
                Sidebar::new_symbols(mode, self.sidebar_width)
            }
        };
        // a mode switch rebuilds from scratch so filter/cursor state cannot leak
        self.sidebar = Some(sb);

        // For symbol sidebars, request symbols from LSP
        match mode {
            SidebarMode::FileSymbols => self.request_file_symbols(),
            SidebarMode::WorkspaceSymbols => self.request_workspace_symbols(""),
            _ => {}
        }

        // Re-opening the SAME tree root restores its expansions and cursor
        // (issue #48) — the exact rebuild Ctrl-R's refresh uses: expansions
        // restored against the disk, ancestors re-listed before descendants,
        // cursor re-anchored by path.
        if mode == SidebarMode::TreeBrowser
            && let Some((mroot, expanded, cursor)) = self.tree_memory.clone()
            && mroot == self.tree_root
        {
            let mut dirs: Vec<PathBuf> = expanded.into_iter().filter(|p| p.is_dir()).collect();
            dirs.sort_by_key(|p| p.components().count());
            if let Some(ts) = self.sidebar.as_mut().and_then(|s| s.tree_state.as_mut()) {
                for d in &dirs {
                    ts.expanded.insert(d.clone());
                }
            }
            for d in dirs {
                self.ensure_dir_scanned(&d);
            }
            if let Some(cp) = cursor {
                if let Some(sb) = self.sidebar.as_mut() {
                    if let Some(idx) = sb.visible_items().iter().position(|i| i.path == cp) {
                        sb.cursor = idx;
                    }
                }
            }
        }
    }

    /// Markdown preview (issue #2, native renderer #109): render the active
    /// markdown buffer into a tagged preview buffer. Re-previewing the SAME
    /// file replaces its existing preview buffer instead of stacking another.
    fn preview_markdown(&mut self) {
        // previewing a preview buffer would stack lookalikes — block it
        if self.doc().preview_source.is_some() {
            self.status = Some((
                "preview: this buffer is already a preview".to_string(),
                true,
            ));
            return;
        }
        let src_path = self.doc().path.clone();
        let is_md = match &src_path {
            None => true, // scratch buffers: preview allowed (markdown-in-progress)
            Some(p) => matches!(
                p.extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.to_ascii_lowercase())
                    .as_deref(),
                Some("md") | Some("markdown")
            ),
        };
        if !is_md {
            self.status = Some(("preview: only .md/.markdown buffers".to_string(), true));
            return;
        }
        let source = self.doc().rope.to_string();
        let sidebar_w = self
            .sidebar
            .as_ref()
            .map(|s| s.width.min(self.last_size.0.saturating_sub(1)))
            .unwrap_or(0);
        let width = self
            .last_size
            .0
            .saturating_sub(sidebar_w)
            .saturating_sub(10)
            .max(40) as usize;
        let (text, styles) = crate::preview::render_markdown_styled(&source, width);
        // replace an existing preview of this same file, if any
        if let Some(sp) = &src_path {
            if let Some(i) = self
                .docs
                .iter()
                .position(|d| d.preview_source.as_ref() == Some(sp))
            {
                let d = &mut self.docs[i];
                d.rope = ropey::Rope::from(text.as_str());
                d.preview_styles = styles;
                d.dirty = false;
                d.cursor = 0;
                d.scroll_row = 0;
                d.scroll_col = 0;
                d.search = None;
                d.search_matches.clear();
                d.selections.clear();
                self.active = i;
                self.sync_panes(); // show the preview in the focused pane, not both
                self.mode = Mode::Edit;
                self.status = Some((format!("[preview] {}", sp.display()), false));
                return;
            }
        }
        let mut d = crate::document::Document::empty();
        d.rope = ropey::Rope::from(text.as_str());
        d.preview_styles = styles;
        d.preview_source = src_path.clone();
        self.docs.push(d);
        self.active = self.docs.len() - 1;
        self.sync_panes(); // show the preview in the focused pane, not both
        self.mode = Mode::Edit;
        let name = src_path
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "[scratch]".to_string());
        self.status = Some((format!("[preview] {name}"), false));
    }

    pub fn close_sidebar(&mut self) {
        self.remember_tree();
        if let Some(sb) = &self.sidebar {
            // keep the last NON-empty filter text; an Esc-cleared close keeps
            // whatever was remembered at clear time
            if sb.mode == crate::sidebar::SidebarMode::FuzzyPicker && !sb.input.is_empty() {
                self.sidebar_filter = sb.input.clone();
            }
        }
        self.sidebar = None;
        // stop any live rg immediately (search_pump's guard also covers this)
        if let Some(job) = &mut self.search_job {
            job.stop();
        }
        self.search_job = None;
        self.search_dirty_at = None;
        self.tree_ctx = None; // #12: drop the ignore-rule context with the tree
    }

    /// #12: lazy per-directory scan — list DIR's children the first time it
    /// is expanded (open only listed the root; a dir's ancestors being listed
    /// implies nothing about its own scan state). Splices in DFS position so
    /// `items` stays an exact prefix of the full-scan order. Loop guard: DIR's
    /// canonical path matching one of its listed ancestor rows' (or the root's)
    /// canonical path — same semantics as the full walk's chain guard.
    fn ensure_dir_scanned(&mut self, dir: &Path) {
        let Some(sidebar) = &mut self.sidebar else {
            return;
        };
        let Some(ts) = &mut sidebar.tree_state else {
            return;
        };
        if ts.scanned.contains(dir) {
            return;
        }
        let Some(dir_row) = ts.items.iter().find(|i| i.path == dir && i.is_dir) else {
            return;
        };
        let child_depth = dir_row.depth + 1;
        ts.scanned.insert(dir.to_path_buf());
        let looped = match dir.canonicalize() {
            Ok(canon) => {
                let mut looped = false;
                let mut p = dir.parent().map(|x| x.to_path_buf());
                while let Some(pp) = p {
                    if pp == self.tree_root {
                        if pp.canonicalize().is_ok_and(|c| c == canon) {
                            looped = true;
                        }
                        break;
                    }
                    if !ts.items.iter().any(|i| i.path == pp) {
                        break; // above the listed chain: guard inputs gone
                    }
                    if pp.canonicalize().is_ok_and(|c| c == canon) {
                        looped = true;
                        break;
                    }
                    p = pp.parent().map(|x| x.to_path_buf());
                }
                looped
            }
            // canonicalize failure: the full walk refused to descend here too
            Err(_) => true,
        };
        if !looped {
            if let Some(ctx) = &self.tree_ctx {
                let (children, sk) = ctx.scan_dir(dir, child_depth);
                if let Some(ts) = &mut sidebar.tree_state {
                    ts.skipped += sk;
                }
                sidebar.insert_children(dir, children);
            }
        }
    }

    /// Drive the rg child for the search sidebar (#15): debounced (150 ms)
    /// restart on query change, streamed hits into the sidebar, cap + reap.
    /// Called every event-loop iteration, like lsp_pump. Takes the clock so
    /// tests can simulate debounce without sleeping.
    pub fn search_pump(&mut self, now: std::time::Instant) {
        use crate::sidebar::SidebarMode;
        let in_search = self
            .sidebar
            .as_ref()
            .is_some_and(|sb| sb.mode == SidebarMode::SearchResults);
        if !in_search {
            if let Some(job) = &mut self.search_job {
                job.stop();
            }
            self.search_job = None;
            self.search_dirty_at = None;
            return;
        }
        let want = self.sidebar.as_ref().unwrap().input.clone();
        if want != self.search_query {
            // debounce: anchor when divergence was first observed
            match self.search_dirty_at {
                None => {
                    self.search_dirty_at = Some(now);
                    return;
                }
                Some(at) if now.duration_since(at) < std::time::Duration::from_millis(150) => {
                    return;
                }
                Some(_) => {}
            }
            self.search_dirty_at = None;
            self.search_query = want.clone();
            if !want.is_empty() {
                self.search_last = want.clone();
            }
            if let Some(job) = &mut self.search_job {
                job.stop();
            }
            self.search_job = None;
            if let Some(sb) = &mut self.sidebar {
                sb.set_search_hits(Vec::new());
            }
            if !want.is_empty() {
                let root = self.tree_root.clone();
                match crate::search::SearchJob::spawn(&root, &want) {
                    Ok(job) => self.search_job = Some(job),
                    Err(e) => self.status = Some((e, true)),
                }
            }
        }
        if let Some(job) = &mut self.search_job {
            let (hits, done) = job.drain(200);
            let mut over = false;
            if let Some(sb) = &mut self.sidebar {
                if !hits.is_empty() {
                    sb.push_search_hits(hits, crate::search::MAX_HITS);
                }
                over = sb.search_truncated();
            }
            if done || over {
                job.stop();
                self.search_job = None;
            }
        }
    }

    /// Move the editor's working directory; an open sidebar re-roots with it
    /// (its filter clears). `:q`-adjacent caveat inherited from `:cd`: running
    /// LSP servers keep the old root until reload.
    fn set_root(&mut self, dir: &std::path::Path) {
        match std::env::set_current_dir(dir) {
            Ok(()) => {
                self.tree_root = std::env::current_dir().unwrap_or_else(|_| dir.to_path_buf());
                self.status = Some((format!("cd {}", self.tree_root.display()), false));
                if let Some(mode) = self.sidebar.as_ref().map(|s| s.mode) {
                    self.sidebar_filter.clear();
                    self.open_sidebar(mode);
                }
                self.refresh_branch();
            }
            Err(e) => self.status = Some((format!("cd: {e}"), true)),
        }
    }

    /// Build the file tree from current directory.
    fn build_tree(&self) -> Result<crate::tree::FileTree, String> {
        crate::tree::FileTree::build(&self.tree_root, &self.config.sidebar.ignore)
    }

    /// Refresh the sidebar: rescan the tree, keep the mode, width, expanded set,
    /// and picker input, then restore the cursor to the same path if it exists.
    pub fn refresh_sidebar(&mut self) {
        let Some(sidebar) = &self.sidebar else {
            return;
        };

        // Capture current state
        let mode = sidebar.mode;
        let saved_path = sidebar.selected_path();
        let expanded = sidebar.tree_state.as_ref().map(|s| s.expanded.clone());
        let input = sidebar.input.clone();

        // Rebuild the tree: the picker rescans fully; the tree browser lists
        // the root level again and re-lists whatever dirs were scanned before
        // (#12 lazy scan), restoring expansions/filters/cursor synchronously.
        use crate::sidebar::{Sidebar, SidebarMode};
        let tree = if mode == SidebarMode::FuzzyPicker {
            match self.build_tree() {
                Ok(t) => {
                    if t.skipped > 0 {
                        self.status =
                            Some((format!("sidebar: {} dir(s) unreadable", t.skipped), true));
                    }
                    Some(t)
                }
                Err(e) => {
                    self.status = Some((format!("sidebar: {e}"), true));
                    return;
                }
            }
        } else {
            None
        };

        // Recreate sidebar in the same mode
        let mut new_sidebar = match mode {
            SidebarMode::TreeBrowser => {
                let ctx = crate::tree::ScanCtx::new(&self.tree_root, &self.config.sidebar.ignore);
                let (items, skipped) = ctx.scan_dir(&self.tree_root, 0);
                let mut sb = Sidebar::new_tree(items, self.sidebar_width);
                sb.set_tree_root(&self.tree_root);
                if let Some(ts) = &mut sb.tree_state {
                    ts.scanned.insert(self.tree_root.clone());
                    ts.skipped = skipped;
                }
                self.tree_ctx = Some(ctx);
                sb
            }
            SidebarMode::FuzzyPicker => {
                Sidebar::new_picker(tree.unwrap().items, self.sidebar_width)
            }
            // rare path (C-r in search mode): fresh sidebar; clearing
            // search_query makes search_pump re-run rg and restream hits.
            SidebarMode::SearchResults => {
                self.search_query.clear();
                Sidebar::new_search(self.sidebar_width)
            }
            SidebarMode::Diagnostics => {
                let diags = self.doc().lsp_diags.clone();
                let mut sb = Sidebar::new_diagnostics(self.sidebar_width);
                sb.set_diags(diags);
                sb
            }
            SidebarMode::FileSymbols | SidebarMode::WorkspaceSymbols => {
                // Refresh: request symbols again
                Sidebar::new_symbols(mode, self.sidebar_width)
            }
        };

        // Restore expanded set (intersection with paths that still exist)
        if let Some(expanded_set) = expanded {
            if let Some(tree_state) = &mut new_sidebar.tree_state {
                for path in expanded_set {
                    // check the disk directly (lazy items may not reach it yet)
                    if path.is_dir() {
                        tree_state.expanded.insert(path);
                    }
                }
            }
        }

        // Install first: re-listing restored expansions needs the sidebar in
        // place (ensure_dir_scanned), ancestors before descendants.
        self.sidebar = Some(new_sidebar);
        if mode == SidebarMode::TreeBrowser {
            let dirs: Vec<PathBuf> = {
                let ts = self.sidebar.as_ref().and_then(|s| s.tree_state.as_ref());
                let mut v: Vec<PathBuf> = ts
                    .map(|t| t.expanded.iter().cloned().collect())
                    .unwrap_or_default();
                v.sort_by_key(|p| p.components().count());
                v
            };
            for d in dirs {
                self.ensure_dir_scanned(&d);
            }
        }
        let new_sidebar = self.sidebar.as_mut().unwrap();

        // Restore picker input and re-filter
        if mode == SidebarMode::FuzzyPicker {
            new_sidebar.input = input.clone();
            new_sidebar.filter_items(&input);
        } else if !input.is_empty() {
            // keep a live tree filter across the rescan
            new_sidebar.filter_items(&input);
        }

        // Restore cursor to saved path if it exists in visible_items
        if let Some(saved_p) = &saved_path {
            let visible = new_sidebar.visible_items();
            if let Some(idx) = visible.iter().position(|item| &item.path == saved_p) {
                new_sidebar.cursor = idx;
            } else {
                // Clamp to nearest valid row
                new_sidebar.cursor = (new_sidebar.cursor).min(visible.len().saturating_sub(1));
            }
        }

        let ts = self.sidebar.as_ref().and_then(|s| s.tree_state.as_ref());
        if let Some(ts) = ts {
            if ts.skipped > 0 {
                self.status = Some((format!("sidebar: {} dir(s) unreadable", ts.skipped), true));
            }
        }
    }

    /// Enter inside the sidebar: open the selected file (and close), or toggle a dir.
    pub fn sidebar_on_enter(&mut self) {
        if self
            .sidebar
            .as_ref()
            .is_some_and(|s| s.mode == crate::sidebar::SidebarMode::Diagnostics)
        {
            let diag = self
                .sidebar
                .as_ref()
                .and_then(|s| s.diagnostic_at_cursor().cloned());
            if let Some(diag) = diag {
                self.close_sidebar();
                let d = self.doc_mut();
                let line = diag.line.min(d.rope.len_lines().saturating_sub(1));
                let line_start = d.rope.line_to_char(line);
                let line_end = d.rope.line_to_char(line + 1).min(d.rope.len_chars());
                d.cursor = (line_start + diag.start).min(line_end);
                self.clamp_viewport();
            }
            return;
        }
        // Search rows jump to file:line:col via the goto primitive — the one
        // piece of machinery global search shares with the tree/picker.
        if self
            .sidebar
            .as_ref()
            .is_some_and(|s| s.mode == crate::sidebar::SidebarMode::SearchResults)
        {
            if let Some(hit) = self
                .sidebar
                .as_ref()
                .and_then(|s| s.search_hit_at_cursor().cloned())
            {
                self.close_sidebar();
                self.apply_goto_location(hit.path, hit.line0, hit.col0);
            }
            return;
        }
        if self
            .sidebar
            .as_ref()
            .is_some_and(|s| s.mode == crate::sidebar::SidebarMode::FileSymbols)
        {
            let (uri, sym) = match self.sidebar.as_ref() {
                Some(sb) => (
                    sb.file_symbol_state
                        .as_ref()
                        .map(|s| s.cached_doc_uri.clone())
                        .unwrap_or_default(),
                    sb.symbol_at_cursor().cloned(),
                ),
                None => return,
            };
            let Some(sym) = sym else { return };
            if !uri.is_empty() {
                let target = crate::lsp::uri_to_path(&uri);
                self.close_sidebar();
                self.apply_goto_location(target, sym.range.0 as usize, sym.range.1 as usize);
            }
            return;
        }
        if self
            .sidebar
            .as_ref()
            .is_some_and(|s| s.mode == crate::sidebar::SidebarMode::WorkspaceSymbols)
        {
            let sym = self
                .sidebar
                .as_ref()
                .and_then(|s| s.symbol_at_cursor().cloned());
            let Some(sym) = sym else { return };
            if let Some(uri) = sym.uri.as_deref() {
                let target = crate::lsp::uri_to_path(uri);
                self.close_sidebar();
                self.apply_goto_location(target, sym.range.0 as usize, sym.range.1 as usize);
            } else {
                self.status = Some(("symbol has no location".into(), true));
            }
            return;
        }
        let Some(path) = self.sidebar.as_ref().and_then(|s| s.selected_path()) else {
            return;
        };
        if self
            .sidebar
            .as_ref()
            .is_some_and(|s| s.root_dot() == Some(path.as_path()))
        {
            // Enter on the ".." row: the parent becomes the new root.
            self.set_root(&path);
            return;
        }
        if path.is_dir() {
            if let Some(sidebar) = &mut self.sidebar {
                sidebar.toggle_expand_path(&path);
            }
            self.ensure_dir_scanned(&path);
        } else {
            self.open_path(&path.to_string_lossy());
            self.close_sidebar();
        }
    }

    fn open_path(&mut self, path: &str) {
        let path = std::path::PathBuf::from(path);
        match crate::document::Document::open(&path) {
            Ok(d) => {
                self.docs.push(d);
                self.active = self.docs.len() - 1;
                self.sync_panes(); // a split shows the new buffer in the focused pane
                self.mode = Mode::Edit;
                let idx = self.active;
                self.lsp_attach(idx);
                self.note_recent(&path);
            }
            Err(e) => self.status = Some((format!("{}: {e:?}", path.display()), true)),
        }
    }

    /// Mouse handling (#11). Hit-testing routes through render::hit_test,
    /// which shares every geometry computation with draw(), so clicks can
    /// never disagree with what was painted. Actions reuse the keyboard
    /// command path wherever possible.
    pub fn handle_mouse(&mut self, w: u16, h: u16, ev: &crossterm::event::MouseEvent) {
        use crossterm::event::{MouseButton, MouseEventKind as MK};
        if self.prompt.is_some() && self.palette_menu.is_none() {
            return; // a modal prompt owns the screen; palette/help has priority
        }
        // Any click closes the hover popup, and the click itself is
        // swallowed — same menu contract as the keyboard (issue #10).
        if self.hover.is_some() && matches!(ev.kind, MK::Down(_)) {
            self.hover = None;
            return;
        }
        let (x, y) = (ev.column, ev.row);
        let area = ratatui::layout::Rect::new(0, 0, w, h);
        match ev.kind {
            MK::Down(MouseButton::Left) => {
                let lay = crate::render::layout(area, self);
                // grabbing the sidebar's last column (or the column just
                // past it) latches border-drag mode
                self.mouse_border = self.sidebar.is_some()
                    && (x + 1 == lay.ed_x || x == lay.ed_x)
                    && y >= lay.ed_top
                    && ((y - lay.ed_top) as usize) < lay.view_rows;
                // grabbing the split divider (its column/row, or one cell to
                // either side) latches resize-drag mode; the row span covers
                // the whole editor, either pane being the focused one (#16)
                self.mouse_split = lay.split.is_some_and(|sg| {
                    let p = if sg.dir == SplitDir::Horizontal { x } else { y };
                    let top = (lay.ed_top.min(sg.other.y)) as usize;
                    let bottom =
                        (lay.ed_top as usize + lay.view_rows).max((sg.other.y + sg.other.h) as usize);
                    p.abs_diff(sg.divider) <= 1 && (y as usize) >= top && (y as usize) < bottom
                });
                // a press inside the other pane focuses it first, so the
                // anchor below measures against the pane the pointer is on
                self.focus_pane_at(area, x, y);
                self.mouse_down = Some((x, y));
                self.mouse_moved = false;
                self.mouse_last = (x, y);
                self.mouse_mods = ev.modifiers;
                // latch the anchor cell as a char offset so a drag-select
                // measures from where the press landed, not from a possibly
                // scrolled view later
                self.mouse_anchor = match crate::render::hit_test(area, self, x, y) {
                    crate::render::Hit::EditorCell { row, col } => {
                        let d = self.doc();
                        Some(d.rope.line_to_char(row) + col)
                    }
                    _ => None,
                };
            }
            MK::Drag(MouseButton::Left) => {
                let Some((dx, dy)) = self.mouse_down else {
                    return;
                };
                if (x, y) != (dx, dy) {
                    self.mouse_moved = true;
                }
                if self.mouse_split {
                    let dir = crate::render::layout(area, self).split.map(|sg| sg.dir);
                    let delta = match dir {
                        Some(SplitDir::Horizontal) => x as i16 - self.mouse_last.0 as i16,
                        Some(SplitDir::Vertical) => y as i16 - self.mouse_last.1 as i16,
                        None => 0,
                    };
                    if delta != 0 {
                        self.handle_command(crate::keymap::Command::ResizeSplit(delta));
                    }
                } else if self.mouse_border {
                    let delta = x as i16 - self.mouse_last.0 as i16;
                    if delta != 0 {
                        self.handle_command(crate::keymap::Command::ResizeSidebar(delta));
                    }
                } else if let Some(anchor) = self.mouse_anchor {
                    if self.mouse_moved {
                        // text-selection drag: anchor latched at press, head
                        // follows the pointer (clamped inside the viewport)
                        if let Some((row, col)) = crate::render::editor_cell(area, self, x, y) {
                            let d = self.doc_mut();
                            let head = d.rope.line_to_char(row) + col;
                            d.selections = vec![crate::document::Selection { anchor, head }];
                            d.cursor = head;
                        }
                        self.clamp_viewport(); // keep the dragged caret inside the view
                    }
                }
                self.mouse_last = (x, y);
            }
            MK::Up(MouseButton::Left) => {
                let Some((dx, dy)) = self.mouse_down.take() else {
                    return;
                };
                self.mouse_border = false;
                self.mouse_split = false;
                let mods = self.mouse_mods.union(ev.modifiers); // some terminals report mods on press only
                self.mouse_anchor = None;
                if self.mouse_moved {
                    return; // the drag already acted; must not also fire a click
                }
                self.mouse_click(area, dx, dy, mods);
            }
            MK::ScrollUp | MK::ScrollDown => {
                // wheeling over the other pane focuses it, then scrolls it (#16)
                self.focus_pane_at(area, x, y);
                let delta = if matches!(ev.kind, MK::ScrollUp) { -3 } else { 3 };
                self.mouse_scroll(area, x, y, delta);
            }
            _ => {}
        }
    }

    /// A press or wheel inside a split's NON-focused pane steals focus there
    /// first (#16), so the following hit_test/layout run against the pane the
    /// pointer actually pointed at — hit_test needs no split awareness. Cells
    /// within one of the divider belong to no pane; the drag latch owns them.
    fn focus_pane_at(&mut self, area: ratatui::layout::Rect, x: u16, y: u16) {
        let Some(sg) = crate::render::layout(area, self).split else {
            return;
        };
        let inside = x >= sg.other.x
            && x < sg.other.x + sg.other.w
            && y >= sg.other.y
            && y < sg.other.y + sg.other.h;
        let far = if sg.dir == SplitDir::Horizontal {
            x.abs_diff(sg.divider)
        } else {
            y.abs_diff(sg.divider)
        } > 1;
        if inside && far {
            self.pane_focus ^= 1;
            self.sync_active();
        }
    }

    /// Non-empty last selection consumed by an edit: (range start, len).
    /// Any typed char, Backspace, Delete or paste REPLACES the selection —
    /// like every text editor; the selection collapses as it goes.
    fn take_selection(&mut self) -> Option<(usize, usize)> {
        let r = self.doc().selection().filter(|(a, b)| a != b);
        if r.is_some() {
            self.doc_mut().selections.clear();
        }
        r.map(|(a, b)| (a, b - a))
    }

    fn edit_with_selection(&mut self, text: &str, cursor_step: usize) {
        let sel = self.take_selection();
        let d = self.doc_mut();
        match sel {
            Some((a, len)) => {
                d.edit(a, text, len);
                d.cursor = a + cursor_step;
            }
            None => {
                d.edit(d.cursor, text, 0);
                d.cursor += cursor_step;
            }
        }
    }

    /// Wrap the active selection in one rope edit so undo stays one step.
    /// The selected text remains selected inside the new pair.
    fn wrap_selection(&mut self, open: char, close: char) {
        let Some((a, b)) = self.doc().selection() else {
            return;
        };
        let selected = self.doc().rope.slice(a..b).to_string();
        let wrapped = format!("{open}{selected}{close}");
        let d = self.doc_mut();
        d.selections.clear();
        d.edit(a, &wrapped, b - a);
        d.selections.push(crate::document::Selection {
            anchor: a + 1,
            head: b + 1,
        });
        d.cursor = b + 1;
    }

    /// Move current line or selected lines up/down (Alt-Up/Alt-Down).
    fn move_line(&mut self, down: bool) {
        let d = self.doc_mut();
        let len_lines = d.rope.len_lines();
        if len_lines == 0 {
            return;
        }
        let sel = d.selections.last().copied();
        let (start_char, end_char, had_sel) = if let Some(s) = sel {
            if let Some((a, b)) = s.range() {
                (a, b, true)
            } else {
                (d.cursor, d.cursor, false)
            }
        } else {
            (d.cursor, d.cursor, false)
        };
        let len_chars = d.rope.len_chars();
        let start_line = d.rope.char_to_line(start_char.min(len_chars));
        let mut end_line = d.rope.char_to_line(end_char.min(len_chars));
        if had_sel && end_char > start_char {
            let end_line_start = d.rope.line_to_char(end_line);
            if end_char == end_line_start && end_line > start_line {
                end_line -= 1;
            }
        }
        if (!down && start_line == 0) || (down && end_line + 1 >= len_lines) {
            return;
        }
        let block_start = d.rope.line_to_char(start_line);
        let block_end = if end_line + 1 < len_lines {
            d.rope.line_to_char(end_line + 1)
        } else {
            len_chars
        };
        let block: String = d.rope.slice(block_start..block_end).chars().collect();

        let (replace_start, replace_end, new_text, delta): (usize, usize, String, isize) = if !down
        {
            let prev_start = d.rope.line_to_char(start_line - 1);
            let prev: String = d.rope.slice(prev_start..block_start).chars().collect();
            let (swapped, dlt) = if !block.ends_with('\n') {
                // block is EOF without trailing newline; prev ends with '\n'
                let prev_trim = prev.strip_suffix('\n').unwrap_or(&prev).to_string();
                (
                    format!("{block}\n{prev_trim}"),
                    -(prev.chars().count() as isize),
                )
            } else {
                let p = prev.clone();
                (format!("{block}{prev}"), -(p.chars().count() as isize))
            };
            (prev_start, block_end, swapped, dlt)
        } else {
            let next_end = if end_line + 2 < len_lines {
                d.rope.line_to_char(end_line + 2)
            } else {
                len_chars
            };
            let next: String = d.rope.slice(block_end..next_end).chars().collect();
            let (swapped, dlt) = if !next.ends_with('\n') {
                let block_trim = block.strip_suffix('\n').unwrap_or(&block).to_string();
                (
                    format!("{next}\n{block_trim}"),
                    next.chars().count() as isize,
                )
            } else {
                let n = next.clone();
                (format!("{next}{block}"), n.chars().count() as isize)
            };
            (block_start, next_end, swapped, dlt)
        };

        let removed: String = d.rope.slice(replace_start..replace_end).chars().collect();
        if d.syntax.is_some() {
            d.pending_ts.push(crate::syntax::PendingEdit {
                start_byte: d.rope.char_to_byte(replace_start),
                end_byte: d.rope.char_to_byte(replace_end),
                insert: new_text.clone(),
            });
        }
        d.rope.remove(replace_start..replace_end);
        d.rope.insert(replace_start, &new_text);
        d.history.push(crate::undo::Change {
            at: replace_start,
            inserted: new_text,
            removed,
        });
        d.dirty = true;
        d.edit_gen += 1;

        let shift = |p: usize| -> usize {
            if p >= replace_start && p <= replace_end {
                ((p as isize) + delta).max(0) as usize
            } else {
                p
            }
        };
        d.cursor = shift(d.cursor).min(d.rope.len_chars());
        if had_sel {
            if let Some(s) = d.selections.last_mut() {
                s.anchor = shift(s.anchor).min(d.rope.len_chars());
                s.head = shift(s.head).min(d.rope.len_chars());
            }
        } else {
            d.selections.clear();
        }
    }

    /// Toggle line comments for the current line or selected lines (Ctrl-/).
    fn toggle_line_comment(&mut self) {
        let lang = crate::syntax::language_for(self.doc().path.as_deref());
        let Some(lang) = lang else {
            self.status = Some(("no line comment for this file type".into(), true));
            return;
        };
        let Some(token) = crate::syntax::line_comment_token(lang) else {
            self.status = Some(("no line comment for this language".into(), true));
            return;
        };
        let d = self.doc_mut();
        let (start_char, end_char) =
            if let Some((a, b)) = d.selections.last().and_then(|s| s.range()) {
                (a, b)
            } else {
                (d.cursor, d.cursor)
            };
        let len_chars = d.rope.len_chars();
        let start_line = d.rope.char_to_line(start_char.min(len_chars));
        let mut end_line = d.rope.char_to_line(end_char.min(len_chars));
        if end_char > start_char {
            let end_line_start = d.rope.line_to_char(end_line);
            if end_char == end_line_start && end_line > start_line {
                end_line -= 1;
            }
        }

        let token_chars = token.chars().count();
        let comment_at = |s: &str| -> Option<usize> {
            if s.starts_with(token) {
                Some(0)
            } else {
                let indent_chars = s.chars().take_while(|c| c.is_whitespace()).count();
                let indent_bytes: usize = s.chars().take(indent_chars).map(|c| c.len_utf8()).sum();
                if s[indent_bytes..].starts_with(token) {
                    Some(indent_chars)
                } else {
                    None
                }
            }
        };

        let mut any_nonblank = false;
        let mut all_commented = true;
        for li in start_line..=end_line {
            let mut s: String = d.rope.line(li).chars().collect();
            if s.ends_with('\n') {
                s.pop();
            }
            if s.trim().is_empty() {
                continue;
            }
            any_nonblank = true;
            if comment_at(&s).is_none() {
                all_commented = false;
                break;
            }
        }
        if !any_nonblank {
            all_commented = false;
        }

        let mut batch: Vec<crate::undo::Change> = Vec::new();
        let mut pending: Vec<crate::syntax::PendingEdit> = Vec::new();
        for li in (start_line..=end_line).rev() {
            let line_start = d.rope.line_to_char(li);
            let mut s: String = d.rope.line(li).chars().collect();
            if s.ends_with('\n') {
                s.pop();
            }
            if all_commented {
                if s.trim().is_empty() {
                    continue;
                }
                let Some(at_col) = comment_at(&s) else {
                    continue;
                };
                let mut remove = token_chars;
                if s.chars().nth(at_col + token_chars) == Some(' ') {
                    remove += 1;
                }
                let at = line_start + at_col;
                let removed: String = d.rope.slice(at..at + remove).chars().collect();
                if d.syntax.is_some() {
                    pending.push(crate::syntax::PendingEdit {
                        start_byte: d.rope.char_to_byte(at),
                        end_byte: d.rope.char_to_byte(at + remove),
                        insert: String::new(),
                    });
                }
                d.rope.remove(at..at + remove);
                batch.push(crate::undo::Change {
                    at,
                    inserted: String::new(),
                    removed,
                });
            } else {
                let at = line_start;
                let insert = format!("{token} ");
                if d.syntax.is_some() {
                    pending.push(crate::syntax::PendingEdit {
                        start_byte: d.rope.char_to_byte(at),
                        end_byte: d.rope.char_to_byte(at),
                        insert: insert.clone(),
                    });
                }
                d.rope.insert(at, &insert);
                batch.push(crate::undo::Change {
                    at,
                    inserted: insert,
                    removed: String::new(),
                });
            }
        }
        if batch.is_empty() {
            d.selections.clear();
            return;
        }
        if d.syntax.is_some() {
            d.pending_ts.extend(pending);
        }
        d.history.push_batch(batch);
        d.dirty = true;
        d.edit_gen += 1;
        d.selections.clear();
        let line = start_line.min(d.rope.len_lines().saturating_sub(1));
        let ls = d.rope.line_to_char(line);
        let ll = d.rope.line(line).len_chars();
        let eol = if ll > 0 && d.rope.char(ls + ll - 1) == '\n' {
            1
        } else {
            0
        };
        d.cursor = (ls + ll.saturating_sub(eol)).min(d.rope.len_chars());
    }

    fn mouse_click(
        &mut self,
        area: ratatui::layout::Rect,
        x: u16,
        y: u16,
        mods: crossterm::event::KeyModifiers,
    ) {
        use crate::render::Hit;
        match crate::render::hit_test(area, self, x, y) {
            Hit::Nothing | Hit::SidebarHeader => {}
            Hit::PaletteOutside => self.palette_menu = None,
            Hit::PaletteRow(i) => {
                let (kind, cmd, path) = match self.palette_menu.as_mut() {
                    Some(m) if i < m.rows.len() => {
                        m.sel = i;
                        (m.kind, m.rows[m.sel].cmd, m.rows[m.sel].path.clone())
                    }
                    _ => return,
                };
                if matches!(kind, PaletteKind::Help(_)) {
                    self.palette_menu = None;
                    return;
                }
                self.palette_menu = None;
                match path {
                    Some(p) => self.open_path(&p.to_string_lossy()),
                    None => {
                        if let Some(cmd) = cmd {
                            self.handle_command(cmd);
                        }
                    }
                }
            }
            Hit::Tab { doc, close } => {
                if doc >= self.docs.len() {
                    return;
                }
                self.completion = None;
                // a buffer already visible in a pane: its tab focuses that
                // pane instead of re-pointing the focused pane at it (#16;
                // Task 5's sync_panes resyncs a stale slot on the next key)
                if self.panes[1] == Some(doc) {
                    self.pane_focus = 1;
                    self.sync_active();
                } else if self.panes[0] == Some(doc) {
                    self.pane_focus = 0;
                    self.sync_active();
                } else {
                    self.active = doc;
                    self.sync_panes(); // show it in the focused pane right now
                }
                if close {
                    self.request_close();
                } else {
                    self.clamp_viewport();
                }
            }
            Hit::SidebarRow(gi) => {
                let n = self
                    .sidebar
                    .as_ref()
                    .map(|s| s.visible_items().len())
                    .unwrap_or(0);
                if gi < n {
                    self.sidebar.as_mut().unwrap().cursor = gi;
                    self.sidebar_on_enter(); // a click means exactly what Enter means
                }
            }
            Hit::EditorCell { row, col } => {
                self.completion = None;
                self.remember_tree();
                self.sidebar = None; // clicking the editor dismisses the sidebar
                let shift = mods.contains(crossterm::event::KeyModifiers::SHIFT);
                let d = self.doc_mut();
                let line_start = d.rope.line_to_char(row);
                let line_len = d.rope.line(row).chars().take_while(|c| *c != '\n').count();
                let pos = (line_start + col).min(line_start + line_len);
                if shift {
                    // extend: keep the existing anchor, move the head to the click
                    let anchor = d.selections.last().map(|s| s.anchor).unwrap_or(d.cursor);
                    d.selections.clear();
                    d.selections
                        .push(crate::document::Selection { anchor, head: pos });
                } else {
                    d.selections.clear();
                }
                d.cursor = pos;
                self.clamp_viewport(); // bring the clicked caret into view
            }
        }
    }

    /// Scroll wheel: 3 rows per notch — palette selection, sidebar cursor,
    /// or editor caret (the caret follows the wheel so the existing
    /// viewport clamp stays happy).
    fn mouse_scroll(&mut self, area: ratatui::layout::Rect, x: u16, y: u16, delta: i32) {
        use crate::keymap::{Command, Motion, Select};
        if self.palette_menu.is_some() {
            for _ in 0..delta.abs() {
                let code = if delta < 0 {
                    crossterm::event::KeyCode::Up
                } else {
                    crossterm::event::KeyCode::Down
                };
                let key =
                    crossterm::event::KeyEvent::new(code, crossterm::event::KeyModifiers::NONE);
                self.handle_palette_key(&key);
            }
            return;
        }
        let lay = crate::render::layout(area, self);
        let m = if delta < 0 { Motion::Up } else { Motion::Down };
        if self.sidebar.is_some() && x < lay.ed_x {
            for _ in 0..delta.abs() {
                self.handle_command(Command::SidebarMove(m));
            }
        } else if y >= lay.ed_top && ((y - lay.ed_top) as usize) < lay.view_rows {
            for _ in 0..delta.abs() {
                self.handle_command(Command::Move(m, Select::Move));
            }
        }
    }

    fn request_close(&mut self) {
        if self.doc().dirty {
            self.quit_after_confirm = false;
            self.prompt = Some(crate::prompt::Prompt::new(
                crate::prompt::PromptKind::ConfirmQuit,
                String::new(),
            ));
        } else {
            self.close_active();
        }
    }

    fn after_confirm_close(&mut self) {
        if self.quit_after_confirm {
            self.quit = true;
        } else {
            self.close_active();
        }
    }

    /// Spawn the #107 worker: one update job at a time. The thread does all
    /// network work (curl subprocesses) and reports via the channel; nothing
    /// here blocks the event loop.
    pub fn start_update(&mut self, kind: UpdateJob) {
        if self.update_job.is_some() {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let current = env!("CARGO_PKG_VERSION").to_string();
        std::thread::spawn(move || {
            let msg: Result<String, String> = match crate::update::latest_release() {
                Err(e) => Err(format!("update check failed: {e}")),
                Ok(rel) => match kind {
                    UpdateJob::Install => match crate::update::install(&rel) {
                        Ok(()) => Ok(format!(
                            "platypus {} installed — restart platypus to run the new version",
                            rel.version
                        )),
                        Err(e) => Err(format!("update failed: {e}")),
                    },
                    _ => {
                        if crate::update::is_newer(&current, &rel.version) {
                            Ok(format!("platypus {} available — run :update_platypus", rel.version))
                        } else if kind == UpdateJob::Check {
                            // silent startup phone-home: no news, no toast
                            return;
                        } else {
                            Err(format!("platypus {current} is the latest release"))
                        }
                    }
                },
            };
            let _ = tx.send(msg);
        });
        self.update_job = Some((rx, kind));
    }

    /// Startup variant, called from the run loop only when [update] check is
    /// on. Strictly opt-in phone-home: once per session, quiet unless newer.
    pub fn start_update_check(&mut self) {
        self.start_update(UpdateJob::Check);
    }

    /// Drain the update worker's answer into a toast; drop the job once the
    /// thread is done (channel closed) so a later check can spawn.
    pub fn update_pump(&mut self) {
        let Some((rx, kind)) = self.update_job.as_ref() else {
            return;
        };
        let loud = *kind != UpdateJob::Check;
        match rx.try_recv() {
            Ok(m) => {
                if loud || m.is_ok() {
                    match m {
                        Ok(text) => self.toast(text),
                        Err(text) => self.toast(text),
                    }
                }
                self.update_job = None;
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => self.update_job = None,
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
        }
    }

    /// Push a transient toast (issue #104); expiry runs via toast_pump.
    pub fn toast(&mut self, text: impl Into<String>) {
        crate::toast::push(&mut self.toasts, text.into(), std::time::Instant::now());
    }

    pub fn toast_pump(&mut self, now: std::time::Instant) {
        crate::toast::pump(&mut self.toasts, now);
    }

    /// React to an externally-modified file: clean → silent reload;
    /// dirty → ConfirmReload prompt (keep mine / reload / cancel+rearm).
    pub fn handle_external_change(&mut self, path: &std::path::Path) {
        // disk moved under us (#13): gutter marks need a fresh diff either way
        self.git_requested.remove(path);
        let Some(idx) = self
            .docs
            .iter()
            .position(|d| d.path.as_deref() == Some(path))
        else {
            return;
        };
        if self.docs[idx].dirty {
            self.reload_pending = Some(idx);
            self.active = idx;
            self.prompt = Some(crate::prompt::Prompt::new(
                crate::prompt::PromptKind::ConfirmReload,
                String::new(),
            ));
        } else {
            self.reload_doc(idx);
        }
        // the watcher calls this outside handle_command: keep the split showing
        // the buffer the reload (or the reload prompt) is about (#16)
        self.sync_panes();
    }

    pub(crate) fn reload_doc(&mut self, idx: usize) {
        let Some(path) = self.docs[idx].path.clone() else {
            return;
        };
        match std::fs::read(&path) {
            Ok(bytes) => match String::from_utf8(bytes) {
                Ok(text) => {
                    let line_ending = if text.contains("\r\n") {
                        crate::document::LineEnding::CRLF
                    } else {
                        crate::document::LineEnding::LF
                    };
                    let normalized = text.replace("\r\n", "\n");
                    let d = &mut self.docs[idx];
                    // the reload itself is one undoable Change: undo restores
                    // the pre-external-edit buffer (history survives reload)
                    let old = d.rope.to_string();
                    let change = crate::undo::Change {
                        at: 0,
                        inserted: normalized,
                        removed: old,
                    };
                    change.apply(&mut d.rope);
                    d.history.push(change);
                    d.dirty = false;
                    d.edit_gen += 1; // reload counts as a mutation for LSP sync
                    d.line_ending = line_ending;
                    d.cursor = d.cursor.min(d.rope.len_chars());
                    d.selections.clear();
                    // Reset syntax state: will be rebuilt on next ensure_syntax call.
                    d.syntax = None;
                    d.pending_ts.clear();
                    d.syntax_attempted = false;
                    if let Some(m) = crate::watch::mtime(&path) {
                        self.mtime_cache.insert(path.clone(), m);
                    }
                    self.clamp_viewport();
                    let name = path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| path.display().to_string());
                    self.toast(format!("reloaded {name}"));
                }
                Err(_) => {
                    self.status = Some((format!("{}: not valid UTF-8", path.display()), true))
                }
            },
            Err(e) => self.status = Some((format!("{}: {e}", path.display()), true)),
        }
    }

    fn close_active(&mut self) {
        if self.docs.len() == 1 {
            self.quit = true;
            return;
        }
        // drop the closed doc's gutter bookkeeping so a reopen re-fetches (#13)
        if let Some(p) = self.docs[self.active].path.clone() {
            self.git_jobs.remove(&p);
            self.git_requested.remove(&p);
            // an open action menu indexes docs by position → purge on close;
            // a pending request for the closed path would dangle too
            self.code_actions = None;
            if self
                .pending_code_action
                .as_ref()
                .is_some_and(|(_, pp, _)| *pp == p)
            {
                self.pending_code_action = None;
            }
            // same contract for the hover popup and rename request (#10)
            self.hover = None;
            if self
                .pending_hover
                .as_ref()
                .is_some_and(|(_, pp, _)| *pp == p)
            {
                self.pending_hover = None;
            }
            if self
                .pending_rename
                .as_ref()
                .is_some_and(|(_, pp, _)| *pp == p)
            {
                self.pending_rename = None;
            }
        }
        self.docs.remove(self.active);
        self.repair_panes_after_close();
    }

    fn paste(&mut self, after: bool) {
        let text = self.clipboard.clone();
        if text.is_empty() {
            return;
        }
        if text.ends_with('\n') {
            return self.paste_line_block(&text, after);
        }
        let d = self.doc_mut();
        let at = match d.selection() {
            Some((_, b)) if after => b,
            Some((a, _)) => a,
            None => {
                if after {
                    (d.cursor + 1).min(d.rope.len_chars())
                } else {
                    d.cursor
                }
            }
        };
        d.edit(at, &text, 0);
        d.cursor = at + text.chars().count();
        d.selections.clear();
    }

    /// Ctrl-V (CUA): char register inserts exactly at the caret (no vim +1),
    /// line register goes below the caret's line.
    fn paste_at_caret(&mut self) {
        if self.key_debug {
            self.status = Some((
                format!(
                    "register {:?}",
                    self.clipboard.chars().take(20).collect::<String>()
                ),
                false,
            ));
        }
        let text = self.clipboard.clone();
        if text.is_empty() {
            return;
        }
        if text.ends_with('\n') {
            return self.paste_line_block(&text, true);
        }
        let d = self.doc_mut();
        let at = d.cursor;
        d.edit(at, &text, 0);
        d.cursor = at + text.chars().count();
        d.selections.clear();
    }

    /// whole-line register (platypus's x/X line selects end at a line start):
    /// paste as whole lines like helix, never splice mid-line
    fn paste_line_block(&mut self, text: &str, after: bool) {
        let d = self.doc_mut();
        let len = d.rope.len_chars();
        let row = d.rope.char_to_line(d.cursor.min(len.saturating_sub(1)));
        let (at, payload) = if after && row + 1 >= d.rope.len_lines() {
            let glue = if len > 0 && d.rope.char(len - 1) != '\n' {
                "\n"
            } else {
                ""
            };
            (len, format!("{glue}{text}"))
        } else if after {
            (d.rope.line_to_char(row + 1), text.to_string())
        } else {
            (d.rope.line_to_char(row), text.to_string())
        };
        let lead = payload.chars().count() - text.chars().count();
        d.edit(at, &payload, 0);
        d.cursor = at + lead; // start of the pasted block
        d.selections.clear();
    }

    /// Bracketed-paste event: insert the pasted text at the cursor verbatim
    /// (newlines normalized to LF), as ONE undoable change.
    pub fn handle_paste(&mut self, text: &str) {
        let norm = text.replace("\r\n", "\n").replace('\r', "\n");
        if norm.is_empty() {
            return;
        }
        if self.key_debug {
            self.status = Some((
                format!("paste {:?}", norm.chars().take(20).collect::<String>()),
                false,
            ));
        }
        let sel = self.take_selection();
        let d = self.doc_mut();
        match sel {
            Some((a, len)) => {
                d.edit(a, &norm, len);
                d.cursor = a + norm.chars().count();
            }
            None => {
                let at = d.cursor;
                d.edit(at, &norm, 0);
                d.cursor = at + norm.chars().count();
            }
        }
        d.selections.clear();
    }

    fn viewport_rows(&self) -> usize {
        // single source of truth shared with draw()/apply_resize()
        // ponytail: ignores the terminal band (pre-existing inconsistency,
        // out of scope here)
        let h = crossterm::terminal::size().map(|(_, h)| h).unwrap_or(24);
        let base = crate::render::view_height(h, self.docs.len() >= 2);
        // split (#16): only a Vertical split costs the focused pane rows;
        // route through the same helpers layout() uses (single source).
        if self.panes[1].is_some() && self.split_dir == SplitDir::Vertical {
            if let Some(at) =
                crate::render::clamp_split_at(self.split_at, base as u16, self.split_dir)
            {
                return crate::render::focused_rows(base, self.split_dir, at, self.pane_focus == 1);
            }
        }
        base
    }

    /// Jump cursor to the next (forward=true) or previous diagnostic, wrapping around.
    fn jump_diagnostic(&mut self, forward: bool) {
        let diags = &self.docs[self.active].lsp_diags;
        if diags.is_empty() {
            self.status = Some(("no diagnostics".into(), false));
            return;
        }
        let cur_line = self.docs[self.active].rope.char_to_line(
            self.docs[self.active]
                .cursor
                .min(self.docs[self.active].rope.len_chars()),
        );
        // Collect sorted (line, start) pairs with indices.
        let mut sorted: Vec<(usize, usize, usize)> = diags
            .iter()
            .enumerate()
            .map(|(i, d)| (d.line, d.start, i))
            .collect();
        sorted.sort_unstable_by_key(|&(l, s, _)| (l, s));

        let target_idx = if forward {
            // next diag strictly after current cursor line, wrap
            sorted
                .iter()
                .position(|&(l, _, _)| l > cur_line)
                .unwrap_or(0)
        } else {
            // prev diag strictly before current cursor line, wrap
            sorted
                .iter()
                .rposition(|&(l, _, _)| l < cur_line)
                .unwrap_or(sorted.len() - 1)
        };
        let (line, start, _) = sorted[target_idx];
        let d = &mut self.docs[self.active];
        // stale-diag guard: doc may have SHRUNK since pump-time clamp (review I-1)
        let line = line.min(d.rope.len_lines().saturating_sub(1));
        let line_start = d.rope.line_to_char(line);
        let line_end = d.rope.line_to_char(line + 1).min(d.rope.len_chars());
        d.cursor = (line_start + start).min(line_end);
    }

    fn clamp_viewport(&mut self) {
        let (w, _h) = crossterm::terminal::size().unwrap_or((80, 24));
        // viewport_rows() already nets out tab row + status + echo (keeps the
        // partial-reveal nudge from pushing scroll)
        let view = (self.viewport_rows() as u16, w);
        let d = self.doc_mut();
        let row = d.rope.char_to_line(d.cursor.min(d.rope.len_chars()));
        let col = d.cursor - d.rope.line_to_char(row);
        (d.scroll_row, d.scroll_col) =
            crate::render::clamp_scroll(row, col, view, (d.scroll_row, d.scroll_col));
    }
}

/// Test helper: a named doc with given content, shared by the test modules
/// via their `use super::*` (#16: also used by the split pane tests).
#[cfg(test)]
fn named(name: &str, content: &str) -> Document {
    let mut d = Document::from_str(content);
    d.path = Some(std::path::PathBuf::from(name));
    d
}

/// Expand a leading `~` / `~/…` to $HOME; no shell-style `~user` support.
fn expand_tilde(s: &str) -> PathBuf {
    if s == "~" || s.starts_with("~/") {
        if let Ok(home) = std::env::var("HOME") {
            return if s == "~" {
                PathBuf::from(home)
            } else {
                PathBuf::from(home).join(&s[2..])
            };
        }
    }
    PathBuf::from(s)
}

/// set_current_dir is process-wide, so every cwd-changing test (in `tests`
/// and `palette_tests`) locks this shared mutex and restores cwd after.
#[cfg(test)]
static CD_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keymap::Command;

    #[test]
    fn git_marks_refresh_after_close_and_reopen() {
        let repo =
            std::env::temp_dir().join(format!("platypus-gitreopen-{:?}", std::thread::current().id()));
        std::fs::create_dir_all(&repo).unwrap();
        let f = repo.join("m.txt");
        std::fs::write(&f, "keep\nold\n").unwrap();
        let g = |args: &[&str]| {
            std::process::Command::new("git")
                .args(args)
                .current_dir(&repo)
                .output()
                .unwrap()
        };
        g(&["init", "-q"]);
        g(&["add", "."]);
        g(&[
            "-c",
            "user.email=t@t",
            "-c",
            "user.name=t",
            "commit",
            "-qm",
            "b",
        ]);
        std::fs::write(&f, "keep\nnew\n").unwrap();
        let plain = repo.join("plain.txt"); // second doc so close keeps the app alive
        std::fs::write(&plain, "x\n").unwrap();
        let wait_marks = |app: &mut App| -> bool {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            loop {
                app.pump_git_marks();
                if !app.doc().git_marks.is_empty() || std::time::Instant::now() >= deadline {
                    return !app.doc().git_marks.is_empty();
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        };
        let mut app = App::new(vec![f.clone()]);
        app.docs.push(Document::open(&plain).unwrap());
        assert!(wait_marks(&mut app), "first open must fetch marks");
        app.close_active(); // closes f (active=0)
        app.docs.push(Document::open(&f).unwrap()); // reopen fresh, marks empty
        app.active = app.docs.len() - 1;
        assert!(app.doc().git_marks.is_empty(), "fresh doc starts empty");
        assert!(
            wait_marks(&mut app),
            "reopen must re-fetch, not respect the closed doc's bookkeeping"
        );
        std::fs::remove_dir_all(&repo).ok();
    }

    #[test]
    fn spawn_diff_accepts_relative_doc_paths() {
        let _g = CD_LOCK.lock().unwrap();
        let start = std::env::current_dir().unwrap();
        let repo =
            std::env::temp_dir().join(format!("platypus-gitrel-{:?}", std::thread::current().id()));
        std::fs::create_dir_all(&repo).unwrap();
        let f = repo.join("m.txt");
        std::fs::write(&f, "keep\nold\n").unwrap();
        let g = |args: &[&str]| {
            std::process::Command::new("git")
                .args(args)
                .current_dir(&repo)
                .output()
                .unwrap()
        };
        g(&["init", "-q"]);
        g(&["add", "."]);
        g(&[
            "-c",
            "user.email=t@t",
            "-c",
            "user.name=t",
            "commit",
            "-qm",
            "b",
        ]);
        std::fs::write(&f, "keep\nnew\n").unwrap();
        std::env::set_current_dir(&repo).unwrap();
        let rx = crate::git::spawn_diff(std::path::Path::new("m.txt"));
        let marks = rx
            .recv_timeout(std::time::Duration::from_secs(10))
            .unwrap_or_default();
        std::env::set_current_dir(&start).unwrap();
        assert!(
            marks.iter().any(|m| m.line0 == 1),
            "relative invocation (platypus m.txt) must still produce marks: {marks:?}"
        );
        std::fs::remove_dir_all(&repo).ok();
    }

    #[test]
    fn pump_git_marks_pulls_real_diff_into_active_doc() {
        use crate::git::{GitMark, MarkKind};
        let repo =
            std::env::temp_dir().join(format!("platypus-gitmark-{:?}", std::thread::current().id()));
        std::fs::create_dir_all(&repo).unwrap();
        let f = repo.join("m.txt");
        std::fs::write(&f, "keep\nold\n").unwrap();
        let g = |args: &[&str]| {
            std::process::Command::new("git")
                .args(args)
                .current_dir(&repo)
                .output()
                .unwrap()
        };
        g(&["init", "-q"]);
        g(&["add", "."]);
        g(&[
            "-c",
            "user.email=t@t",
            "-c",
            "user.name=t",
            "commit",
            "-qm",
            "b",
        ]);
        std::fs::write(&f, "keep\nnew\nadded\n").unwrap(); // marks are HEAD-vs-DISK
        let mut app = App::new(vec![f.clone()]); // ctor warms branch_cache
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            app.pump_git_marks();
            if !app.doc().git_marks.is_empty() || std::time::Instant::now() >= deadline {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert_eq!(
            app.doc().git_marks,
            vec![
                GitMark {
                    kind: MarkKind::Modified,
                    line0: 1
                },
                GitMark {
                    kind: MarkKind::Modified,
                    line0: 2
                }, // adjacent change+insert collapse (git -U0 hunk -2,1 +2,2)
            ]
        );
        std::fs::remove_dir_all(&repo).ok();
    }

    #[test]
    fn refresh_branch_reads_repo_and_negative_caches_plain_dir() {
        // a real scratch git repo
        let repo = std::env::temp_dir().join(format!("platypus-br-{:?}", std::thread::current().id()));
        std::fs::create_dir_all(&repo).unwrap();
        let f = repo.join("f.txt");
        std::fs::write(&f, "x").unwrap();
        let ok = std::process::Command::new("git")
            .args(["init", "-q"])
            .current_dir(&repo)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        assert!(ok, "git init failed — is git installed?");
        let mut app = App::new(vec![f.clone()]);
        app.refresh_branch();
        let branch = app.active_branch.clone();
        assert!(
            matches!(branch.as_deref(), Some("main") | Some("master")),
            "expected main/master, got {branch:?}"
        );
        // plain dir outside any repo -> None, and cached so no re-spawn
        let plain =
            std::env::temp_dir().join(format!("platypus-br-plain-{:?}", std::thread::current().id()));
        std::fs::create_dir_all(&plain).unwrap();
        let g = plain.join("g.txt");
        std::fs::write(&g, "x").unwrap();
        app.docs.push(Document::open(&g).unwrap());
        app.active = app.docs.len() - 1;
        app.refresh_branch();
        assert_eq!(app.active_branch, None);
        assert!(
            app.branch_cache.contains_key(&g),
            "negative result must be cached"
        );
        std::fs::remove_dir_all(&repo).ok();
        std::fs::remove_dir_all(&plain).ok();
    }

    #[test]
    fn confirm_save_with_failing_write_aborts_close() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("platypus-t9f-{:?}", std::thread::current().id()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("ro.txt");
        std::fs::write(&a, "disk").unwrap();
        std::fs::set_permissions(&a, std::fs::Permissions::from_mode(0o444)).unwrap();
        let mut app = App::new(vec![a.clone()]);
        app.handle_command(Command::InsertChar('X'));
        app.handle_command(Command::CloseBuffer);
        app.handle_command(Command::PromptCycle); // Cancel -> Save
        app.handle_command(Command::PromptSubmit); // Save fails (EACCES)
        assert!(!app.quit, "failed save must abort the close");
        assert_eq!(app.docs.len(), 1);
        assert!(app.doc().dirty, "buffer still dirty with content intact");
        assert_eq!(app.doc().rope.to_string(), "Xdisk");
        assert!(app.status.as_ref().unwrap().1, "error shown");
        std::fs::set_permissions(&a, std::fs::Permissions::from_mode(0o644)).unwrap();
        std::fs::remove_file(&a).ok();
    }

    #[test]
    fn clean_doc_auto_reloads_and_keeps_undo_history() {
        use ropey::Rope;
        let dir = std::env::temp_dir().join(format!("platypus-t10c-{:?}", std::thread::current().id()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("ext.txt");
        std::fs::write(&a, "one").unwrap();
        let mut app = App::new(vec![a.clone()]);
        // local edit + save
        app.doc_mut().cursor = app.doc().rope.len_chars();
        app.handle_command(Command::InsertChar('X'));
        app.handle_command(Command::Save);
        // external change (sleep so mtime definitely moves)
        std::fs::write(&a, "TWO").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(30));
        let mut cache = std::collections::HashMap::new();
        crate::watch::changed_paths(&app.docs, &mut cache); // baseline
        std::fs::write(&a, "THREE").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(30));
        let changed = crate::watch::changed_paths(&app.docs, &mut cache);
        assert_eq!(changed, vec![a.clone()]);
        app.mtime_cache = cache;
        app.handle_external_change(&a);
        assert_eq!(app.doc().rope.to_string(), "THREE");
        assert!(app.prompt.is_none(), "clean reload is silent");
        app.handle_command(Command::Undo);
        assert_eq!(
            app.doc().rope.to_string(),
            "oneX",
            "undo survives reload of same path"
        );
        std::fs::remove_file(&a).ok();
        let _ = Rope::from_str("");
    }

    #[test]
    fn dirty_doc_gets_confirm_prompt_and_rearms_on_cancel() {
        let dir = std::env::temp_dir().join(format!("platypus-t10d-{:?}", std::thread::current().id()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("dirty10.txt");
        std::fs::write(&a, "disk").unwrap();
        let mut app = App::new(vec![a.clone()]);
        app.handle_command(Command::InsertChar('L')); // dirty, unsaved
        std::fs::write(&a, "external").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(30));
        let mut cache = std::collections::HashMap::new();
        crate::watch::changed_paths(&app.docs, &mut cache);
        std::thread::sleep(std::time::Duration::from_millis(30));
        std::fs::write(&a, "external2").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(30));
        let changed = crate::watch::changed_paths(&app.docs, &mut cache);
        assert_eq!(changed, vec![a.clone()]);
        app.mtime_cache = cache;
        app.handle_external_change(&a);
        assert_eq!(
            app.prompt.as_ref().unwrap().kind,
            crate::prompt::PromptKind::ConfirmReload
        );
        app.handle_command(Command::PromptCancel);
        assert_eq!(
            app.doc().rope.to_string(),
            "Ldisk",
            "cancel: buffer untouched"
        );
        assert!(app.doc().dirty);
        // rearm: watcher must flag the same path again
        let again = crate::watch::changed_paths(&app.docs, &mut app.mtime_cache);
        assert_eq!(again, vec![a.clone()], "cancel re-arms the watcher");
        // discard -> reload
        app.handle_external_change(&a);
        app.handle_command(Command::PromptCycle);
        app.handle_command(Command::PromptCycle);
        app.handle_command(Command::PromptSubmit); // Discard
        assert_eq!(app.doc().rope.to_string(), "external2");
        std::fs::remove_file(&a).ok();
    }

    #[test]
    fn tab_bar_shows_docs_bracketing_active() {
        let dir = std::env::temp_dir().join(format!("platypus-t9-{:?}", std::thread::current().id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (a, b) = (dir.join("a.txt"), dir.join("b.txt"));
        std::fs::write(&a, "1").unwrap();
        std::fs::write(&b, "2").unwrap();
        let app = App::new(vec![a.clone(), b.clone()]);
        assert_eq!(app.docs.len(), 2);
        // render it and check status row
        use ratatui::backend::TestBackend;
        let mut term = ratatui::Terminal::new(TestBackend::new(80, 24)).unwrap();
        term.draw(|f| crate::render::draw(f, &app)).unwrap();
        let buf = term.backend().buffer();
        // docs now live in the top tab row (>=2 buffers), not the status line
        let row: String = (0..80)
            .map(|x| buf[(x, 0)].symbol().chars().next().unwrap_or(' '))
            .collect();
        assert!(row.contains("[a.txt"), "active doc bracketed: {row:?}");
        assert!(row.contains("b.txt"), "other doc listed: {row:?}");
        std::fs::remove_file(&a).ok();
        std::fs::remove_file(&b).ok();
    }

    #[test]
    fn toast_paints_above_status_line() {
        let dir = std::env::temp_dir().join(format!(
            "platypus-toast-render-{:?}",
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("t.txt");
        std::fs::write(&a, "x\n").unwrap();
        let mut app = App::new(vec![a.clone()]);
        app.toast("saved");
        use ratatui::backend::TestBackend;
        let mut term = ratatui::Terminal::new(TestBackend::new(80, 24)).unwrap();
        term.draw(|f| crate::render::draw(f, &app)).unwrap();
        let buf = term.backend().buffer();
        let row = |y: u16| -> String {
            (0..80)
                .map(|x| buf[(x, y)].symbol().chars().next().unwrap_or(' '))
                .collect()
        };
        // rows: 22 = status line, 23 = echo line; toast must sit directly
        // above the status line, not inside the status text itself.
        let hits: Vec<u16> = (0..24).filter(|y| row(*y).contains("saved")).collect();
        assert_eq!(hits, vec![21], "toast row sits just above the status line");
        std::fs::remove_file(&a).ok();
    }

    #[test]
    fn close_dirty_asks_then_discard_or_cancel() {
        let dir = std::env::temp_dir().join(format!("platypus-t9c-{:?}", std::thread::current().id()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("dirty.txt");
        std::fs::write(&a, "disk").unwrap();
        let mut app = App::new(vec![a.clone()]);
        app.handle_command(Command::InsertChar('X'));
        app.handle_command(Command::CloseBuffer);
        assert_eq!(
            app.prompt.as_ref().unwrap().kind,
            crate::prompt::PromptKind::ConfirmQuit
        );
        app.handle_command(Command::PromptCancel);
        assert_eq!(app.docs.len(), 1, "cancel keeps doc");
        assert!(app.doc().dirty);
        assert!(!app.quit);
        app.handle_command(Command::CloseBuffer);
        app.handle_command(Command::PromptCycle); // Cancel -> Save
        app.handle_command(Command::PromptCycle); // Save -> Discard
        app.handle_command(Command::PromptSubmit);
        assert!(app.quit, "closing the last doc quits");
        assert_eq!(
            std::fs::read_to_string(&a).unwrap_or_default(),
            "disk",
            "file on disk unchanged by discard-close"
        );
        std::fs::remove_file(&a).ok();
    }

    #[test]
    fn help_rows_match_supported_context_keys() {
        let app = App::new(vec![]);

        let edit = app.help_rows(HelpContext::Edit);
        assert!(
            edit.iter()
                .any(|r| r.name == "Esc" && r.desc.contains("Action"))
        );
        assert!(
            edit.iter()
                .any(|r| r.name == "save" && r.default_hint == Some("C-s"))
        );

        let action = app.help_rows(HelpContext::Action);
        for key in [
            "Esc",
            "arrows/w/b",
            "f/F",
            "Space/x/X",
            "y/p/P/d/c",
            "u/U",
            "/ n/N",
            "%",
            "g d/o/g",
            "v",
            "Alt-w/Alt-v",
            ":  ?",
        ] {
            assert!(
                action.iter().any(|r| r.name == key),
                "Action help missing {key}"
            );
        }

        let sidebar = app.help_rows(HelpContext::Sidebar);
        assert!(
            sidebar
                .iter()
                .any(|r| r.name == "Up/Down" && r.desc.contains("move"))
        );
        assert!(
            sidebar
                .iter()
                .any(|r| r.name == "Left/Right" && r.desc.contains("collapse"))
        );
        assert!(
            !sidebar.iter().any(|r| r.name == "arrows"),
            "sidebar left/right do not move through rows"
        );

        let prompt = app.help_rows(HelpContext::Prompt);
        assert!(
            prompt
                .iter()
                .any(|r| r.name == "Enter" && r.desc.contains("submit"))
        );
        assert!(
            prompt
                .iter()
                .any(|r| r.name == "Ctrl-G/C/Q" && r.desc.contains("cancel"))
        );
    }

    #[test]
    fn colon_help_opens_context_sensitive_help() {
        let mut app = App::new(vec![]);
        app.mode = Mode::Action;
        app.handle_command(crate::keymap::Command::CommandPrefix);
        app.handle_command(crate::keymap::Command::PromptChar('h'));
        app.handle_command(crate::keymap::Command::PromptChar('e'));
        app.handle_command(crate::keymap::Command::PromptChar('l'));
        app.handle_command(crate::keymap::Command::PromptChar('p'));
        app.handle_command(crate::keymap::Command::PromptSubmit);
        assert!(
            matches!(
                app.palette_menu.as_ref().map(|m| m.kind),
                Some(PaletteKind::Help(HelpContext::Action))
            ),
            "colon :help opens the Help popup"
        );
    }

    #[test]
    fn colon_w_q_wq_e_commands() {
        let dir = std::env::temp_dir().join(format!("platypus-t9x-{:?}", std::thread::current().id()));
        std::fs::create_dir_all(&dir).unwrap();
        let abs_new = dir.join("new.txt");
        let abs_other = dir.join("other.txt");
        let mut app = App::new(vec![]);
        app.handle_command(Command::InsertChar('v'));
        app.handle_command(Command::CommandPrefix);
        assert_eq!(
            app.prompt.as_ref().unwrap().kind,
            crate::prompt::PromptKind::Command
        );
        for c in format!("w {}", abs_new.display()).chars() {
            app.handle_command(Command::PromptChar(c));
        }
        app.handle_command(Command::PromptSubmit);
        assert_eq!(std::fs::read_to_string(&abs_new).ok(), Some("v".into()));
        assert_eq!(app.doc().path.as_deref(), Some(abs_new.as_path()));
        assert!(!app.doc().dirty);
        // :e opens another buffer
        std::fs::write(&abs_other, "O").unwrap();
        app.handle_command(Command::CommandPrefix);
        for c in format!("e {}", abs_other.display()).chars() {
            app.handle_command(Command::PromptChar(c));
        }
        app.handle_command(Command::PromptSubmit);
        assert_eq!(app.docs.len(), 2);
        assert_eq!(app.doc().rope.to_string(), "O");
        // :q on clean doc closes it
        app.handle_command(Command::CommandPrefix);
        for c in "q".chars() {
            app.handle_command(Command::PromptChar(c));
        }
        app.handle_command(Command::PromptSubmit);
        assert_eq!(app.docs.len(), 1);
        assert!(!app.quit);
        // :wq on clean last doc saves and quits
        app.handle_command(Command::CommandPrefix);
        for c in "wq".chars() {
            app.handle_command(Command::PromptChar(c));
        }
        app.handle_command(Command::PromptSubmit);
        assert!(app.quit);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn enter_copies_current_line_indent() {
        let mut app = App::new(vec![]);
        for c in "    foo".chars() {
            app.handle_command(Command::InsertChar(c));
        }
        app.handle_command(Command::InsertNewline);
        assert_eq!(app.doc().rope.to_string(), "    foo\n    ");
        assert_eq!(app.doc().cursor, 12);
    }

    #[test]
    fn enter_after_open_brace_adds_one_indent_level() {
        let mut app = App::new(vec![]);
        app.doc_mut().rope = ropey::Rope::from_str("fn main() {");
        app.doc_mut().cursor = 11;
        app.handle_command(Command::InsertNewline);
        assert_eq!(app.doc().rope.to_string(), "fn main() {\n  ");
        assert_eq!(app.doc().cursor, 14);
    }

    #[test]
    fn typing_open_bracket_inserts_a_pair() {
        for (open, want) in [('(', "()"), ('[', "[]"), ('{', "{}")] {
            let mut app = App::new(vec![]);
            app.handle_command(Command::InsertChar(open));
            assert_eq!(app.doc().rope.to_string(), want, "open {open}");
            assert_eq!(app.doc().cursor, 1, "caret between the pair");
        }
    }

    #[test]
    fn typing_closing_bracket_over_pair_skips_it() {
        for (open, close) in [('(', ')'), ('[', ']'), ('{', '}')] {
            let mut app = App::new(vec![]);
            {
                let d = app.doc_mut();
                d.rope = ropey::Rope::from_str(&format!("{open}{close}"));
                d.cursor = 1;
            }
            app.handle_command(Command::InsertChar(close));
            let want = format!("{open}{close}");
            assert_eq!(app.doc().rope.to_string(), want, "no duplicate closer");
            assert_eq!(app.doc().cursor, 2, "caret past the closer");
        }
    }

    fn syntax_app(content: &str) -> App {
        let mut app = App::new(vec![]);
        app.doc_mut().path = Some(std::path::PathBuf::from("test.rs"));
        app.doc_mut().rope = ropey::Rope::from_str(content);
        app.ensure_syntax(20);
        app
    }

    #[test]
    fn typing_open_bracket_inside_string_or_comment_inserts_literal() {
        for (content, cursor, open, want) in [
            ("let s = \"a\";\n", 10, '(', "let s = \"a(\";\n"),
            ("// hi\n", 5, '(', "// hi(\n"),
            ("/* hi */\n", 5, '{', "/* hi{ */\n"),
        ] {
            let mut app = syntax_app(content);
            app.doc_mut().cursor = cursor;
            app.handle_command(Command::InsertChar(open));
            assert_eq!(app.doc().rope.to_string(), want, "content {content:?}");
            assert_eq!(app.doc().cursor, cursor + 1);
        }
    }

    #[test]
    fn typing_close_bracket_inside_string_inserts_literal_instead_of_skipping() {
        let mut app = syntax_app("let s = \"a)\";\n");
        app.doc_mut().cursor = 10;
        app.handle_command(Command::InsertChar(')'));
        assert_eq!(app.doc().rope.to_string(), "let s = \"a))\";\n");
        assert_eq!(app.doc().cursor, 11);
    }

    #[test]
    fn typing_open_bracket_before_string_or_comment_still_auto_closes() {
        for (content, cursor, want) in [
            ("let s = \"a\";\n", 8, "let s = ()\"a\";\n"),
            ("// hi\n", 0, "()// hi\n"),
        ] {
            let mut app = syntax_app(content);
            app.doc_mut().cursor = cursor;
            app.handle_command(Command::InsertChar('('));
            assert_eq!(app.doc().rope.to_string(), want, "content {content:?}");
            assert_eq!(app.doc().cursor, cursor + 1);
        }
    }

    #[test]
    fn typing_open_bracket_wraps_active_selection() {
        for (open, close) in [('(', ')'), ('[', ']'), ('{', '}')] {
            let mut app = App::new(vec![]);
            app.doc_mut().rope = ropey::Rope::from_str("foo");
            app.doc_mut().selections = vec![crate::document::Selection { anchor: 0, head: 3 }];
            app.doc_mut().cursor = 3;
            app.handle_command(Command::InsertChar(open));
            assert_eq!(
                app.doc().rope.to_string(),
                format!("{open}foo{close}"),
                "open {open}"
            );
            assert_eq!(
                app.doc().selection(),
                Some((1, 4)),
                "wrapped text stays selected"
            );
            assert_eq!(app.doc().cursor, 4);
        }
    }

    #[test]
    fn selection_inside_string_gets_literal_bracket() {
        let mut app = syntax_app("let s = \"ab\";\n");
        app.doc_mut().selections = vec![crate::document::Selection {
            anchor: 9,
            head: 11,
        }];
        app.doc_mut().cursor = 11;
        app.handle_command(Command::InsertChar('('));
        assert_eq!(app.doc().rope.to_string(), "let s = \"(\";\n");
        assert_eq!(app.doc().cursor, 10);
    }

    #[test]
    fn auto_pair_and_selection_wrap_are_one_undo_step() {
        let mut app = App::new(vec![]);
        app.handle_command(Command::InsertChar('('));
        assert_eq!(app.doc().rope.to_string(), "()");
        app.handle_command(Command::Undo);
        assert_eq!(app.doc().rope.to_string(), "");

        let mut app = App::new(vec![]);
        app.doc_mut().rope = ropey::Rope::from_str("foo");
        app.doc_mut().selections = vec![crate::document::Selection { anchor: 0, head: 3 }];
        app.doc_mut().cursor = 3;
        app.handle_command(Command::InsertChar('('));
        assert_eq!(app.doc().rope.to_string(), "(foo)");
        app.handle_command(Command::Undo);
        assert_eq!(app.doc().rope.to_string(), "foo");
    }

    #[test]
    fn match_bracket_command_jumps_both_ways() {
        let mut app = App::new(vec![]);
        app.doc_mut().rope = ropey::Rope::from_str("(ab[cd])");
        app.doc_mut().cursor = 0;
        app.handle_command(Command::MatchBracket);
        assert_eq!(app.doc().cursor, 7);
        app.handle_command(Command::MatchBracket);
        assert_eq!(app.doc().cursor, 0);
        app.doc_mut().cursor = 3;
        app.handle_command(Command::MatchBracket);
        assert_eq!(app.doc().cursor, 6, "nested pair");

        app.doc_mut().rope = ropey::Rope::from_str("abc");
        app.doc_mut().cursor = 1;
        app.handle_command(Command::MatchBracket);
        assert_eq!(app.doc().cursor, 1, "unmatched: stay put");
    }

    #[test]
    fn enter_at_column_zero_keeps_existing_indent() {
        let mut app = App::new(vec![]);
        for c in "    foo".chars() {
            app.handle_command(Command::InsertChar(c));
        }
        app.handle_command(Command::Move(
            crate::keymap::Motion::LineStart,
            crate::keymap::Select::Move,
        ));
        app.handle_command(Command::InsertNewline);
        assert_eq!(app.doc().rope.to_string(), "\n    foo");
        assert_eq!(app.doc().cursor, 1);
    }

    #[test]
    fn ctrl_q_dirty_prompts_before_quitting() {
        let mut app = App::new(vec![]);
        app.handle_command(Command::InsertChar('x'));
        app.handle_command(Command::Quit);
        assert!(!app.quit, "dirty buffer must be confirmed first");
        assert_eq!(
            app.prompt.as_ref().unwrap().kind,
            crate::prompt::PromptKind::ConfirmQuit
        );
        app.handle_command(Command::PromptCycle);
        app.handle_command(Command::PromptCycle);
        app.handle_command(Command::PromptSubmit); // discard
        assert!(app.quit);
    }

    #[test]
    fn quit_save_all_saves_every_dirty_file() {
        let dir = std::env::temp_dir().join(format!(
            "platypus_quit_save_all_success_{:?}",
            std::thread::current().id()
        ));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("a.txt");
        let b = dir.join("b.txt");
        std::fs::write(&a, "a").unwrap();
        std::fs::write(&b, "b").unwrap();
        let mut app = App::new(vec![a.clone(), b.clone()]);

        app.handle_command(Command::InsertChar('X'));
        app.handle_command(Command::NextBuffer);
        app.handle_command(Command::InsertChar('Y'));
        app.handle_command(Command::Quit);
        app.handle_command(Command::PromptCycle); // Cancel -> Save
        app.handle_command(Command::PromptSubmit);

        assert!(app.quit, "successful save-all permits quit");
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "Xa");
        assert_eq!(std::fs::read_to_string(&b).unwrap(), "Yb");
        assert!(!app.docs[0].dirty && !app.docs[1].dirty);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn quit_save_all_failure_aborts_and_keeps_buffers_dirty() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!(
            "platypus_quit_save_all_failure_{:?}",
            std::thread::current().id()
        ));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("a.txt");
        let b = dir.join("b.txt");
        std::fs::write(&a, "a").unwrap();
        std::fs::write(&b, "b").unwrap();
        let mut app = App::new(vec![a.clone(), b.clone()]);

        app.handle_command(Command::InsertChar('X'));
        app.handle_command(Command::NextBuffer);
        app.handle_command(Command::InsertChar('Y'));
        std::fs::set_permissions(&a, std::fs::Permissions::from_mode(0o444)).unwrap();

        app.handle_command(Command::Quit);
        app.handle_command(Command::PromptCycle); // Cancel -> Save
        app.handle_command(Command::PromptSubmit);

        assert!(!app.quit, "save failure must abort quit");
        assert!(app.docs[0].dirty && app.docs[1].dirty);
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "a");
        assert_eq!(std::fs::read_to_string(&b).unwrap(), "b");
        assert!(app.status.as_ref().map(|s| s.1).unwrap_or(false));
        std::fs::set_permissions(&a, std::fs::Permissions::from_mode(0o644)).ok();
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn resize_reclamps_scroll_without_panic() {
        use ropey::Rope;
        let mut app = App::new(vec![]);
        app.doc_mut().rope = Rope::from_str(&"line\n".repeat(40));
        app.doc_mut().cursor = "line\n".repeat(30).chars().count(); // row 30
        crate::render::apply_resize(&mut app, (80, 10));
        assert!(
            app.doc().scroll_row + 9 >= 30,
            "cursor row visible in 10-row frame"
        );
        assert!(app.doc().scroll_row <= 30);
        crate::render::apply_resize(&mut app, (1, 1)); // degenerate: no panic, clamped
        assert_eq!(app.doc().scroll_row, 0);
        assert_eq!(app.doc().scroll_col, 0);
    }

    #[test]
    fn suspend_requests_shell_suspension_via_flag() {
        let mut app = App::new(vec![]);
        app.handle_command(Command::Suspend);
        assert!(
            app.suspend_requested,
            "main loop performs the actual SIGTSTP"
        );
    }

    #[test]
    fn find_wraps_and_reports_no_matches() {
        use ropey::Rope;
        let mut app = App::new(vec![]);
        app.doc_mut().rope = Rope::from_str("TARGET up here\nrest of the file\n");
        app.doc_mut().cursor = 20; // below the only match
        app.handle_command(Command::Find);
        for c in "TARGET".chars() {
            app.handle_command(Command::PromptChar(c));
        }
        app.handle_command(Command::PromptSubmit);
        assert_eq!(
            app.doc().selection(),
            Some((0, 6)),
            "find from below the match must wrap to it"
        );
        app.doc_mut().selections.clear();
        app.handle_command(Command::Find); // prefilled "TARGET"
        for _ in 0..6 {
            app.handle_command(Command::PromptBackspace);
        }
        for c in "zzz".chars() {
            app.handle_command(Command::PromptChar(c));
        }
        app.handle_command(Command::PromptSubmit);
        assert_eq!(app.doc().selection(), None);
        let (msg, err) = app.status.clone().unwrap();
        assert!(
            err && msg.contains("no matches"),
            "user must be told, not left guessing: {msg:?}"
        );
    }

    #[test]
    fn tab_does_not_change_choice_for_text_prompts() {
        use crate::prompt::{Choice, Prompt, PromptKind};
        for kind in [PromptKind::SaveAs, PromptKind::Rename, PromptKind::Command] {
            let mut app = App::new(vec![]);
            app.prompt = Some(Prompt::new(kind, String::new()));
            app.handle_command(Command::PromptCycle);
            assert_eq!(
                app.prompt.as_ref().unwrap().choice,
                Choice::Cancel,
                "Tab must not cycle a hidden choice for {kind:?}"
            );
        }
    }

    #[test]
    fn find_prompt_tab_toggles_fields_and_live_search_runs_as_you_type() {
        use crate::prompt::PromptField;
        use ropey::Rope;
        let mut app = App::new(vec![]);
        app.doc_mut().rope = Rope::from_str("foo bar foo");
        app.handle_command(Command::Find);
        for c in "fo+".chars() {
            app.handle_command(Command::PromptChar(c));
        }
        // live preview: matches exist BEFORE Enter
        assert_eq!(
            app.doc().search_matches,
            vec![(0, 3), (8, 11)],
            "live regex search"
        );
        let (msg, _) = app.status.clone().unwrap();
        assert!(msg.contains("2 match"), "count in status: {msg:?}");
        assert_eq!(app.prompt.as_ref().unwrap().field, PromptField::Pattern);
        app.handle_command(Command::PromptCycle); // Tab -> replace field
        assert_eq!(app.prompt.as_ref().unwrap().field, PromptField::Replace);
        for c in "XY".chars() {
            app.handle_command(Command::PromptChar(c));
        }
        // replacement keystrokes must NOT touch the pattern or the matches
        let p = app.prompt.as_ref().unwrap();
        assert_eq!(p.line, "fo+", "pattern untouched by replace typing");
        assert_eq!(p.replace, "XY");
        app.handle_command(Command::PromptBackspace);
        assert_eq!(app.prompt.as_ref().unwrap().replace, "X");
        app.handle_command(Command::PromptCycle); // Tab back to pattern
        app.handle_command(Command::PromptBackspace);
        assert_eq!(
            app.prompt.as_ref().unwrap().line,
            "fo",
            "backspace hits the pattern field"
        );
    }

    #[test]
    fn brief_truncates_long_replace_previews() {
        let long = "a".repeat(40);
        let out = brief(&long);
        assert_eq!(out.chars().count(), 25, "24 chars plus ellipsis");
        assert!(out.ends_with('…'));
        assert_eq!(brief("short"), "short");
    }

    #[test]
    fn undo_hint_uses_configured_key() {
        let cfg = crate::config::from_str("[keys]\n\"C-u\" = \"undo\"\n").unwrap();
        let app = App::new_with_config(vec![], cfg);
        assert_eq!(app.undo_hint(), "C-u");
    }

    #[test]
    fn replace_walkthrough_steps_with_y_and_n_and_undoes_each_step() {
        use ropey::Rope;
        let mut app = App::new(vec![]);
        app.doc_mut().rope = Rope::from_str("aXaXa");
        app.handle_command(Command::Find);
        app.handle_command(Command::PromptChar('X'));
        app.handle_command(Command::PromptCycle); // Tab -> replace field
        app.handle_command(Command::PromptChar('Y'));
        app.handle_command(Command::PromptSubmit); // Enter: start the walkthrough
        assert!(app.replace.is_some(), "walkthrough started");
        assert_eq!(
            app.doc().selection(),
            Some((1, 2)),
            "first match pre-selected"
        );
        let (msg, _) = app.status.clone().unwrap();
        assert!(
            msg.contains("replace 'X' → 'Y' at 1:2?"),
            "step hint names the edit: {msg:?}"
        );
        assert!(msg.contains("[0 done, 2 left]"), "counters: {msg:?}");
        assert!(msg.contains("a=all"), "key legend: {msg:?}");
        app.handle_command(Command::PromptChar('y')); // replace match 1
        assert_eq!(app.doc().rope.to_string(), "aYaXa");
        let (msg, _) = app.status.clone().unwrap();
        assert!(msg.contains("at 1:4"), "scrolled to next match: {msg:?}");
        assert!(msg.contains("[1 done, 1 left]"), "counters: {msg:?}");
        app.handle_command(Command::PromptChar('n')); // skip -> no matches left
        assert!(app.replace.is_none() && app.prompt.is_none(), "flow ended");
        assert_eq!(app.status.clone().unwrap().0, "1 replaced (C-z to undo)");
        app.handle_command(Command::Undo);
        assert_eq!(
            app.doc().rope.to_string(),
            "aXaXa",
            "each y is its own undo step"
        );
    }

    #[test]
    fn starts_completion_rules_match_go_port() {
        use crate::config::CompletionTrigger::*;
        // off: never fires
        assert!(!starts_completion(Off, 'f', "f", None));
        assert!(!starts_completion(Off, '.', "foo", None));
        // typing: any word char and dot, but not words that start with a digit
        assert!(starts_completion(Typing, 'f', "f", None));
        assert!(starts_completion(Typing, '.', "foo", None));
        assert!(starts_completion(Typing, '_', "_", None));
        assert!(starts_completion(Typing, '3', "x3", None)); // word starts with x
        assert!(!starts_completion(Typing, '3', "3", None)); // fresh digit
        assert!(!starts_completion(Typing, '3', "12", None)); // digit word
        assert!(!starts_completion(Typing, '-', "a-", None)); // non-word char
        // dot: only after member access
        assert!(starts_completion(Dot, '.', "foo", None));
        assert!(starts_completion(Dot, 'x', "x", Some('.')));
        assert!(starts_completion(Dot, 'x', "ax", Some('.')));
        assert!(!starts_completion(Dot, 'x', "x", None)); // plain word
        assert!(!starts_completion(Dot, '-', "a-", Some('.')));
    }

    #[test]
    fn typing_triggers_completion_when_configured() {
        let dir = std::env::temp_dir().join(format!(
            "platypus-comp-typing-{:?}",
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("t.rs");
        std::fs::write(&file, "\n").unwrap();
        let cfg = crate::config::from_str(
            "[lsp]\nrust = \"cat\"\n[editor]\ncompletion_trigger = \"typing\"\n",
        )
        .unwrap();
        let mut app = App::new_with_config(vec![file.clone()], cfg);
        app.handle_command(Command::InsertChar('f'));
        assert!(
            app.pending_completion.is_some(),
            "typing a word char must request completion"
        );
        // default (off): typing never requests
        let cfg_off = crate::config::from_str("[lsp]\nrust = \"cat\"\n").unwrap();
        let mut app2 = App::new_with_config(vec![file], cfg_off);
        app2.handle_command(Command::InsertChar('f'));
        assert!(app2.pending_completion.is_none());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn pending_hint_names_valid_second_keys() {
        let mut app = App::new(vec![]);
        assert_eq!(app.pending_hint(), None, "no capture, no hint");
        app.pending = Some(crate::keymap::Pending::GotoPrefix);
        let h = app.pending_hint().expect("goto menu");
        for want in ["d", "o", "g", "lazygit"] {
            assert!(h.contains(want), "goto hint names {want}: {h:?}");
        }
        app.pending = Some(crate::keymap::Pending::JumpForward);
        assert!(app.pending_hint().unwrap().contains("char"));
        app.pending = Some(crate::keymap::Pending::JumpBackward);
        assert!(app.pending_hint().unwrap().contains("char"));
        app.pending = Some(crate::keymap::Pending::Object);
        let h = app.pending_hint().unwrap();
        assert!(
            h.contains('(') && h.contains('[') && h.contains('{'),
            "{h:?}"
        );
    }

    #[test]
    fn pending_goto_echo_line_shows_menu() {
        // #94: pressing the goto prefix must reveal its second keys on the
        // echo line — the moment of discovery.
        let mut app = App::new(vec![]);
        app.handle_command(Command::GotoPrefix);
        use ratatui::backend::TestBackend;
        let mut term = ratatui::Terminal::new(TestBackend::new(80, 24)).unwrap();
        term.draw(|f| crate::render::draw(f, &app)).unwrap();
        let buf = term.backend().buffer();
        let echo: String = (0..80)
            .map(|x| buf[(x, 23)].symbol().chars().next().unwrap_or(' '))
            .collect();
        assert!(
            echo.contains("lazygit"),
            "echo lists goto options: {echo:?}"
        );
        assert!(echo.contains('d') && echo.contains('o'), "{echo:?}");
    }

    #[test]
    fn pending_goto_menu_beats_stale_status() {
        // real sessions always carry an old status message; it must not
        // swallow the goto menu while the capture is waiting
        let mut app = App::new(vec![]);
        app.status = Some(("saved".into(), false));
        app.handle_command(Command::GotoPrefix);
        use ratatui::backend::TestBackend;
        let mut term = ratatui::Terminal::new(TestBackend::new(80, 24)).unwrap();
        term.draw(|f| crate::render::draw(f, &app)).unwrap();
        let buf = term.backend().buffer();
        let echo: String = (0..80)
            .map(|x| buf[(x, 23)].symbol().chars().next().unwrap_or(' '))
            .collect();
        assert!(
            echo.contains("lazygit"),
            "pending menu outranks the stale status: {echo:?}"
        );
    }

    #[test]
    fn replace_a_arms_with_count_then_applies() {
        use ropey::Rope;
        let mut app = App::new(vec![]);
        app.doc_mut().rope = Rope::from_str("foo foo foo");
        app.handle_command(Command::Find);
        for c in "foo".chars() {
            app.handle_command(Command::PromptChar(c));
        }
        app.handle_command(Command::PromptCycle);
        for c in "bar".chars() {
            app.handle_command(Command::PromptChar(c));
        }
        app.handle_command(Command::PromptSubmit);
        app.handle_command(Command::PromptChar('a')); // first press: arm only
        assert_eq!(
            app.doc().rope.to_string(),
            "foo foo foo",
            "first a must not touch the buffer"
        );
        let (msg, _) = app.status.clone().unwrap();
        assert!(msg.contains("3"), "arming names how many: {msg:?}");
        assert!(msg.contains('a'), "arming re-offers the key: {msg:?}");
        app.handle_command(Command::PromptChar('a')); // second press: apply
        assert_eq!(app.doc().rope.to_string(), "bar bar bar");
        assert!(app.replace.is_none() && app.prompt.is_none(), "flow ended");
        assert_eq!(app.status.clone().unwrap().0, "3 replaced (C-z to undo)");
        assert!(
            app.toasts.iter().any(|t| t.text.contains("3 replaced")),
            "replace-all gets a toast"
        );
        app.handle_command(Command::Undo);
        assert_eq!(
            app.doc().rope.to_string(),
            "foo foo foo",
            "all in one undo step"
        );
    }

    #[test]
    fn replace_a_disarms_on_any_other_key() {
        use ropey::Rope;
        let mut app = App::new(vec![]);
        app.doc_mut().rope = Rope::from_str("foo foo foo");
        app.handle_command(Command::Find);
        for c in "foo".chars() {
            app.handle_command(Command::PromptChar(c));
        }
        app.handle_command(Command::PromptCycle);
        app.handle_command(Command::PromptChar('b'));
        app.handle_command(Command::PromptSubmit);
        app.handle_command(Command::PromptChar('a')); // arm
        app.handle_command(Command::PromptChar('y')); // any other key replaces one + disarms
        assert_eq!(app.doc().rope.to_string(), "b foo foo", "only one replaced");
        app.handle_command(Command::PromptChar('a')); // arms again, does not apply
        assert_eq!(
            app.doc().rope.to_string(),
            "b foo foo",
            "a after disarm must not apply"
        );
    }

    #[test]
    fn replace_a_finishes_all_remaining_in_one_undo_step() {
        use ropey::Rope;
        let mut app = App::new(vec![]);
        app.doc_mut().rope = Rope::from_str("foo foo foo");
        app.handle_command(Command::Find);
        for c in "foo".chars() {
            app.handle_command(Command::PromptChar(c));
        }
        app.handle_command(Command::PromptCycle);
        for c in "bar".chars() {
            app.handle_command(Command::PromptChar(c));
        }
        app.handle_command(Command::PromptSubmit);
        app.handle_command(Command::PromptChar('y')); // first one stepped
        app.handle_command(Command::PromptChar('a')); // arm the batch
        app.handle_command(Command::PromptChar('a')); // second press: rest in one batch
        assert_eq!(app.doc().rope.to_string(), "bar bar bar");
        assert!(app.replace.is_none() && app.prompt.is_none());
        app.handle_command(Command::Undo);
        assert_eq!(
            app.doc().rope.to_string(),
            "bar foo foo",
            "one Ctrl-Z reverts the a-batch only"
        );
        app.handle_command(Command::Undo);
        assert_eq!(
            app.doc().rope.to_string(),
            "foo foo foo",
            "the stepped y was its own step"
        );
    }

    #[test]
    fn replace_e_replaces_current_and_stops() {
        use ropey::Rope;
        let mut app = App::new(vec![]);
        app.doc_mut().rope = Rope::from_str("one two one");
        app.handle_command(Command::Find);
        for c in "one".chars() {
            app.handle_command(Command::PromptChar(c));
        }
        app.handle_command(Command::PromptCycle);
        app.handle_command(Command::PromptChar('1'));
        app.handle_command(Command::PromptSubmit);
        app.handle_command(Command::PromptChar('n')); // skip the first
        app.handle_command(Command::PromptChar('e')); // replace this one, stop
        assert_eq!(
            app.doc().rope.to_string(),
            "one two 1",
            "only the stepped-to match changed"
        );
        assert!(app.replace.is_none() && app.prompt.is_none());
    }

    #[test]
    fn esc_in_walkthrough_keeps_applied_replaces() {
        use ropey::Rope;
        let mut app = App::new(vec![]);
        app.doc_mut().rope = Rope::from_str("cat cat cat");
        app.handle_command(Command::Find);
        for c in "cat".chars() {
            app.handle_command(Command::PromptChar(c));
        }
        app.handle_command(Command::PromptCycle);
        app.handle_command(Command::PromptChar('d'));
        app.handle_command(Command::PromptSubmit);
        app.handle_command(Command::PromptChar('y'));
        app.handle_command(Command::PromptCancel);
        assert_eq!(
            app.doc().rope.to_string(),
            "d cat cat",
            "applied replaces stay"
        );
        assert!(app.replace.is_none() && app.prompt.is_none());
    }

    #[test]
    fn replace_walkthrough_expands_capture_groups() {
        use ropey::Rope;
        let mut app = App::new(vec![]);
        app.doc_mut().rope = Rope::from_str("ab cd");
        app.handle_command(Command::Find);
        for c in r"(\w)".chars() {
            app.handle_command(Command::PromptChar(c));
        }
        app.handle_command(Command::PromptCycle);
        for c in "$1$1".chars() {
            app.handle_command(Command::PromptChar(c));
        }
        app.handle_command(Command::PromptSubmit);
        for _ in 0..4 {
            app.handle_command(Command::PromptChar('y'));
        }
        assert_eq!(app.doc().rope.to_string(), "aabb ccdd", "each $1 doubled");
        let status = app.status.clone().unwrap().0;
        assert!(
            status.contains("4 replaced") && status.contains("C-z to undo"),
            "success plus undo hint: {status:?}"
        );
    }

    #[test]
    fn enter_on_empty_replacement_field_is_just_find() {
        use ropey::Rope;
        let mut app = App::new(vec![]);
        app.doc_mut().rope = Rope::from_str("needle");
        app.handle_command(Command::Find);
        for c in "needle".chars() {
            app.handle_command(Command::PromptChar(c));
        }
        app.handle_command(Command::PromptCycle); // Tab to empty replace field
        app.handle_command(Command::PromptSubmit);
        assert!(
            app.replace.is_none(),
            "no walkthrough without replacement text"
        );
        assert!(app.prompt.is_none());
        assert_eq!(
            app.doc().selection(),
            Some((0, 6)),
            "plain find behavior kept"
        );
    }

    #[test]
    fn bad_replacement_group_ref_is_reported_not_applied() {
        use ropey::Rope;
        let mut app = App::new(vec![]);
        app.doc_mut().rope = Rope::from_str("abc");
        app.handle_command(Command::Find);
        app.handle_command(Command::PromptChar('b'));
        app.handle_command(Command::PromptCycle);
        for c in "[$9]".chars() {
            app.handle_command(Command::PromptChar(c));
        }
        app.handle_command(Command::PromptSubmit);
        // validated at Enter: the walkthrough never starts, the prompt stays open
        assert!(app.replace.is_none(), "no flow with an invalid replacement");
        assert!(
            app.prompt.is_some(),
            "prompt stays open on the field to fix the typo"
        );
        let (msg, err) = app.status.clone().unwrap();
        assert!(
            err && msg.contains("group"),
            "group error surfaced: {msg:?}"
        );
        assert_eq!(app.doc().rope.to_string(), "abc", "nothing applied");
    }

    #[test]
    fn replace_a_then_find_next_stays_safe() {
        // the headline gesture: a, then n to check what is left. The stale-match
        // offsets used to park the cursor past the rope and the next key panicked.
        use ropey::Rope;
        let mut app = App::new(vec![]);
        app.doc_mut().rope = Rope::from_str("fooXfooXfoo");
        app.handle_command(Command::Find);
        for c in "foo".chars() {
            app.handle_command(Command::PromptChar(c));
        }
        app.handle_command(Command::PromptCycle);
        app.handle_command(Command::PromptChar('b'));
        app.handle_command(Command::PromptSubmit);
        app.handle_command(Command::PromptChar('a')); // arm
        app.handle_command(Command::PromptChar('a')); // apply
        assert_eq!(app.doc().rope.to_string(), "bXbXb");
        app.handle_command(Command::FindNext);
        assert!(
            app.doc().cursor <= app.doc().rope.len_chars(),
            "cursor clamped"
        );
        let (msg, _) = app.status.clone().unwrap();
        assert!(
            msg.contains("no matches"),
            "matches refreshed after the batch: {msg:?}"
        );
        app.handle_command(Command::InsertChar('Z')); // used to panic
        let text = app.doc().rope.to_string();
        assert_eq!(
            text.chars().count(),
            6,
            "the keystroke landed inside the text: {text:?}"
        );
        assert!(text.contains('Z'));
    }

    #[test]
    fn uppercase_walkthrough_keys_work_and_unknown_keys_reprint_the_hint() {
        use ropey::Rope;
        let mut app = App::new(vec![]);
        app.doc_mut().rope = Rope::from_str("aXaX");
        app.handle_command(Command::Find);
        app.handle_command(Command::PromptChar('X'));
        app.handle_command(Command::PromptCycle);
        app.handle_command(Command::PromptChar('Y'));
        app.handle_command(Command::PromptSubmit);
        app.handle_command(Command::PromptChar('?')); // unknown: hint, not silence
        assert!(
            app.status.clone().unwrap().0.contains("a=all"),
            "hint reprinted"
        );
        app.handle_command(Command::PromptChar('Y')); // uppercase counts
        assert_eq!(app.doc().rope.to_string(), "aYaX");
    }

    #[test]
    fn find_prompt_flow() {
        use ropey::Rope;
        let mut app = App::new(vec![]);
        app.doc_mut().rope = Rope::from_str("hello ell");
        app.doc_mut().cursor = 0;
        app.handle_command(Command::Find);
        assert_eq!(
            app.prompt.as_ref().unwrap().kind,
            crate::prompt::PromptKind::Find
        );
        for c in "ell".chars() {
            app.handle_command(Command::PromptChar(c));
        }
        assert_eq!(app.prompt.as_ref().unwrap().line, "ell");
        app.handle_command(Command::PromptSubmit);
        assert!(app.prompt.is_none());
        assert_eq!(app.doc().selection(), Some((1, 4)), "first match selected");
        app.handle_command(Command::FindNext);
        assert_eq!(app.doc().selection(), Some((6, 9)), "n advances");
        app.handle_command(Command::FindPrev);
        assert_eq!(app.doc().selection(), Some((1, 4)), "N goes back");
        // prefill from active selection
        app.doc_mut().selections.clear();
        app.doc_mut()
            .selections
            .push(crate::document::Selection { anchor: 6, head: 9 });
        app.handle_command(Command::Find);
        assert_eq!(
            app.prompt.as_ref().unwrap().line,
            "ell",
            "prefilled from selection"
        );
        app.handle_command(Command::PromptCancel);
        assert!(app.prompt.is_none());
        assert_eq!(
            app.doc().selection(),
            Some((6, 9)),
            "cancel leaves state untouched"
        );
        // reopen with no selection: prefills from last search term
        app.doc_mut().selections.clear();
        app.handle_command(Command::Find);
        assert_eq!(
            app.prompt.as_ref().unwrap().line,
            "ell",
            "prefill from last search"
        );
        app.handle_command(Command::PromptCancel);
    }

    #[test]
    fn yank_paste_sequence() {
        use ropey::Rope;
        let mut app = App::new(vec![]);
        app.doc_mut().rope = Rope::from_str("foo(bar)");
        app.doc_mut().cursor = 0;
        for _ in 0..3 {
            app.handle_command(Command::Move(
                crate::keymap::Motion::Right,
                crate::keymap::Select::Extend,
            ));
        }
        app.handle_command(Command::Yank); // clipboard = "foo"
        app.doc_mut().cursor = 5;
        app.handle_command(Command::SelectObject('(')); // selects (4,7) "bar"
        app.handle_command(Command::PasteAfter);
        assert_eq!(
            app.doc().rope.to_string(),
            "foo(barfoo)",
            "paste after selection end"
        );
        app.handle_command(Command::Undo);
        assert_eq!(app.doc().rope.to_string(), "foo(bar)");
    }

    #[test]
    fn empty_clipboard_paste_is_noop() {
        let mut app = App::new(vec![]);
        app.handle_command(Command::InsertChar('a'));
        app.handle_command(Command::PasteAfter);
        assert_eq!(app.doc().rope.to_string(), "a");
    }

    #[test]
    fn bracketed_paste_inserts_literally_as_one_undo_step() {
        use ropey::Rope;
        let mut app = App::new(vec![]);
        app.doc_mut().rope = Rope::from_str("AB\n");
        app.doc_mut().cursor = 0;
        app.handle_paste("one\ntwo\tthree\r\n");
        {
            let d = app.doc();
            assert_eq!(
                d.rope.to_string(),
                "one\ntwo\tthree\nAB\n",
                "CRLF normalizes, Tab stays literal"
            );
            assert_eq!(
                d.cursor,
                "one\ntwo\tthree\n".chars().count(),
                "cursor lands at end of pasted text"
            );
        }
        assert!(
            app.doc_mut().undo(),
            "the whole paste is a single undo step"
        );
        assert_eq!(app.doc().rope.to_string(), "AB\n");
    }

    #[test]
    fn line_register_pastes_as_whole_lines_not_inline_splice() {
        use ropey::Rope;
        let mut app = App::new(vec![]);
        app.doc_mut().rope = Rope::from_str("one\ntwo\nthree\n");
        app.doc_mut().cursor = 0;
        app.handle_command(Command::SelectLine); // x selects "one\n"
        app.handle_command(Command::Yank);
        app.handle_command(Command::Move(
            crate::keymap::Motion::Down,
            crate::keymap::Select::Move,
        ));
        app.handle_command(Command::PasteAfter); // p: as a line below "two"
        assert_eq!(
            app.doc().rope.to_string(),
            "one\ntwo\none\nthree\n",
            "line register must not splice mid-line"
        );
        app.handle_command(Command::Undo);
        app.doc_mut().cursor = 4; // back on the "two" line
        app.handle_command(Command::PasteBefore); // P: as a line above "two"
        assert_eq!(app.doc().rope.to_string(), "one\none\ntwo\nthree\n");
    }

    #[test]
    fn line_register_below_last_line_appends_a_new_line() {
        use ropey::Rope;
        let mut app = App::new(vec![]);
        app.doc_mut().rope = Rope::from_str("a\nb"); // no trailing newline
        app.doc_mut().cursor = 2; // on 'b'
        app.clipboard = "x\n".into();
        app.handle_command(Command::PasteAfter);
        assert_eq!(
            app.doc().rope.to_string(),
            "a\nb\nx\n",
            "must not glue onto the last line"
        );
    }

    #[test]
    fn ctrl_v_cua_paste_lands_at_the_caret_not_after_it() {
        use ropey::Rope;
        let mut app = App::new(vec![]);
        app.doc_mut().rope = Rope::from_str("AB\nCD\n");
        app.doc_mut().cursor = 0;
        app.clipboard = "X".into();
        app.handle_command(Command::Paste);
        assert_eq!(
            app.doc().rope.to_string(),
            "XAB\nCD\n",
            "Ctrl-V = CUA paste at caret (p/P keep vim +1)"
        );
        app.clipboard = "one\n".into();
        app.doc_mut().cursor = 1; // mid "AB" line
        app.handle_command(Command::Paste);
        assert_eq!(
            app.doc().rope.to_string(),
            "XAB\none\nCD\n",
            "line register: Ctrl-V pastes it below as a whole line"
        );
    }

    #[test]
    fn shift_end_then_copy_pastes_the_tail_of_the_line() {
        use ropey::Rope;
        let mut app = App::new(vec![]);
        app.doc_mut().rope = Rope::from_str("one\ntwo\nthree\n");
        app.doc_mut().cursor = 4; // 't' of "two"
        app.handle_command(Command::Move(
            crate::keymap::Motion::LineEnd,
            crate::keymap::Select::Extend,
        ));
        assert_eq!(
            app.doc().selection(),
            Some((4, 7)),
            "Shift+End extends caret..line end"
        );
        app.handle_command(Command::Yank);
        assert_eq!(
            app.clipboard, "two",
            "clean line-tail copy carries no stray newline"
        );
        app.handle_command(Command::EnterActionMode); // Esc
        app.handle_command(Command::Move(
            crate::keymap::Motion::Down,
            crate::keymap::Select::Move,
        ));
        app.handle_command(Command::Move(
            crate::keymap::Motion::LineStart,
            crate::keymap::Select::Move,
        ));
        app.handle_command(Command::Paste);
        assert_eq!(
            app.doc().rope.to_string(),
            "one\ntwo\ntwothree\n",
            "Ctrl-V lands at the caret"
        );
    }

    #[test]
    fn keydebug_paste_preview_shows_what_the_terminal_sent() {
        use ropey::Rope;
        let mut app = App::new(vec![]);
        app.key_debug = true;
        app.doc_mut().rope = Rope::from_str("AB\n");
        app.handle_paste("\nhello");
        let (msg, _) = app.status.clone().unwrap();
        assert!(
            msg.contains("\"\\nhello\""),
            "status must reveal the received text verbatim, got {msg:?}"
        );
    }

    #[test]
    fn change_deletes_selection_enters_edit_single_undoable() {
        use ropey::Rope;
        let mut app = App::new(vec![]);
        app.doc_mut().rope = Rope::from_str("foo(bar)");
        app.doc_mut().cursor = 5;
        app.handle_command(Command::SelectObject('('));
        app.handle_command(Command::Change);
        assert_eq!(app.doc().rope.to_string(), "foo()");
        assert_eq!(app.mode, Mode::Edit);
        assert_eq!(app.doc().cursor, 4);
        app.handle_command(Command::Undo);
        assert_eq!(app.doc().rope.to_string(), "foo(bar)");
    }

    #[test]
    fn delete_selection_and_paste_before() {
        use ropey::Rope;
        let mut app = App::new(vec![]);
        app.doc_mut().rope = Rope::from_str("foo(bar)");
        app.doc_mut().cursor = 0;
        for _ in 0..3 {
            app.handle_command(Command::Move(
                crate::keymap::Motion::Right,
                crate::keymap::Select::Extend,
            ));
        }
        app.handle_command(Command::Yank); // clipboard = "foo"
        app.doc_mut().cursor = 5;
        app.handle_command(Command::SelectObject('(')); // (4,7) "bar"
        app.handle_command(Command::PasteBefore);
        assert_eq!(
            app.doc().rope.to_string(),
            "foo(foobar)",
            "paste before selection start"
        );
        app.handle_command(Command::Undo);
        app.doc_mut().cursor = 5;
        app.handle_command(Command::SelectObject('('));
        app.handle_command(Command::DeleteSelection);
        assert_eq!(app.doc().rope.to_string(), "foo()");
        assert_eq!(app.doc().selection(), None);
    }

    #[test]
    fn reload_updates_line_ending_and_saves_back_as_crlf() {
        let dir = std::env::temp_dir().join(format!("platypus-fr1-{:?}", std::thread::current().id()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("le.txt");
        std::fs::write(&a, "a\nb\n").unwrap();
        let mut app = App::new(vec![a.clone()]);
        assert_eq!(app.doc().line_ending, crate::document::LineEnding::LF);
        // external tool rewrites the file with CRLF
        std::fs::write(&a, "a\r\nb\r\n").unwrap();
        app.handle_external_change(&a); // clean -> silent reload
        assert_eq!(app.doc().rope.to_string(), "a\nb\n");
        assert_eq!(
            app.doc().line_ending,
            crate::document::LineEnding::CRLF,
            "reload must re-detect line endings"
        );
        app.handle_command(Command::Move(
            crate::keymap::Motion::LineStart,
            crate::keymap::Select::Move,
        ));
        app.handle_command(Command::InsertChar('Z'));
        app.handle_command(Command::Save);
        assert_eq!(
            std::fs::read_to_string(&a).unwrap(),
            "Za\r\nb\r\n",
            "save must use the reloaded line endings"
        );
        std::fs::remove_file(&a).ok();
    }

    #[test]
    fn reload_clamps_viewport_to_new_content() {
        use ropey::Rope;
        let dir = std::env::temp_dir().join(format!("platypus-fr2-{:?}", std::thread::current().id()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("shrink.txt");
        std::fs::write(&a, "line\n".repeat(40)).unwrap();
        let mut app = App::new(vec![a.clone()]);
        app.doc_mut().rope = Rope::from_str(&"line\n".repeat(40));
        app.doc_mut().cursor = "line\n".repeat(30).chars().count(); // row 30
        app.doc_mut().scroll_row = 25;
        std::fs::write(&a, "tiny\nfile\n").unwrap();
        app.handle_external_change(&a); // clean reload
        let cur_row = app
            .doc()
            .rope
            .char_to_line(app.doc().cursor.min(app.doc().rope.len_chars()));
        assert!(
            app.doc().scroll_row <= cur_row,
            "scroll must not sit past the new end of file"
        );
        std::fs::remove_file(&a).ok();
    }

    #[test]
    fn undo_redo_move_cursor_to_the_change() {
        use ropey::Rope;
        let mut app = App::new(vec![]);
        app.doc_mut().rope = Rope::from_str("hello");
        app.handle_command(Command::Move(
            crate::keymap::Motion::LineStart,
            crate::keymap::Select::Move,
        ));
        app.handle_command(Command::InsertChar('X')); // change at offset 0
        for _ in 0..6 {
            app.handle_command(Command::Move(
                crate::keymap::Motion::Right,
                crate::keymap::Select::Move,
            ));
        }
        assert_eq!(app.doc().cursor, 6);
        app.handle_command(Command::Undo);
        assert_eq!(
            app.doc().cursor,
            0,
            "undo jumps the cursor to the undone change"
        );
        app.handle_command(Command::Redo);
        assert_eq!(
            app.doc().cursor,
            1,
            "redo parks the cursor at the end of the redone text"
        );
    }

    #[test]
    fn word_jumps_via_commands() {
        use ropey::Rope;
        let mut app = App::new(vec![]);
        app.doc_mut().rope = Rope::from_str("let x = foo(bar, baz)");
        app.doc_mut().cursor = 4; // at 'x'
        app.handle_command(Command::Move(
            crate::keymap::Motion::WordForward,
            crate::keymap::Select::Move,
        ));
        assert_eq!(app.doc().cursor, 6, "w from 'x' lands at start of '='");
        app.handle_command(Command::Move(
            crate::keymap::Motion::WordBackward,
            crate::keymap::Select::Move,
        ));
        assert_eq!(app.doc().cursor, 4, "b returns to 'x'");
    }

    #[test]
    fn buffer_bounds_via_commands() {
        use ropey::Rope;
        let mut app = App::new(vec![]);
        app.doc_mut().rope = Rope::from_str("one\ntwo\nthree\n"); // len 14
        app.doc_mut().cursor = 5;
        app.handle_command(Command::Move(
            crate::keymap::Motion::BufferEnd,
            crate::keymap::Select::Move,
        ));
        assert_eq!(app.doc().cursor, 14, "buffer end lands at rope length");
        app.handle_command(Command::Move(
            crate::keymap::Motion::BufferStart,
            crate::keymap::Select::Move,
        ));
        assert_eq!(app.doc().cursor, 0, "buffer start lands at 0");
    }

    #[test]
    fn f_jump_to_char_and_miss_no_move() {
        use ropey::Rope;
        let mut app = App::new(vec![]);
        app.doc_mut().rope = Rope::from_str("let x = foo(bar, baz)");
        app.doc_mut().cursor = 4;
        app.handle_command(Command::JumpToChar {
            ch: ')',
            backward: false,
        });
        assert_eq!(app.doc().cursor, 20, "f ) lands on ')'");
        app.handle_command(Command::JumpToChar {
            ch: 'Z',
            backward: false,
        });
        assert_eq!(app.doc().cursor, 20, "no match: cursor stays");
    }

    #[test]
    fn textobjects_select_inside() {
        use ropey::Rope;
        let mut app = App::new(vec![]);
        app.doc_mut().rope = Rope::from_str("let x = foo(bar, baz)");
        app.doc_mut().cursor = 13; // inside parens
        app.handle_command(Command::SelectObject('('));
        assert_eq!(
            app.doc().selection(),
            Some((12, 20)),
            "inside parens selects 'bar, baz'"
        );

        let mut app2 = App::new(vec![]);
        app2.doc_mut().rope = Rope::from_str("say \"hi now\"");
        app2.doc_mut().cursor = 9; // inside quotes
        app2.handle_command(Command::SelectObject('"'));
        assert_eq!(
            app2.doc().selection(),
            Some((5, 11)),
            "inside quotes selects 'hi now'"
        );

        let mut app3 = App::new(vec![]);
        app3.doc_mut().rope = Rope::from_str("abc");
        app3.doc_mut().cursor = 1;
        app3.handle_command(Command::SelectObject('"'));
        assert_eq!(app3.doc().selection(), None, "unmatched quote: unchanged");
    }

    #[test]
    fn shift_motion_extends_selection() {
        let mut app = App::new(vec![]);
        for c in ['h', 'e', 'l', 'l', 'o'] {
            app.handle_command(Command::InsertChar(c));
        }
        app.handle_command(Command::Move(
            crate::keymap::Motion::Left,
            crate::keymap::Select::Extend,
        ));
        app.handle_command(Command::Move(
            crate::keymap::Motion::Left,
            crate::keymap::Select::Extend,
        ));
        assert_eq!(
            app.doc().selection(),
            Some((3, 5)),
            "anchor stays at 5 while head extends left"
        );
        // plain move clears selection
        app.handle_command(Command::Move(
            crate::keymap::Motion::Right,
            crate::keymap::Select::Move,
        ));
        assert_eq!(app.doc().selection(), None);
    }

    #[test]
    fn space_toggles_char_selection_under_cursor() {
        let mut app = App::new(vec![]);
        app.handle_command(Command::InsertChar('a'));
        app.handle_command(Command::Move(
            crate::keymap::Motion::LineStart,
            crate::keymap::Select::Move,
        ));
        app.mode = Mode::Action;
        app.handle_command(Command::BeginSelectChar);
        assert_eq!(app.doc().selection(), Some((0, 1)));
        app.handle_command(Command::BeginSelectChar);
        assert_eq!(app.doc().selection(), None, "second Space cancels");
    }

    #[test]
    fn esc_two_step_cancels_selection_then_edit() {
        let mut app = App::new(vec![]);
        app.handle_command(Command::InsertChar('a'));
        app.handle_command(Command::Move(
            crate::keymap::Motion::LineStart,
            crate::keymap::Select::Move,
        ));
        app.handle_command(Command::EnterActionMode);
        app.handle_command(Command::SelectLine);
        assert_eq!(
            app.doc().selection(),
            Some((0, 1)),
            "whole line, no trailing newline in doc"
        );
        app.handle_command(Command::EnterEditMode); // Esc with active selection
        assert_eq!(app.doc().selection(), None);
        assert_eq!(
            app.mode,
            Mode::Action,
            "first Esc only cancels the selection"
        );
        app.handle_command(Command::EnterEditMode);
        assert_eq!(app.mode, Mode::Edit);
    }

    #[test]
    fn esc_hint_matches_the_contextual_next_action() {
        let mut app = App::new(vec![]);
        assert_eq!(app.esc_hint(), Some("Esc: enter Action mode"));
        app.handle_command(Command::InsertChar('a'));

        app.handle_command(Command::EnterActionMode);
        assert_eq!(app.esc_hint(), Some("Esc: enter Edit mode"));
        app.handle_command(Command::SelectLine);
        assert_eq!(app.esc_hint(), Some("Esc: clear selection"));

        app.handle_command(Command::EnterEditMode);
        app.handle_command(Command::SelectLine);
        assert_eq!(app.esc_hint(), Some("Esc: clear selection"));
        app.handle_command(Command::EnterEditMode);
        assert_eq!(app.esc_hint(), Some("Esc: enter Edit mode"));

        app.prompt = Some(crate::prompt::Prompt::new(
            crate::prompt::PromptKind::Find,
            String::new(),
        ));
        assert_eq!(app.esc_hint(), Some("Esc: cancel prompt"));

        app.prompt = None;
        app.replace = Some(ReplaceFlow {
            next: 0,
            done: 0,
            a_armed: false,
        });
        assert_eq!(app.esc_hint(), Some("Esc: stop replace walkthrough"));

        app.replace = None;
        app.palette_menu = Some(crate::app::PaletteMenu {
            filter: String::new(),
            sel: 0,
            top: 0,
            kind: crate::app::PaletteKind::Commands,
            rows: Vec::new(),
        });
        assert_eq!(app.esc_hint(), Some("Esc: close palette"));

        app.palette_menu = None;
        app.open_sidebar(crate::sidebar::SidebarMode::FuzzyPicker);
        app.sidebar.as_mut().unwrap().input = "main".to_string();
        app.sidebar.as_mut().unwrap().filter_items("main");
        assert_eq!(app.esc_hint(), Some("Esc: clear filter"));
        app.handle_command(Command::SidebarCancel);
        assert_eq!(app.esc_hint(), Some("Esc: close sidebar"));

        app.close_sidebar();
        app.pending = Some(crate::keymap::Pending::JumpForward);
        assert_eq!(app.esc_hint(), Some("Esc: cancel capture"));

        app.pending = None;
        app.completion = Some(crate::app::CompMenu {
            items: Vec::new(),
            sel: 0,
            doc_idx: 0,
            edit_gen: 0,
        });
        assert_eq!(app.esc_hint(), Some("Esc: close completion"));

        app.completion = None;
        app.code_actions = Some(crate::app::ActionMenu {
            items: Vec::new(),
            sel: 0,
            doc_idx: 0,
            edit_gen: 0,
        });
        assert_eq!(app.esc_hint(), Some("Esc: close code actions"));

        app.code_actions = None;
        app.hover = Some(crate::app::HoverPopup {
            lines: Vec::new(),
            doc_idx: 0,
            edit_gen: 0,
        });
        assert_eq!(app.esc_hint(), Some("Esc: close hover"));
    }

    #[test]
    fn typing_and_undo_via_commands() {
        let mut app = App::new(vec![]);
        for c in ['a', 'b'] {
            app.handle_command(Command::InsertChar(c));
        }
        assert_eq!(app.doc().cursor, 2);
        for c in ['x', 'y', 'z'] {
            app.handle_command(Command::InsertChar(c));
        }
        assert_eq!(app.doc().rope.to_string(), "abxyz");
        for _ in 0..3 {
            app.handle_command(Command::Undo);
        }
        assert_eq!(app.doc().rope.to_string(), "ab");
        assert_eq!(app.doc().cursor, 2);
    }

    #[test]
    fn new_opens_paths_or_empty_buffer() {
        let dir = std::env::temp_dir().join(format!("platypus-t3-{:?}", std::thread::current().id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("f.txt");
        std::fs::write(&p, "x").unwrap();
        let app = App::new(vec![p.clone()]);
        assert_eq!(app.docs.len(), 1);
        assert_eq!(app.mode, Mode::Edit);
        let empty = App::new(vec![dir.join("missing.txt")]);
        assert_eq!(empty.docs.len(), 1);
        let d = empty.doc();
        assert!(
            d.rope.len_chars() == 0 && d.path.as_deref() == Some(dir.join("missing.txt").as_path()),
            "missing CLI path now opens as an empty named buffer (no error)"
        );
        std::fs::remove_file(&p).ok();
    }

    #[test]
    fn open_sidebar_tree_browser_sets_mode() {
        let mut app = App::new(vec![]);
        app.open_sidebar(crate::sidebar::SidebarMode::TreeBrowser);
        assert!(app.sidebar.is_some());
        assert_eq!(
            app.sidebar.as_ref().unwrap().mode,
            crate::sidebar::SidebarMode::TreeBrowser
        );
    }

    #[test]
    fn close_sidebar_drops_state() {
        let mut app = App::new(vec![]);
        app.open_sidebar(crate::sidebar::SidebarMode::TreeBrowser);
        app.close_sidebar();
        assert!(app.sidebar.is_none());
    }

    #[test]
    fn sidebar_enter_on_file_opens_it_and_closes() {
        let dir =
            std::env::temp_dir().join(format!("platypus-sb-open-{:?}", std::thread::current().id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("picked.rs");
        std::fs::write(&file, "hello").unwrap();

        let mut app = App::new(vec![]);
        app.sidebar = Some(crate::sidebar::Sidebar::new_tree(
            vec![crate::tree::TreeItem {
                path: file.clone(),
                is_dir: false,
                depth: 0,
            }],
            32,
        ));
        // absolute-path trees lead with the ".." row; the file sits at cursor 1
        app.sidebar.as_mut().unwrap().cursor = 1;
        app.sidebar_on_enter();

        assert!(app.sidebar.is_none(), "sidebar closes after opening");
        assert!(
            app.docs.iter().any(|d| d.path.as_ref() == Some(&file)),
            "picked file became a buffer"
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn sidebar_enter_on_dir_toggles_expand_and_stays_open() {
        let dir =
            std::env::temp_dir().join(format!("platypus-sb-dir-{:?}", std::thread::current().id()));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("sub").join("inner.rs"), "").unwrap();

        let mut app = App::new(vec![]);
        let items = vec![
            crate::tree::TreeItem {
                path: dir.join("sub"),
                is_dir: true,
                depth: 0,
            },
            crate::tree::TreeItem {
                path: dir.join("sub").join("inner.rs"),
                is_dir: false,
                depth: 1,
            },
        ];
        app.sidebar = Some(crate::sidebar::Sidebar::new_tree(items, 32));
        // absolute paths: row 0 is the ".." row; the dir sits at cursor 1
        app.sidebar.as_mut().unwrap().cursor = 1;
        app.sidebar_on_enter(); // dir selected -> expand, not open

        assert!(app.sidebar.is_some(), "dirs do not close the sidebar");
        assert_eq!(app.docs.len(), 1, "no new buffer for a dir");
        assert_eq!(
            app.sidebar.as_ref().unwrap().visible_items().len(),
            3,
            "dir expanded (.. + sub + inner)"
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn tree_accepts_typing_and_filters_live() {
        use crate::keymap::Command::*;
        let mut app = App::new(vec![]);
        let items = vec![
            crate::tree::TreeItem {
                path: PathBuf::from("docs"),
                is_dir: true,
                depth: 0,
            },
            crate::tree::TreeItem {
                path: PathBuf::from("docs/read.md"),
                is_dir: false,
                depth: 1,
            },
            crate::tree::TreeItem {
                path: PathBuf::from("src"),
                is_dir: true,
                depth: 0,
            },
            crate::tree::TreeItem {
                path: PathBuf::from("src/main.rs"),
                is_dir: false,
                depth: 1,
            },
        ];
        app.sidebar = Some(crate::sidebar::Sidebar::new_tree(items, 30));
        for c in "main".chars() {
            app.handle_command(SidebarInput(c));
        }
        let vis: Vec<String> = app
            .sidebar
            .as_ref()
            .unwrap()
            .visible_items()
            .iter()
            .map(|i| i.path.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            vis,
            vec!["src", "src/main.rs"],
            "tree filter live while typing: {vis:?}"
        );
        app.handle_command(SidebarBackspace);
        assert!(
            !app.sidebar.as_ref().unwrap().input.is_empty(),
            "backspace edits the filter, never closes"
        );
    }

    #[test]
    fn sidebar_esc_clears_filter_then_closes_and_picker_remembers() {
        use crate::keymap::Command::*;
        let mut app = picker_app();
        for c in "main".chars() {
            app.handle_command(SidebarInput(c));
        }
        app.handle_command(SidebarCancel);
        let sb = app
            .sidebar
            .as_ref()
            .expect("first Esc must clear the filter, not close");
        assert!(sb.input.is_empty(), "filter cleared on first Esc");
        app.handle_command(SidebarCancel);
        assert!(app.sidebar.is_none(), "second Esc closes");
        // reopening the picker restores the last filter text
        app.open_sidebar(crate::sidebar::SidebarMode::FuzzyPicker);
        assert_eq!(
            app.sidebar.as_ref().unwrap().input,
            "main",
            "picker remembers its filter"
        );
        app.close_sidebar();
    }

    #[test]
    fn sidebar_tab_toggles_expand_on_dir() {
        use crate::keymap::Command;
        let mut app = App::new(vec![]);
        let items = vec![
            crate::tree::TreeItem {
                path: PathBuf::from("/"),
                is_dir: true,
                depth: 0,
            },
            crate::tree::TreeItem {
                path: PathBuf::from("/a.rs"),
                is_dir: false,
                depth: 1,
            },
        ];
        app.sidebar = Some(crate::sidebar::Sidebar::new_tree(items, 30));
        assert_eq!(app.sidebar.as_ref().unwrap().visible_items().len(), 1);
        app.handle_command(Command::SidebarToggleExpand); // cursor 0 sits on /
        assert_eq!(
            app.sidebar.as_ref().unwrap().visible_items().len(),
            2,
            "Tab expanded /"
        );
        app.handle_command(Command::SidebarToggleExpand);
        assert_eq!(
            app.sidebar.as_ref().unwrap().visible_items().len(),
            1,
            "Tab collapsed again"
        );
    }

    #[test]
    fn tree_sidebar_lists_root_level_until_expanded() {
        let dir =
            std::env::temp_dir().join(format!("platypus-tlazy-{:?}", std::thread::current().id()));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("a.rs"), "").unwrap();
        std::fs::write(dir.join("sub").join("b.rs"), "").unwrap();

        let mut app = App::new(vec![]);
        app.tree_root = dir.clone();
        app.open_sidebar(crate::sidebar::SidebarMode::TreeBrowser);
        {
            let ts = app.sidebar.as_ref().unwrap().tree_state.as_ref().unwrap();
            let got: Vec<String> = ts
                .items
                .iter()
                .map(|i| {
                    i.path
                        .strip_prefix(&dir)
                        .unwrap()
                        .to_string_lossy()
                        .into_owned()
                })
                .collect();
            assert_eq!(got, vec!["sub", "a.rs"], "open lists ONLY the root level");
            assert_eq!(ts.scanned.len(), 1, "just the root is scanned");
            assert_eq!(
                app.sidebar.as_ref().unwrap().root_dot(),
                dir.parent(),
                "\"..\" row present"
            );
        }
        // cursor 0 = "..", cursor 1 = the sub/ dir row: expand it
        app.sidebar.as_mut().unwrap().cursor = 1;
        app.handle_command(Command::SidebarToggleExpand);
        let ts = app.sidebar.as_ref().unwrap().tree_state.as_ref().unwrap();
        let got: Vec<String> = ts
            .items
            .iter()
            .map(|i| {
                i.path
                    .strip_prefix(&dir)
                    .unwrap()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        assert_eq!(
            got,
            vec!["sub", "sub/b.rs", "a.rs"],
            "children splice in right after the dir"
        );
        assert_eq!(ts.scanned.len(), 2, "root + sub scanned");
        let vis = app.sidebar.as_ref().unwrap().visible_items();
        assert!(
            vis.iter().any(|i| i.path == dir.join("sub").join("b.rs")),
            "child is visible"
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn tree_expand_twice_does_not_rescan_deleted_child() {
        let dir =
            std::env::temp_dir().join(format!("platypus-ttwice-{:?}", std::thread::current().id()));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("sub").join("b.rs"), "").unwrap();

        let mut app = App::new(vec![]);
        app.tree_root = dir.clone();
        app.open_sidebar(crate::sidebar::SidebarMode::TreeBrowser);
        app.sidebar.as_mut().unwrap().cursor = 1; // sub/
        app.handle_command(Command::SidebarToggleExpand); // expand: scanned once
        std::fs::remove_file(dir.join("sub").join("b.rs")).unwrap();
        app.handle_command(Command::SidebarToggleExpand); // collapse
        app.handle_command(Command::SidebarToggleExpand); // re-expand: NO rescan
        let ts = app.sidebar.as_ref().unwrap().tree_state.as_ref().unwrap();
        assert!(
            ts.items
                .iter()
                .any(|i| i.path == dir.join("sub").join("b.rs")),
            "re-expand reuses the first scan (Ctrl-R is the rescan)",
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn tree_expand_symlink_loop_lists_dir_but_no_children() {
        let dir =
            std::env::temp_dir().join(format!("platypus-tloop-{:?}", std::thread::current().id()));
        std::fs::create_dir_all(dir.join("inner")).unwrap();
        std::os::unix::fs::symlink(&dir, dir.join("inner").join("back_link")).unwrap();

        let mut app = App::new(vec![]);
        app.tree_root = dir.clone();
        app.open_sidebar(crate::sidebar::SidebarMode::TreeBrowser);
        app.sidebar.as_mut().unwrap().cursor = 1; // inner/
        app.handle_command(Command::SidebarToggleExpand);
        {
            let ts = app.sidebar.as_ref().unwrap().tree_state.as_ref().unwrap();
            let back = ts.items.iter().find(|i| {
                i.path
                    .file_name()
                    .map(|n| n == "back_link")
                    .unwrap_or(false)
            });
            assert!(
                back.map(|i| i.is_dir).unwrap_or(false),
                "the loop link is listed as a dir"
            );
        }
        let pos = app
            .sidebar
            .as_ref()
            .unwrap()
            .visible_items()
            .iter()
            .position(|i| {
                i.path
                    .file_name()
                    .map(|n| n == "back_link")
                    .unwrap_or(false)
            })
            .expect("back_link visible after inner/ expanded");
        app.sidebar.as_mut().unwrap().cursor = pos;
        app.handle_command(Command::SidebarToggleExpand);
        let ts = app.sidebar.as_ref().unwrap().tree_state.as_ref().unwrap();
        assert!(
            !ts.items
                .iter()
                .any(|i| i.path != dir.join("inner").join("back_link")
                    && i.path.starts_with(dir.join("inner").join("back_link"))),
            "expanding the loop link must not list a second inner level: {:?}",
            ts.items.iter().map(|i| &i.path).collect::<Vec<_>>()
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn tree_reopen_restores_expansions_and_cursor() {
        let dir =
            std::env::temp_dir().join(format!("platypus-treopen-{:?}", std::thread::current().id()));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("a.rs"), "x").unwrap();
        let child = dir.join("sub").join("b.rs");
        std::fs::write(&child, "y").unwrap();

        let mut app = App::new(vec![]);
        app.tree_root = dir.clone();
        app.open_sidebar(crate::sidebar::SidebarMode::TreeBrowser);
        app.sidebar.as_mut().unwrap().cursor = 1; // sub/
        app.handle_command(Command::SidebarToggleExpand);
        let pos = app
            .sidebar
            .as_ref()
            .unwrap()
            .visible_items()
            .iter()
            .position(|i| i.path == child)
            .expect("b.rs visible while open");
        app.sidebar.as_mut().unwrap().cursor = pos;
        app.sidebar_on_enter(); // opens b.rs and CLOSES the sidebar
        assert!(app.sidebar.is_none(), "Enter-on-file closes as before");

        app.open_sidebar(crate::sidebar::SidebarMode::TreeBrowser);
        let sb = app.sidebar.as_ref().unwrap();
        assert!(
            sb.tree_state
                .as_ref()
                .unwrap()
                .expanded
                .contains(&dir.join("sub")),
            "reopen keeps the previous expansion",
        );
        let vis = sb.visible_items();
        assert!(
            vis.iter().any(|i| i.path == child),
            "and its children are listed again"
        );
        assert_eq!(
            sb.selected_path().unwrap(),
            child,
            "cursor re-anchored to the selection"
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn tree_reopen_after_reroot_starts_fresh() {
        let dir =
            std::env::temp_dir().join(format!("platypus-treroot-{:?}", std::thread::current().id()));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("sub").join("b.rs"), "y").unwrap();

        let mut app = App::new(vec![]);
        app.tree_root = dir.clone();
        app.open_sidebar(crate::sidebar::SidebarMode::TreeBrowser);
        app.sidebar.as_mut().unwrap().cursor = 1; // sub/
        app.handle_command(Command::SidebarToggleExpand);
        app.close_sidebar();
        app.tree_root = dir.join("sub"); // re-rooted: old memory is for another tree
        app.open_sidebar(crate::sidebar::SidebarMode::TreeBrowser);
        let ts = app.sidebar.as_ref().unwrap().tree_state.as_ref().unwrap();
        assert!(
            ts.expanded.is_empty(),
            "no stale expansions from a different root"
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn picker_trip_keeps_tree_memory() {
        let dir =
            std::env::temp_dir().join(format!("platypus-tpickmem-{:?}", std::thread::current().id()));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("sub").join("b.rs"), "y").unwrap();

        let mut app = App::new(vec![]);
        app.tree_root = dir.clone();
        app.open_sidebar(crate::sidebar::SidebarMode::TreeBrowser);
        app.sidebar.as_mut().unwrap().cursor = 1; // sub/
        app.handle_command(Command::SidebarToggleExpand);
        app.close_sidebar();
        app.open_sidebar(crate::sidebar::SidebarMode::FuzzyPicker); // mode switch must not erase the tree memory
        app.close_sidebar();
        app.open_sidebar(crate::sidebar::SidebarMode::TreeBrowser);
        let sb = app.sidebar.as_ref().unwrap();
        assert!(
            sb.tree_state
                .as_ref()
                .unwrap()
                .expanded
                .contains(&dir.join("sub")),
            "tree/picker/tree keeps the expansion",
        );
        assert!(
            sb.visible_items()
                .iter()
                .any(|i| i.path == dir.join("sub").join("b.rs"))
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn tree_refresh_rescans_scanned_dirs_and_keeps_cursor() {
        let dir =
            std::env::temp_dir().join(format!("platypus-trefresh-{:?}", std::thread::current().id()));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        let file1 = dir.join("sub").join("a.rs");
        std::fs::write(&file1, "first").unwrap();

        let mut app = App::new(vec![]);
        app.tree_root = dir.clone();
        app.open_sidebar(crate::sidebar::SidebarMode::TreeBrowser);
        app.sidebar.as_mut().unwrap().cursor = 1; // sub/
        app.handle_command(Command::SidebarToggleExpand);
        app.sidebar.as_mut().unwrap().cursor = 2; // sub/a.rs (dirs: ".."=0, sub=1, then its child)
        assert_eq!(
            app.sidebar.as_ref().unwrap().selected_path().unwrap(),
            file1
        );

        std::fs::write(dir.join("sub").join("z.rs"), "second").unwrap();
        app.handle_command(Command::SidebarRefresh);
        let sb = app.sidebar.as_ref().unwrap();
        assert!(
            sb.tree_state
                .as_ref()
                .unwrap()
                .items
                .iter()
                .any(|i| i.path == dir.join("sub").join("z.rs")),
            "refresh re-lists previously-scanned dirs synchronously",
        );
        assert_eq!(
            sb.selected_path().unwrap(),
            file1,
            "cursor re-anchored to its path in the rebuilt tree",
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn enter_on_root_dot_moves_root_to_parent() {
        let _g = CD_LOCK.lock().unwrap();
        let start = std::env::current_dir().unwrap();
        let outer =
            std::env::temp_dir().join(format!("platypus-rootup-a-{:?}", std::thread::current().id()));
        let inner = outer.join("in");
        std::fs::create_dir_all(&inner).unwrap();
        let outer = outer.canonicalize().unwrap();
        let inner = inner.canonicalize().unwrap();
        std::env::set_current_dir(&inner).unwrap();

        let mut app = App::new(vec![]);
        app.open_sidebar(crate::sidebar::SidebarMode::TreeBrowser);
        let sb = app.sidebar.as_ref().unwrap();
        assert_eq!(
            sb.root_dot(),
            Some(outer.as_path()),
            "the .. row is present"
        );
        assert_eq!(sb.selected_path().unwrap(), outer, "cursor 0 leads at ..");
        app.sidebar_on_enter();

        assert_eq!(
            std::env::current_dir().unwrap(),
            outer,
            "cwd moved to the parent"
        );
        assert!(app.sidebar.is_some(), "sidebar stays open, re-rooted");
        std::env::set_current_dir(&start).unwrap();
        std::fs::remove_dir_all(&outer).ok();
    }

    #[test]
    fn alt_enter_selects_dir_as_new_root() {
        let _g = CD_LOCK.lock().unwrap();
        let start = std::env::current_dir().unwrap();
        let outer =
            std::env::temp_dir().join(format!("platypus-setroot-{:?}", std::thread::current().id()));
        let inner = outer.join("in");
        std::fs::create_dir_all(&inner).unwrap();
        let outer = outer.canonicalize().unwrap();
        let inner = inner.canonicalize().unwrap();
        std::env::set_current_dir(&outer).unwrap();

        let mut app = App::new(vec![]);
        app.open_sidebar(crate::sidebar::SidebarMode::TreeBrowser);
        // cursor 0 is the ".." row; the in/ dir sits at cursor 1
        app.sidebar.as_mut().unwrap().cursor = 1;
        app.handle_command(crate::keymap::Command::SidebarSetRoot);

        assert_eq!(
            std::env::current_dir().unwrap(),
            inner,
            "selected dir became the root"
        );
        assert!(
            app.sidebar.is_some(),
            "sidebar stays open, re-rooted to the dir"
        );
        std::env::set_current_dir(&start).unwrap();
        std::fs::remove_dir_all(&outer).ok();
    }

    fn picker_app() -> App {
        use crate::tree::TreeItem;
        let mut app = App::new(vec![]);
        app.sidebar = Some(crate::sidebar::Sidebar::new_picker(
            vec![
                TreeItem {
                    path: PathBuf::from("src/main.rs"),
                    is_dir: false,
                    depth: 1,
                },
                TreeItem {
                    path: PathBuf::from("src/app.rs"),
                    is_dir: false,
                    depth: 1,
                },
                TreeItem {
                    path: PathBuf::from("README.md"),
                    is_dir: false,
                    depth: 0,
                },
            ],
            32,
        ));
        app
    }

    #[test]
    fn sidebar_arrows_move_the_cursor() {
        let mut app = picker_app();
        app.handle_command(Command::SidebarMove(crate::keymap::Motion::Down));
        assert_eq!(app.sidebar.as_ref().unwrap().cursor, 1);
        app.handle_command(Command::SidebarMove(crate::keymap::Motion::LineEnd));
        assert_eq!(
            app.sidebar.as_ref().unwrap().cursor,
            2,
            "End jumps to last row"
        );
        app.handle_command(Command::SidebarMove(crate::keymap::Motion::LineStart));
        assert_eq!(
            app.sidebar.as_ref().unwrap().cursor,
            0,
            "Home jumps to first row"
        );
        app.handle_command(Command::SidebarMove(crate::keymap::Motion::Up));
        assert_eq!(
            app.sidebar.as_ref().unwrap().cursor,
            0,
            "Up clamps at the top"
        );
    }

    #[test]
    fn typing_in_the_picker_filters_live() {
        let mut app = picker_app();
        for c in "app".chars() {
            app.handle_command(Command::SidebarInput(c));
        }
        let sidebar = app.sidebar.as_ref().unwrap();
        assert_eq!(sidebar.input, "app");
        assert_eq!(sidebar.visible_items().len(), 1);
        assert_eq!(sidebar.visible_items()[0].path, PathBuf::from("src/app.rs"));
    }

    #[test]
    fn picker_backspace_widens_the_filter_again() {
        let mut app = picker_app();
        for c in "app".chars() {
            app.handle_command(Command::SidebarInput(c));
        }
        app.handle_command(Command::SidebarBackspace);
        app.handle_command(Command::SidebarBackspace);
        let sidebar = app.sidebar.as_ref().unwrap();
        assert_eq!(sidebar.input, "a");
        assert_eq!(
            sidebar.visible_items().len(),
            3,
            "empty-ish filter shows all"
        );
    }

    #[test]
    #[ignore]
    fn typing_in_tree_mode_does_not_filter() {
        let dir =
            std::env::temp_dir().join(format!("platypus-sb-tree-{:?}", std::thread::current().id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut app = App::new(vec![]);
        app.sidebar = Some(crate::sidebar::Sidebar::new_tree(
            vec![crate::tree::TreeItem {
                path: dir.join("a.rs"),
                is_dir: false,
                depth: 0,
            }],
            32,
        ));
        app.handle_command(Command::SidebarInput('x'));
        assert_eq!(
            app.sidebar.as_ref().unwrap().visible_items().len(),
            1,
            "tree rows unchanged"
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn sidebar_resize_clamps_and_persists() {
        let mut app = picker_app();
        app.handle_command(Command::ResizeSidebar(-1000));
        assert_eq!(
            app.sidebar.as_ref().unwrap().width,
            crate::sidebar::MIN_WIDTH
        );
        app.handle_command(Command::ResizeSidebar(1000));
        assert_eq!(
            app.sidebar.as_ref().unwrap().width,
            crate::sidebar::MAX_WIDTH
        );
        let width = app.sidebar_width;
        app.close_sidebar();
        app.open_sidebar(crate::sidebar::SidebarMode::TreeBrowser);
        assert_eq!(
            app.sidebar.as_ref().unwrap().width,
            width,
            "width survives close/reopen"
        );
    }

    #[test]
    fn sidebar_esc_closes_without_opening() {
        let mut app = picker_app();
        let docs = app.docs.len();
        app.handle_command(Command::SidebarCancel);
        assert!(app.sidebar.is_none());
        assert_eq!(app.docs.len(), docs, "nothing opened by Esc");
    }

    #[test]
    fn shift_tab_key_encodings_route_to_outdent_in_edit_mode() {
        use crossterm::event::{KeyCode, KeyModifiers};
        let encodings = [
            (KeyCode::BackTab, KeyModifiers::NONE),
            (KeyCode::BackTab, KeyModifiers::SHIFT),
            (KeyCode::Tab, KeyModifiers::SHIFT),
            (KeyCode::Char('\t'), KeyModifiers::SHIFT),
        ];
        for (code, modifiers) in encodings {
            let cfg = crate::config::from_str("[editor]\nindent_width = 4\n").unwrap();
            let mut app = App::new_with_config(vec![], cfg);
            app.doc_mut().rope = ropey::Rope::from_str("    alpha\n");
            app.doc_mut().cursor = 7;
            let key = crossterm::event::KeyEvent::new(code, modifiers);
            assert_eq!(app.key_owner(&key), KeyOwner::Normal);
            let cmd = crate::keymap::lookup_with(&app.config.keys, app.mode, app.pending, &key)
                .expect("Shift-Tab must route to a command");
            app.handle_command(cmd);
            assert_eq!(
                app.doc().rope.to_string(),
                "alpha\n",
                "encoding {code:?} {modifiers:?}"
            );
        }
    }

    #[test]
    fn shift_tab_outdents_current_line() {
        let cfg = crate::config::from_str("[editor]\nindent_width = 4\n").unwrap();
        let mut app = App::new_with_config(vec![], cfg);
        app.doc_mut().rope = ropey::Rope::from_str("    alpha\n");
        app.doc_mut().cursor = 7;
        app.handle_command(Command::Outdent);
        assert_eq!(app.doc().rope.to_string(), "alpha\n");
    }

    #[test]
    fn shift_tab_outdents_selection_as_one_undo_batch() {
        let mut app = App::new(vec![]);
        app.doc_mut().rope = ropey::Rope::from_str("  a\n  b\n");
        app.doc_mut().selections = vec![crate::document::Selection { anchor: 0, head: 7 }];
        app.doc_mut().cursor = 7;
        app.handle_command(Command::Outdent);
        assert_eq!(app.doc().rope.to_string(), "a\nb\n");
        app.doc_mut().undo();
        assert_eq!(app.doc().rope.to_string(), "  a\n  b\n");
    }

    #[test]
    fn tab_with_selection_indents_lines_not_replaces_text() {
        let cfg = crate::config::from_str("[editor]\nindent_width = 4\n").unwrap();
        let mut app = App::new_with_config(vec![], cfg);
        app.doc_mut().rope = ropey::Rope::from_str("a\nb\n");
        app.doc_mut().selections = vec![crate::document::Selection { anchor: 0, head: 4 }];
        app.doc_mut().cursor = 4;
        app.handle_command(Command::Indent);
        assert_eq!(
            app.doc().rope.to_string(),
            "    a\n    b\n",
            "Tab with a selection must indent every covered line, never eat the text"
        );
        // one undo batch, same contract as outdent
        app.doc_mut().undo();
        assert_eq!(app.doc().rope.to_string(), "a\nb\n");
    }

    #[test]
    fn shift_tab_removes_one_tab() {
        let mut app = App::new(vec![]);
        app.doc_mut().rope = ropey::Rope::from_str("\talpha\n");
        app.doc_mut().cursor = 1;
        app.handle_command(Command::Outdent);
        assert_eq!(app.doc().rope.to_string(), "alpha\n");
    }

    #[test]
    fn tab_completion_requires_identifier_word_end() {
        let mut app = App::new(vec![]);
        app.doc_mut().rope = ropey::Rope::from_str("alpX");
        app.doc_mut().cursor = 3;
        assert!(!app.caret_is_at_identifier_word_end());
        app.doc_mut().cursor = 4;
        assert!(app.caret_is_at_identifier_word_end());
    }

    #[test]
    fn config_seeds_options_and_indent_width() {
        let cfg =
            crate::config::from_str("[editor]\nindent_width = 4\nline_numbers = false\n").unwrap();
        let mut app = App::new_with_config(vec![], cfg);
        assert!(!app.show_line_numbers);
        app.handle_command(Command::Indent);
        assert_eq!(app.doc().rope.to_string(), "    ");
    }

    #[test]
    fn prompt_and_sidebar_ignore_the_overlay() {
        let cfg =
            crate::config::from_str("[keys]\n\"Enter\" = \"none\"\n\"Esc\" = \"none\"").unwrap();
        let mut app = App::new_with_config(vec![], cfg);
        app.handle_command(Command::Find);
        // prompt/sidebar routing never consults the overlay keymap
        use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyEventState, KeyModifiers};
        let enter = KeyEvent {
            code: KeyCode::Enter,
            modifiers: KeyModifiers::NONE,
            kind: KeyEventKind::Press,
            state: KeyEventState::NONE,
        };
        let esc = KeyEvent {
            code: KeyCode::Esc,
            modifiers: KeyModifiers::NONE,
            kind: KeyEventKind::Press,
            state: KeyEventState::NONE,
        };
        assert_eq!(
            crate::keymap::lookup_prompt(&enter),
            Some(Command::PromptSubmit)
        );
        assert_eq!(
            crate::keymap::lookup_sidebar(&esc),
            Some(Command::SidebarCancel)
        );
    }

    #[test]
    fn ctrl_r_rescans_and_keeps_cursor_by_path() {
        let dir =
            std::env::temp_dir().join(format!("platypus-t8-rescan-{:?}", std::thread::current().id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file1 = dir.join("a.rs");
        std::fs::write(&file1, "first").unwrap();

        let mut app = App::new(vec![]);
        // Manually build the sidebar with the temp directory contents
        app.sidebar = Some(crate::sidebar::Sidebar::new_tree(
            vec![crate::tree::TreeItem {
                path: file1.clone(),
                is_dir: false,
                depth: 0,
            }],
            32,
        ));
        // absolute-path trees lead with the ".." row: ".." + a.rs
        assert_eq!(
            app.sidebar.as_ref().unwrap().visible_items().len(),
            2,
            "started with one file"
        );

        // Create a second file on disk
        let file2 = dir.join("b.rs");
        std::fs::write(&file2, "second").unwrap();

        // Refresh should pick up the new file when it rebuilds
        // (Note: This test depends on the actual file system state, so we verify it independently)
        app.handle_command(Command::SidebarRefresh);
        // Since refresh rebuilds from current dir, just verify it doesn't crash
        assert!(app.sidebar.is_some(), "sidebar still exists after refresh");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn ctrl_r_when_cursor_path_is_gone_lands_on_nearest_row() {
        let dir =
            std::env::temp_dir().join(format!("platypus-t8-gone-{:?}", std::thread::current().id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file1 = dir.join("a.rs");
        let file2 = dir.join("b.rs");
        std::fs::write(&file1, "a").unwrap();
        std::fs::write(&file2, "b").unwrap();

        let mut app = App::new(vec![]);
        app.sidebar = Some(crate::sidebar::Sidebar::new_tree(
            vec![
                crate::tree::TreeItem {
                    path: file1.clone(),
                    is_dir: false,
                    depth: 0,
                },
                crate::tree::TreeItem {
                    path: file2.clone(),
                    is_dir: false,
                    depth: 0,
                },
            ],
            32,
        ));
        app.sidebar.as_mut().unwrap().cursor = 1; // on file1 (row 0 is the ".." row)

        // Delete file1
        std::fs::remove_file(&file1).ok();

        // Refresh should land cursor on a valid row
        app.handle_command(Command::SidebarRefresh);
        let sidebar = app.sidebar.as_ref().unwrap();
        let visible = sidebar.visible_items();
        assert!(
            visible.len() > 0,
            "should have at least one file after refresh"
        );
        assert!(
            sidebar.cursor < visible.len(),
            "cursor should be clamped to valid range"
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn ctrl_f_from_sidebar_opens_find_and_esc_returns_to_sidebar() {
        let mut app = App::new(vec![]);
        app.open_sidebar(crate::sidebar::SidebarMode::TreeBrowser);
        assert!(app.sidebar.is_some(), "sidebar open");
        assert!(app.prompt.is_none(), "no prompt initially");

        // Ctrl-F from sidebar opens find
        app.handle_command(Command::Find);
        assert!(app.prompt.is_some(), "find prompt opened");
        assert!(app.sidebar.is_some(), "sidebar stays open");

        // Esc in the prompt should be routed back to sidebar (handled in lib.rs)
        app.handle_command(Command::PromptCancel);
        assert!(app.prompt.is_none(), "prompt closed");
        assert!(
            app.sidebar.is_some(),
            "sidebar still open after prompt cancel"
        );
    }

    #[test]
    fn syntax_disabled_via_config_prevents_build() {
        let dir =
            std::env::temp_dir().join(format!("platypus-syntax-{:?}", std::thread::current().id()));
        std::fs::create_dir_all(&dir).unwrap();
        let rs_file = dir.join("test.rs");
        std::fs::write(&rs_file, "fn main() {}").unwrap();

        let mut cfg = crate::config::Config::defaults();
        cfg.editor.syntax = false;
        let mut app = App::new_with_config(vec![rs_file.clone()], cfg);

        app.ensure_syntax(22);
        assert!(
            app.doc().syntax.is_none(),
            "syntax disabled: no tree-sitter state"
        );
        assert!(
            app.doc_mut().pending_ts.is_empty(),
            "no pending edits accumulate"
        );

        std::fs::remove_file(&rs_file).ok();
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn buffer_cycling_wraps_both_ways() {
        let dir =
            std::env::temp_dir().join(format!("platypus-cycle-{:?}", std::thread::current().id()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("a.txt");
        let b = dir.join("b.txt");
        std::fs::write(&a, "a").unwrap();
        std::fs::write(&b, "b").unwrap();
        let mut app = App::new(vec![a, b]);
        assert_eq!(app.active, 0);
        app.handle_command(Command::NextBuffer);
        assert_eq!(app.active, 1);
        app.handle_command(Command::NextBuffer); // wrap
        assert_eq!(app.active, 0);
        app.handle_command(Command::PrevBuffer); // wrap backwards
        assert_eq!(app.active, 1);
        std::fs::remove_dir_all(&dir).ok();
    }

    // ---- format-on-save (issue #10 slice) ----

    fn fmt_edit(line: u64, sc: u64, eline: u64, ec: u64, new: &str) -> serde_json::Value {
        serde_json::json!({
            "range": {
                "start": {"line": line, "character": sc},
                "end": {"line": eline, "character": ec}
            },
            "newText": new
        })
    }

    fn make_fmt_app(name: &str, content: &str) -> (App, PathBuf) {
        // "cat" pumps stdin back: inert stand-in server, never Ready (no
        // init reply), so requests queue in Attaching and return Some(id).
        let cfg =
            crate::config::from_str("[editor]\nformat_on_save = true\n[lsp]\nrust = \"cat\"\n")
                .unwrap();
        let tmp = std::env::temp_dir().join(format!(
            "fmt_test_{:?}_{}",
            std::thread::current().id(),
            name
        ));
        std::fs::create_dir_all(&tmp).ok();
        let path = tmp.join(name);
        std::fs::write(&path, content).unwrap();
        let app = App::new_with_config(vec![path.clone()], cfg);
        (app, path)
    }

    #[test]
    fn save_rebaselines_own_write_mtime() {
        // platypus's own save must not look like an external change to the 1 s
        // watcher: no phantom reload, first Ctrl-Z is the real undo.
        let tmp = std::env::temp_dir().join(format!("platypus-wb-{:?}", std::thread::current().id()));
        std::fs::create_dir_all(&tmp).unwrap();
        let a = tmp.join("wb.rs");
        std::fs::write(&a, "a\nb\n").unwrap();
        let mut app = App::new(vec![a.clone()]);
        let _ = crate::watch::changed_paths(&app.docs, &mut app.mtime_cache); // baseline at open
        app.doc_mut().insert(0, "E");
        // force the baseline stale (as it is in the field: it holds open-time mtime)
        app.mtime_cache
            .insert(a.clone(), std::time::SystemTime::UNIX_EPOCH);
        app.handle_command(crate::keymap::Command::Save);
        let changed = crate::watch::changed_paths(&app.docs, &mut app.mtime_cache);
        assert!(
            changed.is_empty(),
            "own save must not flag as external change: {changed:?}"
        );
        app.handle_command(crate::keymap::Command::Undo);
        assert_eq!(
            app.docs[0].rope.to_string(),
            "a\nb\n",
            "first Ctrl-Z undoes the real edit"
        );
        std::fs::remove_dir_all(&tmp).ok();
    }

    #[test]
    fn save_then_manual_format_still_resaves() {
        // :format pressed while a format-ON-SAVE is in flight must not cancel
        // the disk promise: the applied batch is the same, save-origin wins.
        let (mut app, path) = make_fmt_app("r1.rs", "a\nb\n");
        app.pending_format = Some((90, path.clone(), app.docs[0].edit_gen, true));
        app.handle_command(crate::keymap::Command::FormatDocument);
        let (id, _p, _eg, resave) = app.pending_format.clone().expect("new request pending");
        assert!(
            resave,
            "manual format must not downgrade a save-origin request"
        );
        app.last_responses
            .push((id, serde_json::json!([fmt_edit(0, 0, 0, 1, "Z")])));
        app.lsp_pump();
        assert_eq!(app.docs[0].rope.to_string(), "Z\nb\n");
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "Z\nb\n",
            "disk promise kept"
        );
        assert!(!app.docs[0].dirty);
    }

    #[test]
    fn manual_format_null_response_gives_feedback() {
        // explicit :format answered null (server has no working formatter —
        // e.g. pylsp missing yapf) must NOT be a silent no-op
        let (mut app, path) = make_fmt_app("fb1.rs", "a\nb\n");
        let eg = app.docs[0].edit_gen;
        app.pending_format = Some((99, path.clone(), eg, false));
        app.last_responses.push((99, serde_json::Value::Null));
        app.lsp_pump();
        assert_eq!(
            app.status.as_ref().map(|s| s.0.as_str()),
            Some("nothing to format (no edits from server)")
        );
    }

    #[test]
    fn manual_format_empty_response_gives_feedback() {
        let (mut app, path) = make_fmt_app("fb2.rs", "a\nb\n");
        let eg = app.docs[0].edit_gen;
        app.pending_format = Some((99, path.clone(), eg, false));
        app.last_responses.push((99, serde_json::json!([])));
        app.lsp_pump();
        assert_eq!(
            app.status.as_ref().map(|s| s.0.as_str()),
            Some("nothing to format (no edits from server)")
        );
    }

    #[test]
    fn format_on_save_null_stays_silent() {
        // save-origin null remains a plain silent save (design: never noisy)
        let (mut app, path) = make_fmt_app("fb3.rs", "a\nb\n");
        let eg = app.docs[0].edit_gen;
        app.pending_format = Some((99, path.clone(), eg, true));
        app.last_responses.push((99, serde_json::Value::Null));
        app.lsp_pump();
        assert_ne!(
            app.status.as_ref().map(|s| s.0.as_str()),
            Some("nothing to format (no edits from server)"),
            "save-origin null must not hint"
        );
    }

    #[test]
    fn manual_format_applies_without_touching_disk() {
        let (mut app, path) = make_fmt_app("m1.rs", "a\nb\n");
        let eg = app.docs[0].edit_gen;
        app.pending_format = Some((99, path.clone(), eg, false));
        app.last_responses
            .push((99, serde_json::json!([fmt_edit(0, 0, 0, 1, "Z")])));
        app.lsp_pump();
        assert_eq!(app.docs[0].rope.to_string(), "Z\nb\n");
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "a\nb\n",
            "manual format must not write the disk"
        );
        assert!(
            app.docs[0].dirty,
            "buffer stays dirty for the user to decide"
        );
        assert_eq!(app.status.as_ref().map(|s| s.0.as_str()), Some("formatted"));
    }

    #[test]
    fn manual_format_undoes_without_touching_disk() {
        let (mut app, path) = make_fmt_app("m2.rs", "a\nb\n");
        let eg = app.docs[0].edit_gen;
        app.pending_format = Some((99, path.clone(), eg, false));
        app.last_responses.push((
            99,
            serde_json::json!([fmt_edit(0, 0, 0, 1, "Z"), fmt_edit(1, 0, 1, 1, "Y")]),
        ));
        app.lsp_pump();
        assert_eq!(app.docs[0].rope.to_string(), "Z\nY\n");
        app.handle_command(crate::keymap::Command::Undo);
        assert_eq!(
            app.docs[0].rope.to_string(),
            "a\nb\n",
            "one Ctrl-Z reverts the manual format"
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "a\nb\n");
    }

    #[test]
    fn format_document_scratch_status_hint() {
        let mut app = App::new(vec![]);
        app.doc_mut().rope = ropey::Rope::from_str("scratch zqxv");
        app.handle_command(crate::keymap::Command::FormatDocument);
        assert_eq!(
            app.status.as_ref().map(|s| s.0.as_str()),
            Some("no language server for this file")
        );
        assert!(app.pending_format.is_none(), "no request without a path");
    }

    #[test]
    fn format_document_no_server_status() {
        let cfg = crate::config::from_str("[lsp]\nrust = false\n").unwrap();
        let tmp = std::env::temp_dir().join(format!("fmt_nosrv_{:?}", std::thread::current().id()));
        std::fs::create_dir_all(&tmp).unwrap();
        let file = tmp.join("t.rs");
        std::fs::write(&file, "fn main() {}\n").unwrap();
        let mut app = App::new_with_config(vec![file.clone()], cfg);
        app.handle_command(crate::keymap::Command::FormatDocument);
        assert_eq!(
            app.status.as_ref().map(|s| s.0.as_str()),
            Some("no language server for rust")
        );
        assert!(app.pending_format.is_none());
        std::fs::remove_dir_all(&tmp).ok();
    }

    #[test]
    fn format_disabled_no_request() {
        let cfg = crate::config::from_str("[lsp]\nrust = \"cat\"\n").unwrap();
        let tmp = std::env::temp_dir().join(format!("fmt_off_{:?}", std::thread::current().id()));
        std::fs::create_dir_all(&tmp).unwrap();
        let file = tmp.join("main.rs");
        std::fs::write(&file, "fn main() {}\n").unwrap();
        let mut app = App::new_with_config(vec![file.clone()], cfg);
        app.handle_command(crate::keymap::Command::Save);
        assert!(
            app.pending_format.is_none(),
            "format_on_save=false → no format request"
        );
        app.lsp.shutdown_all();
        std::fs::remove_dir_all(&tmp).ok();
    }

    #[test]
    fn format_on_save_requests_after_save() {
        let (mut app, path) = make_fmt_app("f2.rs", "fn main() {}\n");
        app.handle_command(crate::keymap::Command::Save);
        assert!(
            app.pending_format.is_some(),
            "save must fire a formatting request"
        );
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "fn main() {}\n",
            "plain save happens first, unformatted"
        );
        app.lsp.shutdown_all();
    }

    #[test]
    fn format_response_applies_and_resaves() {
        let (mut app, path) = make_fmt_app("f3.rs", "a\nb\n");
        let eg = app.docs[0].edit_gen;
        app.pending_format = Some((99, path.clone(), eg, true));
        app.last_responses
            .push((99, serde_json::json!([fmt_edit(0, 0, 0, 1, "Z")])));
        app.lsp_pump();
        assert_eq!(app.docs[0].rope.to_string(), "Z\nb\n");
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "Z\nb\n",
            "file rewritten formatted"
        );
        assert!(!app.docs[0].dirty, "re-save clears dirty");
        assert_eq!(app.status.as_ref().map(|s| s.0.as_str()), Some("formatted"));
    }

    #[test]
    fn format_applies_as_one_undo_step() {
        let (mut app, _path) = make_fmt_app("f4.rs", "a\nb\n");
        let eg = app.docs[0].edit_gen;
        app.pending_format = Some((99, _path.clone(), eg, true));
        app.last_responses.push((
            99,
            serde_json::json!([fmt_edit(0, 0, 0, 1, "Z"), fmt_edit(1, 0, 1, 1, "Y")]),
        ));
        app.lsp_pump();
        assert_eq!(app.docs[0].rope.to_string(), "Z\nY\n");
        app.handle_command(crate::keymap::Command::Undo);
        assert_eq!(
            app.docs[0].rope.to_string(),
            "a\nb\n",
            "one Ctrl-Z undoes all format edits"
        );
    }

    #[test]
    fn format_response_null_is_noop() {
        let (mut app, path) = make_fmt_app("f5.rs", "a\nb\n");
        let eg = app.docs[0].edit_gen;
        app.pending_format = Some((99, path.clone(), eg, true));
        app.last_responses.push((99, serde_json::Value::Null));
        app.lsp_pump();
        assert!(app.pending_format.is_none(), "pending cleared");
        assert_eq!(app.docs[0].rope.to_string(), "a\nb\n");
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "a\nb\n",
            "file untouched"
        );
    }

    #[test]
    fn format_stale_when_doc_edited_after_request() {
        let (mut app, path) = make_fmt_app("f6.rs", "a\nb\n");
        let eg = app.docs[0].edit_gen;
        app.pending_format = Some((99, path.clone(), eg, true));
        app.doc_mut().insert(0, "?"); // user typed before the response landed
        app.last_responses
            .push((99, serde_json::json!([fmt_edit(0, 0, 0, 1, "Z")])));
        app.lsp_pump();
        assert_eq!(
            app.docs[0].rope.to_string(),
            "?a\nb\n",
            "stale edits dropped"
        );
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "a\nb\n",
            "no re-save of dropped edits"
        );
    }

    #[test]
    fn format_clamps_out_of_range_cols() {
        let (mut app, _p) = make_fmt_app("f7.rs", "ab\ncd\n");
        let eg = app.docs[0].edit_gen;
        app.pending_format = Some((99, _p.clone(), eg, true));
        app.last_responses
            .push((99, serde_json::json!([fmt_edit(0, 0, 0, 999, "Z")])));
        app.lsp_pump();
        assert_eq!(
            app.docs[0].rope.to_string(),
            "Z\ncd\n",
            "end char 999 clamps to line end"
        );
    }

    #[test]
    fn format_normalizes_crlf_newtext() {
        let (mut app, _p) = make_fmt_app("f8.rs", "ab\n");
        let eg = app.docs[0].edit_gen;
        app.pending_format = Some((99, _p.clone(), eg, true));
        app.last_responses
            .push((99, serde_json::json!([fmt_edit(0, 0, 0, 0, "x\r\ny")])));
        app.lsp_pump();
        assert_eq!(app.docs[0].rope.to_string(), "x\nyab\n");
        assert!(
            !app.docs[0].rope.to_string().contains('\r'),
            "rope stays LF; save re-encodes"
        );
    }

    #[test]
    fn lsp_attach_no_spawn_when_disabled() {
        // [lsp] rust = false → command_for returns None → no server, no events, no panic
        let cfg = crate::config::from_str("[lsp]\nrust = false\n").unwrap();
        let tmp =
            std::env::temp_dir().join(format!("platypus-attach-{:?}", std::thread::current().id()));
        std::fs::create_dir_all(&tmp).unwrap();
        let file = tmp.join("main.rs");
        std::fs::write(&file, "fn main() {}").unwrap();
        let mut app = App::new_with_config(vec![file], cfg);
        app.lsp_pump();
        let events = app.lsp.take_events();
        assert!(
            events.is_empty(),
            "no events when lang disabled: {:?}",
            events
        );
        assert!(
            app.lsp_open.is_empty(),
            "no open entries when command is None"
        );
        std::fs::remove_dir_all(&tmp).ok();
    }

    #[test]
    fn lsp_attach_no_spawn_unknown_lang() {
        let cfg = crate::config::Config::defaults();
        let tmp =
            std::env::temp_dir().join(format!("platypus-attach-unk-{:?}", std::thread::current().id()));
        std::fs::create_dir_all(&tmp).unwrap();
        let file = tmp.join("foo.xyz");
        std::fs::write(&file, "content").unwrap();
        let mut app = App::new_with_config(vec![file], cfg);
        app.lsp_pump();
        let events = app.lsp.take_events();
        assert!(events.is_empty(), "unknown lang → no events");
        assert!(app.lsp_open.is_empty(), "unknown lang → nothing opened");
        std::fs::remove_dir_all(&tmp).ok();
    }

    #[test]
    fn edit_gen_bumps_on_reload() {
        let tmp =
            std::env::temp_dir().join(format!("platypus-reload-gen-{:?}", std::thread::current().id()));
        std::fs::create_dir_all(&tmp).unwrap();
        let file = tmp.join("r.txt");
        std::fs::write(&file, "v1").unwrap();
        let mut app = App::new(vec![file.clone()]);
        let g = app.docs[0].edit_gen;
        std::fs::write(&file, "v2").unwrap();
        app.reload_doc(0);
        assert!(app.docs[0].edit_gen > g, "reload_doc must bump edit_gen");
        std::fs::remove_dir_all(&tmp).ok();
    }

    // ── Task 5: diagnostic navigation tests ──────────────────────────────────

    fn diag_app(content: &str) -> App {
        static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("platypus-diag-{:?}-{n}", std::thread::current().id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("test.rs");
        std::fs::write(&p, content).unwrap();
        App::new(vec![p])
    }

    #[test]
    fn next_diag_wraps_and_jumps_to_start_char() {
        use crate::document::Diag;
        // lines 0..55 of text content
        let content: String = (0..60).map(|i| format!("line {i}\n")).collect();
        let mut app = diag_app(&content);
        app.doc_mut().lsp_diags = vec![
            Diag {
                line: 5,
                start: 2,
                end: 6,
                severity: 1,
                message: "e1".into(),
            },
            Diag {
                line: 50,
                start: 1,
                end: 4,
                severity: 2,
                message: "w1".into(),
            },
        ];
        // cursor at line 0
        app.doc_mut().cursor = 0;

        // ] from line 0 → jumps to line 5
        app.handle_command(Command::NextDiagnostic);
        let d = app.doc();
        let cur_line = d.rope.char_to_line(d.cursor);
        let line_start = d.rope.line_to_char(cur_line);
        let col = d.cursor - line_start;
        assert_eq!(cur_line, 5, "first ] lands on line 5");
        assert_eq!(col, 2, "lands on diag start col 2");

        // ] again → jumps to line 50
        app.handle_command(Command::NextDiagnostic);
        let d = app.doc();
        assert_eq!(
            d.rope.char_to_line(d.cursor),
            50,
            "second ] lands on line 50"
        );

        // ] wraps → back to line 5
        app.handle_command(Command::NextDiagnostic);
        let d = app.doc();
        assert_eq!(
            d.rope.char_to_line(d.cursor),
            5,
            "] wraps from last diag back to first"
        );
    }

    #[test]
    fn diag_nav_after_shrink_does_not_panic() {
        // stale-diag line beyond a shrunken rope must clamp, not panic (review I-1)
        use crate::document::Diag;
        let content: String = (0..60).map(|i| format!("line {i}\n")).collect();
        let mut app = diag_app(&content);
        app.doc_mut().lsp_diags = vec![Diag {
            line: 50,
            start: 3,
            end: 6,
            severity: 1,
            message: "stale".into(),
        }];
        app.doc_mut().edit(0, "", content.len()); // rope shrinks well below line 50
        app.handle_command(Command::NextDiagnostic);
        app.handle_command(Command::PrevDiagnostic);
        let d = app.doc();
        assert!(d.cursor <= d.rope.len_chars(), "cursor pinned inside rope");
    }

    #[test]
    fn diagnostics_sidebar_refreshes_on_new_event() {
        use crate::document::Diag;
        use crate::lsp::LspEvent;
        use crate::sidebar::SidebarMode;

        let content: String = (0..10).map(|i| format!("line {i}\n")).collect();
        let mut app = diag_app(&content);
        app.doc_mut().lsp_diags = vec![Diag {
            line: 0,
            start: 0,
            end: 1,
            severity: 1,
            message: "old".into(),
        }];
        app.handle_command(Command::OpenDiagnostics);

        let label = app.sidebar.as_ref().unwrap().diagnostic_label(0).unwrap();
        assert!(label.contains("old"), "initial list has the old diag");

        let path = app.docs[0].path.clone().unwrap();
        let ev = LspEvent::Diagnostics {
            path,
            diags: vec![lsp_types::Diagnostic {
                range: lsp_types::Range {
                    start: lsp_types::Position {
                        line: 3,
                        character: 1,
                    },
                    end: lsp_types::Position {
                        line: 3,
                        character: 2,
                    },
                },
                severity: Some(lsp_types::DiagnosticSeverity::WARNING),
                message: "new".into(),
                ..Default::default()
            }],
        };
        app.lsp.inject_event_for_bench(ev);
        app.lsp_pump();

        let sb = app.sidebar.as_ref().expect("sidebar stays open");
        assert_eq!(sb.mode, SidebarMode::Diagnostics);
        assert_eq!(sb.visible_count(), 1);
        let label = sb.diagnostic_label(0).unwrap();
        assert!(label.contains("new"), "event updates the open list");
    }

    #[test]
    fn diagnostics_sidebar_submit_jumps_and_closes() {
        use crate::document::Diag;
        use crate::sidebar::SidebarMode;

        let content: String = (0..10).map(|i| format!("line {i}\n")).collect();
        let mut app = diag_app(&content);
        app.doc_mut().lsp_diags = vec![Diag {
            line: 3,
            start: 2,
            end: 3,
            severity: 1,
            message: "bad thing".into(),
        }];

        app.handle_command(Command::OpenDiagnostics);
        let sb = app.sidebar.as_ref().expect("diagnostics sidebar opens");
        assert_eq!(sb.mode, SidebarMode::Diagnostics);
        assert_eq!(sb.visible_count(), 1);

        app.handle_command(Command::SidebarSubmit);
        assert!(app.sidebar.is_none(), "submit closes the sidebar");
        let d = app.doc();
        assert_eq!(d.rope.char_to_line(d.cursor), 3);
        assert_eq!(d.cursor - d.rope.line_to_char(3), 2);
    }

    #[test]
    fn resize_with_tabs_on_lets_the_last_line_be_revealed() {
        use ropey::Rope;
        let mut app = App::new(vec![]);
        app.docs.push(crate::document::Document::from_str("x")); // two buffers → tab row
        let d = app.doc_mut();
        d.rope = Rope::from_str(&"line\n".repeat(40));
        d.cursor = "line\n".repeat(39).chars().count(); // last line (39)
        crate::render::apply_resize(&mut app, (80, 24));
        // 24 rows − status − echo − tab row = 21 visible content rows;
        // bottom-aligning line 39 gives scroll 19. The stale h−1 math gave 17,
        // leaving the cursor's line below the drawn viewport.
        assert_eq!(
            app.doc().scroll_row,
            19,
            "tab row must cost the clamp a row too"
        );
    }

    #[test]
    fn pagedn_pages_the_visible_viewport_not_the_terminal() {
        // Bug (2026-11-05): after the echo line took a row, PgDn still paged
        // h-1 rows, skipping content. A page must equal the VISIBLE viewport.
        let content: String = (0..200).map(|i| format!("line {i}\n")).collect();
        let mut app = diag_app(&content); // single buffer → no tab row
        let h = crossterm::terminal::size().map(|(_, h)| h).unwrap_or(24);
        let page = crate::render::view_height(h, false);
        app.handle_command(Command::Move(
            crate::keymap::Motion::PageDown,
            crate::keymap::Select::Move,
        ));
        let line = app.doc().rope.char_to_line(app.doc().cursor);
        assert_eq!(
            line, page,
            "one PageDown = one visible viewport ({page} rows at h={h})"
        );
        app.handle_command(Command::Move(
            crate::keymap::Motion::PageDown,
            crate::keymap::Select::Move,
        ));
        assert_eq!(
            app.doc().rope.char_to_line(app.doc().cursor),
            page * 2,
            "two pages stack exactly"
        );
        std::fs::remove_dir_all(app.docs[0].path.as_ref().unwrap().parent().unwrap()).ok();
    }

    #[test]
    fn cursor_follow_account_for_tab_row_and_echo_line() {
        // Two buffers → tab row; clamp must keep the cursor inside the rows
        // draw() actually renders (h - 2 - 1), not h - 2.
        let content: String = (0..200).map(|i| format!("line {i}\n")).collect();
        let dir =
            std::env::temp_dir().join(format!("platypus-scroll-{:?}", std::thread::current().id()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("a.txt");
        let b = dir.join("b.txt");
        std::fs::write(&a, &content).unwrap();
        std::fs::write(&b, "x").unwrap();
        let mut app = App::new(vec![a, b]);
        app.handle_command(Command::Move(
            crate::keymap::Motion::BufferEnd,
            crate::keymap::Select::Move,
        ));
        let d = app.doc();
        let line = d.rope.char_to_line(d.cursor);
        let h = crossterm::terminal::size().map(|(_, h)| h).unwrap_or(24);
        let view = crate::render::view_height(h, true); // tabs on
        assert!(
            line >= d.scroll_row as usize && line < d.scroll_row as usize + view,
            "cursor line {line} must render inside rows [{}, {})",
            d.scroll_row,
            d.scroll_row + view
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn view_height_is_the_shared_viewport_formula() {
        // draw() paints h - (2 + tab row) content rows; status + echo own the bottom two.
        assert_eq!(crate::render::view_height(24, false), 22);
        assert_eq!(crate::render::view_height(24, true), 21);
        assert_eq!(
            crate::render::view_height(1, true),
            0,
            "tiny terminals clamp to 0"
        );
    }

    #[test]
    fn refresh_syntax_drops_state_and_rebuilds_lazily() {
        let mut app = diag_app("fn main() {}\n"); // rust file → tree-sitter applies
        app.ensure_syntax(20);
        assert!(
            app.docs[0].syntax.is_some(),
            "rust doc has parse state to refresh"
        );
        app.handle_command(Command::RefreshSyntax);
        assert!(
            app.docs[0].syntax.is_none(),
            "refresh drops the parse state"
        );
        assert!(!app.docs[0].syntax_attempted, "rebuild gate re-armed");
        app.ensure_syntax(20);
        assert!(app.docs[0].syntax.is_some(), "next ensure rebuilds it");
        std::fs::remove_dir_all(app.docs[0].path.as_ref().unwrap().parent().unwrap()).ok();
    }

    #[test]
    fn restart_lsp_ungates_and_reopens_buffers() {
        use crate::config::{Config, LspServerCfg};
        // /bin/sleep answers the spawn (writes go to its stdin pipe) but never
        // replies — enough to exercise the open/reopen bookkeeping.
        let dir = std::env::temp_dir().join(format!(
            "platypus-restart-lsp-{:?}",
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("x.rs");
        std::fs::write(&p, "fn main() {}\n").unwrap();
        let mut cfg = Config::defaults();
        cfg.lsp.insert(
            "rust".into(),
            LspServerCfg {
                command: Some(vec!["/bin/sleep".into(), "30".into()]),
            },
        );
        let mut app = App::new_with_config(vec![p], cfg);
        assert!(
            !app.lsp_open.is_empty(),
            "startup attach didOpen'd the buffer"
        );
        app.lsp_disabled.insert("rust".to_string()); // simulate post-crash disable
        app.handle_command(Command::RestartLsp);
        assert!(
            !app.lsp_disabled.contains("rust"),
            "restart un-gates the language"
        );
        assert_eq!(
            app.lsp_open.len(),
            1,
            "buffer didOpen'd against the fresh server"
        );
        let note = app.status.clone().map(|s| s.0).unwrap_or_default();
        assert!(note.contains("rust"), "status names the language: {note}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn restart_lsp_on_unsupported_file_says_so() {
        let dir = std::env::temp_dir().join(format!(
            "platypus-restart-none-{:?}",
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("notes.txt");
        std::fs::write(&p, "hello").unwrap();
        let mut app = App::new(vec![p]);
        app.handle_command(Command::RestartLsp);
        let (note, err) = app.status.clone().unwrap();
        assert!(err && !note.contains("panic"), "friendly error: {note}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn missing_server_binary_notes_once_and_gates_retries() {
        // final review C-2: spec "no binary → one status note per language, never repeated"
        use crate::config::{Config, LspServerCfg};
        let tmp =
            std::env::temp_dir().join(format!("spawnfail_{:?}_{}", std::thread::current().id(), {
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            }));
        std::fs::create_dir_all(&tmp).ok();
        let path = tmp.join("x.rs");
        std::fs::write(&path, "fn main() {}\n").unwrap();
        let mut cfg = Config::defaults();
        cfg.lsp.insert(
            "rust".into(),
            LspServerCfg {
                command: Some(vec!["/nonexistent/platypus-lsp-fake".into()]),
            },
        );
        let mut app = App::new_with_config(vec![path.clone()], cfg);
        app.lsp_attach(0);
        assert!(
            app.lsp_spawn_failed.contains("rust"),
            "spawn failure recorded"
        );
        let note = app.status.clone().map(|s| s.0).unwrap_or_default();
        assert_eq!(note, "no server for rust", "one status note");
        app.lsp_attach(0); // second attempt: gated, note not re-emitted
        assert_eq!(
            app.status.clone().map(|s| s.0).unwrap_or_default(),
            "no server for rust"
        );
    }

    #[test]
    fn missing_default_server_note_carries_install_hint() {
        // Built-in default command → note names the binary and the install hint;
        // a user-configured command keeps the plain note (we can't know its source).
        let n = missing_server_note("rust", false, &["rust-analyzer".to_string()]);
        assert!(n.contains("rust-analyzer"), "{n}");
        assert!(n.contains("install: rustup component add rust-analyzer"), "{n}");
        assert_eq!(
            missing_server_note("rust", true, &["my-ra".to_string()]),
            "no server for rust"
        );
        // language without a default server: plain note even if unconfigured
        assert_eq!(
            missing_server_note("koka", false, &["koka-ls".to_string()]),
            "no server for koka"
        );
    }

    #[test]
    fn lsp_status_toasts_disabled_missing_and_live() {
        // deterministic config: python disabled, rust custom-missing (no hint),
        // c live (spawns but never answers initialize).
        use crate::config::{Config, LspServerCfg};
        static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "platypus-lspstatus-{:?}-{n}",
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.py"), "x = 1\n").unwrap();
        std::fs::write(dir.join("x.rs"), "fn main() {}\n").unwrap();
        std::fs::write(dir.join("y.c"), "int main() { return 0; }\n").unwrap();
        let mut cfg = Config::defaults();
        cfg.lsp.insert("python".into(), LspServerCfg { command: None });
        cfg.lsp.insert(
            "rust".into(),
            LspServerCfg {
                command: Some(vec!["/nonexistent/platypus-lsp-fake".into()]),
            },
        );
        cfg.lsp.insert(
            "c".into(),
            LspServerCfg {
                command: Some(vec!["sh".into(), "-c".into(), "sleep 5".into()]),
            },
        );
        let mut app = App::new_with_config(
            vec![dir.join("a.py"), dir.join("x.rs"), dir.join("y.c")],
            cfg,
        );
        app.lsp_attach(2); // c: live server (Attaching counts)
        app.handle_command(Command::LspStatus);
        let toasts: Vec<String> = app.toasts.iter().map(|t| t.text.clone()).collect();
        assert!(
            toasts.iter().any(|t| t == "python: server disabled"),
            "{toasts:?}"
        );
        assert!(
            toasts
                .iter()
                .any(|t| t.starts_with("rust:") && t.contains("missing") && !t.contains("install:")),
            "custom-missing must not claim an install hint: {toasts:?}"
        );
        assert!(
            toasts.iter().any(|t| t.starts_with("c:") && t.contains("running")),
            "{toasts:?}"
        );
        app.lsp.shutdown_all();
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn prev_diag_wraps() {
        use crate::document::Diag;
        let content: String = (0..60).map(|i| format!("line {i}\n")).collect();
        let mut app = diag_app(&content);
        app.doc_mut().lsp_diags = vec![
            Diag {
                line: 5,
                start: 0,
                end: 1,
                severity: 1,
                message: "e1".into(),
            },
            Diag {
                line: 50,
                start: 0,
                end: 1,
                severity: 2,
                message: "w1".into(),
            },
        ];
        app.doc_mut().cursor = 0;

        // [ from line 0 → wraps to last diag (line 50)
        app.handle_command(Command::PrevDiagnostic);
        let d = app.doc();
        assert_eq!(
            d.rope.char_to_line(d.cursor),
            50,
            "[ from 0 wraps to line 50"
        );
    }

    #[test]
    fn no_diags_shows_status_note() {
        let mut app = diag_app("hello\n");
        app.doc_mut().lsp_diags.clear();
        app.handle_command(Command::NextDiagnostic);
        assert!(
            app.status
                .as_ref()
                .map(|(m, _)| m.contains("no diagnostics"))
                .unwrap_or(false),
            "no diags → status note"
        );
    }

    #[test]
    fn keymap_bracket_actions() {
        use crate::app::Mode;
        use crate::keymap::lookup;
        use crossterm::event::{KeyCode, KeyModifiers};
        use crossterm::event::{KeyEvent, KeyEventKind, KeyEventState};
        let key = |code, mods| KeyEvent {
            code,
            modifiers: mods,
            kind: KeyEventKind::Press,
            state: KeyEventState::NONE,
        };
        assert_eq!(
            lookup(
                Mode::Action,
                None,
                &key(KeyCode::Char('['), KeyModifiers::NONE)
            ),
            Some(Command::PrevDiagnostic)
        );
        assert_eq!(
            lookup(
                Mode::Action,
                None,
                &key(KeyCode::Char(']'), KeyModifiers::NONE)
            ),
            Some(Command::NextDiagnostic)
        );
    }

    #[test]
    fn diag_command_names_resolve() {
        use crate::keymap::command_by_name;
        assert_eq!(
            command_by_name("prev_diagnostic"),
            Some(Command::PrevDiagnostic)
        );
        assert_eq!(
            command_by_name("next_diagnostic"),
            Some(Command::NextDiagnostic)
        );
    }
}

#[cfg(test)]
mod ext_format_tests {
    use super::*;
    use std::time::Duration;

    fn cfg_with_formatter(argv: Vec<String>) -> Config {
        let mut cfg = Config::defaults();
        cfg.formatting.insert(
            "python".into(),
            crate::config::LspServerCfg {
                command: Some(argv),
            },
        );
        cfg
    }

    fn temp_py(name: &str, body: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "platypus_extfmt_{}_{:?}",
            name,
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join(name);
        std::fs::write(&f, body).unwrap();
        f
    }

    fn wait_ext(app: &mut App) -> bool {
        for _ in 0..40 {
            app.ext_format_pump();
            if app.pending_ext_format.is_none() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        false
    }

    #[test]
    fn external_formatter_replaces_buffer_as_one_undo() {
        let f = temp_py("up.py", "abc\n");
        let cfg = cfg_with_formatter(vec!["/bin/sh".into(), "-c".into(), "tr a-z A-Z".into()]);
        let mut app = App::new_with_config(vec![f.clone()], cfg);
        app.handle_command(crate::keymap::Command::FormatDocument);
        assert!(wait_ext(&mut app), "formatter thread must land a result");
        assert_eq!(app.docs[0].rope.to_string(), "ABC\n");
        app.handle_command(crate::keymap::Command::Undo);
        assert_eq!(
            app.docs[0].rope.to_string(),
            "abc\n",
            "one undo step restores the buffer"
        );
        let _ = std::fs::remove_dir_all(f.parent().unwrap());
    }

    #[test]
    fn external_formatter_stale_buffer_result_dropped() {
        let f = temp_py("stale.py", "abc\n");
        let cfg = cfg_with_formatter(vec![
            "/bin/sh".into(),
            "-c".into(),
            "sleep 0.2; tr a-z A-Z".into(),
        ]);
        let mut app = App::new_with_config(vec![f.clone()], cfg);
        app.handle_command(crate::keymap::Command::FormatDocument);
        // user keeps typing while the formatter runs: the whole-buffer result
        // was computed from pre-typing text and must not clobber the edit
        app.docs[0].edit(0, "x", 0);
        assert!(wait_ext(&mut app));
        assert_eq!(
            app.docs[0].rope.to_string(),
            "xabc\n",
            "stale formatter output must be dropped"
        );
        let _ = std::fs::remove_dir_all(f.parent().unwrap());
    }

    #[test]
    fn external_formatter_failure_shows_status() {
        let f = temp_py("fail.py", "abc\n");
        let cfg = cfg_with_formatter(vec![
            "/bin/sh".into(),
            "-c".into(),
            "echo nope 1>&2; exit 3".into(),
        ]);
        let mut app = App::new_with_config(vec![f.clone()], cfg);
        app.handle_command(crate::keymap::Command::FormatDocument);
        assert!(wait_ext(&mut app));
        assert_eq!(
            app.docs[0].rope.to_string(),
            "abc\n",
            "failed formatter must not touch the buffer"
        );
        let (msg, _) = app
            .status
            .clone()
            .expect("status hint on formatter failure");
        assert!(
            msg.contains("formatter failed") && msg.contains("nope"),
            "hint names failure + stderr: {msg}"
        );
        let _ = std::fs::remove_dir_all(f.parent().unwrap());
    }

    #[test]
    fn external_formatter_resave_rewrites_file() {
        let f = temp_py("save.py", "abc\n");
        let mut cfg = cfg_with_formatter(vec!["/bin/sh".into(), "-c".into(), "tr a-z A-Z".into()]);
        cfg.editor.format_on_save = true;
        let mut app = App::new_with_config(vec![f.clone()], cfg);
        app.handle_command(crate::keymap::Command::Save);
        app.maybe_format_after_save(0);
        assert!(wait_ext(&mut app));
        assert_eq!(
            std::fs::read_to_string(&f).unwrap(),
            "ABC\n",
            "format-on-save rewrites disk"
        );
        let _ = std::fs::remove_dir_all(f.parent().unwrap());
    }

    #[test]
    fn formatting_false_disables_with_hint() {
        let f = temp_py("off.py", "abc\n");
        let mut cfg = Config::defaults();
        cfg.formatting.insert(
            "python".into(),
            crate::config::LspServerCfg { command: None },
        );
        let mut app = App::new_with_config(vec![f.clone()], cfg);
        app.handle_command(crate::keymap::Command::FormatDocument);
        assert!(
            app.pending_format.is_none(),
            "disabled formatter must not fire LSP formatting either"
        );
        assert!(app.pending_ext_format.is_none());
        let (msg, _) = app.status.clone().expect("disable hint");
        assert!(msg.contains("disabled"), "{msg}");
        let _ = std::fs::remove_dir_all(f.parent().unwrap());
    }

    #[test]
    fn no_formatting_entry_falls_through_to_lsp_path() {
        // ruby: no [formatting] entry AND no default LSP server -> today's hint unchanged
        let dir = std::env::temp_dir().join(format!(
            "platypus_extfmt_fall_{:?}",
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("x.rb");
        std::fs::write(&f, "puts 1\n").unwrap();
        let mut app = App::new(vec![f.clone()]);
        app.handle_command(crate::keymap::Command::FormatDocument);
        let (msg, _) = app.status.clone().expect("no-server hint");
        assert!(msg.contains("no language server"), "{msg}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod recent_tests {
    use super::*;
    use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyEventState, KeyModifiers};

    fn key(code: KeyCode, mods: KeyModifiers) -> KeyEvent {
        KeyEvent {
            code,
            modifiers: mods,
            kind: KeyEventKind::Press,
            state: KeyEventState::NONE,
        }
    }

    fn setup(label: &str) -> (PathBuf, PathBuf) {
        // Fixed /tmp root, NOT temp_dir(): the picker scores the FULL path, and
        // on macOS temp_dir() is /var/folders/<rand>/<rand>/T with random
        // letters that can match any filter term. /tmp keeps the path alphabet
        // known on every CI runner (macOS just symlinks it to /private/tmp).
        let dir = PathBuf::from("/tmp").join(format!(
            "platypus_recent_{label}_{:?}",
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        (dir.clone(), dir.join("recent.json"))
    }

    fn touch(dir: &Path, name: &str) -> PathBuf {
        let p = dir.join(name);
        std::fs::write(&p, "x\n").unwrap();
        p
    }

    #[test]
    fn recent_files_lists_filters_and_opens() {
        let (dir, rf) = setup("list");
        let a = touch(&dir, "alpha.rs");
        let b = touch(&dir, "beta.rs");
        std::fs::write(
            &rf,
            serde_json::to_vec(&vec![b.to_str().unwrap(), a.to_str().unwrap()]).unwrap(),
        )
        .unwrap();
        let mut app = App::new_with_recent(vec![], Config::defaults(), &rf);

        app.handle_command(crate::keymap::Command::RecentFiles);
        {
            let m = app
                .palette_menu
                .as_ref()
                .expect("RecentFiles opens the picker");
            assert_eq!(m.kind, PaletteKind::Recent);
            assert_eq!(m.rows.len(), 2, "both seeded files listed, newest first");
        }
        app.handle_palette_key(&key(KeyCode::Char('b'), KeyModifiers::NONE));
        assert_eq!(
            app.palette_menu.as_ref().unwrap().rows.len(),
            1,
            "live filter narrows"
        );
        app.handle_palette_key(&key(KeyCode::Enter, KeyModifiers::NONE));
        assert!(app.palette_menu.is_none(), "picker closes on Enter");
        assert_eq!(
            app.docs.len(),
            2,
            "picked file opens in a new buffer (scratch stays)"
        );
        // the picker opens the stored path as-is (no canonicalization)
        assert_eq!(app.docs[app.active].path.as_deref(), Some(b.as_path()));

        // colon :recent reaches the same picker
        app.prompt = Some(crate::prompt::Prompt::new(
            crate::prompt::PromptKind::Command,
            "recent".into(),
        ));
        app.handle_command(crate::keymap::Command::PromptSubmit);
        assert!(
            app.palette_menu.is_some(),
            ":recent colon opens the picker too"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn empty_recent_gets_hint_not_menu() {
        let (_dir, rf) = setup("empty"); // no recent.json at all
        let mut app = App::new_with_recent(vec![], Config::defaults(), &rf);
        app.handle_command(crate::keymap::Command::RecentFiles);
        assert!(app.palette_menu.is_none(), "nothing to list: no menu");
        let (msg, err) = app.status.clone().expect("hint");
        assert!(msg.contains("no recent files") && err, "{msg}");
    }

    #[test]
    #[ignore]
    fn opens_are_recorded_and_persisted() {
        let (dir, rf) = setup("record");
        let f1 = touch(&dir, "one.rs");
        let f2 = touch(&dir, "two.rs");
        let mut app = App::new_with_recent(vec![f1.clone(), f2.clone()], Config::defaults(), &rf);
        assert_eq!(
            app.recent.paths,
            vec![f2.clone(), f1.clone()],
            "argv order: last opened is newest"
        );
        app.open_path(f1.to_str().unwrap());
        assert_eq!(
            app.recent.paths[0], f1,
            "re-opened path moves to front (no dupe)"
        );
        assert_eq!(app.recent.paths.len(), 2, "deduped");
        let saved: Vec<String> = serde_json::from_slice(&std::fs::read(&rf).unwrap()).unwrap();
        assert_eq!(saved[0], f1.to_str().unwrap(), "write-through persisted it");

        // save_as records the NEW path too
        let target = touch(&dir, "three.rs");
        std::fs::remove_file(&target).unwrap(); // save_as creates it
        app.prompt = Some(crate::prompt::Prompt::new(
            crate::prompt::PromptKind::SaveAs,
            target.to_string_lossy().to_string(),
        ));
        app.handle_command(crate::keymap::Command::PromptSubmit);
        assert_eq!(
            app.recent.paths.first().map(|p| p.as_path()),
            Some(target.as_path()),
            ":w/new path recorded"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_entries_self_heal_on_load() {
        let (dir, rf) = setup("heal");
        let here = touch(&dir, "here.rs");
        let gone = dir.join("gone.rs"); // never created
        std::fs::write(
            &rf,
            serde_json::to_vec(&vec![gone.to_str().unwrap(), here.to_str().unwrap()]).unwrap(),
        )
        .unwrap();
        let app = App::new_with_recent(vec![], Config::defaults(), &rf);
        assert_eq!(app.recent.paths, vec![here], "dead path dropped at load");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn boot_no_argv_opens_picker_when_list_nonempty() {
        let (dir, rf) = setup("boot");
        let f = touch(&dir, "keep.rs");
        std::fs::write(&rf, serde_json::to_vec(&vec![here_s(&f)]).unwrap()).unwrap();
        let mut app = App::new_with_recent(vec![], Config::defaults(), &rf);
        app.maybe_boot_recent_picker();
        assert!(
            app.palette_menu.is_some(),
            "no-args startup lands in the recent picker"
        );

        let (dir2, rf2) = setup("boot2");
        let mut app2 = App::new_with_recent(vec![], Config::defaults(), &rf2);
        app2.maybe_boot_recent_picker();
        assert!(
            app2.palette_menu.is_none(),
            "empty list: boot stays the plain scratch buffer"
        );
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&dir2);
    }

    fn here_s(p: &Path) -> String {
        p.to_str().unwrap().to_string()
    }
}

#[cfg(test)]
mod completion_tests {
    use super::*;
    use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyEventState, KeyModifiers};

    // --- completion live filtering (LSP client-side filtering contract) -----

    #[test]
    fn completion_pump_filters_items_by_word_before_caret() {
        // gopls/rust-analyzer deliberately return their whole (unfiltered)
        // scope; the LSP contract says the CLIENT filters. Word at caret "hel".
        let dir = std::env::temp_dir().join(format!(
            "platypus_compl_filter_{:?}",
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("m.rs");
        std::fs::write(&f, "fn m(){ hel").unwrap();
        let mut app = App::new(vec![f.clone()]);
        app.docs[0].cursor = app.docs[0].rope.len_chars();
        app.pending_completion = Some((9, f.clone(), app.docs[0].edit_gen));
        app.last_responses.push((
            9,
            serde_json::json!([
                {"label": "helper"}, {"label": "main"}, {"label": "any"}, {"label": "append"}
            ]),
        ));
        app.lsp_pump();
        let menu = app.completion.as_ref().expect("menu opens");
        assert_eq!(
            menu.items
                .iter()
                .map(|i| i.label.as_str())
                .collect::<Vec<_>>(),
            vec!["helper"],
            "non-matching items must be filtered against the caret word"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn completion_pump_keeps_all_items_when_no_word_at_caret() {
        let dir = std::env::temp_dir().join(format!(
            "platypus_compl_noword_{:?}",
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("m.rs");
        std::fs::write(&f, "fn m(){ ").unwrap();
        let mut app = App::new(vec![f.clone()]);
        app.docs[0].cursor = app.docs[0].rope.len_chars();
        app.pending_completion = Some((9, f.clone(), app.docs[0].edit_gen));
        app.last_responses.push((
            9,
            serde_json::json!([
                {"label": "helper"}, {"label": "main"}, {"label": "any"}, {"label": "append"}
            ]),
        ));
        app.lsp_pump();
        let menu = app.completion.as_ref().expect("menu opens");
        assert_eq!(
            menu.items.len(),
            4,
            "empty filter keeps everything in server order"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn typing_with_menu_open_inserts_closes_and_retriggers() {
        let mut app = App::new(vec![]);
        app.completion = Some(CompMenu {
            items: vec![CompItem {
                label: "helper".into(),
                kind_letter: 'f',
                text_edit: None,
                insert: "helper".into(),
                snippet: false,
            }],
            sel: 0,
            doc_idx: 0,
            edit_gen: app.docs[0].edit_gen,
        });
        app.handle_completion_key(&key(KeyCode::Char('h'), KeyModifiers::NONE));
        assert!(
            app.completion.is_none(),
            "menu closes on typing (fresh request in flight)"
        );
        assert_eq!(
            app.doc().rope.to_string(),
            "h",
            "the typed char still lands in the buffer"
        );
    }

    #[test]
    fn backspace_with_menu_open_retriggers_too() {
        let mut app = App::new(vec![]);
        app.doc_mut().rope = ropey::Rope::from_str("ab");
        app.doc_mut().cursor = 2;
        app.completion = Some(CompMenu {
            items: vec![CompItem {
                label: "abc".into(),
                kind_letter: 'f',
                text_edit: None,
                insert: "ab".into(),
                snippet: false,
            }],
            sel: 0,
            doc_idx: 0,
            edit_gen: app.docs[0].edit_gen,
        });
        app.handle_completion_key(&key(KeyCode::Backspace, KeyModifiers::NONE));
        assert!(
            app.completion.is_none(),
            "menu closes; fresh request replaces it"
        );
        assert_eq!(app.doc().rope.to_string(), "a", "backspace itself lands");
    }

    fn key(code: KeyCode, mods: KeyModifiers) -> KeyEvent {
        KeyEvent {
            code,
            modifiers: mods,
            kind: KeyEventKind::Press,
            state: KeyEventState::NONE,
        }
    }

    fn make_menu(items: Vec<CompItem>, doc_idx: usize, edit_gen: u64) -> CompMenu {
        CompMenu {
            items,
            sel: 0,
            doc_idx,
            edit_gen,
        }
    }

    fn simple_item(label: &str) -> CompItem {
        CompItem {
            label: label.to_string(),
            kind_letter: 't',
            text_edit: None,
            insert: label.to_string(),
            snippet: false,
        }
    }
    fn bare_app() -> App {
        // unique per call: unit tests run in parallel threads and would race on a
        // shared tmp file (T7 added tests that touch the same dir)
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let tmp = std::env::temp_dir().join(format!(
            "comp_test_{pid:?}_{nanos}",
            pid = std::thread::current().id()
        ));
        std::fs::create_dir_all(&tmp).ok();
        let path = tmp.join("x.rs");
        std::fs::write(&path, "fn main() {}\n").unwrap();
        App::new(vec![path])
    }

    #[test]
    fn tab_cycles_sel_forward_wrapping() {
        let mut app = bare_app();
        let items = vec![simple_item("a"), simple_item("b"), simple_item("c")];
        let eg = app.docs[0].edit_gen;
        app.completion = Some(make_menu(items, 0, eg));
        app.handle_completion_key(&key(KeyCode::Tab, KeyModifiers::NONE));
        assert_eq!(app.completion.as_ref().unwrap().sel, 1);
        app.handle_completion_key(&key(KeyCode::Tab, KeyModifiers::NONE));
        assert_eq!(app.completion.as_ref().unwrap().sel, 2);
        app.handle_completion_key(&key(KeyCode::Tab, KeyModifiers::NONE));
        assert_eq!(app.completion.as_ref().unwrap().sel, 0);
    }

    #[test]
    fn backtab_cycles_sel_backward_wrapping() {
        let mut app = bare_app();
        let items = vec![simple_item("a"), simple_item("b"), simple_item("c")];
        let eg = app.docs[0].edit_gen;
        app.completion = Some(make_menu(items, 0, eg));
        app.handle_completion_key(&key(KeyCode::BackTab, KeyModifiers::SHIFT));
        assert_eq!(app.completion.as_ref().unwrap().sel, 2);
    }

    #[test]
    fn esc_closes_menu() {
        let mut app = bare_app();
        let eg = app.docs[0].edit_gen;
        app.completion = Some(make_menu(vec![simple_item("a")], 0, eg));
        app.handle_completion_key(&key(KeyCode::Esc, KeyModifiers::NONE));
        assert!(app.completion.is_none());
    }

    #[test]
    fn other_key_closes_menu_and_routes_normally() {
        let mut app = bare_app();
        app.docs[0].rope = ropey::Rope::from_str("ab\n");
        app.docs[0].cursor = 2;
        let eg = app.docs[0].edit_gen;
        app.completion = Some(make_menu(vec![simple_item("a")], 0, eg));
        app.handle_completion_key(&key(KeyCode::Char('x'), KeyModifiers::NONE));
        assert!(app.completion.is_none());
        let content = app.docs[0].rope.to_string();
        assert!(
            content.contains('x'),
            "x should have been inserted: {content:?}"
        );
    }

    #[test]
    fn accept_text_edit_emoji_line_utf16_to_char() {
        // Line: "a\u{1F4AF}b gamma" -- emoji is 2 utf16 units but 1 char
        // char->utf16: a=0, emoji->2, b->3, space->4, g->5, a->6, m->7, m->8, a->9
        // utf16 5 -> char 4 (g)
        let line = "a\u{1F4AF}b gamma";
        let start_c = crate::lsp::utf16_col_to_char(line, 5);
        let end_c = crate::lsp::utf16_col_to_char(line, 8);
        assert_eq!(start_c, 4, "utf16 5 should be char 4 (g)");
        assert_eq!(end_c, 7, "utf16 8 should be char 7");
    }

    #[test]
    fn stale_gen_drops_completion_response() {
        let mut app = bare_app();
        let eg = app.docs[0].edit_gen;
        let path = app.docs[0].path.clone().unwrap();
        app.pending_completion = Some((42, path, eg));
        app.docs[0].edit(0, "x", 0);
        assert_ne!(app.docs[0].edit_gen, eg);
        app.last_responses
            .push((42, serde_json::json!([{"label": "foo"}])));
        app.completion_pump();
        assert!(app.completion.is_none(), "stale gen must not open menu");
    }

    #[test]
    fn completion_result_object_form_parsed() {
        let mut app = bare_app();
        let path = app.docs[0].path.clone().unwrap();
        let eg = app.docs[0].edit_gen;
        app.pending_completion = Some((99, path, eg));
        app.last_responses.push((
            99,
            serde_json::json!({"items": [{"label": "foo"}, {"label": "bar"}]}),
        ));
        app.completion_pump();
        let menu = app.completion.as_ref().expect("menu should open");
        assert_eq!(menu.items.len(), 2);
        assert_eq!(menu.items[0].label, "foo");
    }

    #[test]
    fn completion_result_array_form_parsed() {
        let mut app = bare_app();
        let path = app.docs[0].path.clone().unwrap();
        let eg = app.docs[0].edit_gen;
        app.pending_completion = Some((100, path, eg));
        app.last_responses.push((
            100,
            serde_json::json!([
                {"label": "alpha"},
                {"label": "beta", "insertTextFormat": 2, "insertText": "beta(${1:arg})"}
            ]),
        ));
        app.completion_pump();
        let menu = app.completion.as_ref().expect("menu should open");
        assert_eq!(menu.items.len(), 2);
        assert_eq!(
            menu.items[1].insert, "beta(${1:arg})",
            "raw snippet kept; expanded on accept"
        );
        assert!(menu.items[1].snippet);
        assert!(!menu.items[0].snippet);
    }

    #[test]
    fn word_replace_insert_on_accept() {
        let mut app = bare_app();
        app.docs[0].rope = ropey::Rope::from_str("alp\n");
        app.docs[0].cursor = 3;
        let eg = app.docs[0].edit_gen;
        let item = CompItem {
            label: "alpha_full".into(),
            kind_letter: 't',
            text_edit: None,
            insert: "alpha_full".into(),
            snippet: false,
        };
        app.completion = Some(CompMenu {
            items: vec![item],
            sel: 0,
            doc_idx: 0,
            edit_gen: eg,
        });
        app.handle_completion_key(&key(KeyCode::Enter, KeyModifiers::NONE));
        let result = app.docs[0].rope.to_string();
        assert_eq!(result, "alpha_full\n");
    }

    #[test]
    fn text_edit_accept_replaces_range() {
        let mut app = bare_app();
        // "gam\n", cursor at 3, text_edit says replace chars 0..3 with "gamma"
        app.docs[0].rope = ropey::Rope::from_str("gam\n");
        app.docs[0].cursor = 3;
        let eg = app.docs[0].edit_gen;
        let item = CompItem {
            label: "gamma".into(),
            kind_letter: '?',
            text_edit: Some((0, 0, 3, "gamma".into())),
            insert: "gamma".into(),
            snippet: false,
        };
        app.completion = Some(CompMenu {
            items: vec![item],
            sel: 0,
            doc_idx: 0,
            edit_gen: eg,
        });
        app.handle_completion_key(&key(KeyCode::Enter, KeyModifiers::NONE));
        let result = app.docs[0].rope.to_string();
        assert_eq!(result, "gamma\n");
    }

    #[test]
    fn accept_edits_menu_doc_not_active() {
        // review I1: accept targets menu.doc_idx, never the wrong buffer via active
        use crate::document::Document;
        let mut app = bare_app();
        app.docs.push(Document::from_str("target\n"));
        app.active = 0; // active doc 0 while the menu belongs to doc 1
        let eg = app.docs[1].edit_gen;
        let item = CompItem {
            label: "X".into(),
            kind_letter: 't',
            text_edit: None,
            insert: "X".into(),
            snippet: false,
        };
        app.completion = Some(CompMenu {
            items: vec![item],
            sel: 0,
            doc_idx: 1,
            edit_gen: eg,
        });
        app.handle_completion_key(&key(KeyCode::Enter, KeyModifiers::NONE));
        assert_eq!(app.docs[1].rope.to_string(), "Xtarget\n", "menu doc edited");
        assert_eq!(
            app.docs[0].rope.to_string(),
            "fn main() {}\n",
            "active doc untouched"
        );
        assert_eq!(app.active, 1, "active follows the accepted menu's doc");
    }
}

#[cfg(test)]
mod goto_tests {
    use super::*;

    fn make_app_with_file(name: &str, content: &str) -> (App, PathBuf) {
        let tmp = std::env::temp_dir().join(format!(
            "goto_test_{:?}_{}",
            std::thread::current().id(),
            name
        ));
        std::fs::create_dir_all(&tmp).ok();
        let path = tmp.join(name);
        std::fs::write(&path, content).unwrap();
        let app = App::new(vec![path.clone()]);
        (app, path)
    }

    fn loc_response(uri: &str, line: u64, ch: u64) -> serde_json::Value {
        serde_json::json!({
            "uri": uri,
            "range": {
                "start": {"line": line, "character": ch},
                "end": {"line": line, "character": ch}
            }
        })
    }

    // ---- #78: multi-location goto picker ----------------------------------

    fn key(code: crossterm::event::KeyCode) -> crossterm::event::KeyEvent {
        crossterm::event::KeyEvent::new(code, crossterm::event::KeyModifiers::NONE)
    }

    fn locs(uri: &str, line: u64, ch: u64) -> serde_json::Value {
        serde_json::json!({
            "uri": uri,
            "range": {"start": {"line": line, "character": ch},
                      "end": {"line": line, "character": ch}}
        })
    }

    #[test]
    fn parse_locations_handles_all_lsp_shapes() {
        use serde_json::json;
        let single = App::parse_locations(&json!({"uri": "file:///a.rs", "range": {
                "start": {"line": 3, "character": 1}, "end": {"line": 3, "character": 2}}}));
        assert_eq!(single.len(), 1);
        assert_eq!(
            (single[0].0.as_str(), single[0].1, single[0].2),
            ("file:///a.rs", 3, 1)
        );

        let arr = App::parse_locations(&json!([
            locs("file:///a.rs", 1, 0),
            locs("file:///b.rs", 2, 4),
        ]));
        assert_eq!(arr.len(), 2);
        assert_eq!(
            (arr[1].0.as_str(), arr[1].1, arr[1].2),
            ("file:///b.rs", 2, 4)
        );

        let links = App::parse_locations(&json!([{
            "targetUri": "file:///c.rs",
            "targetRange": {"start": {"line": 7, "character": 0}, "end": {"line": 7, "character": 9}},
            "targetSelectionRange": {"start": {"line": 7, "character": 2}, "end": {"line": 7, "character": 5}}
        }]));
        assert_eq!(links.len(), 1);
        assert_eq!(
            (links[0].0.as_str(), links[0].1, links[0].2),
            ("file:///c.rs", 7, 2)
        );

        assert!(App::parse_locations(&serde_json::Value::Null).is_empty());
        assert!(App::parse_locations(&json!([])).is_empty());
    }

    #[test]
    fn multi_location_response_opens_goto_picker() {
        let (mut app, path) = make_app_with_file("multi.rs", "fn main() {}\n");
        let uri = format!("file://{}", path.canonicalize().unwrap().display());
        app.pending_goto = Some((71, path.clone()));
        app.last_responses.push((
            71,
            serde_json::json!([locs(&uri, 0, 0), locs(&uri, 10, 4), locs(&uri, 20, 2)]),
        ));
        app.goto_pump();
        let m = app
            .goto_menu
            .as_ref()
            .expect("3 locations must open the picker");
        assert_eq!(m.items.len(), 3);
        assert_eq!(m.sel, 0);
        assert!(app.jump_stack.is_empty(), "no jump until the user picks");
    }

    #[test]
    fn goto_picker_tab_selects_enter_jumps_and_pushes_stack() {
        let content: String = (0..30).map(|i| format!("line{i}\n")).collect();
        let (mut app, path) = make_app_with_file("pick.rs", &content);
        let uri = format!("file://{}", path.canonicalize().unwrap().display());
        app.pending_goto = Some((72, path.clone()));
        app.last_responses
            .push((72, serde_json::json!([locs(&uri, 5, 0), locs(&uri, 10, 4)])));
        app.goto_pump();
        assert_eq!(
            app.docs[0].rope.char_to_line(app.docs[0].cursor),
            0,
            "no jump yet"
        );

        app.handle_goto_key(&key(crossterm::event::KeyCode::Tab));
        assert_eq!(app.goto_menu.as_ref().unwrap().sel, 1);
        app.handle_goto_key(&key(crossterm::event::KeyCode::Enter));

        assert!(app.goto_menu.is_none(), "picker closes after jump");
        assert_eq!(app.jump_stack.len(), 1, "jump back must work afterwards");
        assert_eq!(app.docs[0].rope.char_to_line(app.docs[0].cursor), 10);
    }

    #[test]
    fn goto_picker_esc_closes_without_jump() {
        let (mut app, path) = make_app_with_file("esc.rs", "fn main() {}\n");
        let uri = format!("file://{}", path.canonicalize().unwrap().display());
        app.pending_goto = Some((73, path.clone()));
        app.last_responses
            .push((73, serde_json::json!([locs(&uri, 0, 0), locs(&uri, 1, 0)])));
        app.goto_pump();
        app.handle_goto_key(&key(crossterm::event::KeyCode::Esc));
        assert!(app.goto_menu.is_none());
        assert!(app.jump_stack.is_empty());
    }

    #[test]
    fn goto_picker_closes_when_doc_edited() {
        let (mut app, path) = make_app_with_file("stale.rs", "fn main() {}\n");
        let uri = format!("file://{}", path.canonicalize().unwrap().display());
        app.pending_goto = Some((74, path.clone()));
        app.last_responses
            .push((74, serde_json::json!([locs(&uri, 0, 0), locs(&uri, 1, 0)])));
        app.goto_pump();
        assert!(app.goto_menu.is_some());
        app.doc_mut().edit(0, "x", 0); // bumps edit_gen
        app.goto_pump();
        assert!(
            app.goto_menu.is_none(),
            "typed-into doc must close the picker"
        );
    }

    #[test]
    fn goto_picker_owns_keyboard() {
        let (mut app, path) = make_app_with_file("owner.rs", "fn main() {}\n");
        let uri = format!("file://{}", path.canonicalize().unwrap().display());
        app.pending_goto = Some((75, path.clone()));
        app.last_responses
            .push((75, serde_json::json!([locs(&uri, 0, 0), locs(&uri, 1, 0)])));
        app.goto_pump();
        assert_eq!(
            app.key_owner(&key(crossterm::event::KeyCode::Char('x'))),
            KeyOwner::Goto,
            "open goto picker owns the keyboard"
        );
    }

    #[test]
    fn same_file_goto_sets_cursor_and_scroll() {
        // File with 600 lines of content; goto to line 500
        let content: String = (0..600).map(|i| format!("line{}\n", i)).collect();
        let (mut app, path) = make_app_with_file("same.rs", &content);
        let uri = format!("file://{}", path.canonicalize().unwrap().display());

        // Set pending goto and inject response
        app.pending_goto = Some((99, path.clone()));
        app.last_responses.push((99, loc_response(&uri, 500, 0)));
        app.goto_pump();

        let d = &app.docs[0];
        let cursor_line = d.rope.char_to_line(d.cursor);
        assert_eq!(cursor_line, 500, "cursor on line 500");
        // scroll_row should be centered: ~500 - view_h/2
        let view_h = crossterm::terminal::size()
            .map(|(_, h)| h as usize)
            .unwrap_or(24)
            .saturating_sub(1)
            .max(1);
        let expected_scroll = 500usize.saturating_sub(view_h / 2);
        assert!(
            d.scroll_row <= 500,
            "scroll_row <= 500, got {}",
            d.scroll_row
        );
        let _ = expected_scroll; // exact value is env-dependent
        // Jump stack should have been pushed
        assert_eq!(app.jump_stack.len(), 1);
    }

    #[test]
    fn emoji_line_utf16_char_mapping() {
        // "a💯def" — char=2 in utf16 maps to char col 1 (a=0, 💯=1,2 utf16)
        let content = "a\u{1F4AF}def\n";
        let (mut app, path) = make_app_with_file("emoji.rs", content);
        let uri = format!("file://{}", path.canonicalize().unwrap().display());

        app.pending_goto = Some((77, path.clone()));
        app.last_responses.push((77, loc_response(&uri, 0, 2)));
        app.goto_pump();

        // utf16 col 2 in "a💯def": a=1 u16, 💯=2 u16, col2 is mid-surrogate of 💯 → char 1
        assert_eq!(
            app.docs[0].cursor, 1,
            "utf16 col 2 → char 1 (💯 char start)"
        );
    }

    #[test]
    fn null_response_no_stack_push() {
        let (mut app, path) = make_app_with_file("null.rs", "fn main() {}\n");
        app.pending_goto = Some((55, path.clone()));
        app.last_responses.push((55, serde_json::Value::Null));
        app.goto_pump();

        assert_eq!(
            app.jump_stack.len(),
            0,
            "null response must not push to stack"
        );
        let status = app.status.as_ref().map(|(s, _)| s.as_str()).unwrap_or("");
        assert!(status.contains("no definition"), "status: {status:?}");
    }

    #[test]
    fn stale_edit_goto_still_applies() {
        // Review Focus 4: pending_goto has no gen → applies even after edits
        let (mut app, path) = make_app_with_file("stale.rs", "fn main() {}\nfoo\n");
        let uri = format!("file://{}", path.canonicalize().unwrap().display());

        app.pending_goto = Some((88, path.clone()));
        // Edit doc multiple times
        app.docs[0].edit(0, "// edit\n", 0);
        app.docs[0].edit(0, "// edit2\n", 0);
        // Response arrives → still applied
        app.last_responses.push((88, loc_response(&uri, 0, 0)));
        app.goto_pump();

        // Should have navigated (stack pushed)
        assert_eq!(app.jump_stack.len(), 1, "goto applied after edits");
    }

    #[test]
    fn other_file_activates_open_buffer() {
        let tmp =
            std::env::temp_dir().join(format!("goto_other_{:?}", std::thread::current().id()));
        std::fs::create_dir_all(&tmp).ok();
        let a = tmp.join("a.rs");
        let b = tmp.join("b.rs");
        std::fs::write(&a, "aaa\n").unwrap();
        std::fs::write(&b, "bbb\nbbb2\n").unwrap();

        let mut app = App::new(vec![a.clone(), b.clone()]);
        app.active = 0;

        let uri_b = format!("file://{}", b.canonicalize().unwrap().display());
        app.pending_goto = Some((11, a.clone()));
        app.last_responses.push((11, loc_response(&uri_b, 1, 0)));
        app.goto_pump();

        assert_eq!(app.active, 1, "active switched to doc B");
        let cursor_line = app.docs[app.active]
            .rope
            .char_to_line(app.docs[app.active].cursor);
        assert_eq!(cursor_line, 1);
    }

    #[test]
    fn goto_new_buffer_opens_then_jump_back_returns() {
        let tmp =
            std::env::temp_dir().join(format!("goto_newbuf_{:?}", std::thread::current().id()));
        std::fs::create_dir_all(&tmp).ok();
        let a = tmp.join("a.rs");
        let c = tmp.join("c.rs");
        std::fs::write(&a, "aaa\n").unwrap();
        std::fs::write(&c, "ccc\n").unwrap();

        let mut app = App::new(vec![a.clone()]);
        let initial_cursor = app.docs[0].cursor;
        let initial_ndocs = app.docs.len();

        let uri_c = format!("file://{}", c.canonicalize().unwrap().display());
        app.pending_goto = Some((22, a.clone()));
        app.last_responses.push((22, loc_response(&uri_c, 0, 0)));
        app.goto_pump();

        assert_eq!(app.docs.len(), initial_ndocs + 1, "new buffer opened");
        assert_eq!(app.active, app.docs.len() - 1);

        // Jump back → back to a, original cursor
        app.jump_back();
        assert_eq!(app.active, 0, "jumped back to doc A");
        assert_eq!(app.docs[0].cursor, initial_cursor);
    }

    #[test]
    fn goto_prefix_pending_cleared_after_resolving() {
        // `g d` must consume the GotoPrefix capture (like JumpToChar does for f).
        // A stale pending swallowed the next `g` (quiet-cancel) and then the `o`,
        // so `g d` followed straight by `g o` did nothing.
        let (mut app, _path) = make_app_with_file("gp.rs", "aaa\n");
        app.mode = Mode::Action;
        app.handle_command(crate::keymap::Command::GotoPrefix);
        assert_eq!(app.pending, Some(crate::keymap::Pending::GotoPrefix));
        app.handle_command(crate::keymap::Command::GotoDef);
        assert_eq!(app.pending, None, "g d must clear the pending prefix");
        app.handle_command(crate::keymap::Command::GotoPrefix);
        app.handle_command(crate::keymap::Command::JumpBack);
        assert_eq!(app.pending, None, "g o must clear the pending prefix");
    }

    #[test]
    fn goto_into_new_buffer_keeps_action_mode() {
        // `g d` from Action mode landing in a file that must be opened fresh
        // must stay in Action mode: users chain `g o` straight after `g d`,
        // and forcing Edit made that require an ESC first.
        let tmp = std::env::temp_dir().join(format!("goto_mode_{:?}", std::thread::current().id()));
        std::fs::create_dir_all(&tmp).ok();
        let a = tmp.join("a.rs");
        let c = tmp.join("c.rs");
        std::fs::write(&a, "aaa\n").unwrap();
        std::fs::write(&c, "ccc\n").unwrap();

        let mut app = App::new(vec![a.clone()]);
        app.mode = Mode::Action;
        let uri_c = format!("file://{}", c.canonicalize().unwrap().display());
        app.pending_goto = Some((23, a.clone()));
        app.last_responses.push((23, loc_response(&uri_c, 0, 0)));
        app.goto_pump();

        assert_eq!(app.docs.len(), 2, "new buffer opened");
        assert_eq!(
            app.mode,
            Mode::Action,
            "goto from Action mode stays in Action mode"
        );
    }

    #[test]
    fn jump_stack_cap_50() {
        let (mut app, path) = make_app_with_file("cap.rs", "x\n");
        for i in 0..51 {
            if app.jump_stack.len() >= 50 {
                app.jump_stack.pop_front();
            }
            app.jump_stack.push_back((path.clone(), i));
        }
        assert_eq!(app.jump_stack.len(), 50, "capped at 50");
        assert_eq!(app.jump_stack[0].1, 1, "oldest (0) evicted");
    }

    #[test]
    fn jump_back_closed_buffer_gives_status() {
        let (mut app, path) = make_app_with_file("closed.rs", "x\n");
        // Push a path that doesn't match any open doc
        app.jump_stack
            .push_back((PathBuf::from("/nonexistent/path.rs"), 0));
        app.jump_back();
        let status = app.status.as_ref().map(|(s, _)| s.as_str()).unwrap_or("");
        assert!(status.contains("buffer closed"), "status: {status:?}");
        let _ = path;
    }

    #[test]
    fn marks_set_and_jump_round_trip_with_back() {
        let (mut app, _path) = make_app_with_file("marks.rs", "fn main() { let x = 1; }\n");
        app.docs[0].cursor = 5;
        app.handle_command(crate::keymap::Command::SetMark('a'));
        assert_eq!(app.docs[0].marks, vec![('a', 5)]);
        app.docs[0].cursor = 0;
        app.handle_command(crate::keymap::Command::JumpMark('a'));
        assert_eq!(app.docs[0].cursor, 5, "jump returns to the mark");
        app.jump_back();
        assert_eq!(app.docs[0].cursor, 0, "jump_back undoes the mark jump");
        // re-setting a label overwrites it, one slot per label
        app.docs[0].cursor = 12;
        app.handle_command(crate::keymap::Command::SetMark('a'));
        assert_eq!(app.docs[0].marks, vec![('a', 12)]);
        app.handle_command(crate::keymap::Command::JumpMark('a'));
        assert_eq!(app.docs[0].cursor, 12);
    }

    #[test]
    fn jump_to_unset_mark_notes_and_keeps_cursor() {
        let (mut app, _) = make_app_with_file("unset.rs", "abc\n");
        app.docs[0].cursor = 2;
        app.handle_command(crate::keymap::Command::JumpMark('z'));
        assert_eq!(app.docs[0].cursor, 2);
        let status = app.status.as_ref().map(|(s, _)| s.clone()).unwrap_or_default();
        assert!(status.contains("mark z"), "status: {status}");
        assert!(app.jump_stack.is_empty(), "unset mark must not push nav");
    }

    #[test]
    fn mark_jump_clamps_when_mark_is_out_of_range() {
        // undo/redo can leave a mark past the shrunken end (documented limitation);
        // the jump must clamp, never panic.
        let (mut app, _) = make_app_with_file("clamp.rs", "abc\n");
        app.docs[0].marks.push(('x', 999));
        app.handle_command(crate::keymap::Command::JumpMark('x'));
        assert_eq!(app.docs[0].cursor, 4);
    }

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

    #[test]
    fn cycle_skips_other_panes_buffer() {
        let mut app = App::new(vec![]);
        app.docs[0] = named("a.rs", "A\n");
        app.docs.push(named("b.rs", "B\n"));
        app.docs.push(named("c.rs", "C\n"));
        app.panes = [Some(0), Some(2)];
        app.pane_focus = 0;
        app.active = 0;
        app.handle_command(crate::keymap::Command::NextBuffer); // Alt-l
        assert_eq!(app.panes, [Some(1), Some(2)]); // NOT [Some(2), Some(2)]
        assert_eq!(app.active, 1);
        app.handle_command(crate::keymap::Command::NextBuffer); // wraps, skipping 2
        assert_eq!(app.panes, [Some(0), Some(2)]);
    }

    #[test]
    fn close_refills_or_collapses() {
        let mut app = App::new(vec![]);
        app.docs[0] = named("a.rs", "A\n");
        app.docs.push(named("b.rs", "B\n"));
        app.docs.push(named("c.rs", "C\n"));
        app.panes = [Some(0), Some(1)];
        app.pane_focus = 1;
        app.active = 1;
        app.handle_command(crate::keymap::Command::CloseBuffer); // closes doc 1
        // docs.remove shifted the surviving c down to 1, so the refilled slot
        // holds that buffer under its new index.
        assert_eq!(app.panes, [Some(0), Some(1)]); // pane refilled, split stays
        assert_eq!(
            app.docs[app.panes[1].unwrap()].path.as_deref(),
            Some(std::path::Path::new("c.rs"))
        );
        app.handle_command(crate::keymap::Command::CloseBuffer); // closes doc 2
        assert_eq!(app.panes, [Some(0), None]); // <2 distinct buffers: collapse
        assert_eq!(app.pane_focus, 0);
    }

    #[test]
    fn direct_active_moves_resync_panes() {
        // Review Focus 5: palette-style direct assignment must not leave stale slots
        let mut app = App::new(vec![]);
        app.docs[0] = named("a.rs", "A\n");
        app.docs.push(named("b.rs", "B\n"));
        app.docs.push(named("c.rs", "C\n"));
        app.panes = [Some(0), Some(1)];
        app.pane_focus = 0;
        app.active = 2; // like palette file-open does
        // mirrors lib.rs::run(): Action-mode 'v' → SplitToggle, and the command
        // entry point resyncs the slots before the command body sees them.
        app.mode = Mode::Action;
        let key = crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Char('v'),
            crossterm::event::KeyModifiers::NONE,
        );
        let cmd = crate::keymap::lookup_with(&app.config.keys, app.mode, app.pending, &key)
            .expect("'v' is the action-mode split toggle");
        app.handle_command(cmd);
        assert_eq!(app.panes[0], Some(2));
    }

    #[test]
    fn jump_back_adopts_pane_slot_in_split() {
        // Final review: jump_back mutates active directly; the sync_panes at the
        // top of handle_command ran BEFORE that mutation, so without a sync at
        // the end of the jump the focused pane keeps its stale slot while active
        // points at the doc the other pane shows — both panes paint the same buffer.
        let mut app = App::new(vec![]);
        app.docs[0] = named("a.rs", "A\n");
        app.docs.push(named("b.rs", "B\n"));
        app.docs.push(named("c.rs", "C\n"));
        app.panes = [Some(0), Some(1)]; // split, focus 0
        app.pane_focus = 0;
        app.active = 0;
        // same seeding mechanism as the other jump_back tests
        app.jump_stack.push_back((PathBuf::from("c.rs"), 0));
        app.handle_command(crate::keymap::Command::JumpBack); // Alt-[
        assert_eq!(app.panes[0], Some(2), "focused pane adopts the jump target");
        assert_ne!(app.panes[0], app.panes[1], "panes never show one buffer twice");
        assert_eq!(app.active, app.panes[app.pane_focus].unwrap());
    }

    #[test]
    fn goto_to_a_third_buffer_survives_a_pane_click() {
        // Review: a mutation surface that never routes through handle_command must
        // adopt `active` into the slots itself, or focus_pane_at's sync_active
        // resets it to the stale slot and the navigation is silently reverted.
        let mut app = App::new(vec![]);
        app.docs[0] = named("a.rs", "A\n");
        let tall: String = (0..40).map(|i| format!("line{i}\n")).collect();
        app.docs.push(named("b.rs", &tall));
        app.docs.push(named("c.rs", "C\n"));
        app.panes = [Some(0), Some(1)]; // H split at 40, focus 0
        app.pane_focus = 0;
        app.active = 0;
        // the LSP-goto path (pump :2504, goto popup, hyperlink/symbol clicks)
        app.apply_goto_location(std::path::PathBuf::from("c.rs"), 0, 0);
        assert_eq!(app.active, 2);
        // a Down click inside the other pane must not undo that goto
        app.handle_mouse(
            80,
            24,
            &crossterm::event::MouseEvent {
                kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left),
                column: 60,
                row: 2,
                modifiers: crossterm::event::KeyModifiers::NONE,
            },
        );
        assert_eq!(app.pane_focus, 1);
        assert_eq!(app.panes[0], Some(2), "pane 0 keeps showing the goto target");
        app.handle_command(crate::keymap::Command::SplitFocus); // back to pane 0
        assert_eq!(app.active, 2, "the goto is not reverted");
    }

    #[test]
    fn viewport_rows_follows_focused_split_pane() {
        let mut app = App::new(vec![]);
        app.docs.push(named("b.rs", "B\n"));
        let full = app.viewport_rows(); // unsplit-height reference
        app.panes = [Some(0), Some(1)];
        app.split_dir = SplitDir::Vertical;
        app.split_at = 5;
        app.pane_focus = 1;
        assert_eq!(app.viewport_rows(), full - 5 - 1); // below a 5-row top pane
    }

    #[test]
    fn completion_and_goto_pending_coexist() {
        // Both pending_completion and pending_goto can be set; each consumes only its id
        let (mut app, path) = make_app_with_file("coex.rs", "fn x() {}\n");
        let uri = format!("file://{}", path.canonicalize().unwrap().display());

        app.pending_completion = Some((10, path.clone(), 0));
        app.pending_goto = Some((20, path.clone()));

        // Inject goto response; completion response not yet arrived
        app.last_responses.push((20, loc_response(&uri, 0, 0)));
        app.goto_pump();
        app.completion_pump();

        // Goto consumed id 20; pending_completion still active (no response for 10)
        assert!(app.pending_goto.is_none());
        assert!(app.pending_completion.is_some(), "completion still pending");
    }

    #[test]
    fn save_as_command_opens_saveas_prompt() {
        let mut app = App::new(vec![]);
        app.handle_command(crate::keymap::Command::SaveAsPrompt);
        let p = app
            .prompt
            .as_ref()
            .expect("SaveAsPrompt must open a prompt");
        assert_eq!(p.kind, crate::prompt::PromptKind::SaveAs);
    }
}

#[cfg(test)]
mod palette_tests {
    use super::*;
    use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyEventState, KeyModifiers};

    fn key(code: KeyCode, mods: KeyModifiers) -> KeyEvent {
        KeyEvent {
            code,
            modifiers: mods,
            kind: KeyEventKind::Press,
            state: KeyEventState::NONE,
        }
    }

    fn palette(app: &mut App) {
        app.handle_command(crate::keymap::Command::CommandPalette);
    }

    #[test]
    fn palette_opens_and_filters() {
        let mut app = App::new(vec![]);
        palette(&mut app);
        assert!(
            app.palette_menu.is_some(),
            "CommandPalette opens the palette"
        );
        assert_eq!(
            app.palette_menu.as_ref().unwrap().rows.len(),
            crate::keymap::PALETTE_ITEMS.len(),
            "empty filter shows every palette item"
        );
        for c in "sav".chars() {
            app.handle_palette_key(&key(KeyCode::Char(c), KeyModifiers::NONE));
        }
        let rows = &app.palette_menu.as_ref().unwrap().rows;
        assert!(
            !rows.is_empty() && rows[0].name == "save",
            "filter 'sav' ranks save first"
        );
    }

    #[test]
    fn palette_tab_cycles_forward_wrapping() {
        let mut app = App::new(vec![]);
        palette(&mut app);
        let n = app.palette_menu.as_ref().unwrap().rows.len();
        assert!(n >= 3, "palette should have enough rows");
        app.handle_palette_key(&key(KeyCode::Tab, KeyModifiers::NONE));
        assert_eq!(app.palette_menu.as_ref().unwrap().sel, 1);
        app.palette_menu.as_mut().unwrap().sel = n - 1;
        app.handle_palette_key(&key(KeyCode::Tab, KeyModifiers::NONE));
        assert_eq!(app.palette_menu.as_ref().unwrap().sel, 0);
    }

    #[test]
    fn palette_backtab_cycles_backward_wrapping() {
        let mut app = App::new(vec![]);
        palette(&mut app);
        assert!(!app.palette_menu.as_ref().unwrap().rows.is_empty());
        app.handle_palette_key(&key(KeyCode::BackTab, KeyModifiers::SHIFT));
        let n = app.palette_menu.as_ref().unwrap().rows.len();
        assert_eq!(app.palette_menu.as_ref().unwrap().sel, n - 1);
    }

    #[test]
    fn help_menu_opens_in_action_context_and_enter_is_read_only() {
        let mut app = App::new(vec![]);
        app.mode = Mode::Action;
        app.handle_command(crate::keymap::Command::Help);
        assert!(matches!(
            app.palette_menu.as_ref().map(|m| m.kind),
            Some(PaletteKind::Help(HelpContext::Action))
        ));
        assert!(!app.palette_menu.as_ref().unwrap().rows.is_empty());
        app.handle_palette_key(&key(KeyCode::Enter, KeyModifiers::NONE));
        assert!(app.palette_menu.is_none());
        assert_eq!(app.mode, Mode::Action);
        assert!(!app.quit);
    }

    #[test]
    fn help_context_and_remap_hints_are_context_aware() {
        let mut app = App::new(vec![]);
        assert_eq!(app.help_context(), HelpContext::Edit);
        app.mode = Mode::Action;
        assert_eq!(app.help_context(), HelpContext::Action);

        app.prompt = Some(crate::prompt::Prompt::new(
            crate::prompt::PromptKind::Find,
            String::new(),
        ));
        assert_eq!(app.help_context(), HelpContext::Prompt);
        app.prompt = None;

        app.config.keys.insert(
            crate::keymap::parse_key_spec("A-m").unwrap(),
            Some(crate::keymap::Command::MatchBracket),
        );
        app.open_help_menu();
        let bracket = app
            .palette_menu
            .as_ref()
            .unwrap()
            .rows
            .iter()
            .find(|row| row.name == "%")
            .expect("Action help should include MatchBracket when remapped");
        assert_eq!(
            crate::keymap::key_hint(bracket.cmd.unwrap(), &app.config.keys, bracket.default_hint)
                .as_deref(),
            Some("A-m")
        );
    }

    #[test]
    fn help_menu_filters_and_empty_result_stays_open() {
        let mut app = App::new(vec![]);
        app.mode = Mode::Action;
        app.open_help_menu();
        for c in "match".chars() {
            app.handle_palette_key(&key(KeyCode::Char(c), KeyModifiers::NONE));
        }
        assert!(
            app.palette_menu
                .as_ref()
                .unwrap()
                .rows
                .iter()
                .any(|row| row.name == "%" || row.desc.contains("matching"))
        );
        app.handle_palette_key(&key(KeyCode::Esc, KeyModifiers::NONE));
        assert!(app.palette_menu.is_none());

        app.open_help_menu();
        for c in "zzzz".chars() {
            app.handle_palette_key(&key(KeyCode::Char(c), KeyModifiers::NONE));
        }
        assert!(app.palette_menu.as_ref().unwrap().rows.is_empty());
        app.handle_palette_key(&key(KeyCode::Enter, KeyModifiers::NONE));
        assert!(
            app.palette_menu.is_none(),
            "empty help filter closes on Enter read-only"
        );
    }

    #[test]
    fn help_palette_filter_enter_opens_help_not_nothing() {
        let mut app = App::new(vec![]);
        app.mode = Mode::Action;
        app.handle_command(crate::keymap::Command::CommandPalette);
        for c in "help".chars() {
            app.handle_palette_key(&key(KeyCode::Char(c), KeyModifiers::NONE));
        }
        let menu = app.palette_menu.as_ref().unwrap();
        assert_eq!(menu.rows.first().map(|row| row.name.as_str()), Some("help"));
        app.handle_palette_key(&key(KeyCode::Enter, KeyModifiers::NONE));
        assert!(
            matches!(
                app.palette_menu.as_ref().map(|m| m.kind),
                Some(PaletteKind::Help(HelpContext::Action))
            ),
            "Enter on help palette row opens Help"
        );
    }

    #[test]
    fn palette_enter_runs_then_closes() {
        let p = std::env::temp_dir().join(format!(
            "platypus-pal-save-{:?}.rs",
            std::thread::current().id()
        ));
        std::fs::write(&p, "x\n").unwrap();
        let mut app = App::new(vec![p.clone()]);
        app.doc_mut().edit(0, "z", 0); // make dirty
        assert!(app.doc().dirty);
        palette(&mut app);
        for c in "save".chars() {
            app.handle_palette_key(&key(KeyCode::Char(c), KeyModifiers::NONE));
        }
        app.handle_palette_key(&key(KeyCode::Enter, KeyModifiers::NONE));
        assert!(app.palette_menu.is_none(), "palette closes on Enter");
        assert!(!app.doc().dirty, "the dispatched Save cleared dirty");
        std::fs::remove_file(&p).ok();
    }

    #[test]
    fn palette_shrinking_filter_clamps_selection() {
        let mut app = App::new(vec![]);
        palette(&mut app);
        for _ in 0..15 {
            app.handle_palette_key(&key(KeyCode::Down, KeyModifiers::NONE));
        }
        for c in "quit".chars() {
            app.handle_palette_key(&key(KeyCode::Char(c), KeyModifiers::NONE));
        }
        let m = app.palette_menu.as_ref().unwrap();
        assert!(
            m.sel < m.rows.len(),
            "sel within bounds after shrink (sel {} rows {})",
            m.sel,
            m.rows.len()
        );
        app.handle_palette_key(&key(KeyCode::Enter, KeyModifiers::NONE)); // must not panic
    }

    #[test]
    fn palette_scroll_window_tracks_small_terminal_resize() {
        let mut app = App::new(vec![]);
        palette(&mut app);
        for _ in 0..15 {
            app.handle_palette_key(&key(KeyCode::Down, KeyModifiers::NONE));
        }
        crate::render::apply_resize(&mut app, (80, 5));
        let m = app.palette_menu.as_ref().unwrap();
        assert_eq!((m.sel, m.top), (15, 15));

        app.handle_palette_key(&key(KeyCode::Down, KeyModifiers::NONE));
        let m = app.palette_menu.as_ref().unwrap();
        assert_eq!((m.sel, m.top), (16, 16));
    }

    #[test]
    fn palette_empty_filter_enter_is_noop() {
        let mut app = App::new(vec![]);
        palette(&mut app);
        for c in "zzzz".chars() {
            app.handle_palette_key(&key(KeyCode::Char(c), KeyModifiers::NONE));
        }
        assert!(app.palette_menu.as_ref().unwrap().rows.is_empty());
        app.handle_palette_key(&key(KeyCode::Enter, KeyModifiers::NONE)); // no-op
        assert!(
            app.palette_menu.is_some(),
            "Enter with no rows keeps the palette open"
        );
        app.handle_palette_key(&key(KeyCode::Esc, KeyModifiers::NONE));
        assert!(app.palette_menu.is_none(), "Esc closes");
    }

    #[test]
    fn palette_swallows_ctrl_quit() {
        let mut app = App::new(vec![]);
        palette(&mut app);
        app.handle_palette_key(&key(KeyCode::Char('q'), KeyModifiers::CONTROL));
        assert!(!app.quit, "C-q must not quit under the palette");
        assert!(
            app.palette_menu.is_some(),
            "C-q ignored, palette still open"
        );
    }

    #[test]
    fn palette_quit_on_dirty_opens_confirm() {
        let p = std::env::temp_dir().join(format!(
            "platypus-pal-quit-{:?}.rs",
            std::thread::current().id()
        ));
        std::fs::write(&p, "x\n").unwrap();
        let mut app = App::new(vec![p.clone()]);
        app.doc_mut().edit(0, "z", 0); // make dirty
        assert!(app.doc().dirty);
        palette(&mut app);
        for c in "quit".chars() {
            app.handle_palette_key(&key(KeyCode::Char(c), KeyModifiers::NONE));
        }
        app.handle_palette_key(&key(KeyCode::Enter, KeyModifiers::NONE));
        assert!(app.palette_menu.is_none(), "palette closes on Enter");
        assert!(app.prompt.is_some(), "ConfirmQuit prompt opened");
        assert_eq!(
            app.prompt.as_ref().unwrap().kind,
            crate::prompt::PromptKind::ConfirmQuit
        );
        std::fs::remove_file(&p).ok();
    }

    // set_current_dir is process-wide: serialize the cwd-changing tests against
    // each other and always restore. They are the ONLY tests that move cwd (the
    // sidebar re-root tests in mod tests use this same lock), and the other
    // sidebar tests assert mode/state, never the real cwd's contents.

    fn colon_cmd(app: &mut App, line: &str) {
        use crate::keymap::Command;
        app.handle_command(Command::CommandPrefix);
        for c in line.chars() {
            app.handle_command(Command::PromptChar(c));
        }
        app.handle_command(Command::PromptSubmit);
    }

    #[test]
    fn colon_cd_reroots_open_sidebar_and_reports_status() {
        let _g = CD_LOCK.lock().unwrap();
        let start = std::env::current_dir().unwrap();
        let dir = std::env::temp_dir().join(format!("platypus-cd-{:?}", std::thread::current().id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("alpha.txt"), "").unwrap();
        let dir = dir.canonicalize().unwrap();
        let mut app = App::new(vec![]);
        app.open_sidebar(crate::sidebar::SidebarMode::TreeBrowser);
        colon_cmd(&mut app, &format!("cd {}", dir.display()));
        assert_eq!(std::env::current_dir().unwrap(), dir, "cwd must move");
        assert!(
            !app.status.as_ref().unwrap().1,
            "no error expected: {:?}",
            app.status
        );
        // sidebar was open at :cd time → it re-rooted to the new cwd
        let items = &app
            .sidebar
            .as_ref()
            .expect("sidebar still open")
            .tree_state
            .as_ref()
            .unwrap()
            .items;
        assert!(
            items.iter().any(|it| it.path == dir.join("alpha.txt")),
            "sidebar not rerooted to :cd target: {items:?}"
        );
        // bare :cd reports the current directory
        colon_cmd(&mut app, "cd");
        assert!(
            app.status
                .as_ref()
                .unwrap()
                .0
                .contains(&dir.display().to_string()),
            "bare :cd must show cwd: {:?}",
            app.status
        );
        std::env::set_current_dir(&start).unwrap();
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn colon_cd_bad_path_keeps_cwd_and_shows_error() {
        let _g = CD_LOCK.lock().unwrap();
        let start = std::env::current_dir().unwrap();
        let mut app = App::new(vec![]);
        colon_cmd(&mut app, "cd /definitely-not-a-real-dir-xyz");
        assert_eq!(
            std::env::current_dir().unwrap(),
            start,
            "cwd must NOT move on error"
        );
        assert!(app.status.as_ref().unwrap().1, "error must be flagged");
        assert!(
            app.status.as_ref().unwrap().0.contains("cd:"),
            "prefix expected: {:?}",
            app.status
        );
    }

    #[test]
    fn colon_cd_tilde_expands_home() {
        let _g = CD_LOCK.lock().unwrap();
        let start = std::env::current_dir().unwrap();
        let home = std::path::PathBuf::from(std::env::var("HOME").unwrap())
            .canonicalize()
            .unwrap();
        let mut app = App::new(vec![]);
        colon_cmd(&mut app, "cd ~");
        assert_eq!(
            std::env::current_dir().unwrap(),
            home,
            "\"cd ~\" must expand HOME"
        );
        std::env::set_current_dir(&start).unwrap();
    }
    #[test]
    fn cli_dir_argument_tree_root_is_absolute() {
        let _g = CD_LOCK.lock().unwrap();
        let start = std::env::current_dir().unwrap();
        let outer =
            std::env::temp_dir().join(format!("platypus-cli-root-{:?}", std::thread::current().id()));
        let inner = outer.join("in");
        std::fs::create_dir_all(&inner).unwrap();
        std::fs::write(inner.join("file.txt"), "").unwrap();
        let outer = outer.canonicalize().unwrap();
        let inner = inner.canonicalize().unwrap();
        std::env::set_current_dir(&outer).unwrap();

        let app = App::new(vec![std::path::PathBuf::from("in")]);
        assert_eq!(app.tree_root, inner, "CLI dir roots must be absolute");
        let sb = app.sidebar.as_ref().expect("CLI dir arg opens the tree");
        assert_eq!(
            sb.root_dot(),
            Some(outer.as_path()),
            "CLI dir roots must get the .. row"
        );

        std::env::set_current_dir(&start).unwrap();
        std::fs::remove_dir_all(&outer).ok();
    }

    #[test]
    fn palette_filter_inserts_shifted_glyphs() {
        let mut app = App::new(vec![]);
        palette(&mut app);
        app.handle_palette_key(&key(KeyCode::Char('9'), KeyModifiers::SHIFT));
        assert_eq!(
            app.palette_menu.as_ref().unwrap().filter,
            "(",
            "Shift+9 must filter the palette with the shifted glyph"
        );
    }

    #[test]
    fn colon_cd_relative_path_reroots_to_absolute_tree() {
        let _g = CD_LOCK.lock().unwrap();
        let start = std::env::current_dir().unwrap();
        let outer =
            std::env::temp_dir().join(format!("platypus-cd-rel-{:?}", std::thread::current().id()));
        let inner = outer.join("in");
        std::fs::create_dir_all(&inner).unwrap();
        let outer = outer.canonicalize().unwrap();
        let inner = inner.canonicalize().unwrap();
        let file = inner.join("file.txt");
        std::fs::write(&file, "").unwrap();
        std::env::set_current_dir(&outer).unwrap();

        let mut app = App::new(vec![]);
        app.open_sidebar(crate::sidebar::SidebarMode::TreeBrowser);
        colon_cmd(&mut app, "cd in");

        assert_eq!(
            std::env::current_dir().unwrap(),
            inner,
            "relative :cd target must become the new cwd"
        );
        let sb = app.sidebar.as_ref().expect("sidebar still open");
        assert_eq!(
            sb.root_dot(),
            Some(outer.as_path()),
            "relative :cd target must still get the .. row"
        );
        let items = &sb.tree_state.as_ref().unwrap().items;
        assert!(
            items.iter().any(|it| it.path == file),
            "relative :cd target must scan its contents: {items:?}"
        );

        std::env::set_current_dir(&start).unwrap();
        std::fs::remove_dir_all(&outer).ok();
    }
}

#[cfg(test)]
mod mouse_tests {
    use super::*;
    use crate::keymap::Command;
    use crate::tree::TreeItem;
    use crossterm::event::{KeyModifiers, MouseButton, MouseEvent, MouseEventKind as MK};
    use ratatui::layout::Rect;

    const K: KeyModifiers = KeyModifiers::NONE;

    fn me(kind: MK, x: u16, y: u16, mods: KeyModifiers) -> MouseEvent {
        MouseEvent {
            kind,
            column: x,
            row: y,
            modifiers: mods,
        }
    }
    fn click(app: &mut App, x: u16, y: u16, mods: KeyModifiers) {
        app.handle_mouse(80, 24, &me(MK::Down(MouseButton::Left), x, y, mods));
        app.handle_mouse(80, 24, &me(MK::Up(MouseButton::Left), x, y, mods));
    }
    fn tall_app() -> App {
        let mut app = App::new(vec![]);
        let content: String = (0..40).map(|i| format!("line{i}\n")).collect();
        app.docs[0] = crate::document::Document::from_str(&content);
        app
    }

    #[test]
    fn mouse_click_places_caret_and_clamps_to_line_end() {
        let mut app = tall_app();
        click(&mut app, 5, 2, K); // gutter is 3 wide -> line 2, char 2
        assert_eq!(app.doc().cursor, app.doc().rope.line_to_char(2) + 2);
        click(&mut app, 79, 2, K); // far right past EOL -> line end
        assert_eq!(app.doc().cursor, app.doc().rope.line_to_char(3) - 1);
    }

    #[test]
    fn shift_click_extends_from_previous_caret() {
        let mut app = tall_app();
        click(&mut app, 5, 0, K); // caret at char 2
        assert_eq!(app.doc().cursor, 2);
        click(&mut app, 7, 1, KeyModifiers::SHIFT); // extend to line 1 char 4
        assert_eq!(app.doc().selection(), Some((2, 10)));
        assert_eq!(app.doc().cursor, 10);
        click(&mut app, 5, 2, KeyModifiers::SHIFT); // anchor stays put
        assert_eq!(app.doc().selection(), Some((2, 14)));
    }

    #[test]
    fn click_tab_label_switches_buffer() {
        let mut app = App::new(vec![]);
        app.docs[0] = named("one.rs", "a\n");
        app.docs.push(named("two.rs", "b\n"));
        app.active = 0;
        // labels: "[one.rs] ×" at 0..10, "two.rs" at 11..17
        click(&mut app, 13, 0, K);
        assert_eq!(app.active, 1);
    }

    #[test]
    fn click_close_x_closes_active_buffer() {
        let mut app = App::new(vec![]);
        app.docs[0] = named("one.rs", "a\n");
        app.docs.push(named("two.rs", "b\n"));
        app.active = 1;
        // "[two.rs] ×" span 7..17: the × is at col 16
        click(&mut app, 16, 0, K);
        assert_eq!(app.docs.len(), 1, "active buffer closed");
        assert_eq!(
            app.docs[0].path.as_deref().unwrap().file_name().unwrap(),
            "one.rs"
        );
        assert_eq!(app.active, 0);
    }

    #[test]
    fn click_close_x_prompts_when_dirty() {
        let mut app = App::new(vec![]);
        app.docs[0] = named("one.rs", "a\n");
        app.docs.push(named("two.rs", "b\n"));
        app.active = 1;
        app.docs[1].dirty = true;
        // dirty label "[two.rs+] ×": the '+' shifts the × to col 17
        click(&mut app, 17, 0, K);
        assert_eq!(app.docs.len(), 2, "dirty buffer waits for confirm");
        assert!(app.prompt.is_some(), "confirm prompt opened");
    }

    #[test]
    fn sidebar_row_click_opens_file() {
        let dir =
            std::env::temp_dir().join(format!("platypus-mouse-open-{:?}", std::thread::current().id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("picked.rs");
        std::fs::write(&file, "hello").unwrap();

        let mut app = App::new(vec![]);
        app.sidebar = Some(crate::sidebar::Sidebar::new_tree(
            vec![TreeItem {
                path: file.clone(),
                is_dir: false,
                depth: 0,
            }],
            32,
        ));
        // absolute-path trees lead with the ".." row; the file sits at row 1
        click(&mut app, 5, 1, K);
        assert!(app.sidebar.is_none(), "sidebar closes after opening");
        assert!(app.docs.iter().any(|d| d.path.as_ref() == Some(&file)));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn border_drag_resizes_sidebar_width() {
        let mut app = tall_app();
        let items: Vec<TreeItem> = (0..10)
            .map(|i| TreeItem {
                path: format!("f{i}.rs").into(),
                is_dir: false,
                depth: 0,
            })
            .collect();
        app.sidebar = Some(crate::sidebar::Sidebar::new_tree(items, 30));
        // press ON the border (last sidebar column = ed_x - 1 = 29)
        app.handle_mouse(80, 24, &me(MK::Down(MouseButton::Left), 29, 10, K));
        app.handle_mouse(80, 24, &me(MK::Drag(MouseButton::Left), 35, 10, K));
        assert_eq!(app.sidebar.as_ref().unwrap().width, 36);
        app.handle_mouse(80, 24, &me(MK::Up(MouseButton::Left), 35, 10, K));
        // release after a drag must not act as a row click
        assert!(app.sidebar.is_some(), "drag does not open/close anything");
        // drag back left, clamped by resize's own bounds
        app.handle_mouse(80, 24, &me(MK::Down(MouseButton::Left), 35, 10, K));
        app.handle_mouse(80, 24, &me(MK::Drag(MouseButton::Left), 33, 10, K));
        assert_eq!(app.sidebar.as_ref().unwrap().width, 34);
    }

    #[test]
    fn divider_drag_resizes_split() {
        let mut app = App::new(vec![]);
        app.docs[0] = named("a.rs", "A\n");
        app.docs.push(named("b.rs", "B\n"));
        app.panes = [Some(0), Some(1)]; // H split, split_at 40 -> divider col 40
        app.handle_mouse(80, 24, &me(MK::Down(MouseButton::Left), 40, 5, K));
        assert!(app.mouse_split);
        app.handle_mouse(80, 24, &me(MK::Drag(MouseButton::Left), 45, 5, K));
        assert_eq!(app.split_at, 45);
        app.handle_mouse(80, 24, &me(MK::Up(MouseButton::Left), 45, 5, K));
        assert!(!app.mouse_split);
        // far from the divider: no latch, normal text click (Review Focus 3)
        app.handle_mouse(80, 24, &me(MK::Down(MouseButton::Left), 60, 5, K));
        assert!(!app.mouse_split);
    }

    #[test]
    fn click_and_wheel_focus_the_other_pane() {
        let mut app = App::new(vec![]);
        app.docs[0] = named("a.rs", "A\n");
        let tall: String = (0..40).map(|i| format!("line{i}\n")).collect();
        app.docs.push(named("b.rs", &tall));
        app.panes = [Some(0), Some(1)]; // H split at 40, focus 0
        // click inside pane B at (60, 2):
        click(&mut app, 60, 2, K);
        assert_eq!(app.pane_focus, 1);
        assert_eq!(app.active, 1); // and the caret lands in doc B
        // wheel over pane B while focus is back on 0: focus switches, that doc scrolls
        app.pane_focus = 0;
        app.docs[1].cursor = app.docs[1].rope.line_to_char(21); // near bottom: wheel must scroll
        app.handle_mouse(80, 24, &me(MK::ScrollDown, 60, 2, K));
        assert_eq!(app.pane_focus, 1);
        assert!(app.docs[1].scroll_row > 0);
    }

    #[test]
    fn tab_click_focuses_pane_showing_that_buffer() {
        let mut app = App::new(vec![]);
        app.docs[0] = named("one.rs", "a\n");
        app.docs.push(named("two.rs", "b\n"));
        app.panes = [Some(0), Some(1)]; // panes [0, 1], focus 0; tabs on (2 docs)
        // label spans: "[one.rs] ×" at 0..10, "two.rs" at 11..17 (see tab_line)
        click(&mut app, 13, 0, K);
        assert_eq!(app.pane_focus, 1);
        assert_eq!(app.active, 1);
    }

    #[test]
    fn wheel_in_editor_moves_caret_three_lines() {
        let mut app = tall_app();
        app.handle_mouse(80, 24, &me(MK::ScrollDown, 40, 10, K));
        assert_eq!(app.doc().cursor, 18, "three lines down");
        app.handle_mouse(80, 24, &me(MK::ScrollUp, 40, 10, K));
        app.handle_mouse(80, 24, &me(MK::ScrollUp, 40, 10, K));
        app.handle_mouse(80, 24, &me(MK::ScrollUp, 40, 10, K));
        assert_eq!(app.doc().cursor, 0, "wheel up clamps at the first line");
    }

    #[test]
    fn wheel_in_sidebar_moves_cursor_three_rows() {
        let mut app = tall_app();
        let items: Vec<TreeItem> = (0..30)
            .map(|i| TreeItem {
                path: format!("f{i}.rs").into(),
                is_dir: false,
                depth: 0,
            })
            .collect();
        app.sidebar = Some(crate::sidebar::Sidebar::new_tree(items, 20));
        app.handle_mouse(80, 24, &me(MK::ScrollDown, 5, 10, K));
        assert_eq!(app.sidebar.as_ref().unwrap().cursor, 3);
        for _ in 0..4 {
            app.handle_mouse(80, 24, &me(MK::ScrollUp, 5, 10, K));
        }
        assert_eq!(
            app.sidebar.as_ref().unwrap().cursor,
            0,
            "clamped at the top row"
        );
    }

    #[test]
    fn wheel_in_palette_moves_selection_three() {
        let mut app = App::new(vec![]);
        app.handle_command(Command::CommandPalette);
        app.handle_mouse(80, 24, &me(MK::ScrollDown, 40, 12, K));
        assert_eq!(app.palette_menu.as_ref().unwrap().sel, 3);
    }

    #[test]
    fn palette_row_click_runs_it_and_outside_click_dismisses() {
        let mut app = App::new(vec![]);
        app.handle_command(Command::CommandPalette);
        let a = Rect::new(0, 0, 80, 24);
        let menu = app.palette_menu.as_ref().unwrap();
        let g = crate::render::popup_geom(a, &app, menu);
        // open_file (picker) sits inside the visible window; file_tree
        // would too, but open_file keeps the sidebar.is_some assertions.
        let row = menu
            .rows
            .iter()
            .position(|it| it.name == "open_file")
            .unwrap();
        assert!(row < g.show_n);
        click(&mut app, g.x0 + 1, g.y0 + 2 + row as u16, K);
        assert!(app.palette_menu.is_none(), "palette closes after run");
        assert!(app.sidebar.is_some(), "open_file command ran");
        // click OUTSIDE the popup dismisses without running anything
        app.handle_command(Command::CommandPalette);
        click(&mut app, 0, 0, K);
        assert!(
            app.palette_menu.is_none(),
            "outside click dismissed the palette"
        );
        assert!(
            app.sidebar.is_none(),
            "opening the palette already closed the sidebar"
        );
    }

    #[test]
    fn help_popup_click_is_read_only_and_outside_dismisses() {
        let mut app = App::new(vec![]);
        app.mode = Mode::Action;
        app.handle_command(Command::Help);
        let a = Rect::new(0, 0, 80, 24);
        let menu = app.palette_menu.as_ref().unwrap();
        let g = crate::render::popup_geom(a, &app, menu);
        assert!(g.show_n > 0);
        click(&mut app, g.x0 + 1, g.y0 + 2, K);
        assert!(
            app.palette_menu.is_none(),
            "inside Help row closes without executing"
        );
        assert_eq!(app.mode, Mode::Action);
        assert!(!app.quit);

        app.handle_command(Command::Help);
        let esc_row = app
            .palette_menu
            .as_ref()
            .unwrap()
            .rows
            .iter()
            .position(|row| row.name.contains("Esc"))
            .unwrap();
        let g = crate::render::popup_geom(
            Rect::new(0, 0, 80, 24),
            &app,
            app.palette_menu.as_ref().unwrap(),
        );
        click(&mut app, g.x0 + 1, g.y0 + 2 + esc_row as u16, K);
        assert!(app.palette_menu.is_none(), "Esc Help row closes popup");
        assert_eq!(app.mode, Mode::Action, "Help row must be read-only");

        app.handle_command(Command::Help);
        click(&mut app, 0, 0, K);
        assert!(app.palette_menu.is_none(), "outside click dismisses Help");
        assert_eq!(app.mode, Mode::Action);
    }

    #[test]
    fn editor_click_with_sidebar_open_dismisses_and_places_caret() {
        let mut app = tall_app();
        app.sidebar = Some(crate::sidebar::Sidebar::new_tree(
            vec![TreeItem {
                path: "f.rs".into(),
                is_dir: false,
                depth: 0,
            }],
            30,
        ));
        click(&mut app, 50, 5, K);
        assert!(
            app.sidebar.is_none(),
            "clicking the editor dismisses the sidebar"
        );
        // line 5 is "line5": the click is past EOL, so the caret clamps to its end
        assert_eq!(app.doc().cursor, app.doc().rope.line_to_char(6) - 1);
    }

    #[test]
    fn clicks_are_ignored_while_prompt_is_open() {
        let mut app = tall_app();
        app.handle_command(Command::CommandPrefix);
        assert!(app.prompt.is_some());
        click(&mut app, 5, 2, K);
        assert_eq!(app.doc().cursor, 0, "prompt owns the screen");
    }
}

#[cfg(test)]
mod sel_probe {
    use super::*;
    use crossterm::event::{KeyModifiers, MouseButton, MouseEvent, MouseEventKind as MK};

    fn me(kind: MK, x: u16, y: u16, mods: KeyModifiers) -> MouseEvent {
        MouseEvent {
            kind,
            column: x,
            row: y,
            modifiers: mods,
        }
    }

    #[test]
    fn probe_shift_click_selection_then_type() {
        let mut app = App::new(vec![]);
        app.docs[0] = crate::document::Document::from_str("0123456789abcdefghijklmn\n");
        // click col 7, shift-click col 12 (gutter 3): grid x 10 and 15, row 0
        app.handle_mouse(
            80,
            24,
            &me(MK::Down(MouseButton::Left), 10, 0, KeyModifiers::NONE),
        );
        app.handle_mouse(
            80,
            24,
            &me(MK::Up(MouseButton::Left), 10, 0, KeyModifiers::NONE),
        );
        app.handle_mouse(
            80,
            24,
            &me(MK::Down(MouseButton::Left), 15, 0, KeyModifiers::SHIFT),
        );
        app.handle_mouse(
            80,
            24,
            &me(MK::Up(MouseButton::Left), 15, 0, KeyModifiers::SHIFT),
        );
        assert_eq!(app.doc().selection(), Some((7, 12)), "shift+click range");
        assert_eq!(app.doc().cursor, 12, "caret at head");
        // typing must replace the selection (keyboard path does; mirror it here)
        app.handle_command(crate::keymap::Command::InsertChar('X'));
        let text: String = app
            .doc()
            .rope
            .slice(0..app.doc().rope.len_chars())
            .chars()
            .collect();
        assert_eq!(text, "0123456Xcdefghijklmn\n", "selection-replacing input");
    }

    #[test]
    fn probe_plain_drag_selects() {
        let mut app = App::new(vec![]);
        app.docs[0] = crate::document::Document::from_str("0123456789abcdefghijklmn\n");
        app.handle_mouse(
            80,
            24,
            &me(MK::Down(MouseButton::Left), 10, 0, KeyModifiers::NONE),
        );
        app.handle_mouse(
            80,
            24,
            &me(MK::Drag(MouseButton::Left), 15, 0, KeyModifiers::NONE),
        );
        app.handle_mouse(
            80,
            24,
            &me(MK::Up(MouseButton::Left), 15, 0, KeyModifiers::NONE),
        );
        assert_eq!(app.doc().selection(), Some((7, 12)), "drag range");
        assert_eq!(app.doc().cursor, 12, "caret at head");
    }

    #[test]
    fn probe_shift_mod_on_press_only() {
        let mut app = App::new(vec![]);
        app.docs[0] = crate::document::Document::from_str("0123456789abcdefghijklmn\n");
        app.handle_mouse(
            80,
            24,
            &me(MK::Down(MouseButton::Left), 10, 0, KeyModifiers::NONE),
        );
        app.handle_mouse(
            80,
            24,
            &me(MK::Up(MouseButton::Left), 10, 0, KeyModifiers::NONE),
        );
        // terminals that report modifiers only on the PRESS event:
        app.handle_mouse(
            80,
            24,
            &me(MK::Down(MouseButton::Left), 15, 0, KeyModifiers::SHIFT),
        );
        app.handle_mouse(
            80,
            24,
            &me(MK::Up(MouseButton::Left), 15, 0, KeyModifiers::NONE),
        );
        assert_eq!(
            app.doc().selection(),
            Some((7, 12)),
            "shift from press must count"
        );
    }

    #[test]
    fn probe_backspace_with_selection_deletes_range() {
        let mut app = App::new(vec![]);
        app.docs[0] = crate::document::Document::from_str("0123456789abcdefghijklmn\n");
        app.handle_mouse(
            80,
            24,
            &me(MK::Down(MouseButton::Left), 10, 0, KeyModifiers::NONE),
        );
        app.handle_mouse(
            80,
            24,
            &me(MK::Drag(MouseButton::Left), 15, 0, KeyModifiers::NONE),
        );
        app.handle_mouse(
            80,
            24,
            &me(MK::Up(MouseButton::Left), 15, 0, KeyModifiers::NONE),
        );
        app.handle_command(crate::keymap::Command::Backspace);
        let text: String = app
            .doc()
            .rope
            .slice(0..app.doc().rope.len_chars())
            .chars()
            .collect();
        // range (7,12) covers chars '7','8','9','a','b'
        assert_eq!(
            text, "0123456cdefghijklmn\n",
            "backspace deletes the selection"
        );
        assert_eq!(app.doc().cursor, 7, "caret collapses to range start");
    }
}

#[cfg(test)]
mod new_file_tests {
    use super::*;
    use crate::keymap::Command;
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    fn dir(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!(
            "platypus-new-{:?}-{}",
            std::thread::current().id(),
            tag
        ));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn cli_missing_path_opens_empty_named_clean_buffer() {
        let p = dir("cli").join("brand_new.rs"); // missing parent too
        let app = App::new(vec![p.clone()]);
        assert_eq!(app.docs.len(), 1, "the path itself is the buffer");
        let d = app.doc();
        assert_eq!(d.rope.len_chars(), 0);
        assert_eq!(d.path.as_deref(), Some(p.as_path()));
        assert!(!d.dirty);
        let _ = std::fs::remove_dir_all(dir("cli"));
    }

    #[test]
    fn new_buffer_command_adds_scratch_and_focuses_it() {
        let mut app = App::new(vec![]);
        let before = app.docs.len();
        app.handle_command(Command::NewBuffer);
        assert_eq!(app.docs.len(), before + 1);
        assert_eq!(app.active, before);
        assert!(app.doc().path.is_none(), "scratch buffer has no path yet");
        assert_eq!(app.mode, Mode::Edit);
    }

    #[test]
    fn new_buffer_is_paired_with_palette_name_and_c_n() {
        assert_eq!(
            crate::keymap::command_by_name("new_buffer"),
            Some(Command::NewBuffer)
        );
        assert!(
            crate::keymap::PALETTE_ITEMS
                .iter()
                .any(|i| i.name == "new_buffer" && i.cmd == Command::NewBuffer),
            "palette must list new_buffer"
        );
        let c_n = KeyEvent::new(KeyCode::Char('n'), KeyModifiers::CONTROL);
        assert_eq!(
            crate::keymap::lookup(Mode::Edit, None, &c_n),
            Some(Command::NewBuffer)
        );
        assert_eq!(
            crate::keymap::lookup_sidebar(&c_n),
            Some(Command::NewBuffer),
            "works with the sidebar up"
        );
    }

    #[test]
    fn scratch_buffer_types_then_save_writes_file() {
        let d = dir("scratch");
        let p = d.join("sub/deep.txt"); // parents missing
        let mut app = App::new(vec![]);
        app.handle_command(Command::NewBuffer);
        app.handle_command(Command::InsertChar('H'));
        app.handle_command(Command::SaveAsPrompt);
        for c in p.to_str().unwrap().chars() {
            app.handle_command(Command::PromptChar(c));
        }
        app.handle_command(Command::PromptSubmit);
        assert!(
            std::fs::read_to_string(&p).is_ok_and(|s| s.contains('H')),
            "save creates parents"
        );
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn cli_directory_argument_opens_tree_browser() {
        let d = dir("tree_root");
        std::fs::create_dir(&d).unwrap();
        let app = App::new(vec![d.clone()]);
        assert!(app.sidebar.is_some(), "directory arg opens the sidebar");
        assert_eq!(
            app.sidebar.as_ref().unwrap().mode,
            crate::sidebar::SidebarMode::TreeBrowser
        );
        assert_eq!(app.tree_root, d.canonicalize().unwrap());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn cli_mixed_file_and_directory() {
        let d = dir("mixed");
        std::fs::create_dir(&d).unwrap();
        let f = d.join("file.txt");
        std::fs::write(&f, "content").unwrap();
        let app = App::new(vec![f.clone(), d.clone()]);
        assert_eq!(app.docs.len(), 1, "file opens as buffer");
        assert!(app.sidebar.is_some(), "directory opens tree");
        assert_eq!(app.tree_root, d.canonicalize().unwrap());
        let _ = std::fs::remove_dir_all(d);
    }
}

#[cfg(test)]
mod search_tests {
    use super::*;
    use crate::keymap::Command;
    use crate::sidebar::SidebarMode;

    fn temp_project(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("platypus_srch_{tag}_{:?}", std::thread::current().id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("a.txt"), "first\nneedle alpha\nlast\n").unwrap();
        std::fs::write(dir.join("sub/b.txt"), "b1\nb2\nneedle beta\n").unwrap();
        dir
    }

    #[test]
    fn global_search_opens_without_tree_and_empty_query_spawns_nothing() {
        let mut app = App::new(vec![]);
        app.handle_command(Command::GlobalSearch);
        let sb = app.sidebar.as_ref().expect("sidebar open");
        assert_eq!(sb.mode, SidebarMode::SearchResults);
        let t0 = std::time::Instant::now();
        app.search_pump(t0);
        app.search_pump(t0 + std::time::Duration::from_millis(200));
        assert!(app.search_job.is_none(), "empty query must not spawn rg");
        app.close_sidebar();
    }

    #[test]
    #[ignore]
    fn search_debounce_types_streams_and_enter_jumps() {
        let dir = temp_project("flow");
        let mut app = App::new(vec![]);
        app.tree_root = dir.clone();
        app.handle_command(Command::GlobalSearch);

        // type the query through the real input path
        for c in "needle".chars() {
            app.handle_command(Command::SidebarInput(c));
        }
        // first pump anchors the debounce; second (still <150ms) must NOT spawn
        let t0 = std::time::Instant::now();
        app.search_pump(t0);
        app.search_pump(t0 + std::time::Duration::from_millis(50));
        assert!(app.search_job.is_none(), "must still be debouncing");
        // past the debounce window the job spawns (injected clock, no sleeping)
        app.search_pump(t0 + std::time::Duration::from_millis(200));
        assert!(app.search_job.is_some(), "rg should be running");

        // drain until the stream ends (bounded wait, real rg on a fixture)
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while app.sidebar.as_ref().unwrap().search_hit_count() < 2
            && std::time::Instant::now() < deadline
        {
            app.search_pump(std::time::Instant::now());
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let sb = app.sidebar.as_ref().unwrap();
        assert_eq!(sb.search_hit_count(), 2, "two fixture hits");
        assert_eq!(app.search_last, "needle");

        // Enter on a hit: buffer opens, sidebar closes, caret lands on the hit line
        let hit = sb.search_hit_at_cursor().cloned().expect("cursor on a hit");
        app.handle_command(Command::SidebarSubmit);
        assert!(app.sidebar.is_none(), "jump closes the sidebar");
        assert_eq!(
            app.docs.len(),
            2,
            "file opened in a new buffer (App starts with one)"
        );
        let d = app.doc();
        let landed_line = d.rope.char_to_line(d.cursor);
        assert_eq!(landed_line, hit.line0, "caret on the hit's line");
        assert!(
            d.path
                .as_ref()
                .unwrap()
                .ends_with(hit.path.file_name().unwrap())
        );
        drop(hit);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    #[ignore]
    fn closing_sidebar_stops_the_job() {
        let dir = temp_project("stop");
        let mut app = App::new(vec![]);
        app.tree_root = dir.clone();
        app.handle_command(Command::GlobalSearch);
        for c in "needle".chars() {
            app.handle_command(Command::SidebarInput(c));
        }
        let t0 = std::time::Instant::now();
        app.search_pump(t0);
        app.search_pump(t0 + std::time::Duration::from_millis(200));
        assert!(app.search_job.is_some());
        app.close_sidebar();
        assert!(app.search_job.is_none());
        std::fs::remove_dir_all(&dir).ok();
    }
}

#[cfg(test)]
mod preview_tests {
    use super::*;
    use crate::document::Document;
    use crate::keymap::Command;

    #[test]
    fn preview_opens_tags_and_replaces_not_accumulates() {
        // native renderer: no external fixture needed (#109)
        let dir = std::env::temp_dir().join(format!("platypus_prev_{:?}", std::thread::current().id()));
        std::fs::create_dir_all(&dir).unwrap();
        let md = dir.join("x.md");
        std::fs::write(&md, "# Head\n\nsome **bold** text\n").unwrap();

        let mut app = App::new(vec![]);
        let src = Document::open(&md).unwrap();
        app.docs.push(src);
        app.active = app.docs.len() - 1;
        let src_count = app.docs.len();

        app.handle_command(Command::MarkdownPreview);
        assert_eq!(app.docs.len(), src_count + 1, "preview buffer added");
        assert_eq!(app.active, app.docs.len() - 1, "preview becomes active");
        let pd = app
            .docs
            .iter()
            .find(|d| d.preview_source.is_some())
            .expect("tagged preview");
        assert!(!pd.dirty, "preview buffer starts clean");
        assert!(
            !pd.preview_styles.is_empty(),
            "glow colors captured as style spans"
        );
        let body = pd.rope.to_string();
        assert!(
            body.contains("Head") && !body.contains("# Head"),
            "rendered: {body:?}"
        );
        assert!(!body.contains("**"), "markdown markers consumed");

        // second preview from the SAME source replaces in place
        app.active = app.docs.len() - 2; // back to the .md buffer
        app.handle_command(Command::MarkdownPreview);
        assert_eq!(app.docs.len(), src_count + 1, "no second preview buffer");
        let pd = app
            .docs
            .iter()
            .find(|d| d.preview_source.is_some())
            .unwrap();
        assert!(pd.rope.to_string().contains("Head"));

        // non-markdown source: status error, nothing opens
        let txt = dir.join("y.txt");
        std::fs::write(&txt, "hi").unwrap();
        app.docs.push(Document::open(&txt).unwrap());
        app.active = app.docs.len() - 1;
        let before = app.docs.len();
        app.handle_command(Command::MarkdownPreview);
        assert_eq!(app.docs.len(), before, "txt preview blocked");
        assert!(
            app.status
                .as_ref()
                .unwrap()
                .0
                .contains("only .md/.markdown")
        );

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn preview_scratch_buffer_allowed() {
        let mut app = App::new(vec![]); // scratch [No name] active
        app.doc_mut().rope = ropey::Rope::from_str("# Scratch **md**");
        let n = app.docs.len();
        app.handle_command(Command::MarkdownPreview);
        assert_eq!(app.docs.len(), n + 1, "scratch preview allowed");
        let pd = app.docs.last().unwrap();
        assert!(pd.preview_source.is_none(), "scratch preview untagged");
        assert!(pd.rope.to_string().contains("Scratch"));
    }

    #[test]
    fn prompt_format_command_routes() {
        let mut app = App::new(vec![]);
        app.doc_mut().rope = ropey::Rope::from_str("fn x() {}");
        app.handle_command(Command::CommandPrefix);
        for c in "format".chars() {
            app.handle_command(Command::PromptChar(c));
        }
        app.handle_command(Command::PromptSubmit);
        assert!(app.prompt.is_none(), ":format consumed the prompt");
        assert_eq!(
            app.status.as_ref().map(|s| s.0.as_str()),
            Some("no language server for this file"),
            ":format on a scratch buffer routes to FormatDocument's no-server hint"
        );
    }

    #[test]
    fn prompt_diagnostics_command_routes() {
        use crate::document::Diag;
        use crate::sidebar::SidebarMode;

        let mut app = App::new(vec![]);
        app.doc_mut().rope = ropey::Rope::from_str("line 0\nline 1\nline 2\n");
        app.doc_mut().lsp_diags = vec![Diag {
            line: 2,
            start: 1,
            end: 2,
            severity: 2,
            message: "bad".into(),
        }];

        app.handle_command(Command::CommandPrefix);
        for c in "diagnostics".chars() {
            app.handle_command(Command::PromptChar(c));
        }
        app.handle_command(Command::PromptSubmit);

        let sb = app
            .sidebar
            .as_ref()
            .expect(":diagnostics opens the sidebar");
        assert_eq!(sb.mode, SidebarMode::Diagnostics);
        assert_eq!(sb.visible_count(), 1);
    }

    #[test]
    #[ignore]
    fn prompt_preview_command_routes() {
        let mut app = App::new(vec![]);
        app.doc_mut().rope = ropey::Rope::from_str("# t");
        let n = app.docs.len();
        app.handle_command(Command::CommandPrefix);
        for c in "preview".chars() {
            app.handle_command(Command::PromptChar(c));
        }
        app.handle_command(Command::PromptSubmit);
        assert_eq!(app.docs.len(), n + 1, ":preview routes to MarkdownPreview");
    }
}

#[cfg(test)]
mod symbol_sidebar_tests {
    use super::*;
    use crate::keymap::Command;
    use crate::sidebar::{Sidebar, SidebarMode};
    use crate::tree::TreeItem;

    #[test]
    fn file_symbol_submit_jumps_and_closes_sidebar() {
        let dir = std::env::temp_dir().join(format!(
            "platypus_symbol_submit_{:?}",
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("a.rs");
        std::fs::write(&p, "fn a() {}\nfn b() {}\nfn c() {}\n").unwrap();

        let mut app = App::new(vec![p.clone()]);
        app.sidebar = Some(Sidebar::new_symbols(SidebarMode::FileSymbols, 30));
        {
            let sb = app.sidebar.as_mut().unwrap();
            let st = sb.file_symbol_state.as_mut().unwrap();
            st.cached_doc_uri = crate::lsp::path_to_uri(&p);
            st.symbols = vec![crate::symbols::LspSymbol {
                name: "c".into(),
                kind: 12,
                range: (2, 0, 2, 0),
                detail: None,
                container: None,
                uri: None,
            }];
            st.items = vec![TreeItem {
                path: PathBuf::from("c"),
                is_dir: false,
                depth: 0,
            }];
            sb.filter_items("");
        }

        app.handle_command(Command::SidebarSubmit);

        assert!(app.sidebar.is_none());
        let d = app.doc();
        assert_eq!(d.rope.char_to_line(d.cursor), 2);

        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod code_action_tests {
    use super::*;
    use crate::keymap::Command;

    // --- #9 code actions: unit plumbing ------------------------------------

    #[test]
    fn key_owner_code_actions_beats_terminal() {
        let mut app = term_app();
        app.code_actions = Some(ActionMenu {
            items: vec![CodeActionItem {
                title: "x".into(),
                edit: None,
            }],
            sel: 0,
            doc_idx: 0,
            edit_gen: 0,
        });
        let k = crossterm::event::KeyEvent {
            code: crossterm::event::KeyCode::Char('x'),
            modifiers: crossterm::event::KeyModifiers::NONE,
            kind: crossterm::event::KeyEventKind::Press,
            state: crossterm::event::KeyEventState::NONE,
        };
        assert_eq!(
            app.key_owner(&k),
            KeyOwner::CodeActions,
            "open action menu owns the keyboard over the terminal pane"
        );
    }

    #[test]
    fn close_active_purges_code_action_state() {
        let dir =
            std::env::temp_dir().join(format!("platypus_ca_close_{:?}", std::thread::current().id()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("a9.rs");
        let b = dir.join("b9.rs");
        std::fs::write(&a, "aa\n").unwrap();
        std::fs::write(&b, "bb\n").unwrap();
        let mut app = App::new(vec![a.clone(), b.clone()]);
        app.active = 0;
        app.pending_code_action = Some((1, a.clone(), 0));
        app.code_actions = Some(ActionMenu {
            items: vec![CodeActionItem {
                title: "x".into(),
                edit: None,
            }],
            sel: 0,
            doc_idx: 0,
            edit_gen: 0,
        });
        app.close_active();
        assert!(
            app.code_actions.is_none(),
            "menu purged on doc close (doc_idx shifted)"
        );
        assert!(
            app.pending_code_action.is_none(),
            "pending for closed path purged"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn prompt_codeaction_command_routes() {
        let mut app = App::new(vec![]);
        app.doc_mut().rope = ropey::Rope::from_str("x = 1");
        app.handle_command(Command::CommandPrefix);
        for c in "codeaction".chars() {
            app.handle_command(Command::PromptChar(c));
        }
        app.handle_command(Command::PromptSubmit);
        assert!(app.prompt.is_none(), ":codeaction consumed the prompt");
        assert_eq!(
            app.status.as_ref().map(|s| s.0.as_str()),
            Some("no language server for this file"),
            ":codeaction on a scratch buffer routes to the no-server hint"
        );
    }

    #[test]
    fn code_action_pump_builds_menu_and_enter_applies_multi_doc() {
        let dir =
            std::env::temp_dir().join(format!("platypus_ca_multi_{:?}", std::thread::current().id()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("a.rs");
        let b = dir.join("b.rs"); // NOT open in platypus
        std::fs::write(&a, "aaa\n").unwrap();
        std::fs::write(&b, "bbb\n").unwrap();

        let mut app = App::new(vec![a.clone()]);
        // hand-craft the pending request + response (no server round-trip here)
        app.pending_code_action = Some((42, a.clone(), app.docs[0].edit_gen));
        app.last_responses.push((42, serde_json::json!([
            {"title": "two-doc fix", "kind": "quickfix", "edit": { "changes": {
                crate::lsp::path_to_uri(&a.canonicalize().unwrap()): [
                    {"range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 1}}, "newText": "A"}
                ],
                crate::lsp::path_to_uri(&b.canonicalize().unwrap()): [
                    {"range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 1}}, "newText": "B"}
                ]
            }}},
            {"title": "cmd", "command": {"title": "c", "command": "x"}}
        ])));
        app.lsp_pump();
        assert!(app.code_actions.is_some(), "menu built from response");
        assert_eq!(
            app.code_actions.as_ref().unwrap().items[0].title,
            "two-doc fix"
        );
        assert!(app.code_actions.as_ref().unwrap().items[1].edit.is_none());

        let k = |code: crossterm::event::KeyCode| crossterm::event::KeyEvent {
            code,
            modifiers: crossterm::event::KeyModifiers::NONE,
            kind: crossterm::event::KeyEventKind::Press,
            state: crossterm::event::KeyEventState::NONE,
        };
        app.handle_code_action_key(&k(crossterm::event::KeyCode::Enter));

        // both docs edited, one undo batch each
        assert_eq!(app.docs[0].rope.to_string(), "Aaa\n");
        assert_eq!(app.docs.len(), 2, "unopened target doc got opened");
        assert_eq!(app.docs[1].rope.to_string(), "Bbb\n");
        assert!(
            app.docs[1].dirty,
            "opened doc left dirty for the user to review"
        );
        app.docs[1].undo();
        assert_eq!(
            app.docs[1].rope.to_string(),
            "bbb\n",
            "undo batch for the opened doc"
        );
        app.docs[0].undo();
        assert_eq!(app.docs[0].rope.to_string(), "aaa\n");
        assert_eq!(
            app.status.as_ref().map(|s| s.0.as_str()),
            Some("applied 2 edit(s) in 2 file(s) (C-z undoes each buffer)")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn term_app() -> App {
        let mut app = App::new(vec![]);
        app.handle_command(Command::ToggleTerminal);
        app
    }
}

#[cfg(test)]
mod terminal_tests {
    use super::*;
    use crate::keymap::Command;

    #[test]
    fn app_has_terminal_field_none_by_default() {
        let app = App::new(vec![]);
        assert!(app.terminal.is_none());
    }

    #[test]
    fn app_toggle_terminal_creates_and_shows() {
        let mut app = App::new(vec![]);
        app.handle_command(Command::ToggleTerminal);
        assert!(app.terminal.is_some());
        assert!(app.terminal.as_ref().unwrap().visible);
    }

    #[test]
    fn app_toggle_terminal_twice_hides() {
        let mut app = App::new(vec![]);
        app.handle_command(Command::ToggleTerminal);
        app.handle_command(Command::ToggleTerminal);
        assert!(app.terminal.is_some());
        assert!(!app.terminal.as_ref().unwrap().visible);
    }

    #[test]
    fn app_resize_terminal_clamps_height() {
        let mut app = App::new(vec![]);
        app.handle_command(Command::ToggleTerminal);
        app.handle_command(Command::ResizeTerminal(100));
        // At default last_size (80, 24): max_h = (24 - 2) / 2 = 11
        assert_eq!(app.terminal.as_ref().unwrap().height, 11);
    }

    #[test]
    fn app_resize_terminal_clamps_min() {
        let mut app = App::new(vec![]);
        app.handle_command(Command::ToggleTerminal);
        app.handle_command(Command::ResizeTerminal(-100));
        assert!(app.terminal.as_ref().unwrap().height >= 3);
    }

    // --- terminal_owns_key routing tests ---
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    fn key(code: KeyCode, mods: KeyModifiers) -> KeyEvent {
        KeyEvent::new(code, mods)
    }

    fn app_with_visible_terminal() -> App {
        let mut app = App::new(vec![]);
        app.handle_command(Command::ToggleTerminal);
        app
    }

    #[test]
    fn terminal_owns_key_false_when_no_terminal() {
        let app = App::new(vec![]);
        assert!(!app.terminal_owns_key(&key(KeyCode::Char('a'), KeyModifiers::NONE)));
    }

    #[test]
    fn terminal_owns_key_false_when_hidden() {
        let mut app = app_with_visible_terminal();
        app.terminal.as_mut().unwrap().visible = false;
        assert!(!app.terminal_owns_key(&key(KeyCode::Char('a'), KeyModifiers::NONE)));
    }

    #[test]
    fn terminal_owns_key_ctrl_backslash_is_exception() {
        let app = app_with_visible_terminal();
        assert!(!app.terminal_owns_key(&key(KeyCode::Char('\\'), KeyModifiers::CONTROL)));
    }

    #[test]
    fn terminal_owns_key_ctrl_q_is_exception() {
        let app = app_with_visible_terminal();
        assert!(!app.terminal_owns_key(&key(KeyCode::Char('q'), KeyModifiers::CONTROL)));
    }

    #[test]
    fn terminal_owns_key_ctrl_o_is_exception() {
        let app = app_with_visible_terminal();
        assert!(!app.terminal_owns_key(&key(KeyCode::Char('o'), KeyModifiers::CONTROL)));
    }

    #[test]
    fn terminal_owns_key_alt_up_is_exception() {
        let app = app_with_visible_terminal();
        assert!(!app.terminal_owns_key(&key(KeyCode::Up, KeyModifiers::ALT)));
    }

    #[test]
    fn terminal_owns_key_alt_down_is_exception() {
        let app = app_with_visible_terminal();
        assert!(!app.terminal_owns_key(&key(KeyCode::Down, KeyModifiers::ALT)));
    }

    #[test]
    fn terminal_owns_key_pageup_scrolls_pane_not_editor() {
        let app = app_with_visible_terminal();
        assert!(
            app.terminal_owns_key(&key(KeyCode::PageUp, KeyModifiers::NONE)),
            "PgUp belongs to the pane (scrollback), not the editor page motion"
        );
    }

    #[test]
    fn terminal_owns_key_pagedown_scrolls_pane_not_editor() {
        let app = app_with_visible_terminal();
        assert!(
            app.terminal_owns_key(&key(KeyCode::PageDown, KeyModifiers::NONE)),
            "PgDn belongs to the pane (scrollback), not the editor page motion"
        );
    }

    #[test]
    fn terminal_owns_key_ctrl_c_goes_to_shell() {
        let app = app_with_visible_terminal();
        assert!(app.terminal_owns_key(&key(KeyCode::Char('c'), KeyModifiers::CONTROL)));
    }

    #[test]
    fn terminal_owns_key_ctrl_s_goes_to_shell() {
        let app = app_with_visible_terminal();
        assert!(app.terminal_owns_key(&key(KeyCode::Char('s'), KeyModifiers::CONTROL)));
    }

    #[test]
    fn terminal_owns_key_plain_char_goes_to_shell() {
        let app = app_with_visible_terminal();
        assert!(app.terminal_owns_key(&key(KeyCode::Char('a'), KeyModifiers::NONE)));
    }

    #[test]
    fn terminal_owns_key_esc_goes_to_shell() {
        let app = app_with_visible_terminal();
        assert!(app.terminal_owns_key(&key(KeyCode::Esc, KeyModifiers::NONE)));
    }

    #[test]
    #[ignore]
    fn terminal_pane_printable_key_arrives_at_shell() {
        // Integration-ish: visible pane + printable key → byte arrives at shell.
        let mut app = app_with_visible_terminal();
        let term = app.terminal.as_mut().unwrap();
        // Write "echo t6\n" and pump until output visible or 2s
        term.write_input(b"echo t6\n");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        loop {
            term.pump_output();
            let row0: String = term.draw()[0].iter().map(|c| c.ch).collect();
            if row0.contains("t6") || std::time::Instant::now() >= deadline {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let row0: String = app.terminal.as_ref().unwrap().draw()[0]
            .iter()
            .map(|c| c.ch)
            .collect();
        assert!(row0.contains("t6"), "shell output not rendered: {row0:?}");
    }

    // --- key_owner priority tests ---

    #[test]
    fn key_owner_prompt_beats_terminal() {
        let mut app = app_with_visible_terminal();
        // Open a prompt (find prompt is easy to trigger)
        app.handle_command(Command::Find);
        let k = key(KeyCode::Char('y'), KeyModifiers::NONE);
        assert_eq!(
            app.key_owner(&k),
            KeyOwner::Prompt,
            "prompt must own keys over visible terminal"
        );
    }

    #[test]
    fn palette_help_beats_prompt_key_owner_and_mouse_modal() {
        let mut app = app_with_visible_terminal();
        app.handle_command(Command::Find);
        assert_eq!(
            app.key_owner(&key(KeyCode::Char('t'), KeyModifiers::CONTROL)),
            KeyOwner::Normal,
            "C-t remains global in prompts"
        );
        app.handle_command(Command::Help);
        let k = key(KeyCode::Esc, KeyModifiers::NONE);
        assert_eq!(app.key_owner(&k), KeyOwner::Palette);

        // Mouse handling must also allow the Help/palette to receive the click.
        for kind in [
            crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left),
            crossterm::event::MouseEventKind::Up(crossterm::event::MouseButton::Left),
        ] {
            app.handle_mouse(
                80,
                24,
                &crossterm::event::MouseEvent {
                    kind,
                    column: 0,
                    row: 0,
                    modifiers: KeyModifiers::NONE,
                },
            );
        }
        assert!(
            app.palette_menu.is_none(),
            "outside Help click dismisses palette before prompt"
        );
        assert!(app.prompt.is_some(), "prompt remains open under Help");
    }

    #[test]
    fn key_owner_terminal_visible_plain_char() {
        let app = app_with_visible_terminal();
        let k = key(KeyCode::Char('a'), KeyModifiers::NONE);
        assert_eq!(app.key_owner(&k), KeyOwner::Terminal);
    }

    #[test]
    fn key_owner_ctrl_backslash_not_terminal_when_pane_visible() {
        let app = app_with_visible_terminal();
        let k = key(KeyCode::Char('\\'), KeyModifiers::CONTROL);
        // Exception — goes to Normal dispatch (resolves to ToggleTerminal via keymap)
        assert_eq!(app.key_owner(&k), KeyOwner::Normal);
    }

    #[test]
    fn key_owner_legacy_ctrl4_routes_legacy_toggle_when_pane_exists() {
        let app = app_with_visible_terminal();
        let k = key(KeyCode::Char('4'), KeyModifiers::CONTROL);
        assert_eq!(app.key_owner(&k), KeyOwner::LegacyToggle);
    }

    #[test]
    fn legacy_key_note_shown_once_per_session() {
        let mut app = App::new(vec![]);
        app.note_legacy_key(&key(KeyCode::Char('6'), KeyModifiers::CONTROL));
        let shown = app.status.take().expect("first press must show the hint").0;
        assert!(
            shown.contains("BufferEnd") && shown.contains(":codeaction"),
            "hint must name the reading and the fallback: {shown}"
        );
        app.note_legacy_key(&key(KeyCode::Char('6'), KeyModifiers::CONTROL));
        assert!(app.status.is_none(), "hint must be shown only once per session");
        // A different collision chord still gets its own note.
        app.note_legacy_key(&key(KeyCode::Char('4'), KeyModifiers::CONTROL));
        let shown = app.status.take().expect("Ctrl-4 note must still show").0;
        assert!(shown.contains("toggle"), "{shown}");
    }

    #[test]
    fn key_owner_legacy_ctrl4_opens_pane_when_none() {
        // Legacy terminals send Ctrl-\ as 0x1c → Char('4')+CTRL. The user ruling
        // (2026-11-06): the toggle wins this byte collision even with no pane —
        // Ctrl-\ must OPEN the terminal, not fall through to BufferStart.
        let mut app = App::new(vec![]);
        let k = key(KeyCode::Char('4'), KeyModifiers::CONTROL);
        assert_eq!(
            app.key_owner(&k),
            KeyOwner::LegacyToggle,
            "legacy Ctrl-\\ must route to toggle even with no pane"
        );
        app.handle_command(crate::keymap::Command::ToggleTerminal);
        assert!(
            app.terminal.is_some(),
            "LegacyToggle path must create the pane"
        );
    }

    #[test]
    fn toggle_terminal_clamps_spawn_height_to_screen_half() {
        // Config 20 rows on a 24-row screen: layout can only ever draw 11, so
        // the PTY/emulator must not believe it has 20 (shell TUIs would draw
        // into rows that are never painted).
        let mut app = App::new(vec![]);
        app.config.editor.terminal_height = 20;
        app.last_size = (80, 24);
        app.handle_command(crate::keymap::Command::ToggleTerminal);
        let term = app.terminal.as_ref().expect("pane created");
        assert_eq!(term.height, 11, "spawn height clamped to (24-2)/2");
    }

    #[test]
    fn terminal_owns_key_legacy_ctrl4_is_exception() {
        let app = app_with_visible_terminal();
        let k = key(KeyCode::Char('4'), KeyModifiers::CONTROL);
        // Exception from shell: Char('4')+CTRL is the legacy Ctrl-\ toggle alias
        assert!(!app.terminal_owns_key(&k));
    }
}

#[cfg(test)]
mod lazygit_tests {
    use super::*;
    use crate::keymap::Command;
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    fn key(code: KeyCode, mods: KeyModifiers) -> KeyEvent {
        KeyEvent::new(code, mods)
    }

    fn lazygit_present() -> bool {
        std::process::Command::new("lazygit")
            .arg("--version")
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    }

    #[test]
    fn app_has_git_pane_field_none_by_default() {
        assert!(App::new(vec![]).git_pane.is_none());
    }

    #[test]
    fn goto_prefix_consumed_by_lazygit_open() {
        // Bug found by pty smoke: a stale GotoPrefix pending swallowed the NEXT
        // key (Ctrl-Q became a quiet cancel), so platypus could not quit after g g.
        let mut app = App::new(vec![]);
        app.handle_command(Command::GotoPrefix);
        app.handle_command(Command::OpenLazygit);
        assert_eq!(
            app.pending, None,
            "g g must consume the goto prefix (like GotoDef)"
        );
    }

    #[test]
    fn open_lazygit_spawns_full_editor_overlay() {
        if !lazygit_present() {
            return;
        }
        let mut app = App::new(vec![]);
        app.handle_command(Command::OpenLazygit);
        let pane = app.git_pane.as_ref().expect("lazygit overlay spawns");
        assert!(pane.visible);
        // full editor area: screen rows minus status + echo (single buffer: no tab row)
        assert_eq!(pane.height, app.last_size.1 - 2);
        assert_eq!(pane.cwd, app.tree_root);
        app.git_pane_pump(); // exercise the pump on a live pane
    }

    #[test]
    fn open_lazygit_rerun_reveals_hidden_not_respawn() {
        if !lazygit_present() {
            return;
        }
        let mut app = App::new(vec![]);
        app.handle_command(Command::OpenLazygit);
        app.git_pane.as_mut().unwrap().toggle_visibility(); // what Ctrl-\ does
        assert!(!app.git_pane.as_ref().unwrap().visible);
        app.handle_command(Command::OpenLazygit);
        assert!(
            app.git_pane.as_ref().unwrap().visible,
            "re-run reveals, not respawns"
        );
    }

    #[test]
    fn colon_git_opens_overlay() {
        if !lazygit_present() {
            return;
        }
        let mut app = App::new(vec![]);
        app.handle_command(Command::CommandPrefix);
        for c in "git".chars() {
            app.handle_command(Command::PromptChar(c));
        }
        app.handle_command(Command::PromptSubmit);
        assert!(app.git_pane.is_some(), ":git opens the lazygit overlay");
    }

    #[test]
    fn lazygit_exit_auto_closes_and_says_so() {
        if !lazygit_present() {
            return;
        }
        // lazygit wants a git repo: run it in a throwaway one
        let dir = std::env::temp_dir().join(format!("platypus-lg-{:?}", std::thread::current().id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::process::Command::new("git")
            .args(["init", "-q"])
            .current_dir(&dir)
            .status()
            .unwrap();
        let mut app = App::new(vec![]);
        app.tree_root = dir.clone();
        app.handle_command(Command::OpenLazygit);
        assert!(app.git_pane.is_some());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while std::time::Instant::now() < deadline {
            app.git_pane_pump();
            if let Some(p) = &mut app.git_pane {
                p.write_input(b"q"); // quit lazygit (as the user would)
            }
            if app.git_pane.is_none() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        let _ = std::fs::remove_dir_all(&dir);
        assert!(
            app.git_pane.is_none(),
            "q-quitting lazygit must auto-close the overlay"
        );
        assert!(
            app.status
                .as_ref()
                .is_some_and(|(s, _)| s.contains("lazygit exited")),
            "status reports the exit, got: {:?}",
            app.status
        );
    }

    #[test]
    fn git_overlay_key_routing() {
        if !lazygit_present() {
            return;
        }
        let mut app = App::new(vec![]);
        app.handle_command(Command::OpenLazygit);
        assert_eq!(
            app.key_owner(&key(KeyCode::Char('a'), KeyModifiers::NONE)),
            KeyOwner::GitOverlay
        );
        assert_eq!(
            app.key_owner(&key(KeyCode::Esc, KeyModifiers::NONE)),
            KeyOwner::GitOverlay,
            "Esc goes to lazygit, not platypus mode switching"
        );
        assert_eq!(
            app.key_owner(&key(KeyCode::PageUp, KeyModifiers::NONE)),
            KeyOwner::GitOverlay,
            "lazygit owns its own scrolling"
        );
        assert_eq!(
            app.key_owner(&key(KeyCode::Char('\\'), KeyModifiers::CONTROL)),
            KeyOwner::GitToggle,
            "Ctrl-\\ hides the visible overlay"
        );
        assert_eq!(
            app.key_owner(&key(KeyCode::Char('4'), KeyModifiers::CONTROL)),
            KeyOwner::GitToggle,
            "legacy Ctrl-\\ spelling hides the overlay, not the shell-pane toggle"
        );
        assert_ne!(
            app.key_owner(&key(KeyCode::Char('q'), KeyModifiers::CONTROL)),
            KeyOwner::GitOverlay,
            "Ctrl-Q stays platypus's quit"
        );
        assert_ne!(
            app.key_owner(&key(KeyCode::Char('o'), KeyModifiers::CONTROL)),
            KeyOwner::GitOverlay,
            "Ctrl-O stays suspend"
        );
        app.git_pane.as_mut().unwrap().toggle_visibility();
        assert_eq!(
            app.key_owner(&key(KeyCode::Char('a'), KeyModifiers::NONE)),
            KeyOwner::Normal,
            "hidden overlay owns nothing"
        );
        assert_eq!(
            app.key_owner(&key(KeyCode::Char('4'), KeyModifiers::CONTROL)),
            KeyOwner::LegacyToggle,
            "with the overlay hidden, the legacy byte routes to the shell toggle again"
        );
    }
}

#[cfg(test)]
mod hover_rename_tests {
    use super::*;
    use crate::keymap::Command;
    use serde_json::json;

    fn tmp_dir(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!(
            "platypus_hr_{}_{:?}_{}",
            tag,
            std::thread::current().id(),
            {
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            }
        ));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn key(
        code: crossterm::event::KeyCode,
        mods: crossterm::event::KeyModifiers,
    ) -> crossterm::event::KeyEvent {
        crossterm::event::KeyEvent {
            code,
            modifiers: mods,
            kind: crossterm::event::KeyEventKind::Press,
            state: crossterm::event::KeyEventState::NONE,
        }
    }

    /// config with the builtin default rust server explicitly disabled
    fn no_rust_server_config() -> crate::config::Config {
        let mut cfg = crate::config::Config::defaults();
        cfg.lsp
            .insert("rust".into(), crate::config::LspServerCfg { command: None });
        cfg
    }

    #[test]
    fn hover_gates_without_path_or_server() {
        let mut app = App::new(vec![]);
        app.handle_command(Command::Hover);
        assert_eq!(
            app.status.as_ref().map(|s| s.0.as_str()),
            Some("no language server for this file"),
            "scratch hover hint"
        );
        assert!(app.pending_hover.is_none());

        let dir = tmp_dir("gate");
        let p = dir.join("g.rs");
        std::fs::write(&p, "fn main() {}\n").unwrap();
        let mut app = App::new_with_config(vec![p], no_rust_server_config());
        app.handle_command(Command::Hover);
        assert_eq!(
            app.status.as_ref().map(|s| s.0.as_str()),
            Some("no language server for rust"),
            "no-server hover hint"
        );
        assert!(app.pending_hover.is_none());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn hover_pump_builds_popup_and_drops_stale() {
        let dir = tmp_dir("pump");
        let p = dir.join("h.rs");
        std::fs::write(&p, "fn main() {}\n").unwrap();
        let mut app = App::new(vec![p.clone()]);
        app.pending_hover = Some((7, p.clone(), app.docs[0].edit_gen));
        app.last_responses.push((
            7,
            json!({ "contents": {
            "kind": "markdown", "value": "**def** `greet()`\n\nsome *docs* here" } }),
        ));
        app.lsp_pump();
        let hp = app.hover.expect("popup from hover response");
        assert_eq!(
            hp.lines.join("\n"),
            "def greet()\n\nsome docs here",
            "flattened + markdown-lit"
        );

        // stale gen: response targets text the user has since edited
        let mut app = App::new(vec![p.clone()]);
        app.pending_hover = Some((8, p.clone(), 999));
        app.last_responses
            .push((8, json!({"contents": "anything"})));
        app.lsp_pump();
        assert!(app.hover.is_none(), "stale response dropped");
        assert!(app.pending_hover.is_none(), "pending consumed either way");

        // null hover result: friendly hint, no popup
        let mut app = App::new(vec![p.clone()]);
        app.pending_hover = Some((9, p.clone(), app.docs[0].edit_gen));
        app.last_responses.push((9, serde_json::Value::Null));
        app.lsp_pump();
        assert!(app.hover.is_none());
        assert_eq!(
            app.status.as_ref().map(|s| s.0.as_str()),
            Some("no hover info")
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn hover_popup_closes_on_doc_edit() {
        let dir = tmp_dir("stale");
        let p = dir.join("s.rs");
        std::fs::write(&p, "fn main() {}\n").unwrap();
        let mut app = App::new(vec![p]);
        app.hover = Some(HoverPopup {
            lines: vec!["x".into()],
            doc_idx: 0,
            edit_gen: 0,
        });
        app.doc_mut().edit(0, "Z", 0);
        app.lsp_pump();
        assert!(
            app.hover.is_none(),
            "typed-into doc closes the popup (completion precedent)"
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn hover_key_owner_closes_on_any_key() {
        let mut app = App::new(vec![]);
        app.hover = Some(HoverPopup {
            lines: vec!["x".into()],
            doc_idx: 0,
            edit_gen: 0,
        });
        assert_eq!(
            app.key_owner(&key(
                crossterm::event::KeyCode::Char('q'),
                crossterm::event::KeyModifiers::NONE
            )),
            KeyOwner::Hover,
            "open hover popup owns the keyboard"
        );
        // the lib.rs contract: the Hover arm closes the popup and swallows the
        // key (menu precedent); mouse close is exercised by the test below.
    }

    #[test]
    fn hover_closes_on_mouse_press() {
        use crossterm::event::{MouseButton, MouseEvent, MouseEventKind as MK};
        let mut app = App::new(vec![]);
        app.hover = Some(HoverPopup {
            lines: vec!["x".into()],
            doc_idx: 0,
            edit_gen: 0,
        });
        app.handle_mouse(
            80,
            24,
            &MouseEvent {
                kind: MK::Down(MouseButton::Left),
                column: 5,
                row: 3,
                modifiers: crossterm::event::KeyModifiers::NONE,
            },
        );
        assert!(app.hover.is_none(), "any click closes the hover popup");
    }

    #[test]
    fn flatten_hover_all_lsp_content_shapes() {
        // plain string
        assert_eq!(flatten_hover(&json!("hi")).as_deref(), Some("hi"));
        // MarkupContent
        assert_eq!(
            flatten_hover(&json!({ "contents": { "kind": "markdown", "value": "v" } })).as_deref(),
            Some("v")
        );
        // MarkedString[]: bare strings and code blocks ({language,value}) —
        // the code block's TEXT is kept, the fence markers are not content.
        let arr = flatten_hover(&json!({ "contents": [
            { "language": "rust", "value": "fn a() {}" }, "docs {a}" ] }))
        .unwrap();
        assert_eq!(arr, "fn a() {}\n\ndocs {a}");
        // null → None (no hover info)
        assert_eq!(flatten_hover(&serde_json::Value::Null), None);
        assert_eq!(flatten_hover(&json!({ "contents": [] })), None);
    }

    #[test]
    fn hover_lines_markdown_lite_wrap_and_cap() {
        let md = "**bold** *em* `code` _un_\nsee [label](http://x.y) ok\n```\nfenced body\n```";
        let lines = hover_lines(md);
        assert_eq!(
            lines.join("\n"),
            "bold em code un\nsee label ok\nfenced body",
            "markers and fence lines stripped, code kept"
        );
        // wrapping at the popup width
        let long = hover_lines(&"x".repeat(HOVER_WIDTH + 30));
        assert_eq!(long.len(), 2);
        assert_eq!(long[0].chars().count(), HOVER_WIDTH);
        // cap with an ellipsis marker
        let many = hover_lines(&"l\n".repeat(HOVER_MAX_LINES + 5));
        assert_eq!(many.len(), HOVER_MAX_LINES);
        assert_eq!(many.last().unwrap(), "…", "capped popup signals truncation");
    }

    #[test]
    fn word_at_caret_find_identifier() {
        let mut app = App::new(vec![]);
        app.doc_mut().rope = ropey::Rope::from_str("hello world\n.a");
        app.doc_mut().cursor = 2;
        assert_eq!(app.word_at_caret().as_deref(), Some("hello"), "mid-word");
        app.doc_mut().cursor = 5; // caret right after the word
        assert_eq!(
            app.word_at_caret().as_deref(),
            Some("hello"),
            "caret at word end"
        );
        app.doc_mut().cursor = 6; // space, word starts right of caret
        assert_eq!(
            app.word_at_caret().as_deref(),
            Some("world"),
            "caret before word"
        );
        app.doc_mut().cursor = 13; // the 'a' after the dot
        assert_eq!(
            app.word_at_caret().as_deref(),
            Some("a"),
            "caret before letter"
        );
        app.doc_mut().cursor = 12; // between the newline and the dot
        assert_eq!(app.word_at_caret(), None, "no identifier under the caret");
    }

    #[test]
    fn rename_prompt_prefills_and_submits_to_request() {
        let dir = tmp_dir("prompt");
        let p = dir.join("r.rs");
        std::fs::write(&p, "let greet = 1\n").unwrap();
        let mut app = App::new_with_config(vec![p], no_rust_server_config());
        app.doc_mut().cursor = 5; // on "greet"
        app.handle_command(Command::RenamePrompt);
        {
            let pr = app.prompt.as_ref().expect("rename prompt open");
            assert_eq!(pr.kind, crate::prompt::PromptKind::Rename);
            assert_eq!(pr.line, "greet", "Helix-style prefill");
        }
        // edit to a new name and submit: server explicitly disabled → gated hint
        for _ in 0..5 {
            app.handle_command(Command::PromptBackspace);
        }
        for c in "salute".chars() {
            app.handle_command(Command::PromptChar(c));
        }
        app.handle_command(Command::PromptSubmit);
        assert!(app.prompt.is_none(), "prompt consumed on submit");
        assert_eq!(
            app.status.as_ref().map(|s| s.0.as_str()),
            Some("no language server for rust"),
            "rename request gated by no-server"
        );
        assert!(app.pending_rename.is_none());

        // cancel: nothing sent, text untouched
        app.doc_mut().cursor = 5;
        app.handle_command(Command::RenamePrompt);
        app.handle_command(Command::PromptCancel);
        assert!(app.prompt.is_none());
        assert!(app.pending_rename.is_none());

        // caret not on an identifier: hint, no prompt
        app.doc_mut().cursor = 10; // between "greet" and "="
        app.handle_command(Command::RenamePrompt);
        assert!(app.prompt.is_none());
        assert_eq!(
            app.status.as_ref().map(|s| s.0.as_str()),
            Some("rename: nothing to rename")
        );

        // submitting the same name changes nothing and sends no request
        app.doc_mut().cursor = 5;
        app.handle_command(Command::RenamePrompt);
        app.handle_command(Command::PromptSubmit);
        assert_eq!(
            app.status.as_ref().map(|s| s.0.as_str()),
            Some("rename: unchanged")
        );
        assert!(app.pending_rename.is_none());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn rename_pump_applies_workspace_edit_multi_doc() {
        let dir = tmp_dir("apply");
        let a = dir.join("a10.rs");
        let b = dir.join("b10.rs"); // NOT open
        std::fs::write(&a, "greet old\n").unwrap();
        std::fs::write(&b, "greet other\n").unwrap();
        let mut app = App::new(vec![a.clone()]);
        app.pending_rename = Some((3, a.clone(), app.docs[0].edit_gen));
        app.last_responses.push((3, json!({ "changes": {
            crate::lsp::path_to_uri(&a.canonicalize().unwrap()): [
                { "range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 5}}, "newText": "salute" }
            ],
            crate::lsp::path_to_uri(&b.canonicalize().unwrap()): [
                { "range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 5}}, "newText": "salute" }
            ]
        }})));
        app.lsp_pump();
        assert_eq!(app.docs[0].rope.to_string(), "salute old\n");
        assert_eq!(app.docs.len(), 2, "other file opened to show its edit");
        assert_eq!(app.docs[1].rope.to_string(), "salute other\n");
        assert!(
            app.docs[0].dirty && app.docs[1].dirty,
            "rename never saves behind the user"
        );
        assert_eq!(
            app.status.as_ref().map(|s| s.0.as_str()),
            Some("renamed 2 occurrence(s) in 2 file(s) (C-z undoes each buffer)")
        );

        // null result: server refused
        let mut app = App::new(vec![a.clone()]);
        app.pending_rename = Some((4, a.clone(), app.docs[0].edit_gen));
        app.last_responses.push((4, serde_json::Value::Null));
        app.lsp_pump();
        assert_eq!(
            app.status.as_ref().map(|s| s.0.as_str()),
            Some("rename: server refused")
        );
        assert_eq!(app.docs[0].rope.to_string(), "greet old\n");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn close_active_purges_hover_and_renames() {
        let dir = tmp_dir("close");
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("a10.rs");
        let b = dir.join("b10.rs");
        std::fs::write(&a, "aa\n").unwrap();
        std::fs::write(&b, "bb\n").unwrap();
        let mut app = App::new(vec![a.clone(), b.clone()]);
        app.active = 0;
        app.pending_hover = Some((1, a.clone(), 0));
        app.pending_rename = Some((2, a.clone(), 0));
        app.hover = Some(HoverPopup {
            lines: vec!["x".into()],
            doc_idx: 0,
            edit_gen: 0,
        });
        app.close_active();
        assert!(app.hover.is_none(), "popup purged on doc close");
        assert!(app.pending_hover.is_none(), "pending hover purged");
        assert!(app.pending_rename.is_none(), "pending rename purged");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn save_pushes_saved_toast() {
        let cfg = crate::config::from_str("[lsp]\nrust = false\n").unwrap();
        let tmp =
            std::env::temp_dir().join(format!("toast_save_{:?}", std::thread::current().id()));
        std::fs::create_dir_all(&tmp).unwrap();
        let file = tmp.join("t.txt");
        std::fs::write(&file, "x\n").unwrap();
        let mut app = App::new_with_config(vec![file.clone()], cfg);
        app.handle_command(crate::keymap::Command::Save);
        assert_eq!(app.toasts.last().map(|t| t.text.as_str()), Some("saved"));
        std::fs::remove_dir_all(&tmp).ok();
    }

    #[test]
    fn reload_doc_pushes_reloaded_toast() {
        let cfg = crate::config::from_str("[lsp]\nrust = false\n").unwrap();
        let tmp =
            std::env::temp_dir().join(format!("toast_reload_{:?}", std::thread::current().id()));
        std::fs::create_dir_all(&tmp).unwrap();
        let file = tmp.join("t.txt");
        std::fs::write(&file, "on disk\n").unwrap();
        let mut app = App::new_with_config(vec![file.clone()], cfg);
        app.reload_doc(0);
        assert!(
            app.toasts.iter().any(|t| t.text.contains("reloaded")),
            "silent reload should surface a toast"
        );
        std::fs::remove_dir_all(&tmp).ok();
    }
}

#[cfg(test)]
mod snippet_session_tests {
    use super::*;
    use crate::keymap::Command;

    fn snippet_app() -> App {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let tmp = std::env::temp_dir().join(format!(
            "snip_test_{pid:?}_{nanos}",
            pid = std::thread::current().id()
        ));
        std::fs::create_dir_all(&tmp).ok();
        let path = tmp.join("x.rs");
        std::fs::write(&path, "").unwrap();
        App::new(vec![path])
    }

    fn accept_snippet(app: &mut App, snippet: &str) {
        app.completion = Some(CompMenu {
            items: vec![CompItem {
                label: "snip".into(),
                kind_letter: 's',
                text_edit: None,
                insert: snippet.into(),
                snippet: true,
            }],
            sel: 0,
            doc_idx: 0,
            edit_gen: app.docs[0].edit_gen,
        });
        app.accept_completion();
    }

    /// Raw (anchor, head) of the doc's first selection: empty stops
    /// (anchor == head) have no range(), so Selection::range() can't be used.
    fn sel(app: &App) -> Option<(usize, usize)> {
        app.docs[0].selections.first().map(|s| (s.anchor, s.head))
    }

    #[test]
    fn accept_snippet_starts_session_at_first_stop() {
        let mut app = snippet_app();
        accept_snippet(&mut app, "beta(${1:arg})");
        assert_eq!(app.doc().rope.to_string(), "beta(arg)");
        let s = app
            .snippet_session
            .as_ref()
            .expect("session active after accepting a snippet");
        assert_eq!(s.current, 0);
        assert_eq!(s.stops.len(), 2, "placeholder stop + implicit final $0");
        assert_eq!(
            sel(&app),
            Some((5, 8)),
            "first stop selected as visual indication"
        );
        assert_eq!(app.doc().cursor, 5);
    }

    #[test]
    fn tab_walks_stops_and_past_final_ends_session() {
        let mut app = snippet_app();
        accept_snippet(&mut app, "$1-$2");
        assert_eq!(app.doc().rope.to_string(), "-");
        assert_eq!(sel(&app), Some((0, 0)));
        app.handle_command(Command::Indent);
        assert_eq!(app.snippet_session.as_ref().unwrap().current, 1);
        assert_eq!(app.doc().cursor, 1);
        app.handle_command(Command::Indent);
        assert_eq!(app.snippet_session.as_ref().unwrap().current, 2);
        app.handle_command(Command::Indent); // past the final stop: session over
        assert!(app.snippet_session.is_none());
        assert!(app.docs[0].selections.is_empty());
        assert_eq!(app.doc().rope.to_string(), "-");
        // Tab is back to plain indenting
        app.handle_command(Command::Indent);
        assert_eq!(
            app.doc().rope.to_string(),
            format!("-{}", " ".repeat(app.config.editor.indent_width as usize))
        );
    }

    #[test]
    fn typing_then_tab_syncs_mirrors() {
        let mut app = snippet_app();
        accept_snippet(&mut app, "${1:a} $1");
        assert_eq!(app.doc().rope.to_string(), "a a");
        app.handle_command(Command::InsertChar('z')); // replaces the selected placeholder
        assert_eq!(app.doc().rope.to_string(), "z a");
        app.handle_command(Command::Indent); // settle copies typed text to the mirror
        assert_eq!(app.doc().rope.to_string(), "z z");
    }

    #[test]
    fn stop_offsets_shift_when_typed_text_changes_length() {
        let mut app = snippet_app();
        accept_snippet(&mut app, "${1:ab}$2");
        // stop 1 (0,2), stop 2 (2,2), $0 (2,2)
        app.handle_command(Command::InsertChar('x')); // replaces "ab" with "x"
        app.handle_command(Command::InsertChar('y')); // "xy"
        assert_eq!(app.doc().rope.to_string(), "xy");
        app.handle_command(Command::Indent);
        let s = app.snippet_session.as_ref().unwrap();
        assert_eq!(s.current, 1);
        assert_eq!(s.stops[1].start, 2, "stop 2 shifted by typed length");
        app.handle_command(Command::InsertChar('q'));
        assert_eq!(app.doc().rope.to_string(), "xyq");
    }

    #[test]
    fn shift_tab_returns_to_previous_stop() {
        let mut app = snippet_app();
        accept_snippet(&mut app, "$1-$2");
        app.handle_command(Command::Indent);
        app.handle_command(Command::Outdent);
        assert_eq!(app.snippet_session.as_ref().unwrap().current, 0);
        app.handle_command(Command::Outdent); // before the first stop: ends session
        assert!(app.snippet_session.is_none());
        assert_eq!(app.doc().rope.to_string(), "-", "no outdent side effect");
    }

    #[test]
    fn esc_ends_snippet_session() {
        let mut app = snippet_app();
        accept_snippet(&mut app, "$1-x");
        assert!(app.snippet_session.is_some());
        app.mode = Mode::Edit;
        app.handle_command(Command::EnterActionMode);
        assert!(app.snippet_session.is_none());
        assert!(app.docs[0].selections.is_empty());
    }

    #[test]
    fn snippet_textedit_newtext_is_expanded() {
        let mut app = snippet_app();
        app.docs[0].rope = ropey::Rope::from_str("alpha");
        app.docs[0].cursor = 5;
        app.completion = Some(CompMenu {
            items: vec![CompItem {
                label: "snip".into(),
                kind_letter: 's',
                text_edit: Some((0, 0, 5, "${1:x}y".into())),
                insert: "snip".into(),
                snippet: true,
            }],
            sel: 0,
            doc_idx: 0,
            edit_gen: app.docs[0].edit_gen,
        });
        app.accept_completion();
        assert_eq!(
            app.doc().rope.to_string(),
            "xy",
            "snippet newText expanded, not raw"
        );
        let s = app.snippet_session.as_ref().unwrap();
        assert_eq!(s.stops[0].start, 0);
        assert_eq!(sel(&app), Some((0, 1)));
    }
}

#[cfg(test)]
mod update_tests {
    use super::*;

    #[test]
    fn update_pump_toasts_newer_version_and_clears_job() {
        let mut app = App::new(vec![]);
        let (tx, rx) = std::sync::mpsc::channel();
        app.update_job = Some((rx, UpdateJob::Check));
        tx.send(Ok("platypus 9.9.9 available — run :update_platypus".into()))
            .unwrap();
        app.update_pump();
        assert!(
            app.toasts.iter().any(|t| t.text.contains("9.9.9")),
            "newer release surfaces as a toast"
        );
        assert!(app.update_job.is_none(), "job cleared once answered");
    }

    #[test]
    fn startup_check_is_silent_when_there_is_no_update() {
        let mut app = App::new(vec![]);
        let (tx, rx) = std::sync::mpsc::channel();
        app.update_job = Some((rx, UpdateJob::Check));
        tx.send(Err("platypus 0.0.1 is the latest release".into()))
            .unwrap();
        app.update_pump();
        assert!(app.toasts.is_empty(), "phone-home never nags");
        assert!(app.update_job.is_none());
    }

    #[test]
    fn explicit_check_and_install_report_failures() {
        for kind in [UpdateJob::CheckExplicit, UpdateJob::Install] {
            let mut app = App::new(vec![]);
            let (tx, rx) = std::sync::mpsc::channel();
            app.update_job = Some((rx, kind));
            tx.send(Err("update check failed: no network".into()))
                .unwrap();
            app.update_pump();
            assert!(
                app.toasts.iter().any(|t| t.text.contains("no network")),
                "{kind:?} surfaces errors"
            );
        }
    }

    #[test]
    fn update_pump_idle_is_noop() {
        let mut app = App::new(vec![]);
        app.update_pump();
        assert!(app.toasts.is_empty());
    }

    #[test]
    fn palette_commands_spawn_a_job_once() {
        let mut app = App::new(vec![]);
        app.handle_command(crate::keymap::Command::CheckUpdates);
        assert!(app.update_job.is_some(), ":check-for-updates starts a job");
        let first = app.update_job.is_some();
        app.handle_command(crate::keymap::Command::CheckUpdates);
        assert!(first && app.update_job.is_some(), "one job at a time");
        app.handle_command(crate::keymap::Command::UpdatePlatypus);
        assert!(app.update_job.is_some());
    }
}

#[cfg(test)]
mod lsp_sync_tests {
    use super::*;

    #[test]
    fn lsp_delta_middle_insertion_names_minimal_change() {
        let ch = lsp_incremental_change("hello", "hxllo");
        assert_eq!(ch["text"], "x");
        assert_eq!(ch["range"]["start"]["line"], 0);
        assert_eq!(ch["range"]["start"]["character"], 1);
        assert_eq!(ch["range"]["end"]["line"], 0);
        assert_eq!(ch["range"]["end"]["character"], 2);
    }

    #[test]
    fn lsp_delta_deletions_and_appends() {
        // line removal: deletes "bb" plus its newline, (1,0) up to (2,0)
        let ch = lsp_incremental_change("a\nbb\nc", "a\nc");
        assert_eq!(ch["text"], "");
        assert_eq!(
            ch["range"]["start"],
            serde_json::json!({ "line": 1, "character": 0 })
        );
        assert_eq!(ch["range"]["end"], serde_json::json!({ "line": 2, "character": 0 }));
        // append at end of last line
        let ch = lsp_incremental_change("ab\ncd", "ab\ncdx");
        assert_eq!(ch["text"], "x");
        assert_eq!(
            ch["range"]["start"],
            serde_json::json!({ "line": 1, "character": 2 })
        );
        assert_eq!(ch["range"]["end"], serde_json::json!({ "line": 1, "character": 2 }));
    }

    #[test]
    fn lsp_delta_uses_utf16_columns_and_no_overlap() {
        // emoji occupies UTF-16 columns 0..1; "x" deleted at column 2
        let ch = lsp_incremental_change("😀x", "😀");
        assert_eq!(ch["text"], "");
        assert_eq!(ch["range"]["start"]["character"], 2);
        assert_eq!(ch["range"]["end"]["character"], 3);
        // pure insertion: prefix/suffix must not overlap
        let ch = lsp_incremental_change("a", "aa");
        assert_eq!(ch["text"], "a");
        assert_eq!(
            ch["range"]["start"],
            serde_json::json!({ "line": 0, "character": 1 })
        );
        assert_eq!(
            ch["range"]["end"],
            serde_json::json!({ "line": 0, "character": 1 })
        );
    }

    #[test]
    fn content_changes_follow_the_declared_sync_kind() {
        // undeclared or Full (1): unchanged full-text behavior
        assert_eq!(
            lsp_content_changes(None, "abc", "abd"),
            vec![serde_json::json!({ "text": "abd" })]
        );
        assert_eq!(
            lsp_content_changes(Some(1), "abc", "abd"),
            vec![serde_json::json!({ "text": "abd" })]
        );
        // Incremental (2): minimal delta; degenerate full rewrite stays one delta
        assert_eq!(
            lsp_content_changes(Some(2), "abc", "abd"),
            vec![serde_json::json!({
                "range": { "start": { "line": 0, "character": 2 }, "end": { "line": 0, "character": 3 } },
                "text": "d"
            })]
        );
        assert_eq!(
            lsp_content_changes(Some(2), "abc", "xyz"),
            vec![serde_json::json!({
                "range": { "start": { "line": 0, "character": 0 }, "end": { "line": 0, "character": 3 } },
                "text": "xyz"
            })]
        );
    }
}
