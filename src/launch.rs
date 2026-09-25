// ABOUTME: Builds ssh command lines for hosts and runs them: exec, child process, or tmux window.
// ABOUTME: The ssh and tmux binaries can be overridden with MORI_SSH / MORI_TMUX (used by tests).

use std::ffi::{OsStr, OsString};
use std::os::unix::process::CommandExt;
use std::process::{Command, ExitStatus};

use anyhow::{Context, bail};

use crate::model::Host;

/// Arguments for ssh, or None when the host has nothing to connect to.
pub fn ssh_args(host: &Host, default_user: Option<&str>) -> Option<Vec<String>> {
    let target = host.connect_target()?;
    let mut args = Vec::new();
    if let Some(user) = host.user.as_deref().or(default_user) {
        args.push("-l".to_string());
        args.push(user.to_string());
    }
    if let Some(port) = host.port {
        args.push("-p".to_string());
        args.push(port.to_string());
    }
    args.push(target.to_string());
    Some(args)
}

pub fn ssh_binary() -> OsString {
    std::env::var_os("MORI_SSH")
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "ssh".into())
}

/// Replaces the current process with ssh. Only returns if ssh could not be started.
pub fn exec_ssh(args: &[String]) -> std::io::Error {
    Command::new(ssh_binary()).args(args).exec()
}

/// Runs ssh as a child process and waits for it to finish.
pub fn run_ssh(args: &[String]) -> std::io::Result<ExitStatus> {
    Command::new(ssh_binary()).args(args).status()
}

pub fn tmux_binary() -> OsString {
    std::env::var_os("MORI_TMUX")
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "tmux".into())
}

/// True when running inside a tmux session.
pub fn in_tmux() -> bool {
    std::env::var_os("TMUX").is_some_and(|v| !v.is_empty())
}

/// tmux arguments that open `ssh <ssh_args>` in a new window named `window_name`.
pub fn tmux_window_args(ssh: &OsStr, window_name: &str, ssh_args: &[String]) -> Vec<OsString> {
    let mut args: Vec<OsString> = vec![
        "new-window".into(),
        "-n".into(),
        window_name.into(),
        "--".into(),
        ssh.to_os_string(),
    ];
    args.extend(ssh_args.iter().map(OsString::from));
    args
}

pub fn open_tmux_window(window_name: &str, ssh_args: &[String]) -> anyhow::Result<()> {
    let status = Command::new(tmux_binary())
        .args(tmux_window_args(&ssh_binary(), window_name, ssh_args))
        .status()
        .with_context(|| format!("failed to start {:?}", tmux_binary()))?;
    if !status.success() {
        bail!("tmux new-window failed ({status})");
    }
    Ok(())
}

/// The ssh command as one line a POSIX shell will run unchanged.
pub fn shell_command(ssh: &str, ssh_args: &[String]) -> String {
    std::iter::once(ssh)
        .chain(ssh_args.iter().map(String::as_str))
        .map(shell_quote)
        .collect::<Vec<_>>()
        .join(" ")
}

/// Leaves shell-safe words alone; wraps anything else in single quotes.
pub fn shell_quote(word: &str) -> String {
    let safe = !word.is_empty()
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "@%+=:,./_-".contains(c));
    if safe {
        word.to_string()
    } else {
        format!("'{}'", word.replace('\'', "'\\''"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host(address: Option<&str>) -> Host {
        Host {
            id: "A".into(),
            address: address.map(String::from),
            ..Host::default()
        }
    }

    #[test]
    fn target_only() {
        assert_eq!(
            ssh_args(&host(Some("10.0.0.1")), None).unwrap(),
            vec!["10.0.0.1"]
        );
    }

    #[test]
    fn default_user_applies_when_host_has_none() {
        assert_eq!(
            ssh_args(&host(Some("10.0.0.1")), Some("dulguun")).unwrap(),
            vec!["-l", "dulguun", "10.0.0.1"]
        );
    }

    #[test]
    fn host_user_and_port_win() {
        let h = Host {
            user: Some("root".into()),
            port: Some(2222),
            ..host(Some("10.0.0.1"))
        };
        assert_eq!(
            ssh_args(&h, Some("dulguun")).unwrap(),
            vec!["-l", "root", "-p", "2222", "10.0.0.1"]
        );
    }

    #[test]
    fn tmux_args_open_named_window() {
        let args = tmux_window_args(
            OsStr::new("/usr/bin/ssh"),
            "runner3",
            &["-l".into(), "root".into(), "10.0.0.1".into()],
        );
        assert_eq!(
            args,
            vec![
                "new-window",
                "-n",
                "runner3",
                "--",
                "/usr/bin/ssh",
                "-l",
                "root",
                "10.0.0.1"
            ]
        );
    }

    #[test]
    fn shell_command_quotes_only_when_needed() {
        assert_eq!(
            shell_command("ssh", &["-l".into(), "d".into(), "db1.ipa.internal".into()]),
            "ssh -l d db1.ipa.internal"
        );
        assert_eq!(
            shell_command("/opt/my ssh", &["it's".into()]),
            "'/opt/my ssh' 'it'\\''s'"
        );
        assert_eq!(shell_quote(""), "''");
    }

    #[test]
    fn no_target_means_no_args() {
        assert_eq!(ssh_args(&host(None), None), None);
    }
}
