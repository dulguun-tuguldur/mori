// ABOUTME: End-to-end tests driving the real TUI in a pseudo-terminal.
// ABOUTME: Covers connect (exec/return/tmux), pick, tagging, $EDITOR reload, and prefiltering.

mod common;

use std::os::unix::fs::PermissionsExt;

use common::TestEnv;

fn env_with_inventory() -> TestEnv {
    let env = TestEnv::new();
    env.write_config("strip_domains = [\"ipa.internal\"]\n");
    env.import("vsphere.csv", "vsphere");
    env.import("freeipa.json", "freeipa");
    env.import("netbox.csv", "netbox");
    env
}

#[test]
fn enter_enter_connects_to_the_selected_host() {
    let env = env_with_inventory();
    let mut tui = env.tui(&[]);
    tui.send("replica");
    tui.wait_for("1 / 4");
    tui.send("\r");
    tui.wait_for("c  connect");
    tui.send("\r");
    assert_eq!(tui.wait_exit(), 0);
    assert_eq!(env.ssh_calls(), vec![vec!["pg-replica-2.ipa.internal"]]);
    assert!(env.history_json().contains("\"count\": 1"));
}

#[test]
fn ambiguous_cli_query_opens_the_tui_prefiltered() {
    let env = env_with_inventory();
    let mut tui = env.tui(&["pg"]);
    tui.wait_for("> pg");
    tui.wait_for("2 / 4");
    tui.press_esc();
    tui.press_esc();
    assert_eq!(tui.wait_exit(), 0);
    assert!(env.ssh_calls().is_empty());
}

#[test]
fn pick_prints_the_command_instead_of_connecting() {
    let env = env_with_inventory();
    let out = env.path("picked.txt");
    let mut tui = env.tui_shell(&format!("\"$MORI\" pick replica > '{}'", out.display()));
    tui.wait_for("1 / 4");
    tui.send("\r");
    tui.wait_for("c  connect");
    tui.send("\r");
    assert_eq!(tui.wait_exit(), 0);
    assert_eq!(
        std::fs::read_to_string(&out).unwrap(),
        format!("{} pg-replica-2.ipa.internal\n", env.fake_ssh().display())
    );
    assert!(env.ssh_calls().is_empty());
    assert!(env.history_json().contains("\"count\": 1"));
}

#[test]
fn pick_cancelled_with_esc_exits_non_zero() {
    let env = env_with_inventory();
    let mut tui = env.tui_shell("\"$MORI\" pick; echo \"exit=$?\"");
    tui.press_esc();
    tui.wait_exit();
    assert!(tui.output().contains("exit=1"), "{}", tui.output());
}

#[test]
fn tagging_in_the_tui_saves_hosts_toml() {
    let env = env_with_inventory();
    let mut tui = env.tui(&[]);
    tui.send("runner");
    tui.wait_for("1 / 4");
    tui.send("\r");
    tui.wait_for("g  edit tags");
    tui.send("g");
    tui.wait_for("tab complete");
    tui.send("project:foo\r");
    tui.wait_for("Saved");
    tui.wait_for("project:foo");
    tui.press_esc();
    tui.press_esc();
    assert_eq!(tui.wait_exit(), 0);
    assert!(
        env.hosts_toml().contains("tags = [\"project:foo\"]"),
        "{}",
        env.hosts_toml()
    );
}

#[test]
fn return_mode_comes_back_to_the_list() {
    let env = env_with_inventory();
    env.write_config("strip_domains = [\"ipa.internal\"]\nlaunch_mode = \"return\"\n");
    let mut tui = env.tui(&[]);
    tui.send("legacy");
    tui.wait_for("1 / 4");
    tui.send("\r");
    tui.wait_for("c  connect");
    tui.send("\r");
    // After ssh exits the TUI is back, still filtered, and the host is now recent.
    tui.wait_for("last: just now · 1×");
    tui.press_esc();
    tui.press_esc();
    assert_eq!(tui.wait_exit(), 0);
    assert_eq!(env.ssh_calls(), vec![vec!["10.10.40.5"]]);
}

#[test]
fn tmux_action_opens_a_window_and_keeps_the_tui() {
    let env = env_with_inventory();
    let mut tui = env.tui_shell("TMUX=/tmp/tmux-test,1,0 \"$MORI\"");
    tui.send("runner");
    tui.wait_for("1 / 4");
    tui.send("\r");
    tui.wait_for("t  open in tmux window");
    tui.send("t");
    tui.wait_for("Opened 1 tmux window");
    tui.press_esc();
    tui.press_esc();
    assert_eq!(tui.wait_exit(), 0);
    let ssh = env.fake_ssh().display().to_string();
    assert_eq!(
        env.tmux_calls(),
        vec![vec![
            "new-window",
            "-n",
            "runner3",
            "--",
            ssh.as_str(),
            "runner3.ipa.internal"
        ]]
    );
    assert!(env.ssh_calls().is_empty());
}

#[test]
fn editor_changes_are_reloaded() {
    let env = env_with_inventory();
    let replacement = env.path("replacement.toml");
    std::fs::write(
        &replacement,
        "[[host]]\nid = \"01EDIT\"\nname = \"edited-box\"\naddress = \"10.9.9.9\"\n",
    )
    .unwrap();
    let editor = env.path("fake-editor");
    std::fs::write(
        &editor,
        format!("#!/bin/sh\ncp '{}' \"$1\"\n", replacement.display()),
    )
    .unwrap();
    std::fs::set_permissions(&editor, std::fs::Permissions::from_mode(0o755)).unwrap();

    let mut tui = env.tui_shell(&format!("EDITOR='{}' \"$MORI\"", editor.display()));
    tui.send("\r");
    tui.wait_for("e  edit hosts.toml");
    tui.send("e");
    tui.wait_for("Reloaded hosts.toml");
    tui.wait_for("edited-box");
    tui.wait_for("1 / 1");
    tui.press_esc();
    assert_eq!(tui.wait_exit(), 0);
}

#[test]
fn works_when_stdin_is_opened_from_dev_tty() {
    // Shell widgets start mori with `</dev/tty`. On macOS crossterm's default input
    // backend (kqueue) cannot poll /dev/tty; the use-dev-tty feature switches to poll().
    let env = env_with_inventory();
    let out = env.path("picked.txt");
    let mut tui = env.tui_shell(&format!(
        "\"$MORI\" pick replica </dev/tty > '{}'",
        out.display()
    ));
    tui.wait_for("1 / 4");
    tui.send("\r");
    tui.wait_for("c  connect");
    tui.send("\r");
    assert_eq!(tui.wait_exit(), 0);
    let picked = std::fs::read_to_string(&out).unwrap();
    assert!(picked.ends_with(" pg-replica-2.ipa.internal\n"), "{picked}");
}
