// ABOUTME: End-to-end test of a full day-one workflow through the real binary.
// ABOUTME: Import three sources, search by tag, connect, re-import, and reconnect.

mod common;

use common::TestEnv;

fn stdout(env: &TestEnv, args: &[&str]) -> String {
    let output = env.cmd().args(args).output().unwrap();
    assert!(output.status.success(), "{args:?} failed: {output:?}");
    assert!(output.stderr.is_empty(), "unexpected stderr: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn import_search_connect_reimport_reconnect() {
    let env = TestEnv::new();
    env.write_config("strip_domains = [\"ipa.internal\"]\n");

    env.import("vsphere.csv", "vsphere");
    env.import("freeipa.json", "freeipa");
    env.import("netbox.csv", "netbox");

    // Three sources, still four hosts: records merged instead of duplicating.
    assert_eq!(stdout(&env, &["list"]).lines().count(), 4);

    // NetBox roles are searchable as tags.
    let postgres = stdout(&env, &["list", "role:postgres"]);
    assert_eq!(
        postgres,
        "pg-main-1\t10.10.30.11\trole:postgres\n\
         pg-replica-2\t10.10.30.12\trole:postgres\n"
    );

    // Tags from every source show up on the merged host.
    assert_eq!(
        stdout(&env, &["list", "runner"]),
        "runner3\t10.10.20.31\thostgroup:ci role:ci-runner\n"
    );

    env.cmd().args(["pg", "rep"]).assert().success();
    assert_eq!(env.ssh_calls(), vec![vec!["10.10.30.12"]]);

    // The VM behind legacy-ftp is deleted in vSphere.
    env.cmd()
        .args(["import", "--yes", "--source", "vsphere"])
        .arg(common::fixture("vsphere-later.csv"))
        .assert()
        .success();
    assert_eq!(
        stdout(&env, &["list", "is:gone"]),
        "legacy-ftp\t10.10.40.5\t\n"
    );

    // Most recently used host now ranks first on an empty query.
    assert!(stdout(&env, &["list"]).starts_with("pg-replica-2\t"));

    env.cmd().arg("-").assert().success();
    assert_eq!(
        env.ssh_calls(),
        vec![vec!["10.10.30.12"], vec!["10.10.30.12"]]
    );
    assert!(env.history_json().contains("\"count\": 2"));
}
