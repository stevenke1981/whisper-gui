# Whisper GUI 優化改善建議報告

**分析日期**：2026-07-28  
**分析版本**：v0.4.0  
**分析範圍**：全部原始碼（10 個 Rust 檔案 + 1 個 Slint UI 檔案 + Cargo.toml）  
**分析方式**：explore（程式碼品質審計）+ merlin（架構與優化顧問）雙 Agent 交叉分析

---

## 目錄

1. [執行摘要](#1-執行摘要)
2. [P0 — 關鍵問題（立即修復）](#2-p0--關鍵問題立即修復)
3. [P1 — 高優先改善](#3-p1--高優先改善)
4. [P2 — 中優先改善](#4-p2--中優先改善)
5. [P3 — 低優先 / 長期改善](#5-p3--低優先--長期改善)
6. [程式碼品質詳細審計](#6-程式碼品質詳細審計)
7. [架構評估](#7-架構評估)
8. [效能優化建議](#8-效能優化建議)
9. [安全性審查](#9-安全性審查)
10. [測試策略](#10-測試策略)
11. [建議執行順序](#11-建議執行順序)

---

## 1. 執行摘要

### 整體評價

Whisper GUI 是一個結構清晰的 v0.x 桌面 ASR 應用。核心路徑（麥克風 → Whisper → 傳送）設計良好，背景執行緒使用得當，UI 主題系統（深色/淺色/高對比）具備良好的無障礙基礎。

### 主要風險

| 風險類別 | 嚴重度 | 數量 |
|----------|--------|------|
| 錯誤處理（unwrap 可能崩潰） | 🔴 高 | 13 處 |
| 執行緒安全（死鎖風險） | 🔴 高 | 3 處 |
| 程式碼重複 | 🟠 中 | 5 個主要模式 |
| 架構（God Object） | 🟠 中 | commands.rs 656 行 |
| 效能（UI 執行緒阻塞） | 🟠 中 | 2 處 |
| 隱私矛盾（LanguageTool 預設開啟） | 🔴 高 | 1 處 |
| 測試覆蓋率 | 🔴 嚴重 | 0 個測試 |
| 安全性（unsafe） | 🟡 低 | 3 處（均有正當理由） |

### 核心優勢

- 領域模組劃分清晰（whisper, audio, send, hotkeys, correction, opencc, config）
- UI/Worker 分離正確（模型載入 + 轉錄均使用背景執行緒）
- `Arc<Mutex<WhisperEngine>>` 正確序列化 whisper.cpp 存取
- 崩潰 UX 良好（panic hook + 啟動錯誤對話框）
- 設定持久化（`%APPDATA%/whisper-gui/config.json`）

---

## 2. P0 — 關鍵問題（立即修復）

### 2.1 LanguageTool 預設開啟違反隱私承諾

**問題**：`spec.md` 聲明「完全離線、隱私優先」，但 `config.rs:75` 預設 `languagetool_enabled: true`，且 `correction.rs:164` 使用 `ServerClient::from_env_or_default()` 連線到 `api.languagetool.org` 公共伺服器。轉錄文字會被發送到外部雲端。

**修復**：
- 將 `languagetool_enabled` 預設改為 `false`
- 在 UI 中明確提示「需要網路連線，文字會發送到外部伺服器」
- 考慮支援本地 LanguageTool 伺服器 URL 設定

**工作量**：S（半天）  
**效益**：恢復隱私承諾一致性

### 2.2 GPU 狀態強制開啟，顯示不實

**問題**：`main.rs:80` 寫死 `settings.gpu_enabled = true; // always force CUDA`，但實際 GPU 加速需要編譯時啟用 `--features cuda`。在 CPU-only 編譯下，UI 仍顯示 CUDA 徽章，誤導使用者。

**修復**：
- 移除硬編碼，使用 `cfg!(feature = "cuda")` 或 `cfg!(feature = "vulkan")` 判斷
- 根據實際編譯 feature 顯示正確的後端標籤

**工作量**：S  
**效益**：誠實顯示後端狀態

### 2.3 Mutex lock unwrap 導致級聯崩潰

**問題**：13 處 `.lock().unwrap()` 呼叫，若 Mutex 被中毒（某執行緒在持鎖時 panic），整個應用崩潰。

**涉及位置**：
| 檔案 | 行號 | 上下文 |
|------|------|--------|
| `commands.rs` | 53, 59 | 模型載入 |
| `commands.rs` | 163 | is_loaded 檢查 |
| `commands.rs` | 178 | target_hwnd |
| `commands.rs` | 218 | 轉錄 |
| `commands.rs` | 313, 321 | 檔案轉錄 |
| `commands.rs` | 327, 374 | target_hwnd |
| `hotkeys.rs` | 46, 57 | target_hwnd |
| `audio.rs` | 53, 60 | buffer |

**修復**：
```rust
// 方案 A：從中毒 Mutex 恢復
let guard = mutex.lock().unwrap_or_else(|e| e.into_inner());

// 方案 B：使用 parking_lot::Mutex（不會中毒）
use parking_lot::Mutex;
```

**工作量**：S  
**效益**：防止單一錯誤導致整個應用崩潰

### 2.4 檔案轉錄在 UI 執行緒上執行

**問題**：`commands.rs:303-347` 的 `on_transcribe_file` 直接在 UI 執行緒呼叫 `transcribe_file()`，而非像 `on_stop_recording` 那樣使用背景執行緒。雖然目前 `transcribe_file` 總是回傳錯誤，但一旦實作完成，將凍結 UI 數秒到數分鐘。

**修復**：將所有轉錄工作移至 `std::thread::spawn`，透過 `invoke_from_event_loop` 更新 UI。

**工作量**：S  
**效益**：防止 UI 凍結

### 2.5 錄音緩衝區無上限，可能 OOM

**問題**：`audio.rs` 的 `Vec<f32>` 緩衝區無長度限制。若使用者忘記停止錄音，5 分鐘 16kHz mono = ~19.2 MB，30 分鐘 = ~115 MB。

**修復**：
- 設定最大錄音時長（如 10 分鐘）
- 到達上限時自動停止並提示
- `stop_recording` 使用 `std::mem::take()` 取代 `clone()` 以減半峰值記憶體

**工作量**：S  
**效益**：防止記憶體溢位

### 2.6 熱鍵初始化失敗導致整個應用崩潰

**問題**：`hotkeys.rs:17` 使用 `.expect()` 建立 `GlobalHotKeyManager`。若在沙箱或無頭環境中執行，OS 熱鍵子系統失敗會導致啟動崩潰。

**修復**：改為軟失敗，記錄警告並繼續執行（應用可在無熱鍵狀態下運作）。

**工作量**：S  
**效益**：提高啟動可靠性

---

## 3. P1 — 高優先改善

### 3.1 快取 SymSpell 字典與 OpenCC 轉換器

**問題**：
- `correction.rs:89-90`：每次校正都重新載入 ~30 MB 的 SymSpell 字典
- `opencc.rs:23`：每次呼叫都重新建立 `OpenCC` 實例
- `correction.rs:122`：每次呼叫都重建 Harper `FstDictionary`

**修復**：使用 `std::sync::OnceLock` 或 `lazy_static` 快取：
```rust
use std::sync::OnceLock;
static SYMSPELL: OnceLock<SymSpell<AsciiStringStrategy>> = OnceLock::new();
```

**工作量**：S  
**效益**：校正延遲從秒級降至毫秒級

### 3.2 消除 Config ↔ UI 同步的三路重複

**問題**：以下三處執行完全相同的 20+ 欄位賦值：
1. `main.rs:73-104` — `sync_config_to_ui`
2. `commands.rs:589-617` — `on_load_settings`
3. `commands.rs:507-543` — `on_save_settings`（反向）

任何新增設定欄位都必須在三處同步修改，否則靜默失同步。

**修復**：
```rust
// 提取共用函數
fn apply_config_to_state(state: &AppState, config: &AppConfig) { ... }
fn collect_state_to_config(state: &AppState, config: &mut AppConfig) { ... }
```

**工作量**：M  
**效益**：單一事實來源，消除失同步風險

### 3.3 統一 HTTP 執行緒模型

**問題**：
- `send.rs:44-46`：每次 HTTP POST 都建立新的 tokio runtime
- `correction.rs:159-161`：每次 LanguageTool 呼叫都建立新的 tokio runtime
- `whisper.rs:49,85`：模型/字典下載使用 `reqwest::blocking`

三種不同的 HTTP 執行方式，編譯時同時包含 blocking 和 async 兩個 runtime。

**修復**：
- 統一使用 blocking client（在背景執行緒中）
- 或建立單一共享 tokio runtime
- 考慮用 `ureq` 取代 blocking reqwest 以減少依賴

**工作量**：S-M  
**效益**：減少延遲、二進位大小、編譯時間

### 3.4 拆分 commands.rs（656 行 God Object）

**問題**：`setup_commands()` 在單一函數中註冊 13 個 callback，4-5 層巢狀閉包，無法單獨測試。

**修復**：
```
src/commands/
  mod.rs           — setup_commands 編排器
  model.rs         — on_load_model, on_download_model, on_preset_model_selected, on_select_model_file, on_check_model_exists
  record.rs        — on_start_recording, on_stop_recording, on_transcribe_file
  settings.rs      — on_save_settings, on_load_settings
  correction.rs    — on_correct_text
  send.rs          — on_send_text
  dict.rs          — on_download_dict, on_check_dict_exists
```

**工作量**：M  
**效益**：可測試性、可讀性、可維護性大幅提升

### 3.5 下載原子性（防止損壞模型檔）

**問題**：`whisper.rs:69-104` 直接寫入目標路徑。若下載中斷，留下不完整的 `.bin` 檔案，後續載入會失敗。

**修復**：
1. 先寫入 `.partial` 臨時檔案
2. 下載完成後 `rename` 為最終路徑
3. 可選：驗證已知模型的 SHA256

**工作量**：S  
**效益**：下載中斷後不會留下損壞檔案

### 3.6 新增單元測試（目前零覆蓋）

**問題**：整個專案沒有任何 `#[test]`、`#[cfg(test)]`、`tests/` 目錄。

**最易測試的純函數**：

| 函數 | 位置 | 測試難度 |
|------|------|----------|
| `extract_model_name` | `main.rs:106` | 極易 |
| `model_path` / `model_exists` | `whisper.rs:4-10` | 易 |
| `dict_path` / `dict_exists` | `whisper.rs:24-30` | 易 |
| `apply_gain` | `audio.rs:69` | 易 |
| `save_wav` | `audio.rs:75` | 中（需 tempdir） |
| `apply_mode` (OpenCC) | `opencc.rs:14` | 易 |
| `map_lt_language` | `correction.rs:131` | 易 |
| `send_mode_str` / `set_send_mode` | `config.rs:116-132` | 易 |
| `AppConfig` load/save roundtrip | `config.rs` | 中 |
| `CorrectionResult::log_line` | `correction.rs:13` | 易 |

**工作量**：M  
**效益**：消除回歸風險，為後續重構提供安全網

### 3.7 實作檔案轉錄功能

**問題**：`commands.rs:648-656` 的 `transcribe_file` 是 stub，總是回傳錯誤。UI 上的「開啟檔案」按鈕永遠不會成功，形成 UX 陷阱。

**修復**：
1. 加入 `symphonia` 依賴解碼音訊
2. 重採樣至 16kHz mono f32
3. 在背景執行緒執行轉錄
4. 或暫時移除 UI 按鈕以避免誤導

**工作量**：M-L  
**效益**：完成 spec 里程碑 6

---

## 4. P2 — 中優先改善

### 4.1 VAD 靜音偵測（自動分段）

**問題**：spec 里程碑 5 尚未實作。錄音中的靜音段落浪費 Whisper 計算資源。

**修復**：整合 `silero-vad` 或 `webrtc-vad`，或簡單的 energy gate。

**工作量**：M-L  
**效益**：減少轉錄時間、提高準確度

### 4.2 音訊裝置選擇器

**問題**：目前只使用 `cpal::default_input_device()`，無法選擇特定麥克風。

**修復**：列舉可用輸入裝置並在 UI 中提供選擇。

**工作量**：M  
**效益**：支援多麥克風環境（筆電外接、耳機等）

### 4.3 拆分 Slint UI 檔案

**問題**：`appwindow.slint` 1387 行，包含主題、元件、主頁 Tab、設定 Tab 全部內容。

**修復**：
```
ui/
  theme.slint       — Theme global + 色票
  components.slint  — SectionCard, badges, styled buttons
  home_tab.slint    — 主頁 Tab
  settings_tab.slint — 設定 Tab
  appwindow.slint   — 殼層 + 狀態列
```

**工作量**：M  
**效益**：UI 開發速度提升

### 4.4 Feature-gate 校正依賴

**問題**：`harper-core`、`languagetool-rust`、`symspell` 總是編譯連結，增加二進位大小和編譯時間。

**修復**：
```toml
[features]
correction-symspell = ["symspell"]
correction-harper = ["harper-core"]
correction-lt = ["languagetool-rust"]
correction = ["correction-symspell", "correction-harper", "correction-lt"]
```

**工作量**：M  
**效益**：更小的預設二進位、更快的編譯

### 4.5 Release Profile 優化

**修復**：
```toml
[profile.release]
lto = "thin"
codegen-units = 1
strip = true
```

**工作量**：S  
**效益**：更小的 release 二進位

### 4.6 下載進度回調

**問題**：UI 有 `ProgressIndicator` 但 Rust 從未在推論或下載期間設定 `progress` 值。模型下載（最大 3.1 GB）時使用者只看到靜態文字。

**修復**：在 `download_model` 中使用 `reqwest` 的 chunked response 回報位元組進度。

**工作量**：M  
**效益**：多分鐘下載時的使用者信任度

### 4.7 錄音時電平表

**問題**：錄音時沒有麥克風音量回饋，使用者無法確認麥克風是否正常工作。

**修復**：在 cpal callback 中計算 RMS，透過 `invoke_from_event_loop` 更新 UI 電平表。

**工作量**：M  
**效益**：減少「空音訊」失敗

### 4.8 持久化主題與語言偏好

**問題**：`Theme.dark` 和 `AppState.is-zh` 未存入 `AppConfig`，重啟後重設為預設值。

**修復**：在 `AppConfig` 中加入 `dark_theme: bool` 和 `ui_language: String` 欄位。

**工作量**：S  
**效益**：跨啟動的一致性體驗

### 4.9 CI/CD 管線

**問題**：無 `.github/workflows`、無自動化測試、無 clippy 檢查。

**修復**：
```yaml
# .github/workflows/ci.yml
- cargo check
- cargo clippy -- -D warnings
- cargo test
```

**工作量**：M  
**效益**：早期發現回歸

### 4.10 消除重複的 extract_model_name

**問題**：
- `main.rs:106-111` — `extract_model_name(path: &str) -> &str`
- `commands.rs:639-646` — `extract_model_name_from_path(path: &str) -> String`

兩個函數做類似的事但略有差異。

**修復**：在 `whisper.rs` 中定義單一版本，兩處引用。

**工作量**：S  
**效益**：消除重複

---

## 5. P3 — 低優先 / 長期改善

### 5.1 替換 winapi 為 windows crate

`winapi` 0.3 是舊版 crate，長期應遷移到 `windows` crate。

### 5.2 使用 hound 取代手寫 WAV

`audio.rs:75-114` 手動寫入 RIFF/WAV header。目前正確但 `hound` crate 更安全。

### 5.3 自訂熱鍵綁定

`config.rs` 儲存了 `hotkey` 字串但 `hotkeys.rs` 硬編碼 Ctrl+Shift+R/Space。應從設定動態註冊。

### 5.4 串流即時轉錄

目前為錄完再轉錄。未來可考慮分段串流（需要 whisper.cpp 的 streaming API 或自訂分段邏輯）。

### 5.5 macOS / Linux 完整驗證

spec 聲稱跨平台，但 `winapi` 依賴和 `cfg(windows)` 條件編譯需要逐平台驗證。

### 5.6 模型 checksum 登錄

對已知模型維護 SHA256 雜湊值，下載後驗證完整性。

### 5.7 安裝程式 / 自動更新

可選 `cargo-packager`、WiX、MSIX 等方案。

### 5.8 tokio 依賴精簡

`Cargo.toml:21` 使用 `features = ["full"]`，但實際只用 `new_current_thread().build()`。改為 `features = ["rt"]`。

### 5.9 AppState 全域狀態拆分

`appwindow.slint:67-124` 的 `AppState` 有 30+ 屬性，混合了模型狀態、錄音狀態、UI 狀態、設定、下載進度。可拆分為多個較小的 global。

---

## 6. 程式碼品質詳細審計

### 6.1 程式碼重複（5 個主要模式）

| 重複模式 | 位置 | 嚴重度 |
|----------|------|--------|
| Config→UI 同步（三路重複） | `main.rs:73-104`, `commands.rs:507-543`, `commands.rs:589-617` | 🔴 高 |
| 下載後載入模型模式 | `commands.rs:90-112` vs `commands.rs:417-444` | 🟠 中 |
| extract_model_name | `main.rs:106` vs `commands.rs:639` | 🟡 低 |
| ui_weak.clone() 样板 | `commands.rs` 全文（42 次 .clone()） | 🟡 低 |
| SectionCard 內部佈局重複 | `appwindow.slint` 多處 Slider+badge 模式 | 🟡 低 |

### 6.2 死碼 / 未使用

| 項目 | 位置 | 說明 |
|------|------|------|
| `use chrono;` | `audio.rs:2` | 不需要，`chrono::Local` 透過完整路徑使用 |
| `transcribe_file` stub | `commands.rs:648-656` | 永遠回傳錯誤，`_engine` 和 `_language` 未使用 |
| `_path` 參數 | `commands.rs:303` | Slint 傳入空字串，callback 內部自行開檔案對話框 |

### 6.3 檔案級嚴重度排名

| 檔案 | 行數 | 嚴重度 | 主要問題 |
|------|------|--------|----------|
| `commands.rs` | 656 | 🔴 高 | God Object、UI 執行緒阻塞、13 個 unwrap |
| `hotkeys.rs` | 81 | 🟠 中 | expect() 崩潰、2 個 unwrap |
| `audio.rs` | 115 | 🟠 中 | 2 個 unwrap、race window |
| `correction.rs` | 205 | 🟡 低 | 字典/字典未快取、每次建 tokio runtime |
| `whisper.rs` | 270 | 🟡 低 | unsafe impl Send（有文檔正當理由） |
| `main.rs` | 111 | 🟡 低 | 重複同步、gpu_enabled 硬編碼 |
| `send.rs` | 100 | 🟡 低 | 無 URL 驗證、無 timeout |
| `config.rs` | 133 | 🟢 乾淨 | 最乾淨的檔案 |
| `opencc.rs` | 27 | 🟢 乾淨 | 最小、正確 |
| `build.rs` | 3 | 🟢 乾淨 | 標準 |

---

## 7. 架構評估

### 當前架構

```
主執行緒（Slint Event Loop）
├── UI 渲染 & 事件處理
├── Slint 回調（start_recording, stop_recording, load_model...）
├── 熱鍵輪詢 Timer（每 30ms）
└── invoke_from_event_loop 接收器

背景執行緒（std::thread::spawn）
├── 轉錄執行緒（每次錄音結束後生成）
│   ├── 輸入：Vec<f32> audio_data
│   ├── 執行：engine.lock().transcribe_pcm()
│   └── 輸出：invoke_from_event_loop 更新 UI
└── 下載執行緒（模型不存在時）
    ├── 執行：reqwest::blocking 下載
    └── 輸出：invoke_from_event_loop 觸發 load_model
```

### 雙狀態問題

`Rc<RefCell<AppConfig>>` 和 Slint `AppState` 同時持有設定資料。`on_stop_recording` 混合使用兩者（`config.borrow()` 取 send_mode，`state.get_*()` 取 gain/LT）。任何一邊的修改不會自動反映到另一邊。

**建議方向**：選擇一個作為規範來源：
- **方案 A**：`AppConfig` 為規範來源，UI 是投影
- **方案 B**：Slint `AppState` 為規範來源，Rust 只在作業開始時讀取快照

### 建議目標架構

```
UI (Slint) ──callbacks──► AppController (thin)
                              │
              ┌───────────────┼───────────────┐
              ▼               ▼               ▼
         AudioService    WhisperService   SendService
              │               │               │
         cpal stream     worker thread    clipboard/file/http
                              │
                         JobQueue (1 ASR worker)
```

不需要全面重寫。逐步演進：先修可靠性和狀態問題，再重構結構。

---

## 8. 效能優化建議

### 轉錄速度

| 改善項 | 說明 | 工作量 | 預期效益 |
|--------|------|--------|----------|
| 短錄音使用 Greedy 策略 | PTT < 10s 時 `beam_size=1` | S | 2-5× 加速 |
| 限制 n_threads | 保留 1-2 核心給 UI + 音訊 | S | 更穩定的延遲 |
| 量化模型預設 | UI 提供 q5_1/q8_0 選項 | M | 更快載入、更低 RAM |
| VAD 預裁剪 | 去除靜音段 | M-L | 更少音訊 → 更快 ASR |

### 記憶體

| 改善項 | 說明 | 工作量 | 預期效益 |
|--------|------|--------|----------|
| 快取 SymSpell 字典 | `OnceLock` | S | 秒級 → 毫秒級 |
| `take()` 取代 `clone()` | `stop_recording` | S | 峰值 RAM 減半 |
| 錄音緩衝區上限 | 防止 OOM | S | 安全性 |
| 快取 OpenCC 轉換器 | `OnceLock` | S | 避免重複初始化 |

### UI 響應性

| 改善項 | 說明 | 工作量 | 預期效益 |
|--------|------|--------|----------|
| WAV 儲存移至背景 | 目前阻塞 UI 執行緒 | S | 長錄音不卡頓 |
| 熱鍵輪詢 30→50-100ms | 減少 CPU 消耗 | S | 微小 CPU 節省 |
| 驅動 progress bar | 下載/推論期間更新進度 | M | 感知響應性提升 |
| 共享 reqwest + 單一 tokio runtime | 消除每次呼叫建 runtime | S-M | 更低延遲 |

---

## 9. 安全性審查

| 風險 | 嚴重度 | 建議 |
|------|--------|------|
| LanguageTool 預設連外網 | 🔴 高 | 預設關閉；明確 opt-in |
| HTTP POST 無 URL 驗證 | 🟠 中 | 驗證 `https://` scheme；加 timeout |
| 下載模型無完整性檢查 | 🟠 中 | 加 SHA256 驗證 |
| Active Window 注入（Ctrl+V） | 🟡 低-中 | 預期行為；不提升權限；記錄文檔 |
| `unsafe impl Send` | 🟡 低 | 已文檔化；Mutex 序列化存取 |
| `unsafe` Win32 FFI | 🟡 低 | 範圍窄；標準用法 |
| 路徑遍歷（model_path / output_dir） | 🟡 低 | 正規化路徑 |
| 無 secrets 在 repo 中 | 🟢 好 | 設定僅存於本地 JSON |

---

## 10. 測試策略

### 優先順序

| 優先級 | 測試對象 | 方法 | 原因 |
|--------|----------|------|------|
| T1 | `config` load/save/roundtrip | 單元測試 + tempdir | 純函數、快速、高回歸價值 |
| T2 | `send` file mode + HTTP mock | 單元 + mock server | 防止傳送回歸 |
| T3 | `audio::apply_gain` + WAV header | 單元測試 | 低成本正確性 |
| T4 | `opencc::apply_mode` | 單元測試 | 編碼安全 |
| T5 | `correction`（LT 關閉 + 無字典） | 單元測試 | 離線路徑 |
| T6 | `WhisperEngine` + tiny model | 整合測試（`#[ignore]`） | 慢；CI nightly |
| T7 | Pipeline mock：PCM → mock engine → send | 整合測試 | 架構鎖定 |
| T8 | 手動檢查清單：熱鍵、PTT、GPU/CPU、貼上 | `TEST_CHECKLIST.md` | UI/OS 膠水 |

### 可測試性設計建議

1. 從 callback 中提取純函數（send/correct 已部分做到）
2. 定義 `Transcriber` / `Sender` trait 以支援 mock
3. 單元測試絕不需要 GUI
4. 在 `tests/fixtures/` 放置黃金 PCM 檔案

---

## 11. 建議執行順序

### 第一週（可靠性 + 隱私）

1. ✅ P0-1：LanguageTool 預設關閉
2. ✅ P0-2：移除 GPU 強制開啟
3. ✅ P0-3：Mutex poison recovery
4. ✅ P0-4：檔案轉錄移至背景執行緒
5. ✅ P0-5：錄音緩衝區上限 + take()
6. ✅ P0-6：熱鍵軟失敗

### 第二週（效能 + 測試）

7. ✅ P1-1：快取 SymSpell + OpenCC
8. ✅ P1-3：統一 HTTP 執行緒模型
9. ✅ P1-5：下載原子性
10. ✅ P1-6：新增核心純函數單元測試（T1-T5）
11. 🔄 P1-4：開始拆分 commands.rs

### 第三週（功能 + 結構）

12. ✅ P1-2：消除 Config↔UI 三路重複
13. ✅ P1-7：實作檔案轉錄（symphonia 解碼 + 重採樣）
14. ✅ P2-8：持久化主題與語言偏好
15. ✅ P2-9：CI/CD 管線

### 後續迭代

16. P2-1：VAD 靜音偵測
17. P2-2：音訊裝置選擇器
18. P2-3：拆分 Slint UI 檔案
19. P2-4：Feature-gate 校正依賴
20. P3：長期改善項目

---

## 附錄：依賴健康度

| 依賴 | 角色 | 評估 | 建議 |
|------|------|------|------|
| `slint` 1 | UI | ✅ 良好 | 保持；拆分 UI 檔案 |
| `whisper-rs` 0.16 | ASR | ✅ 核心 | 追蹤 whisper.cpp GPU 建置文檔 |
| `cpal` 0.17 | 音訊 | ✅ 良好 | 新增裝置列舉 + 重採樣 |
| `tokio` full | 非同步 | ⚠️ 過度 | 改為 `features = ["rt"]` |
| `reqwest` blocking + async | HTTP | ⚠️ 雙重堆疊 | 統一為一種風格 |
| `languagetool-rust` | 語法 | ⚠️ 網路 + 重量 | Feature-gate |
| `harper-core` | 語法提示 | ⚠️ 本地但非小體積 | Feature-gate |
| `symspell` | 拼字 | ✅ OK（需快取） | 快取實例 |
| `ferrous-opencc` | 中文轉換 | ✅ OK | 快取 |
| `enigo` 0.2 | 貼上 | ✅ OK | 跨應用測試矩陣 |
| `global-hotkey` 0.6 | 熱鍵 | ✅ OK | 軟失敗初始化 |
| `winapi` 0.3 | HWND | ⚠️ 舊版 | 長期遷移到 `windows` crate |
| `arboard`, `rfd`, `dirs`, `chrono`, `anyhow`, `serde` | 膠水 | ✅ 良好 | — |

---

*本報告由 explore（程式碼品質審計）和 merlin（架構顧問）雙 Agent 交叉分析產生，所有發現均基於原始碼靜態分析，未進行執行時期 profiling。*
