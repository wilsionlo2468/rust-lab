# rust-lab

**English** · [繁體中文](README.zh-TW.md) · [简体中文](README.zh-CN.md)

Two command-line tools written in Rust, each shipped as a **reusable library plus
a thin CLI**:

| Tool | What it does | Library | Binary |
|---|---|---|---|
| **`loc`** | counts blank / comment / code lines, grouped by language | [`crates/loc-core`](crates/loc-core) | [`crates/loc-cli`](crates/loc-cli) |
| **`lcfg`** | resolves layered configuration and shows which layer won | [`crates/layered-config`](crates/layered-config) | [`crates/layered-config-cli`](crates/layered-config-cli) |

`loc` is verified against the real `cloc 2.13` (97% agreement) and `tokei 15.0`
(8% gap, fully explained). See [comparisons](#comparisons).

---

## Requirements

| Requirement | Version | Notes |
|---|---|---|
| Rust | **1.75+** | `rustup` recommended; `cargo` comes with it |
| C linker | any | `build-essential` / Xcode CLI Tools / MSVC Build Tools |
| Git | optional | only for `loc --git` and for cloning this repo |

There is no runtime dependency. The produced binaries are self-contained.

## Dependencies

`loc-core` deliberately has only **three** crates:

```bash
$ cargo tree -p loc-core --depth 1
loc-core v0.1.0
├── serde v1.0.229
├── serde_json v1.0.154
└── thiserror v2.0.21
```

| Crate | Used for | Why not hand-rolled |
|---|---|---|
| `serde` | JSON output, derives | ecosystem standard |
| `serde_json` | JSON serialisation | same |
| `thiserror` | error enums | removes pages of boilerplate |

Everything else is written in-tree on purpose:

| Task | Commonly a crate | Here |
|---|---|---|
| `.gitignore` matching | `ignore` (ripgrep) | `src/gitignore.rs`, ~350 lines |
| Thread pool | `rayon` | `std::thread::scope` + `AtomicUsize` |
| Directory walk | `walkdir` | `std::fs::read_dir` |
| Table output | `tabled` | `format!` alignment |

The binary adds `clap` and `anyhow`. The `layered-config` library adds `toml`.

## Build from source

```bash
git clone https://github.com/wilsionlo2468/rust-lab.git
cd rust-lab

cargo build --release --locked
```

Binaries land in `target/release/`:

```bash
./target/release/loc --version   # loc 0.1.0
./target/release/lcfg --version  # lcfg 0.1.0
```

First build takes 30–60 seconds (dependencies are compiled). Rebuilds are seconds.

Useful build variants:

```bash
cargo build --release --locked -p loc-cli   # only the line counter
cargo build                                 # debug build, faster to compile
cargo build --release --target x86_64-unknown-linux-musl   # static, for Alpine
```

## Install

```bash
./install.sh                # → ~/.local/bin (no sudo needed)
./install.sh --cargo        # → ~/.cargo/bin
./install.sh --prefix DIR   # → DIR/bin
./install.sh --uninstall    # remove
```

The script checks your toolchain, builds with `--locked`, verifies both binaries
run, and tells you if the target directory is missing from `PATH`.

Without the script:

```bash
cargo install --path crates/loc-cli --locked
cargo install --path crates/layered-config-cli --locked
```

**Not on crates.io yet**, so `cargo install loc-cli` will fail.
Full per-platform guide, including WSL / macOS / Windows specifics and
troubleshooting: **[INSTALL.md](INSTALL.md)**.

## Usage — `loc`

```
$ loc crates/loc-core
Language              Files      Blank    Comment       Code       %
--------------------------------------------------------------------
Rust                     10        395        575       2987   83.2%
Markdown                  4        219          0        586   16.3%
TOML                      1          3          0         17    0.5%
 |- Markdown             10          0        392         29
--------------------------------------------------------------------
Total                    15        617        575       3590
```

The `|- Markdown` row is Rust's `///` documentation, reported as a child
language the way `tokei` does — a **view** of lines already counted, never an
addition.

```bash
loc                          # current directory
loc src crates               # multiple roots
loc --git                    # exactly the files `git ls-files` reports
loc --by-file                # per-file rows
loc -f json|tsv|csv|markdown # output format
loc -s comment               # sort by comment lines
loc --include-ext rs,py      # only these extensions
loc --exclude-dir vendor     # extra directory to skip
loc --count-empty            # include zero-line files
loc --cloc-compat            # scan per line, numbers match cloc exactly
loc -q                       # one-line summary
loc --check 10000            # exit 2 in CI when code lines exceed 10000
loc --modified-within 7      # only files changed this week
loc --force-language rust    # count unknown extensions as Rust
loc --list-languages         # all 38 supported languages
loc -v                       # list every skipped file and why
```

### Three ways to handle Git, each with an explicit contract

| Flag | File set | When to use |
|---|---|---|
| *(default)* | filesystem walk + `.gitignore` + `.git/info/exclude` + global ignore | normal use |
| `--git` | exactly `git ls-files -c -o --exclude-standard` | must match `git status` |
| `--no-gitignore` | walk with ignore files disabled | count vendored code |

Reading `.git/info/exclude` matters: one real project kept its `.worktrees/`
there, so ignoring that file made the count **2.5× too large**. This is now a
regression test.

### Why the scanner is not a regex

```rust
let url = "https://example.com";   // `//` in a string is not a comment
let c = '"';                       // a quote inside a char literal
/* /* nested */ still comment */   // Rust block comments nest
r#"raw "string" with #"#           // raw strings with quote runs
let s = "multi
// line string";                   // strings span lines
```

A regression test asserts both the correct count **and** what a naive prefix
counter would report (5 instead of 7), so the gap is documented, not claimed.

## Usage — `lcfg`

```rust
let cfg: AppConfig = Loader::new()
    .defaults(&AppConfig::default())?
    .optional_file("app.toml")?
    .env("APP_")?
    .process_args()?
    .load()?;
```

| Layer | Example | Builder call |
|---|---|---|
| defaults | typed Rust struct | `.defaults(&cfg)` |
| files | `app.toml`, `prod.json` | `.file()`, `.optional_file()` |
| environment | `APP_SERVER_PORT=8080` | `.env("APP_")` |
| CLI flags | `--server.port=8080` | `.args_layer()`, `.process_args()` |

Merge semantics: tables merge recursively, scalars are replaced, `null` deletes a
key. Every source is normalised into one `Value` tree before deserialising, so a
type error is reported **once**, against the merged result.

```bash
lcfg -c examples/app.toml --no-env
lcfg -c examples/app.toml -c examples/prod.json --layers
lcfg --set debug=true --flatten
```

## Comparisons

The `loc` numbers are measured, not asserted:

| Document | Contents |
|---|---|
| [CLOC-COMPARISON.md](crates/loc-core/CLOC-COMPARISON.md) | 97% agreement with cloc; per-file diff analysis; 7 real bugs found this way |
| [TOKEI-COMPARISON.md](crates/loc-core/TOKEI-COMPARISON.md) | the 8% gap with tokei, and why it is a design choice |

Speed on 5,156 files / 3.5M lines:

| Tool | Time | Dependencies |
|---|---:|---:|
| tokei 15.0 | 0.14 s | ~40 |
| **loc** | **0.17 s** | **3** |
| cloc 2.13 | 12.5 s | Perl core |

## Design principles

Ten principles, each tied to the bug or measurement that produced it:
**[crates/loc-core/PHILOSOPHY.md](crates/loc-core/PHILOSOPHY.md)**

The short version:

> Verify with real tools instead of guessing. Prefer correctness over
> compatibility, but ship a switch for both. Document the places this code is
> wrong.

## Development

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace        # 105 tests
cargo doc --workspace --no-deps --open
```

Three test suites, each with a purpose:

- `crates/loc-core/tests/regression.rs` — scanner semantics (torture file, nesting, raw strings)
- `crates/loc-core/tests/parity.rs` — cases found because a **real repository disagreed**
- `crates/loc-core/tests/parallel.rs` — parallel output must stay byte-identical

## Project layout

```
crates/
├── loc-core/                # library: detection, scanning, traversal, formatting
├── loc-cli/                 # binary `loc`
├── layered-config/          # library: layered configuration
└── layered-config-cli/      # binary `lcfg`
```

| | library (code lines) | binary (code lines) | ratio |
|---|---:|---:|---:|
| loc | 2,472 | 427 | 15% |
| layered-config | 748 | 102 | 12% |

If either binary starts containing language- or config-specific logic, the split
has broken.

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted
for inclusion in this project shall be dual-licensed as above, without any
additional terms or conditions.
