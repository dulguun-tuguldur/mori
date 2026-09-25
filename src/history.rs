// ABOUTME: Connection history (history.json) and frecency scoring.
// ABOUTME: Frecency = use count weighted by how recently the host was last used.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::Context;
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

use crate::store::write_atomic;

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Usage {
    pub count: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_used: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct History {
    pub entries: BTreeMap<String, Usage>,
}

impl History {
    /// Loads history; a missing file means empty history.
    pub fn load(path: &Path) -> anyhow::Result<History> {
        if !path.exists() {
            return Ok(History::default());
        }
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("failed to read {}", path.display()))?;
        serde_json::from_str(&text).with_context(|| format!("failed to parse {}", path.display()))
    }

    /// Loads history, falling back to empty history if the file is corrupt.
    /// Returns the warning to show in that case: lost counts must never block connecting.
    pub fn load_or_empty(path: &Path) -> (History, Option<String>) {
        match History::load(path) {
            Ok(history) => (history, None),
            Err(err) => (
                History::default(),
                Some(format!("{err:#}; starting with empty history")),
            ),
        }
    }

    pub fn save(&self, path: &Path) -> anyhow::Result<()> {
        let text = serde_json::to_string_pretty(self).expect("history is always serializable");
        write_atomic(path, &text)
    }

    pub fn record(&mut self, host_id: &str, now: DateTime<Utc>) {
        let usage = self.entries.entry(host_id.to_string()).or_default();
        usage.count += 1;
        usage.last_used = Some(now);
    }

    /// Adds usage recorded elsewhere (shell history), keeping the later `last_used`.
    pub fn add_usage(&mut self, host_id: &str, usage: Usage) {
        let entry = self.entries.entry(host_id.to_string()).or_default();
        entry.count += usage.count;
        entry.last_used = entry.last_used.max(usage.last_used);
    }

    pub fn usage(&self, host_id: &str) -> Option<&Usage> {
        self.entries.get(host_id)
    }

    pub fn frecency(&self, host_id: &str, now: DateTime<Utc>) -> f64 {
        self.usage(host_id).map_or(0.0, |u| frecency(u, now))
    }

    /// Id of the host with the most recent `last_used`.
    pub fn last_used_host(&self) -> Option<&str> {
        self.entries
            .iter()
            .filter_map(|(id, u)| u.last_used.map(|t| (id, t)))
            .max_by_key(|(_, t)| *t)
            .map(|(id, _)| id.as_str())
    }

    /// Drops entries for hosts that no longer exist.
    pub fn retain_hosts(&mut self, exists: impl Fn(&str) -> bool) {
        self.entries.retain(|id, _| exists(id));
    }
}

pub fn frecency(usage: &Usage, now: DateTime<Utc>) -> f64 {
    let weight = match usage.last_used.map(|t| now - t) {
        Some(age) if age < Duration::hours(1) => 4.0,
        Some(age) if age < Duration::days(1) => 2.0,
        Some(age) if age < Duration::weeks(1) => 0.5,
        _ => 0.25,
    };
    f64::from(usage.count) * weight
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> DateTime<Utc> {
        text.parse().unwrap()
    }

    fn usage(count: u32, last_used: &str) -> Usage {
        Usage {
            count,
            last_used: Some(at(last_used)),
        }
    }

    #[test]
    fn frecency_weights_by_age() {
        let now = at("2026-09-25T12:00:00Z");
        assert_eq!(frecency(&usage(10, "2026-09-25T11:30:00Z"), now), 40.0);
        assert_eq!(frecency(&usage(10, "2026-09-25T11:00:00Z"), now), 20.0);
        assert_eq!(frecency(&usage(10, "2026-09-24T12:00:01Z"), now), 20.0);
        assert_eq!(frecency(&usage(10, "2026-09-24T12:00:00Z"), now), 5.0);
        assert_eq!(frecency(&usage(10, "2026-09-18T12:00:01Z"), now), 5.0);
        assert_eq!(frecency(&usage(10, "2026-09-18T12:00:00Z"), now), 2.5);
    }

    #[test]
    fn frecency_without_timestamp_uses_lowest_weight() {
        let u = Usage {
            count: 8,
            last_used: None,
        };
        assert_eq!(frecency(&u, Utc::now()), 2.0);
    }

    #[test]
    fn unknown_host_scores_zero() {
        assert_eq!(History::default().frecency("nope", Utc::now()), 0.0);
    }

    #[test]
    fn record_increments_and_stamps() {
        let mut history = History::default();
        let now = at("2026-09-25T12:00:00Z");
        history.record("A", now);
        history.record("A", now);
        assert_eq!(history.usage("A"), Some(&usage(2, "2026-09-25T12:00:00Z")));
    }

    #[test]
    fn add_usage_sums_counts_and_keeps_later_time() {
        let mut history = History::default();
        history.record("A", at("2026-09-25T12:00:00Z"));
        history.add_usage(
            "A",
            Usage {
                count: 5,
                last_used: Some(at("2026-09-01T00:00:00Z")),
            },
        );
        assert_eq!(history.usage("A"), Some(&usage(6, "2026-09-25T12:00:00Z")));

        history.add_usage(
            "B",
            Usage {
                count: 2,
                last_used: None,
            },
        );
        assert_eq!(
            history.usage("B"),
            Some(&Usage {
                count: 2,
                last_used: None
            })
        );
    }

    #[test]
    fn last_used_host_picks_latest() {
        let mut history = History::default();
        history.record("A", at("2026-09-25T09:00:00Z"));
        history.record("B", at("2026-09-25T11:00:00Z"));
        history.record("C", at("2026-09-25T10:00:00Z"));
        assert_eq!(history.last_used_host(), Some("B"));
    }

    #[test]
    fn retain_hosts_drops_unknown_ids() {
        let mut history = History::default();
        history.record("A", Utc::now());
        history.record("B", Utc::now());
        history.retain_hosts(|id| id == "A");
        assert!(history.usage("B").is_none());
        assert!(history.usage("A").is_some());
    }

    #[test]
    fn save_then_load() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state").join("history.json");
        let mut history = History::default();
        history.record("A", at("2026-09-25T12:00:00Z"));
        history.save(&path).unwrap();
        assert_eq!(History::load(&path).unwrap(), history);
    }

    #[test]
    fn corrupt_file_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history.json");
        std::fs::write(&path, "{not json").unwrap();
        assert!(History::load(&path).is_err());
    }

    #[test]
    fn load_or_empty_warns_on_corrupt_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history.json");
        std::fs::write(&path, "{not json").unwrap();
        let (history, warning) = History::load_or_empty(&path);
        assert_eq!(history, History::default());
        assert!(warning.unwrap().contains("starting with empty history"));
    }

    #[test]
    fn load_or_empty_is_silent_when_file_is_missing() {
        let (history, warning) = History::load_or_empty(Path::new("/nonexistent/history.json"));
        assert_eq!(history, History::default());
        assert_eq!(warning, None);
    }
}
