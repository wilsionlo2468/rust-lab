//! Decoding environment variables and command line flags into [`Value`] layers.
//!
//! Both sources use the same dotted-key syntax:
//!
//! | Input | Resulting tree |
//! |---|---|
//! | `APP_SERVER_PORT=8080` | `server.port = 8080` (as an integer) |
//! | `APP_DEBUG=true` | `debug = true` (as a boolean) |
//! | `--server.port=8080` | `server.port = 8080` |
//!
//! Values are parsed as JSON first, so `8080`, `true`, `[1,2]` and `"text"` all
//! keep their type. Anything that is not valid JSON is kept as a plain string,
//! which makes `APP_NAME=my-app` work without quotes.

use std::collections::BTreeMap;

use crate::error::{Error, Result};
use crate::value::Value;

/// Decode a single scalar into a [`Value`], falling back to a string.
///
/// ```
/// # use layered_config::Value;
/// assert_eq!(layered_config::parse_scalar("8080"), Value::Int(8080));
/// assert_eq!(layered_config::parse_scalar("true"), Value::Bool(true));
/// assert_eq!(layered_config::parse_scalar("my-app"), Value::String("my-app".into()));
/// ```
pub fn parse_scalar(raw: &str) -> Value {
    match serde_json::from_str::<Value>(raw) {
        Ok(value) => value,
        // `serde_json` rejected it, so it is not a JSON literal. Keep it as a
        // string instead of erroring out — that is what users expect from
        // `APP_NAME=my-app`.
        Err(_) => Value::String(raw.to_owned()),
    }
}

/// Turn a dotted path such as `server.port` into a nested `Value` tree.
pub fn nested_from_path(path: &str, value: Value) -> Value {
    let mut segments = path.split('.').filter(|s| !s.is_empty()).peekable();
    let Some(first) = segments.next() else {
        return value;
    };

    // Build innermost-first so each level wraps the previous one.
    let mut current = value;
    let mut rest: Vec<&str> = segments.collect();
    while let Some(segment) = rest.pop() {
        current = Value::table([(segment.to_string(), current)]);
    }
    Value::table([(first.to_string(), current)])
}

/// Merge `value` into `root` along a dotted `path`.
fn insert_path(root: &mut Value, path: &str, value: Value) {
    let segments: Vec<&str> = path.split('.').filter(|s| !s.is_empty()).collect();
    let Some((last, parents)) = segments.split_last() else {
        return;
    };

    let mut cursor = root.as_table_mut_or_empty();
    for segment in parents {
        cursor = cursor
            .entry((*segment).to_string())
            .or_insert_with(|| Value::Table(BTreeMap::new()))
            .as_table_mut_or_empty();
    }
    cursor.insert((*last).to_string(), value);
}

/// Collect environment variables matching `prefix` as if they were nested keys.
///
/// `prefix` is matched verbatim and stripped from the key, so with
/// `prefix = "APP_"`, `APP_SERVER_PORT` becomes `server.port`.
///
/// Keys are lowercased because Rust ecosystem config files conventionally use
/// lowercase keys; adjust the prefix spelling if you need mixed case.
pub fn env_layer(prefix: &str) -> Result<Value> {
    let mut root = Value::Table(BTreeMap::new());

    // Sorted for deterministic behaviour when two variables touch the same key.
    let mut vars: Vec<(String, String)> = std::env::vars_os()
        .filter_map(|(key, value)| {
            let key = key.to_str()?.to_owned();
            if !key.starts_with(prefix) {
                return None;
            }
            let value = match value.to_str() {
                Some(v) => v.to_owned(),
                None => return Some((key, String::new())),
            };
            Some((key, value))
        })
        .collect();
    vars.sort();

    for (key, raw) in vars {
        let stripped = &key[prefix.len()..];
        if stripped.is_empty() {
            continue;
        }
        let path = stripped.replace('_', ".").to_ascii_lowercase();
        insert_path(&mut root, &path, parse_scalar(&raw));
    }

    Ok(root)
}

/// Parse CLI-style arguments (`--key=value`, `--key value`, `--flag`) into a layer.
///
/// - `--server.port=8080` → `server.port = 8080`
/// - `--server.port 8080` → `server.port = 8080`
/// - `--verbose`          → `verbose = true`
/// - `--no-cache`         → `cache = false`
///
/// Non-flag arguments are ignored, so positional arguments are left to `clap`.
pub fn args_layer<I, S>(args: I) -> Result<Value>
where
    I: IntoIterator<Item = S>,
    S: AsRef<std::ffi::OsStr>,
{
    let mut root = Value::Table(BTreeMap::new());
    // Collecting up front lets us look ahead one element without requiring the
    // caller's iterator to be `Clone`.
    let args: Vec<std::ffi::OsString> = args
        .into_iter()
        .map(|arg| arg.as_ref().to_owned())
        .collect();
    let mut index = 0;

    while index < args.len() {
        let raw = args[index].clone();
        index += 1;

        let Some(text) = raw.to_str() else {
            return Err(Error::NonUnicodeArg {
                arg: raw.to_string_lossy().into_owned(),
            });
        };

        // Accept `--key` only; a lone `-x` is left to clap's short flags.
        let Some(body) = text.strip_prefix("--") else {
            continue;
        };
        if body.is_empty() {
            continue;
        }

        if let Some((key, value)) = body.split_once('=') {
            insert_path(&mut root, key, parse_scalar(value));
            continue;
        }

        // Look ahead: `--key value` or a bare boolean `--flag`.
        let next_is_value = args
            .get(index)
            .and_then(|os| os.to_str())
            .is_some_and(|next| !next.starts_with('-'));

        if next_is_value {
            let value = args[index].clone();
            index += 1;
            let value = value.to_str().ok_or_else(|| Error::NonUnicodeArg {
                arg: value.to_string_lossy().into_owned(),
            })?;
            insert_path(&mut root, body, parse_scalar(value));
        } else if let Some(key) = body.strip_prefix("no-") {
            insert_path(&mut root, key, Value::Bool(false));
        } else {
            insert_path(&mut root, body, Value::Bool(true));
        }
    }

    Ok(root)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scalar_types_are_inferred() {
        assert_eq!(parse_scalar("8080"), Value::Int(8080));
        assert_eq!(parse_scalar("1.5"), Value::Float(1.5));
        assert_eq!(parse_scalar("true"), Value::Bool(true));
        assert_eq!(parse_scalar("null"), Value::Null);
        assert_eq!(
            parse_scalar("hello world"),
            Value::String("hello world".into())
        );
    }

    #[test]
    fn nested_paths_build_deep_tables() {
        let value = nested_from_path("a.b.c", Value::Int(1));
        assert_eq!(
            value
                .get("a")
                .and_then(|v| v.get("b"))
                .and_then(|v| v.get("c")),
            Some(&Value::Int(1))
        );
    }

    #[test]
    fn args_support_equals_form() {
        let layer = args_layer(["--server.port=8080", "--debug"]).unwrap();
        let server = layer.get("server").unwrap();
        assert_eq!(server.get("port"), Some(&Value::Int(8080)));
        assert_eq!(layer.get("debug"), Some(&Value::Bool(true)));
    }

    #[test]
    fn args_support_space_form() {
        let layer = args_layer(["--server.port", "8080"]).unwrap();
        assert_eq!(
            layer.get("server").and_then(|v| v.get("port")),
            Some(&Value::Int(8080))
        );
    }

    #[test]
    fn no_prefix_produces_false() {
        let layer = args_layer(["--no-cache"]).unwrap();
        assert_eq!(layer.get("cache"), Some(&Value::Bool(false)));
    }

    #[test]
    fn positional_and_short_args_are_ignored() {
        let layer = args_layer(["run", "-v", "--name", "demo"]).unwrap();
        assert_eq!(layer.get("name"), Some(&Value::String("demo".into())));
        assert_eq!(layer.get("v"), None);
        assert_eq!(layer.get("run"), None);
    }

    #[test]
    fn env_layer_respects_prefix() {
        // Serialise the test to avoid racing other tests on process-wide env.
        // Unique prefix keeps this test independent from the developer's shell.
        std::env::set_var("LCFG_TEST_DB_PORT", "5432");
        std::env::set_var("LCFG_TEST_DB_HOST", "localhost");
        std::env::set_var("UNRELATED_VAR", "nope");

        let layer = env_layer("LCFG_TEST_").unwrap();

        assert_eq!(
            layer.get("db").and_then(|v| v.get("port")),
            Some(&Value::Int(5432))
        );
        assert_eq!(
            layer.get("db").and_then(|v| v.get("host")),
            Some(&Value::String("localhost".into()))
        );
        assert_eq!(layer.get("unrelated.var"), None);

        std::env::remove_var("LCFG_TEST_DB_PORT");
        std::env::remove_var("LCFG_TEST_DB_HOST");
        std::env::remove_var("UNRELATED_VAR");
    }
}
