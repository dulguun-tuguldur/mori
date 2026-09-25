# mori — SSH host launcher TUI

Date: 2026-09-25
Status: Draft, awaiting review

## Problem

Doc manages 100+ VMs but only SSHes into 2–5 of them on a given day. All hosts
are enrolled in (or reachable alongside) FreeIPA, so authentication is uniform:
one SSH key, one user (`dulguun`). The only per-host information needed to
connect is the address — and that is what gets forgotten. Today the fallback is
looking hosts up in vSphere, NetBox, or NocoDB.

mori is a terminal launcher that remembers hosts, ranks the ones used recently
at the top, makes every host findable by whatever fragment is remembered
(role, project, environment, partial name or IP), and imports the inventory in
bulk so nothing has to be typed in by hand.

Inspired by [ctty](https://github.com/zsuroy/ctty); scoped to SSH only.

## Goals

- Connect to a daily host in a few keystrokes: open, type 2–3 letters, `⏎ ⏎`.
- Find a forgotten host by service/role, project/client, environment, or a
  partial name/IP.
- Bulk import from vSphere, FreeIPA, and NetBox exports; re-import safely.
- Custom names, tags, and notes that survive every re-import.
- Fast bulk tagging, since the source systems carry little structure.

## Non-goals (v1)

- Built-in API connectors for vSphere/FreeIPA/NetBox (exporter scripts instead).
- SFTP, FTP, telnet, serial, WebDAV, or any protocol other than SSH.
- An embedded SSH client. mori always hands off to the system `ssh`.
- Preserving comments in `hosts.toml`.
- Multi-machine sync (users may keep `hosts.toml` in git themselves).

## Key decisions

| Decision | Choice | Reason |
|---|---|---|
| Language / TUI | Rust + ratatui (crossterm backend) | Small single binary, fast startup |
| Fuzzy matcher | `nucleo` | Fast, high-quality ranking (used by Helix) |
| CLI parsing | `clap` | Standard |
| SSH | Exec system `ssh` | Keeps agent, `~/.ssh/config`, ProxyJump, ControlMaster, known_hosts behavior |
| Storage | `hosts.toml` (user-editable) + separate `history.json` state | Clean diffs; history churn stays out of the edited file |
| Import | Generic CSV/JSON file + exporter shell scripts | Simple, testable, no credentials stored in mori |
| Connect target | FQDN if known, else IP; per-host override | Stable across IP changes; long FQDNs are never typed |
| Key scheme | fzf-style: typing always searches; `⏎` opens action menu with connect preselected | Works in every terminal, no modifier-chord dependency |

## Files and locations

| Path | Owner | Contents |
|---|---|---|
| `~/.config/mori/config.toml` | User | Settings |
| `~/.config/mori/hosts.toml` | User + mori | Host inventory |
| `~/.config/mori/hosts.toml.bak` | mori | Backup written before each import apply |
| `~/.local/state/mori/history.json` | mori | Usage counts and timestamps |
| `~/.ssh/config.d/mori` | mori | Generated ssh_config export (read-only by convention) |

Environment overrides (used heavily by tests): `MORI_CONFIG_DIR`,
`MORI_STATE_DIR`, `MORI_SSH` (path to the ssh binary), `MORI_TMUX`
(path to the tmux binary).

## Configuration

```toml
# ~/.config/mori/config.toml
launch_mode   = "exec"             # exec | return | tmux
strip_domains = ["ipa.internal"]   # removed from FQDNs for display only
# default_user = "dulguun"         # optional; omitted = let ssh_config decide
```

All keys are optional; the values above are the defaults except
`strip_domains`, which defaults to `[]`.

## Data model

Every field is either **user-owned** or **source-owned**. Import writes only
source-owned fields. This is the central invariant of the design.

```toml
# ~/.config/mori/hosts.toml
[[host]]
id      = "01J8Z3K..."                 # internal, stable, generated (ULID)
name    = "gitlab-runner-3"            # user-owned, optional
tags    = ["project:foo", "ci"]        # user-owned
notes   = "docker, cleanup cron on sundays"  # user-owned
address = "10.10.20.31"                # user-owned, optional connect override
user    = "root"                       # user-owned, optional
port    = 2222                         # user-owned, optional

[host.src.vsphere]                     # source-owned
key    = "vm-1234"
name   = "VM-runner03"
ip     = "10.10.20.31"
fqdn   = "runner3.ipa.internal"        # from VMware Tools guest hostname
folder = "/DC1/vm/Misc"
tags   = []
missing_since = "2026-09-20T10:00:00Z" # set by import, see "Stale hosts"

[host.src.freeipa]
key  = "runner3.ipa.internal"
fqdn = "runner3.ipa.internal"
tags = ["hostgroup:ci"]

[host.src.netbox]
key  = "412"
name = "runner03"
ip   = "10.10.20.31"
tags = ["role:ci-runner"]
```

Source names are free-form labels given at import time (`--source vsphere`);
`vsphere`, `freeipa`, and `netbox` are conventions, not hard-coded.

### Derived values

- **Display name:** `name` → FQDN (with `strip_domains` removed) → any source
  `name` → IP.
- **FQDN:** first non-empty `fqdn` across sources, preferring `freeipa`.
- **IP:** first non-empty `ip` across sources, preferring `vsphere`.
- **Connect target:** `address` → FQDN → IP. A host with none of these cannot
  be connected to and is flagged in the UI.
- **Effective tags:** user `tags` ∪ all source `tags`. The UI renders source
  tags dimmed so the two kinds are distinguishable. Editing tags in mori only
  ever changes user `tags`.

### Serialization

- Written with serde + `toml`. Comments in `hosts.toml` are not preserved;
  the `notes` field is the place for free text.
- Hosts are written sorted by `id`, fields in a fixed order, so git diffs are
  minimal.
- Writes are atomic: write a temp file in the same directory, fsync, rename.

## Import

### Input format

One generic format; the source label is given on the command line.

CSV (header required):

```csv
key,name,ip,fqdn,tags,folder
vm-1234,VM-runner03,10.10.20.31,runner3.ipa.internal,role:ci-runner env:prod,/DC1/vm/Misc
```

JSON: an array of objects with the same fields.

- `key` is required and must be unique within the file.
- At least one of `name`, `ip`, `fqdn` is required.
- `tags` is space-separated in CSV, an array of strings in JSON.
- Unknown columns/fields are rejected with the row number, so typos surface.
- The file format is detected by extension (`.csv`, `.json`).

### Commands

```
mori import <file> --source <label> [--dry-run] [--yes] [--update-only]
```

1. Parse the file into source records. A file with no records is refused: an
   empty export almost always means the exporter failed, and importing it
   would mark every host from that source as missing.
2. Build a merge plan (pure function, see below).
3. Print a summary: `+87 new  ~12 updated  3 missing  1 conflict`, followed
   by per-host detail for updated, missing, and conflict entries.
4. With `--dry-run`, stop. Otherwise prompt `Apply? [y/N]` (skipped with
   `--yes`).
5. On apply: write `hosts.toml.bak`, then write the new `hosts.toml`.

`--update-only` drops the plan's new records (reported as skipped). It is for
weak sources such as NetBox: they enrich hosts that already exist (role tags)
without adding address-less hosts that only they know about.

### Matching

For each incoming record, find the existing host it belongs to, in order:

1. A host whose `src.<label>.key` equals the record key.
2. A host whose derived IP equals the record `ip`.
3. A host whose FQDN equals the record `fqdn`.
4. A host whose normalized short hostname equals the record's normalized short
   hostname. Normalization: lowercase, take the part before the first `.`.
   The record's short hostname comes from `fqdn`, else `name`.

At each step, if more than one host matches — or the matched host already has a
different `src.<label>.key` — the record is a **conflict**: reported and
skipped. mori never guesses. If no step matches, the record becomes a **new**
host with a fresh `id`.

### Merge plan

`merge(hosts, records, label) -> Plan { new, updated, unchanged, missing, conflicts }`

- **updated:** the host's `src.<label>` table is replaced entirely by the
  record. User-owned fields are never touched. Because the record carries no
  `missing_since`, a returning host is cleared automatically.
- **missing:** hosts that have `src.<label>` but whose key is absent from this
  import. Their `src.<label>.missing_since` is set to now if not already set;
  the rest of `src.<label>` is kept.
- `missing_since` is per source so that one source dropping a host (for example
  NetBox) and another still listing it (vSphere) cannot flip the flag back and
  forth on each import.
- If two records in one import match the same existing host, the second is a
  conflict.
- Importing a file only affects `src.<label>`; other sources' data is
  untouched.

### Stale hosts

- A host is **gone** when any of its sources has `missing_since` set.
- Gone hosts are shown dimmed with a `gone` marker and
  match the `is:gone` filter.
- They are never deleted automatically.
- `mori prune [--source <label>] [--yes]` lists stale hosts and deletes them
  after a `[y/N]` confirmation, writing `hosts.toml.bak` first.
  - Without `--source`: only hosts that **every** one of their sources
    dropped. A VM NetBox forgot but vSphere still lists is kept. Hosts with no
    sources (added by hand) are never pruned.
  - With `--source X`: hosts that X dropped, even if other sources still list
    them.
  - The summary mentions hosts gone from only some sources, pointing to
    `--source`.

### Exporter scripts

Shipped in the repo under `exporters/` as plain, editable POSIX sh scripts
that print the generic format (JSON) to stdout, with progress on stderr. Each
script keeps its data transform in a `jq` filter file. Both refuse to print an
empty export and exit non-zero on any upstream failure, so a broken export can
never be imported by accident. Tests run the real scripts against fake `govc`
and `curl` placed first on `PATH`.

- `exporters/vsphere.sh [inventory-path]`: `govc` + `jq`, configured through
  `GOVC_URL`, `GOVC_USERNAME`, `GOVC_PASSWORD` (prompted for on a terminal if
  unset), and `GOVC_INSECURE`. Lists VM paths with `govc find`, then reads
  each with `govc vm.info -json`, because vm.info doesn't report the folder.
  Emits the moref (`key`), VM name, the first IPv4 among the guest addresses,
  the guest hostname as `fqdn` (only if it contains a dot and isn't
  `localhost…`), the folder, and a `power:off` tag for powered-off VMs.
  Templates are skipped.
- `exporters/netbox.sh`: `curl` + `jq` against
  `/api/virtualization/virtual-machines/`, following `next` links. The token
  (`NETBOX_TOKEN`) is sent on curl's stdin (`-H @-`), never in the arguments,
  so it doesn't show in `ps`. `nbt_…` tokens are sent as `Bearer`, others as
  `Token`. Emits the id, name, primary IP (IPv4 preferred, prefix length
  removed), and the role as `role:<slug>`. Import it with `--update-only`.
- No FreeIPA exporter: vSphere guest hostnames already provide the FQDNs, and
  FreeIPA hostgroups are sparse (Doc's decision).

Typical use: `exporters/vsphere.sh > vms.json && mori import vms.json --source vsphere`.

### History seed

```
mori import-history [--file ~/.zsh_history] [--dry-run]
```

- Parses lines that invoke `ssh` and extracts the destination argument
  (skipping options and their values; stripping `user@`).
- Supports plain and zsh extended-history format (`: <epoch>:<dur>;<cmd>`).
  Plain lines without timestamps count toward `count` but do not set
  `last_used`.
- Destinations that can't be known (`$HOST`, quotes, globs) are ignored.
- Matches each destination to exactly one host by connect target, IP, FQDN,
  or any name. Failing that, it tries the FQDN's short name. A destination
  matching several hosts counts for none. Unmatched destinations are listed
  in the summary (most frequent first).
- Adds to existing history counts; `last_used` takes the maximum.

## Search

### Query syntax

A query is split on whitespace into tokens:

- `key:value` — filters hosts to those with an effective tag whose key equals
  `key` and whose value starts with `value` (case-insensitive).
  `env:pr` matches `env:prod`.
- `is:untagged` — hosts with no effective tags.
- `is:gone` — hosts where any source has `missing_since` set.
- `is:recent` — hosts used within the last 7 days.
- Any other token is a fuzzy term.

`is:` is reserved; a tag with key `is` cannot be filtered by that syntax.

All filters are ANDed. Each remaining term is matched on its own with nucleo
against every field of the host separately — display name, `name`, FQDN, IP,
`address`, all source names and folders, each effective tag, and notes — and
the term's score is its best single-field score. Every term must match some
field; the host's match score is the sum. Matching fields separately prevents a
term from matching across a field boundary ("pg" must not match
"legacy-ft**p** **g**ateway").

**Match mode:**

- **TUI:** fuzzy (characters in order, gaps allowed), because results are shown
  ranked and the user picks.
- **CLI** (`mori <query…>`, `mori list`): substring, case-insensitive. Direct
  connect requires exactly one match, and fuzzy is too loose for that: the term
  "rep" fuzzily matches "**r**ol**e**:**p**ostgres" on every Postgres host.

### Ranking

- **No terms:** sort by frecency descending, then display name.
- **With terms:** sort by `match_score + boost`, where
  `boost = min(frecency, FRECENCY_CAP) * BOOST_WEIGHT`. The cap is chosen so
  that the boost can reorder hosts with similar match quality but cannot lift a
  weak match above a strong one. Exact constants are pinned by tests: given an
  exact-name match on a never-used host and a weak subsequence match on a host
  used every day, the exact match ranks first.

## History and frecency

`history.json`:

```json
{ "01J8Z3K...": { "count": 14, "last_used": "2026-09-25T08:12:00Z" } }
```

```
frecency = count × weight(now − last_used)
  < 1 hour  → 4
  < 1 day   → 2
  < 1 week  → 0.5
  otherwise → 0.25
```

- Updated immediately before launching ssh, in every launch mode.
- Entries whose host id no longer exists are dropped on the next write.
- Last write wins across concurrent mori processes; losing an occasional count
  is acceptable.

## TUI

### Layout

```
┌ mori ──────────────────────────────────────────── 112 hosts ─┐
│ > env:prod pg█                                    3 / 112    │
├──────────────────────────────────────────────────────────────┤
│ ● pg-main-1       10.10.30.11   role:postgres env:prod foo   │
│ ● pg-replica-2    10.10.30.12   role:postgres env:prod foo   │
│ ▶ pg-analytics    10.10.30.40   role:postgres env:prod ⚠ gone│
├──────────────────────────────────────────────────────────────┤
│ pg-replica-2.ipa.internal · 10.10.30.12 · /DC1/vm/Misc       │
│ sources: vsphere freeipa netbox   last: 2h ago · 14×         │
│ notes: streaming replica of pg-main-1, backups 02:00         │
├──────────────────────────────────────────────────────────────┤
│ ⏎ actions  tab select  ? help  esc quit                      │
└──────────────────────────────────────────────────────────────┘
```

- `●` marks hosts used in the last 7 days.
- Source tags dimmed, user tags normal.
- Hosts without a connect target are marked `no address`.
- Small terminals: the detail pane is hidden below 16 rows; the tag column is
  hidden below 70 columns.
- The TUI draws on `/dev/tty`, so stdout stays free for `mori pick` output.
- The TUI opens only when stdin is a terminal. Otherwise bare `mori` prints the
  list and an ambiguous `mori <query>` prints the matches and exits 1, so
  scripts and pipes keep plain output.

### Keys — list view

| Key | Action |
|---|---|
| any printable | Edit the query |
| `↑` `↓` `^n` `^p` `^j` `^k` | Move selection |
| `tab` | Toggle multi-select on the current host |
| `⏎` | Open the action menu |
| `shift+⏎` / `ctrl+⏎` | Connect directly (only in terminals with the kitty keyboard protocol) |
| `^u` | Clear the query |
| `?` | Help overlay (only when the query is empty; otherwise `?` is typed) |
| `esc` | Quit (clears the query first if non-empty) |

### Action menu

Opened with `⏎`. Applies to the multi-selection if any, otherwise the current
host. "connect" is preselected, so `⏎ ⏎` connects.

| Key | Action |
|---|---|
| `⏎` / `c` | Connect using `launch_mode` (with a multi-selection: open each in a tmux window; unavailable outside tmux) |
| `t` | Connect in a new tmux window (only inside tmux) |
| `g` | Edit tags (single host: full tag list; multi: add/remove tags across all) |
| `n` | Edit note (single host only) |
| `r` | Rename (single host only) |
| `a` | Set address override (single host only) |
| `e` | Open `hosts.toml` in `$EDITOR`, reload on exit |
| `d` | Delete host(s) with `[y/N]` confirmation |
| `esc` | Back to the list |

### Tag editor

- Input line with autocomplete from all existing effective tags, ranked by
  usage count, to keep vocabulary consistent (`env:prod`, not also
  `env:production`).
- In multi-select mode, `+tag` adds and `-tag` removes, applied to user `tags`
  of every selected host.

## Launching

`launch` builds an argv list as a pure function, then a thin executor runs it.

- argv: `ssh [-l <user>] [-p <port>] <target>`; `-l`/`-p` only when set on the
  host or `default_user` in config.
- **exec:** restore the terminal, then replace the process (`exec`), so the
  shell returns directly to the parent terminal when ssh exits.
- **return:** restore the terminal, run ssh as a child, wait, re-enter the TUI.
- **tmux:** `tmux new-window -n <display name> -- ssh …`; mori keeps running.
  Only offered when `$TMUX` is set; outside tmux the tmux mode falls back to exec.
  Direct connect (`mori <query>` with one match) also honors tmux mode.
- **Enhanced keys:** when the TUI takes the screen it always requests the kitty
  keyboard protocol (so Shift+Enter is distinguishable) and releases it when it
  gives the screen back. It does not ask the terminal first: terminals without
  the protocol ignore the request, while asking means waiting for an answer
  some terminals never send, and crossterm's query writes to stdout when it
  cannot write `/dev/tty`, which would corrupt `mori pick` output.
- The TUI never asks the terminal for the cursor position (ratatui's
  `Terminal::clear` does); it clears with a plain escape sequence and redraws
  into a fresh `Terminal`, so terminals that don't answer queries still work.

## CLI

```
mori                           # open TUI (without a terminal on stdin: same as `mori list`)
mori <query…>                  # exactly one match → connect; else TUI prefiltered
mori -                         # reconnect to the most recently used host
mori import <file> --source <label> [--dry-run] [--yes] [--update-only]
mori import-history [--file <path>] [--dry-run]
mori prune [--source <label>] [--yes]
mori export-ssh-config [--output <path>|-]   # default ~/.ssh/config.d/mori
mori list [<query…>] [--json]  # print matches, for scripting
mori pick [<query…>]           # TUI; prints chosen ssh command instead of running it
mori init zsh [--key <key>]    # print zle widget + bindkey for .zshrc
```

## Shell keybinding

Goal: a key such as `^g` opens mori from any prompt, like fzf's `^t` / `^r`.
Typing `pg prod` then `⏎ ⏎` is equivalent to running `mori pg prod`.

- `mori init zsh` prints a zle widget and a `bindkey` line; the user adds
  `eval "$(mori init zsh)"` to `.zshrc`. The key is configurable:
  `mori init zsh --key '^g'`.
- The widget runs `mori pick [query…]`: the TUI with its input and output on
  `/dev/tty`. On connect, instead of launching ssh itself, `pick` prints the
  ssh command line to stdout and exits 0. Esc exits 1 and prints nothing.
- The widget runs `command mori pick -- ${=BUFFER} </dev/tty`. mori's input
  then comes from `/dev/tty`, which on macOS needs crossterm's `use-dev-tty`
  feature (the default kqueue backend can't poll `/dev/tty`).
- The widget places the printed command in `BUFFER` and runs `accept-line`,
  so the ssh command lands in shell history (`!!` and `^r` work on it).
- The widget passes the current command-line text as the initial query.
- Recording history (frecency) happens in `pick`, same as a direct connect.
- Keys to avoid by default: `^s` (XON/XOFF flow control) and `^h` (Backspace
  in many terminals). Default: `^g`.
- zsh only; other shells are rejected by the argument parser.

## ssh_config export

Writes one block per host that has a user-assigned `name` and a connect target:

```
# Generated by mori. Do not edit; changes are overwritten.
Host gitlab-runner-3
    HostName runner3.ipa.internal
```

`User` (the host's user, else `default_user`) and `Port` lines are included
when set. Duplicate names keep the first host and warn. `--output -` prints to
stdout instead of writing the file. The user adds
`Include ~/.ssh/config.d/mori` to their `~/.ssh/config` once; mori prints this
hint if the include line is not found. Hosts whose `name` contains whitespace
or ssh_config wildcard characters (`*`, `?`, `!`) are skipped with a warning.

## Error handling

- **Unparseable `hosts.toml` or `config.toml`:** exit with the file path, line,
  and parser message. Never overwrite a file that failed to parse.
- **Concurrent edit:** every TUI edit is a data value (`Edit`) applied to a
  fresh read of `hosts.toml`, then saved. If the file differed from what the
  TUI had loaded (someone edited it in another pane), the status line says it
  was reloaded and the change applied. An unparseable file is never
  overwritten; the status line shows the parse error.
- **Import:** a malformed input file aborts before any write, reporting the row.
  Conflicts are reported and skipped. `hosts.toml.bak` is written before apply.
- **Launch:** `ssh`/`tmux` not found, tmux mode outside `$TMUX`, or a host with
  no connect target → status-bar message; no panic.
- **History file** unreadable or corrupt → start with empty history, show a
  warning, and do not overwrite it until the next successful connect.
- The terminal is always restored on exit, including on panic (panic hook).

## Code structure

Single crate: `src/lib.rs` with modules, `src/main.rs` as a thin entry point.
Every file begins with two `ABOUTME:` comment lines.

| Module | Responsibility | I/O? |
|---|---|---|
| `model` | `Host`, `SourceRecord`, derived values, ownership rules | No |
| `store` | Load/save `hosts.toml`, atomic write | Yes |
| `edit` | `Edit` values, applying them, reload-apply-save | Split |
| `tags` | Tag input parsing and suggestions | No |
| `config` | Load `config.toml`, paths, env overrides | Yes |
| `history` | Load/save `history.json`, frecency (clock injected) | Split |
| `import::parse` | CSV/JSON → `Vec<SourceRecord>` | No (takes `&str`) |
| `import::merge` | Matching and `Plan` construction, plan application | No |
| `search` | Query parsing, filtering, nucleo matching, ranking | No |
| `launch` | argv builder (pure) and executor | Split |
| `sshconfig` | ssh_config text generation | No |
| `zsh_history` | History line parsing and destination extraction | No |
| `tui::app` | UI state machine: `(State, Event) → (State, Vec<Effect>)` | No |
| `tui::view` | ratatui rendering of `State` | No (renders to a buffer) |
| `tui::run` | Terminal setup/teardown, event loop, executes effects | Yes |
| `cli` | clap definitions and subcommand dispatch | Yes |

`tui::app` returns effects (save hosts, launch, open editor, quit) instead of
performing them, so every interaction is testable without a terminal.

## Testing

TDD throughout: a failing test precedes each piece of behavior. All three
levels are required. Test output must be clean (no warnings, no stray prints).

**Unit tests** (in-module):
- Ownership: re-import never modifies user-owned fields.
- Matching order, each conflict case, new/updated/missing/unchanged
  classification, `missing_since` set and cleared.
- CSV/JSON parsing, including missing key, duplicate key, unknown column.
- Derived values: display name, FQDN/IP preference, connect target,
  `strip_domains`.
- Query parser: tag filters, prefix matching, `is:` filters, fuzzy remainder.
- Ranking: strong-match-beats-weak-recent case; empty-query frecency order.
- Frecency weights at each boundary, with a fixed clock.
- zsh history: plain and extended format, options with values, `user@host`.
- ssh argv builder for each combination of user/port/target.
- ssh_config export, including skipped invalid names.
- TUI state transitions: typing, movement, `tab`, `⏎ ⏎` → launch effect,
  `⏎ g` → tag editor, multi-select tag add/remove, `esc` behavior.

**Integration tests** (`tests/`, using `assert_cmd` + `tempfile`):
- `MORI_CONFIG_DIR` / `MORI_STATE_DIR` point at temp dirs; `MORI_SSH` points at
  a fake ssh script that writes its argv to a file.
- import → re-import round trip for each source using sanitized fixture files;
  `--dry-run` writes nothing; `.bak` written on apply.
- `prune`, `export-ssh-config`, `list --json`, `import-history`.
- `mori <query>` with one match invokes fake ssh with the right argv; with
  multiple matches it does not.
- `mori -` reconnects to the last host.
- Exporter `jq` filters produce the expected CSV from fixture JSON. `jq` is a
  required test dependency; the test fails (not skips) if it is missing.

**End-to-end tests** (`tests/e2e_tui.rs`): the real binary runs in a
pseudo-terminal (`expectrl`), and its output is fed through a terminal emulator
(`vt100`) so assertions are about the screen as a person sees it (ratatui skips
unchanged cells, so raw output rarely contains the words contiguously).
- Type a query, press `⏎ ⏎`, assert fake ssh received the expected target.
- `mori pick` prints the command to stdout and connects nothing; Esc exits 1.
- Tag a host through the UI and assert `hosts.toml` on disk contains the tag.
- return mode comes back to the list; tmux action calls fake tmux.
- `$EDITOR` changes are reloaded.

**Screen tests** (in `tui::view`): render into ratatui's `TestBackend` and
compare screen text: exact full-screen comparisons for the main and small
layouts, targeted checks for popups.
