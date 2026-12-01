//! Splitting embedded documentation out of source comments, the way tokei does.
//!
//! A Rust file's `//!` and `///` comments are Markdown documents that happen to
//! live inside a `.rs` file. tokei counts those lines a second time, as Markdown,
//! so a project's documentation volume is visible without a separate pass over
//! `docs/`.
//!
//! This module implements the split without re-reading files: the scanner
//! already classifies each line, so the walker feeds the comment lines here and
//! gets back an extra per-language tally.

use crate::language::Language;
use crate::scanner::Counts;

/// Documentation embedded in a source file.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Embedded {
    /// Lines that are prose (scanner called them comment lines).
    pub comments: u64,
    /// Lines inside fenced code blocks (``` … ```), which are code.
    pub code: u64,
    /// Blank lines inside the documentation block.
    pub blanks: u64,
}

impl Embedded {
    /// Total lines attributed to the embedded language.
    pub const fn total(&self) -> u64 {
        self.comments + self.code + self.blanks
    }

    /// True when nothing was found.
    pub const fn is_empty(&self) -> bool {
        self.total() == 0
    }
}

/// Language used to document a language, taken from the language table.
///
/// This is a table lookup rather than a `match` on the language name, so adding
/// a documented language stays a data edit.
pub fn documented_as(lang: &Language) -> Option<&'static str> {
    lang.docs_language
}

/// Extract the Markdown portion of a file's doc comments.
///
/// `doc_lines` must contain only the comment lines that belong to documentation
/// comments (`//!` and `///` for Rust), in file order. Producing that list is the
/// caller's job because it depends on the language's marker syntax.
pub fn extract(doc_lines: &[&str]) -> Embedded {
    let mut out = Embedded::default();
    let mut in_fence = false;

    for line in doc_lines {
        // Strip the comment marker and one optional space.
        let text = strip_marker(line);
        let trimmed = text.trim();

        if trimmed.starts_with("```") {
            // The fence line itself closes or opens a code block. tokei counts
            // fence markers as prose, not code, which keeps the numbers aligned
            // with what a reader sees as "documentation".
            in_fence = !in_fence;
            out.comments += 1;
        } else if trimmed.is_empty() {
            // `//!` on its own line. tokei counts it as a comment line rather
            // than a blank one, because it is still part of the doc block.
            out.comments += 1;
        } else if in_fence {
            out.code += 1;
        } else {
            out.comments += 1;
        }
    }

    out
}

/// Remove leading `//!`, `///`, or `//` and one space.
fn strip_marker(line: &str) -> &str {
    let trimmed = line.trim_start();
    for marker in ["//!", "///", "//"] {
        if let Some(rest) = trimmed.strip_prefix(marker) {
            return rest.strip_prefix(' ').unwrap_or(rest);
        }
    }
    trimmed
}

/// Collect the documentation-comment lines of a Rust file.
///
/// These are exactly the lines the scanner classified as comments that start
/// with `///` or `//!`.
pub fn rust_doc_lines<'a>(lines: impl Iterator<Item = &'a str>) -> Vec<&'a str> {
    lines
        .filter(|line| {
            let t = line.trim_start();
            t.starts_with("///") || t.starts_with("//!")
        })
        .collect()
}

/// Convert an [`Embedded`] into [`Counts`] for reporting.
pub const fn as_counts(embedded: Embedded) -> Counts {
    Counts {
        blank: embedded.blanks,
        comment: embedded.comments,
        code: embedded.code,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prose_lines_become_comments() {
        let lines = vec!["/// Adds numbers.", "///", "/// Second paragraph."];
        let e = extract(&lines);
        assert_eq!(e.comments, 3, "blank doc line still counts as a comment");
        assert_eq!(e.code, 0);
    }

    #[test]
    fn fenced_code_is_counted_as_code() {
        let lines = vec![
            "/// Example:",
            "///",
            "/// ```",
            "/// assert_eq!(add(1, 2), 3);",
            "/// ```",
        ];
        let e = extract(&lines);
        assert_eq!(e.code, 1, "only the code line, not the fences");
        assert_eq!(e.comments, 4, "prose + blank + two fences");
    }

    #[test]
    fn unbalanced_fence_does_not_panic() {
        let lines = vec!["/// ```", "/// never closed"];
        let e = extract(&lines);
        assert_eq!(e.code, 1);
        assert_eq!(e.comments, 1);
    }

    #[test]
    fn non_doc_markers_are_not_extracted() {
        // Plain `//` comments are implementation notes, not documentation.
        let body = "// internal note\nfn f() {}\n";
        let doc = rust_doc_lines(body.lines());
        assert!(doc.is_empty());
    }

    #[test]
    fn rust_doc_lines_picks_up_both_markers() {
        let src = "//! module\n// plain\n/// item\nfn f() {}\n";
        let doc = rust_doc_lines(src.lines());
        assert_eq!(doc, vec!["//! module", "/// item"]);
    }

    #[test]
    fn only_rust_maps_to_markdown() {
        let rust = Language::detect(std::path::Path::new("x.rs")).unwrap();
        let py = Language::detect(std::path::Path::new("x.py")).unwrap();
        assert_eq!(documented_as(rust), Some("Markdown"));
        assert_eq!(documented_as(py), None);
    }

    #[test]
    fn empty_input_is_empty_result() {
        assert!(extract(&[]).is_empty());
    }
}
