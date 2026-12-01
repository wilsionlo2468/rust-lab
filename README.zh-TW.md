# rust-lab

[English](README.md) · **繁體中文** · [简体中文](README.zh-CN.md)

兩個用 Rust 寫的命令列工具，各自以 **可重用的函式庫 + 薄 CLI** 的形式提供：

| 工具 | 功能 | 函式庫 | 執行檔 |
|---|---|---|---|
| **`loc`** | 統計空白 / 註解 / 程式碼行數，依語言分組 | [`crates/loc-core`](crates/loc-core) | [`crates/loc-cli`](crates/loc-cli) |
| **`lcfg`** | 解析分層設定，顯示哪一層生效 | [`crates/layered-config`](crates/layered-config) | [`crates/layered-config-cli`](crates/layered-config-cli) |

`loc` 已對照真正的 `cloc 2.13`（一致度 97%）與 `tokei 15.0`（差距 8%，已完整解釋）。
詳見[對照文件](#對照文件)。

---

## 環境需求

| 項目 | 版本 | 說明 |
|---|---|---|
| Rust | **1.75+** | 建議用 `rustup` 安裝（會一併裝好 `cargo`） |
| C 連結器 | 任意 | `build-essential` / Xcode CLI Tools / MSVC Build Tools |
| Git | 選用 | 只有 `loc --git` 與 clone 本專案時需要 |

執行時**沒有任何依賴**，產生的執行檔是自足的。

## 依賴

`loc-core` 刻意只依賴 **三個** crate：

```bash
$ cargo tree -p loc-core --depth 1
loc-core v0.1.0
├── serde v1.0.229
├── serde_json v1.0.154
└── thiserror v2.0.21
```

| Crate | 用途 | 為何不自己寫 |
|---|---|---|
| `serde` | JSON 輸出、derive | 生態標準 |
| `serde_json` | JSON 序列化 | 同上 |
| `thiserror` | 錯誤 enum | 省掉大量樣板 |

其餘功能刻意自己實作：

| 工作 | 常見做法 | 本專案 |
|---|---|---|
| `.gitignore` 比對 | `ignore`（ripgrep 用的） | `src/gitignore.rs`，約 350 行 |
| 執行緒池 | `rayon` | `std::thread::scope` + `AtomicUsize` |
| 目錄走訪 | `walkdir` | `std::fs::read_dir` |
| 表格輸出 | `tabled` | `format!` 手動對齊 |

執行檔另外依賴 `clap` 與 `anyhow`；`layered-config` 另外依賴 `toml`。

## 從原始碼建置

```bash
git clone https://github.com/wilsionlo2468/rust-lab.git
cd rust-lab

cargo build --release --locked
```

執行檔在 `target/release/`：

```bash
./target/release/loc --version   # loc 0.1.0
./target/release/lcfg --version  # lcfg 0.1.0
```

首次建置約 30–60 秒（需編譯依賴），之後重建只需幾秒。

其他建置方式：

```bash
cargo build --release --locked -p loc-cli   # 只建設計數器
cargo build                                 # debug 版，編譯較快
cargo build --release --target x86_64-unknown-linux-musl   # 靜態連結，Alpine 用
```

## 安裝

```bash
./install.sh                # → ~/.local/bin（不需 sudo）
./install.sh --cargo        # → ~/.cargo/bin
./install.sh --prefix DIR   # → DIR/bin
./install.sh --uninstall    # 移除
```

腳本會檢查工具鏈、用 `--locked` 建置、實際執行兩個執行檔確認可用，
並在目標目錄不在 `PATH` 時提示你該加哪一行。

不想用腳本：

```bash
cargo install --path crates/loc-cli --locked
cargo install --path crates/layered-config-cli --locked
```

**尚未發佈到 crates.io**，所以 `cargo install loc-cli` 會失敗。
各平台細節（WSL / macOS / Windows）與疑難排解見 **[INSTALL.md](INSTALL.md)**。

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

`|- Markdown` 那一列是 Rust 的 `///` 文件註解，仿照 `tokei` 當成子語言呈現。
它是「已被計入上方行數」的**檢視**，不會重複加總。

```bash
loc                          # 目前目錄
loc src crates               # 多個根目錄
loc --git                    # 精確等於 git ls-files 的檔案清單
loc --by-file                # 逐檔明細
loc -f json|tsv|csv|markdown # 輸出格式
loc -s comment               # 依註解行數排序
loc --include-ext rs,py      # 只算這些副檔名
loc --exclude-dir vendor     # 額外排除的目錄
loc --count-empty            # 包含 0 行的檔案
loc --cloc-compat            # 逐行掃描，數字與 cloc 完全一致
loc -q                       # 一行摘要
loc --check 10000            # CI 用：超過 10000 行就以 exit 2 結束
loc --modified-within 7      # 只算最近 7 天修改的檔案
loc --force-language rust    # 未知副檔名當成 Rust
loc --list-languages         # 列出支援的 38 種語言
loc -v                       # 列出每個被跳過的檔案與原因
```

### 三種 Git 處理模式，各有明確契約

| 旗標 | 檔案集合 | 適用時機 |
|---|---|---|
| （預設） | 檔案系統走訪 + `.gitignore` + `.git/info/exclude` + 全域 ignore | 一般使用 |
| `--git` | 精確等於 `git ls-files -c -o --exclude-standard` | 必須與 `git status` 一致 |
| `--no-gitignore` | 走訪但不套用忽略檔 | 想統計 vendored 程式碼 |

讀取 `.git/info/exclude` 很重要：某個真實專案把 `.worktrees/` 寫在那裡，
忽略這個檔案會讓統計結果**放大 2.5 倍**。這已成為回歸測試。

### 為什麼掃描器不是正規表達式

```rust
let url = "https://example.com";   // 字串裡的 `//` 不是註解
let c = '"';                       // 字元字面量裡的引號
/* /* 巢狀 */ 仍是註解 */          // Rust 區塊註解可嵌套
r#"raw "string" with #"#           // raw string 的引號數量
let s = "跨行
// 字串";                          // 字串可以跨行
```

回歸測試同時斷言「正確答案」與「用行首比對會得到的錯誤答案」（5 而非 7），
把差距寫成測試，而不是口頭宣稱。

## 使用方式 — `lcfg`

```rust
let cfg: AppConfig = Loader::new()
    .defaults(&AppConfig::default())?
    .optional_file("app.toml")?
    .env("APP_")?
    .process_args()?
    .load()?;
```

| 層級 | 範例 | 建構子 |
|---|---|---|
| 預設值 | Rust struct | `.defaults(&cfg)` |
| 檔案 | `app.toml`、`prod.json` | `.file()`、`.optional_file()` |
| 環境變數 | `APP_SERVER_PORT=8080` | `.env("APP_")` |
| 命令列參數 | `--server.port=8080` | `.args_layer()`、`.process_args()` |

合併規則：table 遞迴合併、純量後蓋前、`null` 刪除鍵。
所有來源會先正規化成同一棵 `Value` 樹才反序列化，
所以型別錯誤只會回報**一次**，且是針對合併後的結果。

```bash
lcfg -c examples/app.toml --no-env
lcfg -c examples/app.toml -c examples/prod.json --layers
lcfg --set debug=true --flatten
```

## 對照文件

`loc` 的數字都是實測，不是宣稱：

| 文件 | 內容 |
|---|---|
| [CLOC-COMPARISON.md](crates/loc-core/CLOC-COMPARISON.md) | 與 cloc 一致度 97%；逐檔差異分析；藉此找到 7 個真實 bug |
| [TOKEI-COMPARISON.md](crates/loc-core/TOKEI-COMPARISON.md) | 與 tokei 的 8% 差距，以及為何那是設計選擇 |

5,156 個檔案 / 350 萬行的速度：

| 工具 | 時間 | 依賴數 |
|---|---:|---:|
| tokei 15.0 | 0.14 s | ~40 |
| **loc** | **0.17 s** | **3** |
| cloc 2.13 | 12.5 s | Perl 標準庫 |

## 設計哲學

十條原則，每條都綁定產生它的具體 bug 或量測結果：
**[crates/loc-core/PHILOSOPHY.md](crates/loc-core/PHILOSOPHY.md)**

一句話版本：

> 不確定時做實驗，不要猜。衝突時選正確，但為相容性留一個開關。
> 並且把自己哪裡做錯了寫下來。

## 開發

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace        # 105 個測試
cargo doc --workspace --no-deps --open
```

三套測試各有目的：

- `crates/loc-core/tests/regression.rs` — 掃描器語意（torture file、巢狀、raw string）
- `crates/loc-core/tests/parity.rs` — **真實專案讓我們發現的 bug**
- `crates/loc-core/tests/parallel.rs` — 平行化輸出的順序必須固定

## 專案結構

```
crates/
├── loc-core/                # 函式庫：偵測、掃描、走訪、格式化
├── loc-cli/                 # 執行檔 `loc`
├── layered-config/          # 函式庫：分層設定
└── layered-config-cli/      # 執行檔 `lcfg`
```

| | 函式庫（程式碼行數） | 執行檔（程式碼行數） | 比例 |
|---|---:|---:|---:|
| loc | 2,472 | 427 | 15% |
| layered-config | 748 | 102 | 12% |

若任一個執行檔開始出現語言或設定專屬的邏輯，代表這個分層被破壞了。

## 授權

雙授權，可任選其一：

- Apache License, Version 2.0（[LICENSE-APACHE](LICENSE-APACHE)）
- MIT License（[LICENSE-MIT](LICENSE-MIT)）

除非你明確聲明，否則任何刻意提交以納入本專案的貢獻，
都將依上述條款雙授權，不附加其他條件。
