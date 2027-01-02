use crate::document::Diag;
use crate::picker::{FuzzyMatcher, subsequence_match, subsequence_score};
use crate::tree::TreeItem;
use std::cell::RefCell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use crate::symbols::LspSymbol;
use std::time::Instant;

pub const MIN_WIDTH: u16 = 10;
pub const MAX_WIDTH: u16 = 50;

/// File symbols from current buffer
#[derive(Debug, Clone)]
pub struct FileSymbolState {
    pub items: Vec<TreeItem>,
    pub symbols: Vec<LspSymbol>,
    pub cursor: usize,
    pub truncated: bool,
    pub cached_doc_uri: String,
}

impl FileSymbolState {
    pub fn new() -> Self {
        Self {
            items: Vec::new(),
            symbols: Vec::new(),
            cursor: 0,
            truncated: false,
            cached_doc_uri: String::new(),
        }
    }
    
    pub fn selected_symbol(&self) -> Option<&LspSymbol> {
        self.symbols.get(self.cursor)
    }
}

/// Workspace symbols with query filtering
#[derive(Debug, Clone)]
pub struct WorkspaceSymbolState {
    pub items: Vec<TreeItem>,
    pub symbols: Vec<LspSymbol>,
    pub cursor: usize,
    pub truncated: bool,
    pub query: String,
    pub pending: bool,
    pub last_query_time: Instant,
}

impl WorkspaceSymbolState {
    pub fn new() -> Self {
        Self {
            items: Vec::new(),
            symbols: Vec::new(),
            cursor: 0,
            truncated: false,
            query: String::new(),
            pending: false,
            last_query_time: Instant::now(),
        }
    }
    
    pub fn selected_symbol(&self) -> Option<&LspSymbol> {
        self.symbols.get(self.cursor)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SidebarMode {
    TreeBrowser,
    FuzzyPicker,
    /// Global search results (#15): rows come from streaming rg hits, fed by
    /// App::search_pump; the input line IS the rg query (no local filtering).
    SearchResults,
    /// LSP diagnostics for the current buffer (issue #10 slice).
    Diagnostics,
    FileSymbols,
    WorkspaceSymbols,
}

#[derive(Debug, Clone)]
pub struct TreeState {
    pub items: Vec<TreeItem>,
    pub expanded: HashSet<PathBuf>,
    /// #12: dirs whose CHILDREN are already in `items` (lazy per-directory
    /// scan: open lists the root, expanding a dir lists just that level).
    /// Re-expanding a collapsed dir never rescans; Ctrl-R rebuilds the set.
    pub scanned: HashSet<PathBuf>,
    /// Unreadable dirs + broken symlinks counted so far (status line).
    pub skipped: usize,
}

/// Search rows: `items` is the display/hit-test mirror of `hits` (same order,
/// 1:1) so the shared row machinery (rows/ranges/cursor/hit-test) works
/// unchanged; `search_hit` maps a row back to line/col for the jump.
#[derive(Debug, Clone)]
pub struct SearchState {
    pub items: Vec<TreeItem>,
    pub hits: Vec<crate::search::SearchHit>,
    pub truncated: bool,
}

/// Diagnostics rows: `items` is the display/hit-test mirror of `diags`
/// (same order, 1:1) so the shared row machinery works unchanged.
#[derive(Debug, Clone)]
pub struct DiagnosticState {
    pub items: Vec<TreeItem>,
    pub diags: Vec<Diag>,
}

pub struct Sidebar {
    pub mode: SidebarMode,
    pub width: u16,
    pub cursor: usize,
    pub input: String,
    pub tree_state: Option<TreeState>,
    pub matcher: Option<FuzzyMatcher>,
    /// Filtered-view rows as INDICES into the mode's item list (picker:
    /// matcher.items, tree: tree_state.items). None = unfiltered tree view.
    rows: Option<Vec<usize>>,
    /// Cached expand/collapse-view rows (indices into tree_state.items);
    /// invalidated by anything that mutates `expanded`. Recomputing only on
    /// expand/collapse (not per cursor move/frame) is the perf fix from
    /// 2026-11-05: an 18k-item tree used to rebuild + alloc-probe every call.
    tree_view: RefCell<Option<Vec<usize>>>,
    /// Matched byte offsets per row of `rows` (for underlines); empty vec per
    /// row when the row has no name-level hit.
    ranges: Vec<Vec<usize>>,
    /// Virtual ".." row that leads an absolute-path tree: Enter on it makes
    /// the parent the new root.
    root_dot_item: Option<TreeItem>,
    /// Search-mode state (Some iff mode == SearchResults).
    search_state: Option<SearchState>,
    /// File symbols state (Some iff mode == FileSymbols).
    pub file_symbol_state: Option<FileSymbolState>,
    /// Workspace symbols state (Some iff mode == WorkspaceSymbols).
    pub workspace_symbol_state: Option<WorkspaceSymbolState>,
    /// Diagnostics state (Some iff mode == Diagnostics).
    pub diagnostic_state: Option<DiagnosticState>,
}

fn diagnostic_severity_label(severity: u8) -> &'static str {
    match severity {
        1 => "E",
        2 => "W",
        3 => "I",
        4 => "H",
        _ => "?",
    }
}

fn clamp_width(width: u16) -> u16 {
    width.max(MIN_WIDTH).min(MAX_WIDTH)
}

impl Sidebar {
    pub fn new_tree(items: Vec<TreeItem>, width: u16) -> Self {
        // Production trees carry absolute paths; the ".." row targets the
        // parent of the tree root (= parent of any depth-0 item's parent).
        let root_dot_item = items
            .iter()
            .find(|i| i.depth == 0)
            .and_then(|i| i.path.parent())
            .and_then(|root| root.parent())
            .filter(|p| !p.as_os_str().is_empty())
            .map(|p| TreeItem {
                path: p.to_path_buf(),
                is_dir: true,
                depth: 0,
            });
        Sidebar {
            mode: SidebarMode::TreeBrowser,
            width: clamp_width(width),
            cursor: 0,
            input: String::new(),
            tree_state: Some(TreeState {
                items,
                expanded: HashSet::new(),
                scanned: HashSet::new(),
                skipped: 0,
            }),
            matcher: None,
            rows: None,
            tree_view: RefCell::new(None),
            ranges: Vec::new(),
            root_dot_item,
            search_state: None,
            file_symbol_state: None,
            workspace_symbol_state: None,
            diagnostic_state: None,
        }
    }

    pub fn new_picker(items: Vec<TreeItem>, width: u16) -> Self {
        let n = items.len();
        let matcher = FuzzyMatcher::new(items);
        Sidebar {
            mode: SidebarMode::FuzzyPicker,
            width: clamp_width(width),
            cursor: 0,
            input: String::new(),
            tree_state: None,
            matcher: Some(matcher),
            rows: Some((0..n).collect()), // unsorted all; first filter reorders
            tree_view: RefCell::new(None),
            ranges: Vec::new(),
            root_dot_item: None,
            search_state: None,
            file_symbol_state: None,
            workspace_symbol_state: None,
            diagnostic_state: None,
        }
    }

    /// Global search sidebar (#15): empty results until App::search_pump
    /// streams rg hits in via set_search_hits/push_search_hits.
    pub fn new_search(width: u16) -> Self {
        Sidebar {
            mode: SidebarMode::SearchResults,
            width: clamp_width(width),
            cursor: 0,
            input: String::new(),
            tree_state: None,
            matcher: None,
            rows: Some(Vec::new()),
            tree_view: RefCell::new(None),
            ranges: Vec::new(),
            root_dot_item: None,
            search_state: Some(SearchState {
                items: Vec::new(),
                hits: Vec::new(),
                truncated: false,
            }),
            file_symbol_state: None,
            workspace_symbol_state: None,
            diagnostic_state: None,
        }
    }

    /// Diagnostics sidebar for the current buffer (issue #10 slice).
    pub fn new_diagnostics(width: u16) -> Self {
        Sidebar {
            mode: SidebarMode::Diagnostics,
            width: clamp_width(width),
            cursor: 0,
            input: String::new(),
            tree_state: None,
            matcher: None,
            rows: Some(Vec::new()),
            tree_view: RefCell::new(None),
            ranges: Vec::new(),
            root_dot_item: None,
            search_state: None,
            file_symbol_state: None,
            workspace_symbol_state: None,
            diagnostic_state: Some(DiagnosticState {
                items: Vec::new(),
                diags: Vec::new(),
            }),
        }
    }

    /// Symbol browser sidebar (file or workspace symbols)
    pub fn new_symbols(mode: SidebarMode, width: u16) -> Self {
        Sidebar {
            mode,
            width: clamp_width(width),
            cursor: 0,
            input: String::new(),
            tree_state: None,
            matcher: None,
            rows: Some(Vec::new()),
            tree_view: RefCell::new(None),
            ranges: Vec::new(),
            root_dot_item: None,
            search_state: None,
            file_symbol_state: (mode == SidebarMode::FileSymbols).then(FileSymbolState::new),
            workspace_symbol_state: (mode == SidebarMode::WorkspaceSymbols)
                .then(WorkspaceSymbolState::new),
            diagnostic_state: None,
        }
    }

    /// Replace the whole result set (new query).
    pub fn set_search_hits(&mut self, hits: Vec<crate::search::SearchHit>) {
        if let Some(ss) = &mut self.search_state {
            ss.items = hits
                .iter()
                .map(|h| TreeItem {
                    path: h.path.clone(),
                    is_dir: false,
                    depth: 0,
                })
                .collect();
            ss.hits = hits;
            ss.truncated = false;
            self.rows = Some((0..ss.items.len()).collect());
            self.ranges.clear();
            self.cursor = self.cursor.min(ss.items.len().saturating_sub(1));
        }
    }

    /// Append streamed hits; flags truncation once `max` is reached (the app
    /// kills rg at that point).
    pub fn push_search_hits(&mut self, more: Vec<crate::search::SearchHit>, max: usize) {
        let Some(ss) = &mut self.search_state else {
            return;
        };
        for h in more {
            if ss.hits.len() >= max {
                ss.truncated = true;
                break;
            }
            self.rows.get_or_insert_with(Vec::new).push(ss.hits.len());
            ss.hits.push(h);
        }
        ss.items = ss
            .hits
            .iter()
            .map(|h| TreeItem {
                path: h.path.clone(),
                is_dir: false,
                depth: 0,
            })
            .collect();
    }

    /// The hit behind a visible row (accounting for the header row handled by
    /// the caller's own index math: `row` is an index into `rows`).
    pub fn search_hit_at_cursor(&self) -> Option<&crate::search::SearchHit> {
        let ss = self.search_state.as_ref()?;
        let idx = self.rows.as_ref()?.get(self.cursor).copied()?;
        ss.hits.get(idx)
    }

    /// Pre-rendered row label "name:line text…" for the display row `row`
    /// (same index space as `rows`/cursor); the path machinery would only
    /// show the basename.
    pub fn search_label(&self, row: usize) -> Option<String> {
        let ss = self.search_state.as_ref()?;
        let idx = self.rows.as_ref()?.get(row).copied()?;
        let h = ss.hits.get(idx)?;
        let name = h
            .path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| h.path.display().to_string());
        Some(format!("{name}:{} {}", h.line0 + 1, h.text))
    }

    pub fn search_truncated(&self) -> bool {
        self.search_state.as_ref().is_some_and(|ss| ss.truncated)
    }

    pub fn search_hit_count(&self) -> usize {
        self.search_state
            .as_ref()
            .map(|ss| ss.hits.len())
            .unwrap_or(0)
    }

    pub fn set_diags(&mut self, diags: Vec<Diag>) {
        let Some(st) = &mut self.diagnostic_state else {
            return;
        };
        st.diags = diags;
        st.items = st
            .diags
            .iter()
            .map(|d| TreeItem {
                path: PathBuf::from(format!("{}", d.line + 1)),
                is_dir: false,
                depth: 0,
            })
            .collect();
        let term = self.input.clone();
        self.filter_items(&term);
    }

    pub fn diagnostic_count(&self) -> usize {
        self.diagnostic_state
            .as_ref()
            .map(|st| st.diags.len())
            .unwrap_or(0)
    }

    pub fn diagnostic_at_row(&self, row: usize) -> Option<&Diag> {
        let st = self.diagnostic_state.as_ref()?;
        let idx = self.rows.as_ref()?.get(row).copied()?;
        st.diags.get(idx)
    }

    pub fn diagnostic_at_cursor(&self) -> Option<&Diag> {
        self.diagnostic_at_row(self.cursor)
    }

    pub fn diagnostic_label(&self, row: usize) -> Option<String> {
        let st = self.diagnostic_state.as_ref()?;
        let idx = self.rows.as_ref()?.get(row).copied()?;
        let d = st.diags.get(idx)?;
        Some(format!(
            "{} {}:{} {}",
            diagnostic_severity_label(d.severity),
            d.line + 1,
            d.start + 1,
            d.message
        ))
    }

    pub fn symbol_total_count(&self) -> usize {
        match self.mode {
            SidebarMode::FileSymbols => self
                .file_symbol_state
                .as_ref()
                .map(|s| s.symbols.len())
                .unwrap_or(0),
            SidebarMode::WorkspaceSymbols => self
                .workspace_symbol_state
                .as_ref()
                .map(|s| s.symbols.len())
                .unwrap_or(0),
            _ => 0,
        }
    }

    pub fn symbol_at_row(&self, row: usize) -> Option<&LspSymbol> {
        let idx = self.rows.as_ref()?.get(row).copied()?;
        match self.mode {
            SidebarMode::FileSymbols => self.file_symbol_state.as_ref()?.symbols.get(idx),
            SidebarMode::WorkspaceSymbols => self.workspace_symbol_state.as_ref()?.symbols.get(idx),
            _ => None,
        }
    }

    pub fn symbol_at_cursor(&self) -> Option<&LspSymbol> {
        self.symbol_at_row(self.cursor)
    }

    /// The virtual ".." path, when the tree has one (absolute-path roots).
    pub fn root_dot(&self) -> Option<&Path> {
        self.root_dot_item.as_ref().map(|i| i.path.as_path())
    }

    /// Point the ".." row at `root`'s parent (the app knows the real scan
    /// root; this also covers trees with zero items).
    pub fn set_tree_root(&mut self, root: &Path) {
        self.root_dot_item = root
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(|p| TreeItem {
                path: p.to_path_buf(),
                is_dir: true,
                depth: 0,
            });
    }

    fn invalidate_tree_view(&mut self) {
        *self.tree_view.borrow_mut() = None;
    }

    /// Rows of the expand/collapse view, computed once and cached until the
    /// expanded set changes. The `contains(p)` probe is allocation-free
    /// (PathBuf: Borrow<Path>) — the old &p.to_path_buf() cost a PathBuf
    /// alloc per item per call.
    fn ensure_tree_view(&self) {
        if self.tree_view.borrow().is_some() {
            return;
        }
        let rows: Vec<usize> = match &self.tree_state {
            Some(ts) => ts
                .items
                .iter()
                .enumerate()
                .filter(|(_, item)| {
                    item.depth == 0 || item.path.parent().is_some_and(|p| ts.expanded.contains(p))
                })
                .map(|(i, _)| i)
                .collect(),
            None => Vec::new(),
        };
        *self.tree_view.borrow_mut() = Some(rows);
    }

    /// The item list the current mode indexes into via `rows`.
    fn base_items(&self) -> &[TreeItem] {
        match self.mode {
            SidebarMode::FuzzyPicker => match &self.matcher {
                Some(m) => &m.items,
                None => &[],
            },
            SidebarMode::TreeBrowser => match &self.tree_state {
                Some(ts) => &ts.items,
                None => &[],
            },
            SidebarMode::SearchResults => match &self.search_state {
                Some(ss) => &ss.items,
                None => &[],
            },
            SidebarMode::Diagnostics => match &self.diagnostic_state {
                Some(st) => &st.items,
                None => &[],
            },
            SidebarMode::FileSymbols => match &self.file_symbol_state {
                Some(ss) => &ss.items,
                None => &[],
            },
            SidebarMode::WorkspaceSymbols => match &self.workspace_symbol_state {
                Some(ss) => &ss.items,
                None => &[],
            },
        }
    }

    fn row_item(&self, row: usize) -> Option<&TreeItem> {
        match &self.rows {
            Some(rows) => rows.get(row).map(|&i| &self.base_items()[i]),
            None => {
                self.ensure_tree_view();
                self.tree_view
                    .borrow()
                    .as_ref()
                    .and_then(|v| v.get(row))
                    .map(|&i| &self.base_items()[i])
            }
        }
    }

    /// Rows actually on screen: ".." (tree only, always), then either the
    /// filtered view (picker, or tree with non-empty input) or the
    /// expand/collapse-based tree view.
    pub fn visible_items(&self) -> Vec<&TreeItem> {
        let mut out: Vec<&TreeItem> = Vec::new();
        if let Some(rd) = &self.root_dot_item {
            out.push(rd);
        }
        for row in 0..self.filtered_len() {
            if let Some(it) = self.row_item(row) {
                out.push(it);
            }
        }
        out
    }

    /// Row count excluding the ".." row.
    fn filtered_len(&self) -> usize {
        match &self.rows {
            Some(rows) => rows.len(),
            None => {
                self.ensure_tree_view();
                self.tree_view
                    .borrow()
                    .as_ref()
                    .map(|v| v.len())
                    .unwrap_or(0)
            }
        }
    }

    pub fn visible_count(&self) -> usize {
        self.filtered_len() + self.root_dot_item.is_some() as usize
    }

    /// Byte offsets of filter hits per visible row (aligned with
    /// `visible_items()`; empty vec for rows without a name-level hit).
    pub fn match_ranges(&self) -> Vec<Vec<usize>> {
        let vis_n = self.visible_count();
        if self.rows.is_none() {
            return vec![Vec::new(); vis_n];
        }
        let mut out = Vec::with_capacity(vis_n);
        if self.root_dot_item.is_some() {
            out.push(Vec::new());
        }
        out.extend(self.ranges.iter().cloned());
        out.truncate(vis_n);
        out
    }

    pub fn move_cursor(&mut self, delta: i32) {
        let count = self.visible_count();
        if count == 0 {
            self.cursor = 0;
            return;
        }
        let pos = self.cursor as i32 + delta;
        self.cursor = pos.clamp(0, count as i32 - 1) as usize;
    }

    /// #12: splice one lazily-scanned level in right after its dir's row,
    /// keeping `items` an exact prefix of the full-DFS order (the filter's
    /// ancestor trick depends on that). The dir must be freshly scanned —
    /// it can have no existing subtree, so pos+1 is always the right slot.
    /// Appends/splices elsewhere never move rows above the cursor.
    pub fn insert_children(&mut self, dir: &Path, children: Vec<TreeItem>) {
        let Some(ts) = &mut self.tree_state else {
            return;
        };
        let Some(pos) = ts.items.iter().position(|i| i.path == dir && i.is_dir) else {
            return;
        };
        ts.items.splice(pos + 1..pos + 1, children);
        self.invalidate_tree_view();
        if !self.input.is_empty() {
            let term = self.input.clone();
            self.filter_items(&term);
        }
    }

    pub fn toggle_expand_path(&mut self, path: &PathBuf) {
        if let Some(ts) = &mut self.tree_state {
            if !ts.expanded.insert(path.clone()) {
                ts.expanded.remove(path);
            }
            self.invalidate_tree_view();
            self.cursor = self.cursor.min(self.visible_count().saturating_sub(1));
        }
    }

    pub fn expand_path(&mut self, path: &PathBuf) {
        if let Some(ts) = &mut self.tree_state {
            ts.expanded.insert(path.clone());
            self.invalidate_tree_view();
            self.cursor = self.cursor.min(self.visible_count().saturating_sub(1));
        }
    }

    pub fn collapse_or_parent(&mut self, path: &PathBuf) {
        if let Some(ts) = &mut self.tree_state {
            if ts.expanded.remove(path) {
                self.invalidate_tree_view();
                self.cursor = self.cursor.min(self.visible_count().saturating_sub(1));
            } else if let Some(parent) = path.parent() {
                if let Some(pos) = self.visible_items().iter().position(|i| i.path == parent) {
                    self.cursor = pos;
                }
            }
        }
    }

    /// Re-run the filter for both modes: picker keeps score order, the tree
    /// keeps structural (alphabetical) order and the ancestors of matches.
    /// Perf: matches are computed ONCE per item; kept rows store indices (no
    /// TreeItem clones); ancestors ride the scan's DFS order (walk backwards
    /// to successively shallower depths — no path→index HashMap needed).
    pub fn filter_items(&mut self, term: &str) {
        self.input = term.to_string();
        self.ranges.clear();
        match self.mode {
            SidebarMode::FuzzyPicker => {
                let hits = self
                    .matcher
                    .as_ref()
                    .map(|m| m.search_indexed(term))
                    .unwrap_or_default();
                self.rows = Some(hits.iter().map(|(i, _, _)| *i).collect());
                self.ranges = hits.into_iter().map(|(_, _, h)| h).collect();
                self.cursor = 0;
            }
            SidebarMode::TreeBrowser => {
                if term.is_empty() {
                    self.rows = None;
                    self.cursor = self.cursor.min(self.visible_count().saturating_sub(1));
                    return;
                }
                let Some(ts) = &self.tree_state else { return };
                let items = &ts.items;
                let mut keep = vec![false; items.len()];
                let mut hits_buf: Vec<Option<Vec<usize>>> = vec![None; items.len()];
                for (idx, it) in items.iter().enumerate() {
                    let name = it
                        .path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    let hits = subsequence_match(&name, term);
                    let matched = hits.is_some()
                        || subsequence_score(&it.path.to_string_lossy(), term).is_some();
                    if !matched {
                        continue;
                    }
                    keep[idx] = true;
                    hits_buf[idx] = hits.map(|(_, h)| h);
                    // ancestors via DFS order: the nearest preceding item at
                    // each shallower depth is the parent chain.
                    let mut want = it.depth;
                    let mut j = idx;
                    while want > 0 {
                        let target = want - 1;
                        let mut found = false;
                        while j > 0 {
                            j -= 1;
                            if items[j].depth == target {
                                keep[j] = true;
                                found = true;
                                break;
                            }
                            if items[j].depth < target {
                                break;
                            }
                        }
                        if !found {
                            break;
                        }
                        want = target;
                    }
                }
                let mut rows = Vec::new();
                for (idx, kept) in keep.iter().enumerate() {
                    if *kept {
                        rows.push(idx);
                        self.ranges.push(hits_buf[idx].clone().unwrap_or_default());
                    }
                }
                self.rows = Some(rows);
                self.cursor = 0;
            }
            SidebarMode::SearchResults => {
                // rg owns the matching — no local filter. Rows stay an
                // identity view over the streamed hits; App::search_pump
                // watches `input` and re-runs rg (debounced).
                let n = self.search_hit_count();
                self.rows = Some((0..n).collect());
                self.cursor = self.cursor.min(n.saturating_sub(1));
            }
            SidebarMode::Diagnostics => {
                let Some(st) = &self.diagnostic_state else {
                    self.rows = Some(Vec::new());
                    return;
                };
                let needle = term.to_lowercase();
                let rows: Vec<usize> = st
                    .diags
                    .iter()
                    .enumerate()
                    .filter(|(_, d)| {
                        term.is_empty() || d.message.to_lowercase().contains(&needle)
                    })
                    .map(|(idx, _)| idx)
                    .collect();
                self.ranges = vec![Vec::new(); rows.len()];
                self.rows = Some(rows);
                self.cursor = self.cursor.min(self.filtered_len().saturating_sub(1));
            }
            SidebarMode::FileSymbols | SidebarMode::WorkspaceSymbols => {
                let names: Vec<String> = match self.mode {
                    SidebarMode::FileSymbols => self
                        .file_symbol_state
                        .as_ref()
                        .map(|s| {
                            s.symbols
                                .iter()
                                .map(|sym| sym.name.to_lowercase())
                                .collect::<Vec<_>>()
                        })
                        .unwrap_or_default(),
                    SidebarMode::WorkspaceSymbols => self
                        .workspace_symbol_state
                        .as_ref()
                        .map(|s| {
                            s.symbols
                                .iter()
                                .map(|sym| sym.name.to_lowercase())
                                .collect::<Vec<_>>()
                        })
                        .unwrap_or_default(),
                    _ => Vec::new(),
                };

                if term.is_empty() {
                    self.rows = Some((0..names.len()).collect());
                    self.ranges = vec![Vec::new(); names.len()];
                    self.cursor = self.cursor.min(names.len().saturating_sub(1));
                    return;
                }

                let needle = term.to_lowercase();
                let mut scored: Vec<(usize, u32, Vec<usize>, String)> = Vec::new();
                for (idx, name) in names.iter().enumerate() {
                    let (score, hits) = if name == &needle {
                        (1000, (0..needle.len()).collect())
                    } else if name.starts_with(&needle) {
                        (
                            900,
                            (0..needle.len().min(name.len())).collect::<Vec<usize>>(),
                        )
                    } else if name.contains(&needle) {
                        let start = name.find(&needle).unwrap_or(0);
                        (900, (start..start + needle.len()).collect())
                    } else if let Some((subseq, h)) = subsequence_match(name, &needle) {
                        (subseq, h)
                    } else {
                        (0, Vec::new())
                    };
                    if score > 0 {
                        scored.push((idx, score, hits, name.clone()));
                    }
                }
                scored.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.3.cmp(&b.3)));
                self.rows = Some(scored.iter().map(|(i, _, _, _)| *i).collect());
                self.ranges = scored.into_iter().map(|(_, _, h, _)| h).collect();
                self.cursor = self.cursor.min(self.filtered_len().saturating_sub(1));
            }
        }
    }

    pub fn selected_path(&self) -> Option<PathBuf> {
        let offset = self.root_dot_item.is_some() as usize;
        if self.cursor == 0 && self.root_dot_item.is_some() {
            return Some(self.root_dot_item.as_ref().unwrap().path.clone());
        }
        self.row_item(self.cursor - offset).map(|i| i.path.clone())
    }

    pub fn resize(&mut self, delta: i16) {
        self.width = clamp_width((self.width as i16 + delta).max(0) as u16);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::TreeItem;
    use std::path::PathBuf;

    fn items() -> Vec<TreeItem> {
        vec![
            TreeItem {
                path: PathBuf::from("file1.rs"),
                is_dir: false,
                depth: 0,
            },
            TreeItem {
                path: PathBuf::from("dir"),
                is_dir: true,
                depth: 0,
            },
            TreeItem {
                path: PathBuf::from("dir/file2.rs"),
                is_dir: false,
                depth: 1,
            },
        ]
    }

    fn sb_item(path: &str, is_dir: bool, depth: usize) -> TreeItem {
        TreeItem {
            path: PathBuf::from(path),
            is_dir,
            depth,
        }
    }

    #[test]
    fn sidebar_move_cursor_up_down() {
        let mut sidebar = Sidebar::new_tree(items(), 32);
        assert_eq!(sidebar.cursor, 0);
        sidebar.move_cursor(1);
        assert_eq!(sidebar.cursor, 1);
        sidebar.move_cursor(-1);
        assert_eq!(sidebar.cursor, 0);
    }

    #[test]
    fn sidebar_cursor_clamps_to_bounds() {
        let mut sidebar = Sidebar::new_tree(items(), 32);
        sidebar.move_cursor(100);
        assert_eq!(sidebar.cursor, sidebar.visible_items().len() - 1);
        sidebar.move_cursor(-100);
        assert_eq!(sidebar.cursor, 0);
    }

    #[test]
    fn sidebar_toggle_expand_adds_to_expanded_set() {
        let mut sidebar = Sidebar::new_tree(items(), 32);
        let dir = PathBuf::from("dir");
        sidebar.toggle_expand_path(&dir);
        assert!(sidebar.tree_state.as_ref().unwrap().expanded.contains(&dir));
        assert!(
            sidebar
                .visible_items()
                .iter()
                .any(|i| i.path == PathBuf::from("dir/file2.rs"))
        );
        sidebar.toggle_expand_path(&dir);
        assert!(sidebar.tree_state.as_ref().unwrap().expanded.is_empty());
        assert!(
            !sidebar
                .visible_items()
                .iter()
                .any(|i| i.path == PathBuf::from("dir/file2.rs"))
        );
    }

    #[test]
    fn sidebar_selected_path_returns_current_item() {
        let mut sidebar = Sidebar::new_tree(items(), 32);
        sidebar.cursor = 1;
        assert_eq!(sidebar.selected_path(), Some(PathBuf::from("dir")));
    }

    #[test]
    fn sidebar_picker_filter_updates_visible_items() {
        let mut sidebar = Sidebar::new_picker(items(), 32);
        sidebar.filter_items("file1");
        let visible = sidebar.visible_items();
        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0].path, PathBuf::from("file1.rs"));
    }

    #[test]
    fn empty_tree_has_no_rows_and_survives_navigation() {
        // Review Focus: all files ignored -> nothing to pick, Esc path stays clean
        let mut sidebar = Sidebar::new_tree(vec![], 32);
        assert_eq!(sidebar.visible_items().len(), 0);
        sidebar.move_cursor(-5);
        sidebar.move_cursor(5);
        assert_eq!(sidebar.cursor, 0);
        assert_eq!(sidebar.selected_path(), None);
    }

    #[test]
    fn resize_clamps_to_the_spec_bounds() {
        // Review Focus: 10..50 cols, clamped not wrapped
        let mut sidebar = Sidebar::new_tree(vec![], 32);
        sidebar.resize(-1000);
        assert_eq!(sidebar.width, MIN_WIDTH);
        sidebar.resize(1000);
        assert_eq!(sidebar.width, MAX_WIDTH);
        assert_eq!(
            Sidebar::new_tree(vec![], 5).width,
            MIN_WIDTH,
            "constructor clamps too"
        );
        assert_eq!(Sidebar::new_tree(vec![], 9999).width, MAX_WIDTH);
    }

    #[test]
    fn left_arrow_collapses_then_walks_to_parent() {
        let items = vec![sb_item("src", true, 0), sb_item("src/app.rs", false, 1)];
        let mut sb = Sidebar::new_tree(items, 30);
        sb.cursor = 1; // on src/app.rs
        let p = PathBuf::from("src");
        sb.expand_path(&p); // → expands
        assert!(sb.tree_state.as_ref().unwrap().expanded.contains(&p));
        sb.collapse_or_parent(&PathBuf::from("src/app.rs")); // ← on a file: jump to parent row "src"
        assert_eq!(sb.selected_path(), Some(PathBuf::from("src")));
        sb.collapse_or_parent(&p); // ← on an expanded dir: collapse it
        assert!(!sb.tree_state.as_ref().unwrap().expanded.contains(&p));
        assert_eq!(sb.selected_path(), Some(p.clone())); // cursor stays on collapsed dir's row
    }

    #[test]
    fn tree_filter_keeps_matches_and_ancestors_in_tree_order() {
        let mut sb = Sidebar::new_tree(
            vec![
                sb_item("docs", true, 0),
                sb_item("docs/read.md", false, 1),
                sb_item("src", true, 0),
                sb_item("src/main.rs", false, 1),
            ],
            30,
        );
        sb.filter_items("main");
        let vis: Vec<String> = sb
            .visible_items()
            .iter()
            .map(|i| i.path.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            vis,
            vec!["src", "src/main.rs"],
            "ancestor kept, docs pruned: {vis:?}"
        );
        sb.filter_items("");
        let vis2: Vec<String> = sb
            .visible_items()
            .iter()
            .map(|i| i.path.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            vis2,
            vec!["docs", "src"],
            "clearing returns the collapsed view: {vis2:?}"
        );
    }

    #[test]
    fn filter_match_ranges_point_into_the_name() {
        let mut sb = Sidebar::new_tree(
            vec![sb_item("src", true, 0), sb_item("src/main.rs", false, 1)],
            30,
        );
        sb.filter_items("ain");
        let ranges = sb.match_ranges().to_vec();
        assert_eq!(
            ranges.len(),
            sb.visible_items().len(),
            "ranges align with visible rows"
        );
        assert!(
            ranges.iter().next().map(|r| r.is_empty()).unwrap_or(false),
            "ancestor row not underlined"
        );
        let idx = sb
            .visible_items()
            .iter()
            .position(|i| i.path == PathBuf::from("src/main.rs"))
            .unwrap();
        assert_eq!(
            ranges[idx],
            vec![1, 2, 3],
            "\"ain\" at bytes 1..=3 of main.rs"
        );
    }

    #[test]
    fn picker_rows_get_match_ranges_too() {
        let mut sb = Sidebar::new_picker(vec![sb_item("src/main.rs", false, 1)], 30);
        sb.filter_items("ain");
        let ranges = sb.match_ranges().to_vec();
        assert_eq!(ranges.len(), 1);
        assert_eq!(ranges[0], vec![1, 2, 3]);
    }

    #[test]
    fn root_dot_row_leads_the_tree_when_paths_are_absolute() {
        // production trees carry absolute paths; the ".." row must be the
        // first visible row so Enter on it re-roots one level up.
        let root = std::env::temp_dir().join(format!("platypus-rootdot-{}", std::process::id()));
        let items = vec![TreeItem {
            path: root.join("a.rs"),
            is_dir: false,
            depth: 0,
        }];
        let sb = Sidebar::new_tree(items, 30);
        assert_eq!(sb.root_dot(), Some(root.parent().unwrap()));
        assert_eq!(
            sb.visible_items()[0].path,
            root.parent().unwrap(),
            ".. row must be first"
        );
        assert_eq!(
            sb.match_ranges()[0],
            Vec::<usize>::new(),
            "the .. row never underlines"
        );
        // relative-path unit trees (the other tests) show no .. row
        let plain = Sidebar::new_tree(vec![sb_item("a.rs", false, 0)], 30);
        assert_eq!(plain.root_dot(), None);
        assert_eq!(plain.visible_items().len(), 1);
    }

    #[test]
    fn search_mode_push_filter_label_and_cap() {
        use crate::search::SearchHit;
        let hit = |n: usize| SearchHit {
            path: PathBuf::from(format!("/r/f{n}.rs")),
            line0: n,
            col0: 0,
            text: format!("match {n}"),
        };
        let mut sb = Sidebar::new_search(30);
        assert_eq!(sb.visible_count(), 0);
        sb.input = "needle".into();
        sb.push_search_hits(vec![hit(1), hit(2)], 100);
        sb.filter_items("needle"); // no-op re-filter keeps all rows (rg matched)
        assert_eq!(sb.visible_count(), 2);
        assert_eq!(sb.filtered_len(), 2); // NO ".." row in search mode
        assert_eq!(sb.search_label(0).as_deref(), Some("f1.rs:2 match 1")); // 1-based line
        assert_eq!(
            sb.search_hit_at_cursor().unwrap().path,
            PathBuf::from("/r/f1.rs")
        );
        // cap: pushes beyond max flag truncation and drop the extras
        let mut big = Sidebar::new_search(30);
        big.push_search_hits((0..10).map(hit).collect(), 3);
        assert_eq!(big.search_hit_count(), 3);
        assert!(big.search_truncated());
        // set_search_hits replaces wholesale
        big.set_search_hits(vec![hit(9)]);
        assert_eq!(big.search_hit_count(), 1);
        assert!(!big.search_truncated());
    }

    #[test]
    fn symbols_sidebar_initializes_mode_specific_state() {
        let file = Sidebar::new_symbols(SidebarMode::FileSymbols, 30);
        assert_eq!(file.mode, SidebarMode::FileSymbols);
        assert!(file.file_symbol_state.is_some());
        assert!(file.workspace_symbol_state.is_none());

        let ws = Sidebar::new_symbols(SidebarMode::WorkspaceSymbols, 30);
        assert_eq!(ws.mode, SidebarMode::WorkspaceSymbols);
        assert!(ws.workspace_symbol_state.is_some());
        assert!(ws.file_symbol_state.is_none());
    }

    #[test]
    fn diagnostics_sidebar_filters_and_selects_by_rows() {
        use crate::document::Diag;
        let mut sb = Sidebar::new_diagnostics(30);
        sb.set_diags(vec![
            Diag {
                line: 0,
                start: 0,
                end: 1,
                severity: 1,
                message: "missing semicolon".into(),
            },
            Diag {
                line: 3,
                start: 2,
                end: 3,
                severity: 2,
                message: "unused variable".into(),
            },
        ]);

        assert_eq!(sb.visible_count(), 2);
        assert_eq!(sb.diagnostic_at_cursor().map(|d| d.line), Some(0));
        assert_eq!(
            sb.diagnostic_label(1).as_deref(),
            Some("W 4:3 unused variable")
        );

        sb.filter_items("unused");
        assert_eq!(sb.visible_count(), 1);
        assert_eq!(sb.diagnostic_at_cursor().map(|d| d.line), Some(3));
    }

    #[test]
    fn symbols_sidebar_filters_and_selects_by_rows() {
        let mut sb = Sidebar::new_symbols(SidebarMode::FileSymbols, 30);
        let st = sb.file_symbol_state.as_mut().unwrap();
        st.symbols = vec![
            crate::symbols::LspSymbol {
                name: "alpha".into(),
                kind: 12,
                range: (0, 0, 0, 0),
                detail: None,
                container: None,
                uri: None,
            },
            crate::symbols::LspSymbol {
                name: "beta".into(),
                kind: 12,
                range: (1, 0, 1, 0),
                detail: None,
                container: None,
                uri: None,
            },
            crate::symbols::LspSymbol {
                name: "gamma".into(),
                kind: 12,
                range: (2, 0, 2, 0),
                detail: None,
                container: None,
                uri: None,
            },
        ];
        st.items = st
            .symbols
            .iter()
            .map(|s| TreeItem {
                path: PathBuf::from(&s.name),
                is_dir: false,
                depth: 0,
            })
            .collect();

        sb.filter_items("");
        assert_eq!(sb.visible_count(), 3);
        sb.move_cursor(2);
        assert_eq!(sb.symbol_at_cursor().map(|s| s.name.as_str()), Some("gamma"));

        sb.filter_items("gm");
        assert_eq!(sb.visible_count(), 1);
        assert_eq!(sb.symbol_at_cursor().map(|s| s.name.as_str()), Some("gamma"));
    }
}
