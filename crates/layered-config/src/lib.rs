//! Layered configuration for Rust applications.
//!
//! Configuration is merged from several layers, in increasing priority:
//!
//! 1. **defaults** baked into the binary
//! 2. **files** (`*.toml` or `*.json`)
//! 3. **environment variables** (`APP_SERVER_PORT=8080`)
//! 4. **command line flags** (`--server.port=8080`)
//!
//! Every layer is normalised into the same intermediate [`Value`] tree, merged,
//! and only then deserialized into your struct — so you get one clear error
//! message instead of four half-applied configs.
//!
//! # Quick start
//!
//! ```
//! use serde::{Deserialize, Serialize};
//! use layered_config::Loader;
//!
//! #[derive(Debug, Serialize, Deserialize)]
//! struct AppConfig {
//!     name: String,
//!     debug: bool,
//!     server: Server,
//! }
//!
//! #[derive(Debug, Serialize, Deserialize)]
//! struct Server {
//!     host: String,
//!     port: u16,
//! }
//!
//! fn defaults() -> AppConfig {
//!     AppConfig {
//!         name: "demo".into(),
//!         debug: false,
//!         server: Server { host: "127.0.0.1".into(), port: 8080 },
//!     }
//! }
//!
//! let config: AppConfig = Loader::new()
//!     .defaults(&defaults())?
//!     .toml_str("[server]\nport = 9090\n# name is left at its default")?
//!     .args_layer(["--debug"])?
//!     .load()?;
//!
//! assert_eq!(config.server.port, 9090);      // from the TOML layer
//! assert_eq!(config.server.host, "127.0.0.1"); // from defaults
//! assert!(config.debug);                      // from the CLI layer
//! # Ok::<(), layered_config::Error>(())
//! ```
//!
//! # Design notes
//!
//! - Layers are plain data, so they are trivially testable without touching the
//!   filesystem or the process environment.
//! - The crate has no CLI dependencies: `args_layer` parses the handful of
//!   syntaxes it supports and leaves the rest of argument handling to `clap`.
//! - Merging is recursive for tables and last-writer-wins for everything else.

#![warn(missing_docs)]
#![warn(missing_debug_implementations)]

mod env;
mod error;
mod source;
mod value;

use std::collections::BTreeMap;

use serde::de::DeserializeOwned;
use serde::Serialize;

pub use crate::env::{args_layer, env_layer, nested_from_path, parse_scalar};
pub use crate::error::{Error, Result};
pub use crate::source::{load_file, load_optional_file, Format};
pub use crate::value::Value;

/// A configuration builder that remembers each layer by name.
///
/// # Layer order
///
/// The order you call the builder methods in is the merge order: later calls
/// win over earlier ones. The conventional order is
/// [`defaults`](Loader::defaults) → [`file`](Loader::file) →
/// [`env`](Loader::env) → [`args_layer`](Loader::args_layer).
#[derive(Debug, Default)]
pub struct Loader {
    layers: Vec<Layer>,
}

#[derive(Debug)]
struct Layer {
    name: String,
    value: Value,
}

impl Loader {
    /// Start with an empty configuration.
    pub fn new() -> Self {
        Self::default()
    }

    /// Add a typed defaults layer.
    ///
    /// The value is serialized to an intermediate tree, so nested structs,
    /// `Option`s and enums all work. Values explicitly set to `None` become
    /// `null` and therefore delete the key from earlier layers.
    pub fn defaults<T: Serialize>(mut self, defaults: &T) -> Result<Self> {
        let json = serde_json::to_value(defaults).map_err(|source| Error::Serialize { source })?;
        let value = serde_json::from_value(json).map_err(|source| Error::Serialize { source })?;
        self.push("defaults", value);
        Ok(self)
    }

    /// Add a configuration file. Missing files are an error.
    pub fn file(mut self, path: impl AsRef<std::path::Path>) -> Result<Self> {
        let path = path.as_ref();
        let value = load_file(path)?;
        self.push(path.display().to_string(), value);
        Ok(self)
    }

    /// Add a configuration file only if it exists.
    ///
    /// A missing file is skipped silently; a malformed one is still an error.
    pub fn optional_file(mut self, path: impl AsRef<std::path::Path>) -> Result<Self> {
        let path = path.as_ref();
        if let Some(value) = load_optional_file(path)? {
            self.push(path.display().to_string(), value);
        }
        Ok(self)
    }

    /// Add an inline TOML document.
    pub fn toml_str(mut self, text: &str) -> Result<Self> {
        let value = Format::Toml.parse(text, "<inline toml>")?;
        self.push("<inline toml>", value);
        Ok(self)
    }

    /// Add an inline JSON document.
    pub fn json_str(mut self, text: &str) -> Result<Self> {
        let value = Format::Json.parse(text, "<inline json>")?;
        self.push("<inline json>", value);
        Ok(self)
    }

    /// Add a raw [`Value`] layer, useful for tests and custom sources.
    pub fn value(mut self, name: impl Into<String>, value: Value) -> Result<Self> {
        self.push(name, value);
        Ok(self)
    }

    /// Add all environment variables starting with `prefix`.
    ///
    /// `APP_SERVER_PORT=8080` becomes `server.port = 8080`, with the value
    /// parsed as JSON when possible.
    pub fn env(mut self, prefix: &str) -> Result<Self> {
        let value = env_layer(prefix)?;
        self.push(format!("env:{prefix}"), value);
        Ok(self)
    }

    /// Add CLI flags in `--key=value` / `--key value` / `--flag` form.
    ///
    /// Positional arguments and short flags are ignored and can be handled by
    /// `clap` instead.
    pub fn args_layer<I, S>(mut self, args: I) -> Result<Self>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<std::ffi::OsStr>,
    {
        let value = args_layer(args)?;
        self.push("cli", value);
        Ok(self)
    }

    /// Read the process arguments (`std::env::args`, skipping the binary name).
    pub fn process_args(self) -> Result<Self> {
        self.args_layer(std::env::args_os().skip(1))
    }

    /// Merge every layer into a single tree. Mostly useful for debugging.
    pub fn merged(&self) -> Value {
        let mut root = Value::Table(BTreeMap::new());
        for layer in &self.layers {
            root.merge(layer.value.clone());
        }
        root
    }

    /// Names of the layers added so far, in merge order.
    pub fn layer_names(&self) -> impl Iterator<Item = &str> {
        self.layers.iter().map(|layer| layer.name.as_str())
    }

    /// Deserialize the merged configuration into `T`.
    ///
    /// This is the only place where the user's schema is consulted, so error
    /// messages point at the merged result rather than at individual files.
    pub fn load<T: DeserializeOwned>(&self) -> Result<T> {
        let merged = self.merged();
        let json = serde_json::to_value(merged).map_err(|source| Error::Deserialize {
            target: std::any::type_name::<T>(),
            source,
        })?;
        serde_json::from_value(json).map_err(|source| Error::Deserialize {
            target: std::any::type_name::<T>(),
            source,
        })
    }

    fn push(&mut self, name: impl Into<String>, value: Value) {
        self.layers.push(Layer {
            name: name.into(),
            value,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::{Deserialize, Serialize};

    #[derive(Debug, Deserialize, Serialize, PartialEq)]
    struct Db {
        host: String,
        port: u16,
        pool: u16,
    }

    #[derive(Debug, Deserialize, Serialize, PartialEq)]
    struct TestConfig {
        name: String,
        debug: bool,
        db: Db,
    }

    fn defaults() -> TestConfig {
        TestConfig {
            name: "demo".into(),
            debug: false,
            db: Db {
                host: "localhost".into(),
                port: 5432,
                pool: 5,
            },
        }
    }

    #[test]
    fn later_layers_win() {
        let cfg: TestConfig = Loader::new()
            .defaults(&defaults())
            .unwrap()
            .toml_str("[db]\nport = 6000\n")
            .unwrap()
            .json_str(r#"{"name": "prod"}"#)
            .unwrap()
            .load()
            .unwrap();

        assert_eq!(cfg.name, "prod");
        assert_eq!(cfg.db.port, 6000);
        assert_eq!(cfg.db.host, "localhost");
        assert_eq!(cfg.db.pool, 5);
    }

    #[test]
    fn args_layer_beats_files() {
        let cfg: TestConfig = Loader::new()
            .defaults(&defaults())
            .unwrap()
            .toml_str("[db]\nport = 6000\n")
            .unwrap()
            .args_layer(["--db.port=7000", "--debug"])
            .unwrap()
            .load()
            .unwrap();

        assert_eq!(cfg.db.port, 7000);
        assert!(cfg.debug);
    }

    #[test]
    fn null_in_a_later_layer_deletes_a_key() {
        // `pool` is required by the struct, so deleting it must fail loudly.
        let result: Result<TestConfig> = Loader::new()
            .defaults(&defaults())
            .unwrap()
            .json_str(r#"{"db": {"pool": null}}"#)
            .unwrap()
            .load::<TestConfig>();

        assert!(matches!(result, Err(Error::Deserialize { .. })));
    }

    #[test]
    fn layer_names_are_tracked() {
        let loader = Loader::new()
            .defaults(&defaults())
            .unwrap()
            .toml_str("name = \"x\"")
            .unwrap();
        let names: Vec<_> = loader.layer_names().collect();
        assert_eq!(names, vec!["defaults", "<inline toml>"]);
    }

    #[test]
    fn deserialize_errors_name_the_target_type() {
        let err = Loader::new()
            .toml_str("name = 1\n")
            .unwrap()
            .load::<TestConfig>()
            .unwrap_err();
        let message = err.to_string();
        assert!(message.contains("TestConfig"), "got: {message}");
    }
}
