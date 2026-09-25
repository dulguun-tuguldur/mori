// ABOUTME: Reads past ssh commands from zsh history and matches their destinations to hosts.
// ABOUTME: Used by `mori import-history` to seed frecency, so daily hosts rank first from day one.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};

use crate::history::Usage;
use crate::model::Host;

/// ssh options that take a value (from `man ssh`).
const OPTIONS_WITH_VALUE: &str = "BbcDEeFIiJLlmOopQRSWw";

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    /// Present in zsh's extended history format only.
    pub when: Option<DateTime<Utc>>,
    pub destination: String,
}

/// Parses one history line, plain (`ssh host`) or extended (`: 1727250000:0;ssh host`).
/// Returns None for anything that isn't an ssh command with a destination.
pub fn parse_line(line: &str) -> Option<Entry> {
    let (when, command) = match line
        .strip_prefix(": ")
        .and_then(|rest| rest.split_once(';'))
    {
        Some((meta, command)) => {
            let seconds = meta
                .split(':')
                .next()
                .and_then(|s| s.trim().parse::<i64>().ok());
            (
                seconds.and_then(|s| DateTime::from_timestamp(s, 0)),
                command,
            )
        }
        None => (None, line),
    };
    ssh_destination(command).map(|destination| Entry { when, destination })
}

/// The destination of an ssh command line, without user@ or ssh:// decoration.
pub fn ssh_destination(command: &str) -> Option<String> {
    let mut words = command.split_whitespace();
    let program = words.next()?;
    if program != "ssh" && !program.ends_with("/ssh") {
        return None;
    }
    while let Some(word) = words.next() {
        if word == "--" {
            return words.next().and_then(normalize);
        }
        if let Some(flags) = word.strip_prefix('-') {
            // Like getopt: the first option that takes a value uses the rest of this
            // word, or the next word if nothing is left ("-p22" vs "-p 22", "-vp 22").
            for (i, c) in flags.char_indices() {
                if OPTIONS_WITH_VALUE.contains(c) {
                    if i + c.len_utf8() == flags.len() {
                        words.next();
                    }
                    break;
                }
            }
            continue;
        }
        return normalize(word);
    }
    None
}

fn normalize(destination: &str) -> Option<String> {
    let (rest, is_uri) = match destination.strip_prefix("ssh://") {
        Some(rest) => (rest, true),
        None => (destination, false),
    };
    let host = rest.rsplit_once('@').map_or(rest, |(_, host)| host);
    let host = if is_uri {
        host.split_once(':').map_or(host, |(h, _)| h)
    } else {
        host
    };
    // Variables, quotes and globs mean we can't know the real destination.
    let unknowable = host.is_empty() || host.contains(['$', '"', '\'', '*', '`']);
    (!unknowable).then(|| host.to_string())
}

/// The one host a destination refers to: an exact match on address, IP, FQDN or name,
/// else a unique match on the FQDN's short name ("runner3" for runner3.ipa.internal).
pub fn find_host<'a>(hosts: &'a [Host], destination: &str) -> Option<&'a Host> {
    let exact: Vec<&Host> = hosts
        .iter()
        .filter(|host| {
            let mut values = vec![host.connect_target(), host.ip(), host.fqdn()];
            values.push(host.name.as_deref());
            values.extend(host.src.values().map(|s| s.name.as_deref()));
            values.extend(host.src.values().map(|s| s.ip.as_deref()));
            values
                .into_iter()
                .flatten()
                .any(|v| v.eq_ignore_ascii_case(destination))
        })
        .collect();
    if let [host] = exact.as_slice() {
        return Some(host);
    }
    if !exact.is_empty() {
        return None;
    }
    let short: Vec<&Host> = hosts
        .iter()
        .filter(|host| {
            host.fqdn()
                .and_then(|f| f.split('.').next())
                .is_some_and(|s| s.eq_ignore_ascii_case(destination))
        })
        .collect();
    match short.as_slice() {
        [host] => Some(host),
        _ => None,
    }
}

#[derive(Debug, Default, PartialEq)]
pub struct Tally {
    /// Usage per host id.
    pub matched: BTreeMap<String, Usage>,
    /// Commands per destination that matched no host.
    pub unmatched: BTreeMap<String, u32>,
}

pub fn tally(hosts: &[Host], entries: &[Entry]) -> Tally {
    let mut result = Tally::default();
    for entry in entries {
        match find_host(hosts, &entry.destination) {
            Some(host) => {
                let usage = result.matched.entry(host.id.clone()).or_default();
                usage.count += 1;
                usage.last_used = usage.last_used.max(entry.when);
            }
            None => {
                *result
                    .unmatched
                    .entry(entry.destination.clone())
                    .or_default() += 1
            }
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::SourceData;
    use std::collections::BTreeMap as Map;

    fn dest(command: &str) -> Option<String> {
        ssh_destination(command)
    }

    #[test]
    fn plain_and_extended_lines() {
        assert_eq!(
            parse_line("ssh 10.0.0.1"),
            Some(Entry {
                when: None,
                destination: "10.0.0.1".into()
            })
        );
        assert_eq!(
            parse_line(": 1727250000:0;ssh dulguun@10.0.0.1 uptime"),
            Some(Entry {
                when: DateTime::from_timestamp(1727250000, 0),
                destination: "10.0.0.1".into()
            })
        );
        assert_eq!(parse_line(": 1727250000:0;ls -la"), None);
        assert_eq!(parse_line("git push"), None);
        assert_eq!(parse_line(""), None);
    }

    #[test]
    fn skips_options_and_their_values() {
        assert_eq!(dest("ssh -p 2222 host1").as_deref(), Some("host1"));
        assert_eq!(dest("ssh -p2222 host1").as_deref(), Some("host1"));
        assert_eq!(
            dest("ssh -i ~/.ssh/key -A -t host1 bash").as_deref(),
            Some("host1")
        );
        assert_eq!(dest("ssh -vAp 22 host1").as_deref(), Some("host1"));
        assert_eq!(
            dest("ssh -o StrictHostKeyChecking=no host1").as_deref(),
            Some("host1")
        );
        assert_eq!(dest("ssh -J bastion host1").as_deref(), Some("host1"));
        assert_eq!(dest("ssh -- host1").as_deref(), Some("host1"));
        assert_eq!(dest("/usr/bin/ssh host1").as_deref(), Some("host1"));
    }

    #[test]
    fn strips_user_and_uri_decoration() {
        assert_eq!(dest("ssh root@db1").as_deref(), Some("db1"));
        assert_eq!(dest("ssh ssh://d@db1:2222").as_deref(), Some("db1"));
    }

    #[test]
    fn ignores_non_ssh_and_unknowable_destinations() {
        assert_eq!(dest("sshfs host1:/ /mnt"), None);
        assert_eq!(dest("ssh"), None);
        assert_eq!(dest("ssh -p 22"), None);
        assert_eq!(dest("ssh $HOST"), None);
        assert_eq!(dest("ssh \"$1\""), None);
    }

    fn host(id: &str, ip: &str, fqdn: Option<&str>) -> Host {
        Host {
            id: id.into(),
            src: Map::from([(
                "vsphere".to_string(),
                SourceData {
                    key: format!("vm-{id}"),
                    ip: Some(ip.into()),
                    fqdn: fqdn.map(String::from),
                    name: Some(format!("VM-{id}")),
                    ..SourceData::default()
                },
            )]),
            ..Host::default()
        }
    }

    #[test]
    fn find_host_by_ip_fqdn_name_and_short_name() {
        let hosts = vec![
            host("a", "10.0.0.1", Some("runner3.ipa.internal")),
            host("b", "10.0.0.2", None),
        ];
        assert_eq!(find_host(&hosts, "10.0.0.2").unwrap().id, "b");
        assert_eq!(find_host(&hosts, "RUNNER3.ipa.internal").unwrap().id, "a");
        assert_eq!(find_host(&hosts, "runner3").unwrap().id, "a");
        assert_eq!(find_host(&hosts, "VM-b").unwrap().id, "b");
        assert!(find_host(&hosts, "10.0.0.9").is_none());
    }

    #[test]
    fn ambiguous_destination_matches_nothing() {
        let hosts = vec![
            host("a", "10.0.0.1", Some("db.one.lan")),
            host("b", "10.0.0.1", Some("db.two.lan")),
        ];
        assert!(find_host(&hosts, "10.0.0.1").is_none());
        assert!(find_host(&hosts, "db").is_none());
    }

    #[test]
    fn tally_counts_and_keeps_latest_time() {
        let hosts = vec![host("a", "10.0.0.1", None)];
        let entries = vec![
            Entry {
                when: DateTime::from_timestamp(100, 0),
                destination: "10.0.0.1".into(),
            },
            Entry {
                when: DateTime::from_timestamp(300, 0),
                destination: "10.0.0.1".into(),
            },
            Entry {
                when: None,
                destination: "10.0.0.1".into(),
            },
            Entry {
                when: None,
                destination: "old-box".into(),
            },
        ];
        let result = tally(&hosts, &entries);
        assert_eq!(
            result.matched["a"],
            Usage {
                count: 3,
                last_used: DateTime::from_timestamp(300, 0)
            }
        );
        assert_eq!(result.unmatched["old-box"], 1);
    }
}
