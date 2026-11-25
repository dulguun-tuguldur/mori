// ABOUTME: End-to-end tests driving the real TUI in a pseudo-terminal.
// ABOUTME: Covers connect (exec/return/tmux), pick, adding, tagging, $EDITOR reload, and prefiltering.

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
fn slash_search_then_enter_connects() {
    let env = env_with_inventory();
    let mut tui = env.tui(&[]);
    tui.send("/replica\r");
    tui.wait_for("Hosts 1/4");
    tui.send("\r");
    assert_eq!(tui.wait_exit(), 0);
    assert_eq!(env.ssh_calls(), vec![vec!["10.10.30.12"]]);
    assert!(env.history_json().contains("\"count\": 1"));
}

#[test]
fn ambiguous_cli_query_opens_the_tui_prefiltered() {
    let env = env_with_inventory();
    let mut tui = env.tui(&["pg"]);
    tui.wait_for("> pg");
    tui.wait_for("Hosts 2/4");
    tui.press_esc();
    // The first Esc clears the filter; wait for the redraw before the second Esc quits,
    // so the boxed table (bigger to draw than the old plain list) finishes first.
    tui.wait_for("Hosts 4/4");
    tui.press_esc();
    assert_eq!(tui.wait_exit(), 0);
    assert!(env.ssh_calls().is_empty());
}

#[test]
fn pick_prints_the_command_instead_of_connecting() {
    let env = env_with_inventory();
    let out = env.path("picked.txt");
    let mut tui = env.tui_shell(&format!("\"$MORI\" pick replica > '{}'", out.display()));
    tui.wait_for("Hosts 1/4");
    tui.send("\r");
    assert_eq!(tui.wait_exit(), 0);
    assert_eq!(
        std::fs::read_to_string(&out).unwrap(),
        format!("{} 10.10.30.12\n", env.fake_ssh().display())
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
    tui.send("/runner\r");
    tui.wait_for("Hosts 1/4");
    tui.send("w");
    tui.wait_for("Tab complete");
    tui.send("project:foo\r");
    tui.wait_for("Saved");
    tui.wait_for("project:foo");
    tui.press_esc();
    // The first Esc clears the filter; wait for the redraw before the second Esc quits,
    // so the boxed table (bigger to draw than the old plain list) finishes first.
    tui.wait_for("Hosts 4/4");
    tui.press_esc();
    assert_eq!(tui.wait_exit(), 0);
    assert!(
        env.hosts_toml().contains("tags = [\"project:foo\"]"),
        "{}",
        env.hosts_toml()
    );
}

#[test]
fn adding_a_host_saves_it_and_puts_the_cursor_on_it() {
    let env = env_with_inventory();
    let mut tui = env.tui(&[]);
    tui.send("/runner\r");
    tui.wait_for("Hosts 1/4");
    tui.send("a");
    tui.wait_for("Add host");
    tui.send("deploy@10.9.9.9:2222\tbastion-2\r");
    tui.wait_for("Saved");
    // The filter hid the new host, so it was cleared to show it.
    tui.wait_for("Hosts 5/5");
    tui.send("\r");
    assert_eq!(tui.wait_exit(), 0);
    assert_eq!(
        env.ssh_calls(),
        vec![vec!["-l", "deploy", "-p", "2222", "10.9.9.9"]]
    );
    let hosts = env.hosts_toml();
    assert!(hosts.contains("name = \"bastion-2\""), "{hosts}");
    assert!(hosts.contains("address = \"10.9.9.9\""), "{hosts}");
}

#[test]
fn return_mode_comes_back_to_the_list() {
    let env = env_with_inventory();
    env.write_config("strip_domains = [\"ipa.internal\"]\nlaunch_mode = \"return\"\n");
    let mut tui = env.tui(&[]);
    tui.send("/legacy\r");
    tui.wait_for("Hosts 1/4");
    tui.send("\r");
    // After ssh exits the TUI is back, still filtered, and the host is now recent.
    tui.wait_for("1× · last just now");
    tui.press_esc();
    // The first Esc clears the filter; wait for the redraw before the second Esc quits,
    // so the boxed table (bigger to draw than the old plain list) finishes first.
    tui.wait_for("Hosts 4/4");
    tui.press_esc();
    assert_eq!(tui.wait_exit(), 0);
    assert_eq!(env.ssh_calls(), vec![vec!["10.10.40.5"]]);
}

#[test]
fn tmux_action_opens_a_window_and_keeps_the_tui() {
    let env = env_with_inventory();
    let mut tui = env.tui_shell("TMUX=/tmp/tmux-test,1,0 \"$MORI\"");
    tui.send("/runner\r");
    tui.wait_for("Hosts 1/4");
    tui.send("t");
    tui.wait_for("Opened 1 tmux window");
    tui.press_esc();
    // The first Esc clears the filter; wait for the redraw before the second Esc quits,
    // so the boxed table (bigger to draw than the old plain list) finishes first.
    tui.wait_for("Hosts 4/4");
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
            "10.10.20.31"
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
    tui.wait_for("4 hosts");
    tui.send("e");
    tui.wait_for("Reloaded hosts.toml");
    tui.wait_for("edited-box");
    tui.wait_for("Hosts 1/1");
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
    tui.wait_for("Hosts 1/4");
    tui.send("\r");
    assert_eq!(tui.wait_exit(), 0);
    let picked = std::fs::read_to_string(&out).unwrap();
    assert!(picked.ends_with(" 10.10.30.12\n"), "{picked}");
}

#[test]
fn search_round_trip_filters_then_esc_restores_all_hosts() {
    let env = env_with_inventory();
    let mut tui = env.tui(&[]);
    tui.wait_for("Hosts 4/4");
    tui.send("/pg");
    tui.wait_for("Hosts 2/4");
    tui.press_esc();
    tui.wait_for("Hosts 4/4");
    tui.send("q");
    assert_eq!(tui.wait_exit(), 0);
    assert!(env.ssh_calls().is_empty());
}

/// Connect targets in the order the TUI shows hosts on an empty query.
fn targets_in_list_order(env: &TestEnv) -> Vec<String> {
    let output = env.cmd().arg("list").output().unwrap();
    String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|line| line.split('\t').nth(1).unwrap().to_string())
        .collect()
}

#[test]
fn j_moves_before_connecting() {
    let env = env_with_inventory();
    let targets = targets_in_list_order(&env);
    let mut tui = env.tui(&[]);
    tui.wait_for("Hosts 4/4");
    tui.send("j");
    tui.send("\r");
    assert_eq!(tui.wait_exit(), 0);
    assert_eq!(env.ssh_calls(), vec![vec![targets[1].clone()]]);
}

#[test]
fn ctrl_d_moves_half_a_page_before_connecting() {
    // 24-row pty: 11 host rows, so ^d moves 5 and stops at the last of the 4 hosts.
    let env = env_with_inventory();
    let targets = targets_in_list_order(&env);
    let mut tui = env.tui(&[]);
    tui.wait_for("Hosts 4/4");
    tui.send("\x04");
    tui.send("\r");
    assert_eq!(tui.wait_exit(), 0);
    assert_eq!(env.ssh_calls(), vec![vec![targets[3].clone()]]);
}
