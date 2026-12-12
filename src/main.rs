#![cfg_attr(windows, windows_subsystem = "windows")]

mod audio_decode;
mod commands;
mod config;
mod config_sync;
mod audio;
mod correction;
mod hotkeys;
mod opencc;
mod send;
mod whisper;

slint::include_modules!();

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

fn main() {
    std::panic::set_hook(Box::new(|info| {
        let msg = info.to_string();
        eprintln!("PANIC: {}", msg);
        rfd::MessageDialog::new()
            .set_title("Whisper GUI - Fatal Crash")
            .set_description(&format!("應用程式崩潰：\n\n{}", msg))
            .set_level(rfd::MessageLevel::Error)
            .show();
    }));

    if let Err(e) = run() {
        let msg = format!("{:?}", e);
        eprintln!("Startup error: {}", msg);
        rfd::MessageDialog::new()
            .set_title("Whisper GUI - 啟動錯誤")
            .set_description(&format!("啟動失敗：\n\n{}", msg))
            .set_level(rfd::MessageLevel::Error)
            .show();
        std::process::exit(1);
    }
}

fn run() -> anyhow::Result<()> {
    let config = Rc::new(RefCell::new(config::AppConfig::load().unwrap_or_default()));
    let engine = Arc::new(Mutex::new(whisper::WhisperEngine::new()));
    let recorder = Rc::new(RefCell::new(audio::AudioRecorder::new()));
    let target_hwnd = Arc::new(Mutex::new(0isize));

    let ui = AppWindow::new()?;

    config_sync::apply_config_to_ui(&ui, &config.borrow());

    commands::setup_commands(&ui, engine, recorder, config, target_hwnd.clone());

    // Auto-load model 100 ms after event loop starts
    let ui_weak_init = ui.as_weak();
    let init_timer = slint::Timer::default();
    init_timer.start(
        slint::TimerMode::SingleShot,
        std::time::Duration::from_millis(100),
        move || {
            if let Some(ui) = ui_weak_init.upgrade() {
                ui.global::<AppState>().invoke_load_model();
            }
        },
    );

    // Global hotkeys (kept alive until window closes)
    if let Some((manager, timer)) = hotkeys::setup(ui.as_weak(), target_hwnd.clone()) {
        let _hk_manager = manager; // kept alive by this binding
        let _hk_timer = timer;
    } else {
        eprintln!("[main] Hotkey system unavailable — running without hotkeys");
    }

    ui.run()?;
    Ok(())
}


