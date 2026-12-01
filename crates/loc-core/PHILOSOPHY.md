# 設計哲學

這份文件記錄 `loc` 為什麼長成現在的樣子。每一條原則都對應一個具體的技術決定，
而不是抽象的口號。

---

## 1. 不確定的事，用真實工具驗證，不用猜

**原則**：任何「我覺得應該這樣」的假設，都必須用一個可執行的對照實驗證明或推翻。

**怎麼做的**：

- 下載真的 `cloc 2.13`（Perl）與裝真的 `tokei 15.0`，在同一份語料上跑。
- 語料不是玩具檔案，而是 `~/.cargo/registry/src`（5,156 檔、350 萬行）。
- 使用者給了一個 PowerShell 腳本，我逐檔 `comm` 比對，找出 4 個真實 bug。

**結果**：

| 假設 | 驗證結果 |
|---|---|
| 「多行字串不常見，可以忽略」 | ❌ 錯。一個 `b'"'` 讓整個檔案 400 行註解變成程式碼 |
| 「`.gitignore` 就夠了」 | ❌ 錯。真實專案把 worktrees 寫在 `.git/info/exclude`，誤差 2.5 倍 |
| 「Markdown 的 `#` 是註解」 | ❌ 錯。`#` 是標題，整份文件的 `#` 都被爭議性腳本算成註解 |
| 「Python docstring 是程式碼」 | ✅ 對，但 **cloc 不這麼認為**，所以我做成可切換 |

**對應產出**：`CLOC-COMPARISON.md`、`TOKEI-COMPARISON.md`，
以及 `tests/parity.rs` —— 每個測試都記錄「哪個真實專案讓我們發現這個 bug」。

---

## 2. 精確優先於近似，但要把近似做成選項

**原則**：當「正確」與「與主流工具一致」衝突時，預設選正確，並提供開關重現近似行為。

**具體案例**：

```rust
let s = "line one
// 這不是註解，是字串內容
line three";
```

- **cloc**：逐行掃描，把 `//` 開頭的行算註解（近似）。
- **loc 預設**：追蹤跨行字串，算程式碼（正確）。
- **`loc --cloc-compat`**：每行重置狀態，重現 cloc 的行為。

**為什麼不直接跟 cloc 一樣？**
因為錯的數字會誤導人。一個 400 行的檔案報成「69 行註解」而實際只有 6 行，
會讓人以為這個專案註解寫得很勤。

**為什麼還是要做 `--cloc-compat`？**
因為有人需要對帳。跟主管說「我的工具比較準」不如說「用這個開關，數字跟 cloc 完全一致」。

---

## 3. 每個數字都要能解釋

**原則**：工具說「323 個檔案」時，使用者必須能問「那 32 個去哪了」並得到答案。

**怎麼做的**：

```bash
$ loc --git          # 355 個 git 檔案 → 算 323 個
$ loc -v             # 逐一列出每個被跳過的檔案與原因
```

每一個被排除的檔案都有分類理由：

| 排除項 | 數量 | 理由 |
|---|---:|---|
| `*.png` / `*.svg` | 19 | 二進位資產 |
| 空 `__init__.py` | 7 | 零行（`--count-empty` 可保留） |
| `.gitkeep` | 2 | 空佔位檔 |
| `.gitignore` 等 | 3 | VCS 中介檔 |
| `acl` | 1 | 無可辨識語法 |

**反面教材**：直接靜默跳過所有「不認得的副檔名」很簡單，但使用者會永遠不知道
少了什麼。所以 `-v` 會印出**每一個**被跳過的檔案。

---

## 4. 資料，不是程式碼

**原則**：新增一種語言應該是「加一筆資料」，不是「加一段邏輯」。

**怎麼做的**：

```rust
// language.rs —— 加語言只要加這個
Language {
    name: "Kotlin",
    extensions: &["kt", "kts"],
    line_comments: &["//"],
    block_comments: &[("/*", "*/")],
    nested_blocks: true,          // Kotlin 的區塊註解可嵌套
    quotes: b"\"'",
    triple_quotes: &[("\"\"\"", "\"\"\"")],
    raw_strings: false,
    docstrings_are_comments: false,
},
```

掃描器（`scanner.rs`）從頭到尾沒有出現任何語言名稱。它只讀這張表。

**驗證**：`scanner.rs` 從第一版到現在（修了 7 個 bug）**沒有為任何特定語言加過分支**。
所有差異都用表裡的欄位表達。

**這條原則的邊界**：有些語言的規則真的無法用純資料表達（例如 Rust 的
`b'x'` 前綴、`r#"…"#` raw string）。這些放進 `raw_strings: bool` 這種**能力旗標**，
而不是 `if language == Rust`。

---

## 5. 庫與 CLI 分離，且 CLI 必須薄

**原則**：所有邏輯在 library，binary 只做「解析參數 → 呼叫 → 印出」。

**規模證據**：

| 元件 | 行數 | 內容 |
|---|---:|---|
| `loc-core`（library） | ~1,900 | 偵測、掃描、周遊、格式化 |
| `loc-cli`（binary） | ~450 | clap 參數 + 印表 |

**為什麼重要**：
同一個 library 可以被 TUI、LSP、GitHub Action、Web UI 重用。
CLI 只是第一個消費者。

**怎麼檢查有沒有破功**：如果 `loc-cli` 開始出現「判斷這行是不是註解」的邏輯，
就是警訊。它不應該知道任何語言文法。

---

## 6. 平行化不能改變輸出

**原則**：效能是手段，正確性是底線。加執行緒不能讓報告變成不可重現的。

**怎麼做的**：

```rust
// 每個結果帶著它在佇列中的索引
type Analysed = (usize, Result<Option<FileStat>, Skipped>);

// 合併前按索引排序
merged.sort_by_key(|(index, _)| *index);
```

所以無論哪個執行緒先完成，輸出順序永遠相同。

**驗證**：`tests/parallel.rs` 有兩個測試釘住這件事：

```rust
fn parallel_run_is_deterministic_across_repeats()  // 跑 5 次，順序必須完全相同
fn parallel_totals_match_sequential_totals()
```

**為什麼這麼在意**：報告會被放進 CI 做 diff。如果檔案順序每次不同，
diff 會充滿雜訊，這個功能就廢了。

---

## 7. 錯誤要能被分類，不能只是一個字串

**原則**：library 回傳 `Result<T, Error>` 且 `Error` 是 enum；binary 用 `anyhow` 加 context。

```rust
pub enum Error {
    Io { path: PathBuf, source: std::io::Error },
    Parse { format: Format, origin: String, source: Box<dyn Error> },
    UnknownFormat { path: PathBuf },
    NotATable { origin: String },
    // ...
}
```

**實際效果**：

```
Error: loading /nope/missing.toml
Caused by:
    0: failed to read config file `/nope/missing.toml`: No such file or directory
    1: No such file or directory (os error 2)
```

使用者看得到「哪一層、哪個檔案、什麼原因」。

**邊界**：不是每個錯誤都值得做成 variant。`loc` 對「讀不到檔案」的處理是
**收集到 `Report::skipped` 而不是中斷** —— 因為掃描一個 repo 時，
一個壞檔不該讓整個掃描失敗。

---

## 8. 依賴是最貴的成本

**原則**：能自己寫 200 行解決的，不加一個 crate。

**目前的依賴**（`loc-core` 只有 3 個）：

| crate | 用途 | 為什麼不能省 |
|---|---|---|
| `serde` | 序列化 derive | 生態標準，自己寫會很痛 |
| `serde_json` | JSON 輸出 | 同上 |
| `thiserror` | 錯誤 derive | 省掉大量樣板 |

**刻意不用的**：

| 想做的事 | 常見 crate | loc 的做法 |
|---|---|---|
| `.gitignore` 比對 | `ignore`（ripgrep 的） | 自己寫 350 行（`gitignore.rs`） |
| 多執行緒 | `rayon` | `std::thread::scope` + `AtomicUsize` |
| 目錄走訪 | `walkdir` | `std::fs::read_dir` 遞迴 |
| CLI 輸出格式 | `tabled`、`comfy-table` | `format!` 手動對齊 |

**理由**：
1. `ignore` crate 的行為不透明，遇到差異時無法調整（例如 `.git/info/exclude` 的載入時機）。
2. `rayon` 對這個工作負載（粗粒度任務）是過度設計。
3. 依賴越少，編譯越快、審計越容易、供應鏈風險越低。

**代價**：多寫了約 800 行。但這 800 行是可測試、可解釋的。

---

## 9. 測試要記錄「為什麼」，不只是「是什麼」

**原則**：測試名稱應該說明它防止哪個 bug 回來。

**對照**：

```rust
// ❌ 只說「是什麼」
#[test]
fn test_gitignore() { ... }

// ✅ 說「防止什麼」
#[test]
fn git_info_exclude_is_honoured() { ... }

#[test]
fn git_cannot_reinclude_inside_an_ignored_directory() { ... }

#[test]
fn markdown_headings_are_not_comments() { ... }

#[test]
fn empty_files_are_excluded_like_git_scripts_should() { ... }
```

**為什麼這樣命名**：半年後有人想「簡化」這段程式碼時，測試名稱會告訴他
「這行是為了一個真實專案的問題才存在的」。

**測試套件的分工**：

| 檔案 | 目的 |
|---|---|
| `tests/regression.rs` | 掃描器語意（torture file、巢狀、raw string） |
| `tests/parity.rs` | **真實專案讓我們發現的 bug**，每個測試名就是 bug 描述 |
| `tests/parallel.rs` | 平行化不改變輸出 |

---

## 10. 誠實記錄缺陷

**原則**：文件要寫「我哪裡不準」，不是只寫「我很棒」。

**README 有一節「Documented trade-offs」**：

1. Python docstring 算程式碼（cloc 算註解）
2. `*/` 單獨一行算註解
3. 只計 UTF-8 檔案
4. Markdown `#` 是標題
5. **沒有 `--diff`**（明確列出缺口）

**為什麼**：
使用者踩到坑時，發現「文件早就寫了」比「文件說它支援，結果不準」傷害小得多。
而且，**知道自己的工具哪裡不準，比假裝全部準確更有價值**。

---

## 這些原則的來源

沒有一條是憑空想的。全部來自實際碰撞：

| 原則 | 來自什麼事件 |
|---|---|
| 用真實工具驗證 | 使用者拿 PowerShell 腳本來對帳，發現差 2.5 倍 |
| 精確優先 | 一個 `b'"'` 吃掉 400 行註解 |
| 每個數字可解釋 | 使用者問「為什麼檔案數不一樣」 |
| 資料不是程式碼 | 加第 20 種語言時發現 `if language ==` 已經失控 |
| 庫與 CLI 分離 | 想加 TUI 時發現邏輯綁在 `main.rs` |
| 平行化不改輸出 | 報告要進 CI diff |
| 依賴是成本 | `.git/info/exclude` 用 `ignore` crate 做不到 |
| 誠實記錄缺陷 | 使用者第一次用就踩到 Markdown 的坑 |

---

## 一句話總結

> **在不確定時做實驗，在衝突時選正確，在正確與相容之間提供開關，
> 並且把每一個選擇的理由寫下來 —— 包括做錯的那些。**

---

## 這些原則是可驗證的

哲學如果只是宣言，就沒有約束力。以下每條都可以用一行指令檢查：

### 原則 4「資料，不是程式碼」

```bash
$ grep -cE '"(Rust|Python|Go|Markdown)"' crates/loc-core/src/scanner.rs
0
```

掃描器裡沒有任何語言名稱。若某天有人加了 `if lang.name == "Rust"`，這個數字就會變成 1。

### 原則 5「CLI 必須薄」

```bash
$ loc crates/loc-core/src -q     # library
7 files, 3289 lines total (2472 code, ...)
$ loc crates/loc-cli/src -q      # binary
1 files, 548 lines total (427 code, ...)
```

比例 15%。若超過 30%，代表邏輯漏到 binary 了。

### 原則 6「平行化不能改變輸出」

```bash
$ cargo test -p loc-core --test parallel
parallel_run_is_deterministic_across_repeats ... ok
parallel_totals_match_sequential_totals ... ok
```

### 原則 8「依賴是最貴的成本」

```bash
$ cargo tree -p loc-core --depth 1
├── serde v1.0.229
├── serde_json v1.0.154
└── thiserror v2.0.21
```

三個。這是硬上限。

### 原則 9「測試要記錄為什麼」

```bash
$ grep -h '^fn ' crates/loc-core/tests/parity.rs | grep -v 'fn tempdir\|fn write\|fn init_repo\|fn git_available'
fn git_info_exclude_is_honoured() {
fn git_ls_files_mode_matches_git_exactly() {
fn git_ls_files_counts_match_the_git_script_result() {
fn empty_files_are_excluded_like_git_scripts_should() {
fn markdown_headings_are_not_comments() {
fn extensionless_files_are_detected_from_content() {
fn config_and_plaintext_are_no_longer_silently_ignored() {
```

每個名稱都是一個已經修掉的 bug。

### 原則 10「誠實記錄缺陷」

```bash
$ grep -A8 'Documented trade-offs' crates/loc-core/README.md
```

七條已知限制，包含「還沒有 `--diff`」。

