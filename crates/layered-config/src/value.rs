//! A small, dependency-light JSON-like value used as the intermediate
//! representation between layers.
//!
//! Every configuration source is decoded into a [`Value`] tree, later sources
//! are merged on top of earlier ones, and the final tree is deserialized into
//! the user's struct in a single step.

use std::collections::BTreeMap;
use std::fmt;

use serde::de::{self, Deserializer, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Serialize};

/// An intermediate configuration value.
///
/// The variants mirror JSON so that TOML and environment variables can be
/// normalised into the same shape before merging.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum Value {
    /// `null`
    Null,
    /// `true` / `false`
    Bool(bool),
    /// A signed integer.
    Int(i64),
    /// A floating point number.
    Float(f64),
    /// A UTF-8 string.
    String(String),
    /// An ordered list.
    Array(Vec<Value>),
    /// A string-keyed object. Sorted for deterministic output and testing.
    Table(BTreeMap<String, Value>),
}

impl Value {
    /// Returns `true` for [`Value::Null`].
    pub const fn is_null(&self) -> bool {
        matches!(self, Value::Null)
    }

    /// Returns the value as a table, if it is one.
    pub const fn as_table(&self) -> Option<&BTreeMap<String, Value>> {
        match self {
            Value::Table(map) => Some(map),
            _ => None,
        }
    }

    /// Returns a mutable table, converting *any* value that is not already a
    /// table into an empty one.
    ///
    /// This is what makes `a.b.c = 1` from one layer coexist with `a = "x"`
    /// from another: the last writer that wants a table wins for that key.
    pub fn as_table_mut_or_empty(&mut self) -> &mut BTreeMap<String, Value> {
        if !matches!(self, Value::Table(_)) {
            *self = Value::Table(BTreeMap::new());
        }
        match self {
            Value::Table(map) => map,
            _ => unreachable!("just replaced with a table"),
        }
    }

    /// Merge `other` **on top of** `self`.
    ///
    /// Tables are merged recursively; every other combination is a wholesale
    /// replacement, with `null` in `other` deleting the key.
    ///
    /// ```
    /// # use layered_config::Value;
    /// # use std::collections::BTreeMap;
    /// let mut base = Value::Table(BTreeMap::from([
    ///     ("host".to_string(), Value::String("localhost".into())),
    ///     ("port".to_string(), Value::Int(8080)),
    /// ]));
    /// let over = Value::Table(BTreeMap::from([
    ///     ("port".to_string(), Value::Int(9090)),
    /// ]));
    ///
    /// base.merge(over);
    /// assert_eq!(base.get("port"), Some(&Value::Int(9090)));
    /// assert_eq!(base.get("host"), Some(&Value::String("localhost".into())));
    /// ```
    pub fn merge(&mut self, other: Value) {
        match (self, other) {
            (Value::Table(base), Value::Table(over)) => {
                for (key, value) in over {
                    match base.get_mut(&key) {
                        Some(slot) => {
                            if value.is_null() {
                                base.remove(&key);
                            } else {
                                slot.merge(value);
                            }
                        }
                        None => {
                            if !value.is_null() {
                                base.insert(key, value);
                            }
                        }
                    }
                }
            }
            (slot, replacement) => *slot = replacement,
        }
    }

    /// Look up a key in a table value.
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.as_table().and_then(|map| map.get(key))
    }

    /// Convenience helper for tests and examples.
    pub fn table<I, K>(entries: I) -> Value
    where
        I: IntoIterator<Item = (K, Value)>,
        K: Into<String>,
    {
        Value::Table(entries.into_iter().map(|(k, v)| (k.into(), v)).collect())
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // BTreeMap iteration gives deterministic output, which keeps snapshots
        // and error messages stable.
        match self {
            Value::Null => f.write_str("null"),
            Value::Bool(b) => write!(f, "{b}"),
            Value::Int(i) => write!(f, "{i}"),
            Value::Float(n) => write!(f, "{n}"),
            Value::String(s) => write!(f, "{s}"),
            Value::Array(items) => {
                f.write_str("[")?;
                for (idx, item) in items.iter().enumerate() {
                    if idx > 0 {
                        f.write_str(", ")?;
                    }
                    write!(f, "{item}")?;
                }
                f.write_str("]")
            }
            Value::Table(map) => {
                f.write_str("{")?;
                for (idx, (key, val)) in map.iter().enumerate() {
                    if idx > 0 {
                        f.write_str(", ")?;
                    }
                    write!(f, "{key}: {val}")?;
                }
                f.write_str("}")
            }
        }
    }
}

/// Deserialize any self-describing token into a [`Value`].
///
/// This relies on `deserialize_any`, which every format we support (JSON, TOML)
/// can provide.
impl<'de> Deserialize<'de> for Value {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct ValueVisitor;

        impl<'de> Visitor<'de> for ValueVisitor {
            type Value = Value;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("any valid configuration value")
            }

            fn visit_bool<E: de::Error>(self, v: bool) -> Result<Value, E> {
                Ok(Value::Bool(v))
            }

            fn visit_i64<E: de::Error>(self, v: i64) -> Result<Value, E> {
                Ok(Value::Int(v))
            }

            fn visit_u64<E: de::Error>(self, v: u64) -> Result<Value, E> {
                i64::try_from(v)
                    .map(Value::Int)
                    .map_err(|_| E::custom(format!("integer {v} does not fit in i64")))
            }

            fn visit_f64<E: de::Error>(self, v: f64) -> Result<Value, E> {
                Ok(Value::Float(v))
            }

            fn visit_str<E: de::Error>(self, v: &str) -> Result<Value, E> {
                Ok(Value::String(v.to_owned()))
            }

            fn visit_string<E: de::Error>(self, v: String) -> Result<Value, E> {
                Ok(Value::String(v))
            }

            fn visit_unit<E: de::Error>(self) -> Result<Value, E> {
                Ok(Value::Null)
            }

            fn visit_none<E: de::Error>(self) -> Result<Value, E> {
                Ok(Value::Null)
            }

            fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Value, D::Error> {
                Value::deserialize(d)
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Value, A::Error> {
                let mut items = Vec::with_capacity(seq.size_hint().unwrap_or(0));
                while let Some(item) = seq.next_element()? {
                    items.push(item);
                }
                Ok(Value::Array(items))
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Value, A::Error> {
                let mut table = BTreeMap::new();
                while let Some((key, value)) = map.next_entry::<String, Value>()? {
                    table.insert(key, value);
                }
                Ok(Value::Table(table))
            }
        }

        deserializer.deserialize_any(ValueVisitor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(pairs: &[(&str, Value)]) -> Value {
        Value::table(pairs.iter().map(|(k, v)| (*k, v.clone())))
    }

    #[test]
    fn merge_is_recursive_for_tables() {
        let mut base = t(&[
            (
                "server",
                t(&[("host", Value::String("a".into())), ("port", Value::Int(1))]),
            ),
            ("debug", Value::Bool(false)),
        ]);
        let over = t(&[
            ("server", t(&[("port", Value::Int(2))])),
            ("debug", Value::Bool(true)),
        ]);

        base.merge(over);

        assert_eq!(base.get("debug"), Some(&Value::Bool(true)));
        let server = base.get("server").unwrap().as_table().unwrap();
        assert_eq!(server.get("host"), Some(&Value::String("a".into())));
        assert_eq!(server.get("port"), Some(&Value::Int(2)));
    }

    #[test]
    fn merge_replaces_non_table_values() {
        let mut base = t(&[("name", Value::String("a".into()))]);
        base.merge(t(&[("name", Value::Int(7))]));
        assert_eq!(base.get("name"), Some(&Value::Int(7)));
    }

    #[test]
    fn null_deletes_a_key() {
        let mut base = t(&[("a", Value::Int(1)), ("b", Value::Int(2))]);
        base.merge(t(&[("a", Value::Null)]));
        assert_eq!(base.get("a"), None);
        assert_eq!(base.get("b"), Some(&Value::Int(2)));
    }

    #[test]
    fn dotted_key_creates_nested_tables() {
        let mut root = Value::Table(BTreeMap::new());
        let cursor = root.as_table_mut_or_empty();
        let nested = cursor
            .entry("db".to_string())
            .or_insert(Value::Table(BTreeMap::new()))
            .as_table_mut_or_empty();
        nested.insert("port".to_string(), Value::Int(5432));

        assert_eq!(
            root.get("db").and_then(|v| v.get("port")),
            Some(&Value::Int(5432))
        );
    }
}
