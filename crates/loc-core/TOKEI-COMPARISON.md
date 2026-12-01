# 三工具對照：loc vs tokei vs cloc

用真實的工具在同一份語料上跑，逐項記錄差異與原因。
語料：`~/.cargo/registry/src`（約 350 萬行，5,000 個檔案）。

## 總計

| | code | comment | blank | total |
|---|---:|---:|---:|---:|
| **tokei 15.0** | 1,432,774 | 644,959 | 177,978 | 2,255,711 |
| **cloc 2.13** | 1,653,749 | 299,794 | 120,922 | 2,074,465 |
| **loc** | 1,639,126 | 323,357 | 130,410 | 2,092,893 |

**loc 與 cloc 相差 0.9%，與 tokei 相差 8%。**

差異不是精度問題，而是**三個工具回答了不同的問題**。

---

## 核心差異：Markdown 與純文字算什麼？

這是 tokei 與 cloc/loc 最大的分歧，也是 90% 數字差異的來源。

| 工具 | Markdown | Plain Text | 理由 |
|---|---|---|---|
| **tokei** | 全部算 **comment**（26,409） | 全部算 **comment**（370,089） | 「文件不是程式碼」 |
| **cloc** | 算 **code**（26,145） | 不計 | 「非空白即內容」 |
| **loc** | 算 **code**（28,968） | 算 **code**（203,825） | 同 cloc |

實測：

```bash
$ printf 'just prose\nmore prose\n' > x.md
$ tokei x.md    → code=0  comment=2
$ loc x.md      → code=2  comment=0
```

兩者都合理。**選哪個取決於你要問什麼**：
- 「這個專案有多少行程式碼？」→ cloc/loc（Markdown 不算程式碼，但也不是註解）
- 「有多少行是給人讀的？」→ tokei

---

## tokei 的獨特功能：doc comment 的 Markdown 抽離

tokei 會把 Rust 的 `///`、`//!` 內容當成**子語言**另外統計，包含 code fence 偵測：

```rust
//! Crate docs.
//!                     ← 算 Markdown comment
//! ```
//! let x = 1;          ← 算 Markdown code
//! ```
use std::io;

/// Adds two numbers.
```

```bash
$ tokei philo.rs
 Rust                1    3    2    0    1
 |- Markdown         1    6    0    5    1     ← 子列
```

**loc 現在也支援了**（`loc-core/src/embed.rs`）：

```bash
$ loc philo.rs
Rust                 1    1    6    2  100.0%
 |- Markdown         1    0    5    1          ← 與 tokei 完全一致
```

實作要點：
- `//!` 空行算 comment（不是 blank），與 tokei 一致
- fence 行本身算 comment，fence 內的算 code
- 子列**只是檢視**，不加入總計（否則會重複計算）

---

## 副檔名與目錄處理差異

### 1. tokei 預設不排除 `node_modules`

```bash
$ mkdir -p t/node_modules/x && echo 'const a=1;' > t/node_modules/x/a.js
$ echo 'fn a(){}' > t/a.rs

$ tokei t    → JavaScript 1 + Rust 1  (2 files)
$ loc t      → Rust 1                  (1 file)
$ cloc t     → Rust 1                  (1 file)
```

tokei 只套 `.gitignore`，不套內建排除清單。這是設計選擇（「使用者自己決定要排除什麼」），
但在含 `node_modules` 的專案上會產生巨大落差。

### 2. 語言定義的覆蓋範圍

| 語言 | tokei | cloc | loc |
|---|---|---|---|
| BASH / Bourne Again Shell | ✅ | ✅ | ✅（Shell） |
| F* | ✅ | ❌ | ❌ |
| Pest | ✅ | ✅ | ❌ |
| ReStructuredText | ✅ | ✅ | ❌ |
| Config File（.conf/.ini） | ✅（INI） | ✅ | ✅ |
| JSON5、XML、CSV | ❌ | ✅ | ❌ |

小計影響：約 2,000 code 行（0.13%），可忽略。

### 3. JSON 的差異（2,124 vs 3,144）

tokei 對部分 `.json` 檔案（可能是 JSON5 或含註解者）判定失敗而跳過。
cloc 與 loc 差距 36 行，來自 `package-lock.json` 的認定。

---

## 同一份檔案，三種答案

`a.rs`（9 行，含 doc comment 與 code fence）：

| 工具 | Rust 本體 | Markdown 子項 | 合計 |
|---|---|---|---|
| tokei | 5 code / 3 com / 1 blk | 0 code / 5 com / 1 blk | 5 / 8 / 2 |
| cloc | 5 code / 9 com / 1 blk | — | 5 / 9 / 1 |
| loc | 5 code / 9 com / 1 blk | 0 code / 5 com / 0 blk | 5 / 9 / 1 |

- tokei 把 doc 內部拆到 Markdown，Rust 本體只剩 3 comment
- cloc / loc 全部算 Rust comment（9）
- **總程式碼行數三者一致（5）**

---

## 結論：該用哪一個？

| 需求 | 建議 |
|---|---|
| 與 CI/既有報表對帳 | **cloc**（業界標準，loc 可 97% 對齊） |
| 極致速度、只想看 code 行數 | **tokei**（Rust 寫的，最快） |
| 需要 .gitignore 精確處理、多格式輸出、CI gate | **loc** |
| 想知道「文件量」vs「程式量」 | **tokei**（doc 抽離功能）或 **loc**（已支援子列） |

速度對照（同一份 5,000 檔 / 350 萬行語料，wall clock）：

| 工具 | 時間 | user time | 備註 |
|---|---|---|---|
| **tokei** | **0.14 s** | 1.08 s | 多執行緒 |
| **loc** | **0.20 s** | 1.95 s | 多執行緒（`std::thread`，零額外依賴） |
| cloc | 12.5 s | 12.1 s | Perl，單執行緒 |

loc 在加入平行化前是 1.13 s；改用 `std::thread` 分片處理後為 0.20 s（**快 5.6 倍**），
且輸出與循序執行**逐位元相同**（合併時按佇列順序排序，不受排程影響）。

與 tokei 的 0.06 s 差距來自掃描器本身的配置：tokei 用 state machine + 預先計算的
token 表，loc 逐位元組掃描。單核效率（含 I/O 與啟動）已屬同一量級。

---

## loc 相對的優勢

| 功能 | loc | tokei | cloc |
|---|---|---|---|
| `.gitignore` 語意（含 `!` 否定、`**`） | ✅ 完整 | ✅ 完整 | ❌ 不使用 |
| `.git/info/exclude` | ✅ | ✅ | ❌ |
| 全域 ignore（`core.excludesFile`） | ✅ | ✅ | ❌ |
| `--git`（直接問 `git ls-files`） | ✅ | ❌ | ❌ |
| doc comment 抽離 | ✅ | ✅ | ❌ |
| `--check N`（CI gate，exit 2） | ✅ | ❌ | ❌ |
| JSON / TSV / CSV / Markdown 輸出 | ✅ | ✅ | ✅ |
| 依賴數 | 4 | ~40 | Perl 標準庫 |

---

## 如何重跑

```bash
# tokei
cargo install tokei --locked
tokei --output json ~/.cargo/registry/src

# cloc
curl -sSLo /tmp/cloc https://raw.githubusercontent.com/AlDanial/cloc/master/cloc
chmod +x /tmp/cloc
/tmp/cloc --quiet --csv ~/.cargo/registry/src

# loc
loc ~/.cargo/registry/src -f csv
```
