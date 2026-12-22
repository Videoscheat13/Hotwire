//! How long each runner has been open, and when it was last started. Kept in played.json.

use crate::core as c;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::process::Child;
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
pub struct Played {
    pub secs: u64,
    /// When it was last started, in seconds since 1970.
    pub last: u64,
}

type Table = BTreeMap<String, Played>;

/// None until played.json has been read.
static TABLE: Mutex<Option<Table>> = Mutex::new(None);

/// The key of one of Hotwire's own runners. Other runners use the key they have in others.json.
pub fn own_key(l: c::Layer) -> String {
    format!("hotwire:{}", l.key())
}

fn with<R>(f: impl FnOnce(&mut Table) -> R) -> R {
    let mut t = TABLE.lock().unwrap_or_else(|e| e.into_inner());
    f(t.get_or_insert_with(|| fs::read_to_string(c::app_dir().join("played.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()))
}

fn change(key: &str, f: impl FnOnce(&mut Played)) {
    with(|t| {
        f(t.entry(key.into()).or_default());
        let _ = fs::create_dir_all(c::app_dir());
        if let Ok(s) = serde_json::to_string_pretty(t) {
            let _ = fs::write(c::app_dir().join("played.json"), s);
        }
    });
}

/// Waits until `child` ends and counts the time. Saved every minute, so closing Hotwire
/// while the game runs loses a minute at most. Blocks: runs on a worker thread.
pub fn watch(key: &str, child: &mut Child) -> Option<i32> {
    let now = c::secs(SystemTime::now());
    change(key, |p| p.last = now);
    let start = Instant::now();
    let mut saved = 0;
    loop {
        let end = match child.try_wait() {
            Ok(None) => None,
            Ok(Some(s)) => Some(s.code()),
            Err(_) => Some(None),
        };
        let secs = start.elapsed().as_secs();
        if end.is_some() || secs >= saved + 60 {
            change(key, |p| p.secs += secs - saved);
            saved = secs;
        }
        if let Some(code) = end {
            return code;
        }
        thread::sleep(Duration::from_millis(500));
    }
}

/// "Played 3 h 20 min  ·  last started 2 days ago", or None if it was never started.
pub fn line(key: &str) -> Option<String> {
    with(|t| t.get(key).copied()).map(text)
}

fn text(p: Played) -> String {
    let ago = c::ago(UNIX_EPOCH + Duration::from_secs(p.last));
    match p.secs {
        0..=59 => format!("Last started {ago}"),
        60..=3599 => format!("Played {} min  ·  last started {ago}", p.secs / 60),
        s => format!("Played {} h {} min  ·  last started {ago}", s / 3600, s % 3600 / 60),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_how_long() {
        let last = c::secs(SystemTime::now());
        assert_eq!(text(Played { secs: 12, last }), "Last started just now");
        assert_eq!(text(Played { secs: 125, last }), "Played 2 min  ·  last started just now");
        assert_eq!(text(Played { secs: 12_000, last: last - 7200 }), "Played 3 h 20 min  ·  last started 2 hours ago");
    }
}
