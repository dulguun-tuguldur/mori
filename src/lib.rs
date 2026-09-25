// ABOUTME: Library root for mori, an SSH host launcher.
// ABOUTME: Declares the modules; the binary in main.rs is a thin wrapper around cli.

pub mod cli;
pub mod config;
pub mod edit;
pub mod history;
pub mod import;
pub mod launch;
pub mod model;
pub mod prune;
pub mod search;
pub mod shell_init;
pub mod sshconfig;
pub mod store;
pub mod tags;
pub mod tui;
pub mod zsh_history;
