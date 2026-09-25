// ABOUTME: Parses the generic import format (CSV or JSON) into source records.
// ABOUTME: Rejects unknown columns, missing keys, duplicates, and address-less rows.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use anyhow::Context;
use serde::Deserialize;

use crate::model::SourceData;

const COLUMNS: [&str; 6] = ["key", "name", "ip", "fqdn", "tags", "folder"];

#[derive(Debug, PartialEq, thiserror::Error)]
pub enum ParseError {
    #[error("unsupported file type {0:?} (expected .csv or .json)")]
    UnsupportedFormat(String),
    #[error("{0}")]
    Format(String),
    #[error("{location}: {message}")]
    Invalid { location: String, message: String },
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct JsonRecord {
    key: String,
    name: Option<String>,
    ip: Option<String>,
    fqdn: Option<String>,
    folder: Option<String>,
    #[serde(default)]
    tags: Vec<String>,
}

pub fn parse_file(path: &Path) -> anyhow::Result<Vec<SourceData>> {
    let text = std::fs::read_to_string(path)
        .with_context(|| format!("failed to read {}", path.display()))?;
    let extension = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_lowercase();
    let records = match extension.as_str() {
        "csv" => parse_csv(&text),
        "json" => parse_json(&text),
        _ => Err(ParseError::UnsupportedFormat(path.display().to_string())),
    };
    records.with_context(|| format!("failed to import {}", path.display()))
}

pub fn parse_csv(text: &str) -> Result<Vec<SourceData>, ParseError> {
    let mut reader = csv::Reader::from_reader(text.as_bytes());
    let headers = reader
        .headers()
        .map_err(|e| ParseError::Format(e.to_string()))?
        .clone();
    for header in headers.iter() {
        if !COLUMNS.contains(&header) {
            return Err(ParseError::Invalid {
                location: "line 1".into(),
                message: format!("unknown column {header:?}"),
            });
        }
    }
    if !headers.iter().any(|h| h == "key") {
        return Err(ParseError::Invalid {
            location: "line 1".into(),
            message: "missing required column \"key\"".into(),
        });
    }

    let mut records = Vec::new();
    for (index, row) in reader.records().enumerate() {
        let location = format!("line {}", index + 2);
        let row = row.map_err(|e| ParseError::Invalid {
            location: location.clone(),
            message: e.to_string(),
        })?;
        let fields: HashMap<&str, &str> = headers.iter().zip(row.iter()).collect();
        let field = |name: &str| non_empty(fields.get(name).copied());
        let record = SourceData {
            key: field("key").unwrap_or_default(),
            name: field("name"),
            ip: field("ip"),
            fqdn: field("fqdn"),
            folder: field("folder"),
            tags: field("tags")
                .map(|t| t.split_whitespace().map(String::from).collect())
                .unwrap_or_default(),
            missing_since: None,
        };
        records.push((location, record));
    }
    validate(records)
}

pub fn parse_json(text: &str) -> Result<Vec<SourceData>, ParseError> {
    let parsed: Vec<JsonRecord> =
        serde_json::from_str(text).map_err(|e| ParseError::Format(e.to_string()))?;
    let records = parsed
        .into_iter()
        .enumerate()
        .map(|(index, r)| {
            let record = SourceData {
                key: r.key.trim().to_string(),
                name: non_empty(r.name.as_deref()),
                ip: non_empty(r.ip.as_deref()),
                fqdn: non_empty(r.fqdn.as_deref()),
                folder: non_empty(r.folder.as_deref()),
                tags: r.tags,
                missing_since: None,
            };
            (format!("record {}", index + 1), record)
        })
        .collect();
    validate(records)
}

fn non_empty(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(String::from)
}

fn validate(records: Vec<(String, SourceData)>) -> Result<Vec<SourceData>, ParseError> {
    let mut seen = HashSet::new();
    let mut valid = Vec::with_capacity(records.len());
    for (location, record) in records {
        let invalid = |message: String| ParseError::Invalid {
            location: location.clone(),
            message,
        };
        if record.key.is_empty() {
            return Err(invalid("key is empty".into()));
        }
        if !seen.insert(record.key.clone()) {
            return Err(invalid(format!("duplicate key {:?}", record.key)));
        }
        if record.name.is_none() && record.ip.is_none() && record.fqdn.is_none() {
            return Err(invalid("needs at least one of name, ip, fqdn".into()));
        }
        valid.push(record);
    }
    Ok(valid)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_csv_rows() {
        let text = "key,name,ip,fqdn,tags,folder\n\
                    vm-1234,VM-runner03,10.10.20.31,runner3.ipa.internal,role:ci env:prod,/DC1/vm/Misc\n\
                    vm-9,VM-db,10.10.30.11,,,\n";
        let records = parse_csv(text).unwrap();
        assert_eq!(records.len(), 2);
        assert_eq!(
            records[0],
            SourceData {
                key: "vm-1234".into(),
                name: Some("VM-runner03".into()),
                ip: Some("10.10.20.31".into()),
                fqdn: Some("runner3.ipa.internal".into()),
                folder: Some("/DC1/vm/Misc".into()),
                tags: vec!["role:ci".into(), "env:prod".into()],
                missing_since: None,
            }
        );
        assert_eq!(records[1].fqdn, None);
        assert!(records[1].tags.is_empty());
    }

    #[test]
    fn csv_columns_may_be_a_subset_in_any_order() {
        let records = parse_csv("ip,key\n10.0.0.1,a\n").unwrap();
        assert_eq!(records[0].key, "a");
        assert_eq!(records[0].ip.as_deref(), Some("10.0.0.1"));
    }

    #[test]
    fn csv_rejects_unknown_column() {
        let err = parse_csv("key,hostname\na,b\n").unwrap_err();
        assert_eq!(err.to_string(), "line 1: unknown column \"hostname\"");
    }

    #[test]
    fn csv_requires_key_column() {
        let err = parse_csv("name,ip\na,10.0.0.1\n").unwrap_err();
        assert_eq!(err.to_string(), "line 1: missing required column \"key\"");
    }

    #[test]
    fn csv_reports_line_of_empty_key() {
        let err = parse_csv("key,ip\na,10.0.0.1\n,10.0.0.2\n").unwrap_err();
        assert_eq!(err.to_string(), "line 3: key is empty");
    }

    #[test]
    fn rejects_duplicate_keys() {
        let err = parse_csv("key,ip\na,10.0.0.1\na,10.0.0.2\n").unwrap_err();
        assert_eq!(err.to_string(), "line 3: duplicate key \"a\"");
    }

    #[test]
    fn rejects_rows_without_name_ip_or_fqdn() {
        let err = parse_csv("key,folder\na,/x\n").unwrap_err();
        assert_eq!(
            err.to_string(),
            "line 2: needs at least one of name, ip, fqdn"
        );
    }

    #[test]
    fn parses_json_records() {
        let text = r#"[
            {"key": "runner3.ipa.internal", "fqdn": "runner3.ipa.internal", "tags": ["hostgroup:ci"]},
            {"key": "412", "name": "runner03", "ip": "10.10.20.31"}
        ]"#;
        let records = parse_json(text).unwrap();
        assert_eq!(records[0].tags, vec!["hostgroup:ci"]);
        assert_eq!(records[1].name.as_deref(), Some("runner03"));
    }

    #[test]
    fn json_rejects_unknown_fields() {
        let err = parse_json(r#"[{"key": "a", "ip": "1.2.3.4", "role": "db"}]"#).unwrap_err();
        assert!(err.to_string().contains("unknown field `role`"), "{err}");
    }

    #[test]
    fn json_treats_empty_strings_as_absent() {
        let err = parse_json(r#"[{"key": "a", "ip": ""}]"#).unwrap_err();
        assert_eq!(
            err.to_string(),
            "record 1: needs at least one of name, ip, fqdn"
        );
    }

    #[test]
    fn parse_file_rejects_unknown_extension() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hosts.txt");
        std::fs::write(&path, "key\n").unwrap();
        let err = parse_file(&path).unwrap_err();
        assert!(
            format!("{err:#}").contains("expected .csv or .json"),
            "{err:#}"
        );
    }
}
