//! Language definitions: which files belong to a language, and how that
//! language marks comments and strings.

use std::path::Path;

/// A language and the syntax needed to classify its lines.
///
/// The table is deliberately data-driven: adding a language means adding one
/// entry to [`LANGUAGES`], not touching the scanner.
#[derive(Debug)]
pub struct Language {
    /// Display name, also used as the grouping key in reports.
    pub name: &'static str,
    /// File extensions, without the dot, matched case-insensitively.
    pub extensions: &'static [&'static str],
    /// Exact file names, e.g. `Makefile` or `Dockerfile`.
    pub filenames: &'static [&'static str],
    /// Markers that comment out the rest of the line.
    pub line_comments: &'static [&'static str],
    /// `(start, end)` pairs for block comments.
    pub block_comments: &'static [(&'static str, &'static str)],
    /// Whether block comments can be nested (Rust, Swift, Kotlin, Haskell…).
    pub nested_blocks: bool,
    /// Quote characters that open a single-line string.
    pub quotes: &'static [u8],
    /// `(start, end)` pairs for strings that may span lines (docstrings).
    pub triple_quotes: &'static [(&'static str, &'static str)],
    /// Whether `r#"…"#` style strings are supported.
    pub raw_strings: bool,
    /// Language used to document this one, if its doc comments are Markdown.
    ///
    /// Kept as data rather than a `match lang.name` in the code path, so adding a
    /// documented language stays a table edit.
    pub docs_language: Option<&'static str>,
    /// Whether a triple-quoted string in statement position is a docstring.
    ///
    /// cloc treats Python docstrings as comments. That is wrong at runtime (they
    /// are string values, and FastAPI reads them), but matching cloc is the point
    /// of this flag: without it every docstring adds fake code lines and every
    /// file's comment count is too low.
    pub docstrings_are_comments: bool,
}

impl Language {
    /// All languages this tool understands, in match priority order.
    pub fn all() -> &'static [Language] {
        LANGUAGES
    }

    /// Names of every supported language, sorted, for CLI completion and help.
    pub fn names() -> Vec<&'static str> {
        let mut names: Vec<&'static str> = LANGUAGES.iter().map(|lang| lang.name).collect();
        names.sort_unstable();
        names.dedup();
        names
    }

    /// Returns true when `path` looks like this language.
    pub fn matches(&self, path: &Path) -> bool {
        if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
            if self
                .filenames
                .iter()
                .any(|candidate| candidate.eq_ignore_ascii_case(name))
            {
                return true;
            }
        }

        match path.extension().and_then(|ext| ext.to_str()) {
            Some(ext) => {
                let ext = ext.to_ascii_lowercase();
                self.extensions.iter().any(|candidate| *candidate == ext)
            }
            None => false,
        }
    }

    /// Detect the language of `path` by file name and extension.
    pub fn detect(path: &Path) -> Option<&'static Language> {
        LANGUAGES.iter().find(|lang| lang.matches(path))
    }

    /// Detect the language of an extensionless file from its first line.
    ///
    /// Dockerfiles start with `FROM`, shell scripts with `#!…`, INI/conf files
    /// with `[section]`. Without this, `Jenkinsfile` and `acl` would be
    /// silently dropped.
    pub fn detect_content(first_line: &str) -> Option<&'static Language> {
        if let Some(lang) = Self::detect_shebang(first_line) {
            return Some(lang);
        }

        let trimmed = first_line.trim();
        if trimmed.is_empty() {
            return None;
        }
        let upper = trimmed.to_ascii_uppercase();
        if upper.starts_with("FROM ") || upper.starts_with("FROM\t") {
            return LANGUAGES.iter().find(|lang| lang.name == "Dockerfile");
        }
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            return LANGUAGES.iter().find(|lang| lang.name == "YAML");
        }
        None
    }

    /// Detect the language of an extensionless script from its shebang line.
    ///
    /// ```
    /// # use loc_core::Language;
    /// let lang = Language::detect_shebang("#!/usr/bin/env python3").unwrap();
    /// assert_eq!(lang.name, "Python");
    /// ```
    pub fn detect_shebang(text: &str) -> Option<&'static Language> {
        let first = text.lines().next()?;
        let shebang = first.strip_prefix("#!")?.to_ascii_lowercase();
        let needle = if shebang.contains("python") {
            "Python"
        } else if shebang.contains("node") || shebang.contains("deno") {
            "JavaScript"
        } else if shebang.contains("ruby") {
            "Ruby"
        } else if shebang.contains("perl") {
            "Perl"
        } else if ["bash", "sh", "zsh", "dash"]
            .iter()
            .any(|shell| shebang.contains(shell))
        {
            "Shell"
        } else {
            return None;
        };

        LANGUAGES.iter().find(|lang| lang.name == needle)
    }

    /// Longest line-comment marker starting at `bytes`, if any.
    pub(crate) fn match_line_comment(&self, bytes: &[u8]) -> Option<&'static str> {
        self.line_comments
            .iter()
            .filter(|marker| bytes.starts_with(marker.as_bytes()))
            .max_by_key(|marker| marker.len())
            .copied()
    }

    /// A block-comment `(start, end)` pair starting at `bytes`, if any.
    pub(crate) fn match_block_start(&self, bytes: &[u8]) -> Option<(&'static str, &'static str)> {
        self.block_comments
            .iter()
            .find(|(start, _)| bytes.starts_with(start.as_bytes()))
            .copied()
    }

    /// Any block-comment start marker (used for nesting).
    pub(crate) fn match_any_block_start(&self, bytes: &[u8]) -> Option<usize> {
        self.block_comments
            .iter()
            .map(|(start, _)| *start)
            .filter(|start| bytes.starts_with(start.as_bytes()))
            .map(str::len)
            .next()
    }

    /// A triple-quote `(start, end)` pair starting at `bytes`, if any.
    pub(crate) fn match_triple(&self, bytes: &[u8]) -> Option<(&'static str, &'static str)> {
        self.triple_quotes
            .iter()
            .find(|(start, _)| bytes.starts_with(start.as_bytes()))
            .copied()
    }
}

/// Every language this tool understands.
///
/// Order matters: the first match wins, so put the more specific entry first
/// (`.h` is claimed by C before C++).
pub const LANGUAGES: &[Language] = &[
    Language {
        name: "Rust",
        extensions: &["rs"],
        filenames: &[],
        line_comments: &["//"],
        block_comments: &[("/*", "*/")],
        nested_blocks: true,
        quotes: b"\"",
        triple_quotes: &[],
        raw_strings: true,
        docs_language: Some("Markdown"),
        docstrings_are_comments: false,
    },
    Language {
        name: "C",
        extensions: &["c", "h"],
        filenames: &[],
        line_comments: &["//"],
        block_comments: &[("/*", "*/")],
        nested_blocks: false,
        quotes: b"\"'",
        triple_quotes: &[],
        raw_strings: false,
        docs_language: None,
        docstrings_are_comments: false,
    },
    Language {
        name: "C++",
        extensions: &["cpp", "cc", "cxx", "hpp", "hh", "hxx", "ino"],
        filenames: &[],
        line_comments: &["//"],
        block_comments: &[("/*", "*/")],
        nested_blocks: false,
        quotes: b"\"'",
        triple_quotes: &[],
        raw_strings: false,
        docs_language: None,
        docstrings_are_comments: false,
    },
    Language {
        name: "C#",
        extensions: &["cs"],
        filenames: &[],
        line_comments: &["//"],
        block_comments: &[("/*", "*/")],
        nested_blocks: false,
        quotes: b"\"'",
        triple_quotes: &[],
        raw_strings: false,
        docs_language: None,
        docstrings_are_comments: false,
    },
    Language {
        name: "Java",
        extensions: &["java"],
        filenames: &[],
        line_comments: &["//"],
        block_comments: &[("/*", "*/")],
        nested_blocks: false,
        quotes: b"\"'",
        triple_quotes: &[],
        raw_strings: false,
        docs_language: None,
        docstrings_are_comments: false,
    },
    Language {
        name: "Kotlin",
        extensions: &["kt", "kts"],
        filenames: &[],
        line_comments: &["//"],
        block_comments: &[("/*", "*/")],
        nested_blocks: true,
        quotes: b"\"'",
        triple_quotes: &[("\"\"\"", "\"\"\"")],
        raw_strings: false,
        docs_language: None,
        docstrings_are_comments: false,
    },
    Language {
        name: "Scala",
        extensions: &["scala", "sc"],
        filenames: &[],
        line_comments: &["//"],
        block_comments: &[("/*", "*/")],
        nested_blocks: true,
        quotes: b"\"'",
        triple_quotes: &[("\"\"\"", "\"\"\"")],
        raw_strings: false,
        docs_language: None,
        docstrings_are_comments: false,
    },
    Language {
        name: "Swift",
        extensions: &["swift"],
        filenames: &[],
        line_comments: &["//"],
        block_comments: &[("/*", "*/")],
        nested_blocks: true,
        quotes: b"\"",
        triple_quotes: &[("\"\"\"", "\"\"\"")],
        raw_strings: false,
        docs_language: None,
        docstrings_are_comments: false,
    },
    Language {
        name: "Go",
        extensions: &["go"],
        filenames: &[],
        line_comments: &["//"],
        block_comments: &[("/*", "*/")],
        nested_blocks: false,
        quotes: b"\"'`",
        triple_quotes: &[],
        raw_strings: false,
        docs_language: None,
        docstrings_are_comments: false,
    },
    Language {
        name: "JavaScript",
        extensions: &["js", "mjs", "cjs", "jsx"],
        filenames: &[],
        line_comments: &["//"],
        block_comments: &[("/*", "*/")],
        nested_blocks: false,
        quotes: b"\"'`",
        triple_quotes: &[],
        raw_strings: false,
        docs_language: None,
        docstrings_are_comments: false,
    },
    Language {
        name: "TypeScript",
        extensions: &["ts", "mts", "cts", "tsx"],
        filenames: &[],
        line_comments: &["//"],
        block_comments: &[("/*", "*/")],
        nested_blocks: false,
        quotes: b"\"'`",
        triple_quotes: &[],
        raw_strings: false,
        docs_language: None,
        docstrings_are_comments: false,
    },
    Language {
        name: "Python",
        extensions: &["py", "pyi", "pyw"],
        filenames: &[],
        line_comments: &["#"],
        block_comments: &[],
        nested_blocks: false,
        quotes: b"\"'",
        // Docstrings are treated as code; cloc treats them as comments. This is
        // a documented trade-off (see README).
        triple_quotes: &[("\"\"\"", "\"\"\""), ("'''", "'''")],
        raw_strings: false,
        docs_language: None,
        docstrings_are_comments: true,
    },
    Language {
        name: "Ruby",
        extensions: &["rb", "rake", "gemspec"],
        filenames: &["Rakefile", "Gemfile"],
        line_comments: &["#"],
        block_comments: &[("=begin", "=end")],
        nested_blocks: false,
        quotes: b"\"'",
        triple_quotes: &[],
        raw_strings: false,
        docs_language: None,
        docstrings_are_comments: false,
    },
    Language {
        name: "Perl",
        extensions: &["pl", "pm", "t"],
        filenames: &[],
        line_comments: &["#"],
        block_comments: &[],
        nested_blocks: false,
        quotes: b"\"'",
        triple_quotes: &[],
        raw_strings: false,
        docs_language: None,
        docstrings_are_comments: false,
    },
    Language {
        name: "PHP",
        extensions: &["php"],
        filenames: &[],
        line_comments: &["//", "#"],
        block_comments: &[("/*", "*/")],
        nested_blocks: false,
        quotes: b"\"'",
        triple_quotes: &[],
        raw_strings: false,
        docs_language: None,
        docstrings_are_comments: false,
    },
    Language {
        name: "Shell",
        extensions: &["sh", "bash", "zsh", "ksh", "fish"],
        filenames: &[".bashrc", ".zshrc", ".profile", ".bash_profile"],
        line_comments: &["#"],
        block_comments: &[],
        nested_blocks: false,
        quotes: b"\"'",
        triple_quotes: &[],
        raw_strings: false,
        docs_language: None,
        docstrings_are_comments: false,
    },
    Language {
        name: "Lua",
        extensions: &["lua"],
        filenames: &[],
        // `--` is checked *after* the block marker because `--[[` is a block.
        line_comments: &["--"],
        block_comments: &[("--[[", "]]"), ("--[==[", "]==]")],
        nested_blocks: false,
        quotes: b"\"'",
        triple_quotes: &[],
        raw_strings: false,
        docs_language: None,
        docstrings_are_comments: false,
    },
    Language {
        name: "Haskell",
        extensions: &["hs", "lhs"],
        filenames: &[],
        line_comments: &["--"],
        block_comments: &[("{-", "-}")],
        nested_blocks: true,
        quotes: b"\"'",
        triple_quotes: &[],
        raw_strings: false,
        docs_language: None,
        docstrings_are_comments: false,
    },
    Language {
        name: "Elixir",
        extensions: &["ex", "exs"],
        filenames: &[],
        line_comments: &["#"],
        block_comments: &[],
        nested_blocks: false,
        quotes: b"\"'",
        triple_quotes: &[("\"\"\"", "\"\"\"")],
        raw_strings: false,
        docs_language: None,
        docstrings_are_comments: false,
    },
    Language {
        name: "Julia",
        extensions: &["jl"],
        filenames: &[],
        line_comments: &["#"],
        block_comments: &[("#=", "=#")],
        nested_blocks: true,
        quotes: b"\"'",
        triple_quotes: &[("\"\"\"", "\"\"\"")],
        raw_strings: false,
        docs_language: None,
        docstrings_are_comments: false,
    },
    Language {
        name: "Zig",
        extensions: &["zig"],
        filenames: &[],
        line_comments: &["//"],
        block_comments: &[],
        nested_blocks: false,
        quotes: b"\"'",
        triple_quotes: &[],
        raw_strings: false,
        docs_language: None,
        docstrings_are_comments: false,
    },
    Language {
        name: "Dart",
        extensions: &["dart"],
        filenames: &[],
        line_comments: &["//"],
        block_comments: &[("/*", "*/")],
        nested_blocks: true,
        quotes: b"\"'",
        triple_quotes: &[("\"\"\"", "\"\"\""), ("'''", "'''")],
        raw_strings: false,
        docs_language: None,
        docstrings_are_comments: false,
    },
    Language {
        name: "R",
        extensions: &["r", "rmd"],
        filenames: &[],
        line_comments: &["#"],
        block_comments: &[],
        nested_blocks: false,
        quotes: b"\"'",
        triple_quotes: &[],
        raw_strings: false,
        docs_language: None,
        docstrings_are_comments: false,
    },
    Language {
        name: "SQL",
        extensions: &["sql"],
        filenames: &[],
        line_comments: &["--"],
        block_comments: &[("/*", "*/")],
        nested_blocks: false,
        quotes: b"\"'",
        triple_quotes: &[],
        raw_strings: false,
        docs_language: None,
        docstrings_are_comments: false,
    },
    Language {
        name: "HTML",
        extensions: &["html", "htm", "xhtml"],
        filenames: &[],
        line_comments: &[],
        block_comments: &[("<!--", "-->")],
        nested_blocks: false,
        quotes: &[],
        triple_quotes: &[],
        raw_strings: false,
        docs_language: None,
        docstrings_are_comments: false,
    },
    Language {
        name: "CSS",
        extensions: &["css"],
        filenames: &[],
        line_comments: &[],
        block_comments: &[("/*", "*/")],
        nested_blocks: false,
        quotes: b"\"'",
        triple_quotes: &[],
        raw_strings: false,
        docs_language: None,
        docstrings_are_comments: false,
    },
    Language {
        name: "SCSS",
        extensions: &["scss", "sass", "less"],
        filenames: &[],
        line_comments: &["//"],
        block_comments: &[("/*", "*/")],
        nested_blocks: false,
        quotes: b"\"'",
        triple_quotes: &[],
        raw_strings: false,
        docs_language: None,
        docstrings_are_comments: false,
    },
    Language {
        name: "Markdown",
        extensions: &["md", "markdown"],
        filenames: &[],
        line_comments: &[],
        block_comments: &[("<!--", "-->")],
        nested_blocks: false,
        quotes: &[],
        triple_quotes: &[],
        raw_strings: false,
        docs_language: None,
        docstrings_are_comments: false,
    },
    Language {
        name: "YAML",
        extensions: &["yaml", "yml"],
        filenames: &[],
        line_comments: &["#"],
        block_comments: &[],
        nested_blocks: false,
        quotes: b"\"'",
        triple_quotes: &[],
        raw_strings: false,
        docs_language: None,
        docstrings_are_comments: false,
    },
    Language {
        // `#`-comment config formats that are neither YAML nor shell. Grouping
        // them keeps the report readable while classifying their comments
        // correctly, which a generic "plain text" label would not.
        name: "Config File",
        extensions: &[
            "conf",
            "cfg",
            "ini",
            "properties",
            "gitignore",
            "dockerignore",
            "gitattributes",
            "editorconfig",
            "example",
            "sample",
            "env",
        ],
        filenames: &[
            ".gitignore",
            ".dockerignore",
            ".gitattributes",
            ".editorconfig",
            ".env",
        ],
        line_comments: &["#", ";"],
        block_comments: &[],
        nested_blocks: false,
        quotes: b"\"'",
        triple_quotes: &[],
        raw_strings: false,
        docs_language: None,
        docstrings_are_comments: false,
    },
    Language {
        name: "Plain Text",
        extensions: &["txt", "text", "in"],
        filenames: &["Jenkinsfile", "LICENSE", "NOTICE", "AUTHORS"],
        // Plain text has no comments at all: every non-blank line is content.
        line_comments: &[],
        block_comments: &[],
        nested_blocks: false,
        quotes: b"",
        triple_quotes: &[],
        raw_strings: false,
        docs_language: None,
        docstrings_are_comments: false,
    },
    Language {
        name: "TOML",
        extensions: &["toml"],
        // `Cargo.lock` and `Cargo.toml.orig` are deliberately not matched:
        // cloc does not count them, and matching it keeps lockfile-heavy
        // repositories comparable. Use `--force-language toml` to include them.
        filenames: &[],
        line_comments: &["#"],
        block_comments: &[],
        nested_blocks: false,
        quotes: b"\"'",
        // TOML multi-line strings. Without these, `"""…"""` is lexed as an empty
        // string followed by a stray quote, and everything inside is misread.
        triple_quotes: &[("\"\"\"", "\"\"\""), ("'''", "'''")],
        raw_strings: false,
        docs_language: None,
        docstrings_are_comments: false,
    },
    Language {
        name: "JSON",
        extensions: &["json"],
        // `package-lock.json` is generated and is not source code. cloc skips
        // it, and counting it swamps real code counts in JS projects.
        filenames: &[],
        // Strict JSON has no comments, so every non-blank line is code.
        line_comments: &[],
        block_comments: &[],
        nested_blocks: false,
        quotes: b"\"",
        triple_quotes: &[],
        raw_strings: false,
        docs_language: None,
        docstrings_are_comments: false,
    },
    Language {
        name: "Makefile",
        extensions: &["mk", "mak"],
        filenames: &["Makefile", "makefile", "GNUmakefile"],
        line_comments: &["#"],
        block_comments: &[],
        nested_blocks: false,
        quotes: b"\"'",
        triple_quotes: &[],
        raw_strings: false,
        docs_language: None,
        docstrings_are_comments: false,
    },
    Language {
        name: "Dockerfile",
        extensions: &["dockerfile"],
        filenames: &["Dockerfile", "Containerfile"],
        line_comments: &["#"],
        block_comments: &[],
        nested_blocks: false,
        quotes: b"\"'",
        triple_quotes: &[],
        raw_strings: false,
        docs_language: None,
        docstrings_are_comments: false,
    },
    Language {
        name: "HCL",
        extensions: &["tf", "tfvars", "hcl", "nomad"],
        filenames: &[],
        line_comments: &["#", "//"],
        block_comments: &[("/*", "*/")],
        nested_blocks: false,
        quotes: b"\"",
        triple_quotes: &[],
        raw_strings: false,
        docs_language: None,
        docstrings_are_comments: false,
    },
    Language {
        name: "Nix",
        extensions: &["nix"],
        filenames: &[],
        line_comments: &["#"],
        block_comments: &[("/*", "*/")],
        nested_blocks: false,
        quotes: b"\"",
        triple_quotes: &[],
        raw_strings: false,
        docs_language: None,
        docstrings_are_comments: false,
    },
    Language {
        name: "Protobuf",
        extensions: &["proto"],
        filenames: &[],
        line_comments: &["//"],
        block_comments: &[("/*", "*/")],
        nested_blocks: false,
        quotes: b"\"'",
        triple_quotes: &[],
        raw_strings: false,
        docs_language: None,
        docstrings_are_comments: false,
    },
];

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn detects_by_extension() {
        assert_eq!(Language::detect(Path::new("a.rs")).unwrap().name, "Rust");
        assert_eq!(Language::detect(Path::new("a.PY")).unwrap().name, "Python");
        assert_eq!(
            Language::detect(Path::new("a.tsx")).unwrap().name,
            "TypeScript"
        );
        assert!(Language::detect(Path::new("a.unknownext")).is_none());
    }

    #[test]
    fn detects_by_filename() {
        assert_eq!(
            Language::detect(Path::new("Makefile")).unwrap().name,
            "Makefile"
        );
        assert_eq!(
            Language::detect(Path::new("Dockerfile")).unwrap().name,
            "Dockerfile"
        );
        assert_eq!(
            Language::detect(Path::new("Cargo.toml")).unwrap().name,
            "TOML"
        );
        // `Cargo.lock` and `Cargo.toml.orig` are deliberately not counted, to
        // stay comparable with cloc.
        assert!(Language::detect(Path::new("Cargo.lock")).is_none());
    }

    #[test]
    fn detects_shebang_scripts() {
        assert_eq!(
            Language::detect_shebang("#!/usr/bin/env bash\necho hi")
                .unwrap()
                .name,
            "Shell"
        );
        assert_eq!(
            Language::detect_shebang("#!/usr/bin/python3").unwrap().name,
            "Python"
        );
        assert!(Language::detect_shebang("no shebang here").is_none());
    }
}
