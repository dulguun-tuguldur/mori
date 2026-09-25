# mori Extras Implementation Plan (Plan 3 of 3)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Everything around the core: safe imports (`--update-only`, refusing empty files), `mori prune`, `mori export-ssh-config`, `mori import-history`, the `^g` zsh keybinding (`mori init zsh`), and exporter scripts for vSphere (govc) and NetBox (curl).

**Architecture:** Each command's logic is a small pure module (`prune`, `sshconfig`, `zsh_history`, `shell_init`); `cli.rs` only glues. Exporters are POSIX sh scripts plus a separate `jq` filter file, tested by running the real script against fake `govc`/`curl` put first on `PATH`.

**Tech Stack:** as Plans 1-2, plus crossterm's `use-dev-tty` feature. Test prerequisites: `jq`, `zsh`, `ssh` (all standard on macOS).

**Spec:** `docs/superpowers/specs/2026-09-25-mori-design.md`. The FreeIPA exporter is dropped (Doc's decision): vSphere guest hostnames already give the FQDNs.

**Builds on:** Plans 1 and 2 complete; 174 tests green.

**Verified:** this plan was generated from a verified tree and then **replayed step by step** on a fresh clone of the repo: each task's tests were applied and confirmed failing, then its implementation was applied and confirmed passing, with clippy and fmt clean. The replayed tree matched the verified tree exactly. The "Expected" red and green lines below are what the replay observed. End state: 222 tests. The pseudo-terminal suites passed 5 runs in a row, and the keybinding was also smoke-tested in a real tmux + zsh.

---

## Conventions

As in Plans 1-2: `ABOUTME` headers; tests first, see red, then implement; `cargo fmt && cargo clippy --all-targets -- -D warnings` clean after every task; clean test output; never `--no-verify`.

**Edits** are given as *find this, replace with that*. Each "find" text occurs exactly once in the file at that point. Apply the tasks in order: later edits rely on text earlier tasks added. Run `cargo fmt` after each task, as the replay did.

## Bugs found while building this plan

1. **`mori pick </dev/tty` crashed on macOS** (`Failed to initialize input reader`): crossterm's default kqueue backend can't poll `/dev/tty`. The zsh widget depends on this. Fixed in Task 2 with crossterm's `use-dev-tty` feature.
2. **A failed exporter could wipe the "present" state of every host** by producing an empty file. Fixed on both sides: mori refuses empty imports (Task 1), and the exporters refuse to print an empty export (Tasks 7-8).
3. **In tests, a program writing to a pseudo-terminal nobody reads stalls** (macOS buffers are about 1 KB). `Tui::wait_until` keeps reading while it waits (Task 6).

---

### Task 1: Import safety: refuse empty files, add `--update-only`

**Why:** An exporter that fails quietly and prints `[]` would, once imported, mark every host from that source as missing. mori refuses an empty file instead. `--update-only` is for weak sources like NetBox: it adds data (role tags) to hosts that already exist but never creates new, address-less hosts.

**Files:**
- Modify: `src/cli.rs`, `tests/cli_import.rs`
- Create: `tests/fixtures/netbox-extra.csv`

- [ ] **Step 1: Write the failing tests**

Create `tests/fixtures/netbox-extra.csv`:

```csv
key,name,ip,tags
412,runner03,10.10.20.31,role:ci-runner
413,pg-main-1,10.10.30.11,role:postgres
414,pg-replica-2,10.10.30.12,role:postgres
415,decommissioned-box,,role:legacy
```

Append to `tests/cli_import.rs`:

```rust
#[test]
fn empty_file_is_rejected() {
    let env = TestEnv::new();
    env.import("vsphere.csv", "vsphere");
    let before = env.hosts_toml();
    let empty = env.path("empty.csv");
    std::fs::write(&empty, "key,name,ip\n").unwrap();
    env.cmd()
        .args(["import", "--yes", "--source", "vsphere"])
        .arg(&empty)
        .assert()
        .failure()
        .stderr(contains(
            "contains no records; importing it would mark every vsphere host missing",
        ));
    assert_eq!(env.hosts_toml(), before);
}

#[test]
fn update_only_enriches_existing_hosts_and_skips_new_ones() {
    let env = TestEnv::new();
    env.import("vsphere.csv", "vsphere");
    env.cmd()
        .args(["import", "--yes", "--update-only", "--source", "netbox"])
        .arg(fixture("netbox-extra.csv"))
        .assert()
        .success()
        .stdout(contains("+0 new  ~3 updated  0 missing  0 conflicts"))
        .stdout(contains("(1 new record skipped: --update-only)"));
    assert_eq!(env.hosts_toml().matches("[[host]]").count(), 4);
    assert!(!env.hosts_toml().contains("decommissioned-box"));
    assert_eq!(env.hosts_toml().matches("[host.src.netbox]").count(), 3);
}
```

In the `import_subcommand` unit test, destructure the new field:

Find in `src/cli.rs`:

```rust
                dry_run,
                yes,
            }) => {
```

Replace with:

```rust
                dry_run,
                yes,
                update_only,
            }) => {
```

…and assert its default:

Find in `src/cli.rs`:

```rust
                assert!(dry_run);
                assert!(!yes);
```

Replace with:

```rust
                assert!(dry_run);
                assert!(!yes);
                assert!(!update_only);
```

- [ ] **Step 2: Run to verify the red state**

Run: `cargo test`
Expected: compile errors, starting with `variant `cli::Command::Import` does not have a field named `update_only``, because the code under test doesn't exist yet.

- [ ] **Step 3: Implement**

Add the flag to `Command::Import`:

Find in `src/cli.rs`:

```rust
        /// Apply without asking for confirmation
        #[arg(long)]
        yes: bool,
    },
    /// Print hosts matching a query, best first
```

Replace with:

```rust
        /// Apply without asking for confirmation
        #[arg(long)]
        yes: bool,
        /// Only update existing hosts; records that would create new hosts are skipped
        #[arg(long)]
        update_only: bool,
    },
    /// Print hosts matching a query, best first
```

Pass it through in `run`:

Find in `src/cli.rs`:

```rust
            dry_run,
            yes,
        }) => import(env, &file, &source, dry_run, yes),
```

Replace with:

```rust
            dry_run,
            yes,
            update_only,
        }) => import(env, &file, &source, dry_run, yes, update_only),
```

In `import`, add the parameter, the empty-file guard, and the skipping:

Find in `src/cli.rs`:

```rust
    dry_run: bool,
    yes: bool,
) -> anyhow::Result<ExitCode> {
    validate_label(label)?;
    let records = parse::parse_file(file)?;
    let plan = merge::plan(&env.inventory.hosts, &records, label);
    println!(
        "{}",
        report::render(&plan, &env.inventory.hosts, &env.config.strip_domains)
    );
```

Replace with:

```rust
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
```

- [ ] **Step 4: Run the tests**

Run: `cargo fmt && cargo test`
Expected: all tests pass: 176 in total, with no warnings. (Focused run while iterating: `cargo test --test cli_import`.)

- [ ] **Step 5: Lint and commit**

```bash
cargo clippy --all-targets -- -D warnings
git add -A src tests exporters Cargo.toml Cargo.lock
git commit -m "feat: refuse empty imports and add import --update-only"
```

### Task 2: Read keys when stdin is `/dev/tty` (macOS fix)

**Why:** The zsh widget (Task 6) starts mori as `mori pick </dev/tty`. On macOS, crossterm's default input backend uses kqueue, which can't poll `/dev/tty`, so mori draws one frame and dies with `Failed to initialize input reader`. crossterm's `use-dev-tty` feature switches to `poll()`. Declaring crossterm directly at ratatui's version (0.29) turns the feature on for ratatui's copy too, because Cargo unifies features. `cargo tree -i crossterm` shows a single crossterm.

**Files:**
- Modify: `Cargo.toml`, `tests/e2e_tui.rs`

- [ ] **Step 1: Write the failing tests**

Append to `tests/e2e_tui.rs`:

```rust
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
```

- [ ] **Step 2: Run to verify the red state**

Run: `cargo test`
Expected: these tests FAIL: `works_when_stdin_is_opened_from_dev_tty`. Everything else passes.

- [ ] **Step 3: Implement**

Run:

```bash
cargo add crossterm@0.29 --features use-dev-tty
```

`Cargo.toml` then has `crossterm = { version = "0.29", features = ["use-dev-tty"] }` under `[dependencies]`.

- [ ] **Step 4: Run the tests**

Run: `cargo fmt && cargo test`
Expected: all tests pass: 177 in total, with no warnings. (Focused run while iterating: `cargo test --test e2e_tui`.)

- [ ] **Step 5: Lint and commit**

```bash
cargo clippy --all-targets -- -D warnings
git add -A src tests exporters Cargo.toml Cargo.lock
git commit -m "fix: read keys when stdin is /dev/tty on macOS"
```

### Task 3: `mori prune`

**Why:** Deletion is the one irreversible command, so by default it only removes hosts that **every** source has dropped. A VM that NetBox forgot but vSphere still lists stays. `--source X` targets hosts X dropped, for when you know that source is authoritative. `hosts.toml.bak` is written first; `backup_and_save` is extracted from `import` so both use it.

**Files:**
- Create: `src/prune.rs`, `tests/cli_prune.rs`, `tests/fixtures/netbox-later.csv`
- Modify: `src/lib.rs`, `src/cli.rs`

- [ ] **Step 1: Write the failing tests**

Register the module in `src/lib.rs`:

Find in `src/lib.rs`:

```rust
pub mod model;
```

Replace with:

```rust
pub mod model;
pub mod prune;
```

Create `src/prune.rs` with the header and test module only:

```rust
// ABOUTME: Chooses which gone hosts `mori prune` deletes and describes them.
// ABOUTME: By default only hosts every source dropped; with a source label, hosts that source dropped.

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::SourceData;
    use chrono::{DateTime, Utc};
    use std::collections::BTreeMap;

    fn since(day: &str) -> Option<DateTime<Utc>> {
        Some(format!("{day}T10:00:00Z").parse().unwrap())
    }

    fn host(id: &str, sources: &[(&str, Option<DateTime<Utc>>)]) -> Host {
        Host {
            id: id.into(),
            name: Some(format!("host-{id}")),
            src: sources
                .iter()
                .map(|(label, missing)| {
                    (
                        label.to_string(),
                        SourceData {
                            key: format!("{label}-{id}"),
                            missing_since: *missing,
                            ..SourceData::default()
                        },
                    )
                })
                .collect::<BTreeMap<_, _>>(),
            ..Host::default()
        }
    }

    fn ids(hosts: Vec<&Host>) -> Vec<&str> {
        hosts.iter().map(|h| h.id.as_str()).collect()
    }

    #[test]
    fn default_prunes_only_hosts_every_source_dropped() {
        let hosts = vec![
            host("A", &[("vsphere", since("2026-09-20"))]),
            host("B", &[("vsphere", since("2026-09-20")), ("netbox", None)]),
            host(
                "C",
                &[
                    ("vsphere", since("2026-09-20")),
                    ("netbox", since("2026-09-21")),
                ],
            ),
            host("D", &[("vsphere", None)]),
        ];
        assert_eq!(ids(candidates(&hosts, None)), vec!["A", "C"]);
    }

    #[test]
    fn source_option_prunes_hosts_that_source_dropped() {
        let hosts = vec![
            host("B", &[("vsphere", None), ("netbox", since("2026-09-20"))]),
            host("D", &[("vsphere", None)]),
        ];
        assert_eq!(ids(candidates(&hosts, Some("netbox"))), vec!["B"]);
        assert!(candidates(&hosts, Some("vsphere")).is_empty());
    }

    #[test]
    fn hand_added_hosts_are_never_pruned() {
        let hosts = vec![host("M", &[])];
        assert!(candidates(&hosts, None).is_empty());
    }

    #[test]
    fn describe_lists_missing_sources_with_dates() {
        let h = host(
            "C",
            &[
                ("vsphere", since("2026-09-20")),
                ("netbox", since("2026-09-21")),
            ],
        );
        assert_eq!(
            describe(&h, &[]),
            "host-C (missing from netbox since 2026-09-21, vsphere since 2026-09-20)"
        );
    }
}
```

Create `tests/fixtures/netbox-later.csv`:

```csv
key,name,ip,tags
412,runner03,10.10.20.31,role:ci-runner
413,pg-main-1,10.10.30.11,role:postgres
```

Create `tests/cli_prune.rs`:

```rust
// ABOUTME: Integration tests for `mori prune`.
// ABOUTME: Default prunes hosts every source dropped; --source prunes hosts one source dropped.

mod common;

use common::{TestEnv, fixture};
use predicates::str::contains;

fn import_file(env: &TestEnv, name: &str, source: &str) {
    env.cmd()
        .args(["import", "--yes", "--source", source])
        .arg(fixture(name))
        .assert()
        .success();
}

#[test]
fn nothing_to_prune_on_a_fresh_import() {
    let env = TestEnv::new();
    env.import("vsphere.csv", "vsphere");
    env.cmd()
        .args(["prune", "--yes"])
        .assert()
        .success()
        .stdout("Nothing to prune.\n");
}

#[test]
fn prunes_hosts_every_source_dropped() {
    let env = TestEnv::new();
    env.write_config("strip_domains = [\"ipa.internal\"]\n");
    env.import("vsphere.csv", "vsphere");
    import_file(&env, "vsphere-later.csv", "vsphere");
    let before = env.hosts_toml();

    env.cmd()
        .args(["prune", "--yes"])
        .assert()
        .success()
        .stdout(contains("1 host to delete:"))
        .stdout(contains("  - legacy-ftp (missing from vsphere since "))
        .stdout(contains("Deleted 1."));
    assert_eq!(env.hosts_toml().matches("[[host]]").count(), 3);
    assert!(!env.hosts_toml().contains("legacy-ftp"));
    let backup = std::fs::read_to_string(env.config_dir().join("hosts.toml.bak")).unwrap();
    assert_eq!(backup, before);
}

#[test]
fn hosts_missing_from_one_source_need_the_source_option() {
    let env = TestEnv::new();
    env.write_config("strip_domains = [\"ipa.internal\"]\n");
    env.import("vsphere.csv", "vsphere");
    import_file(&env, "netbox.csv", "netbox");
    import_file(&env, "netbox-later.csv", "netbox");

    env.cmd()
        .args(["prune", "--yes"])
        .assert()
        .success()
        .stdout(contains("Nothing to prune."))
        .stdout(contains(
            "1 more missing from only some sources; use --source <label> to prune those.",
        ));
    assert_eq!(env.hosts_toml().matches("[[host]]").count(), 4);

    env.cmd()
        .args(["prune", "--yes", "--source", "netbox"])
        .assert()
        .success()
        .stdout(contains("  - pg-replica-2 (missing from netbox since "));
    assert_eq!(env.hosts_toml().matches("[[host]]").count(), 3);
}

#[test]
fn declining_the_prompt_keeps_hosts() {
    let env = TestEnv::new();
    env.import("vsphere.csv", "vsphere");
    import_file(&env, "vsphere-later.csv", "vsphere");
    env.cmd()
        .arg("prune")
        .write_stdin("n\n")
        .assert()
        .success()
        .stdout(contains("Delete? [y/N] Nothing changed."));
    assert_eq!(env.hosts_toml().matches("[[host]]").count(), 4);
}
```

- [ ] **Step 2: Run to verify the red state**

Run: `cargo test`
Expected: compile errors, starting with `cannot find type `Host` in this scope`, because the code under test doesn't exist yet.

- [ ] **Step 3: Implement**

Insert between the `ABOUTME` lines and `#[cfg(test)]` in `src/prune.rs`:

```rust
use crate::model::Host;

/// Hosts to delete. Hosts without any source (added by hand) are never candidates.
pub fn candidates<'a>(hosts: &'a [Host], source: Option<&str>) -> Vec<&'a Host> {
    hosts
        .iter()
        .filter(|host| match source {
            Some(label) => host
                .src
                .get(label)
                .is_some_and(|s| s.missing_since.is_some()),
            None => !host.src.is_empty() && host.src.values().all(|s| s.missing_since.is_some()),
        })
        .collect()
}

/// "legacy-ftp (missing from vsphere since 2026-09-20)"
pub fn describe(host: &Host, strip_domains: &[String]) -> String {
    let missing: Vec<String> = host
        .src
        .iter()
        .filter_map(|(label, data)| {
            data.missing_since
                .map(|t| format!("{label} since {}", t.format("%Y-%m-%d")))
        })
        .collect();
    format!(
        "{} (missing from {})",
        host.display_name(strip_domains),
        missing.join(", ")
    )
}
```

In `src/cli.rs`, imports:

Find in `src/cli.rs`:

```rust
use crate::config::{Config, LaunchMode, Paths};
```

Replace with:

```rust
use crate::config::{Config, LaunchMode, Paths};
use crate::edit::Edit;
```

In `src/cli.rs`:

Find in `src/cli.rs`:

```rust
use crate::model::Host;
```

Replace with:

```rust
use crate::model::Host;
use crate::prune;
```

The subcommand:

Find in `src/cli.rs`:

```rust
    /// Choose a host in the TUI and print its ssh command instead of running it
    Pick { query: Vec<String> },
}
```

Replace with:

```rust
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
}
```

Dispatch in `run`:

Find in `src/cli.rs`:

```rust
        Some(Command::Pick { query }) => pick(&env, &query.join(" ")),
```

Replace with:

```rust
        Some(Command::Pick { query }) => pick(&env, &query.join(" ")),
        Some(Command::Prune { source, yes }) => prune_hosts(env, source.as_deref(), yes),
```

At the end of `import`, use a shared backup helper, and add the handler after it:

Find in `src/cli.rs`:

```rust
    let hosts_file = env.paths.hosts_file();
    if hosts_file.exists() {
        std::fs::copy(&hosts_file, env.paths.backup_file())
            .with_context(|| format!("failed to back up {}", hosts_file.display()))?;
    }
    merge::apply(&mut env.inventory.hosts, &plan, label, env.now);
    env.inventory.save(&hosts_file)?;
    println!("Saved {}.", hosts_file.display());
    Ok(ExitCode::SUCCESS)
}
```

Replace with:

```rust
    merge::apply(&mut env.inventory.hosts, &plan, label, env.now);
    backup_and_save(&env)?;
    println!("Saved {}.", env.paths.hosts_file().display());
    Ok(ExitCode::SUCCESS)
}

/// Copies the current hosts.toml to hosts.toml.bak, then writes the in-memory inventory.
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
    let partly_gone = env
        .inventory
        .hosts
        .iter()
        .filter(|h| h.is_gone())
        .count()
        - candidates.len();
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
```

- [ ] **Step 4: Run the tests**

Run: `cargo fmt && cargo test`
Expected: all tests pass: 185 in total, with no warnings. (Focused run while iterating: `cargo test --test cli_prune`.)

- [ ] **Step 5: Lint and commit**

```bash
cargo clippy --all-targets -- -D warnings
git add -A src tests exporters Cargo.toml Cargo.lock
git commit -m "feat: add mori prune"
```

### Task 4: `mori export-ssh-config`

**Why:** Names you give hosts in mori should work everywhere (`scp file gitlab-runner-3:`), not only in mori. Only hosts with a user-given `name` are exported: auto-generated names change when sources change, and aliases that come and go would be confusing. One integration test runs the real `ssh -G -F <file> <alias>`, which prints ssh's resolved config, to prove ssh parses the output. `--output -` prints to stdout for review.

**Files:**
- Create: `src/sshconfig.rs`, `tests/cli_export_ssh_config.rs`
- Modify: `src/lib.rs`, `src/cli.rs`

- [ ] **Step 1: Write the failing tests**

Register the module in `src/lib.rs`:

Find in `src/lib.rs`:

```rust
pub mod search;
```

Replace with:

```rust
pub mod search;
pub mod sshconfig;
```

Create `src/sshconfig.rs` with the header and test module only:

```rust
// ABOUTME: Renders named hosts as an ssh_config fragment so the names work in ssh, scp, rsync.
// ABOUTME: Also detects whether ~/.ssh/config already includes the fragment.

#[cfg(test)]
mod tests {
    use super::*;

    fn host(name: Option<&str>, address: Option<&str>) -> Host {
        Host {
            id: format!("id-{}", name.unwrap_or("none")),
            name: name.map(String::from),
            address: address.map(String::from),
            ..Host::default()
        }
    }

    #[test]
    fn renders_named_hosts_sorted() {
        let hosts = vec![
            host(Some("web-1"), Some("10.0.0.2")),
            host(None, Some("10.0.0.3")),
            host(Some("db-1"), Some("db1.ipa.internal")),
        ];
        let export = render(&hosts, None);
        assert_eq!(
            export.text,
            format!(
                "{HEADER}\nHost db-1\n    HostName db1.ipa.internal\n\nHost web-1\n    HostName 10.0.0.2\n"
            )
        );
        assert_eq!(export.count, 2);
        assert!(export.skipped.is_empty());
    }

    #[test]
    fn user_and_port() {
        let mut with_both = host(Some("a"), Some("10.0.0.1"));
        with_both.user = Some("root".into());
        with_both.port = Some(2222);
        let plain = host(Some("b"), Some("10.0.0.2"));
        let text = render(&[with_both, plain], Some("dulguun")).text;
        assert!(text.contains("Host a\n    HostName 10.0.0.1\n    User root\n    Port 2222\n"));
        assert!(text.contains("Host b\n    HostName 10.0.0.2\n    User dulguun\n"));
    }

    #[test]
    fn skips_unusable_names_and_hosts_without_address() {
        let hosts = vec![
            host(Some("has space"), Some("10.0.0.1")),
            host(Some("db*"), Some("10.0.0.2")),
            host(Some("nowhere"), None),
            host(Some("dup"), Some("10.0.0.3")),
            host(Some("dup"), Some("10.0.0.4")),
        ];
        let export = render(&hosts, None);
        assert_eq!(export.count, 1);
        assert!(export.text.contains("Host dup\n    HostName 10.0.0.3\n"));
        assert_eq!(
            export.skipped,
            vec![
                "\"db*\": names with spaces or * ? ! , # quotes can't be ssh aliases",
                "\"dup\": another host already uses this name",
                "\"has space\": names with spaces or * ? ! , # quotes can't be ssh aliases",
                "\"nowhere\": no address",
            ]
        );
    }

    #[test]
    fn detects_include_lines() {
        assert!(has_include("Include ~/.ssh/config.d/mori\nHost x\n"));
        assert!(has_include("  include ~/.ssh/config.d/*\n"));
        assert!(has_include("Include ~/.ssh/other ~/.ssh/config.d/mori\n"));
        assert!(!has_include("Host x\n    HostName y\n"));
        assert!(!has_include("# Include ~/.ssh/config.d/mori\n"));
        assert!(!has_include(""));
    }
}
```

Create `tests/cli_export_ssh_config.rs`:

```rust
// ABOUTME: Integration tests for `mori export-ssh-config`.
// ABOUTME: The generated file is checked with the real ssh (`ssh -G`) to prove ssh accepts it.

mod common;

use common::TestEnv;
use predicates::str::contains;

const HOSTS: &str = r#"[[host]]
id = "01A"
name = "gitlab-runner-3"
address = "runner3.ipa.internal"

[[host]]
id = "01B"
name = "pg-main"
address = "10.10.30.11"
port = 2222

[[host]]
id = "01C"
address = "10.10.40.5"
"#;

fn env_with_named_hosts() -> TestEnv {
    let env = TestEnv::new();
    std::fs::write(env.config_dir().join("hosts.toml"), HOSTS).unwrap();
    env
}

#[test]
fn writes_named_hosts_and_explains_the_include_line() {
    let env = env_with_named_hosts();
    env.cmd()
        .arg("export-ssh-config")
        .assert()
        .success()
        .stdout(contains("Wrote 2 hosts to "))
        .stdout(contains("    Include ~/.ssh/config.d/mori"));
    let written = std::fs::read_to_string(env.path(".ssh/config.d/mori")).unwrap();
    assert!(written.starts_with("# Generated by mori export-ssh-config."));
    assert!(written.contains("Host gitlab-runner-3\n    HostName runner3.ipa.internal\n"));
    assert!(written.contains("Host pg-main\n    HostName 10.10.30.11\n    Port 2222\n"));
}

#[test]
fn no_include_hint_when_ssh_config_already_includes_it() {
    let env = env_with_named_hosts();
    std::fs::create_dir_all(env.path(".ssh")).unwrap();
    std::fs::write(env.path(".ssh/config"), "Include ~/.ssh/config.d/*\n").unwrap();
    let output = env.cmd().arg("export-ssh-config").output().unwrap();
    assert!(output.status.success());
    assert!(
        !String::from_utf8(output.stdout)
            .unwrap()
            .contains("Include")
    );
}

#[test]
fn dash_prints_to_stdout() {
    let env = env_with_named_hosts();
    env.cmd()
        .args(["export-ssh-config", "--output", "-"])
        .assert()
        .success()
        .stdout(contains("Host pg-main\n"));
    assert!(!env.path(".ssh/config.d/mori").exists());
}

#[test]
fn ssh_accepts_the_generated_file() {
    let env = env_with_named_hosts();
    let file = env.path("exported");
    env.cmd()
        .args(["export-ssh-config", "--output"])
        .arg(&file)
        .assert()
        .success();
    let output = std::process::Command::new("ssh")
        .arg("-G")
        .arg("-F")
        .arg(&file)
        .arg("pg-main")
        .output()
        .expect("ssh must be installed to run this test");
    assert!(output.status.success(), "{output:?}");
    let resolved = String::from_utf8(output.stdout).unwrap();
    assert!(resolved.contains("hostname 10.10.30.11\n"), "{resolved}");
    assert!(resolved.contains("port 2222\n"), "{resolved}");
}
```

- [ ] **Step 2: Run to verify the red state**

Run: `cargo test`
Expected: compile errors, starting with `cannot find type `Host` in this scope`, because the code under test doesn't exist yet.

- [ ] **Step 3: Implement**

Insert between the `ABOUTME` lines and `#[cfg(test)]` in `src/sshconfig.rs`:

```rust
use crate::model::Host;

pub const HEADER: &str =
    "# Generated by mori export-ssh-config. Do not edit; changes are overwritten.\n";

#[derive(Debug, PartialEq)]
pub struct Export {
    pub text: String,
    /// Number of Host blocks written.
    pub count: usize,
    /// Why named hosts were left out, one message per host.
    pub skipped: Vec<String>,
}

/// One Host block per host that has a user-given name and an address, sorted by name.
pub fn render(hosts: &[Host], default_user: Option<&str>) -> Export {
    let mut named: Vec<(&str, &Host)> = hosts
        .iter()
        .filter_map(|h| h.name.as_deref().map(|n| (n, h)))
        .collect();
    named.sort_by(|a, b| a.0.cmp(b.0));

    let mut export = Export {
        text: HEADER.to_string(),
        count: 0,
        skipped: Vec::new(),
    };
    let mut seen: Vec<&str> = Vec::new();
    for (name, host) in named {
        if !valid_alias(name) {
            export.skipped.push(format!(
                "{name:?}: names with spaces or * ? ! , # quotes can't be ssh aliases"
            ));
            continue;
        }
        if seen.contains(&name) {
            export
                .skipped
                .push(format!("{name:?}: another host already uses this name"));
            continue;
        }
        let Some(target) = host.connect_target() else {
            export.skipped.push(format!("{name:?}: no address"));
            continue;
        };
        seen.push(name);
        export.count += 1;
        export
            .text
            .push_str(&format!("\nHost {name}\n    HostName {target}\n"));
        if let Some(user) = host.user.as_deref().or(default_user) {
            export.text.push_str(&format!("    User {user}\n"));
        }
        if let Some(port) = host.port {
            export.text.push_str(&format!("    Port {port}\n"));
        }
    }
    export
}

fn valid_alias(name: &str) -> bool {
    !name.is_empty()
        && !name
            .chars()
            .any(|c| c.is_whitespace() || "*?!,#\"'".contains(c))
}

/// True when an Include line in `config_text` covers ~/.ssh/config.d/mori.
pub fn has_include(config_text: &str) -> bool {
    config_text.lines().any(|line| {
        let mut words = line.split_whitespace();
        words
            .next()
            .is_some_and(|keyword| keyword.eq_ignore_ascii_case("include"))
            && words.any(|path| path.ends_with("config.d/mori") || path.ends_with("config.d/*"))
    })
}
```

In `src/cli.rs`, imports:

Find in `src/cli.rs`:

```rust
use crate::prune;
```

Replace with:

```rust
use crate::prune;
use crate::sshconfig;
```

In `src/cli.rs`:

Find in `src/cli.rs`:

```rust
use crate::store::Inventory;
```

Replace with:

```rust
use crate::store::{Inventory, write_atomic};
```

The subcommand:

Find in `src/cli.rs`:

```rust
        /// Delete without asking for confirmation
        #[arg(long)]
        yes: bool,
    },
}
```

Replace with:

```rust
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
}
```

Dispatch:

Find in `src/cli.rs`:

```rust
        Some(Command::Prune { source, yes }) => prune_hosts(env, source.as_deref(), yes),
```

Replace with:

```rust
        Some(Command::Prune { source, yes }) => prune_hosts(env, source.as_deref(), yes),
        Some(Command::ExportSshConfig { output }) => export_ssh_config(&env, output),
```

Add the handler (and `home_dir`) above `interactive()`:

Find in `src/cli.rs`:

```rust
/// The TUI is used only when stdin is a terminal
```

Replace with:

```rust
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

/// The TUI is used only when stdin is a terminal
```

- [ ] **Step 4: Run the tests**

Run: `cargo fmt && cargo test`
Expected: all tests pass: 193 in total, with no warnings. (Focused run while iterating: `cargo test --test cli_export_ssh_config`.)

- [ ] **Step 5: Lint and commit**

```bash
cargo clippy --all-targets -- -D warnings
git add -A src tests exporters Cargo.toml Cargo.lock
git commit -m "feat: add mori export-ssh-config"
```

### Task 5: `mori import-history`

**Why:** Without this, ranking starts cold and your 2-5 daily hosts only float up after a few days. With it, day one already knows them. Parsing follows ssh's own option rules (`-p 22` takes a value, `-A` doesn't, `-vp 22` combines them). Destinations mori can't know (`$HOST`, globs) are dropped rather than guessed. A destination matching two hosts counts for neither, so a stale duplicate IP can't inflate the wrong host.

**Files:**
- Create: `src/zsh_history.rs`, `tests/cli_import_history.rs`
- Modify: `src/lib.rs`, `src/history.rs`, `src/cli.rs`

- [ ] **Step 1: Write the failing tests**

Register the module in `src/lib.rs`:

Find in `src/lib.rs`:

```rust
pub mod tui;
```

Replace with:

```rust
pub mod tui;
pub mod zsh_history;
```

Add a test for `History::add_usage` in `src/history.rs`:

Find in `src/history.rs`:

```rust
    #[test]
    fn last_used_host_picks_latest() {
```

Replace with:

```rust
    #[test]
    fn add_usage_sums_counts_and_keeps_later_time() {
        let mut history = History::default();
        history.record("A", at("2026-09-25T12:00:00Z"));
        history.add_usage(
            "A",
            Usage {
                count: 5,
                last_used: Some(at("2026-09-01T00:00:00Z")),
            },
        );
        assert_eq!(history.usage("A"), Some(&usage(6, "2026-09-25T12:00:00Z")));

        history.add_usage(
            "B",
            Usage {
                count: 2,
                last_used: None,
            },
        );
        assert_eq!(
            history.usage("B"),
            Some(&Usage {
                count: 2,
                last_used: None
            })
        );
    }

    #[test]
    fn last_used_host_picks_latest() {
```

Create `src/zsh_history.rs` with the header and test module only:

```rust
// ABOUTME: Reads past ssh commands from zsh history and matches their destinations to hosts.
// ABOUTME: Used by `mori import-history` to seed frecency, so daily hosts rank first from day one.

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::SourceData;
    use std::collections::BTreeMap as Map;

    fn dest(command: &str) -> Option<String> {
        ssh_destination(command)
    }

    #[test]
    fn plain_and_extended_lines() {
        assert_eq!(
            parse_line("ssh 10.0.0.1"),
            Some(Entry {
                when: None,
                destination: "10.0.0.1".into()
            })
        );
        assert_eq!(
            parse_line(": 1727250000:0;ssh dulguun@10.0.0.1 uptime"),
            Some(Entry {
                when: DateTime::from_timestamp(1727250000, 0),
                destination: "10.0.0.1".into()
            })
        );
        assert_eq!(parse_line(": 1727250000:0;ls -la"), None);
        assert_eq!(parse_line("git push"), None);
        assert_eq!(parse_line(""), None);
    }

    #[test]
    fn skips_options_and_their_values() {
        assert_eq!(dest("ssh -p 2222 host1").as_deref(), Some("host1"));
        assert_eq!(dest("ssh -p2222 host1").as_deref(), Some("host1"));
        assert_eq!(
            dest("ssh -i ~/.ssh/key -A -t host1 bash").as_deref(),
            Some("host1")
        );
        assert_eq!(dest("ssh -vAp 22 host1").as_deref(), Some("host1"));
        assert_eq!(
            dest("ssh -o StrictHostKeyChecking=no host1").as_deref(),
            Some("host1")
        );
        assert_eq!(dest("ssh -J bastion host1").as_deref(), Some("host1"));
        assert_eq!(dest("ssh -- host1").as_deref(), Some("host1"));
        assert_eq!(dest("/usr/bin/ssh host1").as_deref(), Some("host1"));
    }

    #[test]
    fn strips_user_and_uri_decoration() {
        assert_eq!(dest("ssh root@db1").as_deref(), Some("db1"));
        assert_eq!(dest("ssh ssh://d@db1:2222").as_deref(), Some("db1"));
    }

    #[test]
    fn ignores_non_ssh_and_unknowable_destinations() {
        assert_eq!(dest("sshfs host1:/ /mnt"), None);
        assert_eq!(dest("ssh"), None);
        assert_eq!(dest("ssh -p 22"), None);
        assert_eq!(dest("ssh $HOST"), None);
        assert_eq!(dest("ssh \"$1\""), None);
    }

    fn host(id: &str, ip: &str, fqdn: Option<&str>) -> Host {
        Host {
            id: id.into(),
            src: Map::from([(
                "vsphere".to_string(),
                SourceData {
                    key: format!("vm-{id}"),
                    ip: Some(ip.into()),
                    fqdn: fqdn.map(String::from),
                    name: Some(format!("VM-{id}")),
                    ..SourceData::default()
                },
            )]),
            ..Host::default()
        }
    }

    #[test]
    fn find_host_by_ip_fqdn_name_and_short_name() {
        let hosts = vec![
            host("a", "10.0.0.1", Some("runner3.ipa.internal")),
            host("b", "10.0.0.2", None),
        ];
        assert_eq!(find_host(&hosts, "10.0.0.2").unwrap().id, "b");
        assert_eq!(find_host(&hosts, "RUNNER3.ipa.internal").unwrap().id, "a");
        assert_eq!(find_host(&hosts, "runner3").unwrap().id, "a");
        assert_eq!(find_host(&hosts, "VM-b").unwrap().id, "b");
        assert!(find_host(&hosts, "10.0.0.9").is_none());
    }

    #[test]
    fn ambiguous_destination_matches_nothing() {
        let hosts = vec![
            host("a", "10.0.0.1", Some("db.one.lan")),
            host("b", "10.0.0.1", Some("db.two.lan")),
        ];
        assert!(find_host(&hosts, "10.0.0.1").is_none());
        assert!(find_host(&hosts, "db").is_none());
    }

    #[test]
    fn tally_counts_and_keeps_latest_time() {
        let hosts = vec![host("a", "10.0.0.1", None)];
        let entries = vec![
            Entry {
                when: DateTime::from_timestamp(100, 0),
                destination: "10.0.0.1".into(),
            },
            Entry {
                when: DateTime::from_timestamp(300, 0),
                destination: "10.0.0.1".into(),
            },
            Entry {
                when: None,
                destination: "10.0.0.1".into(),
            },
            Entry {
                when: None,
                destination: "old-box".into(),
            },
        ];
        let result = tally(&hosts, &entries);
        assert_eq!(
            result.matched["a"],
            Usage {
                count: 3,
                last_used: DateTime::from_timestamp(300, 0)
            }
        );
        assert_eq!(result.unmatched["old-box"], 1);
    }
}
```

Create `tests/cli_import_history.rs`:

```rust
// ABOUTME: Integration tests for `mori import-history`.
// ABOUTME: Seeds history from a zsh history file and checks the resulting ranking.

mod common;

use common::TestEnv;
use predicates::str::contains;

const ZSH_HISTORY: &str = "\
: 1727000000:0;ssh 10.10.30.12
: 1727100000:0;ssh -p 22 dulguun@10.10.30.12 uptime
: 1727200000:0;ssh pg-replica-2.ipa.internal
: 1727300000:0;ls -la
: 1727400000:0;ssh 10.10.40.5
: 1727500000:0;ssh 192.168.99.99
ssh 192.168.99.99
";

fn env_with_history_file() -> TestEnv {
    let env = TestEnv::new();
    env.write_config("strip_domains = [\"ipa.internal\"]\n");
    env.import("vsphere.csv", "vsphere");
    std::fs::write(env.path(".zsh_history"), ZSH_HISTORY).unwrap();
    env
}

#[test]
fn dry_run_reports_without_writing() {
    let env = env_with_history_file();
    env.cmd()
        .args(["import-history", "--dry-run"])
        .assert()
        .success()
        .stdout(contains("6 ssh commands in "))
        .stdout(contains(": 4 matched 2 hosts, 2 unmatched."))
        .stdout(contains("     3×  pg-replica-2\n"))
        .stdout(contains("     1×  legacy-ftp\n"))
        .stdout(contains("Not in the inventory: 192.168.99.99 (2)"));
    assert_eq!(env.history_json(), "");
}

#[test]
fn seeds_history_so_frequent_hosts_rank_first() {
    let env = env_with_history_file();
    env.cmd()
        .arg("import-history")
        .assert()
        .success()
        .stdout(contains("Updated "));
    assert!(env.history_json().contains("\"count\": 3"));
    let output = env.cmd().arg("list").output().unwrap();
    let listing = String::from_utf8(output.stdout).unwrap();
    assert!(listing.starts_with("pg-replica-2\t"), "{listing}");
}

#[test]
fn explicit_file_option() {
    let env = TestEnv::new();
    env.import("vsphere.csv", "vsphere");
    let file = env.path("other_history");
    std::fs::write(&file, "ssh 10.10.40.5\n").unwrap();
    env.cmd()
        .args(["import-history", "--dry-run", "--file"])
        .arg(&file)
        .assert()
        .success()
        .stdout(contains(": 1 matched 1 hosts, 0 unmatched."));
}

#[test]
fn missing_file_is_an_error() {
    let env = TestEnv::new();
    env.cmd()
        .arg("import-history")
        .assert()
        .failure()
        .stderr(contains("failed to read"))
        .stderr(contains(".zsh_history"));
}
```

- [ ] **Step 2: Run to verify the red state**

Run: `cargo test`
Expected: compile errors, starting with `cannot find struct, variant or union type `Entry` in this scope`, because the code under test doesn't exist yet.

- [ ] **Step 3: Implement**

Add `add_usage` to `impl History`:

Find in `src/history.rs`:

```rust
    pub fn usage(&self, host_id: &str) -> Option<&Usage> {
```

Replace with:

```rust
    /// Adds usage recorded elsewhere (shell history), keeping the later `last_used`.
    pub fn add_usage(&mut self, host_id: &str, usage: Usage) {
        let entry = self.entries.entry(host_id.to_string()).or_default();
        entry.count += usage.count;
        entry.last_used = entry.last_used.max(usage.last_used);
    }

    pub fn usage(&self, host_id: &str) -> Option<&Usage> {
```

Insert between the `ABOUTME` lines and `#[cfg(test)]` in `src/zsh_history.rs`:

```rust
use std::collections::BTreeMap;

use chrono::{DateTime, Utc};

use crate::history::Usage;
use crate::model::Host;

/// ssh options that take a value (from `man ssh`).
const OPTIONS_WITH_VALUE: &str = "BbcDEeFIiJLlmOopQRSWw";

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    /// Present in zsh's extended history format only.
    pub when: Option<DateTime<Utc>>,
    pub destination: String,
}

/// Parses one history line, plain (`ssh host`) or extended (`: 1727250000:0;ssh host`).
/// Returns None for anything that isn't an ssh command with a destination.
pub fn parse_line(line: &str) -> Option<Entry> {
    let (when, command) = match line
        .strip_prefix(": ")
        .and_then(|rest| rest.split_once(';'))
    {
        Some((meta, command)) => {
            let seconds = meta
                .split(':')
                .next()
                .and_then(|s| s.trim().parse::<i64>().ok());
            (
                seconds.and_then(|s| DateTime::from_timestamp(s, 0)),
                command,
            )
        }
        None => (None, line),
    };
    ssh_destination(command).map(|destination| Entry { when, destination })
}

/// The destination of an ssh command line, without user@ or ssh:// decoration.
pub fn ssh_destination(command: &str) -> Option<String> {
    let mut words = command.split_whitespace();
    let program = words.next()?;
    if program != "ssh" && !program.ends_with("/ssh") {
        return None;
    }
    while let Some(word) = words.next() {
        if word == "--" {
            return words.next().and_then(normalize);
        }
        if let Some(flags) = word.strip_prefix('-') {
            // Like getopt: the first option that takes a value uses the rest of this
            // word, or the next word if nothing is left ("-p22" vs "-p 22", "-vp 22").
            for (i, c) in flags.char_indices() {
                if OPTIONS_WITH_VALUE.contains(c) {
                    if i + c.len_utf8() == flags.len() {
                        words.next();
                    }
                    break;
                }
            }
            continue;
        }
        return normalize(word);
    }
    None
}

fn normalize(destination: &str) -> Option<String> {
    let (rest, is_uri) = match destination.strip_prefix("ssh://") {
        Some(rest) => (rest, true),
        None => (destination, false),
    };
    let host = rest.rsplit_once('@').map_or(rest, |(_, host)| host);
    let host = if is_uri {
        host.split_once(':').map_or(host, |(h, _)| h)
    } else {
        host
    };
    // Variables, quotes and globs mean we can't know the real destination.
    let unknowable = host.is_empty() || host.contains(['$', '"', '\'', '*', '`']);
    (!unknowable).then(|| host.to_string())
}

/// The one host a destination refers to: an exact match on address, IP, FQDN or name,
/// else a unique match on the FQDN's short name ("runner3" for runner3.ipa.internal).
pub fn find_host<'a>(hosts: &'a [Host], destination: &str) -> Option<&'a Host> {
    let exact: Vec<&Host> = hosts
        .iter()
        .filter(|host| {
            let mut values = vec![host.connect_target(), host.ip(), host.fqdn()];
            values.push(host.name.as_deref());
            values.extend(host.src.values().map(|s| s.name.as_deref()));
            values.extend(host.src.values().map(|s| s.ip.as_deref()));
            values
                .into_iter()
                .flatten()
                .any(|v| v.eq_ignore_ascii_case(destination))
        })
        .collect();
    if let [host] = exact.as_slice() {
        return Some(host);
    }
    if !exact.is_empty() {
        return None;
    }
    let short: Vec<&Host> = hosts
        .iter()
        .filter(|host| {
            host.fqdn()
                .and_then(|f| f.split('.').next())
                .is_some_and(|s| s.eq_ignore_ascii_case(destination))
        })
        .collect();
    match short.as_slice() {
        [host] => Some(host),
        _ => None,
    }
}

#[derive(Debug, Default, PartialEq)]
pub struct Tally {
    /// Usage per host id.
    pub matched: BTreeMap<String, Usage>,
    /// Commands per destination that matched no host.
    pub unmatched: BTreeMap<String, u32>,
}

pub fn tally(hosts: &[Host], entries: &[Entry]) -> Tally {
    let mut result = Tally::default();
    for entry in entries {
        match find_host(hosts, &entry.destination) {
            Some(host) => {
                let usage = result.matched.entry(host.id.clone()).or_default();
                usage.count += 1;
                usage.last_used = usage.last_used.max(entry.when);
            }
            None => {
                *result
                    .unmatched
                    .entry(entry.destination.clone())
                    .or_default() += 1
            }
        }
    }
    result
}
```

In `src/cli.rs`, import:

Find in `src/cli.rs`:

```rust
use crate::tui::run::{self as tui_run, Outcome};
```

Replace with:

```rust
use crate::tui::run::{self as tui_run, Outcome};
use crate::zsh_history;
```

The subcommand:

Find in `src/cli.rs`:

```rust
    /// Write named hosts as ssh_config Host blocks, so the names work in ssh, scp, rsync
    ExportSshConfig {
        /// File to write, or "-" for stdout [default: ~/.ssh/config.d/mori]
        #[arg(long)]
        output: Option<PathBuf>,
    },
}
```

Replace with:

```rust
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
}
```

Dispatch:

Find in `src/cli.rs`:

```rust
        Some(Command::ExportSshConfig { output }) => export_ssh_config(&env, output),
```

Replace with:

```rust
        Some(Command::ExportSshConfig { output }) => export_ssh_config(&env, output),
        Some(Command::ImportHistory { file, dry_run }) => import_history(&env, file, dry_run),
```

Add the handler above `interactive()`:

Find in `src/cli.rs`:

```rust
/// The TUI is used only when stdin is a terminal
```

Replace with:

```rust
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
    let entries: Vec<zsh_history::Entry> = text.lines().filter_map(zsh_history::parse_line).collect();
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

/// The TUI is used only when stdin is a terminal
```

- [ ] **Step 4: Run the tests**

Run: `cargo fmt && cargo test`
Expected: all tests pass: 205 in total, with no warnings. (Focused run while iterating: `cargo test --test cli_import_history`.)

- [ ] **Step 5: Lint and commit**

```bash
cargo clippy --all-targets -- -D warnings
git add -A src tests exporters Cargo.toml Cargo.lock
git commit -m "feat: add mori import-history"
```

### Task 6: `mori init zsh`, the keybinding

**Why:** This is the `^g` key from the brainstorm: type a few words, press `^g`, pick with `⏎ ⏎`. The widget passes the typed words as the query, reads the choice from `mori pick`'s stdout, and runs it through `accept-line`, so the ssh command lands in shell history like anything you typed. The end-to-end test drives a real zsh (`zsh -f -i`) in a pseudo-terminal. Two lessons from building it are in the helpers: `wait_until` keeps reading the terminal while it waits, because macOS pseudo-terminal buffers are about 1 KB and a program blocked on a full buffer never finishes; and prompt text is split in the typed command (`'re''ady> '`) so the echoed input can't satisfy `wait_for`.

**Files:**
- Create: `src/shell_init.rs`, `tests/e2e_shell_init.rs`
- Modify: `src/lib.rs`, `src/cli.rs`, `tests/common/mod.rs`

- [ ] **Step 1: Write the failing tests**

Register the module in `src/lib.rs`:

Find in `src/lib.rs`:

```rust
pub mod search;
```

Replace with:

```rust
pub mod search;
pub mod shell_init;
```

Create `src/shell_init.rs` with the header and test module only:

```rust
// ABOUTME: Generates shell code that binds a key to mori (`mori init zsh`).
// ABOUTME: The widget runs `mori pick` and runs the chosen ssh command so it lands in shell history.

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binds_the_requested_key() {
        let script = zsh("^o").unwrap();
        assert!(script.contains("zle -N mori-widget\n"));
        assert!(script.ends_with("bindkey '^o' mori-widget\n"));
        assert!(script.contains("command mori pick -- ${=BUFFER} </dev/tty"));
    }

    #[test]
    fn default_key_is_ctrl_g() {
        assert!(
            zsh(DEFAULT_KEY)
                .unwrap()
                .contains("bindkey '^g' mori-widget")
        );
    }

    #[test]
    fn rejects_keys_that_would_break_the_script() {
        assert!(zsh("").is_err());
        assert!(zsh("^g' ; rm -rf ~ '").is_err());
        assert!(zsh("a\nb").is_err());
    }
}
```

Add a CLI parsing test in `src/cli.rs`:

Find in `src/cli.rs`:

```rust
    #[test]
    fn label_validation() {
```

Replace with:

```rust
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
```

In `tests/common/mod.rs`, add a zsh session to `TestEnv`:

Find in `tests/common/mod.rs`:

```rust
    /// A shell script in a pseudo-terminal with the test environment; `$MORI` is the binary.
```

Replace with:

```rust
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
```

Split `Tui::spawn` so a session can start without waiting for mori's first frame:

Find in `tests/common/mod.rs`:

```rust
    fn spawn(cmd: std::process::Command) -> Tui {
        let mut session = expectrl::Session::spawn(cmd).unwrap();
        session
            .get_process_mut()
            .set_window_size(COLS, ROWS)
            .unwrap();
        let mut tui = Tui {
            session,
            parser: vt100::Parser::new(ROWS, COLS, 0),
            raw: Vec::new(),
            eof: false,
        };
        // The first frame shows the host count; wait for it before typing.
        tui.wait_for("hosts");
        tui
    }
```

Replace with:

```rust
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
```

Add `Tui::wait_until`:

Find in `tests/common/mod.rs`:

```rust
    pub fn send(&mut self, text: &str) {
```

Replace with:

```rust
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
```

Create `tests/e2e_shell_init.rs`:

```rust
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
    zsh.wait_for("1 / 4");
    zsh.send("\r");
    zsh.wait_for("c  connect");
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
    zsh.wait_for("4 / 4");
    zsh.press_esc();
    zsh.send("echo st''ill-here\r");
    zsh.wait_for("still-here");
    assert!(env.ssh_calls().is_empty());

    zsh.send("exit\r");
    zsh.wait_exit();
}
```

- [ ] **Step 2: Run to verify the red state**

Run: `cargo test`
Expected: compile errors, starting with `cannot find value `DEFAULT_KEY` in this scope`, because the code under test doesn't exist yet.

- [ ] **Step 3: Implement**

Insert between the `ABOUTME` lines and `#[cfg(test)]` in `src/shell_init.rs`:

```rust
use anyhow::bail;

pub const DEFAULT_KEY: &str = "^g";

/// zsh code defining a `mori-widget` zle widget bound to `key` (bindkey notation, e.g. "^g").
pub fn zsh(key: &str) -> anyhow::Result<String> {
    if key.is_empty() || key.contains(['\'', '\n']) {
        bail!("{key:?} can't be used as a zsh bindkey key");
    }
    Ok(format!(
        r#"# mori keybinding for zsh. Load it from ~/.zshrc with:
#   eval "$(mori init zsh)"
mori-widget() {{
  local cmd
  # The words already typed become the query. The TUI draws on /dev/tty;
  # stdout carries only the chosen command. Esc makes mori exit non-zero.
  cmd="$(command mori pick -- ${{=BUFFER}} </dev/tty)" || {{ zle reset-prompt; return 0; }}
  BUFFER="$cmd"
  zle reset-prompt
  zle accept-line
}}
zle -N mori-widget
bindkey '{key}' mori-widget
"#
    ))
}
```

In `src/cli.rs`, imports:

Find in `src/cli.rs`:

```rust
use clap::{Parser, Subcommand};
```

Replace with:

```rust
use clap::{Parser, Subcommand, ValueEnum};
```

In `src/cli.rs`:

Find in `src/cli.rs`:

```rust
use crate::search::{MatchMode, Query, parse_query, search};
```

Replace with:

```rust
use crate::search::{MatchMode, Query, parse_query, search};
use crate::shell_init;
```

The subcommand and the shell choice:

Find in `src/cli.rs`:

```rust
        /// Show what would be counted without writing anything
        #[arg(long)]
        dry_run: bool,
    },
}
```

Replace with:

```rust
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
```

Dispatch:

Find in `src/cli.rs`:

```rust
        Some(Command::ImportHistory { file, dry_run }) => import_history(&env, file, dry_run),
```

Replace with:

```rust
        Some(Command::ImportHistory { file, dry_run }) => import_history(&env, file, dry_run),
        Some(Command::Init {
            shell: Shell::Zsh,
            key,
        }) => {
            print!("{}", shell_init::zsh(&key)?);
            Ok(ExitCode::SUCCESS)
        }
```

- [ ] **Step 4: Run the tests**

Run: `cargo fmt && cargo test`
Expected: all tests pass: 213 in total, with no warnings. (Focused run while iterating: `cargo test --test e2e_shell_init`.)

- [ ] **Step 5: Lint and commit**

```bash
cargo clippy --all-targets -- -D warnings
git add -A src tests exporters Cargo.toml Cargo.lock
git commit -m "feat: add mori init zsh keybinding"
```

### Task 7: vSphere exporter (`exporters/vsphere.sh`)

**Why:** vSphere is the complete inventory, so this is the main import path. `govc vm.info` doesn't report a VM's folder, so the script lists paths with `govc find`, reads each VM, and pairs them. That's slower (about 0.3 s per VM), but the folder is useful context. govc's output is captured before it goes to jq: piping it straight in would turn a govc failure into an empty, successful export. The JSON shape (`virtualMachines[].self.value`, `.guest.ipAddress`, `.guest.hostName`, `.guest.net[].ipAddress[]`, `.config.template`, `.runtime.powerState`) comes from govmomi's source (`cli/vm/info.go`, `vim25/mo`, `vim25/types`); the fixtures follow it. Guest hostnames without a dot, or starting with `localhost`, aren't FQDNs, so they're dropped and mori falls back to the IP. Powered-off VMs get a `power:off` tag.

**Files:**
- Create: `exporters/vsphere.sh`, `exporters/vsphere.jq`, `tests/exporters.rs`, `tests/fixtures/govc/{find.txt,VM-runner03.json,VM-pgmain.json,legacy-ftp.json,tpl-rocky9.json}`

- [ ] **Step 1: Write the failing tests**

Create `tests/fixtures/govc/find.txt`:

```text
/DC1/vm/Misc/VM-runner03
/DC1/vm/Misc/VM-pgmain
/DC1/vm/Old/legacy-ftp
/DC1/vm/Templates/tpl-rocky9
```

Create `tests/fixtures/govc/VM-runner03.json`:

```json
{"virtualMachines":[{"self":{"type":"VirtualMachine","value":"vm-101"},"parent":{"type":"Folder","value":"group-v22"},"name":"VM-runner03","config":{"template":false},"runtime":{"powerState":"poweredOn"},"guest":{"toolsRunningStatus":"guestToolsRunning","ipAddress":"fe80::250:56ff:fe01:101","hostName":"runner3.ipa.internal","net":[{"network":"VM Network","ipAddress":["fe80::250:56ff:fe01:101","10.10.20.31"]}]}}]}
```

Create `tests/fixtures/govc/VM-pgmain.json`:

```json
{"virtualMachines":[{"self":{"type":"VirtualMachine","value":"vm-102"},"parent":{"type":"Folder","value":"group-v22"},"name":"VM-pgmain","config":{"template":false},"runtime":{"powerState":"poweredOn"},"guest":{"toolsRunningStatus":"guestToolsRunning","ipAddress":"10.10.30.11","hostName":"pg-main-1.ipa.internal","net":[{"network":"VM Network","ipAddress":["10.10.30.11"]}]}}]}
```

Create `tests/fixtures/govc/legacy-ftp.json`:

```json
{"virtualMachines":[{"self":{"type":"VirtualMachine","value":"vm-104"},"parent":{"type":"Folder","value":"group-v30"},"name":"legacy-ftp","config":{"template":false},"runtime":{"powerState":"poweredOff"},"guest":{"toolsRunningStatus":"guestToolsNotRunning","hostName":"localhost.localdomain"}}]}
```

Create `tests/fixtures/govc/tpl-rocky9.json`:

```json
{"virtualMachines":[{"self":{"type":"VirtualMachine","value":"vm-900"},"parent":{"type":"Folder","value":"group-v40"},"name":"tpl-rocky9","config":{"template":true},"runtime":{"powerState":"poweredOff"},"guest":{}}]}
```

Create `tests/exporters.rs`:

```rust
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
```

- [ ] **Step 2: Run to verify the red state**

Run: `cargo test`
Expected: these tests FAIL: `vsphere_exports_vms_skipping_templates`, `vsphere_fails_loudly_when_govc_fails`, `vsphere_requires_govc_url`, `vsphere_export_imports_into_mori`, `vsphere_refuses_to_export_nothing`. Everything else passes.

- [ ] **Step 3: Implement**

Create `exporters/vsphere.jq`:

```jq
# ABOUTME: Turns govc vm.info records ({path, vm}) into mori import records.
# ABOUTME: Skips templates, prefers IPv4, and drops guest hostnames that aren't FQDNs.

def ipv4: test("^[0-9]{1,3}(\\.[0-9]{1,3}){3}$");

# Guests without FreeIPA often report a short name or localhost; those can't be dialed.
def usable_fqdn: type == "string" and contains(".") and (startswith("localhost") | not);

[ .[]
  | select(.vm != null)
  | select((.vm.config.template // false) | not)
  | .path as $path
  | .vm as $vm
  | ([$vm.guest.ipAddress?] + [$vm.guest.net[]?.ipAddress[]?]
     | map(select(type == "string" and ipv4))
     | first) as $ip
  | {
      key: $vm.self.value,
      name: $vm.name,
      ip: $ip,
      fqdn: ($vm.guest.hostName | if usable_fqdn then . else null end),
      folder: ($path | sub("/[^/]*$"; "")),
      tags: (if $vm.runtime.powerState == "poweredOff" then ["power:off"] else [] end)
    }
]
```

Create `exporters/vsphere.sh`:

```sh
#!/bin/sh
# ABOUTME: Exports vSphere VMs as mori import JSON (key, name, ip, fqdn, folder, tags).
# ABOUTME: Uses govc (GOVC_URL, GOVC_USERNAME, GOVC_PASSWORD, GOVC_INSECURE) and jq.
#
# Usage:
#   export GOVC_URL=https://vcenter.example.com/sdk GOVC_USERNAME=you@vsphere.local
#   exporters/vsphere.sh [inventory-path] > vms.json    # prompts for the password
#   mori import vms.json --source vsphere
set -eu

here=$(cd "$(dirname "$0")" && pwd)
root=${1:-/}

for tool in govc jq; do
  if ! command -v "$tool" >/dev/null 2>&1; then
    echo "vsphere.sh: $tool not found (brew install $tool)" >&2
    exit 1
  fi
done
: "${GOVC_URL:?vsphere.sh: set GOVC_URL, e.g. https://vcenter.example.com/sdk}"

if [ -n "${GOVC_USERNAME:-}" ] && [ -z "${GOVC_PASSWORD:-}" ] && [ -t 0 ]; then
  printf 'vCenter password for %s: ' "$GOVC_USERNAME" >&2
  stty -echo
  IFS= read -r GOVC_PASSWORD || true
  stty echo
  printf '\n' >&2
  export GOVC_PASSWORD
fi

if ! paths=$(govc find "$root" -type m); then
  echo "vsphere.sh: govc find failed" >&2
  exit 1
fi
if [ -z "$paths" ]; then
  echo "vsphere.sh: no VMs found under $root" >&2
  exit 1
fi
echo "vsphere.sh: reading $(printf '%s\n' "$paths" | wc -l | tr -d ' ') VMs..." >&2

tmp=$(mktemp)
trap 'rm -f "$tmp"' EXIT

# vm.info doesn't report a VM's folder, so it is read per path and paired with it.
# govc's output is captured first: piping it straight into jq would hide a failure.
if ! printf '%s\n' "$paths" | while IFS= read -r path; do
  info=$(govc vm.info -json "$path") || exit 1
  printf '%s\n' "$info" | jq -c --arg path "$path" '{path: $path, vm: .virtualMachines[0]}'
done >"$tmp"; then
  echo "vsphere.sh: reading VM details failed" >&2
  exit 1
fi

records=$(jq -s -f "$here/vsphere.jq" "$tmp")
count=$(printf '%s\n' "$records" | jq length)
if [ "$count" -eq 0 ]; then
  echo "vsphere.sh: nothing to export (only templates?)" >&2
  exit 1
fi
printf '%s\n' "$records"
echo "vsphere.sh: exported $count VMs" >&2
```

Run: `chmod +x exporters/vsphere.sh`

- [ ] **Step 4: Run the tests**

Run: `cargo fmt && cargo test`
Expected: all tests pass: 218 in total, with no warnings. (Focused run while iterating: `cargo test --test exporters`.)

- [ ] **Step 5: Lint and commit**

```bash
cargo clippy --all-targets -- -D warnings
git add -A src tests exporters Cargo.toml Cargo.lock
git commit -m "feat: add vSphere exporter"
```

### Task 8: NetBox exporter (`exporters/netbox.sh`)

**Why:** NetBox holds your device roles, so this exporter's main job is `role:` tags, imported with `--update-only` so NetBox-only VMs don't become address-less hosts. It follows the API's `next` links, so page size never truncates the export. The token goes to curl on **stdin** (`-H @-`), because a header in the command line is visible to every user through `ps`. Tokens starting with `nbt_` (NetBox 4.5+ v2 tokens) are sent as `Bearer`, older ones as `Token`; confirm this against your NetBox version in Task 9.

**Files:**
- Create: `exporters/netbox.sh`, `exporters/netbox.jq`, `tests/fixtures/netbox/{page1.json,page2.json}`
- Modify: `tests/exporters.rs`

- [ ] **Step 1: Write the failing tests**

Create `tests/fixtures/netbox/page1.json`:

```json
{"count":3,"next":"https://netbox.test/api/virtualization/virtual-machines/?limit=200&offset=2","previous":null,"results":[{"id":412,"name":"runner03","status":{"value":"active"},"role":{"id":3,"slug":"ci-runner","name":"CI runner"},"primary_ip4":{"id":55,"address":"10.10.20.31/24"},"primary_ip":{"id":55,"address":"10.10.20.31/24"}},{"id":413,"name":"pg-main-1","status":{"value":"active"},"role":{"id":4,"slug":"postgres","name":"PostgreSQL"},"primary_ip4":null,"primary_ip":{"id":56,"address":"10.10.30.11/24"}}]}
```

Create `tests/fixtures/netbox/page2.json`:

```json
{"count":3,"next":null,"previous":"https://netbox.test/api/virtualization/virtual-machines/?limit=200","results":[{"id":999,"name":"ghost","status":{"value":"planned"},"role":null,"primary_ip4":null,"primary_ip":null}]}
```

In `tests/exporters.rs`, add the fake curl above `fn exporter(`:

Find in `tests/exporters.rs`:

```rust
fn exporter(
```

Replace with:

```rust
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

fn exporter(
```

Install it in `fake_bin`:

Find in `tests/exporters.rs`:

```rust
    install(&bin, "govc", FAKE_GOVC);
```

Replace with:

```rust
    install(&bin, "govc", FAKE_GOVC);
    install(&bin, "curl", FAKE_CURL);
```

Point it at its fixtures in `run_exporter`:

Find in `tests/exporters.rs`:

```rust
    cmd.env("PATH", path).env("GOVC_FIXTURES", fixture("govc"));
```

Replace with:

```rust
    cmd.env("PATH", path)
        .env("GOVC_FIXTURES", fixture("govc"))
        .env("NETBOX_FIXTURES", fixture("netbox"));
```

Add the `netbox` runner above `fn stdout_json(`:

Find in `tests/exporters.rs`:

```rust
fn stdout_json(
```

Replace with:

```rust
fn netbox(env: &TestEnv, extra: &[(&str, String)]) -> Output {
    let mut vars = vec![
        ("NETBOX_URL", "https://netbox.test/".to_string()),
        ("NETBOX_TOKEN", "abc123".to_string()),
    ];
    vars.extend(extra.iter().cloned());
    run_exporter(env, "netbox.sh", &vars)
}

fn stdout_json(
```

Append to `tests/exporters.rs`:

```rust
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
```

- [ ] **Step 2: Run to verify the red state**

Run: `cargo test`
Expected: these tests FAIL: `netbox_fails_loudly_on_http_errors`, `netbox_follows_pages_and_maps_roles`, `netbox_token_travels_on_stdin_not_in_arguments`, `netbox_import_with_update_only_just_adds_roles`. Everything else passes.

- [ ] **Step 3: Implement**

Create `exporters/netbox.jq`:

```jq
# ABOUTME: Turns NetBox virtual machine API objects into mori import records.
# ABOUTME: key is the NetBox id, ip drops the prefix length, and the role becomes role:<slug>.

[ .[]
  | {
      key: (.id | tostring),
      name: .name,
      ip: ((.primary_ip4 // .primary_ip // {}).address
           | if . then sub("/[0-9]+$"; "") else null end),
      tags: (if .role then ["role:" + .role.slug] else [] end)
    }
]
```

Create `exporters/netbox.sh`:

```sh
#!/bin/sh
# ABOUTME: Exports NetBox virtual machines as mori import JSON (key, name, ip, role tag).
# ABOUTME: Uses curl and jq; needs NETBOX_URL and NETBOX_TOKEN. Import with --update-only.
#
# Usage:
#   export NETBOX_URL=https://netbox.example.com NETBOX_TOKEN=...
#   exporters/netbox.sh > netbox.json
#   mori import netbox.json --source netbox --update-only
set -eu

here=$(cd "$(dirname "$0")" && pwd)

for tool in curl jq; do
  if ! command -v "$tool" >/dev/null 2>&1; then
    echo "netbox.sh: $tool not found" >&2
    exit 1
  fi
done
: "${NETBOX_URL:?netbox.sh: set NETBOX_URL, e.g. https://netbox.example.com}"
: "${NETBOX_TOKEN:?netbox.sh: set NETBOX_TOKEN (NetBox > User > API Tokens)}"

# NetBox 4.5+ v2 tokens (nbt_...) are sent as Bearer; older tokens as Token.
case "$NETBOX_TOKEN" in
  nbt_*) auth="Bearer $NETBOX_TOKEN" ;;
  *) auth="Token $NETBOX_TOKEN" ;;
esac

tmp=$(mktemp)
trap 'rm -f "$tmp"' EXIT

url="${NETBOX_URL%/}/api/virtualization/virtual-machines/?limit=200"
while [ -n "$url" ]; do
  # The header goes through stdin so the token never shows up in `ps`.
  if ! page=$(printf 'Authorization: %s\n' "$auth" |
    curl -sSf -H @- -H "Accept: application/json" "$url"); then
    echo "netbox.sh: request failed: $url" >&2
    exit 1
  fi
  printf '%s\n' "$page" | jq -c '.results[]' >>"$tmp"
  url=$(printf '%s\n' "$page" | jq -r '.next // empty')
done

records=$(jq -s -f "$here/netbox.jq" "$tmp")
count=$(printf '%s\n' "$records" | jq length)
if [ "$count" -eq 0 ]; then
  echo "netbox.sh: no virtual machines found" >&2
  exit 1
fi
printf '%s\n' "$records"
echo "netbox.sh: exported $count virtual machines" >&2
```

Run: `chmod +x exporters/netbox.sh`

- [ ] **Step 4: Run the tests**

Run: `cargo fmt && cargo test`
Expected: all tests pass: 222 in total, with no warnings. (Focused run while iterating: `cargo test --test exporters`.)

- [ ] **Step 5: Lint and commit**

```bash
cargo clippy --all-targets -- -D warnings
git add -A src tests exporters Cargo.toml Cargo.lock
git commit -m "feat: add NetBox exporter"
```

### Task 9: Verification and first real imports (with Doc)

**Why:** The fixtures follow govmomi's source and NetBox's API documentation, but only your vCenter and NetBox can confirm the real shape, the token scheme, and how the data looks.

- [ ] **Step 1: Clean check**

```bash
cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
```

Expected: 222 tests pass. Then run `cargo test --test e2e_tui --test e2e_shell_init` three more times, passing every time.

- [ ] **Step 2: Install**: `cargo install --path .`

- [ ] **Step 3: Hands-on with Doc (human in the loop)**

1. `brew install govc`; export `GOVC_URL` and `GOVC_USERNAME` (plus `GOVC_INSECURE=1` if vCenter uses a self-signed certificate). Run `exporters/vsphere.sh > vms.json`; the script prompts for the password. Check a few records by hand, then `mori import vms.json --source vsphere --dry-run`, then the real import.
2. `NETBOX_URL=… NETBOX_TOKEN=… exporters/netbox.sh > netbox.json`. If you get HTTP 403, the `Token`/`Bearer` choice doesn't match your NetBox version: tell Claude your NetBox version. Then `mori import netbox.json --source netbox --update-only`.
3. `mori import-history --dry-run`: do the counts look like your real week? Then run it without `--dry-run`.
4. Name a few hosts in the TUI (`⏎ r`), run `mori export-ssh-config`, add the `Include` line, then check that `ssh <name>` and `scp file <name>:` work.
5. Add `eval "$(mori init zsh)"` to `~/.zshrc`, open a new shell, and try `^g` (and `legacy ^g`).
6. Re-run the vSphere export a day later and try `mori prune` (dry: answer `n`).

Write down anything surprising in the real data (IPv6-only guests, missing guest hostnames, NetBox VMs without primary IPs) for follow-up.
