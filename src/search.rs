// ABOUTME: Query parsing (tag filters, is: flags, search terms) and host ranking.
// ABOUTME: Match quality dominates; frecency adds a capped boost.

use chrono::{DateTime, Duration, Utc};
use nucleo_matcher::pattern::{Atom, AtomKind, CaseMatching, Normalization};
use nucleo_matcher::{Matcher, Utf32Str};

use crate::history::History;
use crate::model::Host;

/// Frecency above this adds no further boost.
pub const FRECENCY_CAP: f64 = 20.0;
/// Match-score points added per unit of (capped) frecency.
pub const BOOST_WEIGHT: f64 = 1.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flag {
    Untagged,
    Gone,
    Recent,
}

/// How search terms are compared with host fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MatchMode {
    /// Characters must appear in order, not necessarily adjacent. For interactive browsing.
    #[default]
    Fuzzy,
    /// Each term must appear verbatim (ignoring case). For predictable CLI results.
    Substring,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Query {
    /// (key, value prefix) pairs, lowercased.
    pub tag_filters: Vec<(String, String)>,
    pub flags: Vec<Flag>,
    /// Remaining whitespace-separated terms, each matched on its own.
    pub terms: Vec<String>,
    pub mode: MatchMode,
}

pub fn parse_query(input: &str) -> Query {
    let mut query = Query::default();
    for token in input.split_whitespace() {
        match token.split_once(':') {
            Some(("is", "untagged")) => query.flags.push(Flag::Untagged),
            Some(("is", "gone")) => query.flags.push(Flag::Gone),
            Some(("is", "recent")) => query.flags.push(Flag::Recent),
            Some((key, value)) if is_tag_key(key) && key != "is" => query
                .tag_filters
                .push((key.to_lowercase(), value.to_lowercase())),
            _ => query.terms.push(token.to_string()),
        }
    }
    query
}

/// Tag keys start with a letter and contain only letters, digits, '-' or '_'.
fn is_tag_key(key: &str) -> bool {
    let mut chars = key.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn matches_tag_filter(host: &Host, key: &str, value_prefix: &str) -> bool {
    host.effective_tags().iter().any(|tag| {
        tag.split_once(':').is_some_and(|(k, v)| {
            k.eq_ignore_ascii_case(key) && v.to_lowercase().starts_with(value_prefix)
        })
    })
}

fn matches_flag(host: &Host, flag: Flag, history: &History, now: DateTime<Utc>) -> bool {
    match flag {
        Flag::Untagged => host.effective_tags().is_empty(),
        Flag::Gone => host.is_gone(),
        Flag::Recent => history
            .usage(&host.id)
            .and_then(|u| u.last_used)
            .is_some_and(|t| now - t < Duration::days(7)),
    }
}

/// Each piece of text search terms are matched against for one host.
/// Fields are matched separately so a term can't match across field boundaries.
fn fields(host: &Host, strip_domains: &[String]) -> Vec<String> {
    let mut parts: Vec<String> = vec![host.display_name(strip_domains)];
    parts.extend(host.name.clone());
    parts.extend(host.fqdn().map(String::from));
    parts.extend(host.ip().map(String::from));
    parts.extend(host.address.clone());
    for source in host.src.values() {
        parts.extend(source.name.clone());
        parts.extend(source.folder.clone());
    }
    parts.extend(host.effective_tags().into_iter().map(String::from));
    parts.extend(host.notes.clone());
    parts
}

/// Sum over terms of each term's best score in any single field; None if any term misses.
fn match_score(
    atoms: &[Atom],
    fields: &[String],
    matcher: &mut Matcher,
    buf: &mut Vec<char>,
) -> Option<u32> {
    let mut total = 0;
    for atom in atoms {
        let best = fields
            .iter()
            .filter_map(|field| atom.score(Utf32Str::new(field, buf), matcher))
            .max()?;
        total += u32::from(best);
    }
    Some(total)
}

/// Returns matching hosts, best first.
pub fn search<'a>(
    hosts: &'a [Host],
    history: &History,
    query: &Query,
    strip_domains: &[String],
    now: DateTime<Utc>,
) -> Vec<&'a Host> {
    let filtered = hosts.iter().filter(|host| {
        query
            .tag_filters
            .iter()
            .all(|(k, v)| matches_tag_filter(host, k, v))
            && query
                .flags
                .iter()
                .all(|f| matches_flag(host, *f, history, now))
    });

    let mut scored: Vec<(f64, String, &Host)> = if query.terms.is_empty() {
        filtered
            .map(|h| {
                (
                    history.frecency(&h.id, now),
                    h.display_name(strip_domains),
                    h,
                )
            })
            .collect()
    } else {
        let kind = match query.mode {
            MatchMode::Fuzzy => AtomKind::Fuzzy,
            MatchMode::Substring => AtomKind::Substring,
        };
        let atoms: Vec<Atom> = query
            .terms
            .iter()
            .map(|term| {
                Atom::new(
                    term,
                    CaseMatching::Ignore,
                    Normalization::Smart,
                    kind,
                    false,
                )
            })
            .collect();
        let mut matcher = Matcher::new(nucleo_matcher::Config::DEFAULT);
        let mut buf = Vec::new();
        filtered
            .filter_map(|h| {
                let score = match_score(&atoms, &fields(h, strip_domains), &mut matcher, &mut buf)?;
                let boost = history.frecency(&h.id, now).min(FRECENCY_CAP) * BOOST_WEIGHT;
                Some((f64::from(score) + boost, h.display_name(strip_domains), h))
            })
            .collect()
    };

    scored.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    scored.into_iter().map(|(_, _, h)| h).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::SourceData;
    use std::collections::BTreeMap;

    fn host(id: &str, name: &str, tags: &[&str]) -> Host {
        Host {
            id: id.into(),
            name: Some(name.into()),
            tags: tags.iter().map(|t| t.to_string()).collect(),
            ..Host::default()
        }
    }

    fn names(results: &[&Host]) -> Vec<String> {
        results.iter().map(|h| h.name.clone().unwrap()).collect()
    }

    fn now() -> DateTime<Utc> {
        "2026-09-25T12:00:00Z".parse().unwrap()
    }

    fn run(hosts: &[Host], history: &History, input: &str) -> Vec<String> {
        names(&search(hosts, history, &parse_query(input), &[], now()))
    }

    #[test]
    fn parses_filters_flags_and_fuzzy() {
        let q = parse_query("env:Prod pg is:recent rep role:");
        assert_eq!(
            q.tag_filters,
            vec![("env".into(), "prod".into()), ("role".into(), "".into())]
        );
        assert_eq!(q.flags, vec![Flag::Recent]);
        assert_eq!(q.terms, vec!["pg", "rep"]);
        assert_eq!(q.mode, MatchMode::Fuzzy);
    }

    #[test]
    fn tokens_that_are_not_tag_filters_stay_fuzzy() {
        let q = parse_query("10.0.0.1:22 :x is:bogus");
        assert!(q.tag_filters.is_empty());
        assert!(q.flags.is_empty());
        assert_eq!(q.terms, vec!["10.0.0.1:22", ":x", "is:bogus"]);
    }

    #[test]
    fn tag_filter_matches_value_prefix_case_insensitively() {
        let hosts = vec![
            host("1", "a", &["env:Prod"]),
            host("2", "b", &["env:staging"]),
            host("3", "c", &["prod"]),
        ];
        assert_eq!(run(&hosts, &History::default(), "env:pr"), vec!["a"]);
    }

    #[test]
    fn tag_filters_see_source_tags() {
        let mut h = host("1", "a", &[]);
        h.src = BTreeMap::from([(
            "netbox".to_string(),
            SourceData {
                key: "7".into(),
                tags: vec!["role:postgres".into()],
                ..SourceData::default()
            },
        )]);
        assert_eq!(run(&[h], &History::default(), "role:post"), vec!["a"]);
    }

    #[test]
    fn untagged_and_gone_flags() {
        let mut gone = host("1", "gone", &["x"]);
        gone.src = BTreeMap::from([(
            "vsphere".to_string(),
            SourceData {
                key: "vm".into(),
                missing_since: Some(now()),
                ..SourceData::default()
            },
        )]);
        let hosts = vec![gone, host("2", "bare", &[])];
        assert_eq!(
            run(&hosts, &History::default(), "is:untagged"),
            vec!["bare"]
        );
        assert_eq!(run(&hosts, &History::default(), "is:gone"), vec!["gone"]);
    }

    #[test]
    fn recent_flag_uses_seven_days() {
        let hosts = vec![host("1", "fresh", &[]), host("2", "stale", &[])];
        let mut history = History::default();
        history.record("1", now() - Duration::days(6));
        history.record("2", now() - Duration::days(7));
        assert_eq!(run(&hosts, &history, "is:recent"), vec!["fresh"]);
    }

    #[test]
    fn fuzzy_searches_ip_folder_and_notes() {
        let mut h = host("1", "box", &[]);
        h.notes = Some("streaming replica".into());
        h.src = BTreeMap::from([(
            "vsphere".to_string(),
            SourceData {
                key: "vm".into(),
                ip: Some("10.10.30.12".into()),
                folder: Some("/DC1/vm/ClientX".into()),
                ..SourceData::default()
            },
        )]);
        let hosts = vec![h, host("2", "other", &[])];
        let history = History::default();
        assert_eq!(run(&hosts, &history, "10.10.30"), vec!["box"]);
        assert_eq!(run(&hosts, &history, "clientx"), vec!["box"]);
        assert_eq!(run(&hosts, &history, "replica"), vec!["box"]);
    }

    #[test]
    fn a_term_must_match_within_one_field() {
        let mut h = host("1", "legacy-ftp", &[]);
        h.notes = Some("gateway".into());
        // "pg" appears in "legacy-ftp gateway" only across the field boundary.
        assert!(run(&[h], &History::default(), "pg").is_empty());
    }

    #[test]
    fn terms_may_match_different_fields() {
        let mut h = host("1", "box", &["role:postgres"]);
        h.notes = Some("replica".into());
        assert_eq!(run(&[h], &History::default(), "post repl"), vec!["box"]);
    }

    #[test]
    fn substring_mode_requires_contiguous_terms() {
        let hosts = vec![
            host("1", "pg-main-1", &["role:postgres"]),
            host("2", "pg-replica-2", &["role:postgres"]),
        ];
        let history = History::default();
        let fuzzy = parse_query("pg rep");
        assert_eq!(search(&hosts, &history, &fuzzy, &[], now()).len(), 2);

        let substring = Query {
            mode: MatchMode::Substring,
            ..parse_query("pg REP")
        };
        assert_eq!(
            names(&search(&hosts, &history, &substring, &[], now())),
            vec!["pg-replica-2"]
        );
    }

    #[test]
    fn empty_query_sorts_by_frecency_then_name() {
        let hosts = vec![
            host("1", "b", &[]),
            host("2", "c", &[]),
            host("3", "a", &[]),
        ];
        let mut history = History::default();
        history.record("2", now());
        assert_eq!(run(&hosts, &history, ""), vec!["c", "a", "b"]);
    }

    #[test]
    fn frecency_breaks_near_ties() {
        let hosts = vec![host("1", "pg-main-1", &[]), host("2", "pg-main-2", &[])];
        let mut history = History::default();
        history.record("2", now());
        assert_eq!(
            run(&hosts, &history, "pg main"),
            vec!["pg-main-2", "pg-main-1"]
        );
    }

    #[test]
    fn strong_match_beats_weak_match_on_daily_host() {
        let hosts = vec![host("1", "runner", &[]), host("2", "r-u-n-n-e-r-x", &[])];
        let mut history = History::default();
        for _ in 0..100 {
            history.record("2", now());
        }
        assert_eq!(
            run(&hosts, &history, "runner"),
            vec!["runner", "r-u-n-n-e-r-x"]
        );
    }

    #[test]
    fn filters_and_fuzzy_combine() {
        let hosts = vec![
            host("1", "pg-a", &["env:prod"]),
            host("2", "pg-b", &["env:dev"]),
            host("3", "web", &["env:prod"]),
        ];
        assert_eq!(
            run(&hosts, &History::default(), "env:prod pg"),
            vec!["pg-a"]
        );
    }
}
