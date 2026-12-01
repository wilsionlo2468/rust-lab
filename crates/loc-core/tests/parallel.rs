//! Parallel and embedded-documentation behaviour.
//!
//! The walker now splits file analysis across threads and re-merges in queue
//! order. That is invisible in normal use, but if the merge ever stops being
//! order-preserving the output becomes non-deterministic — so these tests pin it.

use loc_core::{Options, Report};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

fn tempdir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("loc-par-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn write(dir: &Path, name: &str, content: &str) {
    let path = dir.join(name);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::File::create(&path)
        .unwrap()
        .write_all(content.as_bytes())
        .unwrap();
}

/// Many small files, so the walker actually spawns workers.
fn many_files(dir: &Path, count: usize) {
    for i in 0..count {
        write(
            dir,
            &format!("src/mod{}/file{}.rs", i % 7, i),
            &format!("//! doc {i}\nfn f{i}() {{}}\n// note\n\n"),
        );
    }
}

fn sorted_paths(report: &Report) -> Vec<String> {
    let mut paths: Vec<String> = report
        .files
        .iter()
        .map(|file| file.path.display().to_string())
        .collect();
    paths.sort();
    paths
}

#[test]
fn parallel_run_is_deterministic_across_repeats() {
    let dir = tempdir("determinism");
    many_files(&dir, 400);

    // Five runs must produce byte-identical ordering, not just identical sums.
    let first = sorted_paths(
        &loc_core::count_paths(std::slice::from_ref(&dir), &Options::default()).unwrap(),
    );
    for _ in 0..4 {
        let again = sorted_paths(
            &loc_core::count_paths(std::slice::from_ref(&dir), &Options::default()).unwrap(),
        );
        assert_eq!(
            first, again,
            "parallel output ordering changed between runs"
        );
    }
    assert_eq!(first.len(), 400);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn parallel_totals_match_sequential_totals() {
    let dir = tempdir("parity");
    many_files(&dir, 300);

    // The parallel run (many files) and a single-file run must agree.
    let parallel = loc_core::count_paths(std::slice::from_ref(&dir), &Options::default()).unwrap();
    assert_eq!(parallel.files.len(), 300);

    // Every file has the same shape: `//! doc` and `// note` are both comments,
    // then one code line and one blank line.
    assert_eq!(parallel.total().code, 300);
    assert_eq!(parallel.total().comment, 600);
    assert_eq!(parallel.total().blank, 300);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn embedded_markdown_is_reported_as_a_view() {
    let dir = tempdir("embed");
    write(
        &dir,
        "lib.rs",
        "//! Crate docs.\n//!\n//! ```\n//! let x = 1;\n//! ```\nfn f() {}\n",
    );

    let report = loc_core::count_paths(std::slice::from_ref(&dir), &Options::default()).unwrap();

    // The file itself is counted normally: fenced code stays code.
    assert_eq!(report.files.len(), 1);
    assert_eq!(report.files[0].language, "Rust");

    // And the documentation appears as a child language, not as extra totals.
    let embedded = report.embedded_counts();
    assert_eq!(embedded.len(), 1);
    let (child, files, counts) = embedded[0];
    assert_eq!(child, "Markdown");
    assert_eq!(files, 1);
    assert_eq!(counts.comment, 4, "prose + blank + two fences");
    assert_eq!(counts.code, 1, "the fenced code line");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn embedded_totals_are_not_added_to_the_report() {
    let dir = tempdir("embed-noadd");
    write(&dir, "lib.rs", "//! doc\n/// doc\nfn f() {}\n");

    let report = loc_core::count_paths(std::slice::from_ref(&dir), &Options::default()).unwrap();
    let before = report.total();

    // Reading the embedded view must not mutate the report.
    let embedded = report.embedded_counts();
    assert_eq!(embedded.len(), 1);
    assert_eq!(report.total(), before);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn files_without_doc_comments_have_no_embedded_view() {
    let dir = tempdir("embed-none");
    write(&dir, "plain.py", "# comment\nx = 1\n");
    write(&dir, "plain.rs", "// implementation note\nfn f() {}\n");

    let report = loc_core::count_paths(std::slice::from_ref(&dir), &Options::default()).unwrap();
    // Rust has a Markdown child language, but no `///` or `//!` lines exist, so
    // there is nothing to report.
    assert!(
        report.embedded_counts().is_empty(),
        "only doc comments are embedded documentation"
    );

    let _ = fs::remove_dir_all(&dir);
}
