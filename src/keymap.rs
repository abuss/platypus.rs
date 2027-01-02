use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::collections::HashMap;

use crate::app::Mode;

/// Platform-specific default keybindings. Returns a HashMap of the most
/// commonly-used commands remapped to native platform conventions.
///
/// - macOS: Uses Cmd (Ctrl in the keymap) for universal commands
/// - Linux/Windows: Uses Ctrl as-is (current behavior)
///
/// User config always merges on top and wins.
pub fn default_keymap_for_platform() -> KeyMap {
    #[cfg(target_os = "macos")]
    {
        let mut m = HashMap::new();
        // macOS: Provide BOTH Super (Cmd in kitty protocol) AND Ctrl bindings.
        //
        // On kitty-protocol terminals (kitty, WezTerm, iTerm2, Alacritty, foot):
        // - Cmd-keys arrive as SUPER modifier (with REPORT_ALL_KEYS_AS_ESCAPE_CODES enabled)
        // - Ctrl-keys also work (common keys like Ctrl-S always arrive)
        //
        // On standard terminals (Terminal.app, etc.):
        // - Cmd-keys don't reach the app (OS/terminal intercept them)
        // - Ctrl-keys work and provide the fallback
        //
        // We provide BOTH so that:
        // 1. macOS users get Cmd-key support on kitty-protocol terminals
        // 2. Fallback to Ctrl-* works on all terminals
        // 3. Palette hints render correctly (based on Ctrl-* defaults)

        // Primary: Super/Cmd bindings (for kitty-protocol terminals)
        m.insert(
            (KeyCode::Char('s'), KeyModifiers::SUPER),
            Some(Command::Save),
        );
        m.insert(
            (KeyCode::Char('n'), KeyModifiers::SUPER),
            Some(Command::NewBuffer),
        );
        m.insert(
            (KeyCode::Char('q'), KeyModifiers::SUPER),
            Some(Command::Quit),
        );
        m.insert(
            (KeyCode::Char('z'), KeyModifiers::SUPER),
            Some(Command::Undo),
        );
        m.insert(
            (
                KeyCode::Char('z'),
                KeyModifiers::SUPER | KeyModifiers::SHIFT,
            ),
            Some(Command::Redo),
        );
        m.insert(
            (KeyCode::Char('c'), KeyModifiers::SUPER),
            Some(Command::Yank),
        );
        m.insert(
            (KeyCode::Char('x'), KeyModifiers::SUPER),
            Some(Command::DeleteSelection),
        );
        m.insert(
            (KeyCode::Char('v'), KeyModifiers::SUPER),
            Some(Command::Paste),
        );
        m.insert(
            (KeyCode::Char('f'), KeyModifiers::SUPER),
            Some(Command::Find),
        );
        m.insert(
            (
                KeyCode::Char('f'),
                KeyModifiers::SUPER | KeyModifiers::SHIFT,
            ),
            Some(Command::GlobalSearch),
        );
        m.insert(
            (KeyCode::Char('p'), KeyModifiers::SUPER),
            Some(Command::OpenSidebarPicker),
        );
        m.insert(
            (KeyCode::Char('t'), KeyModifiers::SUPER),
            Some(Command::CommandPalette),
        );
        m.insert(
            (KeyCode::Char('b'), KeyModifiers::SUPER),
            Some(Command::OpenSidebarTree),
        );
        m.insert(
            (KeyCode::Char('j'), KeyModifiers::SUPER),
            Some(Command::ToggleTerminal),
        );
        m.insert(
            (KeyCode::Char('}'), KeyModifiers::SUPER),
            Some(Command::NextBuffer),
        );
        m.insert(
            (KeyCode::Char('{'), KeyModifiers::SUPER),
            Some(Command::PrevBuffer),
        );
        m.insert(
            (KeyCode::Char(' '), KeyModifiers::SUPER),
            Some(Command::Completion),
        );
        m.insert(
            (KeyCode::Char('d'), KeyModifiers::SUPER),
            Some(Command::GotoDef),
        );
        m.insert(
            (KeyCode::Char('.'), KeyModifiers::SUPER),
            Some(Command::CodeAction),
        );
        m.insert(
            (KeyCode::Char('g'), KeyModifiers::SUPER),
            Some(Command::GotoPrefix),
        );

        // Fallback: Ctrl bindings (for standard terminals + universal support)
        m.insert(
            (KeyCode::Char('s'), KeyModifiers::CONTROL),
            Some(Command::Save),
        );
        m.insert(
            (KeyCode::Char('n'), KeyModifiers::CONTROL),
            Some(Command::NewBuffer),
        );
        m.insert(
            (KeyCode::Char('q'), KeyModifiers::CONTROL),
            Some(Command::Quit),
        );
        m.insert(
            (KeyCode::Char('z'), KeyModifiers::CONTROL),
            Some(Command::Undo),
        );
        m.insert(
            (
                KeyCode::Char('z'),
                KeyModifiers::CONTROL | KeyModifiers::SHIFT,
            ),
            Some(Command::Redo),
        );
        m.insert(
            (KeyCode::Char('c'), KeyModifiers::CONTROL),
            Some(Command::Yank),
        );
        m.insert(
            (KeyCode::Char('x'), KeyModifiers::CONTROL),
            Some(Command::DeleteSelection),
        );
        m.insert(
            (KeyCode::Char('v'), KeyModifiers::CONTROL),
            Some(Command::Paste),
        );
        m.insert(
            (KeyCode::Char('f'), KeyModifiers::CONTROL),
            Some(Command::Find),
        );
        m.insert(
            (
                KeyCode::Char('f'),
                KeyModifiers::CONTROL | KeyModifiers::SHIFT,
            ),
            Some(Command::GlobalSearch),
        );
        m.insert(
            (KeyCode::Char('p'), KeyModifiers::CONTROL),
            Some(Command::OpenSidebarPicker),
        );
        m.insert(
            (KeyCode::Char('t'), KeyModifiers::CONTROL),
            Some(Command::CommandPalette),
        );
        m.insert(
            (KeyCode::Char('b'), KeyModifiers::CONTROL),
            Some(Command::OpenSidebarTree),
        );
        m.insert(
            (KeyCode::Char('j'), KeyModifiers::CONTROL),
            Some(Command::ToggleTerminal),
        );
        m.insert(
            (KeyCode::Char('}'), KeyModifiers::CONTROL),
            Some(Command::NextBuffer),
        );
        m.insert(
            (KeyCode::Char('{'), KeyModifiers::CONTROL),
            Some(Command::PrevBuffer),
        );
        m.insert(
            (KeyCode::Char(' '), KeyModifiers::CONTROL),
            Some(Command::Completion),
        );
        m.insert(
            (KeyCode::Char('d'), KeyModifiers::CONTROL),
            Some(Command::GotoDef),
        );
        m.insert(
            (KeyCode::Char('.'), KeyModifiers::CONTROL),
            Some(Command::CodeAction),
        );
        m.insert(
            (KeyCode::Char('o'), KeyModifiers::CONTROL),
            Some(Command::Suspend),
        );
        m.insert(
            (KeyCode::Char('s'), KeyModifiers::ALT),
            Some(Command::FileSymbols),
        );
        m.insert(
            (KeyCode::Char('s'), KeyModifiers::ALT | KeyModifiers::SHIFT),
            Some(Command::WorkspaceSymbols),
        );
        m.insert(
            (KeyCode::Char('g'), KeyModifiers::CONTROL),
            Some(Command::GotoPrefix),
        );

        m
    }

    #[cfg(not(target_os = "macos"))]
    {
        // Linux/Windows: use defaults (empty map; lookup() has built-in Ctrl-* defaults)
        HashMap::new()
    }
}

pub type KeySpec = (KeyCode, KeyModifiers);
pub type KeyMap = HashMap<KeySpec, Option<Command>>;

/// Normalize a key code and modifiers into canonical form.
///
/// Rules:
/// - For CONTROL (without ALT) + ASCII letter: lowercase letter, drop SHIFT
/// - For SHIFT only: use the unshifted base glyph and keep SHIFT
/// - For bare uppercase ASCII letter: lowercase letter, add SHIFT
/// - Otherwise: as-is
fn normalize(code: KeyCode, mods: KeyModifiers) -> KeySpec {
    match code {
        KeyCode::Char(c)
            if c.is_ascii_alphabetic()
                && mods.contains(KeyModifiers::CONTROL)
                && !mods.contains(KeyModifiers::ALT) =>
        {
            // Ctrl+letter: always lowercase, drop SHIFT
            (KeyCode::Char(c.to_ascii_lowercase()), KeyModifiers::CONTROL)
        }
        KeyCode::Char(c) if mods == KeyModifiers::SHIFT => {
            // User keymaps are written with the physical base key: S-9, not S-(.
            (KeyCode::Char(unshifted_char(c)), KeyModifiers::SHIFT)
        }
        KeyCode::Char(c) if c.is_ascii_uppercase() && mods == KeyModifiers::NONE => {
            // Bare uppercase (Caps Lock spellings): lowercase, add SHIFT
            (KeyCode::Char(c.to_ascii_lowercase()), KeyModifiers::SHIFT)
        }
        _ => (code, mods),
    }
}

/// Apply the US-QWERTY Shift mapping to a base key event. Crossterm can report
/// Shift-9 as Char('9')+SHIFT (kitty-style key events), not as Char('('), so
/// text insertion has to derive the shifted glyph itself.
pub(crate) fn shifted_char(c: char) -> char {
    match c {
        'a'..='z' => c.to_ascii_uppercase(),
        '1' => '!',
        '2' => '@',
        '3' => '#',
        '4' => '$',
        '5' => '%',
        '6' => '^',
        '7' => '&',
        '8' => '*',
        '9' => '(',
        '0' => ')',
        '-' => '_',
        '=' => '+',
        '[' => '{',
        ']' => '}',
        '\\' => '|',
        ';' => ':',
        '\'' => '"',
        ',' => '<',
        '.' => '>',
        '/' => '?',
        '`' => '~',
        _ => c,
    }
}

/// Inverse of [`shifted_char`] for user-keymap canonicalization: physical
/// Shift-key bindings are written as `S-9`, even when the terminal reports the
/// already-shifted glyph `(`.
fn unshifted_char(c: char) -> char {
    match c {
        'A'..='Z' => c.to_ascii_lowercase(),
        '!' => '1',
        '@' => '2',
        '#' => '3',
        '$' => '4',
        '%' => '5',
        '^' => '6',
        '&' => '7',
        '*' => '8',
        '(' => '9',
        ')' => '0',
        '_' => '-',
        '+' => '=',
        '{' => '[',
        '}' => ']',
        '|' => '\\',
        ':' => ';',
        '"' => '\'',
        '<' => ',',
        '>' => '.',
        '?' => '/',
        '~' => '`',
        _ => c,
    }
}

/// Typed character for text input, deriving the shifted glyph when the terminal
/// reports the unshifted base key plus SHIFT.
pub(crate) fn typed_char(code: KeyCode, mods: KeyModifiers) -> Option<char> {
    if mods.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER) {
        return None;
    }
    match code {
        KeyCode::Char(c) if !c.is_control() => Some(if mods.contains(KeyModifiers::SHIFT) {
            shifted_char(c)
        } else {
            c
        }),
        _ => None,
    }
}

/// Key code for command lookup, deriving the shifted glyph for SHIFT-only events.
pub(crate) fn shifted_code(code: KeyCode, mods: KeyModifiers) -> KeyCode {
    if mods.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER) {
        return code;
    }
    match code {
        KeyCode::Char(c) if mods.contains(KeyModifiers::SHIFT) => KeyCode::Char(shifted_char(c)),
        _ => code,
    }
}

pub fn canonical(key: &KeyEvent) -> KeySpec {
    normalize(key.code, key.modifiers)
}

pub fn parse_key_spec(spec: &str) -> Result<KeySpec, String> {
    if spec.is_empty() {
        return Err(format!("empty spec"));
    }

    let mut mods = KeyModifiers::NONE;
    let mut rest = spec;

    // Parse modifier prefixes
    loop {
        if rest.starts_with("C-") {
            mods |= KeyModifiers::CONTROL;
            rest = &rest[2..];
        } else if rest.starts_with("A-") {
            mods |= KeyModifiers::ALT;
            rest = &rest[2..];
        } else if rest.starts_with("S-") {
            mods |= KeyModifiers::SHIFT;
            rest = &rest[2..];
        } else {
            break;
        }
    }

    if rest.is_empty() {
        return Err(format!("incomplete spec: {spec}"));
    }

    // Parse the base key
    let code = if rest.len() == 1 {
        // Single character: keep case as-is for normalization
        let c = rest.chars().next().unwrap();
        if c.is_ascii() {
            KeyCode::Char(c)
        } else {
            return Err(format!("invalid base key in spec: {spec}"));
        }
    } else {
        // Named token: match case-insensitively
        match rest.to_ascii_lowercase().as_str() {
            "space" => KeyCode::Char(' '),
            "enter" => KeyCode::Enter,
            "tab" => KeyCode::Tab,
            "esc" => KeyCode::Esc,
            "backspace" => KeyCode::Backspace,
            "delete" => KeyCode::Delete,
            "up" => KeyCode::Up,
            "down" => KeyCode::Down,
            "left" => KeyCode::Left,
            "right" => KeyCode::Right,
            "home" => KeyCode::Home,
            "end" => KeyCode::End,
            "pageup" => KeyCode::PageUp,
            "pagedown" => KeyCode::PageDown,
            _ => return Err(format!("invalid base key in spec: {spec}")),
        }
    };

    Ok(normalize(code, mods))
}

pub fn spec_label(code: KeyCode, mods: KeyModifiers) -> String {
    let mut label = String::new();

    if mods.contains(KeyModifiers::CONTROL) {
        label.push_str("C-");
    }
    if mods.contains(KeyModifiers::ALT) {
        label.push_str("A-");
    }
    if mods.contains(KeyModifiers::SHIFT) {
        label.push_str("S-");
    }

    match code {
        KeyCode::Char(' ') => label.push_str("Space"),
        KeyCode::Char(c) => label.push(c),
        KeyCode::Enter => label.push_str("Enter"),
        KeyCode::Tab => label.push_str("Tab"),
        KeyCode::Esc => label.push_str("Esc"),
        KeyCode::Backspace => label.push_str("Backspace"),
        KeyCode::Delete => label.push_str("Delete"),
        KeyCode::Up => label.push_str("Up"),
        KeyCode::Down => label.push_str("Down"),
        KeyCode::Left => label.push_str("Left"),
        KeyCode::Right => label.push_str("Right"),
        KeyCode::Home => label.push_str("Home"),
        KeyCode::End => label.push_str("End"),
        KeyCode::PageUp => label.push_str("PageUp"),
        KeyCode::PageDown => label.push_str("PageDown"),
        KeyCode::BackTab => label.push_str("S-Tab"),
        _ => label.push_str("?"),
    }

    label
}

pub fn key_hint(
    cmd: Command,
    user_keys: &KeyMap,
    default_hint: Option<&'static str>,
) -> Option<String> {
    // Find the first user binding for this command (deterministic via lexicographic sort)
    let mut found: Option<String> = None;
    for (spec, opt_c) in user_keys.iter() {
        if let Some(c) = opt_c {
            if *c == cmd {
                let label = spec_label(spec.0, spec.1);
                if found.is_none() || label < *found.as_ref().unwrap() {
                    found = Some(label);
                }
            }
        }
    }

    if found.is_some() {
        return found;
    }

    // Fall back to default hint
    default_hint.map(|s| s.to_string())
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Select {
    Move,
    Extend,
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Motion {
    Left,
    Right,
    Up,
    Down,
    PageUp,
    PageDown,
    WordForward,
    WordBackward,
    BufferStart,
    BufferEnd,
    LineStart,
    LineEnd,
}

/// Two-step key capture state (f/F target char, Alt+- object char, g prefix for goto).
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Pending {
    JumpForward,
    JumpBackward,
    Object,
    GotoPrefix,
    MarkSet,
    MarkJump,
}

#[derive(Debug, Clone, Copy)]
pub struct PaletteItem {
    pub cmd: Command,
    pub name: &'static str,
    pub desc: &'static str,
    pub default_hint: Option<&'static str>,
}

pub const PALETTE_ITEMS: &[PaletteItem] = &[
    PaletteItem {
        cmd: Command::Save,
        name: "save",
        desc: "save current buffer",
        default_hint: Some("C-s"),
    },
    PaletteItem {
        cmd: Command::SaveAsPrompt,
        name: "save_as",
        desc: "save with a new file name",
        default_hint: None,
    },
    PaletteItem {
        cmd: Command::NewBuffer,
        name: "new_buffer",
        desc: "add a new empty buffer",
        default_hint: Some("C-n"),
    },
    PaletteItem {
        cmd: Command::CloseBuffer,
        name: "close_buffer",
        desc: "close active buffer",
        default_hint: None,
    },
    PaletteItem {
        cmd: Command::NextBuffer,
        name: "next_buffer",
        desc: "switch to next buffer",
        default_hint: Some("A-l"),
    },
    PaletteItem {
        cmd: Command::PrevBuffer,
        name: "prev_buffer",
        desc: "switch to previous buffer",
        default_hint: Some("A-h"),
    },
    PaletteItem {
        cmd: Command::Undo,
        name: "undo",
        desc: "undo last edit",
        default_hint: Some("C-z"),
    },
    PaletteItem {
        cmd: Command::Redo,
        name: "redo",
        desc: "redo last undone edit",
        default_hint: Some("C-y"),
    },
    PaletteItem {
        cmd: Command::Find,
        name: "find",
        desc: "search (regex, live preview)",
        default_hint: Some("C-f"),
    },
    PaletteItem {
        cmd: Command::OpenSidebarPicker,
        name: "open_file",
        desc: "fuzzy file picker",
        default_hint: Some("C-p"),
    },
    PaletteItem {
        cmd: Command::OpenSidebarTree,
        name: "file_tree",
        desc: "browse project files",
        default_hint: Some("C-b"),
    },
    PaletteItem {
        cmd: Command::GlobalSearch,
        name: "global_search",
        desc: "search project (rg)",
        default_hint: Some("A-f"),
    },
    PaletteItem {
        cmd: Command::MarkdownPreview,
        name: "markdown_preview",
        desc: "preview markdown",
        default_hint: None,
    },
    PaletteItem {
        cmd: Command::FormatDocument,
        name: "format_document",
        desc: "format buffer via configured formatter or language server",
        default_hint: None,
    },
    PaletteItem {
        cmd: Command::ToggleLineComment,
        name: "toggle_line_comment",
        desc: "toggle line comment for current line/selection",
        default_hint: Some("C-/"),
    },
    PaletteItem {
        cmd: Command::MoveLineUp,
        name: "move_line_up",
        desc: "move current line/selection up",
        default_hint: Some("A-Up"),
    },
    PaletteItem {
        cmd: Command::MoveLineDown,
        name: "move_line_down",
        desc: "move current line/selection down",
        default_hint: Some("A-Down"),
    },
    PaletteItem {
        cmd: Command::RecentFiles,
        name: "recent_files",
        desc: "open a recently opened file",
        default_hint: None,
    },
    PaletteItem {
        cmd: Command::CheckUpdates,
        name: "check_for_updates",
        desc: "check GitHub for a newer platypus release",
        default_hint: None,
    },
    PaletteItem {
        cmd: Command::UpdatePlatypus,
        name: "update_platypus",
        desc: "download, verify and install the latest platypus release",
        default_hint: None,
    },
    PaletteItem {
        cmd: Command::CodeAction,
        name: "code_action",
        desc: "apply a code action from the language server",
        default_hint: Some("C-."),
    },
    PaletteItem {
        cmd: Command::FileSymbols,
        name: "file_symbols",
        desc: "show symbols in current file (LSP)",
        default_hint: Some("A-s"),
    },
    PaletteItem {
        cmd: Command::WorkspaceSymbols,
        name: "workspace_symbols",
        desc: "search symbols across workspace (LSP)",
        default_hint: Some("A-S-s"),
    },
    PaletteItem {
        cmd: Command::Hover,
        name: "hover",
        desc: "show docs for the symbol at the caret (LSP)",
        default_hint: Some("C-k"),
    },
    PaletteItem {
        cmd: Command::RenamePrompt,
        name: "rename",
        desc: "rename the symbol at the caret (LSP)",
        default_hint: Some("r"),
    },
    PaletteItem {
        cmd: Command::ToggleTerminal,
        name: "toggle_terminal",
        desc: "show/hide terminal pane",
        default_hint: Some("C-j"),
    },
    PaletteItem {
        cmd: Command::OpenLazygit,
        name: "lazygit",
        desc: "open lazygit git UI overlay",
        default_hint: Some("C-g g"),
    },
    PaletteItem {
        cmd: Command::GotoDef,
        name: "goto_definition",
        desc: "jump to definition (LSP)",
        default_hint: Some("C-]"),
    },
    PaletteItem {
        cmd: Command::JumpBack,
        name: "jump_back",
        desc: "jump back in nav stack",
        default_hint: None,
    },
    PaletteItem {
        cmd: Command::OpenDiagnostics,
        name: "diagnostics",
        desc: "list LSP diagnostics for the current buffer",
        default_hint: None,
    },
    PaletteItem {
        cmd: Command::NextDiagnostic,
        name: "next_diagnostic",
        desc: "next LSP diagnostic",
        default_hint: Some("]"),
    },
    PaletteItem {
        cmd: Command::PrevDiagnostic,
        name: "prev_diagnostic",
        desc: "previous LSP diagnostic",
        default_hint: Some("["),
    },
    PaletteItem {
        cmd: Command::RefreshSyntax,
        name: "refresh_syntax",
        desc: "reparse tree-sitter for the current buffer",
        default_hint: None,
    },
    PaletteItem {
        cmd: Command::RestartLsp,
        name: "restart_lsp",
        desc: "restart the LSP server for the current file's language",
        default_hint: None,
    },
    PaletteItem {
        cmd: Command::LspStatus,
        name: "lsp_status",
        desc: "show LSP server state + install hints per language",
        default_hint: None,
    },
    PaletteItem {
        cmd: Command::Yank,
        name: "yank",
        desc: "copy selection (or line)",
        default_hint: Some("C-c"),
    },
    PaletteItem {
        cmd: Command::Paste,
        name: "paste",
        desc: "paste at cursor",
        default_hint: Some("C-v"),
    },
    PaletteItem {
        cmd: Command::CommandPrefix,
        name: "command_mode",
        desc: "colon commands (:q :w :wq)",
        default_hint: Some(":"),
    },
    PaletteItem {
        cmd: Command::Suspend,
        name: "suspend",
        desc: "suspend editor (fg to resume)",
        default_hint: None,
    },
    PaletteItem {
        cmd: Command::Quit,
        name: "quit",
        desc: "exit (prompts to save if dirty)",
        default_hint: Some("C-q"),
    },
    PaletteItem {
        cmd: Command::MatchBracket,
        name: "match_bracket",
        desc: "jump to the matching bracket",
        default_hint: Some("%"),
    },
    PaletteItem {
        cmd: Command::SplitToggle,
        name: "split_toggle",
        desc: "split the view / close the split",
        default_hint: Some("v"),
    },
    PaletteItem {
        cmd: Command::SplitFocus,
        name: "split_focus",
        desc: "focus the other split pane",
        default_hint: Some("A-w"),
    },
    PaletteItem {
        cmd: Command::SplitRotate,
        name: "split_rotate",
        desc: "flip split direction (side-by-side / stacked)",
        default_hint: Some("A-v"),
    },
    PaletteItem {
        cmd: Command::SplitClose,
        name: "split_close",
        desc: "close the split",
        default_hint: None,
    },
    PaletteItem {
        cmd: Command::Help,
        name: "help",
        desc: "show context-sensitive keybindings",
        default_hint: Some("?"),
    },
];

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Command {
    // edit-mode editing
    InsertChar(char),
    InsertNewline,
    Indent,
    Outdent,
    Backspace,
    Delete,
    // motions
    Move(Motion, Select),
    // mode switching
    EnterActionMode,
    EnterEditMode,
    // selection (Task 5)
    BeginSelectChar,
    SelectLine,
    ExpandLine,
    // motions with capture (Task 6)
    JumpCharCapture {
        backward: bool,
    },
    JumpToChar {
        ch: char,
        backward: bool,
    },
    ObjectPrefix,
    SelectObject(char),
    // marks (#14): m <label> sets, ' <label> jumps
    MarkCapture {
        set: bool,
    },
    SetMark(char),
    JumpMark(char),
    // split views (#16)
    SplitToggle,
    SplitFocus,
    SplitRotate,
    SplitClose,
    ResizeSplit(i16),
    MatchBracket,
    // selection ops (Task 7); DeleteSelection to avoid clash with Delete key
    Yank,
    PasteAfter,
    PasteBefore,
    /// CUA paste (Ctrl-V): char register lands at the caret; line register below
    Paste,
    DeleteSelection,
    Change,
    // find (Task 8)
    FindNext,
    FindPrev,
    // prompt routing (Task 8)
    PromptChar(char),
    PromptBackspace,
    PromptHistoryUp,
    PromptHistoryDown,
    PromptSubmit,
    PromptCancel,
    PromptCycle,
    CommandPrefix,
    // global
    Save,
    Undo,
    Redo,
    // refresh commands: palette-only by default, bindable via [keys] remaps
    RefreshSyntax,
    RestartLsp,
    LspStatus,
    Find,
    CloseBuffer,
    NextBuffer,
    PrevBuffer,
    Quit,
    Suspend,
    Nop,
    CommandPalette,
    Help,
    SaveAsPrompt,
    NewBuffer,
    // sidebar (Phase 1)
    OpenSidebarTree,
    OpenSidebarPicker,
    /// Global workspace search via `rg` (#15): results sidebar streaming hits.
    GlobalSearch,
    /// Markdown preview (issue #2, native #109): :preview / palette.
    MarkdownPreview,
    FormatDocument,
    SidebarMove(Motion),
    SidebarExpand,
    SidebarToggleExpand,
    SidebarSetRoot,
    SidebarCollapseOrParent,
    SidebarRefresh,
    SidebarInput(char),
    SidebarBackspace,
    SidebarSubmit,
    SidebarCancel,
    ResizeSidebar(i16),
    /// LSP diagnostic navigation (Task 5)
    PrevDiagnostic,
    NextDiagnostic,
    /// Open the current-buffer LSP diagnostics sidebar (issue #10 slice).
    OpenDiagnostics,
    /// LSP completion trigger (Task 6-lsp)
    Completion,
    /// LSP goto-definition (Task 7)
    GotoDef,
    /// Jump back in navigation stack (Task 7)
    JumpBack,
    /// Open a code action picker for the cursor/selection (LSP).
    CodeAction,
    /// Show LSP docs for the symbol at the caret (issue #10).
    Hover,
    /// Open the prefilled rename prompt for the symbol at the caret (issue #10).
    RenamePrompt,
    /// Recent-files picker (issue #37).
    RecentFiles,
    /// Enter goto-prefix mode (action 'g'): next key d=GotoDef, o=JumpBack
    GotoPrefix,
    /// Toggle embedded terminal pane open/closed
    ToggleTerminal,
    /// Open the lazygit full-screen overlay (issue #53): Ctrl-G g, palette, :git
    OpenLazygit,
    /// Resize embedded terminal pane by delta rows (clamped in handle_command)
    ResizeTerminal(i8),
    /// File symbols sidebar (Ctrl-O)
    FileSymbols,
    /// Workspace symbols sidebar (Shift-Ctrl-O)
    WorkspaceSymbols,
    /// Toggle line comment on current line or selection (Ctrl-/)
    ToggleLineComment,
    /// Move current line/selection up one line (Alt-Up)
    MoveLineUp,
    /// Move current line/selection down one line (Alt-Down)
    MoveLineDown,
    /// Query GitHub releases once for a newer platypus (issue #107)
    CheckUpdates,
    /// Download, checksum-verify and install the latest release (#107)
    UpdatePlatypus,
}

/// Overlay lookup: pending capture FIRST, then user keymap, then builtin lookup.
/// `Some(cmd)` in the overlay wins; `None` value in the overlay → `Command::Nop` (unbound).
/// Falls back to `lookup` when the key is not in the overlay.
pub fn lookup_with(
    keys: &KeyMap,
    mode: Mode,
    pending: Option<Pending>,
    key: &KeyEvent,
) -> Option<Command> {
    // Pending capture always wins — don't let an overlay binding intercept it.
    if pending.is_some() {
        return lookup(mode, pending, key);
    }
    match keys.get(&canonical(key)) {
        Some(Some(c)) => Some(*c),
        Some(None) => Some(Command::Nop),
        None => lookup(mode, pending, key),
    }
}

/// Human-readable spelling of a key chord, e.g. "Ctrl-Shift-F". For the
/// control bytes that legacy terminals report as a digit (0x1c/0x1d/0x1e →
/// Ctrl-4/5/6), the readable form names the intended chord instead of the
/// accidental digit, so the key_debug echo tells the user what they pressed
/// rather than what their terminal misreported.
pub fn describe_key(key: &KeyEvent) -> String {
    use KeyCode::*;
    let mut out = String::new();
    let mods = key.modifiers;
    if mods.contains(KeyModifiers::CONTROL) {
        out.push_str("Ctrl-");
    }
    if mods.contains(KeyModifiers::ALT) {
        out.push_str("Alt-");
    }
    if mods.contains(KeyModifiers::SUPER) {
        out.push_str("Super-");
    }
    if mods.contains(KeyModifiers::SHIFT) {
        out.push_str("Shift-");
    }
    match key.code {
        Char(' ') => out.push_str("Space"),
        Char(c) => {
            out.push(c.to_ascii_uppercase());
            // Legacy terminals report control bytes 0x1c/0x1d/0x1e as digit
            // chords; name the real spelling so key_debug is self-explanatory.
            if mods == KeyModifiers::CONTROL
                && let Some(paren) = legacy_ctrl_paren(c)
            {
                out.push_str(paren);
            }
        }
        Enter => out.push_str("Enter"),
        Tab => out.push_str("Tab"),
        BackTab => out.push_str("BackTab"),
        Backspace => out.push_str("Backspace"),
        Delete => out.push_str("Delete"),
        Insert => out.push_str("Insert"),
        Left => out.push_str("Left"),
        Right => out.push_str("Right"),
        Up => out.push_str("Up"),
        Down => out.push_str("Down"),
        Home => out.push_str("Home"),
        End => out.push_str("End"),
        PageUp => out.push_str("PageUp"),
        PageDown => out.push_str("PageDown"),
        Esc => out.push_str("Esc"),
        F(n) => out.push_str(&format!("F{n}")),
        _ => out.push_str(&format!("{:?}", key.code)),
    }
    out
}

/// Parenthetical naming the real chord behind a legacy terminal's control
/// byte: 0x1c (Ctrl-\ and Ctrl-, collide) reports as Ctrl-4, 0x1d (Ctrl-])
/// as Ctrl-5, 0x1e (Ctrl-. and Ctrl-^) as Ctrl-6.
fn legacy_ctrl_paren(digit: char) -> Option<&'static str> {
    Some(match digit {
        '4' => " (legacy Ctrl-\\ / Ctrl-, byte)",
        '5' => " (legacy Ctrl-] byte)",
        '6' => " (legacy Ctrl-. / Ctrl-^ byte)",
        _ => return None,
    })
}

/// One-line explanation shown the first time a legacy control-byte spelling
/// arrives in a session, so the user learns which command their terminal's
/// byte actually triggered and the fallback for the shadowed intent. Ctrl-5
/// needs no note: the legacy Ctrl-] byte keeps the user's Go-to-Definition
/// intent.
pub fn legacy_alias_note(key: &KeyEvent) -> Option<&'static str> {
    use KeyCode::*;
    if !key.modifiers.contains(KeyModifiers::CONTROL) {
        return None;
    }
    let Char(c) = key.code else { return None };
    match c {
        // 0x1e: platypus reads BufferEnd; kitty users meant Ctrl-. (CodeAction).
        '6' => Some(
            "legacy terminal: Ctrl-. arrives as BufferEnd \u{2014} use :codeaction (or the palette) for code actions",
        ),
        // 0x1c: platypus reads the terminal toggle; kitty users meant Ctrl-\ or Ctrl-,.
        '4' => Some(
            "legacy terminal: Ctrl-\\ / Ctrl-, byte toggles the terminal pane",
        ),
        _ => None,
    }
}

pub fn lookup(mode: Mode, pending: Option<Pending>, key: &KeyEvent) -> Option<Command> {
    let key = {
        let mut key = *key;
        key.code = shifted_code(key.code, key.modifiers);
        key
    };
    if let Some(p) = pending {
        // capture state: next printable char completes the command; anything
        // else cancels (app clears pending on None).
        return match (p, key.code) {
            (Pending::JumpForward, KeyCode::Char(c)) => Some(Command::JumpToChar {
                ch: c,
                backward: false,
            }),
            (Pending::JumpBackward, KeyCode::Char(c)) => Some(Command::JumpToChar {
                ch: c,
                backward: true,
            }),
            (Pending::Object, KeyCode::Char(c)) => Some(Command::SelectObject(c)),
            (Pending::MarkSet, KeyCode::Char(c)) => Some(Command::SetMark(c)),
            (Pending::MarkJump, KeyCode::Char(c)) => Some(Command::JumpMark(c)),
            (Pending::GotoPrefix, KeyCode::Char('d')) => Some(Command::GotoDef),
            (Pending::GotoPrefix, KeyCode::Char('o')) => Some(Command::JumpBack),
            (Pending::GotoPrefix, KeyCode::Char('g')) => Some(Command::OpenLazygit),
            (Pending::GotoPrefix, _) => None, // cancels quietly
            _ => None,
        };
    }
    // Global Ctrl table first: works in every mode. Ctrl+letter arrives with
    // the shifted glyph, so lowercase and mask SHIFT before matching.
    if key.modifiers.contains(KeyModifiers::CONTROL) && !key.modifiers.contains(KeyModifiers::ALT) {
        if let KeyCode::Char(c) = key.code {
            match c.to_ascii_lowercase() {
                's' => return Some(Command::Save),
                'n' => return Some(Command::NewBuffer),
                'z' => return Some(Command::Undo),
                'y' => return Some(Command::Redo),
                // C-f Find; C-S-f global search (#15) — legacy terminals
                // send C-S-f as the plain C-f byte, same caveat as C-S-w.
                'f' => {
                    return Some(if key.modifiers.contains(KeyModifiers::SHIFT) {
                        Command::GlobalSearch
                    } else {
                        Command::Find
                    });
                }
                'p' => return Some(Command::OpenSidebarPicker),
                'b' => return Some(Command::OpenSidebarTree),
                // C-w word forward, C-S-w word back (2026-11-05; CloseBuffer
                // moved to the command palette). Legacy terminals send C-S-w as
                // the plain Ctrl-W byte — WordBackward needs a kitty-style one.
                'w' => {
                    return Some(if key.modifiers.contains(KeyModifiers::SHIFT) {
                        Command::Move(Motion::WordBackward, Select::Move)
                    } else {
                        Command::Move(Motion::WordForward, Select::Move)
                    });
                }
                'q' => return Some(Command::Quit),
                't' => return Some(Command::CommandPalette),
                // CUA clipboard trio; Ctrl-C is deliberately NOT quit (Ctrl-Q quits)
                'c' => return Some(Command::Yank),
                'x' => return Some(Command::DeleteSelection),
                'v' => return Some(Command::Paste),
                'o' => return Some(Command::Suspend),
                // Ctrl-G starts the goto prefix from ANY mode (byte 0x07 arrives
                // as Char('g')+CONTROL, pty-probed): Ctrl-G d = goto-def,
                // Ctrl-G o = jump back. Pending captures are mode-agnostic.
                'g' => return Some(Command::GotoPrefix),
                // Ctrl-Space (arrives as Char(' ')+CONTROL, verified by pty probe)
                // and Ctrl-@ (same byte 0x00 on legacy terminals)
                ' ' | '@' => return Some(Command::Completion),
                // Ctrl-K hover (issue #10): byte 0x0b, legacy-safe, unbound
                // everywhere else.
                'k' => return Some(Command::Hover),
                'j' => return Some(Command::ToggleTerminal),
                ']' => return Some(Command::GotoDef), // kitty-protocol form
                // crossterm maps the Ctrl-] byte (0x1d) to Char('5')+CONTROL on
                // non-kitty terminals (pty-probed: 0x1d -> Char('5')); Ctrl+5 on
                // xterm sends 0x15 -> Char('U'), so '5'+CTRL is unambiguous.
                '5' => return Some(Command::GotoDef),
                // Buffer bounds (ruling 2026-11-09, #9): Ctrl-< / Ctrl-> are the
                // primary chords. kitty delivers two spellings for them (pty-
                // probed): the raw '</>' codepoints with CTRL (ESC[60;5u →
                // Char('<')+CTRL) or the unshifted ','/'.' base with CTRL|SHIFT
                // (ESC[44;6u → SHIFT|CONTROL kept on the base char). Legacy
                // terminals drop the Shift bit on control bytes: the Ctrl-,/Ctrl-.
                // bytes 0x1c/0x1e arrive as Char('4')/Char('6')+CONTROL (same
                // quirk as '5' above), so those legacy spellings stay on
                // BufferStart/BufferEnd — on legacy, Ctrl-. means BufferEnd and
                // code actions are :codeaction/palette only.
                ',' | '4' | '<' => return Some(Command::Move(Motion::BufferStart, Select::Move)),
                '.' if key.modifiers.contains(KeyModifiers::SHIFT) => {
                    return Some(Command::Move(Motion::BufferEnd, Select::Move));
                }
                '.' => return Some(Command::CodeAction), // Ctrl-. (kitty spelling)
                '>' | '6' => return Some(Command::Move(Motion::BufferEnd, Select::Move)),
                // Ctrl-/ toggles line comments. Legacy terminals send 0x1f as
                // Ctrl-_ or Ctrl-7 in some mappings; accept common variants.
                '/' | '_' | '7' => return Some(Command::ToggleLineComment),
                _ => {} // Ctrl-a/e fall through to mode-specific below
            }
        }
        // Ctrl-\ (backward compat) still works; new primary binding is Ctrl-j
        if key.code == KeyCode::Char('\\') && key.modifiers.contains(KeyModifiers::CONTROL) {
            return Some(Command::ToggleTerminal);
        }
    }
    // Super/Cmd key (macOS Cmd-* on kitty-protocol terminals). Only appears when
    // REPORT_ALL_KEYS_AS_ESCAPE_SEQUENCES is enabled. Works identically to Ctrl bindings
    // on kitty/WezTerm/iTerm2/Alacritty that support the kitty keyboard protocol.
    if key.modifiers.contains(KeyModifiers::SUPER) && !key.modifiers.contains(KeyModifiers::ALT) {
        if let KeyCode::Char(c) = key.code {
            match c.to_ascii_lowercase() {
                's' => return Some(Command::Save),
                'n' => return Some(Command::NewBuffer),
                'z' => return Some(Command::Undo),
                'y' => return Some(Command::Redo),
                'f' => {
                    return Some(if key.modifiers.contains(KeyModifiers::SHIFT) {
                        Command::GlobalSearch
                    } else {
                        Command::Find
                    });
                }
                'p' => return Some(Command::OpenSidebarPicker),
                'b' => return Some(Command::OpenSidebarTree),
                'w' => {
                    return Some(if key.modifiers.contains(KeyModifiers::SHIFT) {
                        Command::Move(Motion::WordBackward, Select::Move)
                    } else {
                        Command::Move(Motion::WordForward, Select::Move)
                    });
                }
                'q' => return Some(Command::Quit),
                't' => return Some(Command::CommandPalette),
                'c' => return Some(Command::Yank),
                'x' => return Some(Command::DeleteSelection),
                'v' => return Some(Command::Paste),
                'o' => return Some(Command::Suspend),
                'g' => return Some(Command::GotoPrefix),
                ' ' | '@' => return Some(Command::Completion),
                'k' => return Some(Command::Hover),
                'j' => return Some(Command::ToggleTerminal),
                ']' => return Some(Command::GotoDef),
                '5' => return Some(Command::GotoDef),
                ',' | '4' | '<' => return Some(Command::Move(Motion::BufferStart, Select::Move)),
                '.' if key.modifiers.contains(KeyModifiers::SHIFT) => {
                    return Some(Command::Move(Motion::BufferEnd, Select::Move));
                }
                '.' => return Some(Command::CodeAction),
                '>' | '6' => return Some(Command::Move(Motion::BufferEnd, Select::Move)),
                '/' | '_' | '7' => return Some(Command::ToggleLineComment),
                _ => {}
            }
        }
    }
    let shift_tab = matches!(key.code, KeyCode::BackTab)
        || (key.code == KeyCode::Tab && key.modifiers.contains(KeyModifiers::SHIFT))
        || (key.code == KeyCode::Char('\t') && key.modifiers.contains(KeyModifiers::SHIFT));
    if shift_tab {
        return Some(Command::Outdent);
    }
    let extend = key.modifiers.contains(KeyModifiers::SHIFT);
    let plain = key.modifiers.is_empty();
    // Alt+arrows resize the sidebar (App ignores the command when it is closed).
    // Buffer cycling uses Alt+letters: Alt+[ / Alt+] arrive as ESC[ / ESC],
    // which terminal parsers eat as CSI/OSC sequence starts — never bind those.
    if key.modifiers.contains(KeyModifiers::ALT) {
        match key.code {
            KeyCode::Left => return Some(Command::ResizeSidebar(-2)),
            KeyCode::Right => return Some(Command::ResizeSidebar(2)),
            KeyCode::Up => return Some(Command::MoveLineUp),
            KeyCode::Down => return Some(Command::MoveLineDown),
            KeyCode::Char('h') => return Some(Command::PrevBuffer),
            KeyCode::Char('l') => return Some(Command::NextBuffer),
            KeyCode::Char(']') => return Some(Command::NextBuffer),
            KeyCode::Char('w') => return Some(Command::SplitFocus),
            KeyCode::Char('v') => return Some(Command::SplitRotate),
            // Alt-F global search (#15): arrives ESC-f on legacy terminals and
            // CSI-u+f on kitty-protocol ones — both decode to Char('f')+ALT.
            // Uppercase spelling (Alt-Shift-F) lowercases into the same arm.
            KeyCode::Char(c) if c.to_ascii_lowercase() == 'f' => {
                return Some(Command::GlobalSearch);
            }
            KeyCode::Char(c) if c.to_ascii_lowercase() == 's' => {
                return Some(if key.modifiers.contains(KeyModifiers::SHIFT) {
                    Command::WorkspaceSymbols
                } else {
                    Command::FileSymbols
                });
            }
            _ => {}
        }
    }
    match mode {
        Mode::Edit => match key.code {
            KeyCode::Esc => Some(Command::EnterActionMode),
            // self-insert: any printable glyph regardless of SHIFT (some terminals
            // tag base chars with SHIFT; others send the shifted glyph directly)
            KeyCode::Char(c) if typed_char(key.code, key.modifiers).is_some() => Some(
                Command::InsertChar(typed_char(key.code, key.modifiers).unwrap_or(c)),
            ),
            KeyCode::Char('a') if key.modifiers == KeyModifiers::CONTROL => {
                Some(Command::Move(Motion::LineStart, Select::Move))
            }
            KeyCode::Char('e') if key.modifiers == KeyModifiers::CONTROL => {
                Some(Command::Move(Motion::LineEnd, Select::Move))
            }
            KeyCode::Enter if plain => Some(Command::InsertNewline),
            KeyCode::Tab if plain => Some(Command::Indent),
            KeyCode::Backspace if plain => Some(Command::Backspace),
            KeyCode::Delete if plain => Some(Command::Delete),
            KeyCode::Home => Some(Command::Move(Motion::LineStart, sel(extend))),
            KeyCode::End => Some(Command::Move(Motion::LineEnd, sel(extend))),
            KeyCode::Left => Some(Command::Move(Motion::Left, sel(extend))),
            KeyCode::Right => Some(Command::Move(Motion::Right, sel(extend))),
            KeyCode::Up => Some(Command::Move(Motion::Up, sel(extend))),
            KeyCode::Down => Some(Command::Move(Motion::Down, sel(extend))),
            KeyCode::PageUp => Some(Command::Move(Motion::PageUp, sel(extend))),
            KeyCode::PageDown => Some(Command::Move(Motion::PageDown, sel(extend))),
            _ => None,
        },
        Mode::Action => match key.code {
            KeyCode::Esc => Some(Command::EnterEditMode),
            KeyCode::Char(' ') if plain => Some(Command::BeginSelectChar),
            KeyCode::Char('x') if plain => Some(Command::SelectLine),
            KeyCode::Char('X') if key.modifiers == KeyModifiers::SHIFT => Some(Command::ExpandLine),
            // Task 6 bindings
            KeyCode::Char('w') if plain => Some(Command::Move(Motion::WordForward, Select::Move)),
            KeyCode::Char('b') if plain => Some(Command::Move(Motion::WordBackward, Select::Move)),
            KeyCode::Char('f') if plain => Some(Command::JumpCharCapture { backward: false }),
            KeyCode::Char('F') if key.modifiers == KeyModifiers::SHIFT => {
                Some(Command::JumpCharCapture { backward: true })
            }
            KeyCode::Char('m') if plain => Some(Command::MarkCapture { set: true }),
            KeyCode::Char('\'') if plain => Some(Command::MarkCapture { set: false }),
            // #16: 'v' is the free action-mode chord for the split toggle; edit
            // mode keeps typing 'v' (no Edit-mode binding added).
            KeyCode::Char('v') if plain => Some(Command::SplitToggle),
            KeyCode::Char('-') if key.modifiers == KeyModifiers::ALT => Some(Command::ObjectPrefix),
            // selection ops (Task 7)
            KeyCode::Char('y') if plain => Some(Command::Yank),
            KeyCode::Char('p') if plain => Some(Command::PasteAfter),
            KeyCode::Char('P') if key.modifiers == KeyModifiers::SHIFT => {
                Some(Command::PasteBefore)
            }
            KeyCode::Char('d') if plain => Some(Command::DeleteSelection),
            KeyCode::Char('c') if plain => Some(Command::Change),
            KeyCode::Char('u') if plain => Some(Command::Undo),
            KeyCode::Char('U') if key.modifiers == KeyModifiers::SHIFT => Some(Command::Redo),
            KeyCode::Char('/') if plain => Some(Command::Find),
            KeyCode::Char('n') if plain => Some(Command::FindNext),
            KeyCode::Char('N') if key.modifiers == KeyModifiers::SHIFT => Some(Command::FindPrev),
            KeyCode::Char('%') if plain || key.modifiers == KeyModifiers::SHIFT => {
                Some(Command::MatchBracket)
            }
            KeyCode::Char('?') => Some(Command::Help),
            KeyCode::Char(':')
                if key.modifiers == KeyModifiers::NONE || key.modifiers == KeyModifiers::SHIFT =>
            {
                Some(Command::CommandPrefix)
            }
            KeyCode::Char(';') => Some(Command::CommandPrefix), // Shift-; on US keyboards might arrive as Char(';')
            KeyCode::Char('[') if plain => Some(Command::PrevDiagnostic),
            KeyCode::Char(']') if plain => Some(Command::NextDiagnostic),
            KeyCode::Char('g') if plain => Some(Command::GotoPrefix),
            // issue #10: 'r' is the free action-mode chord for rename; edit
            // mode keeps typing 'r' (no Edit-mode binding added).
            KeyCode::Char('r') if plain => Some(Command::RenamePrompt),
            KeyCode::Home => Some(Command::Move(Motion::LineStart, sel(extend))),
            KeyCode::End => Some(Command::Move(Motion::LineEnd, sel(extend))),
            KeyCode::Left => Some(Command::Move(Motion::Left, sel(extend))),
            KeyCode::Right => Some(Command::Move(Motion::Right, sel(extend))),
            KeyCode::Up => Some(Command::Move(Motion::Up, sel(extend))),
            KeyCode::Down => Some(Command::Move(Motion::Down, sel(extend))),
            KeyCode::PageUp => Some(Command::Move(Motion::PageUp, sel(extend))),
            KeyCode::PageDown => Some(Command::Move(Motion::PageDown, sel(extend))),
            _ => None, // action-mode letter bindings land in Tasks 5-8
        },
    }
}

fn sel(extend: bool) -> Select {
    if extend { Select::Extend } else { Select::Move }
}

/// Key decoding while the sidebar is open: it owns the keyboard, like a prompt.
/// Global Ctrl chords stay global so save/quit still work with the sidebar up.
pub fn lookup_sidebar(key: &KeyEvent) -> Option<Command> {
    if key.modifiers.contains(KeyModifiers::CONTROL) && !key.modifiers.contains(KeyModifiers::ALT) {
        if let KeyCode::Char(c) = key.code {
            return match c.to_ascii_lowercase() {
                'b' => Some(Command::OpenSidebarTree),
                'p' => Some(Command::OpenSidebarPicker),
                's' => Some(Command::Save),
                'n' => Some(Command::NewBuffer),
                'z' => Some(Command::Undo),
                'y' => Some(Command::Redo),
                'w' => Some(if key.modifiers.contains(KeyModifiers::SHIFT) {
                    Command::Move(Motion::WordBackward, Select::Move)
                } else {
                    Command::Move(Motion::WordForward, Select::Move)
                }),
                'q' => Some(Command::Quit),
                't' => Some(Command::CommandPalette),
                'o' => Some(Command::Suspend),
                'r' => Some(Command::SidebarRefresh),
                'f' => Some(if key.modifiers.contains(KeyModifiers::SHIFT) {
                    Command::GlobalSearch
                } else {
                    Command::Find
                }),
                _ => None,
            };
        }
    }
    if key.modifiers.contains(KeyModifiers::ALT) {
        return match key.code {
            KeyCode::Left => Some(Command::ResizeSidebar(-2)),
            KeyCode::Right => Some(Command::ResizeSidebar(2)),
            KeyCode::Up => Some(Command::MoveLineUp),
            KeyCode::Down => Some(Command::MoveLineDown),
            KeyCode::Char('h') => Some(Command::PrevBuffer),
            KeyCode::Char('l') => Some(Command::NextBuffer),
            KeyCode::Char(']') => Some(Command::NextBuffer),
            // Alt+Enter makes the selected dir the new root (ESC CR arrives
            // on legacy terminals too, unlike Ctrl+Enter)
            KeyCode::Enter => Some(Command::SidebarSetRoot),
            _ => None,
        };
    }
    match key.code {
        KeyCode::Esc => Some(Command::SidebarCancel),
        KeyCode::Enter => Some(Command::SidebarSubmit),
        KeyCode::Tab => Some(Command::SidebarToggleExpand),
        KeyCode::Backspace => Some(Command::SidebarBackspace),
        KeyCode::Up => Some(Command::SidebarMove(Motion::Up)),
        KeyCode::Down => Some(Command::SidebarMove(Motion::Down)),
        KeyCode::PageUp => Some(Command::SidebarMove(Motion::PageUp)),
        KeyCode::PageDown => Some(Command::SidebarMove(Motion::PageDown)),
        KeyCode::Home => Some(Command::SidebarMove(Motion::LineStart)),
        KeyCode::End => Some(Command::SidebarMove(Motion::LineEnd)),
        KeyCode::Right => Some(Command::SidebarExpand),
        KeyCode::Left => Some(Command::SidebarCollapseOrParent),
        KeyCode::Char(c) if typed_char(key.code, key.modifiers).is_some() => Some(
            Command::SidebarInput(typed_char(key.code, key.modifiers).unwrap_or(c)),
        ),
        _ => None,
    }
}

/// Key decoding while a prompt is open: the prompt owns the keyboard.
pub fn lookup_prompt(key: &KeyEvent) -> Option<Command> {
    match key.code {
        KeyCode::Esc => Some(Command::PromptCancel),
        KeyCode::Enter => Some(Command::PromptSubmit),
        KeyCode::Backspace | KeyCode::Delete => Some(Command::PromptBackspace),
        KeyCode::Up => Some(Command::PromptHistoryUp),
        KeyCode::Down => Some(Command::PromptHistoryDown),
        KeyCode::Tab => Some(Command::PromptCycle),
        KeyCode::Char(c) if key.modifiers.contains(KeyModifiers::CONTROL) => {
            match c.to_ascii_lowercase() {
                // Ctrl-G/Ctrl-C/Ctrl-Q cancel a prompt (for confirms, cancel
                // is the safe no-op choice — they never quit mid-prompt)
                'g' | 'c' | 'q' => Some(Command::PromptCancel),
                _ => None,
            }
        }
        KeyCode::Char(c) if typed_char(key.code, key.modifiers).is_some() => Some(
            Command::PromptChar(typed_char(key.code, key.modifiers).unwrap_or(c)),
        ),
        _ => None,
    }
}

#[test]
fn format_document_name_maps() {
    assert_eq!(
        command_by_name("format_document"),
        Some(Command::FormatDocument)
    );
    assert_eq!(command_by_name("recent_files"), Some(Command::RecentFiles));
    assert!(
        PALETTE_ITEMS
            .iter()
            .any(|i| i.name == "recent_files" && i.cmd == Command::RecentFiles),
        "recent_files is palette-listed so it is discoverable"
    );
    // self-update commands (#107): palette-listed and colon-reachable
    for (name, cmd) in [
        ("check_for_updates", Command::CheckUpdates),
        ("update_platypus", Command::UpdatePlatypus),
    ] {
        assert_eq!(command_by_name(name), Some(cmd), "{name} colon command");
        assert!(
            PALETTE_ITEMS.iter().any(|i| i.name == name && i.cmd == cmd),
            "{name} is palette-listed"
        );
    }
}

#[test]
fn format_document_palette_entry_no_default_hint() {
    let item = PALETTE_ITEMS
        .iter()
        .find(|p| p.name == "format_document")
        .expect("palette lists format_document");
    assert_eq!(item.cmd, Command::FormatDocument);
    assert!(
        item.default_hint.is_none(),
        "no default chord (CloseBuffer precedent)"
    );
}

#[test]
fn diagnostics_palette_entry_no_default_hint() {
    let item = PALETTE_ITEMS
        .iter()
        .find(|p| p.name == "diagnostics")
        .expect("palette lists diagnostics");
    assert_eq!(item.cmd, Command::OpenDiagnostics);
    assert!(
        item.default_hint.is_none(),
        "no default chord (CloseBuffer precedent)"
    );
}

#[test]
fn every_documented_name_maps_to_a_command() {
    for name in [
        "select_line",
        "expand_line",
        "begin_select_char",
        "jump_char",
        "jump_char_back",
        "object_prefix",
        "set_mark",
        "jump_mark",
        "split_toggle",
        "split_focus",
        "split_rotate",
        "split_close",
        "yank",
        "paste_after",
        "paste_before",
        "paste",
        "delete_selection",
        "change",
        "help",
        "match_bracket",
        "find",
        "find_next",
        "find_prev",
        "save",
        "undo",
        "redo",
        "quit",
        "suspend",
        "close_buffer",
        "next_buffer",
        "prev_buffer",
        "open_sidebar_tree",
        "open_sidebar_picker",
        "global_search",
        "markdown_preview",
        "format_document",
        "toggle_line_comment",
        "move_line_up",
        "move_line_down",
        "resize_sidebar.grow",
        "resize_sidebar.shrink",
        "indent",
        "insert_newline",
        "backspace",
        "delete",
        "enter_action_mode",
        "enter_edit_mode",
        "prev_diagnostic",
        "next_diagnostic",
        "completion",
        "goto_def",
        "jump_back",
        "refresh_syntax",
        "restart_lsp",
        "lsp_status",
        "code_action",
        "diagnostics",
        "toggle_terminal",
        "resize_terminal.grow",
        "resize_terminal.shrink",
        "lazygit",
    ] {
        assert!(command_by_name(name).is_some(), "missing {name}");
    }
    let motions = [
        "left",
        "right",
        "up",
        "down",
        "pageup",
        "pagedown",
        "word_next",
        "word_prev",
        "line_start",
        "line_end",
        "buffer_start",
        "buffer_end",
    ];
    for m in motions {
        assert!(
            command_by_name(&format!("move.{m}")).is_some(),
            "missing move.{m}"
        );
        assert!(
            command_by_name(&format!("move.{m}.extend")).is_some(),
            "missing move.{m}.extend"
        );
    }
}

#[test]
fn diagnostics_command_name_maps() {
    assert_eq!(
        command_by_name("diagnostics"),
        Some(Command::OpenDiagnostics)
    );
}

#[test]
fn runtime_arg_and_ownership_commands_are_not_bindable() {
    for name in [
        "jump_to_char",
        "select_object",
        "prompt_submit",
        "prompt_cancel",
        "sidebar_move",
        "sidebar_submit",
        "insert_char",
        "nop",
        "resize_split",
    ] {
        assert!(
            command_by_name(name).is_none(),
            "{name} must not be bindable"
        );
    }
    assert!(command_by_name("selct_line").is_none());
}

pub fn command_by_name(name: &str) -> Option<Command> {
    match name {
        "select_line" => Some(Command::SelectLine),
        "expand_line" => Some(Command::ExpandLine),
        "begin_select_char" => Some(Command::BeginSelectChar),
        "jump_char" => Some(Command::JumpCharCapture { backward: false }),
        "jump_char_back" => Some(Command::JumpCharCapture { backward: true }),
        "object_prefix" => Some(Command::ObjectPrefix),
        "set_mark" => Some(Command::MarkCapture { set: true }),
        "jump_mark" => Some(Command::MarkCapture { set: false }),
        "split_toggle" => Some(Command::SplitToggle),
        "split_focus" => Some(Command::SplitFocus),
        "split_rotate" => Some(Command::SplitRotate),
        "split_close" => Some(Command::SplitClose),
        "yank" => Some(Command::Yank),
        "paste_after" => Some(Command::PasteAfter),
        "paste_before" => Some(Command::PasteBefore),
        "paste" => Some(Command::Paste),
        "delete_selection" => Some(Command::DeleteSelection),
        "change" => Some(Command::Change),
        "match_bracket" => Some(Command::MatchBracket),
        "find" => Some(Command::Find),
        "find_next" => Some(Command::FindNext),
        "find_prev" => Some(Command::FindPrev),
        "save" => Some(Command::Save),
        "undo" => Some(Command::Undo),
        "redo" => Some(Command::Redo),
        "refresh_syntax" => Some(Command::RefreshSyntax),
        "restart_lsp" => Some(Command::RestartLsp),
        "lsp_status" => Some(Command::LspStatus),
        "quit" => Some(Command::Quit),
        "suspend" => Some(Command::Suspend),
        "command_palette" => Some(Command::CommandPalette),
        "help" => Some(Command::Help),
        "save_as" => Some(Command::SaveAsPrompt),
        "new_buffer" => Some(Command::NewBuffer),
        "close_buffer" => Some(Command::CloseBuffer),
        "next_buffer" => Some(Command::NextBuffer),
        "prev_buffer" => Some(Command::PrevBuffer),
        "open_sidebar_tree" => Some(Command::OpenSidebarTree),
        "open_sidebar_picker" => Some(Command::OpenSidebarPicker),
        "global_search" => Some(Command::GlobalSearch),
        "markdown_preview" => Some(Command::MarkdownPreview),
        "format_document" => Some(Command::FormatDocument),
        "toggle_line_comment" => Some(Command::ToggleLineComment),
        "move_line_up" => Some(Command::MoveLineUp),
        "move_line_down" => Some(Command::MoveLineDown),
        "recent_files" => Some(Command::RecentFiles),
        "check_for_updates" => Some(Command::CheckUpdates),
        "update_platypus" => Some(Command::UpdatePlatypus),
        "code_action" => Some(Command::CodeAction),
        "hover" => Some(Command::Hover),
        "rename" => Some(Command::RenamePrompt),
        "diagnostics" => Some(Command::OpenDiagnostics),
        "resize_sidebar.grow" => Some(Command::ResizeSidebar(2)),
        "resize_sidebar.shrink" => Some(Command::ResizeSidebar(-2)),
        "toggle_terminal" => Some(Command::ToggleTerminal),
        "lazygit" => Some(Command::OpenLazygit),
        "resize_terminal.grow" => Some(Command::ResizeTerminal(1)),
        "resize_terminal.shrink" => Some(Command::ResizeTerminal(-1)),
        "indent" => Some(Command::Indent),
        "outdent" => Some(Command::Outdent),
        "insert_newline" => Some(Command::InsertNewline),
        "backspace" => Some(Command::Backspace),
        "delete" => Some(Command::Delete),
        "enter_action_mode" => Some(Command::EnterActionMode),
        "enter_edit_mode" => Some(Command::EnterEditMode),
        "move.left" => Some(Command::Move(Motion::Left, Select::Move)),
        "move.right" => Some(Command::Move(Motion::Right, Select::Move)),
        "move.up" => Some(Command::Move(Motion::Up, Select::Move)),
        "move.down" => Some(Command::Move(Motion::Down, Select::Move)),
        "move.pageup" => Some(Command::Move(Motion::PageUp, Select::Move)),
        "move.pagedown" => Some(Command::Move(Motion::PageDown, Select::Move)),
        "move.word_next" => Some(Command::Move(Motion::WordForward, Select::Move)),
        "move.word_prev" => Some(Command::Move(Motion::WordBackward, Select::Move)),
        "move.line_start" => Some(Command::Move(Motion::LineStart, Select::Move)),
        "move.line_end" => Some(Command::Move(Motion::LineEnd, Select::Move)),
        "move.buffer_start" => Some(Command::Move(Motion::BufferStart, Select::Move)),
        "move.buffer_end" => Some(Command::Move(Motion::BufferEnd, Select::Move)),
        "move.left.extend" => Some(Command::Move(Motion::Left, Select::Extend)),
        "move.right.extend" => Some(Command::Move(Motion::Right, Select::Extend)),
        "move.up.extend" => Some(Command::Move(Motion::Up, Select::Extend)),
        "move.down.extend" => Some(Command::Move(Motion::Down, Select::Extend)),
        "move.pageup.extend" => Some(Command::Move(Motion::PageUp, Select::Extend)),
        "move.pagedown.extend" => Some(Command::Move(Motion::PageDown, Select::Extend)),
        "move.word_next.extend" => Some(Command::Move(Motion::WordForward, Select::Extend)),
        "move.word_prev.extend" => Some(Command::Move(Motion::WordBackward, Select::Extend)),
        "move.line_start.extend" => Some(Command::Move(Motion::LineStart, Select::Extend)),
        "move.line_end.extend" => Some(Command::Move(Motion::LineEnd, Select::Extend)),
        "move.buffer_start.extend" => Some(Command::Move(Motion::BufferStart, Select::Extend)),
        "move.buffer_end.extend" => Some(Command::Move(Motion::BufferEnd, Select::Extend)),
        "prev_diagnostic" => Some(Command::PrevDiagnostic),
        "next_diagnostic" => Some(Command::NextDiagnostic),
        "completion" => Some(Command::Completion),
        "goto_def" => Some(Command::GotoDef),
        "jump_back" => Some(Command::JumpBack),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::KeyEventKind;

    fn key(code: KeyCode, mods: KeyModifiers) -> KeyEvent {
        KeyEvent {
            code,
            modifiers: mods,
            kind: KeyEventKind::Press,
            state: crossterm::event::KeyEventState::NONE,
        }
    }

    #[test]
    fn describe_key_names_chords() {
        assert_eq!(describe_key(&key(KeyCode::Char('f'), KeyModifiers::CONTROL)), "Ctrl-F");
        assert_eq!(
            describe_key(&key(KeyCode::Char('f'), KeyModifiers::CONTROL | KeyModifiers::SHIFT)),
            "Ctrl-Shift-F"
        );
        assert_eq!(describe_key(&key(KeyCode::Enter, KeyModifiers::NONE)), "Enter");
        assert_eq!(describe_key(&key(KeyCode::Char(' '), KeyModifiers::NONE)), "Space");
        assert_eq!(describe_key(&key(KeyCode::Char('.'), KeyModifiers::CONTROL)), "Ctrl-.");
        assert_eq!(
            describe_key(&key(KeyCode::Char('6'), KeyModifiers::CONTROL)),
            "Ctrl-6 (legacy Ctrl-. / Ctrl-^ byte)"
        );
        assert_eq!(
            describe_key(&key(KeyCode::Char('4'), KeyModifiers::CONTROL)),
            "Ctrl-4 (legacy Ctrl-\\ / Ctrl-, byte)"
        );
    }

    #[test]
    fn legacy_alias_note_names_shadowed_fallbacks() {
        // Legacy 0x1e arrives as Ctrl-6 and resolves to BufferEnd, shadowing
        // kitty's Ctrl-. (CodeAction). The note must name both readings.
        let note = legacy_alias_note(&key(KeyCode::Char('6'), KeyModifiers::CONTROL))
            .expect("Ctrl-6 needs a note");
        assert!(note.contains("BufferEnd") && note.contains(":codeaction"), "{note}");
        // Legacy 0x1c arrives as Ctrl-4 and routes to the terminal toggle,
        // shadowing kitty's Ctrl-, (BufferStart).
        let note = legacy_alias_note(&key(KeyCode::Char('4'), KeyModifiers::CONTROL))
            .expect("Ctrl-4 needs a note");
        assert!(note.contains("toggle"), "{note}");
        // Ctrl-5 (legacy Ctrl-]) keeps the user's intent: no note.
        assert!(legacy_alias_note(&key(KeyCode::Char('5'), KeyModifiers::CONTROL)).is_none());
        assert!(legacy_alias_note(&key(KeyCode::Char('x'), KeyModifiers::CONTROL)).is_none());
        // kitty spellings must never trigger notes.
        assert!(
            legacy_alias_note(&key(KeyCode::Char('.'), KeyModifiers::CONTROL | KeyModifiers::SHIFT))
                .is_none()
        );
        assert!(legacy_alias_note(&key(KeyCode::Char('\\'), KeyModifiers::CONTROL)).is_none());
    }

    #[test]
    fn spec_label_round_trips_parser() {
        for spec in [
            "C-s", "C-t", "A-h", "A-l", "Enter", "C-]", "C-space", "Up", "Esc", "[", "]", ":",
            "Space", "C-Space",
        ] {
            let (code, mods) = parse_key_spec(spec).unwrap();
            let label = spec_label(code, mods);
            assert_eq!(
                parse_key_spec(&label).ok(),
                Some((code, mods)),
                "spec_label({spec:?}) -> {label:?} must re-parse identically"
            );
        }
    }

    #[test]
    fn refresh_syntax_and_restart_lsp_are_palette_and_remappable() {
        assert!(
            PALETTE_ITEMS
                .iter()
                .any(|p| p.name == "refresh_syntax" && p.cmd == Command::RefreshSyntax)
        );
        assert!(
            PALETTE_ITEMS
                .iter()
                .any(|p| p.name == "restart_lsp" && p.cmd == Command::RestartLsp)
        );
        assert_eq!(
            command_by_name("refresh_syntax"),
            Some(Command::RefreshSyntax)
        );
        assert_eq!(command_by_name("restart_lsp"), Some(Command::RestartLsp));
    }

    #[test]
    fn hover_and_rename_bindings_issue10() {
        // Ctrl-K is free everywhere (legacy byte 0x0b): hover from any mode.
        for m in [Mode::Edit, Mode::Action] {
            assert_eq!(
                lookup(m, None, &key(KeyCode::Char('k'), KeyModifiers::CONTROL)),
                Some(Command::Hover),
                "C-k must hover in {m:?}"
            );
        }
        // 'r' is a free action-mode chord: the rename prompt.
        assert_eq!(
            lookup(
                Mode::Action,
                None,
                &key(KeyCode::Char('r'), KeyModifiers::NONE)
            ),
            Some(Command::RenamePrompt),
            "action r opens the rename prompt"
        );
        assert_eq!(
            lookup(
                Mode::Edit,
                None,
                &key(KeyCode::Char('r'), KeyModifiers::NONE)
            ),
            Some(Command::InsertChar('r')),
            "edit-mode r must still type r"
        );
        assert_eq!(command_by_name("hover"), Some(Command::Hover));
        assert_eq!(command_by_name("rename"), Some(Command::RenamePrompt));
        assert!(
            PALETTE_ITEMS
                .iter()
                .any(|p| p.name == "hover" && p.cmd == Command::Hover)
        );
        assert!(
            PALETTE_ITEMS
                .iter()
                .any(|p| p.name == "rename" && p.cmd == Command::RenamePrompt)
        );
    }

    #[test]
    fn default_hints_match_builtin_bindings() {
        // Review Focus #4: default hints can't drift from the built-in lookup table.
        // Check each entry that declares a default_hint, in Action mode.
        for it in PALETTE_ITEMS {
            let Some(h) = it.default_hint else { continue };
            if h.contains(' ') {
                // Two-key prefix chords (e.g. "C-g g") bind through the
                // pending-capture path, not a single-key lookup — covered
                // by the goto_prefix pending tests.
                continue;
            }
            let (code, mods) = parse_key_spec(h).unwrap();
            let k = key(code, mods);
            assert_eq!(
                lookup(Mode::Action, None, &k),
                Some(it.cmd),
                "hint {h:?} must actually bind {}",
                it.name
            );
        }
    }

    #[test]
    fn key_hint_prefers_user_remap() {
        // user binds save to "C-g"? C-g is goto prefix builtin; overlay wins in lookup_with,
        // and key_hint scans the overlay map:
        let mut keys = KeyMap::new();
        keys.insert(parse_key_spec("A-s").unwrap(), Some(Command::Save));
        assert_eq!(
            key_hint(Command::Save, &keys, Some("C-s")).as_deref(),
            Some("A-s")
        );
        // no user binding → builtin default
        assert_eq!(
            key_hint(Command::Save, &KeyMap::new(), Some("C-s")).as_deref(),
            Some("C-s")
        );
    }

    #[test]
    fn edit_mode_typing() {
        let m = Mode::Edit;
        assert_eq!(
            lookup(m, None, &key(KeyCode::Char('a'), KeyModifiers::NONE)),
            Some(Command::InsertChar('a'))
        );
        assert_eq!(
            lookup(m, None, &key(KeyCode::Enter, KeyModifiers::NONE)),
            Some(Command::InsertNewline)
        );
        assert_eq!(
            lookup(m, None, &key(KeyCode::Backspace, KeyModifiers::NONE)),
            Some(Command::Backspace)
        );
        // Ctrl masks Shift for letter matching (Ctrl+S arrives as 'S')
        assert_eq!(
            lookup(
                m,
                None,
                &key(
                    KeyCode::Char('S'),
                    KeyModifiers::CONTROL | KeyModifiers::SHIFT
                )
            ),
            Some(Command::Save)
        );
    }

    #[test]
    fn shift_home_end_extend_selection_via_move() {
        // Shift+End/Home must EXTEND a selection (copy-to-line-end flow), not just move
        let m = Mode::Edit;
        assert_eq!(
            lookup(m, None, &key(KeyCode::End, KeyModifiers::SHIFT)),
            Some(Command::Move(Motion::LineEnd, Select::Extend))
        );
        assert_eq!(
            lookup(m, None, &key(KeyCode::Home, KeyModifiers::NONE)),
            Some(Command::Move(Motion::LineStart, Select::Move))
        );
        assert_eq!(
            lookup(m, None, &key(KeyCode::Char('e'), KeyModifiers::CONTROL)),
            Some(Command::Move(Motion::LineEnd, Select::Move))
        );
        assert_eq!(
            lookup(Mode::Action, None, &key(KeyCode::Home, KeyModifiers::SHIFT)),
            Some(Command::Move(Motion::LineStart, Select::Extend))
        );
    }

    #[test]
    fn uppercase_self_insert_works_with_crossterm_shift_tag() {
        // crossterm attaches SHIFT to uppercase Char events on real terminals
        // (parse.rs: KeyCode::Char(c) if c.is_uppercase() => SHIFT)
        let k = key(KeyCode::Char('X'), KeyModifiers::SHIFT);
        assert_eq!(
            lookup(Mode::Edit, None, &k),
            Some(Command::InsertChar('X')),
            "uppercase must type"
        );
        // and Ctrl-A must still win over self-insert
        assert_eq!(
            lookup(
                Mode::Edit,
                None,
                &key(KeyCode::Char('a'), KeyModifiers::CONTROL)
            ),
            Some(Command::Move(Motion::LineStart, Select::Move))
        );
    }

    #[test]
    fn user_keymaps_match_shifted_punctuation_spelling() {
        let mut keys = HashMap::new();
        keys.insert(
            parse_key_spec("S-9").unwrap(),
            Some(Command::OpenDiagnostics),
        );
        assert_eq!(
            lookup_with(
                &keys,
                Mode::Edit,
                None,
                &key(KeyCode::Char('9'), KeyModifiers::SHIFT)
            ),
            Some(Command::OpenDiagnostics),
            "S-9 must match terminals that report the base digit plus SHIFT"
        );
        assert_eq!(
            lookup_with(
                &keys,
                Mode::Edit,
                None,
                &key(KeyCode::Char('('), KeyModifiers::SHIFT)
            ),
            Some(Command::OpenDiagnostics),
            "S-9 must also match terminals that report the shifted glyph plus SHIFT"
        );
    }

    #[test]
    fn shift_only_commands_use_shifted_glyphs() {
        assert_eq!(
            lookup(
                Mode::Action,
                None,
                &key(KeyCode::Char('n'), KeyModifiers::SHIFT)
            ),
            Some(Command::FindPrev),
            "Shift+N must work when the terminal reports the base letter"
        );
        assert_eq!(
            lookup(
                Mode::Action,
                Some(crate::keymap::Pending::JumpForward),
                &key(KeyCode::Char('9'), KeyModifiers::SHIFT)
            ),
            Some(Command::JumpToChar {
                ch: '(',
                backward: false
            }),
            "Shift+9 must jump to ( when the terminal reports the base digit"
        );
    }

    #[test]
    fn already_shifted_key_events_do_not_shift_again() {
        assert_eq!(
            lookup(
                Mode::Edit,
                None,
                &key(KeyCode::Char('('), KeyModifiers::SHIFT)
            ),
            Some(Command::InsertChar('('))
        );
        assert_eq!(
            lookup(
                Mode::Action,
                None,
                &key(KeyCode::Char('N'), KeyModifiers::SHIFT)
            ),
            Some(Command::FindPrev)
        );
        assert_eq!(
            lookup_prompt(&key(KeyCode::Char('('), KeyModifiers::SHIFT)),
            Some(Command::PromptChar('('))
        );
        assert_eq!(
            lookup_prompt(&key(KeyCode::Char('N'), KeyModifiers::SHIFT)),
            Some(Command::PromptChar('N'))
        );
        assert_eq!(
            lookup_sidebar(&key(KeyCode::Char('('), KeyModifiers::SHIFT)),
            Some(Command::SidebarInput('('))
        );
        assert_eq!(
            lookup_sidebar(&key(KeyCode::Char('N'), KeyModifiers::SHIFT)),
            Some(Command::SidebarInput('N'))
        );
    }

    #[test]
    fn typed_char_ignores_non_shift_text_modifiers() {
        assert_eq!(
            typed_char(
                KeyCode::Char('a'),
                KeyModifiers::CONTROL | KeyModifiers::SHIFT
            ),
            None
        );
        assert_eq!(
            typed_char(KeyCode::Char('9'), KeyModifiers::ALT | KeyModifiers::SHIFT),
            None
        );
        assert_eq!(
            typed_char(
                KeyCode::Char('a'),
                KeyModifiers::SUPER | KeyModifiers::SHIFT
            ),
            None
        );
    }

    #[test]
    fn shift_only_prompt_and_sidebar_input_use_shifted_glyphs() {
        assert_eq!(
            lookup_prompt(&key(KeyCode::Char('9'), KeyModifiers::SHIFT)),
            Some(Command::PromptChar('('))
        );
        assert_eq!(
            lookup_prompt(&key(KeyCode::Char('a'), KeyModifiers::SHIFT)),
            Some(Command::PromptChar('A'))
        );
        assert_eq!(
            lookup_sidebar(&key(KeyCode::Char('9'), KeyModifiers::SHIFT)),
            Some(Command::SidebarInput('('))
        );
        assert_eq!(
            lookup_sidebar(&key(KeyCode::Char('a'), KeyModifiers::SHIFT)),
            Some(Command::SidebarInput('A'))
        );
    }

    #[test]
    fn shift_only_self_insert_uses_shifted_glyphs() {
        assert_eq!(
            lookup(
                Mode::Edit,
                None,
                &key(KeyCode::Char('a'), KeyModifiers::SHIFT)
            ),
            Some(Command::InsertChar('A')),
            "Shift+a must type A when the terminal reports the base letter"
        );
        assert_eq!(
            lookup(
                Mode::Edit,
                None,
                &key(KeyCode::Char('9'), KeyModifiers::SHIFT)
            ),
            Some(Command::InsertChar('(')),
            "Shift+9 must type ( when the terminal reports the base digit"
        );
    }

    #[test]
    fn global_ctrls_work_in_both_modes() {
        for m in [Mode::Edit, Mode::Action] {
            assert_eq!(
                lookup(m, None, &key(KeyCode::Char('s'), KeyModifiers::CONTROL)),
                Some(Command::Save)
            );
            assert_eq!(
                lookup(m, None, &key(KeyCode::Char('z'), KeyModifiers::CONTROL)),
                Some(Command::Undo)
            );
            assert_eq!(
                lookup(m, None, &key(KeyCode::Char('y'), KeyModifiers::CONTROL)),
                Some(Command::Redo)
            );
            assert_eq!(
                lookup(m, None, &key(KeyCode::Char('q'), KeyModifiers::CONTROL)),
                Some(Command::Quit)
            );
        }
    }

    #[test]
    fn global_cua_clipboard_bindings() {
        // CUA: Ctrl-C copy, Ctrl-X cut, Ctrl-V paste — in every mode
        for m in [Mode::Edit, Mode::Action] {
            assert_eq!(
                lookup(m, None, &key(KeyCode::Char('c'), KeyModifiers::CONTROL)),
                Some(Command::Yank)
            );
            assert_eq!(
                lookup(m, None, &key(KeyCode::Char('x'), KeyModifiers::CONTROL)),
                Some(Command::DeleteSelection)
            );
            assert_eq!(
                lookup(m, None, &key(KeyCode::Char('v'), KeyModifiers::CONTROL)),
                Some(Command::Paste)
            );
            // Ctrl+Shift+C (terminal copy combo) decodes to the same thing
            assert_eq!(
                lookup(
                    m,
                    None,
                    &key(
                        KeyCode::Char('C'),
                        KeyModifiers::CONTROL | KeyModifiers::SHIFT
                    )
                ),
                Some(Command::Yank)
            );
        }
    }

    #[test]
    fn ctrl_a_line_start_edit_only() {
        let k = key(KeyCode::Char('a'), KeyModifiers::CONTROL);
        assert_eq!(
            lookup(Mode::Edit, None, &k),
            Some(Command::Move(Motion::LineStart, Select::Move))
        );
        assert_eq!(lookup(Mode::Action, None, &k), None);
    }

    #[test]
    fn ctrl_word_jumps_both_modes() {
        // C-w word forward, C-S-w word back (user request 2026-11-05; replaces
        // the A-w/A-b spelling. CloseBuffer now lives in the command palette,
        // no single-chord binding.)
        for m in [Mode::Edit, Mode::Action] {
            assert_eq!(
                lookup(m, None, &key(KeyCode::Char('w'), KeyModifiers::CONTROL)),
                Some(Command::Move(Motion::WordForward, Select::Move)),
                "C-w in {m:?}"
            );
            assert_eq!(
                lookup(
                    m,
                    None,
                    &key(
                        KeyCode::Char('w'),
                        KeyModifiers::CONTROL | KeyModifiers::SHIFT
                    )
                ),
                Some(Command::Move(Motion::WordBackward, Select::Move)),
                "C-S-w in {m:?}"
            );
            // kitty-protocol terminals also send the shifted glyph
            assert_eq!(
                lookup(
                    m,
                    None,
                    &key(
                        KeyCode::Char('W'),
                        KeyModifiers::CONTROL | KeyModifiers::SHIFT
                    )
                ),
                Some(Command::Move(Motion::WordBackward, Select::Move)),
                "C-S-W (kitty) in {m:?}"
            );
            // A-b stays unbound; A-w became split_focus in #16 (both modes,
            // like the A-h / A-l buffer chords in the shared Alt block).
            assert_eq!(
                lookup(m, None, &key(KeyCode::Char('w'), KeyModifiers::ALT)),
                Some(Command::SplitFocus),
                "A-w split focus in {m:?}"
            );
            assert_eq!(
                lookup(m, None, &key(KeyCode::Char('b'), KeyModifiers::ALT)),
                None,
                "A-b unbound in {m:?}"
            );
        }
        // sidebar owns the keyboard, but global ctrl chords stay global there:
        assert_eq!(
            lookup_sidebar(&key(KeyCode::Char('w'), KeyModifiers::CONTROL)),
            Some(Command::Move(Motion::WordForward, Select::Move))
        );
        assert_eq!(
            lookup_sidebar(&key(
                KeyCode::Char('w'),
                KeyModifiers::CONTROL | KeyModifiers::SHIFT
            )),
            Some(Command::Move(Motion::WordBackward, Select::Move))
        );
    }

    #[test]
    fn ctrl_comma_period_buffer_bounds() {
        // Ruling 2026-11-09 (#9): Ctrl-. → CodeAction; BufferStart/End move to
        // Ctrl-</Ctrl->. kitty delivers both spellings (pty-probed): the raw
        // '</>' codepoint with CTRL (ESC[60;5u → Char('<')+CTRL) or the
        // unshifted ','/'.' with CTRL|SHIFT (ESC[44;6u → SHIFT|CONTROL bit).
        // Legacy terminals drop the Shift bit on control bytes: 0x1c →
        // Char('4')+CTRL, 0x1e → Char('6')+CTRL (same quirk precedent as
        // Ctrl-] arriving as Char('5')+CONTROL), so the legacy spellings
        // keep BufferStart/End and Ctrl-. on legacy means BufferEnd — code
        // actions there are :codeaction/palette only.
        for m in [Mode::Edit, Mode::Action] {
            assert_eq!(
                lookup(m, None, &key(KeyCode::Char(','), KeyModifiers::CONTROL)),
                Some(Command::Move(Motion::BufferStart, Select::Move)),
                "C-, in {m:?}"
            );
            assert_eq!(
                lookup(m, None, &key(KeyCode::Char('<'), KeyModifiers::CONTROL)),
                Some(Command::Move(Motion::BufferStart, Select::Move)),
                "C-< in {m:?}"
            );
            assert_eq!(
                lookup(
                    m,
                    None,
                    &key(
                        KeyCode::Char(','),
                        KeyModifiers::CONTROL | KeyModifiers::SHIFT
                    )
                ),
                Some(Command::Move(Motion::BufferStart, Select::Move)),
                "C-< alt in {m:?}"
            );
            assert_eq!(
                lookup(m, None, &key(KeyCode::Char('.'), KeyModifiers::CONTROL)),
                Some(Command::CodeAction),
                "C-. in {m:?}"
            );
            assert_eq!(
                lookup(
                    m,
                    None,
                    &key(
                        KeyCode::Char('.'),
                        KeyModifiers::CONTROL | KeyModifiers::SHIFT
                    )
                ),
                Some(Command::Move(Motion::BufferEnd, Select::Move)),
                "C-> alt in {m:?}"
            );
            assert_eq!(
                lookup(m, None, &key(KeyCode::Char('>'), KeyModifiers::CONTROL)),
                Some(Command::Move(Motion::BufferEnd, Select::Move)),
                "C-> in {m:?}"
            );
            assert_eq!(
                lookup(m, None, &key(KeyCode::Char('4'), KeyModifiers::CONTROL)),
                Some(Command::Move(Motion::BufferStart, Select::Move)),
                "legacy 0x1c"
            );
            assert_eq!(
                lookup(m, None, &key(KeyCode::Char('6'), KeyModifiers::CONTROL)),
                Some(Command::Move(Motion::BufferEnd, Select::Move)),
                "legacy 0x1e"
            );
        }
    }

    #[test]
    fn code_action_palette_entry_and_name() {
        assert_eq!(command_by_name("code_action"), Some(Command::CodeAction));
        let item = PALETTE_ITEMS
            .iter()
            .find(|p| p.name == "code_action")
            .expect("palette lists code_action");
        assert_eq!(item.cmd, Command::CodeAction);
    }

    #[test]
    fn alt_s_routes_symbols_and_ctrl_o_suspends() {
        assert_eq!(
            lookup(
                Mode::Edit,
                None,
                &key(KeyCode::Char('o'), KeyModifiers::CONTROL)
            ),
            Some(Command::Suspend)
        );
        assert_eq!(
            lookup(
                Mode::Action,
                None,
                &key(KeyCode::Char('o'), KeyModifiers::CONTROL)
            ),
            Some(Command::Suspend)
        );
        assert_eq!(
            lookup(
                Mode::Edit,
                None,
                &key(KeyCode::Char('s'), KeyModifiers::ALT)
            ),
            Some(Command::FileSymbols)
        );
        assert_eq!(
            lookup(
                Mode::Action,
                None,
                &key(KeyCode::Char('s'), KeyModifiers::ALT)
            ),
            Some(Command::FileSymbols)
        );
        assert_eq!(
            lookup(
                Mode::Edit,
                None,
                &key(KeyCode::Char('s'), KeyModifiers::ALT | KeyModifiers::SHIFT)
            ),
            Some(Command::WorkspaceSymbols)
        );
        assert_eq!(
            lookup(
                Mode::Action,
                None,
                &key(KeyCode::Char('s'), KeyModifiers::ALT | KeyModifiers::SHIFT)
            ),
            Some(Command::WorkspaceSymbols)
        );
    }

    #[test]
    fn suspend_is_palette_listed() {
        let item = PALETTE_ITEMS
            .iter()
            .find(|p| p.name == "suspend")
            .expect("palette lists suspend");
        assert_eq!(item.cmd, Command::Suspend);
    }

    #[test]
    fn symbols_are_palette_listed() {
        let file = PALETTE_ITEMS
            .iter()
            .find(|p| p.name == "file_symbols")
            .expect("palette lists file_symbols");
        assert_eq!(file.cmd, Command::FileSymbols);

        let ws = PALETTE_ITEMS
            .iter()
            .find(|p| p.name == "workspace_symbols")
            .expect("palette lists workspace_symbols");
        assert_eq!(ws.cmd, Command::WorkspaceSymbols);
    }

    #[test]
    fn unbound_action_key_is_none_and_reserved_ctrls_unbound() {
        assert_eq!(
            lookup(
                Mode::Action,
                None,
                &key(KeyCode::Char('q'), KeyModifiers::NONE)
            ),
            None
        );
        // Ctrl-\ is now ToggleTerminal
        assert_eq!(
            lookup(
                Mode::Edit,
                None,
                &key(KeyCode::Char('\\'), KeyModifiers::CONTROL)
            ),
            Some(Command::ToggleTerminal)
        );
        assert_eq!(
            lookup(
                Mode::Action,
                None,
                &key(KeyCode::Char('\\'), KeyModifiers::CONTROL)
            ),
            Some(Command::ToggleTerminal)
        );
    }

    #[test]
    fn action_selection_bindings() {
        let m = Mode::Action;
        assert_eq!(
            lookup(m, None, &key(KeyCode::Char(' '), KeyModifiers::NONE)),
            Some(Command::BeginSelectChar)
        );
        assert_eq!(
            lookup(m, None, &key(KeyCode::Char('x'), KeyModifiers::NONE)),
            Some(Command::SelectLine)
        );
        assert_eq!(
            lookup(m, None, &key(KeyCode::Char('X'), KeyModifiers::SHIFT)),
            Some(Command::ExpandLine)
        );
        // x types in Edit mode
        assert_eq!(
            lookup(
                Mode::Edit,
                None,
                &key(KeyCode::Char('x'), KeyModifiers::NONE)
            ),
            Some(Command::InsertChar('x'))
        );
    }

    #[test]
    fn esc_switches_modes() {
        assert_eq!(
            lookup(Mode::Edit, None, &key(KeyCode::Esc, KeyModifiers::NONE)),
            Some(Command::EnterActionMode)
        );
        assert_eq!(
            lookup(Mode::Action, None, &key(KeyCode::Esc, KeyModifiers::NONE)),
            Some(Command::EnterEditMode)
        );
    }

    #[test]
    fn backtab_maps_to_outdent_in_edit_and_action_modes() {
        for mode in [Mode::Edit, Mode::Action] {
            assert_eq!(
                lookup(mode, None, &key(KeyCode::BackTab, KeyModifiers::SHIFT)),
                Some(Command::Outdent)
            );
            assert_eq!(
                lookup(mode, None, &key(KeyCode::BackTab, KeyModifiers::NONE)),
                Some(Command::Outdent)
            );
            assert_eq!(
                lookup(mode, None, &key(KeyCode::Tab, KeyModifiers::SHIFT)),
                Some(Command::Outdent)
            );
            assert_eq!(
                lookup(mode, None, &key(KeyCode::Char('\t'), KeyModifiers::SHIFT)),
                Some(Command::Outdent)
            );
        }
        assert_eq!(command_by_name("outdent"), Some(Command::Outdent));
    }

    #[test]
    fn arrows_move_in_both_modes_shift_extends() {
        for m in [Mode::Edit, Mode::Action] {
            assert_eq!(
                lookup(m, None, &key(KeyCode::Left, KeyModifiers::NONE)),
                Some(Command::Move(Motion::Left, Select::Move))
            );
            assert_eq!(
                lookup(m, None, &key(KeyCode::Down, KeyModifiers::SHIFT)),
                Some(Command::Move(Motion::Down, Select::Extend))
            );
        }
    }

    #[test]
    fn specs_cover_letters_chords_and_named_keys() {
        assert_eq!(
            parse_key_spec("x"),
            Ok((KeyCode::Char('x'), KeyModifiers::NONE))
        );
        assert_eq!(
            parse_key_spec("C-q"),
            Ok((KeyCode::Char('q'), KeyModifiers::CONTROL))
        );
        assert_eq!(
            parse_key_spec("A-Left"),
            Ok((KeyCode::Left, KeyModifiers::ALT))
        );
        assert_eq!(
            parse_key_spec("S-Tab"),
            Ok((KeyCode::Tab, KeyModifiers::SHIFT))
        );
        assert_eq!(
            parse_key_spec("C-Space"),
            Ok((KeyCode::Char(' '), KeyModifiers::CONTROL))
        );
        assert_eq!(
            parse_key_spec("PageUp"),
            Ok((KeyCode::PageUp, KeyModifiers::NONE))
        );
    }

    #[test]
    fn hyphen_is_the_remainder_after_known_prefixes() {
        assert_eq!(
            parse_key_spec("-"),
            Ok((KeyCode::Char('-'), KeyModifiers::NONE))
        );
        assert_eq!(
            parse_key_spec("A--"),
            Ok((KeyCode::Char('-'), KeyModifiers::ALT))
        );
        assert_eq!(
            parse_key_spec("C--"),
            Ok((KeyCode::Char('-'), KeyModifiers::CONTROL))
        );
    }

    #[test]
    fn specs_normalize_like_incoming_events() {
        // C-S-q == C-q; bare uppercase == shift+lowercase
        assert_eq!(parse_key_spec("C-S-q"), parse_key_spec("C-q"));
        assert_eq!(parse_key_spec("N"), parse_key_spec("S-n"));
        assert!(parse_key_spec("C-S").is_err() == false); // letters lowercase under C-
    }

    #[test]
    fn bad_specs_are_rejected_with_an_explanation() {
        for bad in ["", "C-", "Hyper-X", "Foo", "C-Foo", "Ab"] {
            let e = parse_key_spec(bad).unwrap_err();
            assert!(
                !e.is_empty() && e.contains(bad),
                "message names {bad:?}: {e}"
            );
        }
    }

    #[test]
    fn canonical_matches_what_crossterm_actually_sends() {
        // Ctrl+S arrives as Char('S') + CONTROL|SHIFT (existing test pins the wire fact)
        let ctrl_s = key(
            KeyCode::Char('S'),
            KeyModifiers::CONTROL | KeyModifiers::SHIFT,
        );
        assert_eq!(canonical(&ctrl_s), parse_key_spec("C-s").unwrap());
        // plain uppercase arrives as Char('N') + SHIFT
        let shift_n = key(KeyCode::Char('N'), KeyModifiers::SHIFT);
        assert_eq!(canonical(&shift_n), parse_key_spec("N").unwrap());
        // alt+left: Left + ALT (verified by the Phase 1 keydebug pty smoke)
        let alt_left = key(KeyCode::Left, KeyModifiers::ALT);
        assert_eq!(canonical(&alt_left), parse_key_spec("A-Left").unwrap());
        // plain 'x' stays plain
        assert_eq!(
            canonical(&key(KeyCode::Char('x'), KeyModifiers::NONE)),
            parse_key_spec("x").unwrap()
        );
    }

    #[test]
    fn named_tokens_are_case_insensitive() {
        // Named tokens must work in any case
        assert_eq!(parse_key_spec("space"), parse_key_spec("Space"));
        assert_eq!(parse_key_spec("TAB"), parse_key_spec("Tab"));
        assert_eq!(parse_key_spec("pageup"), parse_key_spec("PageUp"));
        assert_eq!(parse_key_spec("C-space"), parse_key_spec("C-Space"));
        // But bare uppercase letters still normalize to SHIFT+lowercase
        assert_eq!(parse_key_spec("N"), parse_key_spec("S-n"));
    }
}

#[cfg(test)]
mod task8_tests {
    use super::*;
    use crossterm::event::{KeyCode, KeyEventKind, KeyModifiers};

    fn key(code: KeyCode, mods: KeyModifiers) -> KeyEvent {
        KeyEvent {
            code,
            modifiers: mods,
            kind: KeyEventKind::Press,
            state: crossterm::event::KeyEventState::NONE,
        }
    }

    #[test]
    fn action_find_bindings() {
        let m = Mode::Action;
        assert_eq!(
            lookup(m, None, &key(KeyCode::Char('/'), KeyModifiers::NONE)),
            Some(Command::Find)
        );
        assert_eq!(
            lookup(m, None, &key(KeyCode::Char('n'), KeyModifiers::NONE)),
            Some(Command::FindNext)
        );
        assert_eq!(
            lookup(m, None, &key(KeyCode::Char('N'), KeyModifiers::SHIFT)),
            Some(Command::FindPrev)
        );
    }

    #[test]
    fn action_percent_maps_to_match_bracket() {
        let m = Mode::Action;
        for mods in [KeyModifiers::NONE, KeyModifiers::SHIFT] {
            assert_eq!(
                lookup(m, None, &key(KeyCode::Char('%'), mods)),
                Some(Command::MatchBracket),
                "% with {mods:?}"
            );
        }
        assert_eq!(
            command_by_name("match_bracket"),
            Some(Command::MatchBracket)
        );
        assert!(PALETTE_ITEMS.iter().any(|it| it.name == "match_bracket"
            && it.cmd == Command::MatchBracket
            && it.default_hint == Some("%")));
    }

    #[test]
    fn action_question_maps_to_help() {
        assert_eq!(
            lookup(
                Mode::Action,
                None,
                &key(KeyCode::Char('?'), KeyModifiers::NONE),
            ),
            Some(Command::Help)
        );
        assert_eq!(
            lookup(
                Mode::Action,
                None,
                &key(KeyCode::Char('?'), KeyModifiers::SHIFT),
            ),
            Some(Command::Help)
        );
        assert_eq!(
            lookup(
                Mode::Action,
                None,
                &key(KeyCode::Char('/'), KeyModifiers::SHIFT),
            ),
            Some(Command::Help)
        );
        assert_eq!(
            lookup(
                Mode::Edit,
                None,
                &key(KeyCode::Char('?'), KeyModifiers::NONE),
            ),
            Some(Command::InsertChar('?'))
        );
        assert_eq!(
            lookup_with(
                &KeyMap::new(),
                Mode::Action,
                None,
                &key(KeyCode::Char('/'), KeyModifiers::SHIFT),
            ),
            Some(Command::Help)
        );
        assert_eq!(command_by_name("help"), Some(Command::Help));
        assert!(PALETTE_ITEMS.iter().any(|it| it.name == "help"
            && it.cmd == Command::Help
            && it.default_hint == Some("?")));
        assert_eq!(PALETTE_ITEMS.last().map(|it| it.name), Some("help"));
    }

    #[test]
    fn action_undo_redo_bindings() {
        let m = Mode::Action;
        assert_eq!(
            lookup(m, None, &key(KeyCode::Char('u'), KeyModifiers::NONE)),
            Some(Command::Undo)
        );
        assert_eq!(
            lookup(m, None, &key(KeyCode::Char('U'), KeyModifiers::SHIFT)),
            Some(Command::Redo)
        );
        // u types in Edit mode
        assert_eq!(
            lookup(
                Mode::Edit,
                None,
                &key(KeyCode::Char('u'), KeyModifiers::NONE)
            ),
            Some(Command::InsertChar('u'))
        );
    }

    #[test]
    fn prompt_decode_owns_keyboard() {
        assert_eq!(
            lookup_prompt(&key(KeyCode::Char('e'), KeyModifiers::NONE)),
            Some(Command::PromptChar('e'))
        );
        assert_eq!(
            lookup_prompt(&key(KeyCode::Char('E'), KeyModifiers::SHIFT)),
            Some(Command::PromptChar('E'))
        );
        assert_eq!(
            lookup_prompt(&key(KeyCode::Enter, KeyModifiers::NONE)),
            Some(Command::PromptSubmit)
        );
        assert_eq!(
            lookup_prompt(&key(KeyCode::Esc, KeyModifiers::NONE)),
            Some(Command::PromptCancel)
        );
        assert_eq!(
            lookup_prompt(&key(KeyCode::Backspace, KeyModifiers::NONE)),
            Some(Command::PromptBackspace)
        );
        assert_eq!(
            lookup_prompt(&key(KeyCode::Tab, KeyModifiers::NONE)),
            Some(Command::PromptCycle)
        );
        // Ctrl-C in a confirm prompt must NOT quit: it cancels
        assert_eq!(
            lookup_prompt(&key(KeyCode::Char('c'), KeyModifiers::CONTROL)),
            Some(Command::PromptCancel)
        );
    }
}

#[cfg(test)]
mod task6_tests {
    use super::*;
    use crossterm::event::{KeyCode, KeyEventKind, KeyModifiers};

    fn key(code: KeyCode, mods: KeyModifiers) -> KeyEvent {
        KeyEvent {
            code,
            modifiers: mods,
            kind: KeyEventKind::Press,
            state: crossterm::event::KeyEventState::NONE,
        }
    }

    #[test]
    fn action_word_jump_and_capture_bindings() {
        let m = Mode::Action;
        assert_eq!(
            lookup(m, None, &key(KeyCode::Char('w'), KeyModifiers::NONE)),
            Some(Command::Move(Motion::WordForward, Select::Move))
        );
        assert_eq!(
            lookup(m, None, &key(KeyCode::Char('b'), KeyModifiers::NONE)),
            Some(Command::Move(Motion::WordBackward, Select::Move))
        );
        assert_eq!(
            lookup(m, None, &key(KeyCode::Char('f'), KeyModifiers::NONE)),
            Some(Command::JumpCharCapture { backward: false })
        );
        assert_eq!(
            lookup(m, None, &key(KeyCode::Char('F'), KeyModifiers::SHIFT)),
            Some(Command::JumpCharCapture { backward: true })
        );
        assert_eq!(
            lookup(m, None, &key(KeyCode::Char('-'), KeyModifiers::ALT)),
            Some(Command::ObjectPrefix)
        );
        // w still types in Edit mode
        assert_eq!(
            lookup(
                Mode::Edit,
                None,
                &key(KeyCode::Char('w'), KeyModifiers::NONE)
            ),
            Some(Command::InsertChar('w'))
        );
    }

    #[test]
    fn mark_prefixes_capture_their_label() {
        // m <char> sets a mark, ' <char> jumps to one; labels are any char.
        assert_eq!(
            lookup(Mode::Action, None, &key(KeyCode::Char('m'), KeyModifiers::NONE)),
            Some(Command::MarkCapture { set: true })
        );
        assert_eq!(
            lookup(Mode::Action, None, &key(KeyCode::Char('\''), KeyModifiers::NONE)),
            Some(Command::MarkCapture { set: false })
        );
        assert_eq!(
            lookup(
                Mode::Action,
                Some(Pending::MarkSet),
                &key(KeyCode::Char('a'), KeyModifiers::NONE)
            ),
            Some(Command::SetMark('a'))
        );
        assert_eq!(
            lookup(
                Mode::Action,
                Some(Pending::MarkJump),
                &key(KeyCode::Char('Q'), KeyModifiers::SHIFT)
            ),
            Some(Command::JumpMark('Q'))
        );
        assert_eq!(
            command_by_name("set_mark"),
            Some(Command::MarkCapture { set: true })
        );
        assert_eq!(
            command_by_name("jump_mark"),
            Some(Command::MarkCapture { set: false })
        );
    }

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

    #[test]
    fn pending_capture_completes() {
        assert_eq!(
            lookup(
                Mode::Action,
                Some(Pending::JumpForward),
                &key(KeyCode::Char(')'), KeyModifiers::NONE)
            ),
            Some(Command::JumpToChar {
                ch: ')',
                backward: false
            })
        );
        assert_eq!(
            lookup(
                Mode::Action,
                Some(Pending::JumpBackward),
                &key(KeyCode::Char('('), KeyModifiers::NONE)
            ),
            Some(Command::JumpToChar {
                ch: '(',
                backward: true
            })
        );
        assert_eq!(
            lookup(
                Mode::Action,
                Some(Pending::Object),
                &key(KeyCode::Char('('), KeyModifiers::NONE)
            ),
            Some(Command::SelectObject('('))
        );
        assert_eq!(
            lookup(
                Mode::Action,
                Some(Pending::JumpForward),
                &key(KeyCode::Esc, KeyModifiers::NONE)
            ),
            None,
            "Esc cancels pending"
        );
    }

    #[test]
    fn ctrl_b_and_ctrl_p_open_the_sidebar() {
        // Ctrl-P replaces the old open prompt
        assert_eq!(
            lookup(
                Mode::Edit,
                None,
                &key(KeyCode::Char('b'), KeyModifiers::CONTROL)
            ),
            Some(Command::OpenSidebarTree)
        );
        assert_eq!(
            lookup(
                Mode::Action,
                None,
                &key(
                    KeyCode::Char('B'),
                    KeyModifiers::CONTROL | KeyModifiers::SHIFT
                )
            ),
            Some(Command::OpenSidebarTree)
        );
        assert_eq!(
            lookup(
                Mode::Edit,
                None,
                &key(KeyCode::Char('p'), KeyModifiers::CONTROL)
            ),
            Some(Command::OpenSidebarPicker)
        );
        assert_eq!(
            lookup(
                Mode::Action,
                None,
                &key(
                    KeyCode::Char('P'),
                    KeyModifiers::CONTROL | KeyModifiers::SHIFT
                )
            ),
            Some(Command::OpenSidebarPicker)
        );
    }

    #[test]
    fn global_search_chords() {
        // Alt-F (works on every terminal incl. legacy ESC-f) and C-S-f
        // (kitty-enhanced only, like C-S-w); plain C-f stays Find.
        assert_eq!(
            lookup(
                Mode::Edit,
                None,
                &key(KeyCode::Char('f'), KeyModifiers::ALT)
            ),
            Some(Command::GlobalSearch)
        );
        assert_eq!(
            lookup(
                Mode::Action,
                None,
                &key(KeyCode::Char('f'), KeyModifiers::ALT)
            ),
            Some(Command::GlobalSearch)
        );
        assert_eq!(
            lookup(
                Mode::Edit,
                None,
                &key(
                    KeyCode::Char('F'),
                    KeyModifiers::CONTROL | KeyModifiers::SHIFT
                )
            ),
            Some(Command::GlobalSearch)
        );
        assert_eq!(
            lookup(
                Mode::Edit,
                None,
                &key(KeyCode::Char('f'), KeyModifiers::CONTROL)
            ),
            Some(Command::Find)
        );
        assert_eq!(
            lookup_sidebar(&key(
                KeyCode::Char('F'),
                KeyModifiers::CONTROL | KeyModifiers::SHIFT
            )),
            Some(Command::GlobalSearch)
        );
        assert_eq!(
            command_by_name("global_search"),
            Some(Command::GlobalSearch)
        );
    }

    #[test]
    fn sidebar_owns_the_keyboard_when_open() {
        let s = |code: KeyCode, mods: KeyModifiers| lookup_sidebar(&key(code, mods));
        assert_eq!(
            s(KeyCode::Esc, KeyModifiers::NONE),
            Some(Command::SidebarCancel)
        );
        assert_eq!(
            s(KeyCode::Enter, KeyModifiers::NONE),
            Some(Command::SidebarSubmit)
        );
        assert_eq!(
            s(KeyCode::Backspace, KeyModifiers::NONE),
            Some(Command::SidebarBackspace)
        );
        assert_eq!(
            s(KeyCode::Char('a'), KeyModifiers::NONE),
            Some(Command::SidebarInput('a'))
        );
        assert_eq!(
            s(KeyCode::Up, KeyModifiers::NONE),
            Some(Command::SidebarMove(Motion::Up))
        );
        assert_eq!(
            s(KeyCode::Down, KeyModifiers::NONE),
            Some(Command::SidebarMove(Motion::Down))
        );
        assert_eq!(
            s(KeyCode::PageUp, KeyModifiers::NONE),
            Some(Command::SidebarMove(Motion::PageUp))
        );
        assert_eq!(
            s(KeyCode::PageDown, KeyModifiers::NONE),
            Some(Command::SidebarMove(Motion::PageDown))
        );
        assert_eq!(
            s(KeyCode::Home, KeyModifiers::NONE),
            Some(Command::SidebarMove(Motion::LineStart))
        );
        assert_eq!(
            s(KeyCode::End, KeyModifiers::NONE),
            Some(Command::SidebarMove(Motion::LineEnd))
        );
        // left/right expand/collapse the selected dir
        assert_eq!(
            s(KeyCode::Right, KeyModifiers::NONE),
            Some(Command::SidebarExpand)
        );
        assert_eq!(
            s(KeyCode::Left, KeyModifiers::NONE),
            Some(Command::SidebarCollapseOrParent)
        );
        // Ctrl-R rescans, Ctrl-F opens find
        assert_eq!(
            s(KeyCode::Char('r'), KeyModifiers::CONTROL),
            Some(Command::SidebarRefresh)
        );
        assert_eq!(
            s(KeyCode::Char('f'), KeyModifiers::CONTROL),
            Some(Command::Find)
        );
        // Tab toggles expand; Alt+Enter selects-as-root; Enter unchanged
        assert_eq!(
            s(KeyCode::Tab, KeyModifiers::NONE),
            Some(Command::SidebarToggleExpand)
        );
        assert_eq!(
            s(KeyCode::Enter, KeyModifiers::ALT),
            Some(Command::SidebarSetRoot)
        );
        assert_eq!(
            s(KeyCode::Enter, KeyModifiers::NONE),
            Some(Command::SidebarSubmit),
            "Tab must not steal Enter"
        );
    }

    #[test]
    fn alt_arrows_resize_the_sidebar() {
        assert_eq!(
            lookup_sidebar(&key(KeyCode::Left, KeyModifiers::ALT)),
            Some(Command::ResizeSidebar(-2))
        );
        assert_eq!(
            lookup_sidebar(&key(KeyCode::Right, KeyModifiers::ALT)),
            Some(Command::ResizeSidebar(2))
        );
        // resize also works when the key arrives while the editor has focus
        assert_eq!(
            lookup(Mode::Edit, None, &key(KeyCode::Left, KeyModifiers::ALT)),
            Some(Command::ResizeSidebar(-2))
        );
        assert_eq!(
            lookup(Mode::Action, None, &key(KeyCode::Right, KeyModifiers::ALT)),
            Some(Command::ResizeSidebar(2))
        );
    }

    #[test]
    fn alt_up_down_move_lines() {
        // Keymap emits line-move commands; App resizes the terminal instead
        // when the terminal pane is visible (issue #85).
        assert_eq!(
            lookup(Mode::Edit, None, &key(KeyCode::Up, KeyModifiers::ALT)),
            Some(Command::MoveLineUp)
        );
        assert_eq!(
            lookup(Mode::Action, None, &key(KeyCode::Down, KeyModifiers::ALT)),
            Some(Command::MoveLineDown)
        );
    }
}

#[cfg(test)]
mod task5_tests {
    use super::*;
    use crate::config;
    use crossterm::event::{KeyCode, KeyEventKind, KeyModifiers};

    fn key(code: KeyCode, mods: KeyModifiers) -> KeyEvent {
        KeyEvent {
            code,
            modifiers: mods,
            kind: KeyEventKind::Press,
            state: crossterm::event::KeyEventState::NONE,
        }
    }

    fn overlay(pairs: &[(&str, &str)]) -> KeyMap {
        let mut lines = String::from("[keys]\n");
        for (spec, cmd) in pairs {
            lines.push_str(&format!("{spec:?} = {cmd:?}\n"));
        }
        config::from_str(&lines).unwrap().keys
    }

    #[test]
    fn overlay_beats_defaults_and_none_unbinds() {
        let keys = overlay(&[("C-Space", "select_line"), ("x", "none")]);
        assert_eq!(
            lookup_with(
                &keys,
                Mode::Action,
                None,
                &key(KeyCode::Char(' '), KeyModifiers::CONTROL)
            ),
            Some(Command::SelectLine)
        );
        // unbound default key: nothing, and NO fallthrough to the old command
        assert_eq!(
            lookup_with(
                &keys,
                Mode::Action,
                None,
                &key(KeyCode::Char('x'), KeyModifiers::NONE)
            ),
            Some(Command::Nop)
        );
    }

    #[test]
    fn pending_capture_completes_before_the_overlay() {
        let keys = overlay(&[("q", "save")]);
        // `f` then q must jump to 'q', not run save
        assert_eq!(
            lookup_with(
                &keys,
                Mode::Action,
                Some(Pending::JumpForward),
                &key(KeyCode::Char('q'), KeyModifiers::NONE)
            ),
            Some(Command::JumpToChar {
                ch: 'q',
                backward: false
            })
        );
    }

    #[test]
    fn normalized_specs_match_real_events() {
        let keys = overlay(&[("C-S-q", "save"), ("N", "redo")]);
        // Ctrl+Q on a real terminal is Char('Q')+CONTROL|SHIFT, matching C-S-q spelling
        assert_eq!(
            lookup_with(
                &keys,
                Mode::Edit,
                None,
                &key(
                    KeyCode::Char('Q'),
                    KeyModifiers::CONTROL | KeyModifiers::SHIFT
                )
            ),
            Some(Command::Save)
        );
        assert_eq!(
            lookup_with(
                &keys,
                Mode::Action,
                None,
                &key(KeyCode::Char('N'), KeyModifiers::SHIFT)
            ),
            Some(Command::Redo)
        );
    }
}

#[cfg(test)]
mod buffer_cycle_tests {
    use super::*;
    use crossterm::event::{KeyCode, KeyEventKind, KeyModifiers};

    fn key(code: KeyCode, mods: KeyModifiers) -> KeyEvent {
        KeyEvent {
            code,
            modifiers: mods,
            kind: KeyEventKind::Press,
            state: crossterm::event::KeyEventState::NONE,
        }
    }

    #[test]
    fn alt_letter_buffer_cycling_in_both_modes_and_sidebar() {
        // Alt+[ / Alt+] removed: ESC[ / ESC] are CSI/OSC sequence starts that
        // terminal parsers swallow; Alt+letters are unambiguous.
        assert_eq!(
            lookup(
                Mode::Edit,
                None,
                &key(KeyCode::Char('h'), KeyModifiers::ALT)
            ),
            Some(Command::PrevBuffer)
        );
        assert_eq!(
            lookup(
                Mode::Edit,
                None,
                &key(KeyCode::Char('l'), KeyModifiers::ALT)
            ),
            Some(Command::NextBuffer)
        );
        assert_eq!(
            lookup(
                Mode::Action,
                None,
                &key(KeyCode::Char('h'), KeyModifiers::ALT)
            ),
            Some(Command::PrevBuffer)
        );
        assert_eq!(
            lookup(
                Mode::Action,
                None,
                &key(KeyCode::Char('l'), KeyModifiers::ALT)
            ),
            Some(Command::NextBuffer)
        );
        assert_eq!(
            lookup(
                Mode::Action,
                None,
                &key(KeyCode::Char(']'), KeyModifiers::ALT)
            ),
            Some(Command::NextBuffer)
        );
        assert_eq!(
            lookup_sidebar(&key(KeyCode::Char('l'), KeyModifiers::ALT)),
            Some(Command::NextBuffer)
        );
        // Alt-] stays as a best-effort alias (works in crossterm pty, not all terminals)
    }

    #[test]
    fn buffer_cycle_command_names_resolve() {
        assert_eq!(command_by_name("next_buffer"), Some(Command::NextBuffer));
        assert_eq!(command_by_name("prev_buffer"), Some(Command::PrevBuffer));
    }

    #[test]
    fn command_palette_trigger() {
        for m in [Mode::Edit, Mode::Action] {
            assert_eq!(
                lookup(m, None, &key(KeyCode::Char('t'), KeyModifiers::CONTROL)),
                Some(Command::CommandPalette),
                "C-t opens the palette in every mode"
            );
        }
        // sidebar: global Ctrl table reaches it too
        assert_eq!(
            lookup_sidebar(&key(KeyCode::Char('t'), KeyModifiers::CONTROL)),
            Some(Command::CommandPalette)
        );
        // names resolve for [keys] remapping
        assert_eq!(
            command_by_name("command_palette"),
            Some(Command::CommandPalette)
        );
        assert_eq!(command_by_name("save_as"), Some(Command::SaveAsPrompt));
    }
}

#[cfg(test)]
mod task7_lsp_tests {
    use super::*;
    use crossterm::event::{KeyCode, KeyEventKind, KeyModifiers};

    fn key(code: KeyCode, mods: KeyModifiers) -> KeyEvent {
        KeyEvent {
            code,
            modifiers: mods,
            kind: KeyEventKind::Press,
            state: crossterm::event::KeyEventState::NONE,
        }
    }

    #[test]
    fn ctrl_bracket_fires_goto_def_in_both_modes() {
        // Ctrl-] arrives as Char(']')+CONTROL (0x1D on most terminals)
        let k = key(KeyCode::Char(']'), KeyModifiers::CONTROL);
        assert_eq!(lookup(Mode::Edit, None, &k), Some(Command::GotoDef));
        assert_eq!(lookup(Mode::Action, None, &k), Some(Command::GotoDef));
        // ...and as Char('5')+CONTROL on NON-kitty terminals (crossterm maps the
        // 0x1d byte to '5'+CTRL; pty-probed 2026-11-04)
        let k5 = key(KeyCode::Char('5'), KeyModifiers::CONTROL);
        assert_eq!(lookup(Mode::Edit, None, &k5), Some(Command::GotoDef));
        assert_eq!(lookup(Mode::Action, None, &k5), Some(Command::GotoDef));
    }

    #[test]
    fn ctrl_g_starts_goto_prefix_in_both_modes() {
        // Ctrl-G (byte 0x07, pty-probed as Char('g')+CONTROL) starts the same
        // g-prefix capture from ANY mode, so Ctrl-G d / Ctrl-G o work in Edit.
        let k = key(KeyCode::Char('g'), KeyModifiers::CONTROL);
        assert_eq!(lookup(Mode::Edit, None, &k), Some(Command::GotoPrefix));
        assert_eq!(lookup(Mode::Action, None, &k), Some(Command::GotoPrefix));
        let k_shift = key(
            KeyCode::Char('G'),
            KeyModifiers::CONTROL | KeyModifiers::SHIFT,
        );
        assert_eq!(
            lookup(Mode::Edit, None, &k_shift),
            Some(Command::GotoPrefix),
            "kitty Ctrl-Shift-G"
        );
        // The capture resolves in Edit mode too (pending wins over InsertChar).
        assert_eq!(
            lookup(
                Mode::Edit,
                Some(Pending::GotoPrefix),
                &key(KeyCode::Char('d'), KeyModifiers::NONE)
            ),
            Some(Command::GotoDef)
        );
        assert_eq!(
            lookup(
                Mode::Edit,
                Some(Pending::GotoPrefix),
                &key(KeyCode::Char('o'), KeyModifiers::NONE)
            ),
            Some(Command::JumpBack)
        );
    }

    #[test]
    fn action_g_enters_goto_prefix() {
        assert_eq!(
            lookup(
                Mode::Action,
                None,
                &key(KeyCode::Char('g'), KeyModifiers::NONE)
            ),
            Some(Command::GotoPrefix)
        );
        // g types in Edit mode
        assert_eq!(
            lookup(
                Mode::Edit,
                None,
                &key(KeyCode::Char('g'), KeyModifiers::NONE)
            ),
            Some(Command::InsertChar('g'))
        );
    }

    #[test]
    fn goto_prefix_d_and_o_and_cancel() {
        // After GotoPrefix, d → GotoDef, o → JumpBack, other → None (cancel)
        assert_eq!(
            lookup(
                Mode::Action,
                Some(Pending::GotoPrefix),
                &key(KeyCode::Char('d'), KeyModifiers::NONE)
            ),
            Some(Command::GotoDef)
        );
        assert_eq!(
            lookup(
                Mode::Action,
                Some(Pending::GotoPrefix),
                &key(KeyCode::Char('o'), KeyModifiers::NONE)
            ),
            Some(Command::JumpBack)
        );
        assert_eq!(
            lookup(
                Mode::Action,
                Some(Pending::GotoPrefix),
                &key(KeyCode::Char('x'), KeyModifiers::NONE)
            ),
            None,
            "any other char cancels"
        );
        assert_eq!(
            lookup(
                Mode::Action,
                Some(Pending::GotoPrefix),
                &key(KeyCode::Esc, KeyModifiers::NONE)
            ),
            None,
            "Esc cancels"
        );
    }

    #[test]
    fn goto_def_jump_back_names_resolve() {
        assert_eq!(command_by_name("goto_def"), Some(Command::GotoDef));
        assert_eq!(command_by_name("jump_back"), Some(Command::JumpBack));
    }

    #[test]
    fn goto_prefix_g_launches_lazygit() {
        // Ctrl-G g and action-mode g g: third arm of the goto prefix.
        assert_eq!(
            lookup(
                Mode::Action,
                Some(Pending::GotoPrefix),
                &key(KeyCode::Char('g'), KeyModifiers::NONE)
            ),
            Some(Command::OpenLazygit),
            "g g opens the lazygit overlay"
        );
    }

    #[test]
    fn lazygit_palette_entry_and_name() {
        let item = PALETTE_ITEMS
            .iter()
            .find(|p| p.name == "lazygit")
            .expect("palette lists lazygit");
        assert_eq!(item.cmd, Command::OpenLazygit);
        assert_eq!(item.default_hint, Some("C-g g"));
        assert_eq!(command_by_name("lazygit"), Some(Command::OpenLazygit));
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn platform_defaults_macos_has_native_keybindings() {
        let defaults = default_keymap_for_platform();

        // Verify core macOS commands are present with SUPER modifier (Cmd-key in kitty protocol)
        assert_eq!(
            defaults.get(&(KeyCode::Char('s'), KeyModifiers::SUPER)),
            Some(&Some(Command::Save)),
            "Cmd-S should map to Save on macOS (SUPER modifier for kitty protocol)"
        );
        assert_eq!(
            defaults.get(&(KeyCode::Char('q'), KeyModifiers::SUPER)),
            Some(&Some(Command::Quit)),
            "Cmd-Q should map to Quit on macOS"
        );
        assert_eq!(
            defaults.get(&(KeyCode::Char('p'), KeyModifiers::SUPER)),
            Some(&Some(Command::OpenSidebarPicker)),
            "Cmd-P should map to file picker on macOS"
        );
        assert_eq!(
            defaults.get(&(KeyCode::Char('f'), KeyModifiers::SUPER)),
            Some(&Some(Command::Find)),
            "Cmd-F should map to Find on macOS"
        );
    }

    #[test]
    #[cfg(not(target_os = "macos"))]
    fn platform_defaults_linux_windows_use_lookup_defaults() {
        let defaults = default_keymap_for_platform();
        // Linux/Windows return empty map; the built-in lookup() provides defaults
        assert!(
            defaults.is_empty(),
            "Linux/Windows should use empty map (built-in lookup defaults)"
        );
    }
}
