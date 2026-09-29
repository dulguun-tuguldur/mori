// ABOUTME: Tests for `mori init zsh`: syntax check and a real zsh using the keybinding.
// ABOUTME: Requires zsh (standard on macOS).

mod common;

use common::TestEnv;
use predicates::str::contains;

fn env_with_inventory() -> TestEnv {
    let env = TestEnv::new();
    env.write_config("strip_domains = [\"ipa.internal\"]\n");
    env.import("vsphere.csv", "vsphere");
    env
}

#[test]
fn prints_a_widget_that_zsh_accepts() {
    let env = TestEnv::new();
    let output = env.cmd().args(["init", "zsh"]).output().unwrap();
    assert!(output.status.success());
    let script = env.path("init.zsh");
    std::fs::write(&script, &output.stdout).unwrap();
    let check = std::process::Command::new("zsh")
        .arg("-n")
        .arg(&script)
        .output()
        .expect("zsh must be installed to run this test");
    assert!(check.status.success(), "{check:?}");
}

#[test]
fn custom_key() {
    let env = TestEnv::new();
    env.cmd()
        .args(["init", "zsh", "--key", "^o"])
        .assert()
        .success()
        .stdout(contains("bindkey '^o' mori-widget"));
}

#[test]
fn keybinding_opens_mori_with_the_typed_words_and_runs_the_choice() {
    let env = env_with_inventory();
    let mut zsh = env.zsh();
    // Split the prompt text in the typed command so the echo can't match the prompt.
    zsh.send("PS1='re''ady> '\r");
    zsh.wait_for("ready> ");
    zsh.send("eval \"$(mori init zsh)\"; echo lo''aded\r");
    zsh.wait_for("loaded");

    zsh.send("legacy");
    zsh.send("\x07"); // ^g
    // Only legacy-ftp matches, so the typed word became the query.
    zsh.wait_for("Hosts 1/4");
    zsh.send("\r");
    zsh.wait_until("zsh runs the chosen ssh command", || {
        !env.ssh_calls().is_empty()
    });
    assert_eq!(env.ssh_calls(), vec![vec!["10.10.40.5"]]);

    zsh.send("exit\r");
    zsh.wait_exit();
}

#[test]
fn esc_in_the_widget_leaves_the_command_line_alone() {
    let env = env_with_inventory();
    let mut zsh = env.zsh();
    zsh.send("PS1='re''ady> '\r");
    zsh.wait_for("ready> ");
    zsh.send("eval \"$(mori init zsh)\"; echo lo''aded\r");
    zsh.wait_for("loaded");

    zsh.send("\x07");
    zsh.wait_for("Hosts 4/4");
    // A lone ESC is only read as the Esc key if the TUI reads it before anything
    // else arrives; wait for the shell prompt to reappear (proof mori quit) instead
    // of a fixed delay, since the boxed table can take a moment to finish drawing.
    zsh.send("\x1b");
    zsh.wait_for("ready> ");
    zsh.send("echo st''ill-here\r");
    zsh.wait_for("still-here");
    assert!(env.ssh_calls().is_empty());

    zsh.send("exit\r");
    zsh.wait_exit();
}
