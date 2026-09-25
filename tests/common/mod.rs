// ABOUTME: Shared helpers for integration and end-to-end tests.
// ABOUTME: Each TestEnv has private config/state dirs and a fake ssh that logs its argv.
#![allow(dead_code)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use assert_cmd::Command;
use tempfile::TempDir;

const FAKE_SSH: &str = r#"#!/bin/sh
log="$(dirname "$0")/ssh-calls.log"
for arg in "$@"; do printf '%s\n' "$arg" >> "$log"; done
printf -- '---\n' >> "$log"
"#;

pub struct TestEnv {
    dir: TempDir,
}

impl TestEnv {
    pub fn new() -> TestEnv {
        let dir = tempfile::tempdir().unwrap();
        let ssh = dir.path().join("fake-ssh");
        std::fs::write(&ssh, FAKE_SSH).unwrap();
        std::fs::set_permissions(&ssh, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::create_dir_all(dir.path().join("config")).unwrap();
        TestEnv { dir }
    }

    pub fn cmd(&self) -> Command {
        let mut cmd = Command::cargo_bin("mori").unwrap();
        cmd.env("HOME", self.dir.path())
            .env("MORI_CONFIG_DIR", self.config_dir())
            .env("MORI_STATE_DIR", self.dir.path().join("state"))
            .env("MORI_SSH", self.dir.path().join("fake-ssh"));
        cmd
    }

    pub fn config_dir(&self) -> PathBuf {
        self.dir.path().join("config")
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    pub fn write_config(&self, text: &str) {
        std::fs::write(self.config_dir().join("config.toml"), text).unwrap();
    }

    pub fn hosts_toml(&self) -> String {
        std::fs::read_to_string(self.config_dir().join("hosts.toml")).unwrap_or_default()
    }

    pub fn history_json(&self) -> String {
        std::fs::read_to_string(self.dir.path().join("state").join("history.json"))
            .unwrap_or_default()
    }

    /// Imports a fixture file without prompting.
    pub fn import(&self, fixture_name: &str, source: &str) {
        self.cmd()
            .args(["import", "--yes", "--source", source])
            .arg(fixture(fixture_name))
            .assert()
            .success();
    }

    /// Each ssh invocation as its list of arguments.
    pub fn ssh_calls(&self) -> Vec<Vec<String>> {
        let log =
            std::fs::read_to_string(self.dir.path().join("ssh-calls.log")).unwrap_or_default();
        log.split("---\n")
            .filter(|chunk| !chunk.is_empty())
            .map(|chunk| chunk.lines().map(String::from).collect())
            .collect()
    }
}

pub fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join(name)
}
