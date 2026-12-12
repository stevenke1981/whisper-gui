use crate::commands::log::log_append;
use slint::{ComponentHandle as _, SharedString};

pub fn setup(ui: &crate::AppWindow) {
    let ui_weak = ui.as_weak();

    ui.global::<crate::AppState>().on_correct_text({
        let ui_weak = ui_weak.clone();

        move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            let state = ui.global::<crate::AppState>();

            let text = state.get_transcribed_text().to_string();
            if text.trim().is_empty() {
                state.set_status(SharedString::from("沒有文字可校正"));
                return;
            }

            let language = state.get_settings().language.to_string();
            let is_zh = state.get_is_zh();
            state.set_is_processing(true);
            state.set_status(SharedString::from(if is_zh {
                "校正中..."
            } else {
                "Correcting..."
            }));

            let ui_weak2 = ui_weak.clone();

            let lt_enabled_corr =
                state.get_settings().languagetool_enabled;
            std::thread::spawn(move || {
                let result =
                    crate::correction::correct_text(
                        &text,
                        &language,
                        lt_enabled_corr,
                    );
                let corrected = result.text.clone();
                let summary = result.log_line(is_zh);

                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = ui_weak2.upgrade() {
                        let state =
                            ui.global::<crate::AppState>();
                        state.set_transcribed_text(
                            SharedString::from(corrected),
                        );
                        log_append(&state, &summary);
                        state.set_status(
                            SharedString::from(summary),
                        );
                        state.set_is_processing(false);
                    }
                });
            });
        }
    });
}
