//! Error types for [`layered-config`](crate).
//!
//! The library uses a single concrete error type so that callers can `match` on
//! it, while binaries can still convert it into `anyhow::Error` with `?`.

use std::path::PathBuf;

use crate::source::Format;

/// Errors produced while building or resolving a layered configuration.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// A configuration file could not be read.
    #[error("failed to read config file `{path}`: {source}")]
    Io {
        /// File that failed to open.
        path: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },

    /// A configuration file could not be parsed.
    #[error("failed to parse {format} in `{origin}`: {source}")]
    Parse {
        /// Detected or requested document format.
        format: Format,
        /// Human readable origin, usually the file path.
        origin: String,
        /// Underlying parser error.
        #[source]
        source: Box<dyn std::error::Error + Send + Sync>,
    },

    /// The file extension is neither `.toml` nor `.json`.
    #[error("cannot detect config format of `{path}` (expected a .toml or .json file)")]
    UnknownFormat {
        /// Offending path.
        path: PathBuf,
    },

    /// The document parsed fine, but its root is not a table/object.
    #[error("config document `{origin}` must have an object/table at its root")]
    NotATable {
        /// Human readable origin, usually the file path.
        origin: String,
    },

    /// A defaults value could not be turned into a configuration layer.
    #[error("failed to serialize the defaults layer: {source}")]
    Serialize {
        /// Underlying serialization error.
        #[source]
        source: serde_json::Error,
    },

    /// The merged layers did not fit the requested struct.
    #[error("failed to deserialize configuration into `{target}`: {source}")]
    Deserialize {
        /// Struct the configuration was being deserialized into.
        target: &'static str,
        /// Underlying deserialization error.
        #[source]
        source: serde_json::Error,
    },

    /// A command line argument was not valid UTF-8.
    #[error("command line argument `{arg}` is not valid UTF-8")]
    NonUnicodeArg {
        /// Lossily converted argument.
        arg: String,
    },

    /// An environment variable matched the prefix but was not valid UTF-8.
    #[error("environment variable `{var}` is not valid UTF-8")]
    NonUnicodeEnv {
        /// Name of the offending variable.
        var: String,
    },
}

/// Convenience alias used throughout the crate.
pub type Result<T> = std::result::Result<T, Error>;
