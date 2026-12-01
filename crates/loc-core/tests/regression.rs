//! End-to-end behaviour that unit tests are too narrow to catch.
//!
//! The scanner is a hand-written state machine, so the regression cases that
//! matter most are the ones where a naive line-prefix check gives the wrong
//! answer: comment markers inside strings, block comments that span lines, and
//! nesting. The `.gitignore` cases cover the semantics git documents but a
//! naive glob library gets wrong.

use loc_core::{Counts, GitignoreMode, Ignorer, LineKind, Options, Scanner};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

fn tempdir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("loc-e2e-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn write(dir: &Path, name: &str, content: &str) -> PathBuf {
    let path = dir.join(name);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    let mut file = fs::File::create(&path).unwrap();
    file.write_all(content.as_bytes()).unwrap();
    path
}

/// The case that breaks prefix-based counters: a `//` inside a string, a `/*`
/// inside a raw string, a nested block comment, and a closing brace that must
/// not be mistaken for a comment.
const TORTURE_RUST: &str = r##"// line 1: pure comment
fn main() {
    let url = "https://example.com"; // trailing comment
    let c = '"';
    let s = "// not a comment";
    let raw = r#"he said "hi" /* nope */"#;
    /*
       block 1
       /* nested */
       still block
    */
    println!("done");
}

/* single line block */
"##;

/// Normalise separators so assertions work on Windows too.
///
/// A filesystem walk yields OS-separated paths (`\\` on Windows), while the
/// expected values in these tests use forward slashes. Without this, every
/// path assertion below fails on Windows for a reason unrelated to the
/// behaviour being tested.
fn slash(path: &str) -> String {
    path.replace('\\', "/")
}

#[test]
fn torture_file_counts_exactly() {
    let dir = tempdir("torture");
    write(&dir, "torture.rs", TORTURE_RUST);

    let report = loc_core::count_paths(std::slice::from_ref(&dir), &Options::default()).unwrap();

    assert_eq!(report.files.len(), 1, "file should be detected as Rust");
    // Manually verified: 7 code, 7 comment, 1 blank.
    assert_eq!(
        report.files[0].counts,
        Counts {
            code: 7,
            comment: 7,
            blank: 1,
        }
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_naive_prefix_counter_would_disagree() {
    // Demonstrates *why* the state machine exists: count lines whose trimmed
    // form starts with a comment marker, and compare with the real result.
    let naive_comment = TORTURE_RUST
        .lines()
        .filter(|line| {
            let t = line.trim_start();
            t.starts_with("//") || t.starts_with("/*") || t.starts_with('*')
        })
        .count();

    let lang = loc_core::Language::detect(Path::new("torture.rs")).unwrap();
    let counts = Scanner::new(lang).scan_str(TORTURE_RUST);

    // The naive counter gets 5; the state machine gets 7 because it also counts
    // `still block` and the closing `*/` line, which a prefix check misses.
    assert_eq!(naive_comment, 5);
    assert_eq!(counts.comment, 7);
}

#[test]
fn line_kinds_are_reported_per_line() {
    let lang = loc_core::Language::detect(Path::new("x.rs")).unwrap();
    let mut scanner = Scanner::new(lang);

    assert_eq!(scanner.scan_line("// hi"), LineKind::Comment);
    assert_eq!(scanner.scan_line(""), LineKind::Blank);
    assert_eq!(scanner.scan_line("let x = 1;"), LineKind::Code);

    // Enter a block comment and check the state is carried across lines.
    assert_eq!(scanner.scan_line("/* open"), LineKind::Comment);
    assert!(scanner.in_block_comment());
    assert_eq!(scanner.scan_line("  inside"), LineKind::Comment);
    assert_eq!(scanner.scan_line("  */"), LineKind::Comment);
    assert!(!scanner.in_block_comment());
}

#[test]
fn excluded_directories_are_not_counted() {
    let dir = tempdir("excludes");
    write(&dir, "src/a.rs", "fn a() {}\n");
    write(&dir, "node_modules/pkg/b.js", "const b = 1;\n");
    write(&dir, "target/c.rs", "fn c() {}\n");

    let report = loc_core::count_paths(std::slice::from_ref(&dir), &Options::default()).unwrap();
    assert_eq!(report.files.len(), 1);
    assert!(report.files[0].path.ends_with("a.rs"));

    // `--all` opts back in, so the same tree yields three files.
    let all = Options {
        no_default_excludes: true,
        ..Options::default()
    };
    let report = loc_core::count_paths(std::slice::from_ref(&dir), &all).unwrap();
    assert_eq!(report.files.len(), 3);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn unknown_extensions_are_ignored_silently() {
    let dir = tempdir("unknown");
    write(&dir, "a.rs", "fn a() {}\n");
    write(&dir, "blob.xyz", "nothing here\n");

    let report = loc_core::count_paths(std::slice::from_ref(&dir), &Options::default()).unwrap();
    assert_eq!(report.files.len(), 1);
    // Unknown types are not "skipped with an error"; they are simply not in scope.
    assert!(report.skipped.is_empty());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn invalid_utf8_is_skipped_with_a_reason() {
    let dir = tempdir("utf8");
    write(&dir, "a.rs", "fn a() {}\n");
    let mut file = fs::File::create(dir.join("bad.rs")).unwrap();
    file.write_all(&[0xff, 0xfe, b'a']).unwrap();

    let report = loc_core::count_paths(std::slice::from_ref(&dir), &Options::default()).unwrap();
    assert_eq!(report.files.len(), 1);
    assert_eq!(report.skipped.len(), 1);
    assert!(report.skipped[0].reason.contains("UTF-8"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn empty_files_are_dropped_by_default() {
    let dir = tempdir("partial");
    write(&dir, "empty.rs", "");
    write(&dir, "no-newline.rs", "fn x() {}");
    write(&dir, "open-block.rs", "/* never closed\nfn y() {}\n");
    write(&dir, "truncated-string.rs", "let s = \"unterminated\n");

    let report = loc_core::count_paths(std::slice::from_ref(&dir), &Options::default()).unwrap();
    // The empty file is dropped (cloc behaviour); the other three are counted.
    assert_eq!(report.files.len(), 3);
    assert_eq!(report.total().code, 2); // no-newline: 1, truncated: 1

    let counting_empty = Options {
        count_empty: true,
        ..Options::default()
    };
    let report = loc_core::count_paths(std::slice::from_ref(&dir), &counting_empty).unwrap();
    assert_eq!(report.files.len(), 4);
    assert_eq!(report.total().code, 2);

    let _ = fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------------------
// .gitignore integration
// ---------------------------------------------------------------------------

/// Build the tree used by the gitignore tests:
///
/// ```text
/// .git/                     (marker)
/// .gitignore                generated/, node_modules/, *.min.js, !keep.min.js
/// src/main.rs               counted
/// src/.gitignore            !special.min.js
/// src/special.min.js        counted (re-included by the deeper file)
/// src/other.min.js          ignored
/// generated/code.rs         ignored directory
/// node_modules/pkg/a.js     ignored directory
/// bundle.min.js             ignored
/// keep.min.js               counted (negation)
/// ```
fn gitignore_tree(name: &str) -> PathBuf {
    let dir = tempdir(name);
    fs::create_dir_all(dir.join(".git")).unwrap();
    write(
        &dir,
        ".gitignore",
        "# build output\ngenerated/\nnode_modules/\n*.min.js\n!keep.min.js\n",
    );
    write(&dir, "src/.gitignore", "!special.min.js\n");
    write(&dir, "src/main.rs", "fn main() {}\n");
    write(&dir, "src/special.min.js", "var s = 1;\n");
    write(&dir, "src/other.min.js", "var o = 1;\n");
    write(&dir, "generated/code.rs", "fn gen() {}\n");
    write(&dir, "node_modules/pkg/a.js", "const a = 1;\n");
    write(&dir, "bundle.min.js", "var b = 1;\n");
    write(&dir, "keep.min.js", "var k = 1;\n");
    dir
}

#[test]
fn gitignore_auto_mode_applies_rules_in_a_repo() {
    let dir = gitignore_tree("gi-auto");
    let report = loc_core::count_paths(std::slice::from_ref(&dir), &Options::default()).unwrap();

    let mut counted: Vec<String> = report
        .files
        .iter()
        .map(|file| slash(&file.path.display().to_string()))
        .collect();
    counted.sort();

    assert_eq!(
        counted,
        vec!["keep.min.js", "src/main.rs", "src/special.min.js"],
        "got {counted:?}"
    );
    assert_eq!(report.gitignore_files, 2, "root and src/.gitignore");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn no_gitignore_counts_ignored_files() {
    let dir = gitignore_tree("gi-off");
    let options = Options {
        gitignore: GitignoreMode::Off,
        ..Options::default()
    };
    let report = loc_core::count_paths(std::slice::from_ref(&dir), &options).unwrap();

    // generated/, node_modules/ are still skipped by DEFAULT_EXCLUDES, but the
    // ignored files themselves come back.
    let paths: Vec<String> = report
        .files
        .iter()
        .map(|file| slash(&file.path.display().to_string()))
        .collect();
    assert!(paths.contains(&"bundle.min.js".to_string()));
    assert!(paths.contains(&"src/other.min.js".to_string()));
    assert!(paths.contains(&"src/main.rs".to_string()));
    assert_eq!(report.gitignore_files, 0);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn gitignore_on_forces_rules_outside_a_repo() {
    let dir = tempdir("gi-on");
    write(&dir, ".gitignore", "*.gen.rs\n");
    write(&dir, "a.rs", "fn a() {}\n");
    write(&dir, "b.gen.rs", "fn b() {}\n");

    let options = Options {
        gitignore: GitignoreMode::On,
        ..Options::default()
    };
    let report = loc_core::count_paths(std::slice::from_ref(&dir), &options).unwrap();
    assert_eq!(report.files.len(), 1);
    assert!(report.files[0].path.ends_with("a.rs"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn gitignore_ancestors_are_loaded_when_scanning_a_subdirectory() {
    // Running `loc src` inside a repo must still respect the root .gitignore.
    let dir = gitignore_tree("gi-ancestor");
    let sub = dir.join("src");

    let report = loc_core::count_paths(std::slice::from_ref(&sub), &Options::default()).unwrap();
    let paths: Vec<String> = report
        .files
        .iter()
        .map(|file| slash(&file.path.display().to_string()))
        .collect();

    assert_eq!(paths.len(), 2, "got {paths:?}");
    assert!(paths.contains(&"main.rs".to_string()));
    assert!(paths.contains(&"special.min.js".to_string()));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn git_cannot_reinclude_inside_an_ignored_directory() {
    // git's documented behaviour: `!file` cannot resurrect a file under an
    // ignored directory, because git never descends into it.
    let dir = tempdir("gi-nested-negation");
    fs::create_dir_all(dir.join(".git")).unwrap();
    write(&dir, ".gitignore", "ignored/\n!ignored/keep.rs\n");
    write(&dir, "ignored/keep.rs", "fn k() {}\n");
    write(&dir, "a.rs", "fn a() {}\n");

    let report = loc_core::count_paths(std::slice::from_ref(&dir), &Options::default()).unwrap();
    assert_eq!(report.files.len(), 1);
    assert!(report.files[0].path.ends_with("a.rs"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn ignorer_public_api_matches_git_semantics() {
    let mut ignorer = Ignorer::new();
    ignorer.push_file("", "target\n/build\n*.log\n!keep.log\n");

    assert!(ignorer.is_ignored(Path::new("target"), true));
    assert!(ignorer.is_ignored(Path::new("a/target"), true));
    assert!(ignorer.is_ignored(Path::new("build"), true));
    assert!(!ignorer.is_ignored(Path::new("a/build"), true), "anchored");
    assert!(ignorer.is_ignored(Path::new("x.log"), false));
    assert!(!ignorer.is_ignored(Path::new("keep.log"), false), "negated");
    assert_eq!(ignorer.len(), 1);
}
