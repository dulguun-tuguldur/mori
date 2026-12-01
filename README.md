# mori

A terminal SSH host launcher for people who manage more hosts than they can remember.
mori keeps an inventory of every host you can reach, ranks the ones you used recently at
the top, and finds any host by whatever fragment you happen to recall — role, project,
environment, partial name, or IP. Bulk-import from vSphere/NetBox exports; hand-edit
names, tags, and notes that survive every re-import.

Inspired by [ctty](https://github.com/zsuroy/ctty); scoped to SSH only. mori never embeds
an SSH client — it always hands off to the system `ssh`, so your agent, `~/.ssh/config`,
ProxyJump, ControlMaster, and known_hosts behavior all keep working.

```
 mori                                        3 hosts
╭ Search (/ to focus) ──────────────────────────────╮
│ > env:prod                                        │
╰───────────────────────────────────────────────────╯
╭ Hosts 3/3 ────────────────────────────────────────╮
│      Name          Address       Tags       Last  │
│    ● pg-main-1     10.10.30.11   postgres         │
│ ▶  ● pg-replica-2  10.10.30.12   postgres    2h   │
│    ✕ pg-analytics  no address    postgres         │
╰───────────────────────────────────────────────────╯
╭ pg-replica-2.ipa.internal ────────────────────────╮
│ 10.10.30.12 · vsphere · 1× · last 2h ago          │
│ note: streaming replica of pg-main-1              │
╰───────────────────────────────────────────────────╯
 [Host] ⏎ connect • Space mark • a add • / search • ? help • q quit
 [Edit] w tags • n note • r rename • p address • e edit hosts.toml • d delete
```

## Install

macOS and Linux (x86_64, arm64), prebuilt binary:

```bash
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/dulguun-tuguldur/mori/releases/latest/download/mori-installer.sh | sh
```

Or with Homebrew (macOS, Linux):

```bash
brew install dulguun-tuguldur/tap/mori
```

Or build from source:

```bash
cargo install --path .
```

## Use

```bash
mori                           # open the TUI
mori <query…>                  # exactly one match → connect; else TUI prefiltered
mori -                         # reconnect to the most recently used host
mori list [<query…>] [--json]  # print matches, for scripting
mori pick [<query…>]           # TUI; prints the chosen ssh command instead of running it
mori add [user@]host[:port] [--name <n>] [--user <u>] [--port <p>] [--tag <t>…]
                               # add a host by hand
```

Press `/`, type a couple letters of a name, role, project, or IP, then `⏎ ⏎`: the first
`⏎` leaves search with the filter kept, the second connects. `j`/`k` move, and every
action is one key, listed in the keybar at the bottom.

### Shell keybinding

`mori init zsh` prints a zle widget and a `bindkey` line so a key (default `^g`) opens
mori from any prompt, fzf-style. Typing `pg prod` then `^g` `⏎` is equivalent to running
`mori pg prod`, and the resulting `ssh` command lands in your shell history.

```bash
eval "$(mori init zsh)"          # add to .zshrc
eval "$(mori init zsh --key '^t')"  # pick a different key
```

zsh only.

### Importing hosts

```bash
exporters/vsphere.sh > vms.json && mori import vms.json --source vsphere
exporters/netbox.sh  > vms.json && mori import vms.json --source netbox --update-only
mori import-history --file ~/.zsh_history   # seed usage counts from past ssh commands
```

`exporters/` ships plain, editable shell scripts (`govc`+`jq` for vSphere, `curl`+`jq`
for NetBox) that print a generic JSON/CSV format on stdout. Import always prints a
summary (`+87 new  ~12 updated  3 missing  1 conflict`) and prompts before writing;
`--dry-run` stops before that, `--yes` skips the prompt. A backup (`hosts.toml.bak`) is
written before every apply.

Fields are either user-owned (name, tags, notes, address/user/port overrides) or
source-owned (whatever the last import for that source said). Re-importing only ever
touches source-owned data — your tags and notes are never overwritten.

```bash
mori prune [--source <label>] [--yes]        # delete hosts every source dropped
mori export-ssh-config [--output <path>|-]   # write ~/.ssh/config.d/mori
```

## Config

`~/.config/mori/config.toml`, all keys optional:

```toml
launch_mode   = "exec"             # exec | return | tmux
strip_domains = ["ipa.internal"]   # removed from FQDNs for display only
# default_user = "dulguun"         # optional; omitted = let ssh_config decide
```

Hosts live in `~/.config/mori/hosts.toml` — user-editable, one `[[host]]` table per
entry, source data nested under `[host.src.<label>]`. Usage history lives separately in
`~/.local/state/mori/history.json` so history churn never shows up in `hosts.toml` diffs.

## Keys — list mode

The TUI opens in list mode.

| Key | Action |
|---|---|
| `j` `k` `↑` `↓` | Move |
| `g` `G` `Home` `End` | First / last host |
| `^d` `^u` `PgDn` `PgUp` | Half a page down / up |
| `⏎` | Connect using `launch_mode` (marked hosts open as tmux windows) |
| `Space` `Tab` | Toggle mark on the current host |
| `t` | Connect in a new tmux window (only inside tmux, single host) |
| `a` | Add a host: address (`[user@]host[:port]`), name, user, port, tags; `Tab` moves between fields |
| `w` | Edit tags (`+add -remove` when several hosts are marked) |
| `n` | Edit note (single host) |
| `r` | Rename (single host) |
| `p` | Set address override (single host) |
| `e` | Open `hosts.toml` in `$EDITOR`, reload on exit |
| `d` | Delete host(s), with confirmation |
| `/` | Search mode |
| `?` | Help overlay |
| `q` | Quit |
| `esc` | Clear the filter, or quit when there is none |

## Keys — search mode

| Key | Action |
|---|---|
| any printable | Edit the query |
| `↑` `↓` | Move selection |
| `^u` | Clear the query |
| `⏎` | Back to the list, filter kept |
| `esc` | Back to the list, filter cleared |

Tags are colored by family: `env:prod` red, `env:stg` yellow, `env:dev`/`env:test` green,
`env:dr` light blue, `role:*` cyan, `app:*` magenta, `power:off` grey.

## Search syntax

- `key:value` — effective tag filter, prefix match (`env:pr` matches `env:prod`)
- `is:untagged`, `is:gone`, `is:recent` — built-in filters
- anything else — fuzzy term, matched against name, FQDN, IP, tags, folder, and notes

No terms sorts by frecency (recency × usage count); with terms, match quality dominates
and frecency only breaks near-ties.

## Design notes

See [`docs/superpowers/specs/2026-09-25-mori-design.md`](docs/superpowers/specs/2026-09-25-mori-design.md)
for the full design: data model, import matching/merge rules, ranking, launch modes, and
error handling.

## Develop

```bash
cargo test     # unit, integration and pty end-to-end tests
cargo clippy --all-targets
```

See [RELEASING.md](RELEASING.md) for how to cut a release.
