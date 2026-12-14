/// Snippet placeholder stripping per LSP spec (flat grammar, no nesting needed).
/// Removes `$0`, `$1`, `${1}`, keeps inner text for `${1:text}`.
/// Handles `\$` → `$` and `\\` → `\` escapes.
///
/// ponytail: nested `${1:${2:inner}}` not required by spec; flat grammar covers
/// real-world snippet servers. Add recursive descent if a server ever emits nesting.
pub fn strip_snippet(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '\\' if i + 1 < chars.len() => {
                // escape: \$ → $, \\ → \, anything else: pass both through
                match chars[i + 1] {
                    '$' => {
                        out.push('$');
                        i += 2;
                    }
                    '\\' => {
                        out.push('\\');
                        i += 2;
                    }
                    c => {
                        out.push('\\');
                        out.push(c);
                        i += 2;
                    }
                }
            }
            '$' => {
                i += 1;
                if i < chars.len() && chars[i] == '{' {
                    // ${...} form: skip digits, colon, collect text until '}'
                    i += 1; // skip '{'
                    // skip digits (tabstop index)
                    while i < chars.len() && chars[i].is_ascii_digit() {
                        i += 1;
                    }
                    if i < chars.len() && chars[i] == ':' {
                        i += 1; // skip ':'
                        // collect placeholder text until matching '}'
                        while i < chars.len() && chars[i] != '}' {
                            out.push(chars[i]);
                            i += 1;
                        }
                    }
                    if i < chars.len() && chars[i] == '}' {
                        i += 1;
                    } // skip '}'
                } else {
                    // $N or $identifier form: skip digits/word chars
                    while i < chars.len()
                        && (chars[i].is_ascii_digit()
                            || chars[i].is_ascii_alphabetic()
                            || chars[i] == '_')
                    {
                        i += 1;
                    }
                    // emit nothing (placeholder removed)
                }
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    out
}

/// A tab stop in the expanded text: char offsets `[start, end)`; `mirrors`
/// are repeat occurrences that track this stop's text.
#[derive(Debug, Clone, PartialEq)]
pub struct SnippetStop {
    pub index: usize,
    pub start: usize,
    pub end: usize,
    pub mirrors: Vec<(usize, usize)>,
}

/// Parse LSP snippet syntax → (expanded text, stops in visit order).
/// Faithful port of the Go port's internal/snippet/snippet.go: `${N:ph}`,
/// `$N`, `${N}`, repeats of an index re-emit the first text and become
/// mirrors, `${N|a,b|}` choices (first option), nested placeholders via
/// recursive body, `$name`/`${name}` vars emit nothing, and an implicit
/// final `$0` when stops exist but none was given. No stops → plain text.
pub fn parse_snippet(s: &str) -> (String, Vec<SnippetStop>) {
    let mut p = Parser {
        input: s.chars().collect(),
        i: 0,
        out: Vec::new(),
        stops: Vec::new(),
        mirrors: Vec::new(),
    };
    p.body(false);
    let has_stops = !p.stops.is_empty();
    let has_final = p.stops.iter().any(|(idx, _)| *idx == 0);
    if has_stops && !has_final {
        let end = p.out.len();
        p.mark(0, end, end);
    }
    // Visit order: index ascending, stop 0 last.
    p.stops.sort_by_key(|(idx, _)| *idx);
    if p.stops.first().map(|(idx, _)| *idx) == Some(0) {
        let first = p.stops.remove(0);
        p.stops.push(first);
    }
    let stops = p
        .stops
        .into_iter()
        .map(|(index, (start, end))| SnippetStop {
            mirrors: p
                .mirrors
                .iter()
                .filter(|(idx, _)| *idx == index)
                .map(|(_, r)| *r)
                .collect(),
            index,
            start,
            end,
        })
        .collect();
    (p.out.into_iter().collect(), stops)
}

struct Parser {
    input: Vec<char>,
    i: usize,
    out: Vec<char>,
    stops: Vec<(usize, (usize, usize))>,
    mirrors: Vec<(usize, (usize, usize))>,
}

impl Parser {
    fn at(&self, r: char) -> bool {
        self.i < self.input.len() && self.input[self.i] == r
    }

    fn body(&mut self, nested: bool) {
        while self.i < self.input.len() {
            let r = self.input[self.i];
            let next = self.input.get(self.i + 1).copied();
            if r == '\\' && next.is_some_and(|c| "$}\\,|".contains(c)) {
                self.out.push(next.unwrap());
                self.i += 2;
            } else if r == '}' && nested {
                return;
            } else if r == '$' {
                self.i += 1;
                self.dollar();
            } else {
                self.out.push(r);
                self.i += 1;
            }
        }
    }

    fn dollar(&mut self) {
        if self.i < self.input.len() && self.input[self.i].is_ascii_digit() {
            let at = self.out.len();
            let index = self.number();
            // A repeat re-emits the first occurrence's placeholder text.
            let existing = self
                .stops
                .iter()
                .find(|(idx, _)| *idx == index)
                .map(|(_, r)| *r);
            if let Some((fs, fe)) = existing {
                let rep: Vec<char> = self.out[fs..fe].to_vec();
                self.out.extend(rep);
            }
            self.mark(index, at, self.out.len());
        } else if self.at('{') {
            self.i += 1;
            self.braced();
        } else if self.i < self.input.len() && Self::is_name(self.input[self.i]) {
            self.name();
        } else {
            self.out.push('$');
        }
    }

    fn braced(&mut self) {
        let start = self.out.len();
        let numbered = self.i < self.input.len() && self.input[self.i].is_ascii_digit();
        let index = if numbered {
            self.number()
        } else {
            self.name();
            usize::MAX
        };
        if self.at(':') {
            self.i += 1;
            self.body(true);
        } else if self.at('|') && numbered {
            self.i += 1;
            self.choice();
        }
        if self.at('}') {
            self.i += 1;
        }
        if numbered {
            self.mark(index, start, self.out.len());
        }
    }

    fn choice(&mut self) {
        let from = self.i;
        while self.i < self.input.len() && self.input[self.i] != '|' {
            self.i += 1;
        }
        let options: String = self.input[from..self.i].iter().collect();
        self.out
            .extend(options.split(',').next().unwrap_or("").chars());
        if self.at('|') {
            self.i += 1;
        }
    }

    fn number(&mut self) -> usize {
        let mut n = 0;
        while self.i < self.input.len() && self.input[self.i].is_ascii_digit() {
            n = n * 10 + (self.input[self.i] as usize - '0' as usize);
            self.i += 1;
        }
        n
    }

    fn name(&mut self) {
        while self.i < self.input.len() && Self::is_name(self.input[self.i]) {
            self.i += 1;
        }
    }

    fn is_name(c: char) -> bool {
        c == '_' || c.is_alphabetic() || c.is_ascii_digit()
    }

    fn mark(&mut self, index: usize, start: usize, end: usize) {
        if self.stops.iter().any(|(idx, _)| *idx == index) {
            self.mirrors.push((index, (start, end)));
        } else {
            self.stops.push((index, (start, end)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_plain_text_no_stops() {
        let (text, stops) = parse_snippet("hello");
        assert_eq!(text, "hello");
        assert!(stops.is_empty());
    }

    #[test]
    fn parse_placeholder_stop_plus_implicit_final() {
        let (text, stops) = parse_snippet("beta(${1:arg})");
        assert_eq!(text, "beta(arg)");
        assert_eq!(stops.len(), 2, "stop 1 + implicit $0");
        assert_eq!((stops[0].index, stops[0].start, stops[0].end), (1, 5, 8));
        assert_eq!((stops[1].index, stops[1].start, stops[1].end), (0, 9, 9));
    }

    #[test]
    fn parse_visit_order_ascending_index_zero_last() {
        let (text, stops) = parse_snippet("$2-x-$1");
        assert_eq!(text, "-x-");
        assert_eq!(stops[0].index, 1);
        assert_eq!(stops[0].start, 3);
        assert_eq!(stops[1].index, 2);
        assert_eq!(stops[1].start, 0);

        let (text, stops) = parse_snippet("$1 then $0");
        assert_eq!(text, " then ");
        assert_eq!(stops[0].index, 1);
        assert_eq!(stops[1].index, 0, "explicit $0 still visits last");
        assert_eq!(stops[1].start, 6);
    }

    #[test]
    fn parse_repeated_index_becomes_mirror() {
        let (text, stops) = parse_snippet("${1:a} $1");
        assert_eq!(text, "a a", "repeat re-emits the first placeholder text");
        assert_eq!((stops[0].start, stops[0].end), (0, 1));
        assert_eq!(stops[0].mirrors, vec![(2, 3)]);
    }

    #[test]
    fn parse_nested_placeholder() {
        let (text, stops) = parse_snippet("${1:${2:inner}}");
        assert_eq!(text, "inner");
        let s1 = stops.iter().find(|s| s.index == 1).unwrap();
        let s2 = stops.iter().find(|s| s.index == 2).unwrap();
        assert_eq!((s1.start, s1.end), (0, 5));
        assert_eq!(
            (s2.start, s2.end),
            (0, 5),
            "inner stop covers the inner text"
        );
    }

    #[test]
    fn parse_choice_uses_first_option() {
        let (text, stops) = parse_snippet("${1|yes,no|}");
        assert_eq!(text, "yes");
        assert_eq!((stops[0].start, stops[0].end), (0, 3));
    }

    #[test]
    fn parse_escapes() {
        let (text, stops) = parse_snippet("cost \\$5 \\} \\\\");
        assert_eq!(text, "cost $5 } \\");
        assert!(stops.is_empty());
    }
}
