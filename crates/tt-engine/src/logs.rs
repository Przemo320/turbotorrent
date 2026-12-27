use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::types::LogEntry;

const MAX_LOG_ENTRIES: usize = 500;

static LOG_SEQ: AtomicU64 = AtomicU64::new(1);

fn ring() -> &'static Mutex<VecDeque<LogEntry>> {
    static RING: OnceLock<Mutex<VecDeque<LogEntry>>> = OnceLock::new();
    RING.get_or_init(|| Mutex::new(VecDeque::with_capacity(MAX_LOG_ENTRIES)))
}

pub fn push_log(level: &str, target: &str, message: impl Into<String>) {
    let msg = message.into();
    if msg.trim().is_empty() {
        return;
    }
    let timestamp_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let entry = LogEntry {
        id: LOG_SEQ.fetch_add(1, Ordering::Relaxed),
        timestamp_ms,
        level: level.to_ascii_uppercase(),
        target: target.to_string(),
        message: msg,
    };
    if let Ok(mut guard) = ring().lock() {
        if guard.len() >= MAX_LOG_ENTRIES {
            guard.pop_front();
        }
        guard.push_back(entry);
    }
}

pub fn list_logs(after_id: Option<u64>) -> Vec<LogEntry> {
    let Ok(guard) = ring().lock() else {
        return Vec::new();
    };
    match after_id {
        Some(min_id) => guard.iter().filter(|e| e.id > min_id).cloned().collect(),
        None => guard.iter().cloned().collect(),
    }
}

pub fn format_logs_text() -> String {
    let entries = list_logs(None);
    let mut out = String::with_capacity(entries.len() * 96);
    for e in entries {
        out.push_str(&format!(
            "[{}] [{}] [{}] {}\n",
            e.timestamp_ms, e.level, e.target, e.message
        ));
    }
    out
}
