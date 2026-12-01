# loc — count lines of code

A `cloc`/`tokei`-style counter, split into a reusable library and a thin CLI.
Verified to agree with `git ls-files` on a real multi-service repository.

```
$ loc
Language              Files      Blank    Comment       Code       %
--------------------------------------------------------------------
Markdown                102       6537          0      27049   43.6%
Python                  103       3656       1304      17758   28.6%
TypeScript               62        848        669      10831   17.4%
JSON                      3          0          0       4549    7.3%
--------------------------------------------------------------------
Total                   323      11252       2666      62075
1 .gitignore file(s) applied
```

## Git integration — three ways, each with a clear contract

| Flag | File set | When to use |
|---|---|---|
| *(default)* | filesystem walk + `.gitignore` + `.git/info/exclude` + global ignore | normal use |
| `--git` | exactly `git ls-files -c -o --exclude-standard` | must match `git status` bit for bit |
| `--no-gitignore` | filesystem walk, ignore files disabled | count vendored or generated code |

All three ignore files git actually uses are read:

| Origin | Path | Priority |
|---|---|---|
| per-directory | `.gitignore` | highest (deepest wins) |
| repository | `.git/info/exclude` | middle |
| global | `$XDG_CONFIG_HOME/git/ignore`, or `LOC_GLOBAL_IGNORE` | lowest |

`.git/info/exclude` matters more than it looks: a real project kept its
`.worktrees/` there rather than in `.gitignore`, so ignoring that file made the
counts **2.5× too large** by counting every worktree twice. That case is now a
regression test.

Implementing git's semantics rather than wrapping a glob library is deliberate:

| Rule | Example | Behaviour |
|---|---|---|
| bare name | `target` | matches at **any** depth |
| anchored | `/build`, `src/gen` | only relative to the ignore file's directory |
| directory only | `cache/` | never matches files |
| negation | `!keep.log` | re-includes; last matching rule wins |
| double star | `a/**/b` | crosses directories (`*` and `?` do not) |
| classes | `file[0-9].txt`, `[!x]` | ranges and negation |
| nesting | `src/.gitignore` | deeper file overrides shallower |
| ignored dirs | `ignored/` + `!ignored/k.rs` | `k.rs` stays ignored, like git |

## Verified against a real repository

The project this was tested on has 355 git-visible files. `loc --git` counts 323
of them; the 32 it skips are all intentional and individually explained:

| Skipped | Count | Why |
|---|---|---|
| `*.png`, `*.svg` | 19 | binary assets |
| empty `__init__.py` | 7 | zero lines (cloc drops these too; `--count-empty` keeps them) |
| `.gitkeep` | 2 | empty placeholders |
| `.gitignore`, `.gitattributes`, `.dockerignore` | 3 | VCS metadata, not source |
| `deploy/mqtt-auth/acl` | 1 | no recognised syntax |

Crucially, `comm -13` shows **loc counts nothing git does not list** — there is
no over-counting.

## Why the scanner is not a regex

Naive counters match line prefixes. These lines break that approach:

```rust
let url = "https://example.com";   // `//` in a string is not a comment
let c = '"';                       // a quote inside a char literal
/* /* nested */ still comment */   // Rust block comments nest
r#"raw "string" with #"#           // raw strings with quote runs
```

A regression test asserts the exact counts of a hand-verified torture file **and**
what a naive prefix counter reports for it (5 instead of 7 comment lines).

## Install

```bash
git clone <this repo> rust-lab && cd rust-lab
./install.sh              # → ~/.local/bin/loc
loc --version
```

Requires Rust 1.75+. Per-platform notes (WSL, macOS, native Windows, Alpine) and
troubleshooting are in [`../../INSTALL.md`](../../INSTALL.md).

Without the script:

```bash
cargo install --path crates/loc-cli --locked
```

Not on crates.io yet, so `cargo install loc-cli` will fail.

## Usage

```bash
loc                          # current directory
loc src crates               # multiple roots
loc --git                    # exactly the files git sees
loc --by-file                # per-file rows
loc -f json|tsv|csv|markdown # output format
loc -s comment               # sort by comment lines
loc --include-ext rs,py      # only these extensions
loc --exclude-dir vendor     # extra directory name to skip
loc --count-empty            # include zero-line files
loc --cloc-compat            # scan per line, matching cloc exactly
loc -q                       # one-line summary
loc --check 10000            # exit 2 if code lines exceed 10000 (CI gate)
loc --modified-within 7      # only files changed this week
loc --force-language rust    # count unknown extensions as Rust
loc --list-languages         # all supported languages
loc -v                       # list every skipped file and why
```

Full flag list: `loc -h` / `loc --help`.

### Documentation as a child language

Rust's `///` and `//!` comments are Markdown documents. Following tokei, they are
reported as a child row — **a view of lines already counted**, never an addition:

```
Rust                   10      395        575       2987   83.2%
Markdown                4      219          0        586   16.3%
TOML                    1        3          0         17    0.5%
 |- Markdown           10        0        392         29
```

Code fences inside doc comments are counted as code, blank doc lines (`//!`) as
comments. Verified identical to `tokei` on the same input.

### Exit codes

| Code | Meaning |
|---|---|
| 0 | success (also for a closed pipe, e.g. `loc \| head`) |
| 1 | error (bad argument, unreadable root) |
| 2 | `--check N` failed |

## Measured behaviour

| Property | Value |
|---|---|
| Languages | 38 |
| Speed | 350 万行 / 5,156 檔 in **0.17 s** (multi-threaded) |
| Tests | 105 |
| Dependencies | 3 (`serde`, `serde_json`, `thiserror`) |
| Binaries skipped | NUL byte in first 8 KiB |
| Invalid UTF-8 | skipped with a reason, not counted as garbage |
| Default excludes | `target`, `node_modules`, `.git`, `dist`, `build`… (`-a` disables) |

Speed vs. the alternatives on the same corpus:

| Tool | Time | Notes |
|---|---|---|
| tokei 15.0 | 0.14 s | multi-threaded |
| **loc** | **0.17 s** | multi-threaded, 3 dependencies |
| cloc 2.13 | 12.5 s | Perl, single-threaded |

## Documented trade-offs

1. **Python docstrings count as comments**, matching cloc. They are runtime values
   (FastAPI reads them), so this is the one place where "correct" loses to
   "comparable".
2. **`*/` on its own line counts as a comment**, not blank.
3. **Only UTF-8 files are counted.** Latin-1 trees are skipped with a reason.
4. **Markdown `#` is a heading, not a comment.** A shell-oriented script will
   disagree, and it is wrong: only `<!-- -->` is a Markdown comment.
5. **Multi-line strings are tracked**, so a `//` inside a string stays code. cloc
   disagrees; `--cloc-compat` reproduces its behaviour.
6. **`.git/info/exclude` and the global ignore are read**; `core.excludesFile`
   is honoured via `LOC_GLOBAL_IGNORE`, not by parsing git config.
7. **No `--diff` yet.** The one obvious missing feature.

## Design philosophy

See [`PHILOSOPHY.md`](PHILOSOPHY.md) — ten principles, each tied to the specific
bug or measurement that produced it.

Short version: *verify with real tools instead of guessing, prefer correctness
over compatibility but ship a switch for both, and document the places this tool
is wrong.*

## Architecture

```
crates/
├── loc-core/          # reusable: no clap, no output policy
│   ├── language.rs    # 38 languages as data, not code
│   ├── scanner.rs     # the line state machine (no language names inside)
│   ├── gitignore.rs   # git's ignore semantics, dependency-free
│   ├── embed.rs       # doc-comment Markdown extraction (tokei-style)
│   ├── walker.rs      # traversal, ignore stack, git ls-files, threading
│   └── format.rs      # table / json / tsv / csv / markdown
└── loc-cli/           # thin: clap args → Options → print (~430 lines code)
```

Adding a language is one entry in `LANGUAGES`. The scanner has never needed a
language-specific branch — every difference is expressed as a field.

## Verification

```bash
cargo test --workspace        # 105 tests
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all --check
```

Three test suites exist on purpose:

- `tests/regression.rs` — scanner semantics (torture file, nesting, raw strings).
- `tests/parity.rs` — cases found because a **real repository disagreed**:
  `.git/info/exclude`, empty files, Markdown headings, extensionless files, and
  `git ls-files` parity. Each test name states the bug it prevents.
- `tests/parallel.rs` — parallel output must stay byte-identical across runs.

## Comparison documents

- [`CLOC-COMPARISON.md`](CLOC-COMPARISON.md) — 97% agreement, per-file analysis.
- [`TOKEI-COMPARISON.md`](TOKEI-COMPARISON.md) — the 8% gap, explained.

