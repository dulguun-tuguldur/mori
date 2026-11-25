// ABOUTME: Integration tests for `mori add`, which adds a host by hand.
// ABOUTME: Covers [user@]host[:port] parsing, flags that override it, and rejected input.

mod common;

use common::TestEnv;
use predicates::str::contains;

#[test]
fn added_host_is_listed_and_connectable() {
    let env = TestEnv::new();
    env.cmd()
        .args(["add", "deploy@10.9.9.9:2222", "--name", "bastion-2"])
        .args(["--tag", "env:dev", "--tag", "ci"])
        .assert()
        .success()
        .stdout("Added bastion-2\n");

    env.cmd()
        .args(["list", "bastion"])
        .assert()
        .success()
        .stdout("bastion-2\t10.9.9.9\tenv:dev ci\n");

    env.cmd().arg("bastion").assert().success();
    assert_eq!(
        env.ssh_calls(),
        vec![vec!["-l", "deploy", "-p", "2222", "10.9.9.9"]]
    );
}

#[test]
fn user_and_port_flags_win_over_the_destination() {
    let env = TestEnv::new();
    env.cmd()
        .args([
            "add",
            "root@db9.lan:2200",
            "--user",
            "admin",
            "--port",
            "22",
        ])
        .assert()
        .success()
        .stdout("Added db9.lan\n");
    let hosts = env.hosts_toml();
    assert!(hosts.contains("address = \"db9.lan\""), "{hosts}");
    assert!(hosts.contains("user = \"admin\""), "{hosts}");
    assert!(hosts.contains("port = 22"), "{hosts}");
}

#[test]
fn adding_keeps_existing_hosts() {
    let env = TestEnv::new();
    env.import("vsphere.csv", "vsphere");
    env.cmd().args(["add", "10.9.9.9"]).assert().success();
    assert_eq!(env.hosts_toml().matches("[[host]]").count(), 5);
}

#[test]
fn bad_destination_is_rejected_without_writing() {
    let env = TestEnv::new();
    env.cmd()
        .args(["add", "db9:ssh"])
        .assert()
        .failure()
        .stderr("mori: Port must be a number from 1 to 65535\n");
    env.cmd()
        .args(["add", "db9", "--port", "0"])
        .assert()
        .failure()
        .stderr(contains("--port"));
    assert!(!env.config_dir().join("hosts.toml").exists());
}
