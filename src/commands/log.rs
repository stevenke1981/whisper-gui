use crate::AppState;
use slint::SharedString;

/// Append a timestamped log entry to the UI process log (newest at top, max 12 lines).
pub fn log_append(state: &AppState, msg: &str) {
    let now = chrono::Local::now().format("%H:%M:%S%.3f");
    let new_line = format!("[{}] {}", now, msg);
    let current = state.get_process_log().to_string();
    // Prepend so newest entry is always visible at top (no need to scroll)
    let combined = if current.is_empty() {
        new_line
    } else {
        format!("{}\n{}", new_line, current)
    };
    // Keep at most 12 lines to prevent unbounded growth
    let lines: Vec<&str> = combined.lines().collect();
    let kept = if lines.len() > 12 {
        lines[..12].join("\n")
    } else {
        combined
    };
    state.set_process_log(SharedString::from(kept));
}
