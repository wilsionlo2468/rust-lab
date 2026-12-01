# rust-lab

[English](README.md) · [繁體中文](README.zh-TW.md) · **简体中文**

两个用 Rust 编写的命令行工具，各自以 **可复用的库 + 薄 CLI** 的形式提供：

| 工具 | 功能 | 库 | 可执行文件 |
|---|---|---|---|
| **`loc`** | 统计空行 / 注释 / 代码行数，按语言分组 | [`crates/loc-core`](crates/loc-core) | [`crates/loc-cli`](crates/loc-cli) |
| **`lcfg`** | 解析分层配置，显示哪一层生效 | [`crates/layered-config`](crates/layered-config) | [`crates/layered-config-cli`](crates/layered-config-cli) |

`loc` 已对照真实的 `cloc 2.13`（一致度 97%）与 `tokei 15.0`（差距 8%，已完整解释）。
详见[对照文档](#对照文档)。

---

## 环境要求

| 项目 | 版本 | 说明 |
|---|---|---|
| Rust | **1.75+** | 建议用 `rustup` 安装（会一并装好 `cargo`） |
| C 链接器 | 任意 | `build-essential` / Xcode CLI Tools / MSVC Build Tools |
| Git | 可选 | 仅 `loc --git` 与克隆本仓库时需要 |

运行时**没有任何依赖**，生成的二进制是自包含的。

## 依赖

`loc-core` 刻意只依赖 **三个** crate：

```bash
$ cargo tree -p loc-core --depth 1
loc-core v0.1.0
├── serde v1.0.229
├── serde_json v1.0.154
└── thiserror v2.0.21
```

| Crate | 用途 | 为什么不自己写 |
|---|---|---|
| `serde` | JSON 输出、derive | 生态标准 |
| `serde_json` | JSON 序列化 | 同上 |
| `thiserror` | 错误 enum | 省掉大量样板代码 |

其余功能刻意自行实现：

| 工作 | 常见做法 | 本项目 |
|---|---|---|
| `.gitignore` 匹配 | `ignore`（ripgrep 用的） | `src/gitignore.rs`，约 350 行 |
| 线程池 | `rayon` | `std::thread::scope` + `AtomicUsize` |
| 目录遍历 | `walkdir` | `std::fs::read_dir` |
| 表格输出 | `tabled` | `format!` 手动对齐 |

可执行文件另外依赖 `clap` 与 `anyhow`；`layered-config` 另外依赖 `toml`。

## 从源码构建

```bash
git clone https://github.com/wilsionlo2468/rust-lab.git
cd rust-lab

cargo build --release --locked
```

可执行文件在 `target/release/`：

```bash
./target/release/loc --version   # loc 0.1.0
./target/release/lcfg --version  # lcfg 0.1.0
```

首次构建约 30–60 秒（需编译依赖），之后重建只需几秒。

其他构建方式：

```bash
cargo build --release --locked -p loc-cli   # 只构建计数器
cargo build                                 # debug 版，编译更快
cargo build --release --target x86_64-unknown-linux-musl   # 静态链接，Alpine 用
```

## 安装

```bash
./install.sh                # → ~/.local/bin（无需 sudo）
./install.sh --cargo        # → ~/.cargo/bin
./install.sh --prefix DIR   # → DIR/bin
./install.sh --uninstall    # 卸载
```

脚本会检查工具链、用 `--locked` 构建、实际运行两个可执行文件确认可用，
并在目标目录不在 `PATH` 时提示你该加哪一行。

不用脚本：

```bash
cargo install --path crates/loc-cli --locked
cargo install --path crates/layered-config-cli --locked
```

**尚未发布到 crates.io**，所以 `cargo install loc-cli` 会失败。
各平台细节（WSL / macOS / Windows）与疑难排解见 **[INSTALL.md](INSTALL.md)**。

## 使用方式 — `loc`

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

`|- Markdown` 那一行是 Rust 的 `///` 文档注释，仿照 `tokei` 当作子语言呈现。
它是「已计入上方行数」的**视图**，不会重复累加。

```bash
loc                          # 当前目录
loc src crates               # 多个根目录
loc --git                    # 精确等于 git ls-files 的文件清单
loc --by-file                # 逐文件明细
loc -f json|tsv|csv|markdown # 输出格式
loc -s comment               # 按注释行数排序
loc --include-ext rs,py      # 只统计这些扩展名
loc --exclude-dir vendor     # 额外排除的目录
loc --count-empty            # 包含 0 行的文件
loc --cloc-compat            # 逐行扫描，数字与 cloc 完全一致
loc -q                       # 一行摘要
loc --check 10000            # CI 用：超过 10000 行就以 exit 2 结束
loc --modified-within 7      # 只统计最近 7 天修改的文件
loc --force-language rust    # 未知扩展名当作 Rust
loc --list-languages         # 列出支持的 38 种语言
loc -v                       # 列出每个被跳过的文件与原因
```

### 三种 Git 处理模式，各有明确契约

| 参数 | 文件集合 | 适用场景 |
|---|---|---|
| （默认） | 文件系统遍历 + `.gitignore` + `.git/info/exclude` + 全局 ignore | 日常使用 |
| `--git` | 精确等于 `git ls-files -c -o --exclude-standard` | 必须与 `git status` 一致 |
| `--no-gitignore` | 遍历但不套用忽略文件 | 想统计 vendored 代码 |

读取 `.git/info/exclude` 很重要：某个真实项目把 `.worktrees/` 写在那里，
忽略这个文件会让统计结果**放大 2.5 倍**。这已成为回归测试。

### 为什么扫描器不是正则表达式

```rust
let url = "https://example.com";   // 字符串里的 `//` 不是注释
let c = '"';                       // 字符字面量里的引号
/* /* 嵌套 */ 仍是注释 */           // Rust 块注释可嵌套
r#"raw "string" with #"#           // raw string 的引号数量
let s = "跨行
// 字符串";                         // 字符串可以跨行
```

回归测试同时断言「正确答案」与「用行首比对会得到的错误答案」（5 而非 7），
把差距写成测试，而不是口头宣称。

## 使用方式 — `lcfg`

```rust
let cfg: AppConfig = Loader::new()
    .defaults(&AppConfig::default())?
    .optional_file("app.toml")?
    .env("APP_")?
    .process_args()?
    .load()?;
```

| 层级 | 示例 | 构造方法 |
|---|---|---|
| 默认值 | Rust struct | `.defaults(&cfg)` |
| 文件 | `app.toml`、`prod.json` | `.file()`、`.optional_file()` |
| 环境变量 | `APP_SERVER_PORT=8080` | `.env("APP_")` |
| 命令行参数 | `--server.port=8080` | `.args_layer()`、`.process_args()` |

合并规则：table 递归合并、标量后覆盖前、`null` 删除键。
所有来源会先规范化成同一棵 `Value` 树再反序列化，
所以类型错误只会回报**一次**，且是针对合并后的结果。

```bash
lcfg -c examples/app.toml --no-env
lcfg -c examples/app.toml -c examples/prod.json --layers
lcfg --set debug=true --flatten
```

## 对照文档

`loc` 的数字都是实测，不是宣称：

| 文档 | 内容 |
|---|---|
| [CLOC-COMPARISON.md](crates/loc-core/CLOC-COMPARISON.md) | 与 cloc 一致度 97%；逐文件差异分析；借此找到 7 个真实 bug |
| [TOKEI-COMPARISON.md](crates/loc-core/TOKEI-COMPARISON.md) | 与 tokei 的 8% 差距，以及为何那是设计选择 |

5,156 个文件 / 350 万行的速度：

| 工具 | 时间 | 依赖数 |
|---|---:|---:|
| tokei 15.0 | 0.14 s | ~40 |
| **loc** | **0.17 s** | **3** |
| cloc 2.13 | 12.5 s | Perl 标准库 |

## 设计哲学

十条原则，每条都绑定产生它的具体 bug 或测量结果：
**[crates/loc-core/PHILOSOPHY.md](crates/loc-core/PHILOSOPHY.md)**

一句话版本：

> 不确定时做实验，不要猜。冲突时选正确，但为兼容性留一个开关。
> 并且把自己哪里做错了写下来。

## 开发

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace        # 105 个测试
cargo doc --workspace --no-deps --open
```

三套测试各有目的：

- `crates/loc-core/tests/regression.rs` — 扫描器语义（torture file、嵌套、raw string）
- `crates/loc-core/tests/parity.rs` — **真实项目让我们发现的 bug**
- `crates/loc-core/tests/parallel.rs` — 并行化输出的顺序必须固定

## 项目结构

```
crates/
├── loc-core/                # 库：检测、扫描、遍历、格式化
├── loc-cli/                 # 可执行文件 `loc`
├── layered-config/          # 库：分层配置
└── layered-config-cli/      # 可执行文件 `lcfg`
```

| | 库（代码行数） | 可执行文件（代码行数） | 比例 |
|---|---:|---:|---:|
| loc | 2,472 | 427 | 15% |
| layered-config | 748 | 102 | 12% |

若任一可执行文件开始出现语言或配置专属的逻辑，代表这个分层被破坏了。

## 许可证

双许可，可任选其一：

- Apache License, Version 2.0（[LICENSE-APACHE](LICENSE-APACHE)）
- MIT License（[LICENSE-MIT](LICENSE-MIT)）

除非你明确声明，否则任何刻意提交以纳入本项目的贡献，
都将依上述条款双许可，不附加其他条件。
