// ABOUTME: Chooses which gone hosts `mori prune` deletes and describes them.
// ABOUTME: By default only hosts every source dropped; with a source label, hosts that source dropped.

use crate::model::Host;

/// Hosts to delete. Hosts without any source (added by hand) are never candidates.
pub fn candidates<'a>(hosts: &'a [Host], source: Option<&str>) -> Vec<&'a Host> {
    hosts
        .iter()
        .filter(|host| match source {
            Some(label) => host
                .src
                .get(label)
                .is_some_and(|s| s.missing_since.is_some()),
            None => !host.src.is_empty() && host.src.values().all(|s| s.missing_since.is_some()),
        })
        .collect()
}

/// "legacy-ftp (missing from vsphere since 2026-09-20)"
pub fn describe(host: &Host, strip_domains: &[String]) -> String {
    let missing: Vec<String> = host
        .src
        .iter()
        .filter_map(|(label, data)| {
            data.missing_since
                .map(|t| format!("{label} since {}", t.format("%Y-%m-%d")))
        })
        .collect();
    format!(
        "{} (missing from {})",
        host.display_name(strip_domains),
        missing.join(", ")
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::SourceData;
    use chrono::{DateTime, Utc};
    use std::collections::BTreeMap;

    fn since(day: &str) -> Option<DateTime<Utc>> {
        Some(format!("{day}T10:00:00Z").parse().unwrap())
    }

    fn host(id: &str, sources: &[(&str, Option<DateTime<Utc>>)]) -> Host {
        Host {
            id: id.into(),
            name: Some(format!("host-{id}")),
            src: sources
                .iter()
                .map(|(label, missing)| {
                    (
                        label.to_string(),
                        SourceData {
                            key: format!("{label}-{id}"),
                            missing_since: *missing,
                            ..SourceData::default()
                        },
                    )
                })
                .collect::<BTreeMap<_, _>>(),
            ..Host::default()
        }
    }

    fn ids(hosts: Vec<&Host>) -> Vec<&str> {
        hosts.iter().map(|h| h.id.as_str()).collect()
    }

    #[test]
    fn default_prunes_only_hosts_every_source_dropped() {
        let hosts = vec![
            host("A", &[("vsphere", since("2026-09-20"))]),
            host("B", &[("vsphere", since("2026-09-20")), ("netbox", None)]),
            host(
                "C",
                &[
                    ("vsphere", since("2026-09-20")),
                    ("netbox", since("2026-09-21")),
                ],
            ),
            host("D", &[("vsphere", None)]),
        ];
        assert_eq!(ids(candidates(&hosts, None)), vec!["A", "C"]);
    }

    #[test]
    fn source_option_prunes_hosts_that_source_dropped() {
        let hosts = vec![
            host("B", &[("vsphere", None), ("netbox", since("2026-09-20"))]),
            host("D", &[("vsphere", None)]),
        ];
        assert_eq!(ids(candidates(&hosts, Some("netbox"))), vec!["B"]);
        assert!(candidates(&hosts, Some("vsphere")).is_empty());
    }

    #[test]
    fn hand_added_hosts_are_never_pruned() {
        let hosts = vec![host("M", &[])];
        assert!(candidates(&hosts, None).is_empty());
    }

    #[test]
    fn describe_lists_missing_sources_with_dates() {
        let h = host(
            "C",
            &[
                ("vsphere", since("2026-09-20")),
                ("netbox", since("2026-09-21")),
            ],
        );
        assert_eq!(
            describe(&h, &[]),
            "host-C (missing from netbox since 2026-09-21, vsphere since 2026-09-20)"
        );
    }
}
