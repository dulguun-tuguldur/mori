// ABOUTME: Tag-editor helpers: parsing typed tag input and suggesting existing tags.
// ABOUTME: Suggestions keep the tag vocabulary consistent (env:prod, not env:production).

use std::collections::BTreeMap;

use crate::model::Host;

/// Existing tags starting with `prefix` (case-insensitive), most used first.
pub fn suggest(hosts: &[Host], prefix: &str, limit: usize) -> Vec<String> {
    let prefix = prefix.to_lowercase();
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for host in hosts {
        for tag in host.effective_tags() {
            *counts.entry(tag).or_default() += 1;
        }
    }
    let mut matches: Vec<(&str, usize)> = counts
        .into_iter()
        .filter(|(tag, _)| {
            let lower = tag.to_lowercase();
            lower.starts_with(&prefix) && lower != prefix
        })
        .collect();
    matches.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
    matches
        .into_iter()
        .take(limit)
        .map(|(tag, _)| tag.to_string())
        .collect()
}

/// Single-host input: the complete list of tags, space separated.
pub fn parse_list(input: &str) -> Vec<String> {
    input.split_whitespace().map(String::from).collect()
}

/// Multi-host input: `+tag` or `tag` adds, `-tag` removes. Returns (add, remove).
pub fn parse_change(input: &str) -> (Vec<String>, Vec<String>) {
    let mut add = Vec::new();
    let mut remove = Vec::new();
    for token in input.split_whitespace() {
        if let Some(tag) = token.strip_prefix('-') {
            if !tag.is_empty() {
                remove.push(tag.to_string());
            }
        } else {
            let tag = token.strip_prefix('+').unwrap_or(token);
            if !tag.is_empty() {
                add.push(tag.to_string());
            }
        }
    }
    (add, remove)
}

/// The tag currently being typed: text after the last space, without a +/- sign.
pub fn current_token(input: &str) -> &str {
    let token = if input.ends_with(' ') {
        ""
    } else {
        input.rsplit(' ').next().unwrap_or("")
    };
    token.trim_start_matches(['+', '-'])
}

/// Replaces the tag being typed with `tag`, keeping its +/- sign, and adds a space.
pub fn complete(input: &str, tag: &str) -> String {
    let start = if input.ends_with(' ') {
        input.len()
    } else {
        input.rfind(' ').map_or(0, |i| i + 1)
    };
    let (head, token) = input.split_at(start);
    let sign = if token.starts_with('+') || token.starts_with('-') {
        &token[..1]
    } else {
        ""
    };
    format!("{head}{sign}{tag} ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::SourceData;
    use std::collections::BTreeMap as Map;

    fn host(tags: &[&str], source_tags: &[&str]) -> Host {
        Host {
            id: "x".into(),
            tags: tags.iter().map(|t| t.to_string()).collect(),
            src: Map::from([(
                "netbox".to_string(),
                SourceData {
                    key: "1".into(),
                    tags: source_tags.iter().map(|t| t.to_string()).collect(),
                    ..SourceData::default()
                },
            )]),
            ..Host::default()
        }
    }

    #[test]
    fn suggests_by_usage_then_name() {
        let hosts = vec![
            host(&["env:prod"], &["role:postgres"]),
            host(&["env:prod", "env:dev"], &[]),
            host(&["env:dev", "env:prod"], &[]),
            host(&["env:demo"], &[]),
        ];
        assert_eq!(
            suggest(&hosts, "env:", 10),
            vec!["env:prod", "env:dev", "env:demo"]
        );
        assert_eq!(suggest(&hosts, "ROLE", 10), vec!["role:postgres"]);
        assert_eq!(suggest(&hosts, "env:", 1), vec!["env:prod"]);
    }

    #[test]
    fn exact_match_is_not_suggested() {
        let hosts = vec![host(&["ci", "ci-runner"], &[])];
        assert_eq!(suggest(&hosts, "ci", 10), vec!["ci-runner"]);
    }

    #[test]
    fn parse_list_splits_on_whitespace() {
        assert_eq!(parse_list("  env:prod  ci "), vec!["env:prod", "ci"]);
    }

    #[test]
    fn parse_change_signs() {
        let (add, remove) = parse_change("+env:prod ci -old - +");
        assert_eq!(add, vec!["env:prod", "ci"]);
        assert_eq!(remove, vec!["old"]);
    }

    #[test]
    fn current_token_ignores_sign_and_finished_words() {
        assert_eq!(current_token("env:prod ro"), "ro");
        assert_eq!(current_token("+env:prod -ro"), "ro");
        assert_eq!(current_token("env:prod "), "");
        assert_eq!(current_token(""), "");
    }

    #[test]
    fn complete_replaces_current_token() {
        assert_eq!(
            complete("env:prod ro", "role:postgres"),
            "env:prod role:postgres "
        );
        assert_eq!(complete("-ro", "role:postgres"), "-role:postgres ");
        assert_eq!(complete("ci ", "env:prod"), "ci env:prod ");
        assert_eq!(complete("", "env:prod"), "env:prod ");
    }
}
