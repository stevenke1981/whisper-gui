// Command submodules — each registers a group of Slint callbacks.
pub(crate) mod model;
pub(crate) mod record;
pub(crate) mod settings;
pub(crate) mod correction;
pub(crate) mod send;
pub(crate) mod dict;
pub(crate) mod log;

use crate::audio::AudioRecorder;
use crate::config::AppConfig;
use crate::whisper::WhisperEngine;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

/// Register all Slint UI callbacks.
///
/// Signature must stay in sync with the call in `main.rs`.
pub fn setup_commands(
    ui: &crate::AppWindow,
    engine: Arc<Mutex<WhisperEngine>>,
    recorder: Rc<RefCell<AudioRecorder>>,
    config: Rc<RefCell<AppConfig>>,
    target_hwnd: Arc<Mutex<isize>>,
) {
    model::setup(ui, engine.clone());
    record::setup(
        ui,
        engine,
        recorder,
        config.clone(),
        target_hwnd.clone(),
    );
    settings::setup(ui, config.clone());
    correction::setup(ui);
    send::setup(ui, config, target_hwnd);
    dict::setup(ui);
}
