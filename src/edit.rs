// ABOUTME: User edits to the inventory (add, tags, note, name, address, delete) as data.
// ABOUTME: Edits are re-applied to a fresh copy of hosts.toml so outside changes survive.

use std::path::Path;

use crate::model::Host;
use crate::store::Inventory;

#[derive(Debug, Clone, PartialEq)]
pub enum Edit {
    /// Adds a hand-entered host.
    Add {
        host: Host,
    },
    /// Replaces one host's user tags.
    SetTags {
        id: String,
        tags: Vec<String>,
    },
    /// Adds and removes user tags on several hosts.
    ChangeTags {
        ids: Vec<String>,
        add: Vec<String>,
        remove: Vec<String>,
    },
    SetNote {
        id: String,
        note: Option<String>,
    },
    Rename {
        id: String,
        name: Option<String>,
    },
    SetAddress {
        id: String,
        address: Option<String>,
    },
    Delete {
        ids: Vec<String>,
    },
}

impl Edit {
    /// Applies the edit. Hosts that no longer exist are skipped; an add whose id exists is too.
    pub fn apply(&self, hosts: &mut Vec<Host>) {
        let find = |hosts: &mut Vec<Host>, id: &str| -> Option<usize> {
            hosts.iter().position(|h| h.id == id)
        };
        match self {
            Edit::Add { host } => {
                if find(hosts, &host.id).is_none() {
                    let mut host = host.clone();
                    host.tags = dedup(host.tags);
                    hosts.push(host);
                }
            }
            Edit::SetTags { id, tags } => {
                if let Some(i) = find(hosts, id) {
                    hosts[i].tags = dedup(tags.clone());
                }
            }
            Edit::ChangeTags { ids, add, remove } => {
                for id in ids {
                    if let Some(i) = find(hosts, id) {
                        let tags = &mut hosts[i].tags;
                        tags.retain(|t| !remove.contains(t));
                        for tag in add {
                            if !tags.contains(tag) {
                                tags.push(tag.clone());
                            }
                        }
                    }
                }
            }
            Edit::SetNote { id, note } => {
                if let Some(i) = find(hosts, id) {
                    hosts[i].notes = note.clone();
                }
            }
            Edit::Rename { id, name } => {
                if let Some(i) = find(hosts, id) {
                    hosts[i].name = name.clone();
                }
            }
            Edit::SetAddress { id, address } => {
                if let Some(i) = find(hosts, id) {
                    hosts[i].address = address.clone();
                }
            }
            Edit::Delete { ids } => hosts.retain(|h| !ids.contains(&h.id)),
        }
    }
}

fn dedup(tags: Vec<String>) -> Vec<String> {
    let mut unique = Vec::with_capacity(tags.len());
    for tag in tags {
        if !unique.contains(&tag) {
            unique.push(tag);
        }
    }
    unique
}

/// Result of saving an edit.
#[derive(Debug)]
pub struct Saved {
    pub inventory: Inventory,
    /// True when hosts.toml on disk differed from what the caller had loaded.
    pub reloaded: bool,
}

/// Reloads hosts.toml, applies `edit`, and saves. Re-reading first means an edit
/// made in another window between load and save is kept, not overwritten.
pub fn save_edit(path: &Path, known: &Inventory, edit: &Edit) -> anyhow::Result<Saved> {
    let mut inventory = Inventory::load(path)?;
    let reloaded = inventory != *known;
    edit.apply(&mut inventory.hosts);
    inventory.save(path)?;
    Ok(Saved {
        inventory,
        reloaded,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host(id: &str, tags: &[&str]) -> Host {
        Host {
            id: id.into(),
            tags: tags.iter().map(|t| t.to_string()).collect(),
            ..Host::default()
        }
    }

    fn ids(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn set_tags_replaces_and_dedups() {
        let mut hosts = vec![host("A", &["old"])];
        Edit::SetTags {
            id: "A".into(),
            tags: ids(&["env:prod", "ci", "env:prod"]),
        }
        .apply(&mut hosts);
        assert_eq!(hosts[0].tags, ids(&["env:prod", "ci"]));
    }

    #[test]
    fn change_tags_adds_and_removes_on_every_host() {
        let mut hosts = vec![host("A", &["x", "old"]), host("B", &[]), host("C", &["x"])];
        Edit::ChangeTags {
            ids: ids(&["A", "B"]),
            add: ids(&["x", "project:foo"]),
            remove: ids(&["old"]),
        }
        .apply(&mut hosts);
        assert_eq!(hosts[0].tags, ids(&["x", "project:foo"]));
        assert_eq!(hosts[1].tags, ids(&["x", "project:foo"]));
        assert_eq!(hosts[2].tags, ids(&["x"]), "unselected host untouched");
    }

    #[test]
    fn note_rename_address() {
        let mut hosts = vec![host("A", &[])];
        Edit::SetNote {
            id: "A".into(),
            note: Some("backup box".into()),
        }
        .apply(&mut hosts);
        Edit::Rename {
            id: "A".into(),
            name: Some("bk".into()),
        }
        .apply(&mut hosts);
        Edit::SetAddress {
            id: "A".into(),
            address: Some("10.0.0.9".into()),
        }
        .apply(&mut hosts);
        assert_eq!(hosts[0].notes.as_deref(), Some("backup box"));
        assert_eq!(hosts[0].name.as_deref(), Some("bk"));
        assert_eq!(hosts[0].address.as_deref(), Some("10.0.0.9"));

        Edit::Rename {
            id: "A".into(),
            name: None,
        }
        .apply(&mut hosts);
        assert_eq!(hosts[0].name, None);
    }

    #[test]
    fn delete_removes_hosts() {
        let mut hosts = vec![host("A", &[]), host("B", &[]), host("C", &[])];
        Edit::Delete {
            ids: ids(&["A", "C"]),
        }
        .apply(&mut hosts);
        assert_eq!(hosts.len(), 1);
        assert_eq!(hosts[0].id, "B");
    }

    #[test]
    fn add_appends_the_host_once_with_unique_tags() {
        let mut hosts = vec![host("A", &[])];
        let add = Edit::Add {
            host: host("B", &["ci", "ci"]),
        };
        add.apply(&mut hosts);
        add.apply(&mut hosts);
        assert_eq!(hosts, vec![host("A", &[]), host("B", &["ci"])]);
    }

    #[test]
    fn edits_to_missing_hosts_are_ignored() {
        let mut hosts = vec![host("A", &[])];
        Edit::SetNote {
            id: "gone".into(),
            note: Some("x".into()),
        }
        .apply(&mut hosts);
        assert_eq!(hosts, vec![host("A", &[])]);
    }

    #[test]
    fn save_edit_keeps_changes_made_on_disk() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hosts.toml");
        let known = Inventory {
            hosts: vec![host("A", &[])],
        };
        known.save(&path).unwrap();

        // Someone adds host B in their editor while mori is open.
        let on_disk = Inventory {
            hosts: vec![host("A", &[]), host("B", &[])],
        };
        on_disk.save(&path).unwrap();

        let saved = save_edit(
            &path,
            &known,
            &Edit::SetTags {
                id: "A".into(),
                tags: ids(&["ci"]),
            },
        )
        .unwrap();
        assert!(saved.reloaded);
        assert_eq!(saved.inventory.hosts.len(), 2);
        assert_eq!(Inventory::load(&path).unwrap(), saved.inventory);
        assert_eq!(saved.inventory.hosts[0].tags, ids(&["ci"]));
    }

    #[test]
    fn save_edit_without_outside_change_is_not_a_reload() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hosts.toml");
        let known = Inventory {
            hosts: vec![host("A", &[])],
        };
        known.save(&path).unwrap();
        let saved = save_edit(&path, &known, &Edit::Delete { ids: ids(&["A"]) }).unwrap();
        assert!(!saved.reloaded);
        assert!(saved.inventory.hosts.is_empty());
    }

    #[test]
    fn save_edit_refuses_unparseable_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hosts.toml");
        std::fs::write(&path, "[[host]\nbroken").unwrap();
        let result = save_edit(&path, &Inventory::default(), &Edit::Delete { ids: vec![] });
        assert!(result.is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "[[host]\nbroken");
    }
}
