// ABOUTME: Integration tests for `mori import` against the real binary.
// ABOUTME: Covers dry runs, confirmation, re-import diffs, backups, and bad input.

mod common;

use common::{TestEnv, fixture};
use predicates::str::contains;

#[test]
fn dry_run_reports_and_writes_nothing() {
    let env = TestEnv::new();
    env.cmd()
        .args(["import", "--dry-run", "--source", "vsphere"])
        .arg(fixture("vsphere.csv"))
        .assert()
        .success()
        .stdout(contains("+4 new  ~0 updated  0 missing  0 conflicts"));
    assert_eq!(env.hosts_toml(), "");
}

#[test]
fn declining_the_prompt_changes_nothing() {
    let env = TestEnv::new();
    env.cmd()
        .args(["import", "--source", "vsphere"])
        .arg(fixture("vsphere.csv"))
        .write_stdin("n\n")
        .assert()
        .success()
        .stdout(contains("Apply? [y/N] Nothing changed."));
    assert_eq!(env.hosts_toml(), "");
}

#[test]
fn accepting_the_prompt_saves_hosts() {
    let env = TestEnv::new();
    env.cmd()
        .args(["import", "--source", "vsphere"])
        .arg(fixture("vsphere.csv"))
        .write_stdin("y\n")
        .assert()
        .success()
        .stdout(contains("Saved"));
    assert_eq!(env.hosts_toml().matches("[[host]]").count(), 4);
}

#[test]
fn reimport_reports_diff_and_writes_backup() {
    let env = TestEnv::new();
    env.import("vsphere.csv", "vsphere");
    let before = env.hosts_toml();

    env.cmd()
        .args(["import", "--yes", "--source", "vsphere"])
        .arg(fixture("vsphere-later.csv"))
        .assert()
        .success()
        .stdout(contains("+0 new  ~1 updated  1 missing  0 conflicts"))
        .stdout(contains("~ runner3.ipa.internal (vm-101)"))
        .stdout(contains("- legacy-ftp (missing)"));

    let backup = std::fs::read_to_string(env.config_dir().join("hosts.toml.bak")).unwrap();
    assert_eq!(backup, before);
    assert!(env.hosts_toml().contains("10.10.20.99"));
    assert!(env.hosts_toml().contains("missing_since"));
}

#[test]
fn second_source_merges_into_existing_hosts() {
    let env = TestEnv::new();
    env.import("vsphere.csv", "vsphere");
    env.cmd()
        .args(["import", "--yes", "--source", "freeipa"])
        .arg(fixture("freeipa.json"))
        .assert()
        .success()
        .stdout(contains("+0 new  ~3 updated  0 missing  0 conflicts"));
    assert_eq!(env.hosts_toml().matches("[[host]]").count(), 4);
    assert_eq!(env.hosts_toml().matches("[host.src.freeipa]").count(), 3);
}

#[test]
fn bad_file_is_rejected_with_location() {
    let env = TestEnv::new();
    let bad = env.path("bad.csv");
    std::fs::write(&bad, "key,hostname\nvm-1,x\n").unwrap();
    env.cmd()
        .args(["import", "--yes", "--source", "vsphere"])
        .arg(&bad)
        .assert()
        .failure()
        .stderr(contains("line 1: unknown column \"hostname\""));
    assert_eq!(env.hosts_toml(), "");
}

#[test]
fn invalid_source_label_is_rejected() {
    let env = TestEnv::new();
    env.cmd()
        .args(["import", "--yes", "--source", "VSphere"])
        .arg(fixture("vsphere.csv"))
        .assert()
        .failure()
        .stderr(contains("must be lowercase letters"));
}

#[test]
fn corrupt_inventory_is_never_overwritten() {
    let env = TestEnv::new();
    let hosts = env.config_dir().join("hosts.toml");
    std::fs::write(&hosts, "[[host]\nbroken").unwrap();
    env.cmd()
        .args(["import", "--yes", "--source", "vsphere"])
        .arg(fixture("vsphere.csv"))
        .assert()
        .failure()
        .stderr(contains("failed to parse"))
        .stderr(contains("hosts.toml"));
    assert_eq!(std::fs::read_to_string(&hosts).unwrap(), "[[host]\nbroken");
}

#[test]
fn empty_file_is_rejected() {
    let env = TestEnv::new();
    env.import("vsphere.csv", "vsphere");
    let before = env.hosts_toml();
    let empty = env.path("empty.csv");
    std::fs::write(&empty, "key,name,ip\n").unwrap();
    env.cmd()
        .args(["import", "--yes", "--source", "vsphere"])
        .arg(&empty)
        .assert()
        .failure()
        .stderr(contains(
            "contains no records; importing it would mark every vsphere host missing",
        ));
    assert_eq!(env.hosts_toml(), before);
}

#[test]
fn update_only_enriches_existing_hosts_and_skips_new_ones() {
    let env = TestEnv::new();
    env.import("vsphere.csv", "vsphere");
    env.cmd()
        .args(["import", "--yes", "--update-only", "--source", "netbox"])
        .arg(fixture("netbox-extra.csv"))
        .assert()
        .success()
        .stdout(contains("+0 new  ~3 updated  0 missing  0 conflicts"))
        .stdout(contains("(1 new record skipped: --update-only)"));
    assert_eq!(env.hosts_toml().matches("[[host]]").count(), 4);
    assert!(!env.hosts_toml().contains("decommissioned-box"));
    assert_eq!(env.hosts_toml().matches("[host.src.netbox]").count(), 3);
}
