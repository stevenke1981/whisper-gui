//! Shared helpers for synchronizing between AppConfig (Rust) and AppState (Slint UI).
//!
//! These functions eliminate the 3-way duplication between:
//! 1. `main.rs::sync_config_to_ui`
//! 2. `commands.rs::on_load_settings`
//! 3. `commands.rs::on_save_settings`
//!
//! Any new config field must be added here in ONE place, not three.

use crate::config::AppConfig;
use slint::ComponentHandle;

/// Copy all fields from `AppConfig` to the Slint `Settings` struct and additional
/// `AppState` properties. Must be called from the UI thread.
pub fn apply_config_to_ui(ui: &crate::AppWindow, config: &AppConfig) {
    let state = ui.global::<crate::AppState>();
    let mut settings = state.get_settings();
    settings.model_path = config.model_path.clone().into();
    settings.language = config.language.clone().into();
    settings.send_mode = config.send_mode_str().to_string().into();
    settings.http_url = config.http_url.clone().into();
    settings.gpu_enabled = true; // always try GPU first; whisper-rs will fall back to CPU if unavailable
    settings.hotkey = config.hotkey.clone().into();
    settings.output_dir = config.output_dir.clone().into();
    settings.hotkey_toggle_enabled = config.hotkey_toggle_enabled;
    settings.hotkey_ptt_enabled = config.hotkey_ptt_enabled;
    settings.correction_enabled = config.correction_enabled;
    settings.gain_enabled = config.gain_enabled;
    settings.languagetool_enabled = config.languagetool_enabled;
    state.set_settings(settings);
    state.set_gain_level(config.gain_level);
    state.set_opencc_mode(config.opencc_mode.clone().into());

    // Whisper engine params
    state.set_whisper_temperature(config.temperature);
    state.set_whisper_beam_size(config.beam_size as f32);
    state.set_whisper_best_of(config.best_of as f32);
    state.set_whisper_no_context(config.no_context);
    state.set_whisper_single_segment(config.single_segment);
    state.set_whisper_word_timestamps(config.word_timestamps);
    state.set_whisper_initial_prompt(config.initial_prompt.clone().into());
    state.set_whisper_max_len(config.max_len as f32);

    // Model / language display
    state.set_current_model(extract_model_name(&config.model_path).into());
    state.set_current_language(config.language.clone().into());
    state.set_dict_en_exists(crate::whisper::dict_exists("en_frequency.txt", "dicts"));
}

/// Read all fields from Slint `AppState` back into `AppConfig`.
/// Must be called from the UI thread.
pub fn collect_ui_to_config(ui: &crate::AppWindow, config: &mut AppConfig) {
    let settings = ui.global::<crate::AppState>().get_settings();
    config.model_path = settings.model_path.to_string();
    config.language = settings.language.to_string();
    config.set_send_mode(&settings.send_mode);
    config.http_url = settings.http_url.to_string();
    config.gpu_enabled = settings.gpu_enabled;
    config.hotkey = settings.hotkey.to_string();
    config.output_dir = settings.output_dir.to_string();
    config.hotkey_toggle_enabled = settings.hotkey_toggle_enabled;
    config.hotkey_ptt_enabled = settings.hotkey_ptt_enabled;
    config.correction_enabled = settings.correction_enabled;
    config.languagetool_enabled = settings.languagetool_enabled;
    config.gain_enabled = settings.gain_enabled;
    config.gain_level = ui.global::<crate::AppState>().get_gain_level();
    config.opencc_mode = ui.global::<crate::AppState>().get_opencc_mode().to_string();

    let s = ui.global::<crate::AppState>();
    config.temperature = s.get_whisper_temperature();
    config.beam_size = s.get_whisper_beam_size().round() as i32;
    config.best_of = s.get_whisper_best_of().round() as i32;
    config.no_context = s.get_whisper_no_context();
    config.single_segment = s.get_whisper_single_segment();
    config.word_timestamps = s.get_whisper_word_timestamps();
    config.initial_prompt = s.get_whisper_initial_prompt().to_string();
    config.max_len = s.get_whisper_max_len().round() as i32;
}

fn extract_model_name(path: &str) -> &str {
    std::path::Path::new(path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("tiny")
}
