//! Timing numbers for tests and `--diagnose`. Written as JSON lines to
//! `%LOCALAPPDATA%\gravesnip\metrics.jsonl`. Only timings, never content.

use std::io::Write;
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};

pub fn qpc() -> u64 {
    let mut v = 0i64;
    unsafe {
        let _ = QueryPerformanceCounter(&mut v);
    }
    v as u64
}

fn freq() -> f64 {
    let mut f = 0i64;
    unsafe {
        let _ = QueryPerformanceFrequency(&mut f);
    }
    f as f64
}

/// Milliseconds since a QPC value taken in any process on this machine.
pub fn qpc_ms_since(t0: u64) -> f64 {
    (qpc().saturating_sub(t0)) as f64 * 1000.0 / freq()
}

pub fn now_ms() -> u64 {
    (qpc() as f64 * 1000.0 / freq()) as u64
}

fn path() -> std::path::PathBuf {
    crate::app::data_dir().join("metrics.jsonl")
}

pub fn event(name: &str, fields: &[(&str, f64)]) {
    let mut m = serde_json::Map::new();
    m.insert("event".into(), name.into());
    m.insert("t".into(), now_ms().into());
    for (k, v) in fields {
        m.insert((*k).into(), serde_json::json!(v));
    }
    write(serde_json::Value::Object(m));
}

/// An event with fields of any JSON type (names, formats, HRESULTs).
pub fn record(name: &str, fields: serde_json::Value) {
    let mut m = match fields {
        serde_json::Value::Object(m) => m,
        _ => serde_json::Map::new(),
    };
    m.insert("event".into(), name.into());
    m.insert("t".into(), now_ms().into());
    write(serde_json::Value::Object(m));
}

pub fn note(name: &str, value: &str) {
    write(serde_json::json!({"event": name, "t": now_ms(), "value": value}));
}

fn write(v: serde_json::Value) {
    let p = path();
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    // Keep the file small: start over past 1 MB.
    if std::fs::metadata(&p)
        .map(|m| m.len() > 1 << 20)
        .unwrap_or(false)
    {
        let _ = std::fs::remove_file(&p);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&p)
    {
        let _ = writeln!(f, "{v}");
    }
}
