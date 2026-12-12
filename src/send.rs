use crate::config::SendMode;
use anyhow::Context;
use std::fs;
use std::path::PathBuf;
use std::sync::OnceLock;

pub fn send_text(
    text: &str,
    mode: &SendMode,
    http_url: &str,
    output_dir: &str,
    target_hwnd: isize,
) -> anyhow::Result<String> {
    match mode {
        SendMode::Clipboard => send_to_clipboard(text),
        SendMode::File => save_to_file(text, output_dir),
        SendMode::HttpPost => send_http(text, http_url),
        SendMode::ActiveWindow => send_to_active_window(text, target_hwnd),
    }
}

fn send_to_clipboard(text: &str) -> anyhow::Result<String> {
    let mut clipboard = arboard::Clipboard::new().context("Failed to open clipboard")?;
    clipboard.set_text(text).context("Failed to set clipboard")?;
    Ok("已複製到剪貼簿".to_string())
}

fn save_to_file(text: &str, output_dir: &str) -> anyhow::Result<String> {
    let dir = PathBuf::from(output_dir);
    fs::create_dir_all(&dir).context("Failed to create output directory")?;

    let timestamp = chrono::Local::now().format("%Y%m%d_%H%M%S");
    let filename = format!("transcript_{}.txt", timestamp);
    let filepath = dir.join(&filename);

    fs::write(&filepath, text).context("Failed to write file")?;
    Ok(format!("已儲存至 {}", filepath.display()))
}

/// Shared single-threaded tokio runtime, lazily initialized once.
/// Used for all async operations (HTTP POST, LanguageTool).
fn shared_runtime() -> &'static tokio::runtime::Runtime {
    static RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("Failed to create shared tokio runtime")
    })
}

fn send_http(text: &str, url: &str) -> anyhow::Result<String> {
    if url.is_empty() {
        anyhow::bail!("HTTP URL is empty");
    }

    shared_runtime().block_on(async {
        let client = reqwest::Client::new();
        let payload = serde_json::json!({
            "text": text,
            "timestamp": chrono::Local::now().to_rfc3339(),
        });

        let resp = client
            .post(url)
            .json(&payload)
            .send()
            .await
            .context("HTTP request failed")?;

        if resp.status().is_success() {
            Ok(format!("已送出至 {} (HTTP {})", url, resp.status()))
        } else {
            anyhow::bail!("HTTP error: {}", resp.status());
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_save_to_file_creates_file_in_temp_dir() {
        let tmp = std::env::temp_dir().join("whisper-gui-test-send");
        let _ = std::fs::create_dir_all(&tmp);
        let dir_str = tmp.to_str().expect("valid utf-8");

        let text = "Hello, this is a test transcription.";
        let result = save_to_file(text, dir_str).expect("save_to_file should succeed");

        // Result message should mention the output path
        assert!(result.contains(dir_str));

        // Exactly one transcript file should exist
        let files: Vec<_> = list_transcript_files(&tmp);
        assert_eq!(files.len(), 1, "exactly one transcript file");

        // Verify file content
        let content = std::fs::read_to_string(&files[0]).expect("read file");
        assert_eq!(content, text);

        clean_dir(&tmp);
    }

    #[test]
    fn test_save_to_file_multiple_calls_produce_different_files() {
        let tmp = std::env::temp_dir().join("whisper-gui-test-send-multi");
        let _ = std::fs::create_dir_all(&tmp);
        let dir_str = tmp.to_str().expect("valid utf-8");

        let r1 = save_to_file("first call", dir_str).expect("first save");
        // 1.1 s delay to guarantee a different timestamp
        std::thread::sleep(std::time::Duration::from_millis(1100));
        let r2 = save_to_file("second call", dir_str).expect("second save");

        assert!(r1.contains(dir_str));
        assert!(r2.contains(dir_str));
        assert_ne!(r1, r2, "two saves at different timestamps");

        let files = list_transcript_files(&tmp);
        assert_eq!(files.len(), 2, "two separate files");

        clean_dir(&tmp);
    }

    #[test]
    fn test_save_to_file_empty_text() {
        let tmp = std::env::temp_dir().join("whisper-gui-test-send-empty");
        let _ = std::fs::create_dir_all(&tmp);
        let dir_str = tmp.to_str().expect("valid utf-8");

        save_to_file("", dir_str).expect("save empty text");

        let files = list_transcript_files(&tmp);
        assert_eq!(files.len(), 1);
        let content = std::fs::read_to_string(&files[0]).expect("read file");
        assert_eq!(content, "");

        clean_dir(&tmp);
    }

    #[test]
    fn test_save_to_file_unicode_text() {
        let tmp = std::env::temp_dir().join("whisper-gui-test-send-unicode");
        let _ = std::fs::create_dir_all(&tmp);
        let dir_str = tmp.to_str().expect("valid utf-8");

        let text = "你好世界 — Unicode 測試 ✨ 🎉";
        save_to_file(text, dir_str).expect("save unicode");

        let files = list_transcript_files(&tmp);
        assert_eq!(files.len(), 1);
        let content = std::fs::read_to_string(&files[0]).expect("read file");
        assert_eq!(content, text);

        clean_dir(&tmp);
    }

    // ── helpers ─────────────────────────────────────────────────────────────

    fn list_transcript_files(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
        let mut out: Vec<_> = std::fs::read_dir(dir)
            .expect("read dir")
            .filter_map(|e| e.ok())
            .filter(|e| {
                e.file_name()
                    .to_str()
                    .map_or(false, |n| n.starts_with("transcript_"))
            })
            .map(|e| e.path())
            .collect();
        out.sort();
        out
    }

    fn clean_dir(dir: &std::path::Path) {
        if let Ok(entries) = std::fs::read_dir(dir) {
            for e in entries.flatten() {
                let _ = std::fs::remove_file(e.path());
            }
        }
        let _ = std::fs::remove_dir(dir);
    }
}

fn send_to_active_window(text: &str, target_hwnd: isize) -> anyhow::Result<String> {
    // Always copy to clipboard first so there is a fallback
    send_to_clipboard(text)?;

    if target_hwnd == 0 {
        return Ok("已複製到剪貼簿（無記錄目標視窗，請用快捷鍵觸發錄音）".to_string());
    }

    #[cfg(windows)]
    {
        use winapi::shared::windef::HWND;
        use winapi::um::winuser::{IsWindow, SetForegroundWindow};
        let hwnd = target_hwnd as HWND;
        unsafe {
            if IsWindow(hwnd) == 0 {
                return Ok("已複製到剪貼簿（目標視窗已關閉）".to_string());
            }
            SetForegroundWindow(hwnd);
        }
        // Give the target window time to receive focus before we send keys
        std::thread::sleep(std::time::Duration::from_millis(150));
    }

    use enigo::{Direction, Enigo, Key, Keyboard, Settings};
    let mut enigo = Enigo::new(&Settings::default()).context("Failed to create Enigo")?;
    enigo.key(Key::Control, Direction::Press).ok();
    enigo.key(Key::Unicode('v'), Direction::Click).ok();
    enigo.key(Key::Control, Direction::Release).ok();

    Ok("已貼到目標視窗".to_string())
}
