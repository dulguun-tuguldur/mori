// ABOUTME: Integration tests for `mori import-history`.
// ABOUTME: Seeds history from a zsh history file and checks the resulting ranking.

mod common;

use common::TestEnv;
use predicates::str::contains;

const ZSH_HISTORY: &str = "\
: 1727000000:0;ssh 10.10.30.12
: 1727100000:0;ssh -p 22 dulguun@10.10.30.12 uptime
: 1727200000:0;ssh pg-replica-2.ipa.internal
: 1727300000:0;ls -la
: 1727400000:0;ssh 10.10.40.5
: 1727500000:0;ssh 192.168.99.99
ssh 192.168.99.99
";

fn env_with_history_file() -> TestEnv {
    let env = TestEnv::new();
    env.write_config("strip_domains = [\"ipa.internal\"]\n");
    env.import("vsphere.csv", "vsphere");
    std::fs::write(env.path(".zsh_history"), ZSH_HISTORY).unwrap();
    env
}

#[test]
fn dry_run_reports_without_writing() {
    let env = env_with_history_file();
    env.cmd()
        .args(["import-history", "--dry-run"])
        .assert()
        .success()
        .stdout(contains("6 ssh commands in "))
        .stdout(contains(": 4 matched 2 hosts, 2 unmatched."))
        .stdout(contains("     3×  pg-replica-2\n"))
        .stdout(contains("     1×  legacy-ftp\n"))
        .stdout(contains("Not in the inventory: 192.168.99.99 (2)"));
    assert_eq!(env.history_json(), "");
}

#[test]
fn seeds_history_so_frequent_hosts_rank_first() {
    let env = env_with_history_file();
    env.cmd()
        .arg("import-history")
        .assert()
        .success()
        .stdout(contains("Updated "));
    assert!(env.history_json().contains("\"count\": 3"));
    let output = env.cmd().arg("list").output().unwrap();
    let listing = String::from_utf8(output.stdout).unwrap();
    assert!(listing.starts_with("pg-replica-2\t"), "{listing}");
}

#[test]
fn explicit_file_option() {
    let env = TestEnv::new();
    env.import("vsphere.csv", "vsphere");
    let file = env.path("other_history");
    std::fs::write(&file, "ssh 10.10.40.5\n").unwrap();
    env.cmd()
        .args(["import-history", "--dry-run", "--file"])
        .arg(&file)
        .assert()
        .success()
        .stdout(contains(": 1 matched 1 hosts, 0 unmatched."));
}

#[test]
fn missing_file_is_an_error() {
    let env = TestEnv::new();
    env.cmd()
        .arg("import-history")
        .assert()
        .failure()
        .stderr(contains("failed to read"))
        .stderr(contains(".zsh_history"));
}
