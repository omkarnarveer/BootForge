// app_log.rs — Thread-safe timestamped diagnostic log buffer
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

static LOG_BUF: OnceLock<Mutex<Vec<String>>> = OnceLock::new();

fn store() -> &'static Mutex<Vec<String>> {
    LOG_BUF.get_or_init(|| Mutex::new(Vec::with_capacity(512)))
}

pub fn log(msg: impl AsRef<str>) {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    let h = (secs / 3600) % 24;
    let m = (secs / 60) % 60;
    let s = secs % 60;
    let line = format!("[{:02}:{:02}:{:02}] {}", h, m, s, msg.as_ref());
    if let Ok(mut guard) = store().lock() {
        if guard.len() >= 4000 { guard.remove(0); }
        guard.push(line);
    }
}

pub fn dump_all() -> String {
    if let Ok(guard) = store().lock() {
        guard.join("\r\n")
    } else {
        String::new()
    }
}

pub fn clear() {
    if let Ok(mut guard) = store().lock() {
        guard.clear();
    }
}
