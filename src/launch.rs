// ABOUTME: Builds ssh command lines for hosts and hands the process over to ssh.
// ABOUTME: The ssh binary can be overridden with MORI_SSH (used by tests).

use std::ffi::OsString;
use std::os::unix::process::CommandExt;
use std::process::Command;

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
    fn no_target_means_no_args() {
        assert_eq!(ssh_args(&host(None), None), None);
    }
}
