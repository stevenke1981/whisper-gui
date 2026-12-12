use crate::config::AppConfig;
use slint::ComponentHandle as _;
use std::cell::RefCell;
use std::rc::Rc;

pub fn setup(ui: &crate::AppWindow, config: Rc<RefCell<AppConfig>>) {
    let ui_weak = ui.as_weak();

    ui.global::<crate::AppState>().on_save_settings({
        let config = config.clone();
        let ui_weak = ui_weak.clone();

        move || {
            if let Some(ui) = ui_weak.upgrade() {
                let mut cfg = config.borrow_mut();
                crate::config_sync::collect_ui_to_config(&ui, &mut cfg);
                if let Err(e) = cfg.save() {
                    eprintln!("Failed to save config: {}", e);
                }
            }
        }
    });

    ui.global::<crate::AppState>().on_load_settings({
        let config = config.clone();
        let ui_weak = ui_weak.clone();

        move || {
            if let Ok(cfg) = AppConfig::load() {
                if let Some(ui) = ui_weak.upgrade() {
                    crate::config_sync::apply_config_to_ui(&ui, &cfg);
                }
                *config.borrow_mut() = cfg;
            }
        }
    });
}
