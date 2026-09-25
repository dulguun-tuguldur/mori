// ABOUTME: Integration tests for `mori prune`.
// ABOUTME: Default prunes hosts every source dropped; --source prunes hosts one source dropped.

mod common;

use common::{TestEnv, fixture};
use predicates::str::contains;

fn import_file(env: &TestEnv, name: &str, source: &str) {
    env.cmd()
        .args(["import", "--yes", "--source", source])
        .arg(fixture(name))
        .assert()
        .success();
}

#[test]
fn nothing_to_prune_on_a_fresh_import() {
    let env = TestEnv::new();
    env.import("vsphere.csv", "vsphere");
    env.cmd()
        .args(["prune", "--yes"])
        .assert()
        .success()
        .stdout("Nothing to prune.\n");
}

#[test]
fn prunes_hosts_every_source_dropped() {
    let env = TestEnv::new();
    env.write_config("strip_domains = [\"ipa.internal\"]\n");
    env.import("vsphere.csv", "vsphere");
    import_file(&env, "vsphere-later.csv", "vsphere");
    let before = env.hosts_toml();

    env.cmd()
        .args(["prune", "--yes"])
        .assert()
        .success()
        .stdout(contains("1 host to delete:"))
        .stdout(contains("  - legacy-ftp (missing from vsphere since "))
        .stdout(contains("Deleted 1."));
    assert_eq!(env.hosts_toml().matches("[[host]]").count(), 3);
    assert!(!env.hosts_toml().contains("legacy-ftp"));
    let backup = std::fs::read_to_string(env.config_dir().join("hosts.toml.bak")).unwrap();
    assert_eq!(backup, before);
}

#[test]
fn hosts_missing_from_one_source_need_the_source_option() {
    let env = TestEnv::new();
    env.write_config("strip_domains = [\"ipa.internal\"]\n");
    env.import("vsphere.csv", "vsphere");
    import_file(&env, "netbox.csv", "netbox");
    import_file(&env, "netbox-later.csv", "netbox");

    env.cmd()
        .args(["prune", "--yes"])
        .assert()
        .success()
        .stdout(contains("Nothing to prune."))
        .stdout(contains(
            "1 more missing from only some sources; use --source <label> to prune those.",
        ));
    assert_eq!(env.hosts_toml().matches("[[host]]").count(), 4);

    env.cmd()
        .args(["prune", "--yes", "--source", "netbox"])
        .assert()
        .success()
        .stdout(contains("  - pg-replica-2 (missing from netbox since "));
    assert_eq!(env.hosts_toml().matches("[[host]]").count(), 3);
}

#[test]
fn declining_the_prompt_keeps_hosts() {
    let env = TestEnv::new();
    env.import("vsphere.csv", "vsphere");
    import_file(&env, "vsphere-later.csv", "vsphere");
    env.cmd()
        .arg("prune")
        .write_stdin("n\n")
        .assert()
        .success()
        .stdout(contains("Delete? [y/N] Nothing changed."));
    assert_eq!(env.hosts_toml().matches("[[host]]").count(), 4);
}
