//! Loading configuration documents from disk into [`Value`] trees.

use std::fs;
use std::path::{Path, PathBuf};

use crate::error::{Error, Result};
use crate::value::Value;

/// Serialization format of a configuration file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Format {
    /// TOML, usually `*.toml`.
    Toml,
    /// JSON, usually `*.json`.
    Json,
}

impl Format {
    /// Guess the format from a file extension.
    ///
    /// ```
    /// # use layered_config::Format;
    /// # use std::path::Path;
    /// assert_eq!(Format::from_path(Path::new("app.toml")).unwrap(), Format::Toml);
    /// assert!(Format::from_path(Path::new("app.yaml")).is_err());
    /// ```
    pub fn from_path(path: &Path) -> Result<Self> {
        match path
            .extension()
            .and_then(|ext| ext.to_str())
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            Some("toml") => Ok(Format::Toml),
            Some("json") => Ok(Format::Json),
            _ => Err(Error::UnknownFormat {
                path: path.to_path_buf(),
            }),
        }
    }

    /// Parse `text` as this format.
    pub fn parse(self, text: &str, origin: &str) -> Result<Value> {
        let value: Value = match self {
            Format::Toml => toml::from_str(text).map_err(|source| Error::Parse {
                format: self,
                origin: origin.to_owned(),
                source: Box::new(source),
            })?,
            Format::Json => serde_json::from_str(text).map_err(|source| Error::Parse {
                format: self,
                origin: origin.to_owned(),
                source: Box::new(source),
            })?,
        };

        // A config document must be a table; `null`, scalars and arrays are not
        // useful as a layer because they cannot be merged key by key.
        if !matches!(value, Value::Table(_)) {
            return Err(Error::NotATable {
                origin: origin.to_owned(),
            });
        }

        Ok(value)
    }
}

impl std::fmt::Display for Format {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Format::Toml => "TOML",
            Format::Json => "JSON",
        })
    }
}

/// Read a configuration file, choosing the parser from its extension.
pub fn load_file(path: impl AsRef<Path>) -> Result<Value> {
    let path = path.as_ref();
    let format = Format::from_path(path)?;
    let text = fs::read_to_string(path).map_err(|source| Error::Io {
        path: path.to_path_buf(),
        source,
    })?;
    format.parse(&text, &path.display().to_string())
}

/// Read a file if it exists, otherwise return `Ok(None)`.
///
/// This is the "optional config file" pattern: a missing `app.toml` is not an
/// error, but an unreadable or malformed one is.
pub fn load_optional_file(path: impl AsRef<Path>) -> Result<Option<Value>> {
    let path: PathBuf = path.as_ref().to_path_buf();
    if path.exists() {
        load_file(&path).map(Some)
    } else {
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_format_from_extension() {
        assert_eq!(
            Format::from_path(Path::new("a.toml")).unwrap(),
            Format::Toml
        );
        assert_eq!(
            Format::from_path(Path::new("a.JSON")).unwrap(),
            Format::Json
        );
        assert!(matches!(
            Format::from_path(Path::new("a.yaml")),
            Err(Error::UnknownFormat { .. })
        ));
    }

    #[test]
    fn parses_toml_table() {
        let value = Format::Toml
            .parse("name = \"demo\"\n[db]\nport = 5432\n", "inline")
            .unwrap();
        assert_eq!(value.get("name"), Some(&Value::String("demo".into())));
        assert_eq!(
            value.get("db").and_then(|v| v.get("port")),
            Some(&Value::Int(5432))
        );
    }

    #[test]
    fn rejects_non_table_documents() {
        let err = Format::Json.parse("42", "inline").unwrap_err();
        assert!(matches!(err, Error::NotATable { .. }));
    }

    #[test]
    fn reports_parse_errors() {
        let err = Format::Toml
            .parse("this is not toml", "inline")
            .unwrap_err();
        assert!(matches!(err, Error::Parse { .. }));
    }

    #[test]
    fn missing_optional_file_is_none() {
        assert!(load_optional_file("/nonexistent/definitely/not/here.toml")
            .unwrap()
            .is_none());
    }
}
