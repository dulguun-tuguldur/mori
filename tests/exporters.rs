// ABOUTME: Tests for exporters/vsphere.sh and exporters/netbox.sh with fake govc and curl.
// ABOUTME: Requires jq; the scripts' output is also imported into mori end to end.

mod common;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Output;

use common::{TestEnv, fixture};
use predicates::str::contains;
use serde_json::{Value, json};

/// govc stand-in serving tests/fixtures/govc; FAKE_GOVC_FAIL=<subcommand> makes it fail.
const FAKE_GOVC: &str = r#"#!/bin/sh
if [ "${FAKE_GOVC_FAIL:-}" = "$1" ]; then echo "fake govc: $1 failed" >&2; exit 1; fi
case "$1" in
  find) cat "$GOVC_FIXTURES/find.txt" ;;
  vm.info) cat "$GOVC_FIXTURES/$(basename "$3").json" ;;
  *) echo "fake govc: unexpected $*" >&2; exit 1 ;;
esac
"#;

fn exporter(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("exporters")
        .join(name)
}

/// A bin directory holding the fakes, put first on PATH.
fn fake_bin(env: &TestEnv) -> PathBuf {
    let bin = env.path("bin");
    std::fs::create_dir_all(&bin).unwrap();
    install(&bin, "govc", FAKE_GOVC);
    bin
}

fn install(bin: &Path, name: &str, script: &str) {
    let path = bin.join(name);
    std::fs::write(&path, script).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn run_exporter(env: &TestEnv, name: &str, vars: &[(&str, String)]) -> Output {
    let path = format!(
        "{}:{}",
        fake_bin(env).display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let mut cmd = env.std_cmd(exporter(name));
    cmd.env("PATH", path).env("GOVC_FIXTURES", fixture("govc"));
    for (key, value) in vars {
        cmd.env(key, value);
    }
    cmd.output().unwrap()
}

fn vsphere(env: &TestEnv, extra: &[(&str, String)]) -> Output {
    let mut vars = vec![("GOVC_URL", "https://vc.test/sdk".to_string())];
    vars.extend(extra.iter().cloned());
    run_exporter(env, "vsphere.sh", &vars)
}

fn stdout_json(output: &Output) -> Value {
    assert!(output.status.success(), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).to_string()
}

#[test]
fn vsphere_exports_vms_skipping_templates() {
    let env = TestEnv::new();
    let records = stdout_json(&vsphere(&env, &[]));
    assert_eq!(
        records,
        json!([
            {"key": "vm-101", "name": "VM-runner03", "ip": "10.10.20.31",
             "fqdn": "runner3.ipa.internal", "folder": "/DC1/vm/Misc", "tags": []},
            {"key": "vm-102", "name": "VM-pgmain", "ip": "10.10.30.11",
             "fqdn": "pg-main-1.ipa.internal", "folder": "/DC1/vm/Misc", "tags": []},
            {"key": "vm-104", "name": "legacy-ftp", "ip": null,
             "fqdn": null, "folder": "/DC1/vm/Old", "tags": ["power:off"]}
        ])
    );
}

#[test]
fn vsphere_export_imports_into_mori() {
    let env = TestEnv::new();
    env.write_config("strip_domains = [\"ipa.internal\"]\n");
    let output = vsphere(&env, &[]);
    assert!(output.status.success(), "{output:?}");
    let file = env.path("vms.json");
    std::fs::write(&file, &output.stdout).unwrap();
    env.cmd()
        .args(["import", "--yes", "--source", "vsphere"])
        .arg(&file)
        .assert()
        .success()
        .stdout(contains("+3 new"));
    env.cmd()
        .args(["list", "runner"])
        .assert()
        .success()
        .stdout("runner3\trunner3.ipa.internal\t\n");
    env.cmd()
        .args(["list", "power:off"])
        .assert()
        .success()
        .stdout("legacy-ftp\t-\tpower:off\n");
}

#[test]
fn vsphere_fails_loudly_when_govc_fails() {
    let env = TestEnv::new();
    for step in ["find", "vm.info"] {
        let output = vsphere(&env, &[("FAKE_GOVC_FAIL", step.to_string())]);
        assert!(!output.status.success(), "{step}: {output:?}");
        assert!(
            output.stdout.is_empty(),
            "{step}: no partial export on stdout"
        );
    }
}

#[test]
fn vsphere_refuses_to_export_nothing() {
    let env = TestEnv::new();
    let empty = env.path("empty-govc");
    std::fs::create_dir_all(&empty).unwrap();
    std::fs::write(empty.join("find.txt"), "").unwrap();
    let output = vsphere(&env, &[("GOVC_FIXTURES", empty.display().to_string())]);
    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("no VMs found under /"),
        "{output:?}"
    );
}

#[test]
fn vsphere_requires_govc_url() {
    let env = TestEnv::new();
    let output = run_exporter(&env, "vsphere.sh", &[]);
    assert!(!output.status.success());
    assert!(stderr(&output).contains("set GOVC_URL"), "{output:?}");
}
