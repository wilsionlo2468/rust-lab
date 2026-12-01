//! Count lines of code across a directory tree.
//!
//! This is the reusable half of the `loc` CLI: detection, classification and
//! traversal live here, while argument parsing and rendering stay in the binary.
//!
//! # Example
//!
//! ```
//! use loc_core::{count_paths, Options};
//! use std::path::PathBuf;
//!
//! let report = count_paths(&[PathBuf::from("src")], &Options::default()).unwrap();
//! let total = report.total();
//! println!("{} code, {} comment, {} blank", total.code, total.comment, total.blank);
//! ```
//!
//! # How classification works
//!
//! Counting is a per-line state machine, not a regex. It knows about:
//!
//! - line comments (`//`, `#`, `--` …) including the ones inside strings, which
//!   must *not* count as comments;
//! - block comments, including nesting for Rust/Kotlin/Swift/Scala/Haskell;
//! - strings that span lines, char literals (`'"'`), and Rust raw strings;
//! - byte-literal prefixes (`b'x'`), which otherwise open a fake string;
//! - triple-quoted strings (Python, Kotlin, Swift, TOML);
//! - shebangs, which are executable text and therefore code.
//!
//! # Git-aware traversal
//!
//! Three modes, each with an explicit contract. See [`GitignoreMode`]:
//!
//! | Mode | File set |
//! |---|---|
//! | [`GitignoreMode::Auto`] | walk + `.gitignore` + `.git/info/exclude` + global |
//! | [`GitignoreMode::GitLsFiles`] | exactly what `git ls-files` reports |
//! | [`GitignoreMode::Off`] | walk with all ignore files disabled |
//!
//! The ignore matcher in [`Ignorer`] implements git's documented rules directly
//! rather than wrapping a glob crate: anchoring, negation with last-match-wins,
//! `**` across directories, and the rule that a negation cannot resurrect a file
//! inside an ignored directory.
//!
//! # Documentation as a language
//!
//! Rust doc comments are Markdown. [`Report::embedded_counts`] reports them as a
//! child language (the way tokei does) — a *view* of lines already counted, never
//! an addition. See [`embed`].
//!
//! # Determinism
//!
//! Files are analysed in parallel but merged in queue order, so two runs produce
//! byte-identical output. Reports are meant to be diffed in CI.
//!
//! # Documented trade-offs
//!
//! - **Python docstrings count as comments**, matching cloc. They are values at
//!   runtime, so this is the one place where "correct" loses to "comparable".
//!   `x = """…"""` still counts as code, because it is an assignment.
//! - **Markdown `#` is a heading, not a comment**; only `<!-- -->` is a comment.
//! - **Multi-line strings are tracked**, so a `//` inside a string is code.
//!   cloc scans per line; `Options::cloc_compat` reproduces that instead.
//! - **Only UTF-8 files are counted**; others are skipped with a reason.
//! - **`core.excludesFile`** is read via `LOC_GLOBAL_IGNORE` rather than by
//!   parsing git config.
//!
//! The reasoning behind these choices is in `PHILOSOPHY.md` next to this crate.

#![warn(missing_docs)]
#![warn(missing_debug_implementations)]

pub mod embed;
mod gitignore;
mod language;
mod scanner;
mod walker;

pub mod format;

pub use embed::{documented_as, rust_doc_lines, Embedded};
pub use gitignore::{Ignorer, Origin};
pub use language::{Language, LANGUAGES};
pub use scanner::{Counts, LineKind, Scanner};
pub use walker::{
    count_paths, FileStat, GitignoreMode, Options, Report, Skipped, DEFAULT_EXCLUDES,
};
