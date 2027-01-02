//! Markdown preview (issue #2, native renderer per #109): pulldown-cmark
//! parses, platypus draws styled lines straight into FrameSpans. No external
//! binary, no ANSI round-trip.

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use ratatui::style::{Color, Modifier, Style};

/// Render `source` markdown to plain text wrapped at `width`.
pub fn render_markdown(source: &str, width: usize) -> String {
    render_markdown_styled(source, width).0
}

/// Same render, plus the styling as FrameSpan ranges (the same shape the
/// syntax highlighter feeds the renderer) so the preview buffer shows them.
pub fn render_markdown_styled(
    source: &str,
    width: usize,
) -> (String, Vec<crate::syntax::FrameSpan>) {
    let mut opts = Options::empty();
    opts.insert(Options::ENABLE_TABLES);
    opts.insert(Options::ENABLE_STRIKETHROUGH);
    let mut r = Renderer::new(width.max(1));
    for ev in Parser::new_ext(source, opts) {
        match ev {
            Event::Start(tag) => r.start(tag),
            Event::End(tag) => r.end(tag),
            Event::Text(t) => {
                if r.in_code {
                    r.code_buf.push_str(&t);
                } else {
                    let st = *r.styles.last().unwrap();
                    r.push(t.chars().map(|c| (c, st)));
                }
            }
            Event::Code(t) => r.push(t.chars().map(|c| (c, CODE))),
            Event::SoftBreak => {
                if r.in_code {
                    r.code_buf.push('\n');
                } else {
                    let st = *r.styles.last().unwrap();
                    r.push(std::iter::once((' ', st)));
                }
            }
            Event::HardBreak => {
                let st = *r.styles.last().unwrap();
                r.push(std::iter::once(('\n', st)));
            }
            Event::Rule => {
                r.flush();
                let w = r.width;
                r.emit(
                    &vec![('─', DIM)]
                        .into_iter()
                        .cycle()
                        .take(w)
                        .collect::<Vec<_>>(),
                );
                r.need_blank = true;
            }
            Event::TaskListMarker(checked) => {
                let st = *r.styles.last().unwrap();
                let mark = if checked { "[x] " } else { "[ ] " };
                r.push(mark.chars().map(|c| (c, st)));
            }
            // raw HTML and footnotes are dropped, like any viewer without them
            Event::Html(_)
            | Event::InlineHtml(_)
            | Event::FootnoteReference(_)
            | Event::InlineMath(_)
            | Event::DisplayMath(_) => {}
        }
    }
    r.finish()
}

type Ch = (char, Style);
type Run = (usize, usize, Style);
type Line = (String, Vec<Run>);

const HEAD: Style = Style::new()
    .fg(Color::Indexed(228))
    .add_modifier(Modifier::BOLD);
const CODE: Style = Style::new().fg(Color::Indexed(220));
const LINK: Style = Style::new()
    .fg(Color::Indexed(75))
    .add_modifier(Modifier::UNDERLINED);
const LINK_URL: Style = Style::new()
    .fg(Color::Indexed(245))
    .add_modifier(Modifier::DIM);
const QUOTE: Style = Style::new().add_modifier(Modifier::DIM);
const DIM: Style = Style::new().add_modifier(Modifier::DIM);
const CELL_HEAD: Style = Style::new().add_modifier(Modifier::BOLD);

struct ListLevel {
    start: Option<u64>,
    count: u64,
    marker: Option<String>,
}

struct Table {
    rows: Vec<Vec<Vec<Ch>>>,
    row: Vec<Vec<Ch>>,
    cell: Vec<Ch>,
}

struct Renderer {
    width: usize,
    /// flushed lines: text + styled (from, to, style) char-column runs
    lines: Vec<Line>,
    need_blank: bool,
    quote: usize,
    list: Vec<ListLevel>,
    chars: Vec<Ch>,
    styles: Vec<Style>,
    in_code: bool,
    code_buf: String,
    table: Option<Table>,
    link_stack: Vec<String>,
}

impl Renderer {
    fn new(width: usize) -> Self {
        Renderer {
            width,
            lines: Vec::new(),
            need_blank: false,
            quote: 0,
            list: Vec::new(),
            chars: Vec::new(),
            styles: vec![Style::default()],
            in_code: false,
            code_buf: String::new(),
            table: None,
            link_stack: Vec::new(),
        }
    }

    /// Route inline chars into the table cell or the current block.
    fn push(&mut self, chs: impl Iterator<Item = Ch>) {
        if let Some(t) = self.table.as_mut() {
            t.cell.extend(chs);
        } else {
            self.chars.extend(chs);
        }
    }

    fn push_style(&mut self, add: impl FnOnce(Style) -> Style) {
        let next = add(*self.styles.last().unwrap());
        self.styles.push(next);
    }

    fn prefix(&self) -> Vec<Ch> {
        let mut p: Vec<Ch> = Vec::new();
        for _ in 0..self.quote {
            p.extend("│ ".chars().map(|c| (c, DIM)));
        }
        for (i, lvl) in self.list.iter().enumerate() {
            let s = if i + 1 == self.list.len() {
                lvl.marker.as_deref().unwrap_or("  ")
            } else {
                "  "
            };
            p.extend(s.chars().map(|c| (c, Style::default())));
        }
        p
    }

    /// Wrap one styled char sequence to the width and flush it out.
    fn fill(&mut self, chars: Vec<Ch>) {
        for seg in split_lines(&chars) {
            self.fill_seg(&seg);
        }
    }

    fn fill_seg(&mut self, seg: &[Ch]) {
        if seg.is_empty() {
            return;
        }
        let budget = self.width.saturating_sub(self.prefix_len()).max(1);
        if seg.len() <= budget {
            self.emit(seg);
            return;
        }
        // break at the last space that fits, else hard-break the word
        match seg[..=budget].iter().rposition(|(c, _)| *c == ' ') {
            Some(b) if b > 0 => {
                self.emit(&seg[..b]);
                self.fill_seg(&seg[b + 1..]);
            }
            _ => {
                self.emit(&seg[..budget]);
                self.fill_seg(&seg[budget..]);
            }
        }
    }

    fn prefix_len(&self) -> usize {
        self.prefix().len()
    }

    /// Append prefix + seg as one line; trailing spaces are trimmed in finish().
    fn emit(&mut self, seg: &[Ch]) {
        if seg.is_empty() {
            self.blank();
            return;
        }
        if self.need_blank && !self.lines.is_empty() {
            self.lines.push((String::new(), Vec::new()));
        }
        self.need_blank = false;
        let mut text = String::new();
        let mut runs: Vec<Run> = Vec::new();
        for (c, st) in self.prefix().into_iter().chain(seg.iter().cloned()) {
            let col = text.chars().count();
            text.push(c);
            if st == Style::default() {
                continue;
            }
            match runs.last_mut() {
                Some(r) if r.2 == st && r.1 == col => r.1 += 1,
                _ => runs.push((col, col + 1, st)),
            }
        }
        self.lines.push((text, runs));
    }

    fn blank(&mut self) {
        if self.need_blank && !self.lines.is_empty() {
            self.lines.push((String::new(), Vec::new()));
        }
        self.need_blank = false;
    }

    fn flush(&mut self) {
        let chars = std::mem::take(&mut self.chars);
        self.fill(chars);
    }

    fn start(&mut self, tag: Tag) {
        match tag {
            Tag::Paragraph => {}
            Tag::Heading { .. } => self.push_style(|s| s.patch(HEAD)),
            Tag::BlockQuote(_) => {
                self.quote += 1;
                self.push_style(|s| s.patch(QUOTE));
            }
            Tag::List(start) => {
                self.flush(); // tight items have no Paragraph events: parent text ends here
                if let Some(l) = self.list.last_mut() {
                    l.marker = None; // parent item's text is done
                }
                self.list.push(ListLevel {
                    start,
                    count: 0,
                    marker: None,
                });
            }
            Tag::Item => {
                if let Some(l) = self.list.last_mut() {
                    l.count += 1;
                    l.marker = Some(match l.start {
                        Some(n) => format!("{}. ", n + l.count - 1),
                        None => "• ".to_string(),
                    });
                }
            }
            Tag::CodeBlock(_) => {
                self.in_code = true;
                self.code_buf.clear();
            }
            Tag::Emphasis => self.push_style(|s| s.add_modifier(Modifier::ITALIC)),
            Tag::Strong => self.push_style(|s| s.add_modifier(Modifier::BOLD)),
            Tag::Strikethrough => self.push_style(|s| s.add_modifier(Modifier::CROSSED_OUT)),
            Tag::Link { dest_url, .. } => {
                self.push_style(|s| s.patch(LINK));
                self.link_stack.push(dest_url.into());
            }
            Tag::Image { dest_url, .. } => {
                self.link_stack.push(dest_url.into());
            }
            Tag::Table(_) => {
                self.table = Some(Table {
                    rows: Vec::new(),
                    row: Vec::new(),
                    cell: Vec::new(),
                })
            }
            Tag::TableHead => self.push_style(|s| s.patch(CELL_HEAD)),
            Tag::TableRow | Tag::TableCell => {}
            _ => {} // html blocks, footnotes, definition lists: dropped
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph => {
                self.flush();
                if self.list.is_empty() {
                    self.need_blank = true; // tight list items stay adjacent
                }
            }
            TagEnd::Heading(_) => {
                self.flush();
                self.styles.pop();
                self.need_blank = true;
            }
            TagEnd::BlockQuote(_) => {
                self.flush();
                self.quote -= 1;
                self.styles.pop();
                self.need_blank = true;
            }
            TagEnd::List(_) => {
                self.list.pop();
                self.need_blank = true;
            }
            TagEnd::Item => self.flush(),
            TagEnd::CodeBlock => {
                self.in_code = false;
                let code = std::mem::take(&mut self.code_buf);
                for line in code.lines() {
                    let mut seg: Vec<Ch> = "  ".chars().map(|c| (c, Style::default())).collect();
                    seg.extend(line.chars().map(|c| (c, CODE)));
                    self.emit(&seg);
                }
                self.need_blank = true;
            }
            TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough => {
                self.styles.pop();
            }
            TagEnd::TableHead => {
                // header cells arrive with no TableRow wrapper
                if let Some(t) = self.table.as_mut() {
                    t.rows.push(std::mem::take(&mut t.row));
                }
                self.styles.pop();
            }
            TagEnd::Link | TagEnd::Image => {
                if matches!(tag, TagEnd::Link) {
                    self.styles.pop();
                }
                if let Some(dest) = self.link_stack.pop()
                    && !dest.is_empty()
                {
                    self.push(format!(" ({dest})").chars().map(|c| (c, LINK_URL)));
                }
            }
            TagEnd::TableCell => {
                if let Some(t) = self.table.as_mut() {
                    t.row.push(std::mem::take(&mut t.cell));
                }
            }
            TagEnd::TableRow => {
                if let Some(t) = self.table.as_mut() {
                    t.rows.push(std::mem::take(&mut t.row));
                }
            }
            TagEnd::Table => {
                let t = self.table.take().unwrap();
                self.emit_table(&t);
                self.need_blank = true;
            }
            _ => {}
        }
    }

    fn emit_table(&mut self, t: &Table) {
        if t.rows.is_empty() {
            return;
        }
        let cols = t.rows.iter().map(|r| r.len()).max().unwrap();
        // ponytail: left-aligned only; center/right padding if someone cares
        let w: Vec<usize> = (0..cols)
            .map(|c| {
                t.rows
                    .iter()
                    .map(|r| r.get(c).map(|cell| cell.len()).unwrap_or(0))
                    .max()
                    .unwrap_or(0)
                    .max(1)
            })
            .collect();
        let sep: Vec<Ch> = w
            .iter()
            .map(|n| "─".repeat(*n))
            .collect::<Vec<_>>()
            .join("┼")
            .chars()
            .map(|c| (c, DIM))
            .collect();
        for (i, row) in t.rows.iter().enumerate() {
            let mut seg: Vec<Ch> = Vec::new();
            for (c, &cw) in w.iter().enumerate() {
                let cell = row.get(c).cloned().unwrap_or_default();
                let len = cell.len();
                seg.extend(cell);
                seg.extend(std::iter::repeat_n((' ', Style::default()), cw - len));
                if c + 1 < cols {
                    seg.push(('┼', DIM));
                }
            }
            self.emit(&seg);
            if i == 0 {
                self.emit(&sep);
            }
        }
    }

    fn finish(mut self) -> (String, Vec<crate::syntax::FrameSpan>) {
        self.flush();
        // trim trailing space per line (clipping runs), collapse blank runs,
        // drop leading/trailing blanks — then renumber into FrameSpans.
        let mut kept: Vec<Line> = Vec::new();
        for (raw, runs) in self.lines {
            let s = raw.trim_end();
            let n = s.chars().count();
            let rs: Vec<Run> = runs
                .into_iter()
                .filter(|(a, _, _)| *a < n)
                .map(|(a, b, st)| (a, b.min(n), st))
                .collect();
            if s.is_empty() && kept.last().map(|k| k.0.is_empty()).unwrap_or(false) {
                continue;
            }
            kept.push((s.to_string(), rs));
        }
        while kept.first().map(|k| k.0.is_empty()).unwrap_or(false) {
            kept.remove(0);
        }
        while kept.last().map(|k| k.0.is_empty()).unwrap_or(false) {
            kept.pop();
        }
        let mut spans = Vec::new();
        for (i, (_, rs)) in kept.iter().enumerate() {
            for (col, end_col, style) in rs {
                spans.push(crate::syntax::FrameSpan {
                    line: i,
                    col: *col,
                    end_col: *end_col,
                    style: *style,
                });
            }
        }
        let text = kept
            .iter()
            .map(|(s, _)| format!("{s}\n"))
            .collect::<String>()
            .trim_matches('\n')
            .to_string();
        (text, spans)
    }
}

/// Split a styled char sequence on forced '\n' (hard breaks).
fn split_lines(chars: &[Ch]) -> Vec<Vec<Ch>> {
    let mut out = vec![Vec::new()];
    for &(c, st) in chars {
        if c == '\n' {
            out.push(Vec::new());
        } else {
            out.last_mut().unwrap().push((c, st));
        }
    }
    out.retain(|l| !l.is_empty());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn styled<'a>(
        spans: &'a [crate::syntax::FrameSpan],
        line: usize,
        col: usize,
    ) -> Option<&'a Style> {
        spans
            .iter()
            .find(|s| s.line == line && s.col <= col && col < s.end_col)
            .map(|s| &s.style)
    }

    #[test]
    fn heading_bold_span_blank_lines_around() {
        let (text, spans) = render_markdown_styled("# One\n\nbody text\n", 40);
        assert_eq!(text, "One\n\nbody text");
        let st = styled(&spans, 0, 0).expect("heading has a style span");
        assert!(st.add_modifier.contains(Modifier::BOLD), "heading bold");
        assert!(spans.iter().all(|s| s.line != 1), "blank line unstyled");
    }

    #[test]
    fn paragraphs_wrap_at_width() {
        let (text, _) = render_markdown_styled("aaa bbb ccc ddd eee", 7);
        assert_eq!(text, "aaa bbb\nccc ddd\neee");
    }

    #[test]
    fn long_word_hard_breaks_at_width() {
        let (text, _) = render_markdown_styled("abcdefghij", 4);
        assert_eq!(text, "abcd\nefgh\nij");
    }

    #[test]
    fn inline_bold_italic_code_styles() {
        let (text, spans) = render_markdown_styled("a **b** *c* `d`", 40);
        assert_eq!(text, "a b c d");
        let b = styled(&spans, 0, 2).expect("bold span");
        assert!(
            b.add_modifier.contains(Modifier::BOLD) && !b.add_modifier.contains(Modifier::ITALIC)
        );
        let c = styled(&spans, 0, 4).expect("italic span");
        assert!(
            c.add_modifier.contains(Modifier::ITALIC) && !c.add_modifier.contains(Modifier::BOLD)
        );
        let d = styled(&spans, 0, 6).expect("code span");
        assert!(d.fg.is_some(), "code span has a color");
        assert_eq!(styled(&spans, 0, 0), None, "plain text has no span");
    }

    #[test]
    fn bold_and_italic_nest() {
        let (_, spans) = render_markdown_styled("***x***", 40);
        let st = styled(&spans, 0, 0).expect("styled");
        assert!(st.add_modifier.contains(Modifier::BOLD | Modifier::ITALIC));
    }

    #[test]
    fn link_shows_text_and_url() {
        let (text, spans) = render_markdown_styled("see [docs](https://x.y) ok", 40);
        assert_eq!(text, "see docs (https://x.y) ok");
        let st = styled(&spans, 0, 4).expect("link text styled");
        assert!(st.add_modifier.contains(Modifier::UNDERLINED));
    }

    #[test]
    fn bullet_list_markers() {
        let (text, _) = render_markdown_styled("- one\n- two\n", 40);
        assert_eq!(text, "• one\n• two");
    }

    #[test]
    fn ordered_list_numbers_from_start() {
        let (text, _) = render_markdown_styled("3. x\n4. y\n", 40);
        assert_eq!(text, "3. x\n4. y");
    }

    #[test]
    fn nested_list_indents() {
        let (text, _) = render_markdown_styled("- a\n  - b\n", 40);
        assert_eq!(text, "• a\n  • b");
    }

    #[test]
    fn blockquote_prefix_dim() {
        let (text, spans) = render_markdown_styled("> hi there\n", 40);
        assert_eq!(text, "│ hi there");
        let st = styled(&spans, 0, 0).expect("quote styled");
        assert!(st.add_modifier.contains(Modifier::DIM));
    }

    #[test]
    fn fenced_code_verbatim_prefixed() {
        let (text, spans) = render_markdown_styled("```\nlet a = **b**;\n```", 40);
        assert!(
            text.lines().any(|l| l.ends_with("let a = **b**;")),
            "code verbatim: {text:?}"
        );
        assert!(
            spans.iter().any(|s| s.style.fg.is_some()),
            "code text styled"
        );
    }

    #[test]
    fn table_columns_padded_and_header_bold() {
        let (text, spans) = render_markdown_styled("| a | b |\n| --- | --- |\n| cc | d |\n", 60);
        let ls: Vec<&str> = text.lines().collect();
        assert_eq!(ls.len(), 3, "table: {text:?}");
        assert!(ls[0].starts_with('a') && ls[2].starts_with("cc"), "{ls:?}");
        assert!(
            ls[1].chars().all(|c| c == '─' || c == '┼'),
            "rule row: {:?}",
            ls[1]
        );
        let st = styled(&spans, 0, 0).expect("header styled");
        assert!(st.add_modifier.contains(Modifier::BOLD));
    }

    #[test]
    fn rule_is_a_dim_dash_line() {
        let (text, spans) = render_markdown_styled("---\n", 10);
        assert_eq!(text, "──────────");
        assert_eq!(spans[0].style.add_modifier, Modifier::DIM);
    }

    #[test]
    fn image_falls_back_to_alt_and_url() {
        let (text, _) = render_markdown_styled("![logo](img.png)", 40);
        assert_eq!(text, "logo (img.png)");
    }

    #[test]
    fn render_markdown_plain_text_only() {
        let out = render_markdown("# Head\n\nSome **bold** text\n\n- one\n- two\n", 40);
        assert!(out.contains("Head") && out.contains("one") && out.contains("two"));
        assert!(!out.contains("**"), "markers consumed: {out:?}");
        assert!(!out.contains('\x1b'), "no ANSI: {out:?}");
    }

    #[test]
    fn spans_stay_inside_their_lines() {
        let src = "# T\n\n- **b** and [`c`](u)\n\n> q *i*\n\n| h |\n| - |\n| v |\n";
        let (text, spans) = render_markdown_styled(src, 30);
        let lines: Vec<&str> = text.lines().collect();
        assert!(!lines.is_empty() && !spans.is_empty());
        for s in &spans {
            assert!(s.line < lines.len(), "span on missing line {s:?}");
            assert!(
                s.end_col <= lines[s.line].chars().count(),
                "span past end of line {:?} in {:?}",
                s,
                lines[s.line]
            );
        }
    }
}
