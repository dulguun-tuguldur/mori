// ABOUTME: Loads and saves the host inventory (hosts.toml).
// ABOUTME: Writes are atomic and deterministic so git diffs stay small.

use std::path::Path;

use anyhow::Context;
use serde::{Deserialize, Serialize};

use crate::model::Host;

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Inventory {
    #[serde(default, rename = "host")]
    pub hosts: Vec<Host>,
}

impl Inventory {
    pub fn parse(text: &str) -> Result<Inventory, toml::de::Error> {
        toml::from_str(text)
    }

    /// Serializes with hosts sorted by id.
    pub fn to_toml(&self) -> String {
        let mut sorted = self.clone();
        sorted.hosts.sort_by(|a, b| a.id.cmp(&b.id));
        toml::to_string(&sorted).expect("inventory is always serializable")
    }

    /// Loads the inventory; a missing file means an empty inventory.
    pub fn load(path: &Path) -> anyhow::Result<Inventory> {
        if !path.exists() {
            return Ok(Inventory::default());
        }
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("failed to read {}", path.display()))?;
        Inventory::parse(&text).with_context(|| format!("failed to parse {}", path.display()))
    }

    pub fn save(&self, path: &Path) -> anyhow::Result<()> {
        write_atomic(path, &self.to_toml())
    }
}

/// Writes `contents` to a temp file next to `path`, then renames it into place.
pub fn write_atomic(path: &Path, contents: &str) -> anyhow::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)
            .with_context(|| format!("failed to create {}", dir.display()))?;
    }
    let mut tmp_name = path.file_name().unwrap_or_default().to_os_string();
    tmp_name.push(".tmp");
    let tmp = path.with_file_name(tmp_name);
    {
        use std::io::Write;
        let mut file = std::fs::File::create(&tmp)
            .with_context(|| format!("failed to create {}", tmp.display()))?;
        file.write_all(contents.as_bytes())?;
        file.sync_all()?;
    }
    std::fs::rename(&tmp, path).with_context(|| format!("failed to replace {}", path.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::SourceData;
    use std::collections::BTreeMap;

    fn sample() -> Inventory {
        Inventory {
            hosts: vec![
                Host {
                    id: "02B".into(),
                    name: Some("gitlab-runner-3".into()),
                    tags: vec!["ci".into()],
                    src: BTreeMap::from([(
                        "vsphere".to_string(),
                        SourceData {
                            key: "vm-1234".into(),
                            ip: Some("10.10.20.31".into()),
                            ..SourceData::default()
                        },
                    )]),
                    ..Host::default()
                },
                Host {
                    id: "01A".into(),
                    notes: Some("old box".into()),
                    ..Host::default()
                },
            ],
        }
    }

    #[test]
    fn round_trips_through_toml() {
        let inventory = sample();
        let parsed = Inventory::parse(&inventory.to_toml()).unwrap();
        let mut expected = inventory.clone();
        expected.hosts.sort_by(|a, b| a.id.cmp(&b.id));
        assert_eq!(parsed, expected);
    }

    #[test]
    fn writes_hosts_sorted_by_id_with_nested_source_tables() {
        let text = sample().to_toml();
        let first = text.find("id = \"01A\"").unwrap();
        let second = text.find("id = \"02B\"").unwrap();
        assert!(first < second, "{text}");
        assert!(text.contains("[host.src.vsphere]"), "{text}");
    }

    #[test]
    fn parse_error_mentions_line() {
        let err = Inventory::parse("[[host]]\nid = \"x\"\nname = \n").unwrap_err();
        assert!(err.to_string().contains("line 3"), "{err}");
    }

    #[test]
    fn missing_file_is_empty() {
        let inventory = Inventory::load(Path::new("/nonexistent/mori/hosts.toml")).unwrap();
        assert!(inventory.hosts.is_empty());
    }

    #[test]
    fn save_then_load() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested").join("hosts.toml");
        sample().save(&path).unwrap();
        let loaded = Inventory::load(&path).unwrap();
        assert_eq!(loaded.hosts.len(), 2);
        assert!(!dir.path().join("nested").join("hosts.toml.tmp").exists());
    }

    #[test]
    fn load_reports_path_on_parse_error() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hosts.toml");
        std::fs::write(&path, "not toml at all [").unwrap();
        let err = Inventory::load(&path).unwrap_err();
        assert!(format!("{err:#}").contains("hosts.toml"), "{err:#}");
    }
}
