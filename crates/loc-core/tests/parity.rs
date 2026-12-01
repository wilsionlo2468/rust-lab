//! Regression tests for discrepancies found against a real repository.
//!
//! Every test here exists because a real project produced a different number
//! than a `git ls-files`-based script. They pin the *reason* for the
//! difference, not just the number, so the behaviour cannot silently regress.

use loc_core::{GitignoreMode, Options};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

fn tempdir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("loc-diff-{}-{name}", std::process::id()));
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

/// Only run git-dependent tests when git is actually available.
fn git_available() -> bool {
    Command::new("git")
        .arg("--version")
        .output()
        .map(|out| out.status.success())
        .unwrap_or(false)
}

fn init_repo(dir: &Path) {
    let run = |args: &[&str]| {
        let status = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@t")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@t")
            .output()
            .expect("git should run");
        assert!(
            status.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&status.stderr)
        );
    };
    run(&["init", "-q"]);
}

/// Normalise separators so assertions work on Windows too.
///
/// Paths from a filesystem walk use the OS separator (`\` on Windows), while
/// paths built from `git ls-files` output keep `/`. Comparing raw strings would
/// make these tests fail on Windows for reasons unrelated to the behaviour under
/// test.
fn slash(path: &str) -> String {
    path.replace('\\', "/")
}

#[test]
fn git_info_exclude_is_honoured() {
    // A real repository ignored its agent worktrees in `.git/info/exclude`
    // rather than `.gitignore`. Missing that file made the counts 2.5x too
    // large because every worktree was counted a second time.
    let dir = tempdir("info-exclude");
    init_repo(&dir);

    write(&dir, ".gitignore", "target/\n");
    write(
        &dir,
        ".git/info/exclude",
        "# local, uncommitted\n/.worktrees/\n",
    );
    write(&dir, "src/main.rs", "fn main() {}\n");
    write(&dir, "target/gen.rs", "fn gen() {}\n");
    write(&dir, ".worktrees/other/src/copy.rs", "fn copy() {}\n");

    let report = loc_core::count_paths(std::slice::from_ref(&dir), &Options::default()).unwrap();

    let paths: Vec<String> = report
        .files
        .iter()
        .map(|file| slash(&file.path.display().to_string()))
        .collect();
    assert_eq!(paths, vec!["src/main.rs"], "got {paths:?}");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn git_ls_files_mode_matches_git_exactly() {
    if !git_available() {
        eprintln!("skipping: git not installed");
        return;
    }

    let dir = tempdir("ls-files");
    init_repo(&dir);

    write(&dir, ".gitignore", "ignored/\n*.gen.rs\n");
    write(&dir, ".git/info/exclude", "excluded.txt\n");
    write(&dir, "src/main.rs", "fn main() {}\n// note\n\n");
    write(&dir, "src/lib.rs", "pub fn x() {}\n");
    write(&dir, "sub/a.py", "# c\nx = 1\n");
    write(&dir, "ignored/skip.rs", "fn skip() {}\n");
    write(&dir, "gen.gen.rs", "fn gen() {}\n");
    write(&dir, "excluded.txt", "nope\n");

    let options = Options {
        gitignore: GitignoreMode::GitLsFiles,
        ..Options::default()
    };
    let report = loc_core::count_paths(std::slice::from_ref(&dir), &options).unwrap();

    let mut got: Vec<String> = report
        .files
        .iter()
        .map(|file| slash(&file.path.display().to_string()))
        .collect();
    got.sort();

    assert_eq!(got, vec!["src/lib.rs", "src/main.rs", "sub/a.py"]);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn git_ls_files_counts_match_the_git_script_result() {
    if !git_available() {
        eprintln!("skipping: git not installed");
        return;
    }

    // Reproduces the exact logic of the PowerShell script this was compared
    // against: `git ls-files -c -o --exclude-standard`, then count lines.
    let dir = tempdir("parity");
    init_repo(&dir);

    write(&dir, ".gitignore", "*.log\n");
    write(&dir, "a.rs", "fn a() {}\n// c\n\n");
    write(&dir, "b.py", "# c\nx = 1\ny = 2\n");
    write(&dir, "c.ts", "const x = 1;\n");
    write(&dir, "noise.log", "n\n");

    let output = Command::new("git")
        .arg("-C")
        .arg(&dir)
        .args(["ls-files", "-c", "-o", "--exclude-standard"])
        .output()
        .unwrap();
    let listed: Vec<String> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::to_owned)
        .collect();
    assert_eq!(listed.len(), 4, "git sees 4 files, got {listed:?}");

    let options = Options {
        gitignore: GitignoreMode::GitLsFiles,
        ..Options::default()
    };
    let report = loc_core::count_paths(std::slice::from_ref(&dir), &options).unwrap();

    // `.gitignore` is in git's list but is VCS metadata, so it is not counted.
    assert_eq!(report.files.len(), 3);
    // a.rs: 1 code 1 comment 1 blank; b.py: 2 code 1 comment; c.ts: 1 code
    let total = report.total();
    assert_eq!(total.code, 4);
    assert_eq!(total.comment, 2);
    assert_eq!(total.blank, 1);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn empty_files_are_excluded_like_git_scripts_should() {
    // A PowerShell script reports an empty `__init__.py` as a file with zero
    // lines, inflating the file count without changing the code total. cloc
    // drops them, and so do we by default.
    let dir = tempdir("empty");
    write(&dir, "a.py", "x = 1\n");
    write(&dir, "empty1.py", "");
    write(&dir, "empty2.py", "");

    let report = loc_core::count_paths(std::slice::from_ref(&dir), &Options::default()).unwrap();
    assert_eq!(report.files.len(), 1, "empty files dropped");

    let with_empty = Options {
        count_empty: true,
        ..Options::default()
    };
    let report = loc_core::count_paths(std::slice::from_ref(&dir), &with_empty).unwrap();
    assert_eq!(report.files.len(), 3, "--count-empty keeps them");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn markdown_headings_are_not_comments() {
    // The PowerShell script treated `#` as a comment marker, so every Markdown
    // heading was reported as a comment line. In Markdown `#` is a heading.
    let dir = tempdir("markdown");
    write(
        &dir,
        "doc.md",
        "# Title\n\nSome text.\n\n## Section\n\n<!-- a comment -->\n",
    );

    let report = loc_core::count_paths(std::slice::from_ref(&dir), &Options::default()).unwrap();
    let counts = report.files[0].counts;

    // 3 content lines are code, only the HTML comment is a comment, 3 are blank.
    assert_eq!(counts.code, 3, "headings are content");
    assert_eq!(counts.comment, 1, "only <!-- --> is a comment");
    assert_eq!(counts.blank, 3);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn extensionless_files_are_detected_from_content() {
    // Dockerfiles without an extension, and Jenkinsfiles, were silently dropped.
    let dir = tempdir("extensionless");
    write(&dir, "Dockerfile", "FROM alpine\n# comment\nRUN echo hi\n");
    write(&dir, "Jenkinsfile", "pipeline {\n}\n");
    write(&dir, "myscript", "#!/bin/bash\n# comment\necho hi\n");

    let report = loc_core::count_paths(std::slice::from_ref(&dir), &Options::default()).unwrap();

    let languages: Vec<&str> = report.files.iter().map(|file| file.language).collect();
    assert!(languages.contains(&"Dockerfile"), "got {languages:?}");
    assert!(languages.contains(&"Shell"), "got {languages:?}");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn config_and_plaintext_are_no_longer_silently_ignored() {
    // `.conf`, `.env.example`, `.gitattributes` and `.txt` were dropped entirely,
    // which made the totals smaller than any git-based script.
    let dir = tempdir("configfiles");
    write(&dir, "nginx.conf", "# config\nevents {}\n");
    write(&dir, "notes.txt", "hello\nworld\n");

    let report = loc_core::count_paths(std::slice::from_ref(&dir), &Options::default()).unwrap();

    let by_lang: Vec<(&str, u64)> = report
        .files
        .iter()
        .map(|file| (file.language, file.counts.code))
        .collect();
    assert!(
        by_lang.iter().any(|(lang, _)| *lang == "Config File"),
        "got {by_lang:?}"
    );
    assert!(
        by_lang.iter().any(|(lang, _)| *lang == "Plain Text"),
        "got {by_lang:?}"
    );

    let _ = fs::remove_dir_all(&dir);
}
