use crate::audio::AudioRecorder;
use crate::commands::log::log_append;
use crate::config::AppConfig;
use crate::whisper::WhisperEngine;
use crate::{opencc, whisper, send};
use slint::{ComponentHandle as _, SharedString};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

pub fn setup(
    ui: &crate::AppWindow,
    engine: Arc<Mutex<WhisperEngine>>,
    recorder: Rc<RefCell<AudioRecorder>>,
    config: Rc<RefCell<AppConfig>>,
    target_hwnd: Arc<Mutex<isize>>,
) {
    let ui_weak = ui.as_weak();

    ui.global::<crate::AppState>().on_start_recording({
        let ui_weak = ui_weak.clone();
        let recorder = recorder.clone();

        move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            let state = ui.global::<crate::AppState>();

            if recorder.borrow().is_recording() {
                return;
            }

            match recorder.borrow_mut().start_recording() {
                Ok(()) => {
                    state.set_is_recording(true);
                    state.set_status(SharedString::from("錄音中..."));
                    state.set_process_log(SharedString::from(""));
                }
                Err(e) => {
                    state
                        .set_status(SharedString::from(format!("錄音錯誤: {}", e)));
                }
            }
        }
    });

    ui.global::<crate::AppState>().on_stop_recording({
        let ui_weak = ui_weak.clone();
        let recorder = recorder.clone();
        let engine = engine.clone();
        let config = config.clone();
        let target_hwnd = target_hwnd.clone();

        move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            let state = ui.global::<crate::AppState>();
            state.set_is_recording(false);
            state.set_is_processing(true);

            let audio_data = recorder.borrow_mut().stop_recording();

            if audio_data.is_empty() {
                state.set_status(SharedString::from("未錄製到音訊"));
                state.set_is_processing(false);
                return;
            }

            if !engine
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .is_loaded()
            {
                state.set_status(SharedString::from("尚未載入模型，請先載入"));
                state.set_is_processing(false);
                return;
            }

            let duration_secs = audio_data.len() as f64 / 16000.0;
            let samples = audio_data.len();
            log_append(
                &state,
                &format!(
                    "音訊 {:.2}s ({} 樣本)，等待引擎鎖...",
                    duration_secs, samples
                ),
            );
            state.set_status(SharedString::from(format!(
                "音訊 {:.1}s，等待 Whisper 引擎...",
                duration_secs
            )));

            let language = state.get_settings().language.to_string();
            let send_mode = config.borrow().send_mode.clone();
            let http_url = config.borrow().http_url.clone();
            let output_dir = config.borrow().output_dir.clone();
            let hwnd =
                *target_hwnd.lock().unwrap_or_else(|e| e.into_inner());
            let correction_enabled = config.borrow().correction_enabled;
            let lt_enabled = state.get_settings().languagetool_enabled;
            let gain_enabled = state.get_settings().gain_enabled;
            let gain_level = state.get_gain_level();
            let opencc_mode = state.get_opencc_mode().to_string();
            let is_zh = state.get_is_zh();
            let t_params = whisper::TranscribeParams {
                language: language.clone(),
                n_threads: None,
                temperature: state.get_whisper_temperature(),
                beam_size: state.get_whisper_beam_size().round() as i32,
                best_of: state.get_whisper_best_of().round() as i32,
                no_context: state.get_whisper_no_context(),
                single_segment: state.get_whisper_single_segment(),
                word_timestamps: state.get_whisper_word_timestamps(),
                initial_prompt: state.get_whisper_initial_prompt().to_string(),
                max_len: state.get_whisper_max_len().round() as i32,
            };
            let ui_weak2 = ui_weak.clone();
            let engine2 = engine.clone();

            // Apply recording gain before handing audio to Whisper
            let audio_data = if gain_enabled && gain_level > 1.0 {
                crate::audio::apply_gain(audio_data, gain_level)
            } else {
                audio_data
            };

            // Save WAV to output directory (non-blocking, best-effort)
            match crate::audio::save_wav(&audio_data, &output_dir) {
                Ok(wav_path) => {
                    log_append(&state, &format!("音訊已儲存：{}", wav_path))
                }
                Err(e) => log_append(
                    &state,
                    &format!("音訊儲存失敗：{}", e),
                ),
            }

            std::thread::spawn(move || {
                let t_total = std::time::Instant::now();

                // Acquire engine lock — measure wait time
                let t_lock = std::time::Instant::now();
                let guard =
                    engine2.lock().unwrap_or_else(|e| e.into_inner());
                let lock_ms = t_lock.elapsed().as_millis();

                // Notify UI: lock acquired, inference starting
                {
                    let ui_w = ui_weak2.clone();
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(ui) = ui_w.upgrade() {
                            let state =
                                ui.global::<crate::AppState>();
                            log_append(
                                &state,
                                &format!(
                                    "引擎就緒（等鎖 {}ms），開始 Whisper 辨識...",
                                    lock_ms
                                ),
                            );
                            state.set_status(SharedString::from(format!(
                                "Whisper 辨識中... (等鎖 {}ms)",
                                lock_ms
                            )));
                        }
                    });
                }

                let t_infer = std::time::Instant::now();
                let result = guard.transcribe_pcm(&audio_data, &t_params);
                let infer_ms = t_infer.elapsed().as_millis();
                let total_ms = t_total.elapsed().as_millis();
                drop(guard);

                // Auto-correct in background thread (before UI update) if enabled
                let (result, correction_log) = match result {
                    Ok((text, elapsed)) if correction_enabled => {
                        let cr = crate::correction::correct_text(
                            &text, &language, lt_enabled,
                        );
                        let log = cr.log_line(is_zh);
                        (Ok((cr.text, elapsed)), Some(log))
                    }
                    other => (other, None),
                };

                // OpenCC conversion (s2twp / t2sp)
                let result = match result {
                    Ok((text, elapsed)) if !opencc_mode.is_empty() => Ok((
                        opencc::apply_mode(&text, &opencc_mode),
                        elapsed,
                    )),
                    other => other,
                };

                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = ui_weak2.upgrade() {
                        let state = ui.global::<crate::AppState>();
                        match result {
                            Ok((ref text, elapsed)) => {
                                state.set_transcribed_text(
                                    SharedString::from(text.clone()),
                                );

                                let send_result = send::send_text(
                                    text,
                                    &send_mode,
                                    &http_url,
                                    &output_dir,
                                    hwnd,
                                );
                                let send_msg = match &send_result {
                                    Ok(s) => s.clone(),
                                    Err(e) => {
                                        format!("傳送錯誤: {}", e)
                                    }
                                };

                                log_append(
                                    &state,
                                    &format!(
                                        "完成：辨識 {:.2}s | 推論 {}ms | 總計 {}ms | 音訊 {:.2}s | {}",
                                        elapsed,
                                        infer_ms,
                                        total_ms,
                                        duration_secs,
                                        send_msg
                                    ),
                                );
                                if let Some(ref log) = correction_log {
                                    log_append(&state, log);
                                }
                                state.set_status(SharedString::from(format!(
                                    "完成 辨識:{:.1}s（音訊:{:.1}s  推論:{}ms）→ {}",
                                    elapsed,
                                    duration_secs,
                                    infer_ms,
                                    send_msg
                                )));
                            }
                            Err(ref e) => {
                                let msg =
                                    format!("辨識錯誤: {}", e);
                                log_append(&state, &msg);
                                state.set_status(
                                    SharedString::from(msg),
                                );
                            }
                        }
                        state.set_is_processing(false);
                    }
                });
            });
        }
    });

    ui.global::<crate::AppState>().on_transcribe_file({
        let ui_weak = ui_weak.clone();
        let engine = engine.clone();
        let config = config.clone();
        let target_hwnd = target_hwnd.clone();

        move |_path: SharedString| {
            let Some(ui) = ui_weak.upgrade() else { return };
            let state = ui.global::<crate::AppState>();

            let path = rfd::FileDialog::new()
                .add_filter("Audio", &["wav", "mp3", "m4a", "flac", "ogg"])
                .pick_file();

            match path {
                Some(file_path) => {
                    if !engine
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .is_loaded()
                    {
                        state.set_status(SharedString::from(
                            "尚未載入模型，請先載入",
                        ));
                        return;
                    }
                    let path_str =
                        file_path.to_string_lossy().to_string();
                    state.set_is_processing(true);
                    state.set_status(SharedString::from("轉錄檔案中..."));

                    let engine2 = engine.clone();
                    let config2 = config.clone();
                    let hwnd2 = target_hwnd.clone();
                    let ui_weak2 = ui_weak.clone();

                    // Capture all UI state before spawning the thread
                    let language =
                        state.get_settings().language.to_string();
                    let send_mode = config2.borrow().send_mode.clone();
                    let http_url = config2.borrow().http_url.clone();
                    let output_dir = config2.borrow().output_dir.clone();
                    let hwnd = *hwnd2
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
                    let correction_enabled =
                        config2.borrow().correction_enabled;
                    let lt_enabled =
                        state.get_settings().languagetool_enabled;
                    let gain_enabled =
                        state.get_settings().gain_enabled;
                    let gain_level = state.get_gain_level();
                    let opencc_mode =
                        state.get_opencc_mode().to_string();
                    let t_params = whisper::TranscribeParams {
                        language: language.clone(),
                        n_threads: None,
                        temperature: state.get_whisper_temperature(),
                        beam_size: state.get_whisper_beam_size().round() as i32,
                        best_of: state.get_whisper_best_of().round() as i32,
                        no_context: state.get_whisper_no_context(),
                        single_segment: state.get_whisper_single_segment(),
                        word_timestamps: state.get_whisper_word_timestamps(),
                        initial_prompt: state.get_whisper_initial_prompt().to_string(),
                        max_len: state.get_whisper_max_len().round() as i32,
                    };

                    std::thread::spawn(move || {
                        let t_start = std::time::Instant::now();

                        // Hold the engine lock for the full transcription
                        let eng = engine2
                            .lock()
                            .unwrap_or_else(|e| e.into_inner());
                        let result = transcribe_file(
                            &eng,
                            &path_str,
                            &language,
                            gain_enabled,
                            gain_level,
                            correction_enabled,
                            lt_enabled,
                            &opencc_mode,
                            &send_mode,
                            &http_url,
                            &output_dir,
                            hwnd,
                            &t_params,
                        );
                        let elapsed =
                            t_start.elapsed().as_secs_f64();
                        drop(eng);

                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(ui) = ui_weak2.upgrade() {
                                let state =
                                    ui.global::<crate::AppState>();
                                match result {
                                    Ok(text) => {
                                        state.set_transcribed_text(
                                            SharedString::from(
                                                text.clone(),
                                            ),
                                        );
                                        state.set_status(
                                            SharedString::from(format!(
                                                "轉錄完成（{:.1}s）",
                                                elapsed
                                            )),
                                        );
                                        log_append(
                                            &state,
                                            &format!(
                                                "檔案轉錄完成：{:.2}s",
                                                elapsed
                                            ),
                                        );
                                    }
                                    Err(e) => {
                                        let msg = format!(
                                            "轉錄錯誤: {}",
                                            e
                                        );
                                        log_append(&state, &msg);
                                        state.set_status(
                                            SharedString::from(msg),
                                        );
                                    }
                                }
                                state.set_is_processing(false);
                            }
                        });
                    });
                }
                None => {
                    state.set_status(SharedString::from("No file selected"));
                }
            }
        }
    });
}

/// Transcribe an audio file by decoding it to PCM, running Whisper,
/// applying corrections / OpenCC if enabled, and sending the result.
fn transcribe_file(
    engine: &WhisperEngine,
    file_path: &str,
    language: &str,
    gain_enabled: bool,
    gain_level: f32,
    correction_enabled: bool,
    lt_enabled: bool,
    opencc_mode: &str,
    send_mode: &crate::config::SendMode,
    http_url: &str,
    output_dir: &str,
    hwnd: isize,
    t_params: &whisper::TranscribeParams,
) -> anyhow::Result<String> {
    // 1. Decode the audio file to 16 kHz mono PCM
    let pcm = crate::audio_decode::decode_audio_file(file_path)?;

    // 2. Apply recording gain if enabled (boost quiet recordings)
    let pcm = if gain_enabled && gain_level > 1.0 {
        crate::audio::apply_gain(pcm, gain_level)
    } else {
        pcm
    };

    // 3. Transcribe with Whisper
    let (text, _elapsed) = engine.transcribe_pcm(&pcm, t_params)?;

    // 4. Auto-correct if enabled
    let text = if correction_enabled {
        crate::correction::correct_text(&text, language, lt_enabled).text
    } else {
        text
    };

    // 5. OpenCC conversion (s2twp / t2sp)
    let text = if !opencc_mode.is_empty() {
        crate::opencc::apply_mode(&text, opencc_mode)
    } else {
        text
    };

    // 6. Send via the configured send mode
    send::send_text(&text, send_mode, http_url, output_dir, hwnd)?;

    Ok(text)
}
