# 安裝

[English](README.md) · **繁體中文** · [简体中文](README.zh-CN.md)

`loc`（行程式碼計數器）與 `lcfg`（設定檢視器）兩個命令列工具。

> **目前狀態**：這兩個 crate **尚未發佈到 crates.io**，所以 `cargo install loc`
> 還不能用。請用下面的「從原始碼安裝」，大約需要 1 分鐘。

---

## 先決條件：Rust

需要 Rust **1.75 或更新版本**（內含 `cargo`）。

### Linux / macOS / WSL

```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
source "$HOME/.cargo/env"
```

安裝程式會問你要不要用預設值，一路按 Enter 即可。

### Windows（原生 PowerShell）

從 <https://rustup.rs/> 下載 `rustup-init.exe` 執行。過程中會要求安裝
**Visual Studio C++ Build Tools**，這是連結器，必須安裝。

裝完後**開一個新的 PowerShell 視窗**，確認：

```powershell
cargo --version
```

### 確認版本

```bash
cargo --version   # cargo 1.75.0 以上即可
rustc --version
```

如果版本太舊：

```bash
rustup update stable
```

---

## 方法 1：一鍵安裝腳本（推薦）

```bash
git clone <這個 repo 的網址> rust-lab
cd rust-lab
./install.sh
```

腳本會：

1. 檢查 `cargo` 是否存在、版本是否足夠
2. 用 `--locked` 以 release 模式編譯
3. 安裝 `loc` 與 `lcfg` 到 `~/.local/bin`
4. 實際執行一次確認能跑
5. 如果目標目錄不在 `PATH`，告訴你該加哪一行

常用選項：

```bash
./install.sh --help              # 看說明
./install.sh --cargo             # 改裝到 ~/.cargo/bin
./install.sh --prefix /opt/tools # 裝到 /opt/tools/bin
./install.sh --uninstall         # 移除
```

> **為什麼預設是 `~/.local/bin`？**
> 這個目錄在大多數 Linux 發行版已經在 `PATH` 裡，而且**不需要 sudo**。
> 用 `--cargo` 的話要確認 `~/.cargo/bin` 在 `PATH` 中。

---

## 方法 2：手動用 cargo（不執行腳本）

```bash
git clone <這個 repo 的網址> rust-lab
cd rust-lab

# 裝到 ~/.cargo/bin
cargo install --path crates/loc-cli --locked
cargo install --path crates/layered-config-cli --locked
```

或指定目錄：

```bash
cargo install --path crates/loc-cli --locked --root ~/.local
```

確認 `~/.cargo/bin`（或你指定的 `bin`）在 `PATH` 裡：

```bash
echo "$PATH" | tr ':' '\n' | grep -E 'cargo/bin|local/bin'
```

沒有輸出的話，把這行加進 `~/.bashrc` 或 `~/.zshrc`：

```bash
export PATH="$HOME/.local/bin:$PATH"
```

然後開新終端機，或執行 `source ~/.bashrc`。

---

## 方法 3：只編譯不安裝

想先試試看、不想裝進系統：

```bash
cargo build --release --locked
./target/release/loc --version
./target/release/loc .
```

產生的二進位檔是**單一靜態執行檔**（Linux 上約 1.8 MB），可以直接複製到任何地方。

---

## 驗證安裝

```bash
$ loc --version
loc 0.1.0

$ loc .
Language              Files      Blank    Comment       Code       %
--------------------------------------------------------------------
Rust                     10        395        575       2987   83.2%
--------------------------------------------------------------------
Total                    10        395        575       2987

$ lcfg --version
lcfg 0.1.0
```

---

## 平台注意事項

### WSL（Windows Subsystem for Linux）

在 WSL 裡編譯與執行都正常。掃描 Windows 磁碟上的專案時路徑是 `/mnt/c/...`：

```bash
loc /mnt/c/Users/你的名字/Dev/專案
```

效能比原生 Windows 好，但比純 Linux 檔案系統慢（`/mnt/c` 的 I/O 較慢）。
若要頻繁掃描，建議把專案放在 WSL 的家目錄（`~/projects`）。

### macOS

Apple Silicon（M1/M2/M3）與 Intel 都支援，`cargo install` 會自動選對目標。
若出現 `xcrun: error`，先裝 Xcode Command Line Tools：

```bash
xcode-select --install
```

### Windows 原生

```powershell
cargo install --path crates/loc-cli --locked
loc --version
```

預設裝到 `%USERPROFILE%\.cargo\bin`，rustup 通常已把它加進 `PATH`。
若找不到指令，開新的 PowerShell 視窗再試。

> Windows 上 `loc` 與 PowerShell 內建的 `Get-ChildItem` 別名沒有衝突，
> 但如果你有別的 `loc` 指令，可用 `Get-Command loc` 確認實際執行的是哪一個。

### Alpine / musl

需要 musl 目標：

```bash
rustup target add x86_64-unknown-linux-musl
cargo install --path crates/loc-cli --locked --target x86_64-unknown-linux-musl
```

---

## 解除安裝

```bash
./install.sh --uninstall
```

或手動：

```bash
rm -f ~/.local/bin/loc ~/.local/bin/lcfg
# 如果是用 --cargo 裝的：
rm -f ~/.cargo/bin/loc ~/.cargo/bin/lcfg
```

`cargo install` 裝的也可以用 cargo 移除：

```bash
cargo uninstall loc-cli
cargo uninstall layered-config-cli
```

---

## 疑難排解

### `error: linking with 'cc' failed`

缺少 C 連結器。

- Debian/Ubuntu：`sudo apt install build-essential`
- Fedora：`sudo dnf group install "Development Tools"`
- macOS：`xcode-select --install`
- Windows：安裝 Visual Studio C++ Build Tools

### `error: package requires rustc 1.75 or newer`

```bash
rustup update stable
```

### `command not found: loc`

安裝目錄不在 `PATH`。找出二進位檔在哪：

```bash
ls ~/.local/bin/loc ~/.cargo/bin/loc 2>/dev/null
```

然後把那個目錄加進 `PATH`（見上方「方法 2」）。

### 編譯很慢

第一次編譯要下載並建置依賴，約 30–60 秒。之後重裝只需幾秒（依賴已快取）。

想更快可以裝 [sccache](https://github.com/mozilla/sccache)：

```bash
cargo install sccache
export RUSTC_WRAPPER=sccache
```

### 想用預編譯二進位檔（不用裝 Rust）

目前還沒提供。發佈流程見下方，未來會在 GitHub Releases 提供
Linux / macOS / Windows 的執行檔。

---

## 給維護者：發佈到 crates.io

**目前這兩個 crate 還沒發佈。** 發佈前有兩件事要處理：

### 1. `layered-config` 這個名字已被佔用

crates.io 上已有一個同名 crate（0.2.1，功能類似）。發佈會失敗，需要改名。
以下是查詢結果：

| 名稱 | 狀態 |
|---|---|
| `loc-core` | ✅ 可用 |
| `loc-cli` | ✅ 可用 |
| `layered-config` | ❌ 已被佔用 |
| `layered-cfg` | ✅ 可用 |

改名步驟：

```bash
# 1. 改 Cargo.toml 的 name 與所有 use 路徑
#    crates/layered-config/Cargo.toml      name = "layered-cfg"
#    crates/layered-config-cli/Cargo.toml  layered-cfg = { path = "../layered-config" }
# 2. 全域替換 use layered_config → use layered_cfg
grep -rl 'layered_config' crates/ | xargs sed -i 's/layered_config/layered_cfg/g'
```

### 2. 發佈流程

```bash
# library 先發，CLI 依賴它
cargo publish --dry-run -p loc-core
cargo publish -p loc-core

# CLI 改成版本依賴後再發
#   loc-core = { path = "../loc-core" }        →  loc-core = "0.1"
cargo publish --dry-run -p loc-cli
cargo publish -p loc-cli
```

發佈後的安裝方式就會變成：

```bash
cargo install loc-cli          # 從 crates.io
cargo binstall loc-cli         # 有預編譯檔時更快
```

### 3. 預編譯二進位（可選）

```bash
cargo install cargo-dist
cargo dist init      # 產生 GitHub Actions 設定
cargo dist build     # 建出各平台壓縮檔
```

會自動產生 Linux/macOS/Windows × x86/ARM 的執行檔與安裝腳本，
使用者就能 `curl | sh` 安裝，完全不需要 Rust。

---

## 需要多久？

| 情境 | 時間 |
|---|---|
| 已裝 Rust，執行 `./install.sh` | 約 30 秒（首次編譯） |
| 重裝（依賴已快取） | 約 5 秒 |
| 從零（含安裝 Rust） | 約 5 分鐘 |
