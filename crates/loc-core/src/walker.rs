//! Directory traversal: decide which files to count and read them safely.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::gitignore::Ignorer;
use crate::language::Language;
use crate::scanner::{Counts, Scanner};

/// Directories skipped by default. They are noise in a LOC count and can be
/// huge, so skipping them is both faster and more accurate.
pub const DEFAULT_EXCLUDES: &[&str] = &[
    ".git",
    ".hg",
    ".svn",
    ".jj",
    "node_modules",
    "target",
    "vendor",
    "dist",
    "build",
    ".venv",
    "venv",
    "__pycache__",
    ".mypy_cache",
    ".pytest_cache",
    ".tox",
    ".gradle",
    ".idea",
    ".vscode",
    ".next",
    ".nuxt",
    "coverage",
    "Pods",
    ".terraform",
];

/// When to consult Git ignore rules.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum GitignoreMode {
    /// Ignore Git ignore files entirely.
    Off,
    /// Use them only when a Git repository is detected.
    #[default]
    Auto,
    /// Always honour them, repository or not.
    On,
    /// Ask `git ls-files` which files exist, and count exactly those.
    ///
    /// This is the only mode that is guaranteed to agree with `git status`:
    /// it inherits `.git/info/exclude`, `core.excludesFile`, sparse checkouts
    /// and nested repositories for free, because git itself answers.
    /// Requires the `git` binary; falls back to [`GitignoreMode::Auto`] when it
    /// is unavailable.
    GitLsFiles,
}

/// Knobs for a count run.
#[derive(Debug, Clone)]
pub struct Options {
    /// Directory names to skip, in addition to [`DEFAULT_EXCLUDES`].
    pub extra_excludes: Vec<String>,
    /// Whether to skip the built-in [`DEFAULT_EXCLUDES`].
    pub no_default_excludes: bool,
    /// Skip files larger than this; 0 means no limit.
    pub max_size: u64,
    /// Count files with an unknown extension as this language.
    pub force_language: Option<&'static str>,
    /// Follow symbolic links while walking.
    pub follow_symlinks: bool,
    /// Do not recurse into subdirectories.
    pub no_recursive: bool,
    /// Only count files whose path contains one of these substrings.
    pub include_patterns: Vec<String>,
    /// Only count files whose path ends with one of these suffixes.
    pub include_exts: Vec<String>,
    /// Paths (substring match) to exclude in addition to directory names.
    pub exclude_paths: Vec<String>,
    /// Whether `.gitignore` files are respected.
    pub gitignore: GitignoreMode,
    /// Count only files modified within this many days (0 = no limit).
    pub modified_within_days: Option<u64>,
    /// Include files that contain no lines at all.
    ///
    /// Off by default, matching cloc: an empty `__init__.py` never affects the
    /// code total, but it does inflate the file count.
    pub count_empty: bool,
    /// Reproduce cloc's per-line scanning instead of tracking multi-line strings.
    ///
    /// cloc treats each line independently, so a line starting with `//` inside
    /// a multi-line string is counted as a comment. That is a known
    /// approximation. This tool tracks string state, which is more accurate but
    /// differs from cloc on files with multi-line string literals. Enable this
    /// flag when you need the numbers to match cloc exactly.
    pub cloc_compat: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            extra_excludes: Vec::new(),
            no_default_excludes: false,
            max_size: 8 * 1024 * 1024,
            force_language: None,
            follow_symlinks: false,
            no_recursive: false,
            include_patterns: Vec::new(),
            include_exts: Vec::new(),
            exclude_paths: Vec::new(),
            gitignore: GitignoreMode::default(),
            modified_within_days: None,
            count_empty: false,
            cloc_compat: false,
        }
    }
}

/// Normalise a path for substring matching against user patterns.
///
/// Users type forward slashes (`--include src/api`) on every platform, but on
/// Windows a path renders as `src\api`. Normalising here means the same pattern
/// works everywhere instead of silently matching nothing.
fn matchable(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

impl Options {
    fn is_excluded_dir(&self, name: &str) -> bool {
        let builtin = !self.no_default_excludes && DEFAULT_EXCLUDES.contains(&name);
        builtin || self.extra_excludes.iter().any(|ex| ex == name)
    }

    fn is_excluded_path(&self, path: &Path) -> bool {
        !self.exclude_paths.is_empty()
            && self
                .exclude_paths
                .iter()
                .any(|pattern| matchable(path).contains(&pattern.replace('\\', "/")))
    }

    fn passes_include_filter(&self, path: &Path) -> bool {
        if !self.include_patterns.is_empty()
            && !self
                .include_patterns
                .iter()
                .any(|pattern| matchable(path).contains(&pattern.replace('\\', "/")))
        {
            return false;
        }

        if !self.include_exts.is_empty() {
            let ext = path
                .extension()
                .and_then(|ext| ext.to_str())
                .map(str::to_ascii_lowercase);
            let matched = ext.is_some_and(|ext| {
                self.include_exts
                    .iter()
                    .any(|candidate| candidate.trim_start_matches('.') == ext)
            });
            if !matched {
                return false;
            }
        }

        true
    }

    fn forced(&self) -> Option<&'static Language> {
        let name = self.force_language?;
        Language::all()
            .iter()
            .find(|lang| lang.name.eq_ignore_ascii_case(name))
    }

    fn is_recent_enough(&self, modified: Option<std::time::SystemTime>) -> bool {
        let Some(days) = self.modified_within_days else {
            return true;
        };
        let Some(modified) = modified else {
            return true;
        };
        let Ok(age) = std::time::SystemTime::now().duration_since(modified) else {
            return true;
        };
        age.as_secs() <= days.saturating_mul(86_400)
    }
}

/// Per-file result.
#[derive(Debug, Clone)]
pub struct FileStat {
    /// Path as shown to the user (relative to the scanned root when possible).
    pub path: PathBuf,
    /// Language the file was counted as.
    pub language: &'static str,
    /// Line breakdown.
    pub counts: Counts,
    /// Size on disk in bytes.
    pub size: u64,
    /// Documentation embedded in this file, when the language has any.
    ///
    /// These lines are **included** in `counts`; this field reports the subset
    /// that is rendered documentation (Rust `///` and `//!`), which tokei presents
    /// as a separate child language.
    pub embedded: Option<(&'static str, crate::embed::Embedded)>,
}

/// A file or directory that could not be read.
#[derive(Debug, Clone)]
pub struct Skipped {
    /// Offending path.
    pub path: PathBuf,
    /// Why it was skipped.
    pub reason: String,
}

/// Aggregate result of a count run.
#[derive(Debug, Default)]
pub struct Report {
    /// All counted files, in traversal order.
    pub files: Vec<FileStat>,
    /// Files that were skipped, with a reason.
    pub skipped: Vec<Skipped>,
    /// Number of `.gitignore` files that influenced the run.
    pub gitignore_files: usize,
}

impl Report {
    /// Totals for one language.
    pub fn language_counts(&self, language: &str) -> Counts {
        self.files
            .iter()
            .filter(|file| file.language == language)
            .fold(Counts::default(), |acc, file| acc.merged(file.counts))
    }

    /// Totals across every counted file.
    pub fn total(&self) -> Counts {
        self.files
            .iter()
            .fold(Counts::default(), |acc, file| acc.merged(file.counts))
    }

    /// `(language, files, counts)` per language, sorted by name.
    pub fn language_file_counts(&self) -> Vec<(&'static str, usize, Counts)> {
        let mut map: std::collections::BTreeMap<&'static str, (usize, Counts)> =
            std::collections::BTreeMap::new();
        for file in &self.files {
            let entry = map.entry(file.language).or_default();
            entry.0 += 1;
            entry.1.add(file.counts);
        }
        map.into_iter()
            .map(|(lang, (files, counts))| (lang, files, counts))
            .collect()
    }

    /// `(child language, files, counts)` for documentation embedded in source.
    ///
    /// Mirrors tokei's `|- Markdown` rows: the lines are already part of each
    /// file's totals, so this is a **view**, not an addition. Presenting it as an
    /// extra row would double-count, which is why it has its own accessor.
    pub fn embedded_counts(&self) -> Vec<(&'static str, usize, Counts)> {
        let mut map: std::collections::BTreeMap<&'static str, (usize, Counts)> =
            std::collections::BTreeMap::new();
        for file in &self.files {
            if let Some((child, embedded)) = file.embedded {
                if embedded.is_empty() {
                    continue;
                }
                let entry = map.entry(child).or_default();
                entry.0 += 1;
                entry.1.add(crate::embed::as_counts(embedded));
            }
        }
        map.into_iter()
            .map(|(lang, (files, counts))| (lang, files, counts))
            .collect()
    }
}

/// Walk every path, count matching files, and collect the report.
///
/// Unreadable files are collected in [`Report::skipped`] rather than failing the
/// whole run — one binary blob should not abort a repository scan.
pub fn count_paths(paths: &[PathBuf], options: &Options) -> io::Result<Report> {
    if options.gitignore == GitignoreMode::GitLsFiles {
        match count_via_git(paths, options) {
            Ok(report) => return Ok(report),
            Err(err) => {
                // Falling back keeps the tool usable on machines without git,
                // but the user needs to know the answer will differ.
                eprintln!(
                    "warning: `git ls-files` failed ({err}); falling back to filesystem walk"
                );
                let fallback = Options {
                    gitignore: GitignoreMode::Auto,
                    ..options.clone()
                };
                return count_paths(paths, &fallback);
            }
        }
    }

    let mut report = Report::default();
    let mut queue: Vec<(PathBuf, PathBuf)> = Vec::new();

    for path in paths {
        let meta = match fs::symlink_metadata(path) {
            Ok(meta) => meta,
            Err(err) => {
                report.skipped.push(Skipped {
                    path: path.clone(),
                    reason: err.to_string(),
                });
                continue;
            }
        };

        if meta.is_dir() {
            let mut ignorer = match options.gitignore {
                GitignoreMode::Off => Ignorer::new(),
                GitignoreMode::Auto | GitignoreMode::On => Ignorer::load_ancestors(path),
                GitignoreMode::GitLsFiles => unreachable!("handled above"),
            };
            // `load_ancestors` already loaded `<root>/.gitignore` when a
            // repository was found. Outside a repository it returns nothing, so
            // the root's own file still needs reading in `On` mode.
            if Ignorer::repo_root(path).is_none() {
                push_local_gitignore(&mut ignorer, path, options, &mut report);
            } else {
                report.gitignore_files = ignorer.len();
            }

            // When scanning a directory, displayed paths are relative to it.
            walk_dir(path, path, options, &mut ignorer, &mut report, &mut queue)?;
        } else if meta.is_file() {
            queue.push((path.clone(), path.clone()));
        }
    }

    analyse_parallel(&mut report, queue, options);
    Ok(report)
}

/// One file's analysis, tagged with its position in the queue.
///
/// The index is what makes the merge deterministic: threads finish in any order,
/// but the report is assembled in queue order.
type Analysed = (usize, Result<Option<FileStat>, Skipped>);

/// Analyse every queued file, spreading the work across cores.
///
/// The file list is the only shared state; each thread owns its output and the
/// results are merged in queue order afterwards. That keeps the report
/// deterministic regardless of thread scheduling, which matters because reports
/// are diffed in CI.
fn analyse_parallel(report: &mut Report, queue: Vec<(PathBuf, PathBuf)>, options: &Options) {
    if queue.is_empty() {
        return;
    }

    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
        .clamp(1, 16)
        // Tiny inputs are not worth the spawn cost.
        .min(queue.len().div_ceil(256).max(1));

    if threads <= 1 {
        for (path, root) in queue {
            count_file(&path, Some(&root), options, report);
        }
        return;
    }

    let next = std::sync::atomic::AtomicUsize::new(0);
    let mut per_thread: Vec<Vec<Analysed>> = Vec::with_capacity(threads);

    std::thread::scope(|scope| {
        let mut handles = Vec::with_capacity(threads);
        for _ in 0..threads {
            let next = &next;
            let queue = &queue;
            handles.push(scope.spawn(move || {
                let mut local = Vec::new();
                loop {
                    let index = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some((path, root)) = queue.get(index) else {
                        break;
                    };
                    local.push((index, analyse_file(path, Some(root), options)));
                }
                local
            }));
        }
        for handle in handles {
            per_thread.push(handle.join().expect("worker thread panicked"));
        }
    });

    // Merge in queue order so the output is byte-identical to a sequential run.
    let mut merged: Vec<Analysed> = per_thread.into_iter().flatten().collect();
    merged.sort_by_key(|(index, _)| *index);

    for (_, result) in merged {
        match result {
            Ok(Some(stat)) => report.files.push(stat),
            Ok(None) => {}
            Err(skipped) => report.skipped.push(skipped),
        }
    }
}

/// not ignored.
///
/// `-z` avoids quoting/escaping issues with unusual file names.
fn count_via_git(paths: &[PathBuf], options: &Options) -> io::Result<Report> {
    let mut report = Report::default();

    for root in paths {
        let output = std::process::Command::new("git")
            .arg("-C")
            .arg(root)
            .args([
                "ls-files",
                "-z",
                "--cached",
                "--others",
                "--exclude-standard",
            ])
            .output()?;

        if !output.status.success() {
            return Err(io::Error::other(format!(
                "git ls-files exited with {}: {}",
                output.status,
                String::from_utf8_lossy(&output.stderr).trim()
            )));
        }

        report.gitignore_files = 1; // the repository answered for the whole tree

        for raw in output.stdout.split(|byte| *byte == 0) {
            if raw.is_empty() {
                continue;
            }
            let Ok(relative) = std::str::from_utf8(raw) else {
                report.skipped.push(Skipped {
                    path: PathBuf::from(String::from_utf8_lossy(raw).into_owned()),
                    reason: "git path is not valid UTF-8".to_string(),
                });
                continue;
            };
            let path = root.join(relative);
            count_file(&path, Some(root), options, &mut report);
        }
    }

    Ok(report)
}

/// Load `<dir>/.gitignore` into the stack, if it exists and gitignore is enabled.
fn push_local_gitignore(ignorer: &mut Ignorer, dir: &Path, options: &Options, report: &mut Report) {
    if options.gitignore == GitignoreMode::Off {
        return;
    }
    let path = dir.join(".gitignore");
    if let Ok(text) = fs::read_to_string(&path) {
        ignorer.push_file(dir, &text);
        report.gitignore_files += 1;
    }
}

/// `root` is used to render relative paths; `dir` is the directory being read.
fn walk_dir(
    root: &Path,
    dir: &Path,
    options: &Options,
    ignorer: &mut Ignorer,
    report: &mut Report,
    queue: &mut Vec<(PathBuf, PathBuf)>,
) -> io::Result<()> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(err) => {
            report.skipped.push(Skipped {
                path: dir.to_path_buf(),
                reason: err.to_string(),
            });
            return Ok(());
        }
    };

    // Sorted for deterministic output, which makes reports diffable in CI.
    let mut entries: Vec<_> = entries.filter_map(Result::ok).collect();
    entries.sort_by_key(|entry| entry.file_name());

    for entry in entries {
        let path = entry.path();
        let file_type = match entry.file_type() {
            Ok(kind) => kind,
            Err(err) => {
                report.skipped.push(Skipped {
                    path,
                    reason: err.to_string(),
                });
                continue;
            }
        };

        let is_dir = if file_type.is_symlink() {
            if !options.follow_symlinks {
                continue;
            }
            match fs::metadata(&path) {
                Ok(meta) => meta.is_dir(),
                Err(err) => {
                    report.skipped.push(Skipped {
                        path,
                        reason: err.to_string(),
                    });
                    continue;
                }
            }
        } else {
            file_type.is_dir()
        };

        if is_dir {
            if options.no_recursive {
                continue;
            }
            let name = entry.file_name();
            if options.is_excluded_dir(&name.to_string_lossy()) {
                continue;
            }
            if options.is_excluded_path(&path) {
                continue;
            }
            // Testing the directory itself (not its children) is what makes
            // negations inside an ignored directory behave like git: we never
            // descend, so `!keep.log` under an ignored dir cannot resurrect it.
            if !ignorer.is_empty() && ignorer.is_ignored(&path, true) {
                continue;
            }

            // Load this directory's own `.gitignore` before descending.
            let pushed = push_child_gitignore(ignorer, &path, options, report);

            walk_dir(root, &path, options, ignorer, report, queue)?;

            if pushed {
                ignorer.pop();
            }
        } else {
            if options.is_excluded_path(&path) {
                continue;
            }
            if !ignorer.is_empty() && ignorer.is_ignored(&path, false) {
                continue;
            }
            queue.push((path, root.to_path_buf()));
        }
    }

    Ok(())
}

/// Push `<dir>/.gitignore` if gitignore handling is on. Returns whether a layer
/// was pushed so the caller knows to pop it.
fn push_child_gitignore(
    ignorer: &mut Ignorer,
    dir: &Path,
    options: &Options,
    report: &mut Report,
) -> bool {
    if options.gitignore == GitignoreMode::Off {
        return false;
    }
    let path = dir.join(".gitignore");
    if let Ok(text) = fs::read_to_string(&path) {
        ignorer.push_file(dir, &text);
        report.gitignore_files += 1;
        true
    } else {
        false
    }
}

/// Read the first line of a file to guess its language.
///
/// Only used for files with no extension; failure is silent because an
/// unreadable file will produce a better error in [`count_file`].
fn peek_language(path: &Path) -> Option<&'static Language> {
    use std::io::{BufRead, BufReader};

    let file = fs::File::open(path).ok()?;
    let mut first = String::new();
    BufReader::new(file).read_line(&mut first).ok()?;
    Language::detect_content(first.trim_end_matches(['\r', '\n']))
}

/// File names that are version-control plumbing rather than source code.
fn is_vcs_metadata(path: &Path) -> bool {
    const NAMES: &[&str] = &[
        ".gitignore",
        ".gitattributes",
        ".gitmodules",
        ".dockerignore",
        ".editorconfig",
    ];
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| {
            NAMES
                .iter()
                .any(|candidate| candidate.eq_ignore_ascii_case(name))
        })
}

/// Analyse a single file without touching [`Report`], so the work can run on any
/// thread.
///
/// Returns `None` for files that are simply out of scope (unknown language,
/// filtered out), `Ok(stat)` for counted files, and `Err(skipped)` for files that
/// were rejected for a reason worth reporting.
fn analyse_file(
    path: &Path,
    root: Option<&Path>,
    options: &Options,
) -> Result<Option<FileStat>, Skipped> {
    let shown = match root {
        Some(root) => path.strip_prefix(root).unwrap_or(path).to_path_buf(),
        None => path.to_path_buf(),
    };

    if !options.passes_include_filter(&shown) {
        return Ok(None);
    }

    let lang = match Language::detect(path).or_else(|| options.forced()) {
        Some(lang) => lang,
        None => {
            // Extensionless files (Dockerfile, Jenkinsfile, `acl`) are common in
            // repositories, so peek at the first line before giving up.
            if path.extension().is_some() {
                return Ok(None);
            }
            match peek_language(path) {
                Some(lang) => lang,
                None => return Ok(None),
            }
        }
    };

    // VCS metadata is never source code. The walker already prunes `.git/`, but
    // an explicit `loc .gitignore` would otherwise report it as a config file.
    if is_vcs_metadata(path) {
        return Ok(None);
    }

    let meta = fs::metadata(path).map_err(|err| Skipped {
        path: shown.clone(),
        reason: err.to_string(),
    })?;

    if options.max_size > 0 && meta.len() > options.max_size {
        return Err(Skipped {
            path: shown,
            reason: format!("larger than {} bytes", options.max_size),
        });
    }

    if !options.is_recent_enough(meta.modified().ok()) {
        return Ok(None);
    }

    let bytes = fs::read(path).map_err(|err| Skipped {
        path: shown.clone(),
        reason: err.to_string(),
    })?;

    // Binary files (NUL byte in the first 8 KiB) are skipped, not counted as
    // thousands of garbage lines.
    let probe = &bytes[..bytes.len().min(8192)];
    if probe.contains(&0) {
        return Err(Skipped {
            path: shown,
            reason: "binary file".to_string(),
        });
    }

    let text = String::from_utf8(bytes).map_err(|err| Skipped {
        path: shown.clone(),
        reason: format!("not valid UTF-8: {err}"),
    })?;

    let mut scanner = Scanner::new(lang);
    // cloc compatibility: reset the scanner on every line so multi-line strings
    // do not suppress a line that merely starts with a comment marker.
    let counts = if options.cloc_compat {
        let mut totals = Counts::default();
        for line in text.lines() {
            let mut fresh = Scanner::new(lang);
            match fresh.scan_line(line) {
                crate::scanner::LineKind::Blank => totals.blank += 1,
                crate::scanner::LineKind::Comment | crate::scanner::LineKind::Docstring => {
                    totals.comment += 1
                }
                crate::scanner::LineKind::Code => totals.code += 1,
            }
        }
        totals
    } else {
        scanner.scan_str(&text)
    };

    // Documentation comments are a Markdown document living in a source file.
    // tokei surfaces them as a child language; do the same, without a second pass.
    let embedded = crate::embed::documented_as(lang).map(|child| {
        let doc_lines = crate::embed::rust_doc_lines(text.lines());
        (child, crate::embed::extract(&doc_lines))
    });

    // An empty file costs nothing in code lines but inflates file counts, which
    // makes `git ls-files` and filesystem walks disagree. cloc drops them, so we
    // do too unless `--count-empty` asks otherwise.
    if !options.count_empty && counts.total() == 0 {
        return Ok(None);
    }

    Ok(Some(FileStat {
        path: shown,
        language: lang.name,
        counts,
        size: meta.len(),
        embedded,
    }))
}

/// Count one file and fold the result into `report`. Used by the sequential
/// paths; the parallel path calls [`analyse_file`] directly.
fn count_file(path: &Path, root: Option<&Path>, options: &Options, report: &mut Report) {
    match analyse_file(path, root, options) {
        Ok(Some(stat)) => report.files.push(stat),
        Ok(None) => {}
        Err(skipped) => report.skipped.push(skipped),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn tempdir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("loc-core-test-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Normalise separators so assertions work on Windows too.
    fn slash(path: &Path) -> String {
        path.to_string_lossy().replace('\\', "/")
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

    #[test]
    fn counts_a_small_tree() {
        let dir = tempdir("tree");
        write(&dir, "a.rs", "fn main() {}\n// hi\n\n");
        write(&dir, "b.py", "# c\nx = 1\n");
        write(&dir, "notes.xyz", "ignored\n");

        let report = count_paths(std::slice::from_ref(&dir), &Options::default()).unwrap();

        assert_eq!(report.files.len(), 2);
        let total = report.total();
        assert_eq!(total.code, 2);
        assert_eq!(total.comment, 2);
        assert_eq!(total.blank, 1);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn skips_excluded_directories() {
        let dir = tempdir("exclude");
        write(&dir, "src/a.rs", "fn a() {}\n");
        write(&dir, "target/b.rs", "fn b() {}\n");

        let report = count_paths(std::slice::from_ref(&dir), &Options::default()).unwrap();
        assert_eq!(report.files.len(), 1);
        assert!(report.files[0].path.ends_with("a.rs"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn skips_binary_files() {
        let dir = tempdir("binary");
        write(&dir, "a.rs", "fn a() {}\n");
        let mut file = fs::File::create(dir.join("blob.rs")).unwrap();
        file.write_all(&[0u8, 1, 2, 0]).unwrap();

        let report = count_paths(std::slice::from_ref(&dir), &Options::default()).unwrap();
        assert_eq!(report.files.len(), 1);
        assert!(report.skipped.iter().any(|s| s.reason == "binary file"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn include_filter_limits_files() {
        let dir = tempdir("filter");
        write(&dir, "src/a.rs", "fn a() {}\n");
        write(&dir, "src/b.rs", "fn b() {}\n");

        let options = Options {
            include_patterns: vec!["a.rs".to_string()],
            ..Options::default()
        };
        let report = count_paths(std::slice::from_ref(&dir), &options).unwrap();
        assert_eq!(report.files.len(), 1);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn include_ext_filter() {
        let dir = tempdir("extfilter");
        write(&dir, "a.rs", "fn a() {}\n");
        write(&dir, "b.py", "x = 1\n");

        let options = Options {
            include_exts: vec!["rs".to_string()],
            ..Options::default()
        };
        let report = count_paths(std::slice::from_ref(&dir), &options).unwrap();
        assert_eq!(report.files.len(), 1);
        assert_eq!(report.files[0].language, "Rust");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn language_totals_group_by_language() {
        let dir = tempdir("group");
        write(&dir, "a.rs", "fn a() {}\n");
        write(&dir, "b.rs", "fn b() {}\n");
        write(&dir, "c.py", "x = 1\n");

        let report = count_paths(std::slice::from_ref(&dir), &Options::default()).unwrap();
        let groups = report.language_file_counts();
        let rust = groups.iter().find(|(l, _, _)| *l == "Rust").unwrap();
        assert_eq!(rust.1, 2);
        assert_eq!(rust.2.code, 2);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn gitignore_auto_ignores_files_when_repo_detected() {
        let dir = tempdir("gitignore-auto");
        // A `.git` marker makes Auto mode treat the tree as a repository.
        fs::create_dir_all(dir.join(".git")).unwrap();
        write(&dir, ".gitignore", "generated/\n*.log\n");
        write(&dir, "a.rs", "fn a() {}\n");
        write(&dir, "debug.log", "x\n");
        write(&dir, "generated/b.rs", "fn b() {}\n");

        let report = count_paths(std::slice::from_ref(&dir), &Options::default()).unwrap();
        assert_eq!(report.files.len(), 1);
        assert!(report.files[0].path.ends_with("a.rs"));
        assert!(report.gitignore_files >= 1);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn gitignore_off_counts_everything() {
        let dir = tempdir("gitignore-off");
        write(&dir, ".gitignore", "*.gen.rs\n");
        write(&dir, "a.rs", "fn a() {}\n");
        write(&dir, "b.gen.rs", "fn b() {}\n");

        let options = Options {
            gitignore: GitignoreMode::Off,
            ..Options::default()
        };
        let report = count_paths(std::slice::from_ref(&dir), &options).unwrap();
        assert_eq!(report.files.len(), 2);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn nested_gitignore_overrides_parent() {
        let dir = tempdir("gitignore-nested");
        fs::create_dir_all(dir.join(".git")).unwrap();
        write(&dir, ".gitignore", "*.gen.rs\n");
        write(&dir, "src/.gitignore", "!keep.gen.rs\n");
        write(&dir, "top.gen.rs", "fn a() {}\n");
        write(&dir, "src/keep.gen.rs", "fn b() {}\n");
        write(&dir, "src/drop.gen.rs", "fn c() {}\n");

        let report = count_paths(std::slice::from_ref(&dir), &Options::default()).unwrap();
        let paths: Vec<String> = report
            .files
            .iter()
            .map(|file| file.path.display().to_string())
            .collect();
        assert_eq!(paths.len(), 1, "got {paths:?}");
        assert!(paths[0].ends_with("keep.gen.rs"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn exclude_paths_filters_by_substring() {
        let dir = tempdir("excludepath");
        write(&dir, "src/a.rs", "fn a() {}\n");
        write(&dir, "src/fixtures/b.rs", "fn b() {}\n");

        let options = Options {
            exclude_paths: vec!["fixtures".to_string()],
            ..Options::default()
        };
        let report = count_paths(std::slice::from_ref(&dir), &options).unwrap();
        assert_eq!(report.files.len(), 1);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn include_and_exclude_patterns_use_forward_slashes_everywhere() {
        // Users type `src/nested` on every platform, but Windows renders paths
        // with backslashes. Both spellings must work, so the same command does
        // not silently match nothing on one OS.
        let dir = tempdir("slash-patterns");
        write(&dir, "src/nested/a.rs", "fn a() {}\n");
        write(&dir, "src/other/b.rs", "fn b() {}\n");

        let included = Options {
            include_patterns: vec!["src/nested".to_string()],
            ..Options::default()
        };
        let report = count_paths(std::slice::from_ref(&dir), &included).unwrap();
        assert_eq!(report.files.len(), 1, "forward-slash include must match");

        let backslashed = Options {
            include_patterns: vec!["src\\nested".to_string()],
            ..Options::default()
        };
        let report = count_paths(std::slice::from_ref(&dir), &backslashed).unwrap();
        assert_eq!(report.files.len(), 1, "backslash include must match too");

        let excluded = Options {
            exclude_paths: vec!["src/nested".to_string()],
            ..Options::default()
        };
        let report = count_paths(std::slice::from_ref(&dir), &excluded).unwrap();
        assert_eq!(report.files.len(), 1);
        assert!(slash(&report.files[0].path).ends_with("other/b.rs"));

        let _ = fs::remove_dir_all(&dir);
    }
}
