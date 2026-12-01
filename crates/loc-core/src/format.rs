//! Output formatting: plain text tables, JSON, and a Markdown summary.

use serde::Serialize;

use crate::scanner::Counts;
use crate::walker::Report;

/// One row of the language table.
#[derive(Debug, Serialize)]
pub struct LanguageRow {
    /// Language name.
    pub language: &'static str,
    /// Number of files counted.
    pub files: usize,
    /// Blank lines.
    pub blank: u64,
    /// Comment lines.
    pub comment: u64,
    /// Code lines.
    pub code: u64,
    /// Total lines.
    pub total: u64,
    /// Share of all code lines, as a percentage.
    pub percent: f64,
}

/// Machine-readable version of a report.
#[derive(Debug, Serialize)]
pub struct JsonReport {
    /// Per-language rows, sorted by code lines descending.
    pub languages: Vec<LanguageRow>,
    /// Grand totals.
    pub total: LanguageRowTotal,
    /// Files that were skipped, with reasons.
    pub skipped: Vec<SkippedFile>,
    /// Number of `.gitignore` files that influenced the run.
    pub gitignore_files: usize,
}

/// Grand totals in the JSON output.
#[derive(Debug, Serialize)]
pub struct LanguageRowTotal {
    /// Files counted.
    pub files: usize,
    /// Blank lines.
    pub blank: u64,
    /// Comment lines.
    pub comment: u64,
    /// Code lines.
    pub code: u64,
    /// Total lines.
    pub total: u64,
}

/// A skipped file in the JSON output.
#[derive(Debug, Serialize)]
pub struct SkippedFile {
    /// Path as displayed to the user.
    pub path: String,
    /// Why it was skipped.
    pub reason: String,
}

/// Build the `(language, files, counts)` rows, sorted by code lines descending.
pub fn rows(report: &Report) -> Vec<LanguageRow> {
    let grand_code = report.total().code.max(1);
    let mut rows: Vec<LanguageRow> = report
        .language_file_counts()
        .into_iter()
        .map(|(language, files, counts)| LanguageRow {
            language,
            files,
            blank: counts.blank,
            comment: counts.comment,
            code: counts.code,
            total: counts.total(),
            percent: counts.code as f64 / grand_code as f64 * 100.0,
        })
        .collect();
    rows.sort_by(|a, b| b.code.cmp(&a.code).then(a.language.cmp(b.language)));
    rows
}

/// Render the report as a fixed-width text table.
///
/// ```
/// # use loc_core::{format, Options, Report};
/// let report = Report::default();
/// println!("{}", format::table(&report));
/// ```
pub fn table(report: &Report) -> String {
    let rows = rows(report);
    let total = report.total();

    let mut out = String::new();
    out.push_str(&format!(
        "{:<16}{:>9}{:>11}{:>11}{:>11}{:>7}\n",
        "Language", "Files", "Blank", "Comment", "Code", "%"
    ));
    out.push_str(&"-".repeat(65));
    out.push('\n');

    for row in &rows {
        out.push_str(&format!(
            "{:<16}{:>9}{:>11}{:>11}{:>11}{:>6.1}%\n",
            row.language, row.files, row.blank, row.comment, row.code, row.percent
        ));
    }

    out.push_str(&"-".repeat(65));
    out.push('\n');
    out.push_str(&format!(
        "{:<16}{:>9}{:>11}{:>11}{:>11}\n",
        "Total",
        report.files.len(),
        total.blank,
        total.comment,
        total.code
    ));

    if !report.skipped.is_empty() {
        out.push_str(&format!("\n{} file(s) skipped\n", report.skipped.len()));
    }

    out
}

/// Render the report as JSON.
///
/// With `by_file`, emits a flat list of per-file rows instead of the language
/// summary, so the same flag works for every output format.
pub fn json(report: &Report, by_file: bool) -> Result<String, serde_json::Error> {
    if by_file {
        let files: Vec<serde_json::Value> = report
            .files
            .iter()
            .map(|file| {
                serde_json::json!({
                    "path": file.path.display().to_string(),
                    "language": file.language,
                    "blank": file.counts.blank,
                    "comment": file.counts.comment,
                    "code": file.counts.code,
                    "size": file.size,
                })
            })
            .collect();
        let total = report.total();
        let payload = serde_json::json!({
            "files": files,
            "total": {
                "files": report.files.len(),
                "blank": total.blank,
                "comment": total.comment,
                "code": total.code,
                "total": total.total(),
            },
        });
        return serde_json::to_string_pretty(&payload);
    }

    let total = report.total();
    let payload = JsonReport {
        languages: rows(report),
        total: LanguageRowTotal {
            files: report.files.len(),
            blank: total.blank,
            comment: total.comment,
            code: total.code,
            total: total.total(),
        },
        skipped: report
            .skipped
            .iter()
            .map(|skipped| SkippedFile {
                path: skipped.path.display().to_string(),
                reason: skipped.reason.clone(),
            })
            .collect(),
        gitignore_files: report.gitignore_files,
    };
    serde_json::to_string_pretty(&payload)
}

/// Render a single language's totals as a JSON string (used by `--by-file`).
pub fn counts_json(counts: Counts) -> serde_json::Value {
    serde_json::json!({
        "blank": counts.blank,
        "comment": counts.comment,
        "code": counts.code,
        "total": counts.total(),
    })
}
