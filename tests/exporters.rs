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

/// curl stand-in serving tests/fixtures/netbox; records its arguments and stdin.
const FAKE_CURL: &str = r#"#!/bin/sh
for arg in "$@"; do printf '%s\n' "$arg" >> "$0.args"; url=$arg; done
cat >> "$0.stdin"
if [ -n "${FAKE_CURL_FAIL:-}" ]; then echo "curl: (22) 403 Forbidden" >&2; exit 22; fi
case "$url" in
  *offset=2*) cat "$NETBOX_FIXTURES/page2.json" ;;
  *) cat "$NETBOX_FIXTURES/page1.json" ;;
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
    install(&bin, "curl", FAKE_CURL);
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
    cmd.env("PATH", path)
        .env("GOVC_FIXTURES", fixture("govc"))
        .env("NETBOX_FIXTURES", fixture("netbox"));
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

fn netbox(env: &TestEnv, extra: &[(&str, String)]) -> Output {
    let mut vars = vec![
        ("NETBOX_URL", "https://netbox.test/".to_string()),
        ("NETBOX_TOKEN", "abc123".to_string()),
    ];
    vars.extend(extra.iter().cloned());
    run_exporter(env, "netbox.sh", &vars)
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

#[test]
fn netbox_follows_pages_and_maps_roles() {
    let env = TestEnv::new();
    let records = stdout_json(&netbox(&env, &[]));
    assert_eq!(
        records,
        json!([
            {"key": "412", "name": "runner03", "ip": "10.10.20.31", "tags": ["role:ci-runner"]},
            {"key": "413", "name": "pg-main-1", "ip": "10.10.30.11", "tags": ["role:postgres"]},
            {"key": "999", "name": "ghost", "ip": null, "tags": []}
        ])
    );
}

#[test]
fn netbox_token_travels_on_stdin_not_in_arguments() {
    let env = TestEnv::new();
    assert!(netbox(&env, &[]).status.success());
    let args = std::fs::read_to_string(env.path("bin/curl.args")).unwrap();
    let stdin = std::fs::read_to_string(env.path("bin/curl.stdin")).unwrap();
    assert!(!args.contains("abc123"), "{args}");
    assert!(stdin.contains("Authorization: Token abc123"), "{stdin}");
    assert!(args.contains("https://netbox.test/api/virtualization/virtual-machines/?limit=200"));

    let env = TestEnv::new();
    assert!(
        netbox(&env, &[("NETBOX_TOKEN", "nbt_key.secret".into())])
            .status
            .success()
    );
    let stdin = std::fs::read_to_string(env.path("bin/curl.stdin")).unwrap();
    assert!(
        stdin.contains("Authorization: Bearer nbt_key.secret"),
        "{stdin}"
    );
}

#[test]
fn netbox_fails_loudly_on_http_errors() {
    let env = TestEnv::new();
    let output = netbox(&env, &[("FAKE_CURL_FAIL", "1".into())]);
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    assert!(
        stderr(&output).contains("netbox.sh: request failed"),
        "{output:?}"
    );
}

#[test]
fn netbox_import_with_update_only_just_adds_roles() {
    let env = TestEnv::new();
    env.import("vsphere.csv", "vsphere");
    let output = netbox(&env, &[]);
    assert!(output.status.success(), "{output:?}");
    let file = env.path("netbox.json");
    std::fs::write(&file, &output.stdout).unwrap();
    env.cmd()
        .args(["import", "--yes", "--update-only", "--source", "netbox"])
        .arg(&file)
        .assert()
        .success()
        .stdout(contains("~2 updated"))
        .stdout(contains("(1 new record skipped: --update-only)"));
    env.cmd()
        .args(["list", "role:postgres"])
        .assert()
        .success()
        .stdout(contains("pg-main-1.ipa.internal"));
    assert!(!env.hosts_toml().contains("ghost"));
}
