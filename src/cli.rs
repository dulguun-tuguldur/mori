// ABOUTME: Command-line interface: argument definitions and subcommand dispatch.
// ABOUTME: Glues config, store, import, search, history, launch, and the TUI together.

use std::io::{BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, anyhow, bail};
use chrono::{DateTime, Utc};
use clap::{Parser, Subcommand, ValueEnum};

use crate::config::{Config, LaunchMode, Paths};
use crate::edit::{Edit, save_edit};
use crate::history::History;
use crate::import::{merge, parse, report};
use crate::launch::{exec_ssh, in_tmux, open_tmux_window, ssh_args, ssh_binary};
use crate::model::{Host, parse_destination};
use crate::prune;
use crate::search::{MatchMode, Query, parse_query, search};
use crate::shell_init;
use crate::sshconfig;
use crate::store::{Inventory, write_atomic};
use crate::tui::app::App;
use crate::tui::run::{self as tui_run, Outcome};
use crate::zsh_history;

#[derive(Debug, Parser)]
#[command(
    name = "mori",
    version,
    about = "SSH host launcher",
    args_conflicts_with_subcommands = true
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Option<Command>,
    /// Search terms; connects when exactly one host matches, otherwise opens the TUI.
    /// "-" reconnects to the last host.
    pub query: Vec<String>,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Add a host by hand
    Add {
        /// Where to ssh: [user@]host[:port]
        destination: String,
        /// Display name
        #[arg(long)]
        name: Option<String>,
        /// ssh user; overrides user@ in the destination
        #[arg(long)]
        user: Option<String>,
        /// ssh port; overrides :port in the destination
        #[arg(long, value_parser = clap::value_parser!(u16).range(1..))]
        port: Option<u16>,
        /// Tag to add; repeat for several
        #[arg(long = "tag")]
        tags: Vec<String>,
    },
    /// Import hosts from a CSV or JSON file
    Import {
        file: PathBuf,
        /// Source label, e.g. vsphere, freeipa, netbox
        #[arg(long)]
        source: String,
        /// Show what would change without writing anything
        #[arg(long)]
        dry_run: bool,
        /// Apply without asking for confirmation
        #[arg(long)]
        yes: bool,
        /// Only update existing hosts; records that would create new hosts are skipped
        #[arg(long)]
        update_only: bool,
    },
    /// Print hosts matching a query, best first
    List {
        query: Vec<String>,
        /// Print JSON instead of tab-separated lines
        #[arg(long)]
        json: bool,
    },
    /// Choose a host in the TUI and print its ssh command instead of running it
    Pick { query: Vec<String> },
    /// Delete hosts that imports no longer list
    Prune {
        /// Delete hosts missing from this source, even if other sources still list them
        #[arg(long)]
        source: Option<String>,
        /// Delete without asking for confirmation
        #[arg(long)]
        yes: bool,
    },
    /// Write named hosts as ssh_config Host blocks, so the names work in ssh, scp, rsync
    ExportSshConfig {
        /// File to write, or "-" for stdout [default: ~/.ssh/config.d/mori]
        #[arg(long)]
        output: Option<PathBuf>,
    },
    /// Seed connection history from past ssh commands in zsh history
    ImportHistory {
        /// History file [default: ~/.zsh_history]
        #[arg(long)]
        file: Option<PathBuf>,
        /// Show what would be counted without writing anything
        #[arg(long)]
        dry_run: bool,
    },
    /// Print shell code binding a key to mori; add `eval "$(mori init zsh)"` to ~/.zshrc
    Init {
        shell: Shell,
        /// Key in bindkey notation. Avoid ^s (terminal flow control) and ^h (Backspace).
        #[arg(long, default_value = shell_init::DEFAULT_KEY)]
        key: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Shell {
    Zsh,
}

struct Env {
    paths: Paths,
    config: Config,
    inventory: Inventory,
    now: DateTime<Utc>,
}

pub fn run(cli: Cli) -> anyhow::Result<ExitCode> {
    let paths = Paths::from_env()?;
    let config = Config::load(&paths.config_file())?;
    let inventory = Inventory::load(&paths.hosts_file())?;
    let env = Env {
        paths,
        config,
        inventory,
        now: Utc::now(),
    };

    match cli.command {
        Some(Command::Add {
            destination,
            name,
            user,
            port,
            tags,
        }) => add(&env, &destination, name, user, port, tags),
        Some(Command::Import {
            file,
            source,
            dry_run,
            yes,
            update_only,
        }) => import(env, &file, &source, dry_run, yes, update_only),
        Some(Command::List { query, json }) => list(&env, &query.join(" "), json),
        Some(Command::Pick { query }) => pick(&env, &query.join(" ")),
        Some(Command::Prune { source, yes }) => prune_hosts(env, source.as_deref(), yes),
        Some(Command::ExportSshConfig { output }) => export_ssh_config(&env, output),
        Some(Command::ImportHistory { file, dry_run }) => import_history(&env, file, dry_run),
        Some(Command::Init {
            shell: Shell::Zsh,
            key,
        }) => {
            print!("{}", shell_init::zsh(&key)?);
            Ok(ExitCode::SUCCESS)
        }
        None if cli.query == ["-"] => connect_last(&env),
        None if cli.query.is_empty() && interactive() => tui(&env, "", false),
        None if cli.query.is_empty() => list(&env, "", false),
        None => connect_query(&env, &cli.query.join(" ")),
    }
}

fn import(
    mut env: Env,
    file: &Path,
    label: &str,
    dry_run: bool,
    yes: bool,
    update_only: bool,
) -> anyhow::Result<ExitCode> {
    validate_label(label)?;
    let records = parse::parse_file(file)?;
    // An empty export usually means the exporter failed; importing it would
    // mark every host from this source as missing.
    if records.is_empty() {
        bail!(
            "{} contains no records; importing it would mark every {label} host missing",
            file.display()
        );
    }
    let mut plan = merge::plan(&env.inventory.hosts, &records, label);
    let skipped = if update_only {
        std::mem::take(&mut plan.new).len()
    } else {
        0
    };
    println!(
        "{}",
        report::render(&plan, &env.inventory.hosts, &env.config.strip_domains)
    );
    if skipped > 0 {
        let plural = if skipped == 1 { "" } else { "s" };
        println!("  ({skipped} new record{plural} skipped: --update-only)");
    }
    if dry_run {
        return Ok(ExitCode::SUCCESS);
    }
    if !yes && !confirm("Apply? [y/N] ")? {
        println!("Nothing changed.");
        return Ok(ExitCode::SUCCESS);
    }

    merge::apply(&mut env.inventory.hosts, &plan, label, env.now);
    backup_and_save(&env)?;
    println!("Saved {}.", env.paths.hosts_file().display());
    Ok(ExitCode::SUCCESS)
}

/// Copies the current hosts.toml to hosts.toml.bak, then writes the in-memory inventory.
fn add(
    env: &Env,
    destination: &str,
    name: Option<String>,
    user: Option<String>,
    port: Option<u16>,
    tags: Vec<String>,
) -> anyhow::Result<ExitCode> {
    let destination = parse_destination(destination).map_err(|message| anyhow!(message))?;
    let mut host = Host::with_address(&destination.host);
    host.name = name;
    host.user = user.or(destination.user);
    host.port = port.or(destination.port);
    host.tags = tags;
    let shown = host.display_name(&env.config.strip_domains);
    save_edit(&env.paths.hosts_file(), &env.inventory, &Edit::Add { host })?;
    println!("Added {shown}");
    Ok(ExitCode::SUCCESS)
}

fn backup_and_save(env: &Env) -> anyhow::Result<()> {
    let hosts_file = env.paths.hosts_file();
    if hosts_file.exists() {
        std::fs::copy(&hosts_file, env.paths.backup_file())
            .with_context(|| format!("failed to back up {}", hosts_file.display()))?;
    }
    env.inventory.save(&hosts_file)
}

fn prune_hosts(mut env: Env, source: Option<&str>, yes: bool) -> anyhow::Result<ExitCode> {
    if let Some(label) = source {
        validate_label(label)?;
    }
    let strip = &env.config.strip_domains;
    let candidates = prune::candidates(&env.inventory.hosts, source);
    let partly_gone = env.inventory.hosts.iter().filter(|h| h.is_gone()).count() - candidates.len();
    if candidates.is_empty() {
        println!("Nothing to prune.");
    } else {
        let plural = if candidates.len() == 1 { "" } else { "s" };
        println!("{} host{plural} to delete:", candidates.len());
        for host in &candidates {
            println!("  - {}", prune::describe(host, strip));
        }
    }
    if source.is_none() && partly_gone > 0 {
        println!(
            "{partly_gone} more missing from only some sources; use --source <label> to prune those."
        );
    }
    if candidates.is_empty() {
        return Ok(ExitCode::SUCCESS);
    }
    if !yes && !confirm("Delete? [y/N] ")? {
        println!("Nothing changed.");
        return Ok(ExitCode::SUCCESS);
    }
    let ids: Vec<String> = candidates.iter().map(|h| h.id.clone()).collect();
    let count = ids.len();
    Edit::Delete { ids }.apply(&mut env.inventory.hosts);
    backup_and_save(&env)?;
    println!(
        "Deleted {count}. Previous version saved as {}.",
        env.paths.backup_file().display()
    );
    Ok(ExitCode::SUCCESS)
}

/// Labels become TOML keys and CLI arguments, so keep them simple.
fn validate_label(label: &str) -> anyhow::Result<()> {
    let valid = !label.is_empty()
        && label
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_');
    if !valid {
        bail!("source label {label:?} must be lowercase letters, digits, '-' or '_'");
    }
    Ok(())
}

fn confirm(prompt: &str) -> anyhow::Result<bool> {
    print!("{prompt}");
    std::io::stdout().flush()?;
    let mut answer = String::new();
    std::io::stdin().lock().read_line(&mut answer)?;
    Ok(matches!(answer.trim(), "y" | "Y" | "yes"))
}

fn list(env: &Env, query: &str, json: bool) -> anyhow::Result<ExitCode> {
    let history = load_history(&env.paths);
    let results = search(
        &env.inventory.hosts,
        &history,
        &cli_query(query),
        &env.config.strip_domains,
        env.now,
    );
    let strip = &env.config.strip_domains;
    if json {
        let rows: Vec<serde_json::Value> = results
            .iter()
            .map(|h| {
                serde_json::json!({
                    "id": h.id,
                    "name": h.display_name(strip),
                    "target": h.connect_target(),
                    "tags": h.effective_tags(),
                })
            })
            .collect();
        println!("{}", serde_json::to_string_pretty(&rows)?);
    } else {
        for host in results {
            println!("{}", list_line(host, strip));
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// CLI results must be predictable, so terms match as substrings rather than fuzzily.
fn cli_query(input: &str) -> Query {
    Query {
        mode: MatchMode::Substring,
        ..parse_query(input)
    }
}

fn list_line(host: &Host, strip_domains: &[String]) -> String {
    format!(
        "{}\t{}\t{}",
        host.display_name(strip_domains),
        host.connect_target().unwrap_or("-"),
        host.effective_tags().join(" ")
    )
}

fn connect_query(env: &Env, query: &str) -> anyhow::Result<ExitCode> {
    let history = load_history(&env.paths);
    let strip = &env.config.strip_domains;
    let results = search(
        &env.inventory.hosts,
        &history,
        &cli_query(query),
        strip,
        env.now,
    );
    match results.as_slice() {
        [host] => connect(env, host),
        _ if interactive() => tui(env, query, false),
        [] => {
            eprintln!("mori: no hosts match {query:?}");
            Ok(ExitCode::FAILURE)
        }
        many => {
            eprintln!(
                "mori: {} hosts match {query:?}; be more specific:",
                many.len()
            );
            for host in many {
                eprintln!("{}", list_line(host, strip));
            }
            Ok(ExitCode::FAILURE)
        }
    }
}

fn connect_last(env: &Env) -> anyhow::Result<ExitCode> {
    let history = load_history(&env.paths);
    let host = history
        .last_used_host()
        .and_then(|id| env.inventory.hosts.iter().find(|h| h.id == id))
        .ok_or_else(|| anyhow!("no previous connection to return to"))?;
    connect(env, host)
}

fn connect(env: &Env, host: &Host) -> anyhow::Result<ExitCode> {
    let Some(args) = ssh_args(host, env.config.default_user.as_deref()) else {
        bail!(
            "{} has no address to connect to",
            host.display_name(&env.config.strip_domains)
        );
    };
    let mut history = load_history(&env.paths);
    history.record(&host.id, env.now);
    history.retain_hosts(|id| env.inventory.hosts.iter().any(|h| h.id == id));
    history.save(&env.paths.history_file())?;

    if env.config.launch_mode == LaunchMode::Tmux && in_tmux() {
        open_tmux_window(&host.display_name(&env.config.strip_domains), &args)?;
        return Ok(ExitCode::SUCCESS);
    }
    let err = exec_ssh(&args);
    Err(anyhow!(err).context(format!("failed to start {:?}", ssh_binary())))
}

fn home_dir() -> anyhow::Result<PathBuf> {
    std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| anyhow!("HOME is not set"))
}

fn export_ssh_config(env: &Env, output: Option<PathBuf>) -> anyhow::Result<ExitCode> {
    let export = sshconfig::render(&env.inventory.hosts, env.config.default_user.as_deref());
    for reason in &export.skipped {
        eprintln!("mori: skipped {reason}");
    }
    if output.as_deref() == Some(Path::new("-")) {
        print!("{}", export.text);
        return Ok(ExitCode::SUCCESS);
    }
    let home = home_dir()?;
    let path = output.unwrap_or_else(|| home.join(".ssh").join("config.d").join("mori"));
    write_atomic(&path, &export.text)?;
    let plural = if export.count == 1 { "" } else { "s" };
    println!("Wrote {} host{plural} to {}.", export.count, path.display());

    let ssh_config = std::fs::read_to_string(home.join(".ssh").join("config")).unwrap_or_default();
    if !sshconfig::has_include(&ssh_config) {
        println!(
            "To use these names, add this line near the top of ~/.ssh/config, before any Host line:\n    Include ~/.ssh/config.d/mori"
        );
    }
    Ok(ExitCode::SUCCESS)
}

/// How many hosts and unmatched destinations import-history lists.
const HISTORY_REPORT_LIMIT: usize = 10;

fn import_history(env: &Env, file: Option<PathBuf>, dry_run: bool) -> anyhow::Result<ExitCode> {
    let path = match file {
        Some(path) => path,
        None => home_dir()?.join(".zsh_history"),
    };
    // zsh stores non-ASCII bytes in its own encoding; lossy reading keeps the rest usable.
    let bytes =
        std::fs::read(&path).with_context(|| format!("failed to read {}", path.display()))?;
    let text = String::from_utf8_lossy(&bytes);
    let entries: Vec<zsh_history::Entry> =
        text.lines().filter_map(zsh_history::parse_line).collect();
    let tally = zsh_history::tally(&env.inventory.hosts, &entries);

    let matched_commands: u32 = tally.matched.values().map(|u| u.count).sum();
    let unmatched_commands: u32 = tally.unmatched.values().sum();
    println!(
        "{} ssh commands in {}: {matched_commands} matched {} hosts, {unmatched_commands} unmatched.",
        entries.len(),
        path.display(),
        tally.matched.len()
    );
    let mut top: Vec<(&String, u32)> = tally.matched.iter().map(|(id, u)| (id, u.count)).collect();
    top.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
    for (id, count) in top.iter().take(HISTORY_REPORT_LIMIT) {
        if let Some(host) = env.inventory.hosts.iter().find(|h| &h.id == *id) {
            println!(
                "  {count:>4}×  {}",
                host.display_name(&env.config.strip_domains)
            );
        }
    }
    if !tally.unmatched.is_empty() {
        let mut unmatched: Vec<(&String, &u32)> = tally.unmatched.iter().collect();
        unmatched.sort_by(|a, b| b.1.cmp(a.1).then_with(|| a.0.cmp(b.0)));
        let listed: Vec<String> = unmatched
            .iter()
            .take(HISTORY_REPORT_LIMIT)
            .map(|(dest, count)| format!("{dest} ({count})"))
            .collect();
        println!("Not in the inventory: {}", listed.join(", "));
    }
    if dry_run {
        return Ok(ExitCode::SUCCESS);
    }

    let mut history = load_history(&env.paths);
    for (id, usage) in tally.matched {
        history.add_usage(&id, usage);
    }
    history.save(&env.paths.history_file())?;
    println!("Updated {}.", env.paths.history_file().display());
    Ok(ExitCode::SUCCESS)
}

/// The TUI is used only when stdin is a terminal, so scripts and pipes get plain output.
fn interactive() -> bool {
    std::io::stdin().is_terminal()
}

fn pick(env: &Env, query: &str) -> anyhow::Result<ExitCode> {
    if !interactive() {
        bail!("mori pick needs a terminal on stdin");
    }
    tui(env, query, true)
}

fn tui(env: &Env, query: &str, pick: bool) -> anyhow::Result<ExitCode> {
    let (history, warning) = History::load_or_empty(&env.paths.history_file());
    let mut app = App::new(
        env.inventory.clone(),
        history,
        env.config.strip_domains.clone(),
        in_tmux(),
        env.now,
        query,
    );
    if let Some(warning) = warning {
        app.set_status(warning);
    }
    let ctx = tui_run::Context {
        paths: &env.paths,
        config: &env.config,
        pick,
    };
    match tui_run::run(app, &ctx)? {
        Outcome::Picked(command) => {
            println!("{command}");
            Ok(ExitCode::SUCCESS)
        }
        // Esc in pick mode exits non-zero so a shell widget knows nothing was chosen.
        Outcome::Quit if pick => Ok(ExitCode::FAILURE),
        Outcome::Quit => Ok(ExitCode::SUCCESS),
    }
}

/// A corrupt history file must not block connecting; warn and start fresh.
fn load_history(paths: &Paths) -> History {
    let (history, warning) = History::load_or_empty(&paths.history_file());
    if let Some(warning) = warning {
        eprintln!("mori: warning: {warning}");
    }
    history
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Cli {
        Cli::try_parse_from(std::iter::once("mori").chain(args.iter().copied())).unwrap()
    }

    #[test]
    fn bare_words_are_a_query() {
        let cli = parse(&["pg", "rep"]);
        assert!(cli.command.is_none());
        assert_eq!(cli.query, vec!["pg", "rep"]);
    }

    #[test]
    fn dash_is_a_query_word() {
        assert_eq!(parse(&["-"]).query, vec!["-"]);
    }

    #[test]
    fn import_subcommand() {
        let cli = parse(&["import", "vs.csv", "--source", "vsphere", "--dry-run"]);
        match cli.command {
            Some(Command::Import {
                file,
                source,
                dry_run,
                yes,
                update_only,
            }) => {
                assert_eq!(file, PathBuf::from("vs.csv"));
                assert_eq!(source, "vsphere");
                assert!(dry_run);
                assert!(!yes);
                assert!(!update_only);
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn list_subcommand_with_query() {
        match parse(&["list", "env:prod", "--json"]).command {
            Some(Command::List { query, json }) => {
                assert_eq!(query, vec!["env:prod"]);
                assert!(json);
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn pick_subcommand_with_query() {
        match parse(&["pick", "pg", "prod"]).command {
            Some(Command::Pick { query }) => assert_eq!(query, vec!["pg", "prod"]),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn init_subcommand() {
        match parse(&["init", "zsh"]).command {
            Some(Command::Init { shell, key }) => {
                assert_eq!(shell, Shell::Zsh);
                assert_eq!(key, "^g");
            }
            other => panic!("unexpected {other:?}"),
        }
        assert!(Cli::try_parse_from(["mori", "init", "fish"]).is_err());
    }

    #[test]
    fn label_validation() {
        assert!(validate_label("vsphere").is_ok());
        assert!(validate_label("net-box_2").is_ok());
        assert!(validate_label("").is_err());
        assert!(validate_label("VSphere").is_err());
        assert!(validate_label("a.b").is_err());
    }
}
