use crate::config::AppConfig;
use crate::send;
use slint::{ComponentHandle as _, SharedString};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

pub fn setup(
    ui: &crate::AppWindow,
    config: Rc<RefCell<AppConfig>>,
    target_hwnd: Arc<Mutex<isize>>,
) {
    let ui_weak = ui.as_weak();

    ui.global::<crate::AppState>().on_send_text({
        let ui_weak = ui_weak.clone();
        let config = config.clone();
        let target_hwnd = target_hwnd.clone();

        move |text: SharedString| {
            let cfg = config.borrow();
            let hwnd =
                *target_hwnd.lock().unwrap_or_else(|e| e.into_inner());
            match send::send_text(
                &text,
                &cfg.send_mode,
                &cfg.http_url,
                &cfg.output_dir,
                hwnd,
            ) {
                Ok(status) => {
                    if let Some(ui) = ui_weak.upgrade() {
                        ui.global::<crate::AppState>()
                            .set_status(SharedString::from(status));
                    }
                }
                Err(e) => {
                    if let Some(ui) = ui_weak.upgrade() {
                        ui.global::<crate::AppState>()
                            .set_status(SharedString::from(format!(
                                "Send error: {}",
                                e
                            )));
                    }
                }
            }
        }
    });
}
