//! The line classifier.
//!
//! Counting lines of code looks trivial until you meet these cases:
//!
//! ```text
//! let url = "https://example.com";   // `//` inside a string is not a comment
//! let c = '"';                       // a quote inside a char literal
//! /* /* nested */ still comment */   // Rust block comments nest
//! r#"raw "string" with #"#           // raw strings with quote runs
//! ```
//!
//! So the scanner is a small state machine: it walks each line byte by byte,
//! tracks whether it is inside a string or a block comment, and decides the
//! line's class once the line ends.

use crate::language::Language;

/// How a single line was classified.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LineKind {
    /// Whitespace only (or inside a block comment that started earlier, with
    /// nothing but whitespace before it).
    #[default]
    Blank,
    /// Contains at least one comment marker and no code.
    Comment,
    /// Contains at least one non-comment, non-whitespace character.
    Code,
    /// A line inside a triple-quoted string that opened a statement.
    ///
    /// Python docstrings are values, but cloc counts them as comments and this
    /// tool follows cloc. Counting them separately would have split a docstring
    /// across "code" (the opening `"""`) and "comment" (the body).
    Docstring,
}

/// Running totals for one file or one language.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    /// Lines that are entirely blank or whitespace inside a comment block.
    pub blank: u64,
    /// Lines that contain only comments.
    pub comment: u64,
    /// Lines that contain at least one statement.
    pub code: u64,
}

impl Counts {
    /// Total of all three classes.
    pub const fn total(&self) -> u64 {
        self.blank + self.comment + self.code
    }

    /// Add another set of counts into this one.
    pub fn add(&mut self, other: Counts) {
        self.blank += other.blank;
        self.comment += other.comment;
        self.code += other.code;
    }

    /// Merge helper that returns a new value.
    pub fn merged(self, other: Counts) -> Counts {
        Counts {
            blank: self.blank + other.blank,
            comment: self.comment + other.comment,
            code: self.code + other.code,
        }
    }
}

/// Scanner state carried across lines.
#[derive(Debug, Clone)]
enum State {
    Normal,
    /// Inside a `/* … */` block. `depth` > 1 means a nested block.
    Block {
        end: &'static str,
        depth: usize,
        nested: bool,
    },
    /// Inside a triple-quoted string such as `"""…"""`.
    Triple {
        end: &'static str,
        /// True when the string opened in statement position, which makes it a
        /// docstring rather than a value assigned to something.
        docstring: bool,
    },
    /// Inside a raw string; `hashes` counts the `#` in `r#"…"#`.
    Raw {
        hashes: usize,
    },
    /// Inside a plain `"…"` string that spans lines.
    ///
    /// Rust (and most C-family languages) allow literal newlines inside a
    /// string, so a string opened on one line may still be open on the next.
    /// Without this state, every continuation line of a multi-line string was
    /// classified on its own — which is how HTTP request headers inside a string
    /// became "comments".
    Quoted {
        quote: u8,
    },
}

/// True for bytes that can appear in a Rust identifier.
///
/// Used to tell `r"…"` (a raw string) from the `r` at the end of an identifier
/// such as `starts_with("r#")`, where `r` is followed by `#"` but is not a
/// raw-string prefix.
fn is_ident_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

/// Classifies the lines of one file.
#[derive(Debug)]
pub struct Scanner {
    lang: &'static Language,
    state: State,
    /// Zero-based index of the line being scanned, used for shebang handling.
    line_index: u64,
}

impl Scanner {
    /// Create a scanner for `lang`.
    pub fn new(lang: &'static Language) -> Self {
        Self {
            lang,
            state: State::Normal,
            line_index: 0,
        }
    }

    /// True while a block comment is open (useful for debugging).
    pub const fn in_block_comment(&self) -> bool {
        matches!(self.state, State::Block { .. })
    }

    /// Feed one line (without its trailing newline) and classify it.
    pub fn scan_line(&mut self, line: &str) -> LineKind {
        let is_first_line = self.line_index == 0;
        self.line_index += 1;

        // A shebang is executable program text, so cloc counts it as code even
        // though it starts with `#`. This applies to every language, not just
        // shell: a Python file starting with `#!/usr/bin/env python3` has that
        // line counted as code too.
        if is_first_line && line.trim_start().starts_with("#!") {
            return LineKind::Code;
        }

        let bytes = line.as_bytes();
        let mut idx = 0;
        let mut has_code = false;
        let mut has_comment = false;
        let mut has_docstring = false;

        while idx < bytes.len() {
            match &self.state {
                State::Block { end, depth, nested } => {
                    let end = *end;
                    let depth = *depth;
                    let nested = *nested;

                    // Nested blocks: Rust, Swift, Kotlin, Scala, Haskell, Julia.
                    if nested {
                        if let Some(len) = self.lang.match_any_block_start(&bytes[idx..]) {
                            self.state = State::Block {
                                end,
                                depth: depth + 1,
                                nested,
                            };
                            has_comment = true;
                            idx += len;
                            continue;
                        }
                    }

                    if bytes[idx..].starts_with(end.as_bytes()) {
                        idx += end.len();
                        self.state = if depth > 1 {
                            State::Block {
                                end,
                                depth: depth - 1,
                                nested,
                            }
                        } else {
                            State::Normal
                        };
                    } else {
                        idx += 1;
                    }
                    has_comment = true;
                    continue;
                }

                State::Triple { end, docstring } => {
                    let end = *end;
                    let docstring = *docstring;
                    if bytes[idx..].starts_with(end.as_bytes()) {
                        idx += end.len();
                        self.state = State::Normal;
                    } else {
                        idx += 1;
                    }
                    if docstring {
                        has_docstring = true;
                    } else {
                        has_code = true;
                    }
                    continue;
                }

                State::Raw { hashes } => {
                    let hashes = *hashes;
                    if bytes[idx] == b'"' && bytes[idx + 1..].starts_with(&vec![b'#'; hashes]) {
                        idx += 1 + hashes;
                        self.state = State::Normal;
                    } else {
                        idx += 1;
                    }
                    has_code = true;
                    continue;
                }

                State::Quoted { quote } => {
                    let quote = *quote;
                    while idx < bytes.len() {
                        if bytes[idx] == b'\\' {
                            idx += 2;
                        } else if bytes[idx] == quote {
                            idx += 1;
                            self.state = State::Normal;
                            break;
                        } else {
                            idx += 1;
                        }
                    }
                    has_code = true;
                    continue;
                }

                State::Normal => {}
            }

            // ---- Normal state ----
            if bytes[idx].is_ascii_whitespace() {
                idx += 1;
                continue;
            }

            // Triple-quoted string (must be checked before single quotes).
            if let Some((start, end)) = self.lang.match_triple(&bytes[idx..]) {
                idx += start.len();
                // A triple quote in statement position is a docstring: cloc
                // counts it as a comment, so track it separately from code.
                let docstring = self.lang.docstrings_are_comments && !has_code;
                self.state = State::Triple { end, docstring };
                if docstring {
                    has_docstring = true;
                } else {
                    has_code = true;
                }
                continue;
            }

            // Raw string: `r"`, `r#"`, `r##"` … (Rust only, per the table).
            // The `r` must not be the tail of an identifier, otherwise the
            // `"r#"` inside `rest.starts_with("r#")` would open a raw string and
            // swallow the rest of the file.
            if self.lang.raw_strings && bytes[idx] == b'r' {
                let at_word_boundary = idx == 0 || !is_ident_byte(bytes[idx.saturating_sub(1)]);
                if at_word_boundary {
                    if let Some(after) = bytes.get(idx + 1..) {
                        let hashes = after.iter().take_while(|&&b| b == b'#').count();
                        if after.get(hashes) == Some(&b'"') {
                            idx += 1 + hashes + 1;
                            self.state = State::Raw { hashes };
                            has_code = true;
                            continue;
                        }
                    }
                }
            }

            // Block comment start.
            if let Some((start, end)) = self.lang.match_block_start(&bytes[idx..]) {
                idx += start.len();
                self.state = State::Block {
                    end,
                    depth: 1,
                    nested: self.lang.nested_blocks,
                };
                has_comment = true;
                continue;
            }

            // Line comment: everything after it is a comment.
            if self.lang.match_line_comment(&bytes[idx..]).is_some() {
                has_comment = true;
                break;
            }

            // Rust byte/char literal prefixes: `b'…'`, `b"…"`, `c'…'`.
            // Skipping the prefix here is what makes `b'"'` a closed char
            // literal instead of a string that swallows the next 400 lines.
            if self.lang.raw_strings
                && matches!(bytes[idx], b'b' | b'c')
                && bytes.get(idx + 1) == Some(&b'\'')
                && bytes.get(idx + 3) == Some(&b'\'')
                || (self.lang.raw_strings
                    && matches!(bytes[idx], b'b' | b'c')
                    && bytes.get(idx + 1) == Some(&b'\'')
                    && bytes.get(idx + 2) == Some(&b'\\')
                    && bytes.get(idx + 4) == Some(&b'\''))
            {
                idx += if bytes.get(idx + 2) == Some(&b'\\') {
                    5
                } else {
                    4
                };
                has_code = true;
                continue;
            }

            // Rust char literals: `'a'`, `'\n'`, `'"'`, `'\''`.
            //
            // `'` cannot simply be added to the quotes list, because Rust also
            // uses it for lifetimes (`'a`, `'static`), which must not open a
            // string. Distinguish them by looking ahead: a char literal either
            // escapes its content (`'\…'`) or is `'x'` — three bytes.
            if bytes[idx] == b'\'' {
                let escaped = bytes.get(idx + 1) == Some(&b'\\');
                let simple = bytes.get(idx + 2) == Some(&b'\'');
                if escaped || simple {
                    idx += 1;
                    while idx < bytes.len() {
                        if bytes[idx] == b'\\' {
                            idx += 2;
                        } else if bytes[idx] == b'\'' {
                            idx += 1;
                            break;
                        } else {
                            idx += 1;
                        }
                    }
                    has_code = true;
                    continue;
                }
                // A lifetime, not a literal: consume the quote only.
                idx += 1;
                has_code = true;
                continue;
            }

            // Single-line string or char literal: skip to the closing quote,
            // honouring backslash escapes so `"a\"b"` does not end early.
            if self.lang.quotes.contains(&bytes[idx]) {
                let quote = bytes[idx];

                // `b"…"` / `b'…'` / `r'…'` style prefixes: in Rust a quote may
                // be preceded by `b` (byte string/char) or `c`. When the quote is
                // a char literal (`b'"'`, `'\''`), it closes on the same line and
                // must NOT be treated as a string that swallows the rest of the
                // file — that is how a single `b'"'` turned every later comment
                // into code.
                let is_char_literal = quote == b'\'';
                idx += 1;
                let mut closed = false;
                while idx < bytes.len() {
                    if bytes[idx] == b'\\' {
                        idx += 2;
                    } else if bytes[idx] == quote {
                        idx += 1;
                        closed = true;
                        break;
                    } else {
                        idx += 1;
                    }
                }
                // A char literal is always a single character, so an unterminated
                // one is a lexing mistake, not a multi-line string.
                if !closed && !is_char_literal {
                    self.state = State::Quoted { quote };
                }
                has_code = true;
                continue;
            }

            has_code = true;
            idx += 1;
        }

        if has_code {
            LineKind::Code
        } else if has_comment || has_docstring {
            LineKind::Comment
        } else {
            // A whitespace-only line stays blank even inside a comment block.
            // cloc counts it that way, and it keeps blank totals comparable.
            LineKind::Blank
        }
    }

    /// Classify a whole file in one call.
    ///
    /// ```
    /// # use loc_core::{Language, Scanner, LineKind};
    /// let lang = Language::detect(std::path::Path::new("x.rs")).unwrap();
    /// let mut scanner = Scanner::new(lang);
    /// assert_eq!(scanner.scan_line("// hi"), LineKind::Comment);
    /// ```
    pub fn scan_str(&mut self, text: &str) -> Counts {
        let mut counts = Counts::default();
        for line in text.lines() {
            match self.scan_line(line) {
                LineKind::Blank => counts.blank += 1,
                LineKind::Comment | LineKind::Docstring => counts.comment += 1,
                LineKind::Code => counts.code += 1,
            }
        }
        // A file not ending in a newline still has a last line; `str::lines`
        // handles that, but an empty file has zero lines — which is correct.
        counts
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn rust() -> &'static Language {
        Language::detect(Path::new("x.rs")).unwrap()
    }

    fn python() -> &'static Language {
        Language::detect(Path::new("x.py")).unwrap()
    }

    fn scan(lang: &'static Language, text: &str) -> (u64, u64, u64) {
        let counts = Scanner::new(lang).scan_str(text);
        (counts.code, counts.comment, counts.blank)
    }

    #[test]
    fn basic_rust_counts() {
        let text = "\
// a comment
fn main() {

    println!(\"hi\"); // trailing
}
";
        let (code, comment, blank) = scan(rust(), text);
        assert_eq!((code, comment, blank), (3, 1, 1));
    }

    #[test]
    fn line_comment_marker_inside_string_is_not_a_comment() {
        let text = "let url = \"https://example.com\";\n";
        let (code, comment, blank) = scan(rust(), text);
        assert_eq!((code, comment, blank), (1, 0, 0));
    }

    #[test]
    fn block_comment_spanning_lines() {
        let text = "\
/*
 * hello
 */
fn x() {}
";
        let (code, comment, blank) = scan(rust(), text);
        assert_eq!((code, comment, blank), (1, 3, 0));
    }

    #[test]
    fn code_after_block_comment_closes_on_same_line() {
        let text = "let x = 1; /* note */\n";
        let (code, comment, blank) = scan(rust(), text);
        assert_eq!((code, comment, blank), (1, 0, 0));
    }

    #[test]
    fn nested_block_comments_are_counted_once() {
        let text = "\
/* outer
   /* inner */
   still comment
*/
let x = 1;
";
        let (code, comment, blank) = scan(rust(), text);
        assert_eq!((code, comment, blank), (1, 4, 0));
    }

    #[test]
    fn blank_line_inside_block_comment_stays_blank() {
        // cloc counts a whitespace-only line inside a block comment as blank,
        // not as a comment, which keeps blank totals comparable.
        let text = "/*\n\n*/\n";
        let (code, comment, blank) = scan(rust(), text);
        assert_eq!((code, comment, blank), (0, 2, 1));
    }

    #[test]
    fn escaped_quote_does_not_end_string() {
        let text = "let s = \"a\\\"b\"; let y = 1;\n";
        let (code, _, _) = scan(rust(), text);
        assert_eq!(code, 1);
    }

    #[test]
    fn char_literal_with_quote() {
        let text = "let c = '\"';\n";
        let (code, comment, blank) = scan(rust(), text);
        assert_eq!((code, comment, blank), (1, 0, 0));
    }

    #[test]
    fn raw_string_with_hashes() {
        let text = "let s = r#\"he said \"hi\" // not a comment\"#;\nlet x = 1;\n";
        let (code, comment, blank) = scan(rust(), text);
        assert_eq!((code, comment, blank), (2, 0, 0));
    }

    #[test]
    fn python_docstring_is_a_comment_like_cloc() {
        // cloc counts docstrings as comments. Matching it is the whole point, so
        // this test pins the cloc-compatible behaviour rather than "nicer" logic.
        let text = "def f():\n    \"\"\"Doc.\"\"\"\n    return 1\n";
        let counts = Scanner::new(python()).scan_str(text);
        assert_eq!(counts.code, 2, "def and return");
        assert_eq!(counts.comment, 1, "the docstring");
    }

    #[test]
    fn assigned_triple_string_is_code_not_comment() {
        // `x = """…"""` is a value, not a docstring, so it stays code.
        let text = "x = \"\"\"hello\"\"\"\n";
        let counts = Scanner::new(python()).scan_str(text);
        assert_eq!(counts.code, 1);
        assert_eq!(counts.comment, 0);
    }

    #[test]
    fn python_hash_comment() {
        let text = "# comment\nx = 1\n\ny = 2\n";
        let (code, comment, blank) = scan(python(), text);
        assert_eq!((code, comment, blank), (2, 1, 1));
    }

    #[test]
    fn empty_file_has_zero_lines() {
        let counts = Scanner::new(rust()).scan_str("");
        assert_eq!(counts.total(), 0);
    }

    #[test]
    fn trailing_blank_lines_are_counted() {
        let counts = Scanner::new(rust()).scan_str("a\n\n");
        assert_eq!(counts.code, 1);
        assert_eq!(counts.blank, 1);
    }

    #[test]
    fn sql_double_dash_comment() {
        let lang = Language::detect(Path::new("x.sql")).unwrap();
        let counts = Scanner::new(lang).scan_str("-- hi\nSELECT 1;\n");
        assert_eq!((counts.code, counts.comment), (1, 1));
    }

    #[test]
    fn lua_block_comment_uses_double_bracket() {
        let lang = Language::detect(Path::new("x.lua")).unwrap();
        let counts = Scanner::new(lang).scan_str("--[[\nblock\n]]\nprint(1)\n");
        assert_eq!((counts.code, counts.comment), (1, 3));
    }
}
