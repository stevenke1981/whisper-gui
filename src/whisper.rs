use anyhow::Context;
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

pub fn model_path(model_name: &str, models_dir: &str) -> String {
    format!("{}/ggml-{}.bin", models_dir, model_name)
}

pub fn model_exists(model_name: &str, models_dir: &str) -> bool {
    std::path::Path::new(&model_path(model_name, models_dir)).exists()
}

// ── Dictionary helpers ────────────────────────────────────────────────────────

/// Known downloadable dictionaries: (id, filename, url, description)
pub const DICT_ENTRIES: &[(&str, &str, &str, &str)] = &[
    (
        "en",
        "en_frequency.txt",
        "https://raw.githubusercontent.com/wolfgarbe/SymSpell/master/SymSpell/frequency_dictionary_en_82_765.txt",
        "English SymSpell frequency dictionary (~30 MB)",
    ),
];

pub fn dict_path(filename: &str, dicts_dir: &str) -> String {
    format!("{}/{}", dicts_dir, filename)
}

pub fn dict_exists(filename: &str, dicts_dir: &str) -> bool {
    std::path::Path::new(&dict_path(filename, dicts_dir)).exists()
}

/// Download a dictionary by id. Skips if already present.
pub fn download_dict(dict_id: &str, dicts_dir: &str) -> anyhow::Result<String> {
    let entry = DICT_ENTRIES
        .iter()
        .find(|(id, _, _, _)| *id == dict_id)
        .with_context(|| format!("Unknown dict id: {}", dict_id))?;

    let (_id, filename, url, _desc) = entry;
    let dest = dict_path(filename, dicts_dir);

    if std::path::Path::new(&dest).exists() {
        return Ok(dest);
    }

    std::fs::create_dir_all(dicts_dir)
        .with_context(|| format!("Failed to create directory: {}", dicts_dir))?;

    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(300))
        .build()?;

    let mut resp = client
        .get(*url)
        .send()
        .with_context(|| format!("HTTP request failed: {}", url))?;

    if !resp.status().is_success() {
        anyhow::bail!("HTTP {} downloading {}", resp.status(), url);
    }

    let partial = format!("{}.partial", dest);
    let _ = std::fs::remove_file(&partial);

    let mut file = std::fs::File::create(&partial)
        .with_context(|| format!("Failed to create file: {}", partial))?;

    resp.copy_to(&mut file)?;
    drop(file);

    std::fs::rename(&partial, &dest)
        .with_context(|| format!("Failed to rename {} to {}", partial, dest))?;

    Ok(dest)
}

pub fn download_model(model_name: &str, models_dir: &str) -> anyhow::Result<String> {
    let dest_path = model_path(model_name, models_dir);

    // Skip download if file already exists
    if std::path::Path::new(&dest_path).exists() {
        return Ok(dest_path);
    }

    let url = format!(
        "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-{}.bin",
        model_name
    );

    std::fs::create_dir_all(models_dir)
        .with_context(|| format!("Failed to create directory: {}", models_dir))?;

    // Atomic download: write to .partial first, then rename
    let partial_path = format!("{}.partial", dest_path);

    // Clean up any stale .partial from a previous interrupted download
    let _ = std::fs::remove_file(&partial_path);

    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(1800))
        .build()?;

    let mut response = client
        .get(&url)
        .send()
        .with_context(|| format!("HTTP request failed: {}", url))?;

    if !response.status().is_success() {
        let _ = std::fs::remove_file(&partial_path);
        anyhow::bail!("HTTP {} downloading {}", response.status(), url);
    }

    let mut file = std::fs::File::create(&partial_path)
        .with_context(|| format!("Failed to create file: {}", partial_path))?;

    response.copy_to(&mut file)?;
    drop(file);

    // Atomic rename: .partial → final path
    std::fs::rename(&partial_path, &dest_path)
        .with_context(|| format!("Failed to rename {} to {}", partial_path, dest_path))?;

    Ok(dest_path)
}

// ── Transcription parameters ──────────────────────────────────────────────────

pub struct TranscribeParams {
    pub language: String,
    pub n_threads: Option<i32>,
    pub temperature: f32,
    pub beam_size: i32,
    pub best_of: i32,
    pub no_context: bool,
    pub single_segment: bool,
    pub word_timestamps: bool,
    pub initial_prompt: String,
    pub max_len: i32,
}

impl Default for TranscribeParams {
    fn default() -> Self {
        Self {
            language: "auto".to_string(),
            n_threads: None,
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

pub struct WhisperEngine {
    ctx: Option<WhisperContext>,
    model_name: String,
    model_path: String,
    use_gpu: bool,
}

impl WhisperEngine {
    pub fn new() -> Self {
        Self {
            ctx: None,
            model_name: String::new(),
            model_path: String::new(),
            use_gpu: false,
        }
    }

    pub fn backend_label(&self) -> &str {
        // self.use_gpu reflects the actual backend after the load attempt.
        // If true and compiled with CUDA/Vulkan → show GPU label.
        // If false or compiled without GPU support → show CPU.
        if !self.use_gpu {
            return "CPU";
        }
        #[cfg(feature = "cuda")]   { return "CUDA"; }
        #[cfg(feature = "vulkan")] { return "Vulkan"; }
        // Compiled with GPU flag but neither feature → should not happen,
        // but fall through to CPU label.
        "CPU"
    }

    pub fn is_loaded(&self) -> bool {
        self.ctx.is_some()
    }

    pub fn model_name(&self) -> &str {
        &self.model_name
    }

    /// Load model with GPU priority.
    ///
    /// If `try_gpu` is true this will:
    /// 1. Attempt GPU loading first (CUDA / Vulkan depending on compile-time features).
    /// 2. If GPU fails **or** GPU support was not compiled in, fall back to CPU automatically.
    ///
    /// The `self.use_gpu` flag tracks what was actually used after the attempted load.
    pub fn load_model(&mut self, model_path: &str, try_gpu: bool) -> anyhow::Result<()> {
        let path = std::path::Path::new(model_path);
        if !path.exists() {
            anyhow::bail!("Model file not found: {}", model_path);
        }

        // ── Phase 1: attempt GPU (if requested) ───────────────────────────
        if try_gpu {
            let mut ctx_params = WhisperContextParameters::default();
            ctx_params.use_gpu(true);

            #[cfg(any(feature = "cuda", feature = "vulkan"))]
            match WhisperContext::new_with_params(model_path, ctx_params) {
                Ok(ctx) => {
                    eprintln!("[whisper] GPU load OK");
                    self.model_name = path.file_stem().and_then(|s| s.to_str()).unwrap_or("unknown").to_string();
                    self.model_path = model_path.to_string();
                    self.use_gpu = true;
                    self.ctx = Some(ctx);
                    return Ok(());
                }
                Err(e) => {
                    eprintln!("[whisper] GPU load failed ({}), falling back to CPU", e);
                }
            }

            // If neither cuda nor vulkan is compiled, GPU flag is ignored → fall
            // through to CPU without printing a redundant error.
            #[cfg(not(any(feature = "cuda", feature = "vulkan")))]
            eprintln!("[whisper] GPU not compiled in (add --features cuda or vulkan), using CPU");
        }

        // ── Phase 2: CPU fallback (always succeeds if the model file is valid) ─
        let mut ctx_params = WhisperContextParameters::default();
        ctx_params.use_gpu(false);
        let ctx = WhisperContext::new_with_params(model_path, ctx_params)
            .with_context(|| format!("Failed to load model (CPU path): {}", model_path))?;

        self.model_name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("unknown")
            .to_string();
        self.model_path = model_path.to_string();
        self.use_gpu = false;
        self.ctx = Some(ctx);

        Ok(())
    }

    /// Returns `(transcribed_text, elapsed_secs)`
    pub fn transcribe_pcm(&self, pcm_data: &[f32], params: &TranscribeParams) -> anyhow::Result<(String, f64)> {
        let ctx = self.ctx.as_ref().context("Model not loaded")?;

        let strategy = if params.beam_size >= 2 {
            SamplingStrategy::BeamSearch {
                beam_size: params.beam_size,
                patience: -1.0,
            }
        } else {
            SamplingStrategy::Greedy { best_of: params.best_of }
        };

        let mut fp = FullParams::new(strategy);

        fp.set_n_threads(params.n_threads.unwrap_or_else(|| {
            std::thread::available_parallelism()
                .map(|n| n.get() as i32)
                .unwrap_or(4)
        }));

        let lang_opt: Option<&str> = if params.language == "auto" { None } else { Some(&params.language) };
        fp.set_language(lang_opt);
        fp.set_translate(false);
        fp.set_no_context(params.no_context);
        fp.set_single_segment(params.single_segment);
        fp.set_print_special(false);
        fp.set_print_progress(false);
        fp.set_print_realtime(false);
        fp.set_print_timestamps(false);
        fp.set_temperature(params.temperature);
        fp.set_token_timestamps(params.word_timestamps);
        if !params.initial_prompt.is_empty() {
            fp.set_initial_prompt(&params.initial_prompt);
        }
        if params.max_len > 0 {
            fp.set_max_len(params.max_len);
        }

        let mut state = ctx.create_state().context("Failed to create state")?;
        let t0 = std::time::Instant::now();
        state.full(fp, pcm_data).context("Whisper transcription failed")?;
        let elapsed = t0.elapsed().as_secs_f64();

        let n = state.full_n_segments();
        let mut result = String::new();
        for i in 0..n {
            if let Some(segment) = state.get_segment(i) {
                if let Ok(text) = segment.to_str() {
                    if !result.is_empty() { result.push('\n'); }
                    result.push_str(text);
                }
            }
        }

        Ok((result, elapsed))
    }

    pub fn estimate_memory(&self) -> String {
        match std::fs::metadata(&self.model_path) {
            Ok(meta) => {
                let mb = meta.len() as f64 / (1024.0 * 1024.0);
                format!("Model: {:.0} MB", mb)
            }
            Err(_) => String::new(),
        }
    }
}

// SAFETY: WhisperEngine is always accessed through Arc<Mutex<>>, serializing
// all access. whisper.cpp is safe to move between threads when access is serialized.
unsafe impl Send for WhisperEngine {}

#[cfg(test)]
mod tests {
    use super::*;

    // ── model_path ─────────────────────────────────────────────────────────

    #[test]
    fn test_model_path_default() {
        let path = model_path("tiny", "models");
        assert_eq!(path, "models/ggml-tiny.bin");
    }

    #[test]
    fn test_model_path_custom_dir() {
        let path = model_path("base", "/tmp/whisper");
        assert_eq!(path, "/tmp/whisper/ggml-base.bin");
    }

    #[test]
    fn test_model_path_various_names() {
        assert_eq!(
            model_path("medium", "my_models"),
            "my_models/ggml-medium.bin"
        );
        assert_eq!(
            model_path("large-v3", "test/models"),
            "test/models/ggml-large-v3.bin"
        );
    }

    // ── dict_path ───────────────────────────────────────────────────────────

    #[test]
    fn test_dict_path_default() {
        let path = dict_path("en_frequency.txt", "dicts");
        assert_eq!(path, "dicts/en_frequency.txt");
    }

    #[test]
    fn test_dict_path_custom_dir() {
        let path = dict_path("my_dict.txt", "/data/dictionaries");
        assert_eq!(path, "/data/dictionaries/my_dict.txt");
    }

    // ── model_exists / dict_exists ──────────────────────────────────────────

    #[test]
    fn test_model_exists_true() {
        let dir = std::env::temp_dir().join("whisper-gui-test-models");
        let _ = std::fs::create_dir_all(&dir);
        let model_file = dir.join("ggml-tiny.bin");
        std::fs::write(&model_file, b"dummy model").expect("write model");

        let dir_str = dir.to_str().expect("utf-8");
        assert!(model_exists("tiny", dir_str));

        let _ = std::fs::remove_file(&model_file);
        let _ = std::fs::remove_dir(&dir);
    }

    #[test]
    fn test_model_exists_false() {
        let dir = std::env::temp_dir().join("whisper-gui-test-models-missing");
        let _ = std::fs::create_dir_all(&dir);
        let dir_str = dir.to_str().expect("utf-8");
        assert!(!model_exists("nonexistent", dir_str));
        let _ = std::fs::remove_dir(&dir);
    }

    #[test]
    fn test_dict_exists_true() {
        let dir = std::env::temp_dir().join("whisper-gui-test-dicts");
        let _ = std::fs::create_dir_all(&dir);
        let dict_file = dir.join("test_dict.txt");
        std::fs::write(&dict_file, b"dummy dict").expect("write dict");

        let dir_str = dir.to_str().expect("utf-8");
        assert!(dict_exists("test_dict.txt", dir_str));

        let _ = std::fs::remove_file(&dict_file);
        let _ = std::fs::remove_dir(&dir);
    }

    #[test]
    fn test_dict_exists_false() {
        let dir = std::env::temp_dir().join("whisper-gui-test-dicts-missing");
        let _ = std::fs::create_dir_all(&dir);
        let dir_str = dir.to_str().expect("utf-8");
        assert!(!dict_exists("missing.txt", dir_str));
        let _ = std::fs::remove_dir(&dir);
    }

    // ── TranscribeParams::default ──────────────────────────────────────────

    #[test]
    fn test_transcribe_params_default() {
        let params = TranscribeParams::default();
        assert_eq!(params.language, "auto");
        assert!(params.n_threads.is_none());
        assert_eq!(params.temperature, 0.0);
        assert_eq!(params.beam_size, 5);
        assert_eq!(params.best_of, 5);
        assert!(!params.no_context);
        assert!(!params.single_segment);
        assert!(!params.word_timestamps);
        assert!(params.initial_prompt.is_empty());
        assert_eq!(params.max_len, 0);
    }

    #[test]
    fn test_transcribe_params_default_consistency() {
        let a = TranscribeParams::default();
        let b = TranscribeParams::default();
        assert_eq!(a.language, b.language);
        assert_eq!(a.temperature, b.temperature);
        assert_eq!(a.beam_size, b.beam_size);
    }
}