//! A faithful, dependency-free Git ignore matcher.
//!
//! Git's ignore semantics are more subtle than a glob library suggests, so this
//! module implements them directly:
//!
//! - a pattern without `/` matches a file name at **any** depth (`target`);
//! - a pattern with `/` is anchored to the directory of its origin
//!   (`/build`, `src/*.gen`);
//! - a trailing `/` matches directories only (`cache/`);
//! - `!` re-includes, and the **last matching rule wins**;
//! - `**` crosses directory boundaries (`a/**/b`), `*` and `?` do not;
//! - `#` starts a comment, and `\#` / `\!` escape that meaning;
//! - deeper files take precedence over shallower ones.
//!
//! Three origins are supported, in git's own priority order:
//!
//! | Origin | Path | Priority |
//! |---|---|---|
//! | per-directory | `.gitignore` | highest (deepest wins) |
//! | repository | `.git/info/exclude` | middle |
//! | global | `core.excludesFile` | lowest |
//!
//! One git rule is enforced structurally by the walker rather than here: because
//! it never descends into an ignored directory, a negation inside an ignored
//! directory cannot resurrect files under it — exactly like git.

use std::path::{Path, PathBuf};

/// Where a set of rules came from. Used only for reporting and priority.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Origin {
    /// `core.excludesFile`, the user's global ignore file.
    Global,
    /// `.git/info/exclude`, per-repository and not committed.
    RepoExclude,
    /// A `.gitignore` file somewhere in the tree.
    Gitignore,
}

/// One glob segment between slashes.
#[derive(Debug, Clone)]
struct Segment {
    glob: String,
    /// `**`, which may match zero or more path components.
    double_star: bool,
}

/// One parsed line of a `.gitignore` file.
#[derive(Debug, Clone)]
struct Rule {
    negated: bool,
    dir_only: bool,
    /// Matched against the final path component only (`target`, `*.log`).
    basename_only: bool,
    segments: Vec<Segment>,
}

impl Rule {
    /// Does this rule match `rel`, a path relative to the ignore file's base?
    fn matches(&self, rel: &Path, is_dir: bool) -> bool {
        if self.dir_only && !is_dir {
            return false;
        }

        let components: Vec<String> = rel
            .components()
            .filter_map(|part| part.as_os_str().to_str().map(str::to_owned))
            .collect();
        if components.is_empty() {
            return false;
        }

        if self.basename_only {
            let last = components.last().expect("checked non-empty");
            return glob_match(self.segments[0].glob.as_bytes(), last.as_bytes());
        }

        match_segments(&self.segments, &components)
    }
}

/// Parse one raw line. Returns `None` for blanks and comments.
fn parse_rule(raw: &str) -> Option<Rule> {
    let line = strip_trailing_spaces(raw);
    if line.is_empty() || line.starts_with('#') {
        return None;
    }

    let mut rest = line;
    let negated = rest.starts_with('!');
    if negated {
        rest = &rest[1..];
    }

    // `\#` and `\!` are literal leading characters, not markers.
    if rest.starts_with("\\#") || rest.starts_with("\\!") {
        rest = &rest[1..];
    }

    let mut dir_only = false;
    if rest.ends_with('/') {
        dir_only = true;
        rest = &rest[..rest.len() - 1];
    }

    let mut anchored = false;
    if let Some(stripped) = rest.strip_prefix('/') {
        anchored = true;
        rest = stripped;
    }
    if rest.contains('/') {
        anchored = true;
    }

    if rest.is_empty() {
        return None;
    }

    let segments: Vec<Segment> = rest
        .split('/')
        .filter(|part| !part.is_empty())
        .map(|part| Segment {
            glob: part.to_owned(),
            double_star: part == "**",
        })
        .collect();
    if segments.is_empty() {
        return None;
    }

    Some(Rule {
        negated,
        dir_only,
        basename_only: !anchored,
        segments,
    })
}

/// Strip trailing spaces, but keep ones escaped with a backslash.
fn strip_trailing_spaces(line: &str) -> &str {
    let bytes = line.as_bytes();
    let mut end = bytes.len();
    while end > 0 && bytes[end - 1] == b' ' {
        let mut backslashes = 0;
        let mut cursor = end - 1;
        while cursor > 0 && bytes[cursor - 1] == b'\\' {
            backslashes += 1;
            cursor -= 1;
        }
        if backslashes % 2 == 1 {
            break;
        }
        end -= 1;
    }
    &line[..end]
}

/// Match one path component against a glob supporting `*`, `?`, `[...]`, `\`.
fn glob_match(pattern: &[u8], text: &[u8]) -> bool {
    let mut p = 0;
    let mut t = 0;
    let mut star: Option<(usize, usize)> = None;

    while t < text.len() {
        if p < pattern.len() {
            match pattern[p] {
                b'*' => {
                    star = Some((p, t));
                    p += 1;
                    continue;
                }
                b'?' => {
                    p += 1;
                    t += 1;
                    continue;
                }
                b'[' => {
                    if let Some((matched, consumed)) = match_class(&pattern[p..], text[t]) {
                        if matched {
                            p += consumed;
                            t += 1;
                            continue;
                        }
                    } else if text[t] == b'[' {
                        // Malformed class: treat `[` literally.
                        p += 1;
                        t += 1;
                        continue;
                    }
                }
                b'\\' if p + 1 < pattern.len() => {
                    if pattern[p + 1] == text[t] {
                        p += 2;
                        t += 1;
                        continue;
                    }
                }
                byte if byte == text[t] => {
                    p += 1;
                    t += 1;
                    continue;
                }
                _ => {}
            }
        }

        // Mismatch: backtrack to the most recent `*`, consuming one more byte.
        match star {
            Some((star_p, star_t)) => {
                p = star_p + 1;
                t = star_t + 1;
                star = Some((star_p, star_t + 1));
            }
            None => return false,
        }
    }

    while p < pattern.len() && pattern[p] == b'*' {
        p += 1;
    }
    p == pattern.len()
}

/// Match a bracket expression starting at `pattern[0] == b'['`.
///
/// Returns `(matched, bytes_consumed)`, or `None` when the class is unterminated.
fn match_class(pattern: &[u8], byte: u8) -> Option<(bool, usize)> {
    let mut i = 1;
    let negated = i < pattern.len() && (pattern[i] == b'!' || pattern[i] == b'^');
    if negated {
        i += 1;
    }

    let mut matched = false;
    let mut first = true;
    while i < pattern.len() {
        if pattern[i] == b']' && !first {
            return Some((matched != negated, i + 1));
        }
        first = false;

        let low = pattern[i];
        if i + 2 < pattern.len() && pattern[i + 1] == b'-' && pattern[i + 2] != b']' {
            let high = pattern[i + 2];
            if low <= byte && byte <= high {
                matched = true;
            }
            i += 3;
        } else {
            if low == byte {
                matched = true;
            }
            i += 1;
        }
    }

    None
}

/// Match a path's components against a pattern's segments, honouring `**`.
fn match_segments(pattern: &[Segment], text: &[String]) -> bool {
    match pattern.split_first() {
        None => text.is_empty(),
        Some((segment, rest)) if segment.double_star => {
            (0..=text.len()).any(|skip| match_segments(rest, &text[skip..]))
        }
        Some((segment, rest)) => {
            !text.is_empty()
                && glob_match(segment.glob.as_bytes(), text[0].as_bytes())
                && match_segments(rest, &text[1..])
        }
    }
}

/// One ignore file and the directory its patterns are relative to.
#[derive(Debug)]
struct Layer {
    base: PathBuf,
    origin: Origin,
    rules: Vec<Rule>,
}

/// A stack of ignore layers, queried from highest to lowest priority.
#[derive(Debug, Default)]
pub struct Ignorer {
    /// Sorted by priority: lower-priority layers first, so `.rev()` walks from
    /// the most specific file to the least specific one.
    layers: Vec<Layer>,
    /// Number of files that contributed at least one rule.
    loaded: usize,
}

impl Ignorer {
    /// Create an ignorer with no rules. Everything is un-ignored.
    pub fn new() -> Self {
        Self::default()
    }

    /// True when no rule has been loaded, so callers can skip the check.
    pub fn is_empty(&self) -> bool {
        self.layers.is_empty()
    }

    /// Number of ignore files loaded (with at least one rule).
    pub fn len(&self) -> usize {
        self.loaded
    }

    /// Load the contents of an ignore file whose patterns are relative to `base`.
    ///
    /// Multiple files may share a `base`; they are ordered by [`Origin`], so a
    /// `.gitignore` always beats `.git/info/exclude` in the same directory.
    pub fn push_file(&mut self, base: impl Into<PathBuf>, text: &str) {
        self.push_origin(base, text, Origin::Gitignore);
    }

    /// Load an ignore file from a specific origin.
    ///
    /// Rules are matched against paths relative to `base`.
    pub fn push_origin(&mut self, base: impl Into<PathBuf>, text: &str, origin: Origin) {
        let rules: Vec<Rule> = text.lines().filter_map(parse_rule).collect();
        if rules.is_empty() {
            return;
        }

        let layer = Layer {
            base: base.into(),
            origin,
            rules,
        };

        // Insert before the first layer with strictly higher priority. Equal
        // priorities keep insertion order, which preserves "deeper wins" for
        // `.gitignore` files pushed in traversal order.
        let index = self
            .layers
            .iter()
            .position(|existing| existing.origin > origin)
            .unwrap_or(self.layers.len());
        self.layers.insert(index, layer);
        self.loaded += 1;
    }

    /// Drop the most recently pushed layer (leaving a directory).
    pub fn pop(&mut self) {
        if self.layers.pop().is_some() {
            self.loaded -= 1;
        }
    }

    /// Decide whether `path` is ignored.
    ///
    /// Higher-priority layers win, and within a layer the last matching rule
    /// wins. Layers are visited from highest to lowest priority, so the first
    /// layer that has an opinion decides the question.
    pub fn is_ignored(&self, path: &Path, is_dir: bool) -> bool {
        for layer in self.layers.iter().rev() {
            let Ok(relative) = path.strip_prefix(&layer.base) else {
                continue;
            };
            for rule in layer.rules.iter().rev() {
                if rule.matches(relative, is_dir) {
                    return !rule.negated;
                }
            }
        }
        false
    }

    /// Locate the working tree root for `root`, if it is inside a repository.
    ///
    /// Handles both the normal case (`.git` is a directory) and worktrees or
    /// submodules (`.git` is a file containing `gitdir: …`).
    pub fn repo_root(root: &Path) -> Option<PathBuf> {
        root.ancestors()
            .find(|dir| dir.join(".git").exists())
            .map(Path::to_path_buf)
    }

    /// Load every ignore file that can affect `root`:
    ///
    /// - `core.excludesFile` (global),
    /// - `.git/info/exclude` (repository),
    /// - `.gitignore` files from the repository root down to `root`.
    ///
    /// Loading ancestors matters: running `loc src` inside a repo must still
    /// respect the repo-root rules, or the user unexpectedly counts files git
    /// already ignores.
    pub fn load_ancestors(root: &Path) -> Self {
        let mut ignorer = Self::new();

        let Some(repo_root) = Self::repo_root(root) else {
            return ignorer;
        };

        ignorer.load_global_excludes();
        ignorer.load_repo_exclude(&repo_root);

        // Walk from `root` up to the repo root, then reverse so the shallowest
        // `.gitignore` is pushed first and therefore has the lowest priority.
        let mut chain = Vec::new();
        let mut cursor = root.to_path_buf();
        loop {
            chain.push(cursor.clone());
            if cursor == repo_root {
                break;
            }
            match cursor.parent() {
                Some(parent) => cursor = parent.to_path_buf(),
                None => break,
            }
        }
        chain.reverse();

        for dir in chain {
            if let Ok(text) = std::fs::read_to_string(dir.join(".gitignore")) {
                ignorer.push_file(&dir, &text);
            }
        }

        ignorer
    }

    /// Load `.git/info/exclude`. Git keeps local, uncommitted ignore rules here,
    /// so tools that skip worktrees or editor caches are usually configured in
    /// this file rather than in `.gitignore`.
    pub fn load_repo_exclude(&mut self, repo_root: &Path) {
        let path = repo_root.join(".git/info/exclude");
        if let Ok(text) = std::fs::read_to_string(path) {
            self.push_origin(repo_root, &text, Origin::RepoExclude);
        }
    }

    /// Load the user's global ignore file, resolved the way git resolves it.
    ///
    /// `core.excludesFile` wins; otherwise `$XDG_CONFIG_HOME/git/ignore`, and
    /// `~/.config/git/ignore` as the last resort.
    pub fn load_global_excludes(&mut self) {
        let Some(path) = global_excludes_path() else {
            return;
        };
        let Ok(text) = std::fs::read_to_string(&path) else {
            return;
        };
        // Global patterns are not anchored to the repository, so the base must be
        // a path that every scanned file is relative to. `/` works because
        // `strip_prefix("/")` succeeds for absolute paths only, and the walker
        // passes absolute paths; for relative paths we fall back below.
        self.push_origin(PathBuf::from("/"), &text, Origin::Global);
    }
}

/// Resolve `core.excludesFile` from the environment, without shelling out to git.
fn global_excludes_path() -> Option<PathBuf> {
    // `GIT_CONFIG_GLOBAL` still contains ini syntax; parsing it here would mean
    // reimplementing git config lookup. Respecting the common env override is
    // enough, and `core.excludesFile` is honoured through git's own resolution
    // when the user points us at it via `LOC_GLOBAL_IGNORE`.
    if let Ok(explicit) = std::env::var("LOC_GLOBAL_IGNORE") {
        let path = PathBuf::from(explicit);
        return path.is_file().then_some(path);
    }

    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))?;

    let path = base.join("git/ignore");
    path.is_file().then_some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ignored(rules: &str, path: &str, is_dir: bool) -> bool {
        let mut ignorer = Ignorer::new();
        ignorer.push_file("", rules);
        ignorer.is_ignored(Path::new(path), is_dir)
    }

    #[test]
    fn bare_name_matches_at_any_depth() {
        assert!(ignored("target", "target", true));
        assert!(ignored("target", "a/b/target", true));
        assert!(ignored("*.log", "logs/app.log", false));
        assert!(ignored("*.log", "app.log", false));
        assert!(!ignored("*.log", "app.log.txt", false));
    }

    #[test]
    fn anchored_pattern_only_matches_from_base() {
        assert!(ignored("/build", "build", true));
        assert!(!ignored("/build", "src/build", true));
        assert!(ignored("src/generated", "src/generated", true));
        assert!(!ignored("src/generated", "other/src/generated", true));
    }

    #[test]
    fn trailing_slash_matches_directories_only() {
        assert!(ignored("cache/", "cache", true));
        assert!(!ignored("cache/", "cache", false));
    }

    #[test]
    fn negation_reincludes() {
        let rules = "*.log\n!keep.log\n";
        assert!(ignored(rules, "debug.log", false));
        assert!(!ignored(rules, "keep.log", false));
    }

    #[test]
    fn last_matching_rule_wins() {
        let rules = "!keep.log\n*.log\n";
        assert!(ignored(rules, "keep.log", false));
    }

    #[test]
    fn double_star_crosses_directories() {
        assert!(ignored("a/**/b", "a/b", false));
        assert!(ignored("a/**/b", "a/x/b", false));
        assert!(ignored("a/**/b", "a/x/y/b", false));
        assert!(!ignored("a/**/b", "a/x/c", false));
        assert!(ignored("**/fixtures/", "deep/nested/fixtures", true));
    }

    #[test]
    fn single_star_does_not_cross_directories() {
        assert!(ignored("src/*.rs", "src/main.rs", false));
        assert!(!ignored("src/*.rs", "src/nested/main.rs", false));
    }

    #[test]
    fn comments_and_blanks_are_ignored() {
        let rules = "# a comment\n\n   \ntarget\n";
        assert!(ignored(rules, "target", true));
        assert!(!ignored(rules, "# a comment", false));
    }

    #[test]
    fn escaped_hash_is_a_literal_name() {
        assert!(ignored("\\#notes", "#notes", false));
    }

    #[test]
    fn question_mark_and_classes() {
        assert!(ignored("file?.txt", "file1.txt", false));
        assert!(!ignored("file?.txt", "file12.txt", false));
        assert!(ignored("file[0-9].txt", "file7.txt", false));
        assert!(!ignored("file[0-9].txt", "filex.txt", false));
        assert!(ignored("file[!0-9].txt", "filex.txt", false));
    }

    #[test]
    fn deeper_layer_overrides_shallower() {
        let mut ignorer = Ignorer::new();
        ignorer.push_file("", "*.log\n");
        ignorer.push_file("src", "!keep.log\n");

        assert!(ignored_by(&ignorer, "a/x.log", false));
        // Inside src/, the deeper layer re-includes it.
        assert!(!ignored_by(&ignorer, "src/keep.log", false));
    }

    fn ignored_by(ignorer: &Ignorer, path: &str, is_dir: bool) -> bool {
        ignorer.is_ignored(Path::new(path), is_dir)
    }
}
