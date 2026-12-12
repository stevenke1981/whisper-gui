use ferrous_opencc::OpenCC;
use std::sync::{Mutex, OnceLock};

/// Lazily initialized s2twp converter.
fn cached_s2twp() -> &'static Mutex<OpenCC> {
    static CC: OnceLock<Mutex<OpenCC>> = OnceLock::new();
    CC.get_or_init(|| {
        Mutex::new(OpenCC::new("s2twp").expect("Failed to initialize OpenCC s2twp converter"))
    })
}

/// Lazily initialized t2sp converter.
fn cached_t2sp() -> &'static Mutex<OpenCC> {
    static CC: OnceLock<Mutex<OpenCC>> = OnceLock::new();
    CC.get_or_init(|| {
        Mutex::new(OpenCC::new("t2sp").expect("Failed to initialize OpenCC t2sp converter"))
    })
}

/// Simplified Chinese → Traditional Chinese (Taiwan, s2twp).
pub fn s2twp(text: &str) -> String {
    convert(text, cached_s2twp())
}

/// Traditional Chinese (Taiwan) → Simplified Chinese (t2sp).
pub fn t2sp(text: &str) -> String {
    convert(text, cached_t2sp())
}

/// Apply conversion by mode string ("s2twp" | "t2sp" | anything else = passthrough).
pub fn apply_mode(text: &str, mode: &str) -> String {
    match mode {
        "s2twp" => s2twp(text),
        "t2sp"  => t2sp(text),
        _       => text.to_string(),
    }
}

fn convert(text: &str, converter: &Mutex<OpenCC>) -> String {
    match converter.lock() {
        Ok(cc) => cc.convert(text),
        Err(_) => text.to_string(), // poisoned mutex fallback
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_apply_mode_empty_passthrough() {
        let text = "Hello World 你好世界";
        assert_eq!(apply_mode(text, ""), text);
    }

    #[test]
    fn test_apply_mode_unknown_passthrough() {
        let text = "Some random text without conversion";
        assert_eq!(apply_mode(text, "unknown"), text);
    }

    #[test]
    fn test_apply_mode_arbitrary_string_passthrough() {
        let text = "Text with 中文 characters";
        assert_eq!(apply_mode(text, "invalid-mode!"), text);
    }

    #[test]
    fn test_apply_mode_empty_text() {
        assert_eq!(apply_mode("", ""), "");
        assert_eq!(apply_mode("", "unknown"), "");
    }

    #[test]
    fn test_apply_mode_whitespace_only() {
        assert_eq!(apply_mode("   ", ""), "   ");
        assert_eq!(apply_mode("   ", "unknown"), "   ");
    }
}