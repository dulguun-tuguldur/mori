# mori TUI — look and keys

Date: 2026-09-29
Status: Draft, awaiting review

## Problem

The TUI is hard to scan. The only styling is `DarkGray` text and a `REVERSED`
cursor row: names, addresses, and tags all read as one grey block, and with 89
hosts nothing stands out. Navigation is fzf-style (every letter types into the
query, `^j`/`^k`/`^n`/`^p` move the cursor), and `^j`/`^k` collide with tmux
pane switching.

ctty, the original inspiration, solves both: vim-style `j`/`k` navigation with
`/` to search, a bordered table with column headers, and a colored keybar that
shows every action at a glance.

## Scope

This is the first of three sub-projects taken from ctty:

1. **Look and keys** (this spec): colors, bordered layout, table with headers,
   modal `j`/`k` + `/` navigation, action keys in a keybar.
2. Info and peek: read-only host popups (local inventory data; remote
   uptime/load/disk/memory over ssh).
3. Exec, sftp, forward: run a command on hosts, open sftp, set up port
   forwards.

Sub-projects 2 and 3 get their own spec and plan. This spec only reserves their
keys (`i`, `v`, `x`, `o`, `f`) so they don't get taken.

## Goals

- Tags, recency, and state readable at a glance through color.
- No key that tmux users commonly bind (`^j`/`^k` and friends) is used.
- Keep the fast path: `/pg⏎⏎` filters, leaves search, and connects.
- Every action discoverable from the always-visible keybar.

## Non-goals

- Configurable colors or keys.
- RGB/truecolor. Only ANSI named colors, so the user's terminal theme and
  translucent background keep applying.
- The action menu. It is removed; every action is one key.
- Info, peek, exec, sftp, forward (sub-projects 2 and 3).
- ctty's banner logo and protocol tabs.

## Modes

The TUI starts in **list mode**, always — including `mori <query>` with several
matches and `mori pick <query>`, which open with the query already applied.

`/` enters **search mode**. The query box gains a cyan border and the cursor
moves into it. `⏎` or `Esc` returns to list mode.

Popups (tag editor, note, rename, address, delete confirmation, help) are
unchanged in behavior and keep their existing modes.

`Mode::Menu` is deleted along with `menu_actions` and `menu_key`.

## Keys

### List mode

| Key | Effect |
|---|---|
| `j`, `↓` | Cursor down |
| `k`, `↑` | Cursor up |
| `g`, `Home` | First host |
| `G`, `End` | Last host |
| `^d`, `PgDn` | Half a page down |
| `^u`, `PgUp` | Half a page up |
| `⏎` | Connect. Marked hosts open as tmux windows, as today |
| `Space`, `Tab` | Toggle mark on the current host, move down |
| `t` | Open in tmux window (only inside tmux, single host) |
| `w` | Edit tags |
| `n` | Edit note (single host) |
| `r` | Rename (single host) |
| `a` | Set address override (single host) |
| `e` | Edit hosts.toml in `$EDITOR` |
| `d` | Delete; `y` confirms, any other key cancels |
| `/` | Enter search mode |
| `?` | Help popup |
| `q` | Quit |
| `Esc` | Clear the query if there is one, otherwise quit |
| `^c` | Quit (any mode) |

Rules:

- Any other letter does nothing. Letters never type into the query in list
  mode.
- `n`, `r`, `a` with several hosts marked set the status message
  "Needs a single host" and do nothing. `t` with several marked does the same.
  `t` outside tmux sets "Not inside tmux".
- `^j`, `^k`, `^n`, `^p` are unbound in every mode.
- Shift+`⏎` and Ctrl+`⏎` are no longer special; they act like `⏎`.
- Half a page is half the number of visible table rows, at least 1. The app
  learns the row count from the last render (`App::page_rows`, set by the view
  code before each draw; default 10).

### Search mode

| Key | Effect |
|---|---|
| Printable characters, including space | Append to the query, results update live |
| `Backspace` | Delete the last character |
| `^u` | Clear the query |
| `↑`, `↓` | Move the cursor (so the result can be checked before leaving) |
| `⏎` | Back to list mode, query kept |
| `Esc` | Back to list mode, query cleared |
| `Tab`, anything else | Nothing |

Every query change resets the cursor to the top, as today.

### Reserved for later sub-projects

`i` info, `v` peek, `x` exec, `o` sftp, `f` forward. Unbound in this
sub-project and absent from the keybar until implemented.

## Layout

Top to bottom:

```
 mori                                        89 hosts · 2 marked
╭ Search (/ to focus) ──────────────────────────────────────────╮
│ > env:prod                                                    │
╰───────────────────────────────────────────────────────────────╯
╭ Hosts 4/89 ───────────────────────────────────────────────────╮
│      Name           Address        Tags                 Last  │
│ ▶  ● prod-db        192.168.2.204  env:prod role:db     18h   │
│ ✓  ● prod-nginx     192.168.2.216  role:proxy app:zeely 2d    │
│    ○ rabbitmq-prod  192.168.2.227  env:prod role:mq           │
│    ✕ PAM-JumpServer no address     power:off role:pam         │
╰───────────────────────────────────────────────────────────────╯
╭ prod-db.ipa.internal ─────────────────────────────────────────╮
│ 192.168.2.204 · /Main DC/vm · vsphere · 1× · last 18h ago     │
│ note: —                                                       │
╰───────────────────────────────────────────────────────────────╯
 [Host] ⏎ connect • t tmux • Space mark • / search • ? help • q quit
 [Edit] w tags • n note • r rename • a address • e edit hosts.toml • d delete
```

1. **Header** (1 row): `mori` bold on the left. On the right, the status
   message in yellow if one is set, otherwise `N hosts` plus `· M marked` when
   anything is marked.
2. **Search box** (3 rows, rounded border): title `Search (/ to focus)`.
   Content is `> ` then the query. An empty query in list mode shows the dim
   placeholder `Search hosts or tags…`. In search mode the terminal cursor sits
   at the end of the query.
3. **Hosts table** (remaining rows, rounded border): title `Hosts shown/total`.
   One header row, then one row per host, scrolled so the cursor stays visible.
   Columns:
   - Marker, 2 cells: `▶` on the cursor row, `✓` on marked rows (a marked
     cursor row shows `✓`).
   - State, 2 cells: `✕` gone, else `●` recent, else `○`. "Recent" keeps
     today's definition (`is_recent`).
   - Name: display name, truncated with `…`.
   - Address: `connect_target()`, or `no address`.
   - Tags: effective tags, each colored by family, space separated, truncated
     at the column edge. Hidden when the terminal is narrower than 70 columns
     (today's `TAGS_MIN_WIDTH`).
   - Last: `ago(now, last_used)` short form (`18h`, `2d`), blank if never used.
   An empty result shows `No hosts match` dim, centered in the table.
4. **Detail box** (4 rows, rounded border): title is the current host's FQDN,
   falling back to the display name. Line 1: IP · folder · sources ·
   `N×` uses · `last … ago`. Line 2: `note: ` then the note or `—`. Absent
   parts are skipped rather than shown blank. With no current host the box
   is empty.
5. **Keybar** (2 rows): the two lines above in list mode. Keys that cannot
   apply right now (for example `t` outside tmux) are left out. Other modes
   show one line of their own keys instead:
   - search: `[Search] ⏎ keep filter • Esc clear filter • ^u clear text • ↑↓ move`
   - tag editor: `[Edit] ⏎ save • Tab complete • Esc cancel`
   - other editors: `[Edit] ⏎ save • Esc cancel`
   - delete: `[Delete] y delete • any other key cancel`
   - help: `[Help] any key close`

Terminals shorter than 16 rows drop the detail box first, then the keybar's
second line, so the table always keeps at least 3 host rows.

## Colors

All styles live in `src/tui/theme.rs`, as functions or constants returning
`ratatui::style::Style`. No other TUI file constructs colors directly.

| Element | Style |
|---|---|
| Borders | `DarkGray` |
| Focused border (search box in search mode) | `Cyan` |
| Box titles, header `mori` | bold |
| Table header row | bold, `DarkGray` |
| Cursor row | bg `Blue`, fg `White`, bold |
| `✓` marker | `Yellow`, bold |
| `●` recent | `Green` |
| `○` | `DarkGray` |
| Gone row (whole row) | `DarkGray`, `✕` in `Red` |
| `no address` | `DarkGray`, italic |
| Placeholder text | `DarkGray` |
| Status message | `Yellow` |
| Keybar group label `[Host]`/`[Edit]` | `Cyan`, bold |
| Keybar keys | `Yellow`, bold |
| Keybar descriptions and `•` | `DarkGray` |

Tag colors, by `theme::tag_style(tag)`:

| Tag | Style |
|---|---|
| `env:prod` | `Red`, bold |
| `env:stg`, `env:staging` | `Yellow` |
| `env:dev`, `env:test` | `Green` |
| `env:dr` | `LightBlue` (plain `Blue` would vanish on the cursor row) |
| other `env:*` | `LightRed` |
| `role:*` | `Cyan` |
| `app:*` | `Magenta` |
| `power:off` | `DarkGray` |
| anything else | default foreground |

On the cursor row, tag and state colors are kept but the row background
applies across every cell.

## Popups

Same content and keys as today, redrawn as centered boxes with a rounded
`Cyan` border and bold title. The tag editor keeps its suggestion list, with
the first suggestion (the one `Tab` accepts) in `Yellow`. The help popup lists
the list-mode and search-mode tables from this spec and closes on any key.

## Code changes

- `src/tui/app.rs`: add `Mode::Search`; remove `Mode::Menu`,
  `menu_actions`, `menu_key`, and the `Action` enum (keys map straight to
  handlers; `run_action`'s per-action bodies become small methods such as
  `edit_tags`, `edit_note`); rewrite `list_key` for the list-mode table;
  add `search_key`; add `page_rows` and `move_cursor` variants for top,
  bottom, and half page.
- `src/tui/view.rs`: header, search box, `Table`-based hosts list with
  scrolling, detail box, keybar, restyled popups, small-terminal fallbacks.
  Remove the menu renderer.
- `src/tui/theme.rs` (new): every style above plus `tag_style`.
- `src/tui/run.rs`: set the terminal cursor position in search mode; pass
  the table height back to `App::page_rows`. No change to effects.
- `src/cli.rs`, `src/main.rs`: no change. `App::new` already starts in
  `Mode::List` with the given query applied.
- `README.md`: rewrite the TUI keys section; replace "type a couple letters
  and `⏎ ⏎`" with `/` + `⏎ ⏎`.

## Testing

TDD throughout: each behavior gets a failing test first.

- **Unit, `app.rs`**: every list-mode and search-mode key in the tables above;
  letters don't change the query in list mode; `^j`/`^k`/`^n`/`^p` change
  nothing; `/` then `⏎` keeps the query, `/` then `Esc` clears it; half page
  uses `page_rows`; single-host actions refuse with several marked; `t`
  refuses outside tmux; `Esc` clears then quits.
- **Unit, `theme.rs`**: `tag_style` for every row of the tag table.
- **Render, `view.rs`**: `ratatui::backend::TestBackend` buffers — header
  text and counts, table header row, cursor row background, `✓`/`●`/`○`/`✕`
  glyphs and colors, tag colors, search border `Cyan` only in search mode,
  placeholder only when the query is empty, `No hosts match`, keybar omits
  `t` outside tmux, detail box contents, small-terminal fallbacks.
- **E2E, `tests/e2e_tui.rs`**: rework every existing key sequence
  (`/replica\r\r` instead of `replica\r\r`; `w` instead of menu `g`); add a
  search round trip (`/`, type, `Esc`, all hosts back) and `j`/`k` movement
  followed by connect.
- Full suite, `cargo clippy --all-targets`, and `cargo fmt --check` clean.
