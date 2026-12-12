use crate::whisper;
use crate::whisper::WhisperEngine;
use slint::{ComponentHandle as _, SharedString};
use std::sync::{Arc, Mutex};

pub fn setup(ui: &crate::AppWindow, engine: Arc<Mutex<WhisperEngine>>) {
    let ui_weak = ui.as_weak();

    ui.global::<crate::AppState>().on_preset_model_selected({
        let ui_weak = ui_weak.clone();

        move |model_name: SharedString| {
            let Some(ui) = ui_weak.upgrade() else { return };
            let state = ui.global::<crate::AppState>();
            let mut settings = state.get_settings();
            settings.model_path =
                SharedString::from(format!("models/ggml-{}.bin", model_name));
            state.set_settings(settings);
        }
    });

    ui.global::<crate::AppState>().on_load_model({
        let ui_weak = ui_weak.clone();
        let engine = engine.clone();

        move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            let state = ui.global::<crate::AppState>();
            let model_path = state.get_settings().model_path.to_string();
            let gpu_enabled = state.get_settings().gpu_enabled;

            state.set_is_processing(true);

            if std::path::Path::new(&model_path).exists() {
                state.set_status(SharedString::from(format!(
                    "載入模型中: {}…",
                    model_path
                )));

                let engine2 = engine.clone();
                let ui_weak2 = ui_weak.clone();

                // Run model loading on a background thread to avoid UI freeze
                std::thread::spawn(move || {
                    let result = {
                        let mut eng =
                            engine2.lock().unwrap_or_else(|e| e.into_inner());
                        eng.load_model(&model_path, gpu_enabled)
                    };

                    // Gather display info while holding lock briefly
                    let (name, memory, backend) = {
                        let eng =
                            engine2.lock().unwrap_or_else(|e| e.into_inner());
                        (
                            eng.model_name().to_string(),
                            eng.estimate_memory(),
                            eng.backend_label().to_string(),
                        )
                    };

                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(ui) = ui_weak2.upgrade() {
                            let state = ui.global::<crate::AppState>();
                            match result {
                                Ok(()) => {
                                    state.set_status(SharedString::from(format!(
                                        "模型已載入: {} [{}]",
                                        name, backend
                                    )));
                                    state
                                        .set_memory_usage(SharedString::from(memory));
                                    state
                                        .set_gpu_usage(SharedString::from(backend));
                                }
                                Err(e) => {
                                    state.set_status(SharedString::from(format!(
                                        "載入模型失敗: {}",
                                        e
                                    )));
                                }
                            }
                            state.set_is_processing(false);
                        }
                    });
                });
            } else {
                let model_name =
                    extract_model_name_from_path(&model_path);
                let ui_weak2 = ui_weak.clone();

                state.set_status(SharedString::from(format!(
                    "⬇ 下載 {} 模型中（請稍候）…",
                    model_name
                )));

                std::thread::spawn(move || {
                    match whisper::download_model(&model_name, "models") {
                        Ok(_) => {
                            let _ = slint::invoke_from_event_loop(move || {
                                if let Some(ui) = ui_weak2.upgrade() {
                                    ui.global::<crate::AppState>()
                                        .invoke_load_model();
                                }
                            });
                        }
                        Err(e) => {
                            let msg = e.to_string();
                            let _ = slint::invoke_from_event_loop(move || {
                                if let Some(ui) = ui_weak2.upgrade() {
                                    let state =
                                        ui.global::<crate::AppState>();
                                    state.set_status(SharedString::from(
                                        format!("下載失敗: {}", msg),
                                    ));
                                    state.set_is_processing(false);
                                }
                            });
                        }
                    }
                });
            }
        }
    });

    ui.global::<crate::AppState>().on_select_model_file({
        let ui_weak = ui_weak.clone();

        move || {
            let path = rfd::FileDialog::new()
                .add_filter("Whisper Model", &["bin", "ggml"])
                .pick_file();

            if let Some(file_path) = path {
                let Some(ui) = ui_weak.upgrade() else { return };
                let state = ui.global::<crate::AppState>();
                let mut settings = state.get_settings();
                settings.model_path =
                    file_path.to_string_lossy().to_string().into();
                state.set_settings(settings);
            }
        }
    });

    ui.global::<crate::AppState>().on_download_model({
        let ui_weak = ui_weak.clone();

        move |model_name: SharedString| {
            let model_name_str = model_name.to_string();
            let ui_weak2 = ui_weak.clone();

            // Skip if model file already exists
            if whisper::model_exists(&model_name_str, "models") {
                if let Some(ui) = ui_weak.upgrade() {
                    ui.global::<crate::AppState>()
                        .set_status(SharedString::from(format!(
                            "✓ {} 模型已存在，直接載入",
                            model_name_str
                        )));
                    ui.global::<crate::AppState>().invoke_load_model();
                }
                return;
            }

            if let Some(ui) = ui_weak.upgrade() {
                let state = ui.global::<crate::AppState>();
                state.set_is_processing(true);
                state.set_status(SharedString::from(format!(
                    "⬇ 下載 {} 模型中（請稍候）…",
                    model_name_str
                )));
            }

            std::thread::spawn(move || {
                match whisper::download_model(&model_name_str, "models") {
                    Ok(path) => {
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(ui) = ui_weak2.upgrade() {
                                let state =
                                    ui.global::<crate::AppState>();
                                state.set_status(SharedString::from(
                                    format!("✓ 下載完成：{}", path),
                                ));
                                state.set_is_processing(false);
                                ui.global::<crate::AppState>()
                                    .invoke_load_model();
                            }
                        });
                    }
                    Err(e) => {
                        let msg = e.to_string();
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(ui) = ui_weak2.upgrade() {
                                let state =
                                    ui.global::<crate::AppState>();
                                state.set_status(SharedString::from(
                                    format!("下載失敗: {}", msg),
                                ));
                                state.set_is_processing(false);
                            }
                        });
                    }
                }
            });
        }
    });

    ui.global::<crate::AppState>().on_check_model_exists({
        let ui_weak = ui_weak.clone();
        move |model_name: SharedString| {
            let exists =
                whisper::model_exists(&model_name.to_string(), "models");
            if let Some(ui) = ui_weak.upgrade() {
                ui.global::<crate::AppState>()
                    .set_download_model_exists(exists);
            }
        }
    });
}

/// Extract the model name (without "ggml-" prefix) from a file path.
fn extract_model_name_from_path(path: &str) -> String {
    std::path::Path::new(path)
        .file_stem()
        .and_then(|s| s.to_str())
        .and_then(|s| s.strip_prefix("ggml-"))
        .unwrap_or("tiny")
        .to_string()
}
