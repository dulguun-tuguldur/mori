// ABOUTME: Matches imported records to existing hosts and builds a merge plan.
// ABOUTME: Applying a plan only ever touches src.<label>; user fields are never changed.

use std::collections::HashSet;

use chrono::{DateTime, Utc};

use crate::model::{Host, SourceData};

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Plan {
    /// Records that match no existing host.
    pub new: Vec<SourceData>,
    /// (host id, record) pairs whose src.<label> will be replaced.
    pub updated: Vec<(String, SourceData)>,
    /// Host ids whose src.<label> already equals the record.
    pub unchanged: Vec<String>,
    /// Host ids that have src.<label> but were absent from this import.
    pub missing: Vec<String>,
    pub conflicts: Vec<Conflict>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Conflict {
    pub record: SourceData,
    pub reason: String,
}

enum Match {
    Host(usize),
    Nothing,
    Conflict(String),
}

pub fn plan(hosts: &[Host], records: &[SourceData], label: &str) -> Plan {
    let mut plan = Plan::default();
    let mut claimed: HashSet<usize> = HashSet::new();

    for record in records {
        match find_host(hosts, record, label) {
            Match::Nothing => plan.new.push(record.clone()),
            Match::Conflict(reason) => plan.conflicts.push(Conflict {
                record: record.clone(),
                reason,
            }),
            Match::Host(index) if !claimed.insert(index) => plan.conflicts.push(Conflict {
                record: record.clone(),
                reason: format!(
                    "matches host {} which another record in this import already matched",
                    hosts[index].id
                ),
            }),
            Match::Host(index) => {
                let host = &hosts[index];
                if host.src.get(label) == Some(record) {
                    plan.unchanged.push(host.id.clone());
                } else {
                    plan.updated.push((host.id.clone(), record.clone()));
                }
            }
        }
    }

    let keys: HashSet<&str> = records.iter().map(|r| r.key.as_str()).collect();
    for host in hosts {
        if let Some(existing) = host.src.get(label)
            && !keys.contains(existing.key.as_str())
        {
            plan.missing.push(host.id.clone());
        }
    }
    plan
}

fn find_host(hosts: &[Host], record: &SourceData, label: &str) -> Match {
    let by_key = matching(hosts, |h| {
        h.src.get(label).is_some_and(|s| s.key == record.key)
    });
    match by_key.len() {
        0 => {}
        1 => return Match::Host(by_key[0]),
        n => return Match::Conflict(format!("{n} hosts share {label} key {:?}", record.key)),
    }

    let record_short = record
        .fqdn
        .as_deref()
        .or(record.name.as_deref())
        .map(short_name);
    let steps: [(&str, Vec<usize>); 3] = [
        (
            "ip",
            match record.ip.as_deref() {
                Some(ip) => matching(hosts, |h| h.ip() == Some(ip)),
                None => Vec::new(),
            },
        ),
        (
            "fqdn",
            match record.fqdn.as_deref() {
                Some(fqdn) => matching(hosts, |h| {
                    h.fqdn().is_some_and(|f| f.eq_ignore_ascii_case(fqdn))
                }),
                None => Vec::new(),
            },
        ),
        (
            "short hostname",
            match &record_short {
                Some(short) => matching(hosts, |h| host_short_name(h).as_ref() == Some(short)),
                None => Vec::new(),
            },
        ),
    ];

    for (what, candidates) in steps {
        match candidates.as_slice() {
            [] => continue,
            [index] => {
                let host = &hosts[*index];
                if let Some(existing) = host.src.get(label) {
                    return Match::Conflict(format!(
                        "{what} matches host {} which already has {label} key {:?}",
                        host.id, existing.key
                    ));
                }
                return Match::Host(*index);
            }
            many => {
                return Match::Conflict(format!("{what} matches {} hosts", many.len()));
            }
        }
    }
    Match::Nothing
}

fn matching(hosts: &[Host], predicate: impl Fn(&Host) -> bool) -> Vec<usize> {
    hosts
        .iter()
        .enumerate()
        .filter(|(_, h)| predicate(h))
        .map(|(i, _)| i)
        .collect()
}

/// Lowercased text before the first dot: "Runner3.ipa.internal" -> "runner3".
fn short_name(name: &str) -> String {
    name.split('.').next().unwrap_or(name).to_lowercase()
}

fn host_short_name(host: &Host) -> Option<String> {
    host.fqdn()
        .or_else(|| host.src.values().find_map(|s| s.name.as_deref()))
        .map(short_name)
}

/// Applies a plan built by [`plan`] with the same `label`.
pub fn apply(hosts: &mut Vec<Host>, plan: &Plan, label: &str, now: DateTime<Utc>) {
    for (id, record) in &plan.updated {
        if let Some(host) = hosts.iter_mut().find(|h| &h.id == id) {
            host.src.insert(label.to_string(), record.clone());
        }
    }
    for id in &plan.missing {
        if let Some(data) = hosts
            .iter_mut()
            .find(|h| &h.id == id)
            .and_then(|h| h.src.get_mut(label))
        {
            data.missing_since.get_or_insert(now);
        }
    }
    for record in &plan.new {
        hosts.push(Host::from_source(label, record.clone()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn record(key: &str) -> SourceData {
        SourceData {
            key: key.to_string(),
            ..SourceData::default()
        }
    }

    fn host(id: &str, sources: Vec<(&str, SourceData)>) -> Host {
        Host {
            id: id.to_string(),
            src: sources
                .into_iter()
                .map(|(l, d)| (l.to_string(), d))
                .collect::<BTreeMap<_, _>>(),
            ..Host::default()
        }
    }

    fn with_ip(key: &str, ip: &str) -> SourceData {
        SourceData {
            ip: Some(ip.into()),
            ..record(key)
        }
    }

    fn with_fqdn(key: &str, fqdn: &str) -> SourceData {
        SourceData {
            fqdn: Some(fqdn.into()),
            ..record(key)
        }
    }

    #[test]
    fn unmatched_records_are_new() {
        let p = plan(&[], &[with_ip("vm-1", "10.0.0.1")], "vsphere");
        assert_eq!(p.new.len(), 1);
        assert!(p.updated.is_empty() && p.conflicts.is_empty());
    }

    #[test]
    fn matches_by_source_key_first() {
        let hosts = vec![
            host("A", vec![("vsphere", with_ip("vm-1", "10.0.0.1"))]),
            host("B", vec![("netbox", with_ip("7", "10.0.0.2"))]),
        ];
        // IP now points at B, but the key still identifies A.
        let p = plan(&hosts, &[with_ip("vm-1", "10.0.0.2")], "vsphere");
        assert_eq!(
            p.updated,
            vec![("A".to_string(), with_ip("vm-1", "10.0.0.2"))]
        );
    }

    #[test]
    fn identical_record_is_unchanged() {
        let hosts = vec![host("A", vec![("vsphere", with_ip("vm-1", "10.0.0.1"))])];
        let p = plan(&hosts, &[with_ip("vm-1", "10.0.0.1")], "vsphere");
        assert_eq!(p.unchanged, vec!["A"]);
        assert!(p.updated.is_empty());
    }

    #[test]
    fn matches_other_source_by_ip() {
        let hosts = vec![host("A", vec![("vsphere", with_ip("vm-1", "10.0.0.1"))])];
        let p = plan(&hosts, &[with_ip("412", "10.0.0.1")], "netbox");
        assert_eq!(
            p.updated,
            vec![("A".to_string(), with_ip("412", "10.0.0.1"))]
        );
    }

    #[test]
    fn matches_other_source_by_fqdn_case_insensitively() {
        let hosts = vec![host(
            "A",
            vec![("vsphere", with_fqdn("vm-1", "Runner3.ipa.internal"))],
        )];
        let rec = with_fqdn("runner3.ipa.internal", "runner3.ipa.internal");
        let p = plan(&hosts, std::slice::from_ref(&rec), "freeipa");
        assert_eq!(p.updated, vec![("A".to_string(), rec)]);
    }

    #[test]
    fn matches_other_source_by_short_hostname() {
        let vs = SourceData {
            name: Some("runner3".into()),
            ..record("vm-1")
        };
        let hosts = vec![host("A", vec![("vsphere", vs)])];
        let rec = with_fqdn("runner3.ipa.internal", "runner3.ipa.internal");
        let p = plan(&hosts, std::slice::from_ref(&rec), "freeipa");
        assert_eq!(p.updated, vec![("A".to_string(), rec)]);
    }

    #[test]
    fn ambiguous_match_is_a_conflict() {
        let hosts = vec![
            host("A", vec![("vsphere", with_ip("vm-1", "10.0.0.1"))]),
            host("B", vec![("vsphere", with_ip("vm-2", "10.0.0.1"))]),
        ];
        let p = plan(&hosts, &[with_ip("412", "10.0.0.1")], "netbox");
        assert_eq!(p.conflicts.len(), 1);
        assert_eq!(p.conflicts[0].reason, "ip matches 2 hosts");
        assert!(p.new.is_empty() && p.updated.is_empty());
    }

    #[test]
    fn match_to_host_with_different_key_is_a_conflict() {
        let hosts = vec![host("A", vec![("vsphere", with_ip("vm-1", "10.0.0.1"))])];
        let p = plan(
            &hosts,
            &[with_ip("vm-1", "10.0.0.1"), with_ip("vm-2", "10.0.0.1")],
            "vsphere",
        );
        assert_eq!(p.unchanged, vec!["A"]);
        assert_eq!(p.conflicts.len(), 1);
        assert_eq!(
            p.conflicts[0].reason,
            "ip matches host A which already has vsphere key \"vm-1\""
        );
    }

    #[test]
    fn two_records_matching_same_host_conflict() {
        let hosts = vec![host("A", vec![("vsphere", with_ip("vm-1", "10.0.0.1"))])];
        let p = plan(
            &hosts,
            &[
                with_ip("412", "10.0.0.1"),
                with_fqdn("413", "x.ipa.internal"),
                SourceData {
                    ip: Some("10.0.0.1".into()),
                    ..record("414")
                },
            ],
            "netbox",
        );
        assert_eq!(p.updated.len(), 1);
        assert_eq!(p.new.len(), 1);
        assert_eq!(p.conflicts.len(), 1);
        assert_eq!(p.conflicts[0].record.key, "414");
    }

    #[test]
    fn hosts_absent_from_import_are_missing() {
        let hosts = vec![
            host("A", vec![("vsphere", with_ip("vm-1", "10.0.0.1"))]),
            host("B", vec![("vsphere", with_ip("vm-2", "10.0.0.2"))]),
            host("C", vec![("netbox", with_ip("7", "10.0.0.3"))]),
        ];
        let p = plan(&hosts, &[with_ip("vm-1", "10.0.0.1")], "vsphere");
        assert_eq!(p.missing, vec!["B"]);
    }

    #[test]
    fn apply_never_touches_user_fields() {
        let mut hosts = vec![Host {
            name: Some("my-runner".into()),
            tags: vec!["project:foo".into()],
            notes: Some("keep me".into()),
            address: Some("192.168.0.9".into()),
            ..host("A", vec![("vsphere", with_ip("vm-1", "10.0.0.1"))])
        }];
        let before = hosts[0].clone();
        let p = plan(&hosts, &[with_ip("vm-1", "10.0.0.99")], "vsphere");
        apply(&mut hosts, &p, "vsphere", Utc::now());

        let after = &hosts[0];
        assert_eq!(after.src["vsphere"].ip.as_deref(), Some("10.0.0.99"));
        assert_eq!(after.name, before.name);
        assert_eq!(after.tags, before.tags);
        assert_eq!(after.notes, before.notes);
        assert_eq!(after.address, before.address);
    }

    #[test]
    fn apply_leaves_other_sources_alone() {
        let mut hosts = vec![host(
            "A",
            vec![
                ("vsphere", with_ip("vm-1", "10.0.0.1")),
                ("netbox", with_ip("7", "10.0.0.1")),
            ],
        )];
        let p = plan(&hosts, &[with_ip("vm-1", "10.0.0.5")], "vsphere");
        apply(&mut hosts, &p, "vsphere", Utc::now());
        assert_eq!(hosts[0].src["netbox"], with_ip("7", "10.0.0.1"));
    }

    #[test]
    fn apply_adds_new_hosts() {
        let mut hosts = Vec::new();
        let p = plan(&hosts, &[with_ip("vm-1", "10.0.0.1")], "vsphere");
        apply(&mut hosts, &p, "vsphere", Utc::now());
        assert_eq!(hosts.len(), 1);
        assert_eq!(hosts[0].src["vsphere"].key, "vm-1");
    }

    #[test]
    fn missing_since_is_set_once_and_cleared_on_return() {
        let t1 = "2026-09-20T10:00:00Z".parse::<DateTime<Utc>>().unwrap();
        let t2 = "2026-09-21T10:00:00Z".parse::<DateTime<Utc>>().unwrap();
        let mut hosts = vec![host("A", vec![("vsphere", with_ip("vm-1", "10.0.0.1"))])];

        let p = plan(&hosts, &[], "vsphere");
        apply(&mut hosts, &p, "vsphere", t1);
        assert_eq!(hosts[0].src["vsphere"].missing_since, Some(t1));

        let p = plan(&hosts, &[], "vsphere");
        apply(&mut hosts, &p, "vsphere", t2);
        assert_eq!(hosts[0].src["vsphere"].missing_since, Some(t1));

        let p = plan(&hosts, &[with_ip("vm-1", "10.0.0.1")], "vsphere");
        assert_eq!(p.updated.len(), 1, "a returning host counts as updated");
        apply(&mut hosts, &p, "vsphere", t2);
        assert_eq!(hosts[0].src["vsphere"].missing_since, None);
    }
}
