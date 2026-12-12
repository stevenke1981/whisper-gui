use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub model_path: String,
    pub language: String,
    pub send_mode: SendMode,
    pub http_url: String,
    pub gpu_enabled: bool,
    pub hotkey: String,
    pub output_dir: String,
    #[serde(default = "default_true")]
    pub hotkey_toggle_enabled: bool,
    #[serde(default = "default_true")]
    pub hotkey_ptt_enabled: bool,
    #[serde(default = "default_true")]
    pub correction_enabled: bool,
    #[serde(default)]
    pub gain_enabled: bool,
    #[serde(default = "default_gain_level")]
    pub gain_level: f32,
    #[serde(default)]
    pub opencc_mode: String,  // "" | "s2twp" (簡→繁) | "t2sp" (繁→簡)
    #[serde(default)]
    pub languagetool_enabled: bool,  // default-off for offline/privacy
    // ── Whisper engine params ────────────────────────────────────────────────
    #[serde(default)]
    pub temperature: f32,           // 0.0 = most deterministic
    #[serde(default = "default_beam_size")]
    pub beam_size: i32,             // ≥2 → BeamSearch; 1 → Greedy
    #[serde(default = "default_best_of")]
    pub best_of: i32,               // samples for greedy fallback
    #[serde(default)]
    pub no_context: bool,           // ignore previous segment context
    #[serde(default)]
    pub single_segment: bool,       // force single output segment
    #[serde(default)]
    pub word_timestamps: bool,      // token-level timestamps
    #[serde(default)]
    pub initial_prompt: String,     // domain hint for first segment
    #[serde(default)]
    pub max_len: i32,               // max tokens per segment; 0 = unlimited
}

fn default_true() -> bool { true }
fn default_gain_level() -> f32 { 2.0 }
fn default_beam_size() -> i32 { 5 }
fn default_best_of() -> i32 { 5 }

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum SendMode {
    Clipboard,
    File,
    HttpPost,
    ActiveWindow,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            model_path: String::from("models/ggml-medium.bin"),
            language: String::from("auto"),
            send_mode: SendMode::Clipboard,
            http_url: String::new(),
            gpu_enabled: true,
            hotkey: String::new(),
            output_dir: String::from("output"),
            hotkey_toggle_enabled: true,
            hotkey_ptt_enabled: true,
            correction_enabled: true,
            gain_enabled: false,
            gain_level: 2.0,
            opencc_mode: String::new(),
            languagetool_enabled: false, // privacy: off by default
            temperature: 0.0,
            beam_size: 5,
            best_of: 5,
            no_context: false,
            single_segment: false,
            word_timestamps: false,
            initial_prompt: String::new(),
            max_len: 0,
        }
    }
}

impl AppConfig {
    pub fn config_path() -> PathBuf {
        let data_dir = dirs::data_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("whisper-gui");
        data_dir.join("config.json")
    }

    pub fn load() -> anyhow::Result<Self> {
        let path = Self::config_path();
        if path.exists() {
            let content = std::fs::read_to_string(&path)?;
            Ok(serde_json::from_str(&content)?)
        } else {
            Ok(Self::default())
        }
    }

    pub fn save(&self) -> anyhow::Result<()> {
        let path = Self::config_path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let content = serde_json::to_string_pretty(self)?;
        std::fs::write(&path, content)?;
        Ok(())
    }

    pub fn send_mode_str(&self) -> &str {
        match self.send_mode {
            SendMode::Clipboard => "clipboard",
            SendMode::File => "file",
            SendMode::HttpPost => "http-post",
            SendMode::ActiveWindow => "active-window",
        }
    }

    pub fn set_send_mode(&mut self, mode: &str) {
        self.send_mode = match mode {
            "file" => SendMode::File,
            "http-post" => SendMode::HttpPost,
            "active-window" => SendMode::ActiveWindow,
            _ => SendMode::Clipboard,
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_default_send_mode_is_clipboard() {
        let config = AppConfig::default();
        assert_eq!(config.send_mode, SendMode::Clipboard);
    }

    #[test]
    fn test_default_values() {
        let config = AppConfig::default();
        assert_eq!(config.model_path, "models/ggml-medium.bin");
        assert_eq!(config.language, "auto");
        assert_eq!(config.send_mode, SendMode::Clipboard);
        assert!(config.correction_enabled);
        assert!(!config.gain_enabled);
        assert!(!config.languagetool_enabled);
        assert_eq!(config.gain_level, 2.0);
        assert_eq!(config.beam_size, 5);
        assert_eq!(config.best_of, 5);
        assert_eq!(config.temperature, 0.0);
        assert!(!config.no_context);
        assert!(!config.single_segment);
        assert!(!config.word_timestamps);
        assert_eq!(config.max_len, 0);
    }

    #[test]
    fn test_send_mode_str() {
        let mut config = AppConfig::default();
        assert_eq!(config.send_mode_str(), "clipboard");

        config.send_mode = SendMode::File;
        assert_eq!(config.send_mode_str(), "file");

        config.send_mode = SendMode::HttpPost;
        assert_eq!(config.send_mode_str(), "http-post");

        config.send_mode = SendMode::ActiveWindow;
        assert_eq!(config.send_mode_str(), "active-window");
    }

    #[test]
    fn test_set_send_mode_roundtrip() {
        let mut config = AppConfig::default();

        for (mode_str, expected_mode) in [
            ("file", SendMode::File),
            ("http-post", SendMode::HttpPost),
            ("active-window", SendMode::ActiveWindow),
        ] {
            config.set_send_mode(mode_str);
            assert_eq!(config.send_mode, expected_mode);
            assert_eq!(config.send_mode_str(), mode_str);
        }

        // Unknown mode falls back to Clipboard
        config.set_send_mode("unknown");
        assert_eq!(config.send_mode, SendMode::Clipboard);
    }

    #[test]
    fn test_send_mode_enum_equality() {
        assert_eq!(SendMode::Clipboard, SendMode::Clipboard);
        assert_ne!(SendMode::Clipboard, SendMode::File);
        assert_ne!(SendMode::Clipboard, SendMode::HttpPost);
        assert_ne!(SendMode::Clipboard, SendMode::ActiveWindow);
    }

    #[test]
    fn test_serde_roundtrip() {
        let config = AppConfig::default();
        let json = serde_json::to_string(&config).expect("serialize");
        let restored: AppConfig = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(config.send_mode, restored.send_mode);
        assert_eq!(config.model_path, restored.model_path);
        assert_eq!(config.language, restored.language);
        assert_eq!(config.gain_level, restored.gain_level);
        assert_eq!(config.opencc_mode, restored.opencc_mode);
        assert_eq!(config.correction_enabled, restored.correction_enabled);
        assert_eq!(config.hotkey_toggle_enabled, restored.hotkey_toggle_enabled);
    }

    #[test]
    fn test_serde_save_and_load() {
        let tmp = std::env::temp_dir().join("whisper-gui-test-config");
        let _ = std::fs::create_dir_all(&tmp);
        let config_path = tmp.join("config.json");

        let config = AppConfig {
            model_path: "models/test.bin".to_string(),
            language: "zh".to_string(),
            send_mode: SendMode::File,
            output_dir: "custom_output".to_string(),
            gain_enabled: true,
            gain_level: 3.5,
            ..Default::default()
        };

        let json = serde_json::to_string_pretty(&config).expect("serialize");
        std::fs::write(&config_path, &json).expect("write config");

        let loaded: AppConfig =
            serde_json::from_str(&std::fs::read_to_string(&config_path).expect("read config"))
                .expect("deserialize");

        assert_eq!(loaded.model_path, "models/test.bin");
        assert_eq!(loaded.language, "zh");
        assert_eq!(loaded.send_mode, SendMode::File);
        assert_eq!(loaded.output_dir, "custom_output");
        assert!(loaded.gain_enabled);
        assert_eq!(loaded.gain_level, 3.5);

        // Cleanup
        let _ = std::fs::remove_file(&config_path);
        let _ = std::fs::remove_dir(&tmp);
    }
}