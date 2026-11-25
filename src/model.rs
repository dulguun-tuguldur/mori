// ABOUTME: Core host inventory types and the values derived from them.
// ABOUTME: Separates user-owned fields from source-owned (imported) data.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// Source whose FQDN wins when several sources report one.
const FQDN_PREFERENCE: &str = "freeipa";
/// Source whose IP wins when several sources report one.
const IP_PREFERENCE: &str = "vsphere";

/// Data about a host as reported by one import source. Owned by import.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct SourceData {
    pub key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ip: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fqdn: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// Set when a later import from this source no longer listed the host.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub missing_since: Option<DateTime<Utc>>,
}

/// One host in the inventory. Top-level fields are user-owned; `src` is import-owned.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Host {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub address: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub src: BTreeMap<String, SourceData>,
}

impl Host {
    /// Creates a host with a fresh unique id and the given source data.
    pub fn from_source(label: &str, data: SourceData) -> Host {
        Host {
            id: ulid::Ulid::generate().to_string(),
            src: BTreeMap::from([(label.to_string(), data)]),
            ..Host::default()
        }
    }

    /// Creates a hand-added host with a fresh unique id and no source data.
    pub fn with_address(address: &str) -> Host {
        Host {
            id: ulid::Ulid::generate().to_string(),
            address: Some(address.to_string()),
            ..Host::default()
        }
    }

    /// Sources in lookup order: the preferred one first, then the rest alphabetically.
    fn sources_preferring(&self, preferred: &'static str) -> impl Iterator<Item = &SourceData> {
        self.src.get(preferred).into_iter().chain(
            self.src
                .iter()
                .filter(move |(label, _)| label.as_str() != preferred)
                .map(|(_, data)| data),
        )
    }

    pub fn fqdn(&self) -> Option<&str> {
        self.sources_preferring(FQDN_PREFERENCE)
            .find_map(|s| s.fqdn.as_deref())
    }

    pub fn ip(&self) -> Option<&str> {
        self.sources_preferring(IP_PREFERENCE)
            .find_map(|s| s.ip.as_deref())
    }

    /// What ssh should connect to: user override, then IP, then FQDN.
    pub fn connect_target(&self) -> Option<&str> {
        self.address
            .as_deref()
            .or_else(|| self.ip())
            .or_else(|| self.fqdn())
    }

    pub fn display_name(&self, strip_domains: &[String]) -> String {
        if let Some(name) = &self.name {
            return name.clone();
        }
        if let Some(fqdn) = self.fqdn() {
            return strip_domain(fqdn, strip_domains);
        }
        if let Some(name) = self.src.values().find_map(|s| s.name.as_deref()) {
            return name.to_string();
        }
        self.ip()
            .or(self.address.as_deref())
            .unwrap_or(&self.id)
            .to_string()
    }

    /// User tags followed by source tags, without duplicates.
    pub fn effective_tags(&self) -> Vec<&str> {
        let mut tags: Vec<&str> = Vec::new();
        let all = self
            .tags
            .iter()
            .chain(self.src.values().flat_map(|s| s.tags.iter()));
        for tag in all {
            if !tags.contains(&tag.as_str()) {
                tags.push(tag);
            }
        }
        tags
    }

    /// A host is gone when any source that used to list it no longer does.
    pub fn is_gone(&self) -> bool {
        self.src.values().any(|s| s.missing_since.is_some())
    }
}

/// Where to ssh, as typed by a user: `[user@]host[:port]`.
#[derive(Debug, Clone, PartialEq)]
pub struct Destination {
    pub user: Option<String>,
    pub host: String,
    pub port: Option<u16>,
}

/// Parses `[user@]host[:port]`. A host with more than one colon is a bare IPv6
/// address and never carries a port.
pub fn parse_destination(text: &str) -> Result<Destination, String> {
    let text = text.trim();
    if text.contains(char::is_whitespace) {
        return Err("Address cannot contain spaces".into());
    }
    let (user, rest) = match text.split_once('@') {
        Some(("", _)) => return Err("User before @ is empty".into()),
        Some((user, rest)) => (Some(user.to_string()), rest),
        None => (None, text),
    };
    let (host, port) = match rest.split_once(':') {
        Some((host, port)) if !port.contains(':') => (host, Some(parse_port(port)?)),
        _ => (rest, None),
    };
    if host.is_empty() {
        return Err("Address is required".into());
    }
    Ok(Destination {
        user,
        host: host.to_string(),
        port,
    })
}

/// Parses an ssh port, 1 to 65535.
pub fn parse_port(text: &str) -> Result<u16, String> {
    match text.trim().parse::<u16>() {
        Ok(port) if port > 0 => Ok(port),
        _ => Err("Port must be a number from 1 to 65535".into()),
    }
}

/// Removes the first matching domain suffix (and its dot) from an FQDN.
pub fn strip_domain(fqdn: &str, domains: &[String]) -> String {
    for domain in domains {
        if let Some(rest) = fqdn.strip_suffix(domain.as_str())
            && let Some(short) = rest.strip_suffix('.')
        {
            return short.to_string();
        }
    }
    fqdn.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(key: &str) -> SourceData {
        SourceData {
            key: key.to_string(),
            ..SourceData::default()
        }
    }

    fn host_with(sources: Vec<(&str, SourceData)>) -> Host {
        Host {
            id: "01TEST".to_string(),
            src: sources
                .into_iter()
                .map(|(label, data)| (label.to_string(), data))
                .collect(),
            ..Host::default()
        }
    }

    #[test]
    fn fqdn_prefers_freeipa() {
        let host = host_with(vec![
            (
                "vsphere",
                SourceData {
                    fqdn: Some("guest.local".into()),
                    ..source("vm-1")
                },
            ),
            (
                "freeipa",
                SourceData {
                    fqdn: Some("runner3.ipa.internal".into()),
                    ..source("runner3.ipa.internal")
                },
            ),
        ]);
        assert_eq!(host.fqdn(), Some("runner3.ipa.internal"));
    }

    #[test]
    fn ip_prefers_vsphere() {
        let host = host_with(vec![
            (
                "netbox",
                SourceData {
                    ip: Some("10.0.0.9".into()),
                    ..source("412")
                },
            ),
            (
                "vsphere",
                SourceData {
                    ip: Some("10.0.0.1".into()),
                    ..source("vm-1")
                },
            ),
        ]);
        assert_eq!(host.ip(), Some("10.0.0.1"));
    }

    #[test]
    fn ip_falls_back_to_other_sources() {
        let host = host_with(vec![(
            "netbox",
            SourceData {
                ip: Some("10.0.0.9".into()),
                ..source("412")
            },
        )]);
        assert_eq!(host.ip(), Some("10.0.0.9"));
    }

    #[test]
    fn connect_target_order_is_address_ip_fqdn() {
        let mut host = host_with(vec![(
            "vsphere",
            SourceData {
                fqdn: Some("a.ipa.internal".into()),
                ..source("vm-1")
            },
        )]);
        assert_eq!(host.connect_target(), Some("a.ipa.internal"));

        host.src.get_mut("vsphere").unwrap().ip = Some("10.0.0.1".into());
        assert_eq!(host.connect_target(), Some("10.0.0.1"));

        host.address = Some("192.168.1.5".into());
        assert_eq!(host.connect_target(), Some("192.168.1.5"));
    }

    #[test]
    fn connect_target_is_none_without_any_address() {
        let host = host_with(vec![(
            "vsphere",
            SourceData {
                name: Some("VM-x".into()),
                ..source("vm-1")
            },
        )]);
        assert_eq!(host.connect_target(), None);
    }

    #[test]
    fn display_name_order() {
        let strip = vec!["ipa.internal".to_string()];
        let mut host = host_with(vec![(
            "vsphere",
            SourceData {
                ip: Some("10.0.0.1".into()),
                ..source("vm-1")
            },
        )]);
        assert_eq!(host.display_name(&strip), "10.0.0.1");

        host.src.get_mut("vsphere").unwrap().name = Some("VM-runner03".into());
        assert_eq!(host.display_name(&strip), "VM-runner03");

        host.src.get_mut("vsphere").unwrap().fqdn = Some("runner3.ipa.internal".into());
        assert_eq!(host.display_name(&strip), "runner3");

        host.name = Some("gitlab-runner-3".into());
        assert_eq!(host.display_name(&strip), "gitlab-runner-3");
    }

    #[test]
    fn display_name_falls_back_to_id() {
        let host = host_with(vec![]);
        assert_eq!(host.display_name(&[]), "01TEST");
    }

    #[test]
    fn strip_domain_requires_dot_boundary() {
        let strip = vec!["ipa.internal".to_string()];
        assert_eq!(strip_domain("db1.ipa.internal", &strip), "db1");
        assert_eq!(strip_domain("db1xipa.internal", &strip), "db1xipa.internal");
        assert_eq!(strip_domain("db1.other.lan", &strip), "db1.other.lan");
    }

    #[test]
    fn effective_tags_merge_user_and_source_without_duplicates() {
        let mut host = host_with(vec![(
            "netbox",
            SourceData {
                tags: vec!["role:postgres".into(), "ci".into()],
                ..source("412")
            },
        )]);
        host.tags = vec!["env:prod".into(), "ci".into()];
        assert_eq!(
            host.effective_tags(),
            vec!["env:prod", "ci", "role:postgres"]
        );
    }

    #[test]
    fn is_gone_when_any_source_is_missing() {
        let mut host = host_with(vec![("vsphere", source("vm-1")), ("netbox", source("412"))]);
        assert!(!host.is_gone());
        host.src.get_mut("netbox").unwrap().missing_since = Some(Utc::now());
        assert!(host.is_gone());
    }

    #[test]
    fn display_name_falls_back_to_address_before_id() {
        let mut host = host_with(vec![]);
        host.address = Some("10.0.0.7".into());
        assert_eq!(host.display_name(&[]), "10.0.0.7");
    }

    #[test]
    fn with_address_generates_unique_ids() {
        let a = Host::with_address("10.0.0.1");
        let b = Host::with_address("10.0.0.1");
        assert_ne!(a.id, b.id);
        assert_eq!(a.address.as_deref(), Some("10.0.0.1"));
        assert!(a.src.is_empty());
    }

    fn destination(user: Option<&str>, host: &str, port: Option<u16>) -> Destination {
        Destination {
            user: user.map(String::from),
            host: host.to_string(),
            port,
        }
    }

    #[test]
    fn parse_destination_accepts_user_host_and_port() {
        assert_eq!(
            parse_destination("10.0.0.5"),
            Ok(destination(None, "10.0.0.5", None))
        );
        assert_eq!(
            parse_destination(" root@db1.lan:2222 "),
            Ok(destination(Some("root"), "db1.lan", Some(2222)))
        );
        assert_eq!(
            parse_destination("deploy@db1"),
            Ok(destination(Some("deploy"), "db1", None))
        );
    }

    #[test]
    fn parse_destination_leaves_bare_ipv6_whole() {
        assert_eq!(
            parse_destination("fe80::1"),
            Ok(destination(None, "fe80::1", None))
        );
    }

    #[test]
    fn parse_destination_rejects_bad_input() {
        assert_eq!(parse_destination("  "), Err("Address is required".into()));
        assert_eq!(
            parse_destination("@db1"),
            Err("User before @ is empty".into())
        );
        assert_eq!(
            parse_destination("root@"),
            Err("Address is required".into())
        );
        assert_eq!(
            parse_destination("db1:ssh"),
            Err("Port must be a number from 1 to 65535".into())
        );
        assert_eq!(
            parse_destination("db1:0"),
            Err("Port must be a number from 1 to 65535".into())
        );
        assert_eq!(
            parse_destination("db 1"),
            Err("Address cannot contain spaces".into())
        );
    }

    #[test]
    fn from_source_generates_unique_ids() {
        let a = Host::from_source("vsphere", source("vm-1"));
        let b = Host::from_source("vsphere", source("vm-2"));
        assert_ne!(a.id, b.id);
        assert_eq!(a.src["vsphere"].key, "vm-1");
    }
}
