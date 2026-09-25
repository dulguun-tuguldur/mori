// ABOUTME: Shared helpers for integration and end-to-end tests.
// ABOUTME: Each TestEnv has private config/state dirs and fake ssh/tmux that log their argv.
// ABOUTME: Tui drives mori in a pseudo-terminal and reads the screen through a vt100 emulator.
#![allow(dead_code)]

use std::ffi::OsStr;
use std::io::ErrorKind;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::thread::sleep;
use std::time::{Duration, Instant};

use assert_cmd::Command;
use expectrl::Expect;
use expectrl::process::unix::WaitStatus;
use expectrl::session::OsSession;
use tempfile::TempDir;

const ROWS: u16 = 24;
const COLS: u16 = 80;
const TIMEOUT: Duration = Duration::from_secs(10);

/// Logs its arguments, one per line, to "<script path>.log", then "---".
const FAKE_COMMAND: &str = r#"#!/bin/sh
log="$0.log"
for arg in "$@"; do printf '%s\n' "$arg" >> "$log"; done
printf -- '---\n' >> "$log"
"#;

/// Variables from the developer's shell that would change mori's behavior in tests.
const UNSET: [&str; 4] = ["TMUX", "EDITOR", "VISUAL", "XDG_CONFIG_HOME"];

pub struct TestEnv {
    dir: TempDir,
}

impl TestEnv {
    pub fn new() -> TestEnv {
        let dir = tempfile::tempdir().unwrap();
        for name in ["fake-ssh", "fake-tmux"] {
            let path = dir.path().join(name);
            std::fs::write(&path, FAKE_COMMAND).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        std::fs::create_dir_all(dir.path().join("config")).unwrap();
        TestEnv { dir }
    }

    /// `program` with the test environment applied.
    pub fn std_cmd(&self, program: impl AsRef<OsStr>) -> std::process::Command {
        let mut cmd = std::process::Command::new(program);
        for name in UNSET {
            cmd.env_remove(name);
        }
        cmd.env("HOME", self.dir.path())
            .env("TERM", "xterm-256color")
            .env("MORI_CONFIG_DIR", self.config_dir())
            .env("MORI_STATE_DIR", self.dir.path().join("state"))
            .env("MORI_SSH", self.fake_ssh())
            .env("MORI_TMUX", self.path("fake-tmux"));
        cmd
    }

    /// mori with a non-terminal stdin, so it never opens the TUI.
    pub fn cmd(&self) -> Command {
        let mut cmd = self.std_cmd(mori_binary());
        cmd.stdin(Stdio::null());
        Command::from_std(cmd)
    }

    /// mori running in an 80x24 pseudo-terminal, for driving the TUI.
    pub fn tui(&self, args: &[&str]) -> Tui {
        let mut cmd = self.std_cmd(mori_binary());
        cmd.args(args);
        Tui::spawn(cmd)
    }

    /// An interactive zsh without rc files, with mori on PATH, in a pseudo-terminal.
    pub fn zsh(&self) -> Tui {
        let bin_dir = mori_binary().parent().unwrap().to_path_buf();
        let path = format!(
            "{}:{}",
            bin_dir.display(),
            std::env::var("PATH").unwrap_or_default()
        );
        let mut cmd = self.std_cmd("zsh");
        cmd.env("PATH", path).args(["-f", "-i"]);
        Tui::start(cmd)
    }

    /// A shell script in a pseudo-terminal with the test environment; `$MORI` is the binary.
    pub fn tui_shell(&self, script: &str) -> Tui {
        let mut cmd = self.std_cmd("sh");
        cmd.env("MORI", mori_binary()).arg("-c").arg(script);
        Tui::spawn(cmd)
    }

    pub fn fake_ssh(&self) -> PathBuf {
        self.path("fake-ssh")
    }

    pub fn config_dir(&self) -> PathBuf {
        self.dir.path().join("config")
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    pub fn write_config(&self, text: &str) {
        std::fs::write(self.config_dir().join("config.toml"), text).unwrap();
    }

    pub fn hosts_toml(&self) -> String {
        std::fs::read_to_string(self.config_dir().join("hosts.toml")).unwrap_or_default()
    }

    pub fn history_json(&self) -> String {
        std::fs::read_to_string(self.dir.path().join("state").join("history.json"))
            .unwrap_or_default()
    }

    /// Imports a fixture file without prompting.
    pub fn import(&self, fixture_name: &str, source: &str) {
        self.cmd()
            .args(["import", "--yes", "--source", source])
            .arg(fixture(fixture_name))
            .assert()
            .success();
    }

    /// Each ssh invocation as its list of arguments.
    pub fn ssh_calls(&self) -> Vec<Vec<String>> {
        self.calls("fake-ssh")
    }

    /// Each tmux invocation as its list of arguments.
    pub fn tmux_calls(&self) -> Vec<Vec<String>> {
        self.calls("fake-tmux")
    }

    fn calls(&self, name: &str) -> Vec<Vec<String>> {
        let log = std::fs::read_to_string(self.path(&format!("{name}.log"))).unwrap_or_default();
        log.split("---\n")
            .filter(|chunk| !chunk.is_empty())
            .map(|chunk| chunk.lines().map(String::from).collect())
            .collect()
    }
}

/// A program running in a pseudo-terminal, with its output fed to a terminal emulator
/// so tests can assert on the screen as a person would see it.
pub struct Tui {
    session: OsSession,
    parser: vt100::Parser,
    /// Everything the program printed, for failure messages.
    raw: Vec<u8>,
    eof: bool,
}

impl Tui {
    fn spawn(cmd: std::process::Command) -> Tui {
        let mut tui = Tui::start(cmd);
        // The first frame shows the host count; wait for it before typing.
        tui.wait_for("hosts");
        tui
    }

    /// Starts `cmd` without waiting for any output.
    pub fn start(cmd: std::process::Command) -> Tui {
        let mut session = expectrl::Session::spawn(cmd).unwrap();
        session
            .get_process_mut()
            .set_window_size(COLS, ROWS)
            .unwrap();
        Tui {
            session,
            parser: vt100::Parser::new(ROWS, COLS, 0),
            raw: Vec::new(),
            eof: false,
        }
    }

    /// Reads whatever output is available into the emulator.
    fn pump(&mut self) {
        let mut buf = [0u8; 8192];
        loop {
            match self.session.try_read(&mut buf) {
                Ok(0) => {
                    self.eof = true;
                    return;
                }
                Ok(n) => {
                    self.parser.process(&buf[..n]);
                    self.raw.extend_from_slice(&buf[..n]);
                }
                Err(err) if err.kind() == ErrorKind::WouldBlock => return,
                // Reading a pty whose program has exited fails with EIO on macOS and Linux.
                Err(_) => {
                    self.eof = true;
                    return;
                }
            }
        }
    }

    pub fn screen(&self) -> String {
        self.parser.screen().contents()
    }

    /// Waits until `text` is on screen, panicking with the screen after a timeout.
    pub fn wait_for(&mut self, text: &str) {
        let start = Instant::now();
        loop {
            self.pump();
            if self.screen().contains(text) {
                return;
            }
            if self.eof || start.elapsed() > TIMEOUT {
                panic!(
                    "waiting for {text:?}; screen:\n{}\nraw output: {:?}",
                    self.screen(),
                    String::from_utf8_lossy(&self.raw)
                );
            }
            sleep(Duration::from_millis(20));
        }
    }

    /// Waits until `condition` holds (e.g. a file was written), reading output meanwhile:
    /// pseudo-terminal buffers are small, and a program blocked on a full buffer stalls.
    pub fn wait_until(&mut self, what: &str, condition: impl Fn() -> bool) {
        let start = Instant::now();
        loop {
            self.pump();
            if condition() {
                return;
            }
            if start.elapsed() > TIMEOUT {
                panic!("timed out waiting until {what}; screen:\n{}", self.screen());
            }
            sleep(Duration::from_millis(20));
        }
    }

    pub fn send(&mut self, text: &str) {
        self.session.send(text).unwrap();
    }

    /// A lone ESC byte is only read as the Esc key if nothing follows it right away.
    pub fn press_esc(&mut self) {
        self.send("\x1b");
        sleep(Duration::from_millis(300));
    }

    /// Waits for the program to exit and returns its exit code.
    pub fn wait_exit(&mut self) -> i32 {
        let start = Instant::now();
        while !self.eof {
            if start.elapsed() > TIMEOUT {
                panic!("program did not exit; screen:\n{}", self.screen());
            }
            self.pump();
            sleep(Duration::from_millis(20));
        }
        match self.session.get_process().wait().unwrap() {
            WaitStatus::Exited(_, code) => code,
            other => panic!("unexpected exit: {other:?}"),
        }
    }

    /// Everything printed so far, as text (includes escape sequences).
    pub fn output(&mut self) -> String {
        self.pump();
        String::from_utf8_lossy(&self.raw).to_string()
    }
}

pub fn mori_binary() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_mori"))
}

pub fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join(name)
}
