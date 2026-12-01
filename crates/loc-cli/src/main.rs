//! `loc` — count lines of code by language.
//!
//! Thin binary: all detection and counting live in `loc-core`, so the same logic
//! can be reused by a TUI, a language server, or a CI action.

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Context, Result};
use clap::{Parser, ValueEnum};
use loc_core::{format, GitignoreMode, Language, Options};

/// Count blank, comment and code lines, grouped by language.
///
/// Exit codes: 0 on success, 1 on error, 2 when `--check` fails.
#[derive(Debug, Parser)]
#[command(
    name = "loc",
    version,
    about,
    long_about = "Count blank, comment and code lines, grouped by language.\n\n\
                  By default `.gitignore` files are honoured when scanning inside a \
                  Git repository, and common build directories (target, node_modules, \
                  .git, dist, build…) are skipped.",
    after_help = "EXAMPLES:\n  \
        loc                        scan the current directory\n  \
        loc src crates             scan several directories\n  \
        loc --git                  exactly the files `git ls-files` reports\n  \
        loc --by-file src          per-file rows\n  \
        loc -f json | jq .code     machine-readable output\n  \
        loc --include-ext rs,py    only these extensions\n  \
        loc --check 10000          fail if code lines exceed 10000\n  \
        loc --list-languages       show supported languages\n\n\
        GITIGNORE:\n  \
        By default `.gitignore`, `.git/info/exclude` and the global git ignore\n  \
        are applied when scanning inside a repository. Use --git for the exact\n  \
        file set git would see, --gitignore to force rules outside a repo, or\n  \
        --no-gitignore to disable them."
)]
struct Cli {
    /// Files or directories to scan. Defaults to the current directory.
    #[arg(value_name = "PATH")]
    paths: Vec<PathBuf>,

    /// Output format: table, json, tsv, csv or markdown.
    #[arg(short = 'f', long, value_enum, default_value_t = OutputFormat::Table)]
    format: OutputFormat,

    /// Sort the table by a column.
    #[arg(short = 's', long, value_enum, default_value_t = SortBy::Code)]
    sort: SortBy,

    /// Show per-file rows instead of per-language rows.
    #[arg(long = "by-file")]
    by_file: bool,

    /// Shorthand for `--by-file`.
    #[arg(short = 'b', long = "byfile", hide = true)]
    by_file_short: bool,

    /// Only count files whose path contains this text. Repeatable.
    #[arg(long = "include", value_name = "TEXT")]
    include: Vec<String>,

    /// Only count these extensions, comma separated (e.g. `rs,py,ts`).
    #[arg(long = "include-ext", value_name = "LIST", value_delimiter = ',')]
    include_ext: Vec<String>,

    /// Skip paths containing this text. Repeatable.
    #[arg(long = "exclude", value_name = "TEXT")]
    exclude: Vec<String>,

    /// Skip directories with this name. Repeatable, on top of the defaults.
    #[arg(long = "exclude-dir", value_name = "NAME")]
    exclude_dir: Vec<String>,

    /// Honour `.gitignore` files (default inside a Git repository).
    #[arg(long = "gitignore", overrides_with = "no_gitignore")]
    gitignore: bool,

    /// Ignore `.gitignore` files entirely.
    #[arg(long = "no-gitignore")]
    no_gitignore: bool,

    /// Ask `git ls-files` for the file list instead of walking the filesystem.
    ///
    /// This is the only mode guaranteed to match `git status`: it also respects
    /// `.git/info/exclude`, `core.excludesFile` and nested repositories.
    #[arg(long = "git")]
    git_files: bool,

    /// Include files that contain no lines at all.
    #[arg(long = "count-empty")]
    count_empty: bool,

    /// Match cloc's per-line scanning exactly.
    ///
    /// By default multi-line strings are tracked, so a line starting with `//`
    /// inside a string stays code. cloc scans each line independently and calls
    /// it a comment. Use this flag when the numbers must equal cloc's.
    #[arg(long = "cloc-compat")]
    cloc_compat: bool,

    /// Do not skip the built-in excluded directories (target, node_modules…).
    #[arg(short = 'a', long)]
    all: bool,

    /// Do not recurse into subdirectories.
    #[arg(short = 'r', long = "no-recursive")]
    no_recursive: bool,

    /// Follow symbolic links.
    #[arg(long)]
    follow_links: bool,

    /// Skip files larger than this many bytes (0 = no limit).
    #[arg(long, value_name = "BYTES", default_value_t = 8 * 1024 * 1024)]
    max_size: u64,

    /// Only count files modified in the last N days.
    #[arg(long, value_name = "DAYS")]
    modified_within: Option<u64>,

    /// Count unknown extensions as this language.
    #[arg(long, value_name = "LANG")]
    force_language: Option<String>,

    /// Print every skipped file with its reason.
    #[arg(short = 'v', long)]
    verbose: bool,

    /// List supported languages and exit.
    #[arg(long)]
    list_languages: bool,

    /// Print only the grand totals, no table.
    #[arg(short = 'q', long)]
    quiet: bool,

    /// Fail with exit code 2 if total code lines exceed this number.
    #[arg(long, value_name = "N")]
    check: Option<u64>,
}

/// Output format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum OutputFormat {
    /// Aligned text table.
    Table,
    /// Pretty-printed JSON.
    Json,
    /// Tab-separated values.
    Tsv,
    /// Comma-separated values, quoted where needed.
    Csv,
    /// GitHub-flavoured Markdown table.
    Markdown,
}

/// Table sort key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum SortBy {
    /// Most code lines first.
    Code,
    /// Most comment lines first.
    Comment,
    /// Most blank lines first.
    Blank,
    /// Most files first.
    Files,
    /// Alphabetical.
    Name,
}

fn main() -> ExitCode {
    // Counting is the whole point, so a closed stdout (`loc | head`) is not an
    // error — it is the user asking us to stop early. Everything else is fatal.
    match run() {
        Ok(code) => code,
        Err(err) if is_broken_pipe(&err) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("Error: {err:#}");
            ExitCode::FAILURE
        }
    }
}

/// Walk the error chain looking for a broken-pipe I/O error.
fn is_broken_pipe(err: &anyhow::Error) -> bool {
    err.chain().any(|cause| {
        cause
            .downcast_ref::<std::io::Error>()
            .is_some_and(|io| io.kind() == std::io::ErrorKind::BrokenPipe)
    })
}

fn run() -> Result<ExitCode> {
    let cli = Cli::parse();

    if cli.list_languages {
        print_languages();
        return Ok(ExitCode::SUCCESS);
    }

    let options = build_options(&cli)?;
    let paths = if cli.paths.is_empty() {
        vec![PathBuf::from(".")]
    } else {
        cli.paths.clone()
    };

    let report = loc_core::count_paths(&paths, &options)
        .with_context(|| format!("scanning {}", render_paths(&paths)))?;

    let by_file = cli.by_file || cli.by_file_short;
    let rendered = match (cli.format, by_file) {
        (OutputFormat::Table, true) => by_file_table(&report, cli.sort),
        (OutputFormat::Table, false) => language_table(&report, cli.sort, cli.quiet),
        (OutputFormat::Json, _) => format::json(&report, by_file)?,
        (OutputFormat::Tsv, _) => tsv(&report, by_file, '\t'),
        (OutputFormat::Csv, _) => tsv(&report, by_file, ','),
        (OutputFormat::Markdown, _) => markdown(&report, by_file),
    };
    print!("{rendered}");

    if cli.verbose {
        for skipped in &report.skipped {
            eprintln!("skipped {}: {}", skipped.path.display(), skipped.reason);
        }
        if report.gitignore_files > 0 {
            eprintln!("applied {} .gitignore file(s)", report.gitignore_files);
        }
    }

    if let Some(limit) = cli.check {
        let code = report.total().code;
        if code > limit {
            eprintln!("check failed: {code} code lines exceeds limit {limit}");
            return Ok(ExitCode::from(2));
        }
        eprintln!("check passed: {code} code lines <= {limit}");
    }

    Ok(ExitCode::SUCCESS)
}

fn build_options(cli: &Cli) -> Result<Options> {
    let force_language = match &cli.force_language {
        Some(name) => {
            let found = Language::all()
                .iter()
                .find(|lang| lang.name.eq_ignore_ascii_case(name));
            match found {
                Some(lang) => Some(lang.name),
                None => anyhow::bail!(
                    "unknown language `{name}`; run `loc --list-languages` to see supported names"
                ),
            }
        }
        None => None,
    };

    let gitignore = if cli.git_files {
        GitignoreMode::GitLsFiles
    } else if cli.no_gitignore {
        GitignoreMode::Off
    } else if cli.gitignore {
        GitignoreMode::On
    } else {
        GitignoreMode::Auto
    };

    Ok(Options {
        extra_excludes: cli.exclude_dir.clone(),
        no_default_excludes: cli.all,
        max_size: cli.max_size,
        force_language,
        follow_symlinks: cli.follow_links,
        no_recursive: cli.no_recursive,
        include_patterns: cli.include.clone(),
        include_exts: cli.include_ext.clone(),
        exclude_paths: cli.exclude.clone(),
        gitignore,
        modified_within_days: cli.modified_within,
        count_empty: cli.count_empty,
        cloc_compat: cli.cloc_compat,
    })
}

fn print_languages() {
    let mut rows: Vec<_> = Language::all()
        .iter()
        .map(|lang| {
            let exts = if lang.extensions.is_empty() {
                "-".to_string()
            } else {
                lang.extensions.join(", ")
            };
            (lang.name, exts, lang.filenames.join(", "))
        })
        .collect();
    rows.sort_by_key(|(name, _, _)| *name);

    println!("{:<14}{:<34}FILENAMES", "LANGUAGE", "EXTENSIONS");
    println!("{}", "-".repeat(78));
    for (name, exts, names) in rows {
        println!("{name:<14}{exts:<34}{names}");
    }
}

fn render_paths(paths: &[PathBuf]) -> String {
    paths
        .iter()
        .map(|path| path.display().to_string())
        .collect::<Vec<_>>()
        .join(", ")
}

fn sort_rows(report: &loc_core::Report, sort: SortBy) -> Vec<format::LanguageRow> {
    use std::cmp::Reverse;

    let mut rows = format::rows(report);
    match sort {
        SortBy::Code => rows.sort_by_key(|row| Reverse(row.code)),
        SortBy::Comment => rows.sort_by_key(|row| Reverse(row.comment)),
        SortBy::Blank => rows.sort_by_key(|row| Reverse(row.blank)),
        SortBy::Files => rows.sort_by_key(|row| Reverse(row.files)),
        SortBy::Name => rows.sort_by_key(|row| row.language),
    }
    rows
}

fn language_table(report: &loc_core::Report, sort: SortBy, quiet: bool) -> String {
    let rows = sort_rows(report, sort);
    let total = report.total();
    let mut out = String::new();

    if quiet {
        out.push_str(&format!(
            "{} files, {} lines total ({} code, {} comment, {} blank)\n",
            report.files.len(),
            total.total(),
            total.code,
            total.comment,
            total.blank
        ));
        return out;
    }

    out.push_str(&format!(
        "{:<18}{:>9}{:>11}{:>11}{:>11}{:>8}\n",
        "Language", "Files", "Blank", "Comment", "Code", "%"
    ));
    out.push_str(&"-".repeat(68));
    out.push('\n');
    for row in &rows {
        out.push_str(&format!(
            "{:<18}{:>9}{:>11}{:>11}{:>11}{:>7.1}%\n",
            row.language, row.files, row.blank, row.comment, row.code, row.percent
        ));
    }

    // Embedded documentation is a view of lines already counted above, so it is
    // rendered as a child row (tokei style) and never added to the totals.
    for (child, files, counts) in report.embedded_counts() {
        out.push_str(&format!(
            "{:<18}{:>9}{:>11}{:>11}{:>11}\n",
            format!(" |- {child}"),
            files,
            counts.blank,
            counts.comment,
            counts.code
        ));
    }

    out.push_str(&"-".repeat(68));
    out.push('\n');
    out.push_str(&format!(
        "{:<18}{:>9}{:>11}{:>11}{:>11}\n",
        "Total",
        report.files.len(),
        total.blank,
        total.comment,
        total.code
    ));

    if !report.skipped.is_empty() {
        out.push_str(&format!(
            "\n{} file(s) skipped (use --verbose to list them)\n",
            report.skipped.len()
        ));
    }
    if report.gitignore_files > 0 {
        out.push_str(&format!(
            "{} .gitignore file(s) applied\n",
            report.gitignore_files
        ));
    }
    out
}

fn by_file_table(report: &loc_core::Report, sort: SortBy) -> String {
    use std::cmp::Reverse;

    let mut files: Vec<_> = report.files.iter().collect();
    match sort {
        SortBy::Code | SortBy::Name => files.sort_by_key(|file| Reverse(file.counts.code)),
        SortBy::Comment => files.sort_by_key(|file| Reverse(file.counts.comment)),
        SortBy::Blank => files.sort_by_key(|file| Reverse(file.counts.blank)),
        SortBy::Files => {}
    }

    let mut out = String::new();
    out.push_str(&format!(
        "{:>8}{:>10}{:>8}{:>8}  {}\n",
        "Code", "Comment", "Blank", "Lang", "Path"
    ));
    out.push_str(&"-".repeat(78));
    out.push('\n');
    for file in files {
        out.push_str(&format!(
            "{:>8}{:>10}{:>8}{:>8}  {}\n",
            file.counts.code,
            file.counts.comment,
            file.counts.blank,
            file.language,
            file.path.display()
        ));
    }
    out
}

fn tsv(report: &loc_core::Report, by_file: bool, sep: char) -> String {
    let mut out = String::new();

    if by_file {
        out.push_str(&format!(
            "path{sep}language{sep}blank{sep}comment{sep}code\n"
        ));
        let mut files: Vec<_> = report.files.iter().collect();
        files.sort_by_key(|file| std::cmp::Reverse(file.counts.code));
        for file in files {
            out.push_str(&format!(
                "{}{sep}{}{sep}{}{sep}{}{sep}{}\n",
                file.path.display(),
                file.language,
                file.counts.blank,
                file.counts.comment,
                file.counts.code
            ));
        }
        return out;
    }

    out.push_str(&format!(
        "language{sep}files{sep}blank{sep}comment{sep}code{sep}total\n"
    ));
    for row in format::rows(report) {
        out.push_str(&format!(
            "{}{sep}{}{sep}{}{sep}{}{sep}{}{sep}{}\n",
            row.language, row.files, row.blank, row.comment, row.code, row.total
        ));
    }
    let total = report.total();
    out.push_str(&format!(
        "Total{sep}{}{sep}{}{sep}{}{sep}{}{sep}{}\n",
        report.files.len(),
        total.blank,
        total.comment,
        total.code,
        total.total()
    ));
    out
}

fn markdown(report: &loc_core::Report, by_file: bool) -> String {
    let mut out = String::new();

    if by_file {
        out.push_str("| Path | Language | Code | Comment | Blank |\n");
        out.push_str("|---|---|---:|---:|---:|\n");
        let mut files: Vec<_> = report.files.iter().collect();
        files.sort_by_key(|file| std::cmp::Reverse(file.counts.code));
        for file in files {
            out.push_str(&format!(
                "| `{}` | {} | {} | {} | {} |\n",
                file.path.display(),
                file.language,
                file.counts.code,
                file.counts.comment,
                file.counts.blank
            ));
        }
        return out;
    }

    out.push_str("| Language | Files | Code | Comment | Blank | % |\n");
    out.push_str("|---|---:|---:|---:|---:|---:|\n");
    for row in format::rows(report) {
        out.push_str(&format!(
            "| {} | {} | {} | {} | {} | {:.1}% |\n",
            row.language, row.files, row.code, row.comment, row.blank, row.percent
        ));
    }
    let total = report.total();
    out.push_str(&format!(
        "| **Total** | {} | {} | {} | {} | |\n",
        report.files.len(),
        total.code,
        total.comment,
        total.blank
    ));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tsv_has_header_and_total() {
        let report = loc_core::Report::default();
        let out = tsv(&report, false, '\t');
        assert!(out.starts_with("language\tfiles"));
        assert!(out.contains("Total\t0\t0\t0\t0\t0"));
    }

    #[test]
    fn csv_uses_commas() {
        let report = loc_core::Report::default();
        let out = tsv(&report, false, ',');
        assert!(out.starts_with("language,files"));
    }

    #[test]
    fn markdown_has_header_row() {
        let report = loc_core::Report::default();
        let out = markdown(&report, false);
        assert!(out.starts_with("| Language | Files |"));
    }

    #[test]
    fn quiet_prints_one_line() {
        let report = loc_core::Report::default();
        let out = language_table(&report, SortBy::Code, true);
        assert_eq!(out.lines().count(), 1);
    }
}
