// ABOUTME: Integration tests for connecting (`mori <query>`, `mori -`) and `mori list`.
// ABOUTME: ssh is replaced by a fake script that records the arguments it receives.

mod common;

use common::TestEnv;
use predicates::str::contains;

fn env_with_vsphere() -> TestEnv {
    let env = TestEnv::new();
    env.import("vsphere.csv", "vsphere");
    env
}

#[test]
fn unique_match_connects_to_fqdn() {
    let env = env_with_vsphere();
    env.cmd().arg("runner").assert().success();
    assert_eq!(env.ssh_calls(), vec![vec!["runner3.ipa.internal"]]);
}

#[test]
fn host_without_fqdn_connects_to_ip() {
    let env = env_with_vsphere();
    env.cmd().arg("legacy").assert().success();
    assert_eq!(env.ssh_calls(), vec![vec!["10.10.40.5"]]);
}

#[test]
fn default_user_is_passed_to_ssh() {
    let env = env_with_vsphere();
    env.write_config("default_user = \"dulguun\"\n");
    env.cmd().arg("runner").assert().success();
    assert_eq!(
        env.ssh_calls(),
        vec![vec!["-l", "dulguun", "runner3.ipa.internal"]]
    );
}

#[test]
fn ambiguous_query_lists_matches_and_does_not_connect() {
    let env = env_with_vsphere();
    env.cmd()
        .arg("pg")
        .assert()
        .failure()
        .stderr(contains("2 hosts match \"pg\""));
    assert!(env.ssh_calls().is_empty());
}

#[test]
fn no_match_fails() {
    let env = env_with_vsphere();
    env.cmd()
        .arg("zzzz")
        .assert()
        .failure()
        .stderr(contains("no hosts match \"zzzz\""));
    assert!(env.ssh_calls().is_empty());
}

#[test]
fn dash_reconnects_to_last_host() {
    let env = env_with_vsphere();
    env.cmd().arg("legacy").assert().success();
    env.cmd().arg("runner").assert().success();
    env.cmd().arg("-").assert().success();
    assert_eq!(
        env.ssh_calls().last().unwrap(),
        &vec!["runner3.ipa.internal".to_string()]
    );
}

#[test]
fn dash_without_history_fails() {
    let env = env_with_vsphere();
    env.cmd()
        .arg("-")
        .assert()
        .failure()
        .stderr(contains("no previous connection"));
}

#[test]
fn host_without_address_is_reported() {
    let env = TestEnv::new();
    let csv = env.path("noaddr.csv");
    std::fs::write(&csv, "key,name\nvm-9,noaddr-box\n").unwrap();
    env.cmd()
        .args(["import", "--yes", "--source", "vsphere"])
        .arg(&csv)
        .assert()
        .success();
    env.cmd()
        .arg("noaddr")
        .assert()
        .failure()
        .stderr(contains("noaddr-box has no address to connect to"));
    assert!(env.ssh_calls().is_empty());
}

#[test]
fn corrupt_history_warns_and_still_connects() {
    let env = env_with_vsphere();
    std::fs::create_dir_all(env.path("state")).unwrap();
    std::fs::write(env.path("state").join("history.json"), "{nope").unwrap();
    env.cmd()
        .arg("runner")
        .assert()
        .success()
        .stderr(contains("warning"))
        .stderr(contains("starting with empty history"));
    assert_eq!(env.ssh_calls().len(), 1);
    assert!(env.history_json().contains("\"count\": 1"));
}

#[test]
fn list_prints_tab_separated_lines() {
    let env = env_with_vsphere();
    env.write_config("strip_domains = [\"ipa.internal\"]\n");
    env.cmd()
        .args(["list", "runner"])
        .assert()
        .success()
        .stdout("runner3\trunner3.ipa.internal\t\n");
}

#[test]
fn list_json() {
    let env = env_with_vsphere();
    let output = env
        .cmd()
        .args(["list", "--json", "legacy"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let rows: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(rows[0]["name"], "legacy-ftp");
    assert_eq!(rows[0]["target"], "10.10.40.5");
    assert_eq!(rows.as_array().unwrap().len(), 1);
}

#[test]
fn bare_mori_lists_all_hosts() {
    let env = env_with_vsphere();
    let output = env.cmd().output().unwrap();
    assert!(output.status.success());
    assert_eq!(String::from_utf8(output.stdout).unwrap().lines().count(), 4);
}

#[test]
fn tmux_mode_inside_tmux_opens_a_window() {
    let env = env_with_vsphere();
    env.write_config("launch_mode = \"tmux\"\n");
    env.cmd()
        .env("TMUX", "/tmp/tmux-test,1,0")
        .arg("runner")
        .assert()
        .success();
    assert!(env.ssh_calls().is_empty());
    let ssh = env.fake_ssh().display().to_string();
    assert_eq!(
        env.tmux_calls(),
        vec![vec![
            "new-window",
            "-n",
            "runner3.ipa.internal",
            "--",
            ssh.as_str(),
            "runner3.ipa.internal"
        ]]
    );
}

#[test]
fn tmux_mode_outside_tmux_runs_ssh() {
    let env = env_with_vsphere();
    env.write_config("launch_mode = \"tmux\"\n");
    env.cmd().arg("runner").assert().success();
    assert!(env.tmux_calls().is_empty());
    assert_eq!(env.ssh_calls(), vec![vec!["runner3.ipa.internal"]]);
}

#[test]
fn pick_needs_a_terminal() {
    let env = env_with_vsphere();
    env.cmd()
        .args(["pick", "runner"])
        .assert()
        .failure()
        .stderr(contains("mori pick needs a terminal on stdin"));
}
