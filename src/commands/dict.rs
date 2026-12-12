use crate::whisper;
use slint::{ComponentHandle as _, SharedString};

pub fn setup(ui: &crate::AppWindow) {
    let ui_weak = ui.as_weak();

    ui.global::<crate::AppState>().on_check_dict_exists({
        let ui_weak = ui_weak.clone();
        move || {
            let exists =
                whisper::dict_exists("en_frequency.txt", "dicts");
            if let Some(ui) = ui_weak.upgrade() {
                ui.global::<crate::AppState>()
                    .set_dict_en_exists(exists);
            }
        }
    });

    ui.global::<crate::AppState>().on_download_dict({
        let ui_weak = ui_weak.clone();
        move |dict_id: SharedString| {
            let id = dict_id.to_string();
            let ui_weak2 = ui_weak.clone();

            if let Some(ui) = ui_weak.upgrade() {
                let state = ui.global::<crate::AppState>();
                state.set_dict_en_downloading(true);
                state.set_status(SharedString::from(format!(
                    "⬇ 下載 {} 字典檔中，請稍候…",
                    id
                )));
            }

            std::thread::spawn(move || {
                let result =
                    whisper::download_dict(&id, "dicts");
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = ui_weak2.upgrade() {
                        let state =
                            ui.global::<crate::AppState>();
                        state.set_dict_en_downloading(false);
                        match result {
                            Ok(path) => {
                                state.set_dict_en_exists(true);
                                state.set_status(
                                    SharedString::from(format!(
                                        "✓ 字典檔下載完成：{}",
                                        path
                                    )),
                                );
                            }
                            Err(e) => {
                                state.set_status(
                                    SharedString::from(format!(
                                        "字典下載失敗：{}",
                                        e
                                    )),
                                );
                            }
                        }
                    }
                });
            });
        }
    });
}
