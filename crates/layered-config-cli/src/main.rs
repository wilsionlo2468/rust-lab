//! `lcfg` — inspect how layered configuration resolves.
//!
//! This binary is deliberately thin: argument parsing and rendering live here,
//! while every piece of real logic lives in the `layered-config` library. That
//! split is what makes the library publishable and the binary replaceable (a
//! TUI or a web UI could reuse the same core).

use std::path::PathBuf;

use anyhow::{Context, Result};
use clap::Parser;
use layered_config::{Loader, Value};
use serde::{Deserialize, Serialize};

/// Resolve layered configuration and print the result.
///
/// Layer priority (low to high): --schema defaults, files, environment
/// variables matching --env-prefix, then the `--set key=value` overrides.
#[derive(Debug, Parser)]
#[command(name = "lcfg", version, about)]
struct Cli {
    /// Configuration files, in increasing priority order (.toml or .json).
    #[arg(short, long = "config", value_name = "FILE")]
    config: Vec<PathBuf>,

    /// Only load these files if they exist instead of failing.
    #[arg(long)]
    optional: bool,

    /// Prefix for environment variables, e.g. `APP_` for `APP_SERVER_PORT`.
    #[arg(long, default_value = "LCFG_")]
    env_prefix: String,

    /// Skip the environment layer entirely.
    #[arg(long)]
    no_env: bool,

    /// Override a key, e.g. `--set server.port=9090`. Repeatable.
    #[arg(long = "set", value_name = "KEY=VALUE")]
    set: Vec<String>,

    /// Print only the merged JSON document.
    #[arg(long)]
    json: bool,

    /// Print the name of every layer that contributed, in merge order.
    #[arg(long)]
    layers: bool,

    /// Dump the merged tree as key paths, one per line, instead of nesting.
    #[arg(long)]
    flatten: bool,
}

/// Schema used when the user only passes `--set` overrides with no files.
///
/// `lcfg` is a viewer over untyped documents, so its own defaults are empty.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Empty {}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let loader = build_loader(&cli)?;

    if cli.layers {
        println!("layers (low → high priority):");
        for (idx, name) in loader.layer_names().enumerate() {
            println!("  {}. {name}", idx + 1);
        }
        println!();
    }

    let merged = loader.merged();

    if cli.flatten {
        let mut paths = Vec::new();
        collect_paths(&merged, String::new(), &mut paths);
        for (path, value) in paths {
            println!("{path} = {value}");
        }
        return Ok(());
    }

    let rendered = serde_json::to_string_pretty(&merged)?;
    if cli.json {
        println!("{rendered}");
    } else {
        println!("{rendered}");
        println!();
        println!(
            "source: {}",
            loader.layer_names().collect::<Vec<_>>().join(" → ")
        );
    }

    Ok(())
}

fn build_loader(cli: &Cli) -> Result<Loader> {
    let mut loader = Loader::new().defaults(&Empty::default())?;

    for path in &cli.config {
        loader = if cli.optional {
            loader
                .optional_file(path)
                .with_context(|| format!("loading optional file {}", path.display()))?
        } else {
            loader
                .file(path)
                .with_context(|| format!("loading {}", path.display()))?
        };
    }

    if !cli.no_env {
        loader = loader.env(&cli.env_prefix).with_context(|| {
            format!(
                "reading environment variables with prefix {}",
                cli.env_prefix
            )
        })?;
    }

    if !cli.set.is_empty() {
        // Reuse the same `--key=value` parser the library exposes, so `--set`
        // and real CLI flags behave identically.
        let args: Vec<String> = cli.set.iter().map(|pair| format!("--{pair}")).collect();
        loader = loader.args_layer(args)?;
    }

    Ok(loader)
}

/// Walk a [`Value`] tree and collect `dotted.path = value` lines.
fn collect_paths(value: &Value, prefix: String, out: &mut Vec<(String, String)>) {
    match value {
        Value::Table(map) if !map.is_empty() => {
            for (key, child) in map {
                let path = if prefix.is_empty() {
                    key.clone()
                } else {
                    format!("{prefix}.{key}")
                };
                collect_paths(child, path, out);
            }
        }
        Value::Table(_) => out.push((prefix, "{}".to_string())),
        other => out.push((prefix, other.to_string())),
    }
}
