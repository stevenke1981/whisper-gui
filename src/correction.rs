use std::sync::{Arc, OnceLock};

// ── Public types ─────────────────────────────────────────────────────────────

pub struct CorrectionResult {
    pub text: String,
    pub spell_fixes: usize,
    pub grammar_hints: usize,
    pub lt_fixes: usize,
}

impl CorrectionResult {
    pub fn log_line(&self, is_zh: bool) -> String {
        let total = self.spell_fixes + self.lt_fixes;
        if is_zh {
            if total == 0 && self.grammar_hints == 0 {
                "校正完成：無需修改".to_string()
            } else {
                format!(
                    "校正完成 — SymSpell:{} LT:{} Harper提示:{}",
                    self.spell_fixes, self.lt_fixes, self.grammar_hints
                )
            }
        } else if total == 0 && self.grammar_hints == 0 {
            "Correction done: nothing to fix".to_string()
        } else {
            format!(
                "Corrected — SymSpell:{} LT:{} Harper hints:{}",
                self.spell_fixes, self.lt_fixes, self.grammar_hints
            )
        }
    }
}

/// Entry point — runs all three engines in sequence.
/// `lt_enabled` controls whether LanguageTool is called (requires network).
/// Individual engine failures are logged to stderr and skipped gracefully.
pub fn correct_text(text: &str, language: &str, lt_enabled: bool) -> CorrectionResult {
    let is_english = matches!(language, "en" | "auto" | "");
    let mut current = text.to_string();

    // 1. SymSpell — fast local spell correction (English, optional dict file)
    let spell_fixes = if is_english {
        match run_symspell(&current) {
            Ok((fixed, n)) => { current = fixed; n }
            Err(e) => { eprintln!("[SymSpell] {e}"); 0 }
        }
    } else {
        0
    };

    // 2. Harper — lightweight English grammar (count only; user edits manually)
    let grammar_hints = if is_english {
        run_harper(&current).unwrap_or_else(|e| { eprintln!("[Harper] {e}"); 0 })
    } else {
        0
    };

    // 3. LanguageTool — multilingual grammar + spelling over HTTP (optional)
    let lt_fixes = if lt_enabled {
        match run_languagetool(&current, language) {
            Ok((fixed, n)) => { current = fixed; n }
            Err(e) => { eprintln!("[LanguageTool] {e}"); 0 }
        }
    } else {
        0
    };

    CorrectionResult { text: current, spell_fixes, grammar_hints, lt_fixes }
}

// ── SymSpell ─────────────────────────────────────────────────────────────────

const DICT_CANDIDATES: &[&str] = &[
    "dicts/en_frequency.txt",
    "frequency_dictionary_en_82_765.txt",
];

/// Returns a reference to a lazily-loaded global SymSpell instance.
/// The ~30 MB dictionary is loaded exactly once and reused for all corrections.
fn cached_symspell() -> anyhow::Result<&'static symspell::SymSpell<symspell::AsciiStringStrategy>> {
    use symspell::{AsciiStringStrategy, SymSpell};
    static SS: OnceLock<anyhow::Result<SymSpell<AsciiStringStrategy>>> = OnceLock::new();
    SS.get_or_init(|| {
        let dict_path = DICT_CANDIDATES
            .iter()
            .find(|p| std::path::Path::new(p).exists())
            .ok_or_else(|| anyhow::anyhow!(
                "SymSpell: no dictionary found. Add en_frequency.txt to dicts/ to enable spell check."
            ))?;
        let mut ss: SymSpell<AsciiStringStrategy> = SymSpell::default();
        ss.load_dictionary(dict_path, 0, 1, " ");
        Ok(ss)
    })
    .as_ref()
    .map_err(|e| anyhow::anyhow!("{}", e))
}

fn run_symspell(text: &str) -> anyhow::Result<(String, usize)> {
    use symspell::Verbosity;

    let ss = cached_symspell()?;

    let mut fixes = 0usize;
    let result = text
        .split_whitespace()
        .map(|word| {
            let alpha = word.trim_matches(|c: char| !c.is_ascii_alphabetic());
            if alpha.len() < 3 || !alpha.chars().all(|c| c.is_ascii_alphabetic()) {
                return word.to_string();
            }
            let suggestions = ss.lookup(alpha, Verbosity::Closest, 1);
            if let Some(best) = suggestions.first() {
                if best.distance == 1 && best.term != alpha.to_ascii_lowercase() {
                    fixes += 1;
                    return word.replacen(alpha, &best.term, 1);
                }
            }
            word.to_string()
        })
        .collect::<Vec<_>>()
        .join(" ");

    Ok((result, fixes))
}

// ── Harper ───────────────────────────────────────────────────────────────────

fn cached_harper_dict() -> &'static Arc<harper_core::spell::FstDictionary> {
    use harper_core::spell::FstDictionary;
    static DICT: OnceLock<Arc<FstDictionary>> = OnceLock::new();
    DICT.get_or_init(|| FstDictionary::curated())
}

fn run_harper(text: &str) -> anyhow::Result<usize> {
    use harper_core::linting::{LintGroup, Linter};
    use harper_core::{Dialect, Document};

    let dict = cached_harper_dict().clone();
    let doc = Document::new_plain_english(text, &dict);
    let mut linter = LintGroup::new_curated(dict.clone(), Dialect::American);
    let lints = linter.lint(&doc);
    Ok(lints.len())
}

// ── LanguageTool ─────────────────────────────────────────────────────────────

fn map_lt_language(lang: &str) -> &'static str {
    match lang {
        "zh"  => "zh-TW",
        "en"  => "en-US",
        "ja"  => "ja-JP",
        "de"  => "de-DE",
        "fr"  => "fr-FR",
        "es"  => "es-ES",
        "pt"  => "pt-BR",
        "ru"  => "ru-RU",
        "it"  => "it-IT",
        "nl"  => "nl-NL",
        "pl"  => "pl-PL",
        "ar"  => "ar",
        "ko"  => "ko",
        "tr"  => "tr",
        "vi"  => "vi",
        _     => "auto",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // ── CorrectionResult::log_line ──────────────────────────────────────────

    #[test]
    fn test_log_line_zh_no_fixes() {
        let r = CorrectionResult { text: s("測試"), spell_fixes: 0, grammar_hints: 0, lt_fixes: 0 };
        assert_eq!(r.log_line(true), "校正完成：無需修改");
    }

    #[test]
    fn test_log_line_zh_spell_only() {
        let r = CorrectionResult { text: s("修正"), spell_fixes: 1, grammar_hints: 0, lt_fixes: 0 };
        assert_eq!(r.log_line(true), "校正完成 — SymSpell:1 LT:0 Harper提示:0");
    }

    #[test]
    fn test_log_line_zh_all_categories() {
        let r = CorrectionResult { text: s("結果"), spell_fixes: 2, grammar_hints: 1, lt_fixes: 3 };
        assert_eq!(r.log_line(true), "校正完成 — SymSpell:2 LT:3 Harper提示:1");
    }

    #[test]
    fn test_log_line_zh_grammar_only() {
        let r = CorrectionResult { text: s("結果"), spell_fixes: 0, grammar_hints: 1, lt_fixes: 0 };
        assert_eq!(r.log_line(true), "校正完成 — SymSpell:0 LT:0 Harper提示:1");
    }

    #[test]
    fn test_log_line_en_no_fixes() {
        let r = CorrectionResult { text: s("test"), spell_fixes: 0, grammar_hints: 0, lt_fixes: 0 };
        assert_eq!(r.log_line(false), "Correction done: nothing to fix");
    }

    #[test]
    fn test_log_line_en_with_fixes() {
        let r = CorrectionResult { text: s("corrected"), spell_fixes: 1, grammar_hints: 2, lt_fixes: 3 };
        assert_eq!(r.log_line(false), "Corrected — SymSpell:1 LT:3 Harper hints:2");
    }

    #[test]
    fn test_log_line_en_spell_only() {
        let r = CorrectionResult { text: s("corrected"), spell_fixes: 3, grammar_hints: 0, lt_fixes: 0 };
        assert_eq!(r.log_line(false), "Corrected — SymSpell:3 LT:0 Harper hints:0");
    }

    #[test]
    fn test_log_line_en_grammar_only() {
        let r = CorrectionResult { text: s("text"), spell_fixes: 0, grammar_hints: 2, lt_fixes: 0 };
        assert_eq!(r.log_line(false), "Corrected — SymSpell:0 LT:0 Harper hints:2");
    }

    #[test]
    fn test_log_line_en_lt_only() {
        let r = CorrectionResult { text: s("text"), spell_fixes: 0, grammar_hints: 0, lt_fixes: 5 };
        assert_eq!(r.log_line(false), "Corrected — SymSpell:0 LT:5 Harper hints:0");
    }

    #[test]
    fn test_log_line_total_zero_but_hints_nonzero() {
        // zh with grammar only — total is 0 but hints is 1 → detailed format
        let r = CorrectionResult { text: s("text"), spell_fixes: 0, grammar_hints: 1, lt_fixes: 0 };
        assert_eq!(r.log_line(true), "校正完成 — SymSpell:0 LT:0 Harper提示:1");
    }

    // ── map_lt_language ─────────────────────────────────────────────────────

    #[test]
    fn test_map_lt_language_known() {
        assert_eq!(map_lt_language("zh"), "zh-TW");
        assert_eq!(map_lt_language("en"), "en-US");
        assert_eq!(map_lt_language("ja"), "ja-JP");
        assert_eq!(map_lt_language("de"), "de-DE");
        assert_eq!(map_lt_language("fr"), "fr-FR");
        assert_eq!(map_lt_language("es"), "es-ES");
        assert_eq!(map_lt_language("pt"), "pt-BR");
        assert_eq!(map_lt_language("ru"), "ru-RU");
        assert_eq!(map_lt_language("it"), "it-IT");
        assert_eq!(map_lt_language("nl"), "nl-NL");
        assert_eq!(map_lt_language("pl"), "pl-PL");
        assert_eq!(map_lt_language("ar"), "ar");
        assert_eq!(map_lt_language("ko"), "ko");
        assert_eq!(map_lt_language("tr"), "tr");
        assert_eq!(map_lt_language("vi"), "vi");
    }

    #[test]
    fn test_map_lt_language_unknown_fallback() {
        assert_eq!(map_lt_language("unknown"), "auto");
        assert_eq!(map_lt_language(""), "auto");
        assert_eq!(map_lt_language("xx"), "auto");
        assert_eq!(map_lt_language("zh-CN"), "auto");
    }

    #[test]
    fn test_map_lt_language_case_sensitive() {
        // Function uses exact match — uppercase should fall through
        assert_eq!(map_lt_language("ZH"), "auto");
        assert_eq!(map_lt_language("EN"), "auto");
        assert_eq!(map_lt_language("De"), "auto");
    }

    /// Helper to create a String from a &str.
    fn s(text: &str) -> String {
        text.to_string()
    }
}

/// Shared single-threaded tokio runtime, lazily initialized once.
fn shared_runtime() -> &'static tokio::runtime::Runtime {
    static RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("Failed to create shared tokio runtime")
    })
}

fn run_languagetool(text: &str, language: &str) -> anyhow::Result<(String, usize)> {
    use languagetool_rust::api::check::Request;
    use languagetool_rust::api::server::ServerClient;

    let lt_lang = map_lt_language(language);

    let response = shared_runtime().block_on(async {
        let client = ServerClient::from_env_or_default();
        let mut req = Request::default();
        req.language = lt_lang.to_string();
        req.text = Some(text.to_string().into());
        client.check(&req).await
    });

    let response = match response {
        Ok(r) => r,
        Err(e) => {
            // Network failure is non-fatal; return original text unchanged.
            eprintln!("[LanguageTool] network error: {e}");
            return Ok((text.to_string(), 0));
        }
    };

    // Apply matches end-to-start so earlier char offsets remain valid after splice.
    let mut result: Vec<char> = text.chars().collect();
    let total_chars = result.len();

    let mut matches = response.matches;
    matches.sort_by(|a, b| b.offset.cmp(&a.offset));

    let mut fixes = 0usize;
    let mut applied_start = total_chars; // track to skip overlapping patches

    for m in &matches {
        let start = m.offset;
        let end = start + m.length;
        if end > applied_start || end > result.len() {
            continue; // out of bounds or overlapping
        }
        if let Some(rep) = m.replacements.first() {
            let replacement: Vec<char> = rep.value.chars().collect();
            result.splice(start..end, replacement);
            applied_start = start;
            fixes += 1;
        }
    }

    Ok((result.into_iter().collect(), fixes))
}
