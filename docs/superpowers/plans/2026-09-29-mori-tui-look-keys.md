# mori TUI look and keys Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Replace the fzf-style, uncolored TUI with a ctty-style one: `j`/`k` list navigation, `/` to search, one-key actions in a colored keybar, rounded boxes, a table with headers, and tags colored by family.

**Architecture:** Evolve the existing pure state machine (`src/tui/app.rs`) and pure renderer (`src/tui/view.rs`) in place. `Mode::Menu` and the `Action` enum go away; `Mode::Search` arrives. All styles move into a new `src/tui/theme.rs`. `src/tui/run.rs` only gains one line that tells the app how many table rows are visible.

**Tech Stack:** Rust 2024, ratatui 0.30 (`Table`, `Block::bordered`, `BorderType::Rounded`, `TestBackend`), crossterm key events, vt100 + expectrl pseudo-terminal harness for end-to-end tests.

**Spec:** `docs/superpowers/specs/2026-09-29-mori-tui-look-keys-design.md`

---

## Before you start

- Work on branch `tui-look-keys` (already created; the spec is committed there).
- The working tree carries an **uncommitted, unrelated change** from an earlier session: "connect to IP before FQDN" in `src/model.rs`, `tests/cli_connect.rs`, `tests/e2e_tui.rs`, `tests/e2e_workflow.rs`, `tests/exporters.rs`. Task 2 edits `tests/e2e_tui.rs`, so its commit would sweep that change in. **Ask Doc to commit or stash it before Task 2.** Do not commit it yourself without being asked.
- `README.md` is untracked at the time of writing (see Task 6).
- `cargo test` output goes through `rtk`, which condenses it to a one-line summary such as `cargo test: 222 passed (12 suites, 9.13s)`. Failures are still printed. Use `rtk proxy cargo test …` if you need the raw output.
- Every command below runs from `/Users/dulguun/me/claude/mori`.

## File structure

| File | Responsibility | Change |
|---|---|---|
| `src/tui/theme.rs` | Every `Style` the TUI uses, plus `tag_style` | Create (Task 1) |
| `src/tui/mod.rs` | Declares the TUI modules | Add `pub mod theme;` (Task 1) |
| `src/tui/app.rs` | Key events → state changes and effects | Search mode + navigation (Task 2), direct actions, menu removed (Task 3) |
| `src/tui/view.rs` | `App` → frame; layout, table, popups | Small edits (Tasks 2, 3), full rewrite (Task 4) |
| `src/tui/run.rs` | Terminal, event loop, effects | Pass visible table rows to the app (Task 5) |
| `tests/e2e_tui.rs` | TUI in a pty | Key sequences (Tasks 2, 3), screen text (Task 4), new tests (Tasks 4, 5) |
| `tests/e2e_shell_init.rs` | zsh widget in a pty | Key sequence (Task 3), screen text (Task 4) |
| `README.md` | User docs | Keys sections (Task 6) |

---

### Task 1: Theme module

**Files:**
- Create: `src/tui/theme.rs`
- Modify: `src/tui/mod.rs`

- [ ] **Step 1: Write the failing test**

Create `src/tui/theme.rs` containing only the tests and the module comment:

```rust
// ABOUTME: Every color and text style the TUI uses, in one place.
// ABOUTME: ANSI named colors only, so the terminal's own theme and background still apply.

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::style::{Color, Modifier, Style};

    #[test]
    fn env_tags_are_colored_by_stage() {
        assert_eq!(
            tag_style("env:prod"),
            Style::new().fg(Color::Red).add_modifier(Modifier::BOLD)
        );
        assert_eq!(tag_style("env:stg"), Style::new().fg(Color::Yellow));
        assert_eq!(tag_style("env:staging"), Style::new().fg(Color::Yellow));
        assert_eq!(tag_style("env:dev"), Style::new().fg(Color::Green));
        assert_eq!(tag_style("env:test"), Style::new().fg(Color::Green));
        assert_eq!(tag_style("env:dr"), Style::new().fg(Color::LightBlue));
        assert_eq!(tag_style("env:qa"), Style::new().fg(Color::LightRed));
    }

    #[test]
    fn role_and_app_tags_are_colored_by_family() {
        assert_eq!(tag_style("role:db"), Style::new().fg(Color::Cyan));
        assert_eq!(tag_style("app:zeely"), Style::new().fg(Color::Magenta));
    }

    #[test]
    fn power_off_is_dim_and_other_tags_are_plain() {
        assert_eq!(tag_style("power:off"), DIM);
        assert_eq!(tag_style("ci"), Style::new());
        assert_eq!(tag_style("hostgroup:ci"), Style::new());
    }
}
```

In `src/tui/mod.rs`, change the first comment line and add the module:

```rust
// ABOUTME: Interactive terminal UI: pure state machine (app), rendering (view, theme), event loop (run).
// ABOUTME: Only run touches the terminal and filesystem; app and view are fully unit-testable.

pub mod app;
pub mod run;
pub mod theme;
pub mod view;
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test --lib tui::theme`
Expected: compile error `cannot find function 'tag_style' in this scope` and `cannot find value 'DIM'`.

- [ ] **Step 3: Write minimal implementation**

Insert between the ABOUTME lines and `#[cfg(test)]` in `src/tui/theme.rs`:

```rust
use ratatui::style::{Color, Modifier, Style};

pub const BORDER: Style = Style::new().fg(Color::DarkGray);
pub const BORDER_FOCUSED: Style = Style::new().fg(Color::Cyan);
pub const POPUP_BORDER: Style = Style::new().fg(Color::Cyan);
pub const TITLE: Style = Style::new().add_modifier(Modifier::BOLD);
pub const TABLE_HEADER: Style = Style::new()
    .fg(Color::DarkGray)
    .add_modifier(Modifier::BOLD);
pub const CURSOR_ROW: Style = Style::new()
    .fg(Color::White)
    .bg(Color::Blue)
    .add_modifier(Modifier::BOLD);
pub const MARKED: Style = Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD);
pub const RECENT: Style = Style::new().fg(Color::Green);
pub const DIM: Style = Style::new().fg(Color::DarkGray);
pub const GONE_ROW: Style = Style::new().fg(Color::DarkGray);
pub const GONE_MARK: Style = Style::new().fg(Color::Red);
pub const NO_ADDRESS: Style = Style::new()
    .fg(Color::DarkGray)
    .add_modifier(Modifier::ITALIC);
pub const STATUS: Style = Style::new().fg(Color::Yellow);
pub const KEYBAR_LABEL: Style = Style::new().fg(Color::Cyan).add_modifier(Modifier::BOLD);
pub const KEYBAR_KEY: Style = Style::new()
    .fg(Color::Yellow)
    .add_modifier(Modifier::BOLD);
pub const KEYBAR_TEXT: Style = Style::new().fg(Color::DarkGray);
pub const SUGGESTION_FIRST: Style = Style::new().fg(Color::Yellow);

/// Color for a tag by family: env by stage, role cyan, app magenta, power:off dim.
pub fn tag_style(tag: &str) -> Style {
    match tag {
        "env:prod" => Style::new().fg(Color::Red).add_modifier(Modifier::BOLD),
        "env:stg" | "env:staging" => Style::new().fg(Color::Yellow),
        "env:dev" | "env:test" => Style::new().fg(Color::Green),
        "env:dr" => Style::new().fg(Color::LightBlue),
        "power:off" => DIM,
        _ if tag.starts_with("env:") => Style::new().fg(Color::LightRed),
        _ if tag.starts_with("role:") => Style::new().fg(Color::Cyan),
        _ if tag.starts_with("app:") => Style::new().fg(Color::Magenta),
        _ => Style::new(),
    }
}

```

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test --lib tui::theme`
Expected: `3 passed`.

Run: `cargo fmt && cargo clippy --all-targets`
Expected: no warnings. (`pub` items in a `pub mod` of a library are never flagged as dead code.)

- [ ] **Step 5: Commit**

```bash
git add src/tui/theme.rs src/tui/mod.rs
git commit -m "feat: add TUI theme with tag colors by family"
```

---

### Task 2: Search mode and vim-style navigation

After this task list mode no longer types letters into the query; `/` opens search mode. The action menu still exists (removed in Task 3), so `⏎` still opens it.

**Files:**
- Modify: `src/tui/app.rs` (`Mode`, `App`, `App::new`, `handle_key`, `list_key`, new `search_key`, new `cursor_to_end`, tests)
- Modify: `src/tui/view.rs` (`render` match, `render_footer` match, two tests)
- Modify: `tests/e2e_tui.rs` (four key sequences)

- [ ] **Step 1: Write the failing tests**

In `src/tui/app.rs`, inside `pub(crate) mod tests`, add this helper after `type_text`:

```rust
    /// `/text⏎`: types `text` in search mode and returns to the list.
    pub(crate) fn search(app: &mut App, text: &str) {
        app.handle_key(key(KeyCode::Char('/')));
        type_text(app, text);
        app.handle_key(key(KeyCode::Enter));
    }

    /// `count` hosts named host-00, host-01, … with no history.
    fn many_hosts_app(count: usize) -> App {
        let hosts = (0..count)
            .map(|i| {
                host(
                    &i.to_string(),
                    &format!("host-{i:02}"),
                    &format!("10.0.0.{i}"),
                    &[],
                )
            })
            .collect();
        App::new(
            Inventory { hosts },
            History::default(),
            vec![],
            false,
            now(),
            "",
        )
    }
```

Delete these tests, which describe behavior that is going away: `typing_filters_fuzzily_and_resets_cursor`, `tag_filters_work_in_the_tui`, `cursor_moves_and_stays_in_range`, `ctrl_u_clears_query`, `question_mark_opens_help_only_on_empty_query`.

Replace `esc_closes_menu_then_clears_query_then_quits` with:

```rust
    #[test]
    fn esc_closes_menu() {
        let mut app = sample_app(false);
        app.handle_key(key(KeyCode::Enter));
        assert!(app.handle_key(key(KeyCode::Esc)).is_empty());
        assert_eq!(app.mode, Mode::List);
    }
```

In `enter_with_no_results_does_nothing`, change `type_text(&mut app, "zzzz");` to `search(&mut app, "zzzz");`.

Add these tests:

```rust
    #[test]
    fn letters_do_not_type_in_list_mode() {
        let mut app = sample_app(false);
        type_text(&mut app, "xyz");
        assert_eq!(app.query, "");
        assert_eq!(app.results.len(), 3);
        assert_eq!(app.mode, Mode::List);
    }

    #[test]
    fn slash_opens_search_and_typing_filters_fuzzily() {
        let mut app = sample_app(false);
        app.handle_key(key(KeyCode::Down));
        app.handle_key(key(KeyCode::Char('/')));
        assert_eq!(app.mode, Mode::Search);
        type_text(&mut app, "pgrep");
        assert_eq!(names(&app), vec!["pg-replica-2"]);
        assert_eq!(app.cursor, 0);
        app.handle_key(key(KeyCode::Backspace));
        assert_eq!(app.query, "pgre");
    }

    #[test]
    fn search_mode_types_letters_that_are_commands_in_list_mode() {
        let mut app = sample_app(false);
        app.handle_key(key(KeyCode::Char('/')));
        type_text(&mut app, "jkq/? ");
        assert_eq!(app.query, "jkq/? ");
        assert_eq!(app.mode, Mode::Search);
    }

    #[test]
    fn enter_leaves_search_keeping_the_query() {
        let mut app = sample_app(false);
        search(&mut app, "role:post");
        assert_eq!(app.mode, Mode::List);
        assert_eq!(app.query, "role:post");
        assert_eq!(names(&app), vec!["pg-main-1", "pg-replica-2"]);
    }

    #[test]
    fn esc_leaves_search_clearing_the_query() {
        let mut app = sample_app(false);
        app.handle_key(key(KeyCode::Char('/')));
        type_text(&mut app, "pg");
        assert!(app.handle_key(key(KeyCode::Esc)).is_empty());
        assert_eq!(app.mode, Mode::List);
        assert_eq!(app.query, "");
        assert_eq!(app.results.len(), 3);
    }

    #[test]
    fn search_mode_ctrl_u_clears_and_arrows_move() {
        let mut app = sample_app(false);
        app.handle_key(key(KeyCode::Char('/')));
        type_text(&mut app, "pg");
        app.handle_key(key(KeyCode::Down));
        assert_eq!(app.cursor, 1);
        app.handle_key(key(KeyCode::Up));
        assert_eq!(app.cursor, 0);
        app.handle_key(ctrl('u'));
        assert_eq!(app.query, "");
        assert_eq!(app.mode, Mode::Search);
    }

    #[test]
    fn j_k_and_arrows_move_and_stay_in_range() {
        let mut app = sample_app(false);
        app.handle_key(key(KeyCode::Char('k')));
        assert_eq!(app.cursor, 0);
        app.handle_key(key(KeyCode::Char('j')));
        app.handle_key(key(KeyCode::Down));
        app.handle_key(key(KeyCode::Char('j')));
        assert_eq!(app.cursor, 2);
        app.handle_key(key(KeyCode::Up));
        app.handle_key(key(KeyCode::Char('k')));
        assert_eq!(app.cursor, 0);
    }

    #[test]
    fn g_and_shift_g_jump_to_the_ends() {
        let mut app = sample_app(false);
        app.handle_key(KeyEvent::new(KeyCode::Char('G'), KeyModifiers::SHIFT));
        assert_eq!(app.cursor, 2);
        app.handle_key(key(KeyCode::Char('g')));
        assert_eq!(app.cursor, 0);
        app.handle_key(key(KeyCode::End));
        assert_eq!(app.cursor, 2);
        app.handle_key(key(KeyCode::Home));
        assert_eq!(app.cursor, 0);
    }

    #[test]
    fn half_page_moves_use_page_rows() {
        let mut app = many_hosts_app(10);
        app.page_rows = 4;
        app.handle_key(ctrl('d'));
        assert_eq!(app.cursor, 2);
        app.handle_key(key(KeyCode::PageDown));
        assert_eq!(app.cursor, 4);
        app.handle_key(ctrl('u'));
        assert_eq!(app.cursor, 2);
        app.handle_key(key(KeyCode::PageUp));
        assert_eq!(app.cursor, 0);
        app.page_rows = 1;
        app.handle_key(ctrl('d'));
        assert_eq!(app.cursor, 1, "half of one row still moves one");
    }

    #[test]
    fn ctrl_j_k_n_p_are_unbound() {
        let mut app = sample_app(false);
        app.handle_key(key(KeyCode::Char('j')));
        for c in ['j', 'n', 'k', 'p'] {
            assert!(app.handle_key(ctrl(c)).is_empty());
            assert_eq!(app.cursor, 1);
            assert_eq!(app.mode, Mode::List);
        }
        app.handle_key(key(KeyCode::Char('/')));
        for c in ['j', 'n', 'k', 'p'] {
            app.handle_key(ctrl(c));
        }
        assert_eq!(app.query, "");
    }

    #[test]
    fn space_marks_like_tab() {
        let mut app = sample_app(false);
        app.handle_key(key(KeyCode::Char(' ')));
        assert_eq!(app.marked, vec!["3"]);
        assert_eq!(app.cursor, 1);
    }

    #[test]
    fn q_quits_and_esc_clears_the_query_before_quitting() {
        let mut app = sample_app(false);
        search(&mut app, "pg");
        assert!(app.handle_key(key(KeyCode::Esc)).is_empty());
        assert_eq!(app.query, "");
        assert_eq!(app.handle_key(key(KeyCode::Esc)), vec![Effect::Quit]);

        let mut app = sample_app(false);
        assert_eq!(app.handle_key(key(KeyCode::Char('q'))), vec![Effect::Quit]);
    }

    #[test]
    fn question_mark_opens_help_even_with_a_query() {
        let mut app = sample_app(false);
        search(&mut app, "pg");
        app.handle_key(key(KeyCode::Char('?')));
        assert_eq!(app.mode, Mode::Help);
        app.handle_key(key(KeyCode::Char('x')));
        assert_eq!(app.mode, Mode::List);
        assert_eq!(app.query, "pg");
    }

    #[test]
    fn ctrl_c_quits_from_search_mode() {
        let mut app = sample_app(false);
        app.handle_key(key(KeyCode::Char('/')));
        assert_eq!(app.handle_key(ctrl('c')), vec![Effect::Quit]);
    }
```

In `src/tui/view.rs` tests: change the import line to
`use crate::tui::app::tests::{key, now, sample_app, search, type_text};`,
in `small_terminal_hides_detail_pane_and_tags` change `type_text(&mut app, "pg");` to `search(&mut app, "pg");`,
and in `empty_results_detail` replace the two lines `type_text(&mut app, "zzzz");` and `app.handle_key(ctrl('j'));` with `search(&mut app, "zzzz");`.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test --lib tui`
Expected: compile errors — `no variant named 'Search'` and `no field 'page_rows'`.

- [ ] **Step 3: Write minimal implementation**

In `src/tui/app.rs`, add the variant to `Mode`:

```rust
#[derive(Debug, Clone, PartialEq)]
pub enum Mode {
    List,
    /// Typing edits the query; `⏎` or `Esc` returns to the list.
    Search,
    Menu { selected: usize },
    Input { field: Field, text: String },
    ConfirmDelete,
    Help,
}
```

Add the field to `App`, after `status`:

```rust
    pub status: Option<String>,
    /// Host rows visible in the table; tui::run sets it before each key. Half-page moves use it.
    pub page_rows: usize,
```

In `App::new`, after `status: None,` add `page_rows: 10,`.

In `handle_key`, add the arm after `Mode::List => self.list_key(key),`:

```rust
            Mode::Search => self.search_key(key),
```

Replace `list_key` with:

```rust
    fn list_key(&mut self, key: KeyEvent) -> Vec<Effect> {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        let half_page = (self.page_rows / 2).max(1) as isize;
        match key.code {
            KeyCode::Enter if ctrl || shift => return self.connect(How::Default),
            KeyCode::Enter => {
                if !self.targets().is_empty() {
                    self.mode = Mode::Menu { selected: 0 };
                }
            }
            KeyCode::Esc if self.query.is_empty() => return vec![Effect::Quit],
            KeyCode::Esc => self.set_query(String::new()),
            KeyCode::Up => self.move_cursor(-1),
            KeyCode::Down => self.move_cursor(1),
            KeyCode::Home => self.cursor = 0,
            KeyCode::End => self.cursor_to_end(),
            KeyCode::PageUp => self.move_cursor(-half_page),
            KeyCode::PageDown => self.move_cursor(half_page),
            KeyCode::Tab => self.toggle_mark(),
            KeyCode::Char('u') if ctrl => self.move_cursor(-half_page),
            KeyCode::Char('d') if ctrl => self.move_cursor(half_page),
            KeyCode::Char(_) if ctrl || alt => {}
            KeyCode::Char('j') => self.move_cursor(1),
            KeyCode::Char('k') => self.move_cursor(-1),
            KeyCode::Char('g') => self.cursor = 0,
            KeyCode::Char('G') => self.cursor_to_end(),
            KeyCode::Char(' ') => self.toggle_mark(),
            KeyCode::Char('/') => self.mode = Mode::Search,
            KeyCode::Char('?') => self.mode = Mode::Help,
            KeyCode::Char('q') => return vec![Effect::Quit],
            _ => {}
        }
        Vec::new()
    }

    fn search_key(&mut self, key: KeyEvent) -> Vec<Effect> {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        match key.code {
            KeyCode::Enter => self.mode = Mode::List,
            KeyCode::Esc => {
                self.mode = Mode::List;
                self.set_query(String::new());
            }
            KeyCode::Up => self.move_cursor(-1),
            KeyCode::Down => self.move_cursor(1),
            KeyCode::Backspace => {
                let mut query = self.query.clone();
                query.pop();
                self.set_query(query);
            }
            KeyCode::Char('u') if ctrl => self.set_query(String::new()),
            KeyCode::Char(c) if !ctrl && !alt => {
                let query = format!("{}{c}", self.query);
                self.set_query(query);
            }
            _ => {}
        }
        Vec::new()
    }
```

Add after `move_cursor`:

```rust
    fn cursor_to_end(&mut self) {
        self.cursor = self.results.len().saturating_sub(1);
    }
```

Why the `Char(_) if ctrl || alt` arm sits before the letter arms: it swallows `^j`, `^k`, `^n`, `^p` (and every other control or alt letter) so none of them can reach a command. Uppercase `G` arrives as `Char('G')` with `SHIFT`, which that arm lets through.

In `src/tui/view.rs`, change the popup match in `render` from `Mode::List => {}` to:

```rust
        Mode::List | Mode::Search => {}
```

and add this arm to `render_footer` after the `(None, Mode::List)` arm:

```rust
        (None, Mode::Search) => " ⏎ done  esc clear  ^u clear".to_string(),
```

- [ ] **Step 4: Run unit tests to verify they pass**

Run: `cargo test --lib tui`
Expected: all TUI unit tests pass.

- [ ] **Step 5: Update end-to-end key sequences**

In `tests/e2e_tui.rs`, typing a query now needs `/` first and `⏎` to leave search:

- `enter_enter_connects_to_the_selected_host`: `tui.send("replica");` → `tui.send("/replica\r");`
- `tagging_in_the_tui_saves_hosts_toml`: `tui.send("runner");` → `tui.send("/runner\r");`
- `return_mode_comes_back_to_the_list`: `tui.send("legacy");` → `tui.send("/legacy\r");`
- `tmux_action_opens_a_window_and_keeps_the_tui`: `tui.send("runner");` → `tui.send("/runner\r");`

`tests/e2e_shell_init.rs` needs no change here: the words typed before `^g` are the shell's buffer, passed to `mori pick` as the query.

- [ ] **Step 6: Run the full suite**

Run: `cargo test`
Expected: all suites pass.

Run: `cargo fmt && cargo clippy --all-targets`
Expected: no warnings.

- [ ] **Step 7: Commit**

```bash
git add src/tui/app.rs src/tui/view.rs tests/e2e_tui.rs
git commit -m "feat: add TUI search mode and j/k navigation"
```

---

### Task 3: One-key actions, action menu removed

**Files:**
- Modify: `src/tui/app.rs` (remove `Action`, `Mode::Menu`, `menu_actions`, `menu_key`, `run_action`; `list_key`; new `open_in_tmux`, `edit_tags`, `edit_single`; tests)
- Modify: `src/tui/view.rs` (remove `render_menu` and menu arms; footer text; tests)
- Modify: `tests/e2e_tui.rs`, `tests/e2e_shell_init.rs`

- [ ] **Step 1: Write the failing tests**

In `src/tui/app.rs` tests, delete: `enter_enter_connects_with_default_mode`, `shift_or_ctrl_enter_connects_directly`, `menu_letter_picks_action`, `menu_arrows_then_enter`, `menu_hides_tmux_outside_tmux_and_single_host_actions_for_many`, `esc_closes_menu`, `ctrl_c_quits_from_any_mode` (covered by `ctrl_c_quits_from_search_mode`).

Remove the `app.handle_key(key(KeyCode::Enter));` line that opens the menu from each of these tests (the action letter now works straight from the list):

- `connecting_several_hosts_needs_tmux`: the first of its two `Enter` presses. It becomes:

```rust
    #[test]
    fn connecting_several_hosts_needs_tmux() {
        let mut app = sample_app(false);
        app.handle_key(key(KeyCode::Tab));
        app.handle_key(key(KeyCode::Tab));
        assert!(app.handle_key(key(KeyCode::Enter)).is_empty());
        assert_eq!(
            app.status.as_deref(),
            Some("Opening several hosts at once needs tmux")
        );
        assert_eq!(app.marked.len(), 2, "marks kept so the user can retry");
    }
```

- `connecting_several_hosts_in_tmux_opens_windows` becomes:

```rust
    #[test]
    fn connecting_several_hosts_in_tmux_opens_windows() {
        let mut app = sample_app(true);
        app.handle_key(key(KeyCode::Tab));
        app.handle_key(key(KeyCode::Tab));
        assert_eq!(
            app.handle_key(key(KeyCode::Enter)),
            connect(&["3", "1"], How::Tmux)
        );
        assert!(app.marked.is_empty());
    }
```

- `single_host_tag_editor_replaces_tags`, `multi_host_tag_editor_adds_and_removes`, `tab_completes_most_used_tag`: delete the `Enter` line and change `KeyCode::Char('g')` to `KeyCode::Char('w')`.
- `note_rename_and_address_editors`: delete both `app.handle_key(key(KeyCode::Enter));` lines (inside the loop and before `r`).
- `esc_cancels_input_without_saving`, `edit_file_action`: delete the `Enter` line.
- `delete_requires_confirmation`: delete both `Enter` lines.

Add:

```rust
    #[test]
    fn enter_connects_directly_whatever_the_modifiers() {
        let mut app = sample_app(false);
        assert_eq!(
            app.handle_key(key(KeyCode::Enter)),
            connect(&["3"], How::Default)
        );
        for modifiers in [KeyModifiers::SHIFT, KeyModifiers::CONTROL] {
            assert_eq!(
                app.handle_key(KeyEvent::new(KeyCode::Enter, modifiers)),
                connect(&["3"], How::Default)
            );
        }
        assert_eq!(app.mode, Mode::List);
    }

    #[test]
    fn t_opens_a_tmux_window_inside_tmux() {
        let mut app = sample_app(true);
        assert_eq!(
            app.handle_key(key(KeyCode::Char('t'))),
            connect(&["3"], How::Tmux)
        );
    }

    #[test]
    fn t_refuses_outside_tmux_and_for_several_hosts() {
        let mut app = sample_app(false);
        assert!(app.handle_key(key(KeyCode::Char('t'))).is_empty());
        assert_eq!(app.status.as_deref(), Some("Not inside tmux"));

        let mut app = sample_app(true);
        app.handle_key(key(KeyCode::Tab));
        app.handle_key(key(KeyCode::Tab));
        assert!(app.handle_key(key(KeyCode::Char('t'))).is_empty());
        assert_eq!(app.status.as_deref(), Some("Needs a single host"));
        assert_eq!(app.marked.len(), 2);
    }

    #[test]
    fn single_host_editors_refuse_with_several_marked() {
        let mut app = sample_app(false);
        app.handle_key(key(KeyCode::Tab));
        app.handle_key(key(KeyCode::Tab));
        for letter in ['n', 'r', 'a'] {
            assert!(app.handle_key(key(KeyCode::Char(letter))).is_empty());
            assert_eq!(app.mode, Mode::List);
            assert_eq!(app.status.as_deref(), Some("Needs a single host"));
        }
    }

    #[test]
    fn host_actions_do_nothing_without_hosts() {
        let mut app = sample_app(true);
        search(&mut app, "zzzz");
        for letter in ['t', 'w', 'n', 'r', 'a', 'd'] {
            assert!(app.handle_key(key(KeyCode::Char(letter))).is_empty());
            assert_eq!(app.mode, Mode::List);
            assert_eq!(app.status, None);
        }
    }
```

In `src/tui/view.rs` tests: delete `menu_popup_lists_actions_with_connect_selected`; in `tag_editor_shows_input_and_suggestions` replace the `Enter` + `Char('g')` pair with `app.handle_key(key(KeyCode::Char('w')));`; in `multi_host_tag_editor_explains_signs` replace the `Enter` + `Char('g')` pair with `app.handle_key(key(KeyCode::Char('w')));`; in `delete_confirmation` replace the `Enter` + `Char('d')` pair with `app.handle_key(key(KeyCode::Char('d')));`; in `main_screen` and `small_terminal_hides_detail_pane_and_tags` change the expected footer to `" ⏎ connect  / search  space mark  ? help  q quit"`.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test --lib tui`
Expected: failures — e.g. `enter_connects_directly_whatever_the_modifiers` (`⏎` still opens the menu), `t_refuses_outside_tmux_and_for_several_hosts` (status is `None`), and the editor tests (letters do nothing in list mode).

- [ ] **Step 3: Write minimal implementation**

In `src/tui/app.rs`:

Delete the `Action` enum and its `impl Action` block, the `Mode::Menu { selected: usize },` variant, `menu_actions`, `menu_key`, and `run_action`. Delete the `Mode::Menu { selected } => self.menu_key(key, selected),` arm in `handle_key`.

Add below `SUGGESTION_LIMIT`:

```rust
/// Status shown when a single-host action is used with several hosts marked.
const SINGLE_HOST_ONLY: &str = "Needs a single host";
```

Replace `list_key` with:

```rust
    fn list_key(&mut self, key: KeyEvent) -> Vec<Effect> {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        let half_page = (self.page_rows / 2).max(1) as isize;
        match key.code {
            KeyCode::Enter => return self.connect(How::Default),
            KeyCode::Esc if self.query.is_empty() => return vec![Effect::Quit],
            KeyCode::Esc => self.set_query(String::new()),
            KeyCode::Up => self.move_cursor(-1),
            KeyCode::Down => self.move_cursor(1),
            KeyCode::Home => self.cursor = 0,
            KeyCode::End => self.cursor_to_end(),
            KeyCode::PageUp => self.move_cursor(-half_page),
            KeyCode::PageDown => self.move_cursor(half_page),
            KeyCode::Tab => self.toggle_mark(),
            KeyCode::Char('u') if ctrl => self.move_cursor(-half_page),
            KeyCode::Char('d') if ctrl => self.move_cursor(half_page),
            KeyCode::Char(_) if ctrl || alt => {}
            KeyCode::Char('j') => self.move_cursor(1),
            KeyCode::Char('k') => self.move_cursor(-1),
            KeyCode::Char('g') => self.cursor = 0,
            KeyCode::Char('G') => self.cursor_to_end(),
            KeyCode::Char(' ') => self.toggle_mark(),
            KeyCode::Char('/') => self.mode = Mode::Search,
            KeyCode::Char('?') => self.mode = Mode::Help,
            KeyCode::Char('q') => return vec![Effect::Quit],
            KeyCode::Char('t') => return self.open_in_tmux(),
            KeyCode::Char('w') => self.edit_tags(),
            KeyCode::Char('n') => self.edit_single(Field::Note),
            KeyCode::Char('r') => self.edit_single(Field::Name),
            KeyCode::Char('a') => self.edit_single(Field::Address),
            KeyCode::Char('e') => return vec![Effect::OpenEditor],
            KeyCode::Char('d') => {
                if !self.targets().is_empty() {
                    self.mode = Mode::ConfirmDelete;
                }
            }
            _ => {}
        }
        Vec::new()
    }
```

Add these methods after `toggle_mark`:

```rust
    /// `t`: opens the current host in a new tmux window.
    fn open_in_tmux(&mut self) -> Vec<Effect> {
        let count = self.targets().len();
        if count == 0 {
            return Vec::new();
        }
        if !self.in_tmux {
            self.set_status("Not inside tmux");
            return Vec::new();
        }
        if count > 1 {
            self.set_status(SINGLE_HOST_ONLY);
            return Vec::new();
        }
        self.connect(How::Tmux)
    }

    /// `w`: one host edits its full tag list; several hosts take +add/-remove changes.
    fn edit_tags(&mut self) {
        let targets = self.targets();
        let text = match targets.as_slice() {
            [] => return,
            [id] => {
                let tags = self.host(id).map(|h| h.tags.join(" ")).unwrap_or_default();
                if tags.is_empty() {
                    tags
                } else {
                    format!("{tags} ")
                }
            }
            _ => String::new(),
        };
        self.mode = Mode::Input {
            field: Field::Tags,
            text,
        };
    }

    /// `n`, `r`, `a`: edits one field of a single host, starting from its current value.
    fn edit_single(&mut self, field: Field) {
        let targets = self.targets();
        let id = match targets.as_slice() {
            [] => return,
            [id] => id,
            _ => {
                self.set_status(SINGLE_HOST_ONLY);
                return;
            }
        };
        let text = self
            .host(id)
            .and_then(|h| match field {
                Field::Note => h.notes.clone(),
                Field::Name => h.name.clone(),
                Field::Address => h.address.clone(),
                Field::Tags => None,
            })
            .unwrap_or_default();
        self.mode = Mode::Input { field, text };
    }
```

In `src/tui/view.rs`:

- Delete `render_menu`.
- In `render`, delete the `Mode::Menu { selected } => render_menu(frame, area, app, *selected),` arm.
- In `render_footer`, delete the `(None, Mode::Menu { .. })` arm and change the list hint to:

```rust
        (None, Mode::List) => " ⏎ connect  / search  space mark  ? help  q quit".to_string(),
```

- [ ] **Step 4: Run unit tests to verify they pass**

Run: `cargo test --lib tui`
Expected: all pass.

Run: `grep -n "Action\|Menu" src/tui/*.rs`
Expected: no output.

- [ ] **Step 5: Update end-to-end sequences**

`⏎` now connects at once and action letters work straight from the list.

`tests/e2e_tui.rs`:

- Rename `enter_enter_connects_to_the_selected_host` to `slash_search_then_enter_connects`, and delete its `tui.wait_for("c  connect");` line and the `tui.send("\r");` after it. The test keeps `tui.send("/replica\r"); tui.wait_for("1 / 4"); tui.send("\r");`.
- `pick_prints_the_command_instead_of_connecting` and `works_when_stdin_is_opened_from_dev_tty`: delete `tui.wait_for("c  connect");` and the `tui.send("\r");` that follows it.
- `return_mode_comes_back_to_the_list`: delete `tui.wait_for("c  connect");` and the `tui.send("\r");` that follows it.
- `tagging_in_the_tui_saves_hosts_toml`: replace

```rust
    tui.send("\r");
    tui.wait_for("g  edit tags");
    tui.send("g");
```

with

```rust
    tui.send("w");
```

- `tmux_action_opens_a_window_and_keeps_the_tui`: replace

```rust
    tui.send("\r");
    tui.wait_for("t  open in tmux window");
    tui.send("t");
```

with

```rust
    tui.send("t");
```

- `editor_changes_are_reloaded`: replace

```rust
    tui.send("\r");
    tui.wait_for("e  edit hosts.toml");
    tui.send("e");
```

with

```rust
    tui.wait_for("4 hosts");
    tui.send("e");
```

(The wait makes sure the TUI is drawn before the key is sent; `4 hosts` is in the header before and after Task 4.)

- Update the second ABOUTME line if it mentions the menu. Current text: `// ABOUTME: Covers connect (exec/return/tmux), pick, tagging, $EDITOR reload, and prefiltering.` — still true, leave it.

`tests/e2e_shell_init.rs`, `keybinding_opens_mori_with_the_typed_words_and_runs_the_choice`: delete `zsh.wait_for("c  connect");` and the `zsh.send("\r");` that follows it.

- [ ] **Step 6: Run the full suite**

Run: `cargo test`
Expected: all suites pass.

Run: `grep -rn "c  connect\|edit tags\|open in tmux window\|e  edit" tests/`
Expected: no output.

Run: `cargo fmt && cargo clippy --all-targets`
Expected: no warnings.

- [ ] **Step 7: Commit**

```bash
git add src/tui/app.rs src/tui/view.rs tests/e2e_tui.rs tests/e2e_shell_init.rs
git commit -m "feat: make TUI actions single keys and drop the action menu"
```

---

### Task 4: Boxed, colored layout

Full rewrite of `src/tui/view.rs`. The old tests assert the old screen line by line, so they are replaced wholesale; the new test module is written first.

**Files:**
- Modify: `src/tui/view.rs` (entire file)
- Modify: `tests/e2e_tui.rs`, `tests/e2e_shell_init.rs` (screen text they wait for)

- [ ] **Step 1: Write the failing tests**

Replace the whole `#[cfg(test)] mod tests { … }` block at the bottom of `src/tui/view.rs` with:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::app::tests::{key, now, sample_app, search, type_text};
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::buffer::Buffer;
    use ratatui::crossterm::event::KeyCode;
    use ratatui::style::{Color, Modifier};

    const W: u16 = 80;

    fn draw(app: &App, width: u16, height: u16) -> Terminal<TestBackend> {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|frame| render(frame, app)).unwrap();
        terminal
    }

    fn lines(buffer: &Buffer) -> Vec<String> {
        let area = buffer.area;
        (0..area.height)
            .map(|y| {
                let line: String = (0..area.width).map(|x| buffer[(x, y)].symbol()).collect();
                line.trim_end().to_string()
            })
            .collect()
    }

    fn screen(app: &App, width: u16, height: u16) -> Vec<String> {
        lines(draw(app, width, height).backend().buffer())
    }

    /// Column of `text` in row `y`.
    fn find_in_row(buffer: &Buffer, y: u16, text: &str) -> Option<u16> {
        let row = &lines(buffer)[y as usize];
        row.find(text).map(|byte| row[..byte].chars().count() as u16)
    }

    /// Position of the first occurrence of `text`, scanning rows top to bottom.
    fn find(buffer: &Buffer, text: &str) -> (u16, u16) {
        (0..buffer.area.height)
            .find_map(|y| find_in_row(buffer, y, text).map(|x| (x, y)))
            .unwrap_or_else(|| panic!("{text:?} not on screen:\n{}", lines(buffer).join("\n")))
    }

    fn top(title: &str, width: u16) -> String {
        let dashes = width as usize - title.chars().count() - 4;
        format!("╭ {title} {}╮", "─".repeat(dashes))
    }

    fn bottom(width: u16) -> String {
        format!("╰{}╯", "─".repeat(width as usize - 2))
    }

    fn inside(text: &str, width: u16) -> String {
        let pad = width as usize - 4 - text.chars().count();
        format!("│ {text}{} │", " ".repeat(pad))
    }

    /// One table row at 80 columns: 76 inner cells, tags column 27 wide.
    fn table_row(
        marker: &str,
        state: &str,
        name: &str,
        address: &str,
        tags: &str,
        last: &str,
    ) -> String {
        format!("{marker} {state} {name:<22} {address:<16} {tags:<27} {last:<4}")
    }

    #[test]
    fn main_screen() {
        let app = sample_app(false);
        let tags = "role:postgres env:prod";
        let mut expected = vec![
            format!("{:<72}3 hosts", " mori"),
            top("Search (/ to focus)", W),
            inside("> Search hosts or tags…", W),
            bottom(W),
            top("Hosts 3/3", W),
            inside(&table_row(" ", " ", "Name", "Address", "Tags", "Last"), W),
            inside(&table_row("▶", "●", "runner", "10.10.20.31", "ci", "now"), W),
            inside(&table_row(" ", "○", "pg-main-1", "10.10.30.11", tags, ""), W),
            inside(&table_row(" ", "○", "pg-replica-2", "10.10.30.12", tags, ""), W),
        ];
        expected.extend(std::iter::repeat_n(inside("", W), 4));
        expected.extend([
            bottom(W),
            top("runner", W),
            inside("10.10.20.31 · vsphere · 1× · last just now", W),
            inside("note: —", W),
            bottom(W),
            " [Host] ⏎ connect • Space mark • / search • ? help • q quit".to_string(),
            " [Edit] w tags • n note • r rename • a address • e edit hosts.toml • d delete"
                .to_string(),
        ]);
        assert_eq!(screen(&app, W, 20), expected);
    }

    #[test]
    fn cursor_row_has_a_blue_background() {
        let app = sample_app(false);
        let terminal = draw(&app, W, 20);
        let buffer = terminal.backend().buffer();
        let (x, y) = find(buffer, "runner");
        assert_eq!(buffer[(x, y)].bg, Color::Blue);
        assert_eq!(buffer[(x, y)].fg, Color::White);
        assert!(buffer[(x, y)].modifier.contains(Modifier::BOLD));
        let (x, y) = find(buffer, "pg-main-1");
        assert_eq!(buffer[(x, y)].bg, Color::Reset);
    }

    #[test]
    fn tags_are_colored_by_family() {
        let app = sample_app(false);
        let terminal = draw(&app, W, 20);
        let buffer = terminal.backend().buffer();
        let (x, y) = find(buffer, "env:prod");
        assert_eq!(buffer[(x, y)].fg, Color::Red);
        let (x, y) = find(buffer, "role:postgres");
        assert_eq!(buffer[(x, y)].fg, Color::Cyan);
    }

    #[test]
    fn marks_and_recency_glyphs_are_colored() {
        let mut app = sample_app(false);
        app.handle_key(key(KeyCode::Tab));
        let terminal = draw(&app, W, 20);
        let buffer = terminal.backend().buffer();
        let rows = lines(buffer);
        assert!(rows[6].starts_with("│ ✓ ● runner"), "{}", rows[6]);
        assert!(rows[7].starts_with("│ ▶ ○ pg-main-1"), "{}", rows[7]);
        assert_eq!(buffer[(2, 6)].fg, Color::Yellow);
        assert_eq!(buffer[(4, 6)].fg, Color::Green);
        assert_eq!(buffer[(4, 8)].fg, Color::DarkGray);
        assert_eq!(rows[0], format!("{:<61}3 hosts · 1 marked", " mori"));
    }

    #[test]
    fn gone_rows_are_grey_with_a_red_cross_and_missing_addresses_say_so() {
        let mut app = sample_app(false);
        let mut inventory = app.inventory.clone();
        let pg = inventory.hosts.iter_mut().find(|h| h.id == "1").unwrap();
        let src = pg.src.get_mut("vsphere").unwrap();
        src.missing_since = Some(now());
        src.ip = None;
        app.replace_inventory(inventory);

        let terminal = draw(&app, W, 20);
        let buffer = terminal.backend().buffer();
        let (x, y) = find(buffer, "pg-main-1");
        assert_eq!(buffer[(x, y)].fg, Color::DarkGray);
        assert_eq!(buffer[(x - 2, y)].symbol(), "✕");
        assert_eq!(buffer[(x - 2, y)].fg, Color::Red);
        let tags_x = find_in_row(buffer, y, "role:postgres").unwrap();
        assert_eq!(buffer[(tags_x, y)].fg, Color::DarkGray, "no tag colors on gone rows");
        let (x, y) = find(buffer, "no address");
        assert!(buffer[(x, y)].modifier.contains(Modifier::ITALIC));
    }

    #[test]
    fn search_box_focus_placeholder_and_cursor() {
        let mut app = sample_app(false);
        let terminal = draw(&app, W, 20);
        let buffer = terminal.backend().buffer();
        assert_eq!(buffer[(0, 1)].fg, Color::DarkGray);
        assert_eq!(buffer[(4, 2)].fg, Color::DarkGray, "placeholder is dim");

        app.handle_key(key(KeyCode::Char('/')));
        assert_eq!(screen(&app, W, 20)[2], inside(">", W), "no placeholder while typing");
        type_text(&mut app, "pg");
        let mut terminal = draw(&app, W, 20);
        assert_eq!(lines(terminal.backend().buffer())[2], inside("> pg", W));
        assert_eq!(terminal.backend().buffer()[(0, 1)].fg, Color::Cyan);
        terminal.backend_mut().assert_cursor_position((6, 2));
    }

    #[test]
    fn empty_results_say_so() {
        let mut app = sample_app(false);
        search(&mut app, "zzzz");
        let text = screen(&app, W, 20).join("\n");
        assert!(text.contains("╭ Hosts 0/3 "), "{text}");
        assert!(text.contains("No hosts match"), "{text}");
    }

    #[test]
    fn table_scrolls_to_keep_the_cursor_visible() {
        let mut app = sample_app(false);
        app.handle_key(key(KeyCode::Char('G')));
        // 10 rows: header, search box, a 5-row table (2 host rows), one keybar line.
        let rows = screen(&app, 60, 10);
        assert!(rows[6].starts_with("│   ○ pg-main-1"), "{}", rows[6]);
        assert!(rows[7].starts_with("│ ▶ ○ pg-replica-2"), "{}", rows[7]);
    }

    #[test]
    fn host_rows_matches_the_table() {
        assert_eq!(host_rows(Rect::new(0, 0, 80, 20)), 7);
        assert_eq!(host_rows(Rect::new(0, 0, 80, 24)), 11);
        assert_eq!(host_rows(Rect::new(0, 0, 60, 10)), 2);
    }

    #[test]
    fn narrow_terminal_hides_tags() {
        let rows = screen(&sample_app(false), 60, 20);
        assert!(!rows[5].contains("Tags"), "{}", rows[5]);
        assert!(!rows.join("\n").contains("role:postgres"));
    }

    #[test]
    fn short_terminal_drops_detail_then_second_keybar_line() {
        let mut app = sample_app(false);
        search(&mut app, "pg");

        let rows = screen(&app, 60, 16);
        assert!(rows[10].starts_with("╭ "), "detail box at 16 rows: {}", rows[10]);
        assert_eq!(rows[13], bottom(60));

        let rows = screen(&app, 60, 15);
        assert_eq!(rows[12], bottom(60), "table ends right above the keybar");
        assert!(rows[13].starts_with(" [Host]"));
        assert!(rows[14].starts_with(" [Edit]"));

        let rows = screen(&app, 60, 12);
        assert_eq!(rows[4], top("Hosts 2/3", 60));
        assert_eq!(rows[9], bottom(60));
        assert!(rows[10].starts_with(" [Host]"));
        assert!(rows[11].starts_with(" [Edit]"));

        let rows = screen(&app, 60, 11);
        assert_eq!(rows[9], bottom(60));
        assert!(rows[10].starts_with(" [Host]"));
    }

    #[test]
    fn detail_box_shows_fqdn_facts_and_note() {
        let mut app = sample_app(false);
        let mut inventory = app.inventory.clone();
        let runner = inventory.hosts.iter_mut().find(|h| h.id == "3").unwrap();
        runner.notes = Some("backups at 02:00".into());
        let src = runner.src.get_mut("vsphere").unwrap();
        src.fqdn = Some("runner3.ipa.internal".into());
        src.folder = Some("/DC1/vm".into());
        app.replace_inventory(inventory);

        let rows = screen(&app, W, 20);
        assert_eq!(rows[14], top("runner3.ipa.internal", W));
        assert_eq!(
            rows[15],
            inside("10.10.20.31 · /DC1/vm · vsphere · 1× · last just now", W)
        );
        assert_eq!(rows[16], inside("note: backups at 02:00", W));
    }

    #[test]
    fn keybar_shows_tmux_only_inside_tmux() {
        assert_eq!(
            screen(&sample_app(true), W, 20)[18],
            " [Host] ⏎ connect • t tmux • Space mark • / search • ? help • q quit"
        );
        assert!(!screen(&sample_app(false), W, 20)[18].contains("tmux"));
    }

    #[test]
    fn keybar_colors() {
        let app = sample_app(false);
        let terminal = draw(&app, W, 20);
        let buffer = terminal.backend().buffer();
        assert_eq!(buffer[(1, 18)].fg, Color::Cyan, "[Host] label");
        assert_eq!(buffer[(8, 18)].fg, Color::Yellow, "⏎ key");
        assert_eq!(buffer[(10, 18)].fg, Color::DarkGray, "description");
    }

    #[test]
    fn keybar_follows_the_mode() {
        let mut app = sample_app(false);
        app.handle_key(key(KeyCode::Char('/')));
        let rows = screen(&app, W, 20);
        assert_eq!(
            rows[18],
            " [Search] ⏎ keep filter • Esc clear filter • ^u clear text • ↑↓ move"
        );
        assert_eq!(rows[19], "");
    }

    #[test]
    fn status_shows_in_the_header_in_yellow() {
        let mut app = sample_app(false);
        app.set_status("Saved");
        let terminal = draw(&app, W, 20);
        let buffer = terminal.backend().buffer();
        assert_eq!(lines(buffer)[0], format!("{:<74}Saved", " mori"));
        assert_eq!(buffer[(74, 0)].fg, Color::Yellow);
    }

    #[test]
    fn tag_editor_shows_input_and_highlights_the_first_suggestion() {
        let mut app = sample_app(false);
        app.handle_key(key(KeyCode::Char('w')));
        type_text(&mut app, "ro");
        let terminal = draw(&app, W, 20);
        let buffer = terminal.backend().buffer();
        let rows = lines(buffer);
        let text = rows.join("\n");
        assert!(text.contains("╭ runner ─"), "{text}");
        let (x, y) = find(buffer, "╭ runner");
        assert_eq!(buffer[(x, y)].fg, Color::Cyan, "popup border");
        let input = rows.iter().position(|r| r.contains("> ci ro█")).unwrap() as u16;
        let x = find_in_row(buffer, input + 1, "role:postgres").unwrap();
        assert_eq!(buffer[(x, input + 1)].fg, Color::Yellow);
        assert_eq!(rows[18], " [Edit] ⏎ save • Tab complete • Esc cancel");
    }

    #[test]
    fn multi_host_tag_editor_explains_signs() {
        let mut app = sample_app(false);
        app.handle_key(key(KeyCode::Tab));
        app.handle_key(key(KeyCode::Tab));
        app.handle_key(key(KeyCode::Char('w')));
        let text = screen(&app, W, 20).join("\n");
        assert!(text.contains("╭ 2 hosts ─"), "{text}");
        assert!(text.contains("tags: +add -remove"), "{text}");
    }

    #[test]
    fn delete_confirmation() {
        let mut app = sample_app(false);
        app.handle_key(key(KeyCode::Char('d')));
        let rows = screen(&app, W, 20);
        assert!(rows.join("\n").contains("Delete this host? [y/N]"));
        assert_eq!(rows[18], " [Delete] y delete • any other key cancel");
    }

    #[test]
    fn help_popup() {
        let mut app = sample_app(false);
        app.handle_key(key(KeyCode::Char('?')));
        let text = screen(&app, W, 20).join("\n");
        assert!(text.contains("╭ help ─"), "{text}");
        assert!(text.contains("is:recent   is:untagged   is:gone"), "{text}");
        assert!(text.contains("j k ↑ ↓"), "{text}");
    }

    #[test]
    fn ago_formats() {
        let t = now();
        assert_eq!(ago(t, t - Duration::seconds(30)), "just now");
        assert_eq!(ago(t, t - Duration::minutes(5)), "5m ago");
        assert_eq!(ago(t, t - Duration::hours(3)), "3h ago");
        assert_eq!(ago(t, t - Duration::days(2)), "2d ago");
    }

    #[test]
    fn ago_short_formats() {
        let t = now();
        assert_eq!(ago_short(t, t - Duration::seconds(30)), "now");
        assert_eq!(ago_short(t, t - Duration::minutes(5)), "5m");
        assert_eq!(ago_short(t, t - Duration::hours(18)), "18h");
        assert_eq!(ago_short(t, t - Duration::days(2)), "2d");
    }

    #[test]
    fn fit_pads_and_truncates() {
        assert_eq!(fit("ab", 4), "ab  ");
        assert_eq!(fit("abcdef", 4), "abc…");
    }
}
```

Why these helpers: `top`/`bottom`/`inside`/`table_row` build expected lines from the same rules the layout follows (rounded border, one column of padding, fixed column widths), so a test states *what* should be on screen without hand-counting 80 characters.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test --lib tui::view`
Expected: compile errors — `cannot find function 'host_rows'` and `cannot find function 'ago_short'`.

- [ ] **Step 3: Write the implementation**

Replace everything in `src/tui/view.rs` above `#[cfg(test)]` with:

```rust
// ABOUTME: Renders App state with ratatui: header, search box, hosts table, detail box, keybar, popups.
// ABOUTME: Pure function of state; tests render into a TestBackend and check text and styles.

use chrono::{DateTime, Duration, Utc};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Cell, Clear, Padding, Paragraph, Row, Table};

use crate::model::Host;
use crate::tui::app::{App, Field, Mode};
use crate::tui::theme;

/// Below this height the detail box is hidden.
pub const DETAIL_MIN_HEIGHT: u16 = 16;
/// Below this height the keybar shows only its first line.
pub const KEYBAR_FULL_MIN_HEIGHT: u16 = 12;
/// Below this width the tag column is hidden.
pub const TAGS_MIN_WIDTH: u16 = 70;

const NAME_WIDTH: usize = 22;
const ADDRESS_WIDTH: usize = 16;
const LAST_WIDTH: u16 = 4;

/// Screen regions, top to bottom. The detail box is absent on short terminals.
struct Sections {
    header: Rect,
    search: Rect,
    hosts: Rect,
    detail: Option<Rect>,
    keybar: Rect,
}

fn sections(area: Rect) -> Sections {
    let show_detail = area.height >= DETAIL_MIN_HEIGHT;
    let detail_height = if show_detail { 4 } else { 0 };
    let keybar_height = if area.height >= KEYBAR_FULL_MIN_HEIGHT {
        2
    } else {
        1
    };
    let [header, search, hosts, detail, keybar] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(3),
        Constraint::Fill(1),
        Constraint::Length(detail_height),
        Constraint::Length(keybar_height),
    ])
    .areas(area);
    Sections {
        header,
        search,
        hosts,
        detail: show_detail.then_some(detail),
        keybar,
    }
}

/// Host rows the table shows on a terminal of this size (borders and header row excluded).
pub fn host_rows(area: Rect) -> usize {
    sections(area).hosts.height.saturating_sub(3) as usize
}

pub fn render(frame: &mut Frame, app: &App) {
    let area = frame.area();
    let sections = sections(area);
    render_header(frame, sections.header, app);
    render_search(frame, sections.search, app);
    render_hosts(frame, sections.hosts, app, area.width >= TAGS_MIN_WIDTH);
    if let Some(detail) = sections.detail {
        render_detail(frame, detail, app);
    }
    render_keybar(frame, sections.keybar, app);

    match &app.mode {
        Mode::List | Mode::Search => {}
        Mode::Input { field, text } => render_input(frame, area, app, *field, text),
        Mode::ConfirmDelete => render_confirm(frame, area, app),
        Mode::Help => render_help(frame, area),
    }
}

/// A rounded box with a bold title and one column of padding inside each side.
fn panel(title: &str, border: Style) -> Block<'static> {
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(border)
        .padding(Padding::horizontal(1));
    if title.is_empty() {
        block
    } else {
        block.title(Span::styled(format!(" {title} "), theme::TITLE))
    }
}

fn render_header(frame: &mut Frame, area: Rect, app: &App) {
    let right = match &app.status {
        Some(status) => Span::styled(format!("{status} "), theme::STATUS),
        None => {
            let mut text = format!("{} hosts", app.inventory.hosts.len());
            if !app.marked.is_empty() {
                text.push_str(&format!(" · {} marked", app.marked.len()));
            }
            Span::raw(format!("{text} "))
        }
    };
    let left = Span::styled(" mori", theme::TITLE);
    let gap = (area.width as usize).saturating_sub(left.width() + right.width());
    let line = Line::from(vec![left, Span::raw(" ".repeat(gap)), right]);
    frame.render_widget(Paragraph::new(line), area);
}

fn render_search(frame: &mut Frame, area: Rect, app: &App) {
    let searching = app.mode == Mode::Search;
    let border = if searching {
        theme::BORDER_FOCUSED
    } else {
        theme::BORDER
    };
    let block = panel("Search (/ to focus)", border);
    let inner = block.inner(area);
    let query = if app.query.is_empty() && !searching {
        Span::styled("Search hosts or tags…", theme::DIM)
    } else {
        Span::raw(app.query.as_str())
    };
    let line = Line::from(vec![Span::raw("> "), query]);
    frame.render_widget(Paragraph::new(line).block(block), area);
    if searching {
        let x = inner.x + 2 + app.query.chars().count() as u16;
        frame.set_cursor_position((x.min(inner.right().saturating_sub(1)), inner.y));
    }
}

/// Pads or truncates to exactly `width` characters, marking truncation with '…'.
fn fit(text: &str, width: usize) -> String {
    let count = text.chars().count();
    if count <= width {
        format!("{text}{}", " ".repeat(width - count))
    } else {
        let mut cut: String = text.chars().take(width.saturating_sub(1)).collect();
        cut.push('…');
        cut
    }
}

fn is_recent(app: &App, host: &Host) -> bool {
    app.history
        .usage(&host.id)
        .and_then(|u| u.last_used)
        .is_some_and(|t| app.now - t < Duration::days(7))
}

fn render_hosts(frame: &mut Frame, area: Rect, app: &App, show_tags: bool) {
    let title = format!("Hosts {}/{}", app.results.len(), app.inventory.hosts.len());
    let block = panel(&title, theme::BORDER);
    if app.results.is_empty() {
        let empty = Line::styled("No hosts match", theme::DIM).centered();
        frame.render_widget(Paragraph::new(empty).block(block), area);
        return;
    }
    let visible = block.inner(area).height.saturating_sub(1) as usize;
    let offset = (app.cursor + 1).saturating_sub(visible.max(1));
    let rows: Vec<Row> = app
        .results
        .iter()
        .enumerate()
        .skip(offset)
        .take(visible)
        .filter_map(|(index, id)| app.host(id).map(|h| (index, h)))
        .map(|(index, host)| host_row(app, host, index == app.cursor, show_tags))
        .collect();

    let mut widths = vec![
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(NAME_WIDTH as u16),
        Constraint::Length(ADDRESS_WIDTH as u16),
    ];
    let mut header = vec!["", "", "Name", "Address"];
    if show_tags {
        widths.push(Constraint::Fill(1));
        header.push("Tags");
    }
    widths.push(Constraint::Length(LAST_WIDTH));
    header.push("Last");

    let table = Table::new(rows, widths)
        .header(Row::new(header).style(theme::TABLE_HEADER))
        .column_spacing(1)
        .block(block);
    frame.render_widget(table, area);
}

fn host_row<'a>(app: &App, host: &'a Host, selected: bool, show_tags: bool) -> Row<'a> {
    let gone = host.is_gone();
    let marker = if app.marked.contains(&host.id) {
        Span::styled("✓", theme::MARKED)
    } else if selected {
        Span::raw("▶")
    } else {
        Span::raw(" ")
    };
    let state = if gone {
        Span::styled("✕", theme::GONE_MARK)
    } else if is_recent(app, host) {
        Span::styled("●", theme::RECENT)
    } else {
        Span::styled("○", theme::DIM)
    };
    let address = match host.connect_target() {
        Some(target) => Span::raw(fit(target, ADDRESS_WIDTH)),
        None => Span::styled(fit("no address", ADDRESS_WIDTH), theme::NO_ADDRESS),
    };
    let mut cells = vec![
        Cell::from(marker),
        Cell::from(state),
        Cell::from(fit(&app.display_name(host), NAME_WIDTH)),
        Cell::from(address),
    ];
    if show_tags {
        let mut spans = Vec::new();
        for tag in host.effective_tags() {
            if !spans.is_empty() {
                spans.push(Span::raw(" "));
            }
            // Gone rows stay grey all the way across.
            let style = if gone {
                Style::new()
            } else {
                theme::tag_style(tag)
            };
            spans.push(Span::styled(tag, style));
        }
        cells.push(Cell::from(Line::from(spans)));
    }
    cells.push(Cell::from(last_used(app, host)));
    let style = if selected {
        theme::CURSOR_ROW
    } else if gone {
        theme::GONE_ROW
    } else {
        Style::new()
    };
    Row::new(cells).style(style)
}

/// Short age of the last connection ("18h"), or blank if never used.
fn last_used(app: &App, host: &Host) -> String {
    app.history
        .usage(&host.id)
        .and_then(|u| u.last_used)
        .map(|t| ago_short(app.now, t))
        .unwrap_or_default()
}

/// "now", "5m", "3h", "2d".
pub fn ago_short(now: DateTime<Utc>, then: DateTime<Utc>) -> String {
    let age = now - then;
    if age < Duration::minutes(1) {
        "now".to_string()
    } else if age < Duration::hours(1) {
        format!("{}m", age.num_minutes())
    } else if age < Duration::days(1) {
        format!("{}h", age.num_hours())
    } else {
        format!("{}d", age.num_days())
    }
}

/// "just now", "5m ago", "3h ago", "2d ago".
pub fn ago(now: DateTime<Utc>, then: DateTime<Utc>) -> String {
    match ago_short(now, then).as_str() {
        "now" => "just now".to_string(),
        short => format!("{short} ago"),
    }
}

fn render_detail(frame: &mut Frame, area: Rect, app: &App) {
    let Some(host) = app.current() else {
        frame.render_widget(panel("", theme::BORDER), area);
        return;
    };
    let title = host
        .fqdn()
        .map(String::from)
        .unwrap_or_else(|| app.display_name(host));
    let mut facts: Vec<String> = Vec::new();
    facts.extend(host.ip().map(String::from));
    facts.extend(host.src.values().find_map(|s| s.folder.clone()));
    let sources: Vec<&str> = host.src.keys().map(String::as_str).collect();
    if !sources.is_empty() {
        facts.push(sources.join(" "));
    }
    if let Some(usage) = app.history.usage(&host.id) {
        facts.push(format!("{}×", usage.count));
        facts.extend(usage.last_used.map(|t| format!("last {}", ago(app.now, t))));
    }
    let note = host.notes.as_deref().unwrap_or("—");
    let lines = vec![
        Line::from(facts.join(" · ")),
        Line::from(vec![Span::styled("note: ", theme::DIM), Span::raw(note)]),
    ];
    frame.render_widget(Paragraph::new(lines).block(panel(&title, theme::BORDER)), area);
}

/// One keybar line: a group label and its (key, description) pairs.
type KeyGroup = (&'static str, Vec<(&'static str, &'static str)>);

/// Keybar lines for the current mode. Keys that cannot apply are left out.
fn keybar(app: &App) -> Vec<KeyGroup> {
    match &app.mode {
        Mode::List => {
            let mut host = vec![("⏎", "connect")];
            if app.in_tmux {
                host.push(("t", "tmux"));
            }
            host.extend([
                ("Space", "mark"),
                ("/", "search"),
                ("?", "help"),
                ("q", "quit"),
            ]);
            let edit = vec![
                ("w", "tags"),
                ("n", "note"),
                ("r", "rename"),
                ("a", "address"),
                ("e", "edit hosts.toml"),
                ("d", "delete"),
            ];
            vec![("Host", host), ("Edit", edit)]
        }
        Mode::Search => vec![(
            "Search",
            vec![
                ("⏎", "keep filter"),
                ("Esc", "clear filter"),
                ("^u", "clear text"),
                ("↑↓", "move"),
            ],
        )],
        Mode::Input {
            field: Field::Tags, ..
        } => vec![(
            "Edit",
            vec![("⏎", "save"), ("Tab", "complete"), ("Esc", "cancel")],
        )],
        Mode::Input { .. } => vec![("Edit", vec![("⏎", "save"), ("Esc", "cancel")])],
        Mode::ConfirmDelete => vec![(
            "Delete",
            vec![("y", "delete"), ("any other key", "cancel")],
        )],
        Mode::Help => vec![("Help", vec![("any key", "close")])],
    }
}

fn keybar_line(label: &'static str, keys: &[(&'static str, &'static str)]) -> Line<'static> {
    let mut spans = vec![
        Span::raw(" "),
        Span::styled(format!("[{label}]"), theme::KEYBAR_LABEL),
    ];
    for (index, (key, description)) in keys.iter().enumerate() {
        let separator = if index == 0 { " " } else { " • " };
        spans.push(Span::styled(separator, theme::KEYBAR_TEXT));
        spans.push(Span::styled(*key, theme::KEYBAR_KEY));
        spans.push(Span::styled(format!(" {description}"), theme::KEYBAR_TEXT));
    }
    Line::from(spans)
}

fn render_keybar(frame: &mut Frame, area: Rect, app: &App) {
    let lines: Vec<Line> = keybar(app)
        .into_iter()
        .map(|(label, keys)| keybar_line(label, &keys))
        .collect();
    frame.render_widget(Paragraph::new(lines), area);
}

/// A rectangle of the given size centered in `area`, clamped to fit.
fn centered(area: Rect, width: u16, height: u16) -> Rect {
    let width = width.min(area.width);
    let height = height.min(area.height);
    Rect {
        x: area.x + (area.width - width) / 2,
        y: area.y + (area.height - height) / 2,
        width,
        height,
    }
}

fn popup(frame: &mut Frame, area: Rect, title: &str, lines: Vec<Line>, width: u16) {
    let height = lines.len() as u16 + 2;
    let rect = centered(area, width, height);
    frame.render_widget(Clear, rect);
    frame.render_widget(
        Paragraph::new(lines).block(panel(title, theme::POPUP_BORDER)),
        rect,
    );
}

fn targets_title(app: &App) -> String {
    let targets = app.targets();
    match targets.as_slice() {
        [id] => app
            .host(id)
            .map(|h| app.display_name(h))
            .unwrap_or_default(),
        many => format!("{} hosts", many.len()),
    }
}

fn render_input(frame: &mut Frame, area: Rect, app: &App, field: Field, text: &str) {
    let many = app.targets().len() > 1;
    let label = match field {
        Field::Tags if many => "tags: +add -remove",
        Field::Tags => "tags",
        Field::Note => "note",
        Field::Name => "name",
        Field::Address => "address",
    };
    let mut lines = vec![
        Line::styled(label, theme::DIM),
        Line::from(format!("> {text}█")),
    ];
    for (index, suggestion) in app.suggestions().iter().enumerate() {
        let style = if index == 0 {
            theme::SUGGESTION_FIRST
        } else {
            theme::DIM
        };
        lines.push(Line::styled(format!("  {suggestion}"), style));
    }
    popup(frame, area, &targets_title(app), lines, 50);
}

fn render_confirm(frame: &mut Frame, area: Rect, app: &App) {
    let count = app.targets().len();
    let what = if count == 1 {
        "this host".to_string()
    } else {
        format!("{count} hosts")
    };
    let lines = vec![Line::from(format!("Delete {what}? [y/N]"))];
    popup(frame, area, &targets_title(app), lines, 34);
}

/// Help popup text. Lines without leading spaces are section headings.
const HELP: &[&str] = &[
    "List",
    "  j k ↑ ↓     move            g G      first, last",
    "  ^d ^u       half page       ⏎        connect",
    "  Space Tab   mark            t        tmux window",
    "  w  tags   n  note   r  rename   a  address",
    "  e  edit hosts.toml   d  delete   q  quit",
    "  /  search   ?  help   Esc  clear filter, then quit",
    "Search",
    "  type        filter; key:value matches tags",
    "  is:recent   is:untagged   is:gone",
    "  ⏎  keep filter   Esc  clear filter   ^u  clear text",
];

fn render_help(frame: &mut Frame, area: Rect) {
    let lines: Vec<Line> = HELP
        .iter()
        .map(|line| {
            if line.starts_with(' ') {
                Line::from(*line)
            } else {
                Line::styled(*line, theme::TITLE)
            }
        })
        .collect();
    popup(frame, area, "help", lines, 60);
}

```

Why the search cursor is set here and not in `run.rs` (the spec lists `run.rs`): `Frame::set_cursor_position` is enough — on every draw ratatui shows the terminal cursor at that spot if a position was set and hides it otherwise, so the event loop needs no change and the behavior stays testable with `TestBackend::assert_cursor_position`.

Why `Constraint::Fill(1)` for the table: ratatui 0.30 lays out with `Flex::Start`, which leaves spare rows unused at the bottom. `Fill` claims them for the table while the fixed `Length` sections keep their size.

Why the table style works on the cursor row: `Row::style` paints every cell's background first; each `Span`'s own style is then patched on top, so tag colors keep their foreground while the blue background shows through.

- [ ] **Step 4: Run the view tests to verify they pass**

Run: `cargo test --lib tui`
Expected: all pass. If a layout assertion is off by a column, print the screen with `eprintln!("{}", lines(buffer).join("\n"))` inside the failing test, compare against the helper output, and fix the implementation (not the helper) unless the helper contradicts the spec's layout.

- [ ] **Step 5: Update end-to-end screen text**

The old query-line counter `N / M` is gone; the table title shows `Hosts N/M`. Hints moved into the keybar and the detail box reads differently.

`tests/e2e_tui.rs`:

- every `tui.wait_for("1 / 4")` → `tui.wait_for("Hosts 1/4")`
- `tui.wait_for("2 / 4")` → `tui.wait_for("Hosts 2/4")`
- `tui.wait_for("1 / 1")` → `tui.wait_for("Hosts 1/1")`
- `tui.wait_for("tab complete")` → `tui.wait_for("Tab complete")`
- `tui.wait_for("last: just now · 1×")` → `tui.wait_for("1× · last just now")`

`tests/e2e_shell_init.rs`:

- `zsh.wait_for("1 / 4")` → `zsh.wait_for("Hosts 1/4")`
- `zsh.wait_for("4 / 4")` → `zsh.wait_for("Hosts 4/4")`

Add to `tests/e2e_tui.rs`:

```rust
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
```

- [ ] **Step 6: Run the full suite**

Run: `cargo test`
Expected: all suites pass.

Run: `grep -rn '[0-9] / [0-9]\|tab complete\|last: ' tests/`
Expected: no output.

Run: `cargo fmt && cargo clippy --all-targets`
Expected: no warnings.

- [ ] **Step 7: Commit**

```bash
git add src/tui/view.rs tests/e2e_tui.rs tests/e2e_shell_init.rs
git commit -m "feat: redraw TUI as rounded boxes with a colored hosts table and keybar"
```

---

### Task 5: Half-page size from the real terminal

**Files:**
- Modify: `src/tui/run.rs:127-131` (event loop)
- Test: `tests/e2e_tui.rs`

`view::host_rows` is unit-tested in Task 4; this task wires it into the loop and checks movement keys end to end.

- [ ] **Step 1: Write the failing test**

Add to `tests/e2e_tui.rs`:

```rust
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
```

- [ ] **Step 2: Run the tests**

`cargo test` takes a single name filter, so run them one at a time:

Run: `cargo test --test e2e_tui j_moves_before_connecting`
Run: `cargo test --test e2e_tui ctrl_d_moves_half_a_page_before_connecting`
Expected: both PASS already. The default `page_rows` of 10 also gives a half page of 5, so with 4 hosts these tests cannot tell the default from the real value — they guard the keys end to end, and `host_rows_matches_the_table` guards the arithmetic. Say so in the task report rather than inventing a test that needs 12+ hosts in the fixtures.

- [ ] **Step 3: Wire `host_rows` into the loop**

In `src/tui/run.rs`, add `use ratatui::layout::Rect;` after `use ratatui::backend::CrosstermBackend;`, and change the start of the loop in `run` to:

```rust
    loop {
        let size = screen.terminal.size()?;
        app.page_rows = view::host_rows(Rect::new(0, 0, size.width, size.height));
        screen.terminal.draw(|frame| view::render(frame, &app))?;
```

- [ ] **Step 4: Run the full suite**

Run: `cargo test`
Expected: all suites pass.

Run: `cargo fmt && cargo clippy --all-targets`
Expected: no warnings.

- [ ] **Step 5: Commit**

```bash
git add src/tui/run.rs tests/e2e_tui.rs
git commit -m "feat: size TUI half-page moves from the visible table"
```

---

### Task 6: README keys sections

**Files:**
- Modify: `README.md`

- [ ] **Step 1: Check whether README.md is tracked**

Run: `git ls-files README.md`
If the output is empty, README.md is not in git. **Ask Doc whether to add it** before Step 4. Make the edits either way.

- [ ] **Step 2: Rewrite the quick-start paragraph**

Replace

```markdown
Typing a couple letters of a name, role, project, or IP and pressing `⏎ ⏎` connects —
`⏎` opens an action menu with connect preselected.
```

with

```markdown
Press `/`, type a couple letters of a name, role, project, or IP, then `⏎ ⏎`: the first
`⏎` leaves search with the filter kept, the second connects. `j`/`k` move, and every
action is one key, listed in the keybar at the bottom.
```

In the "Shell keybinding" section replace

```markdown
mori from any prompt, fzf-style. Typing `pg prod` then `⏎ ⏎` is equivalent to running
`mori pg prod`, and the resulting `ssh` command lands in your shell history.
```

with

```markdown
mori from any prompt, fzf-style. Typing `pg prod` then `^g` `⏎` is equivalent to running
`mori pg prod`, and the resulting `ssh` command lands in your shell history.
```

- [ ] **Step 3: Replace the keys tables**

Replace everything from `## Keys — list view` up to (not including) `## Search syntax` with:

```markdown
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
| `w` | Edit tags (`+add -remove` when several hosts are marked) |
| `n` | Edit note (single host) |
| `r` | Rename (single host) |
| `a` | Set address override (single host) |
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

```

- [ ] **Step 4: Commit (only if README.md is tracked or Doc said to add it)**

```bash
git add README.md
git commit -m "docs: describe TUI list and search mode keys"
```

---

### Task 7: Final verification and a look in a real terminal

**Files:** none changed unless something fails.

- [ ] **Step 1: Full checks**

Run: `cargo test`
Expected: every suite passes, no warnings in the output.

Run: `cargo clippy --all-targets && cargo fmt --check`
Expected: no warnings, no diff.

- [ ] **Step 2: Spec coverage check**

Run: `grep -rn "KeyCode::Char('i')\|KeyCode::Char('v')\|KeyCode::Char('x')\|KeyCode::Char('o')\|KeyCode::Char('f')" src/tui/app.rs`
Expected: no output — the keys reserved for sub-projects 2 and 3 stay unbound.

- [ ] **Step 3: Human check**

Ask Doc to run `cargo run` in their usual terminal (translucent background, inside tmux) and confirm:

- tags are colored, cursor row is a blue bar, `✓`/`●`/`○`/`✕` read clearly
- `^j`/`^k` switch tmux panes instead of moving the cursor
- `/pg⏎⏎` connects
- `t` shows in the keybar inside tmux

Record anything they flag as follow-up work; do not fix unrelated issues in this branch.
