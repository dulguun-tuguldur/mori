// ABOUTME: TUI state machine: key events in, state changes and effects out.
// ABOUTME: Effects (connect, save, open editor, quit) are performed by tui::run, not here.

use chrono::{DateTime, Utc};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::edit::Edit;
use crate::history::History;
use crate::model::Host;
use crate::search::{parse_query, search};
use crate::store::Inventory;
use crate::tags;

/// How many tag suggestions the tag editor shows.
pub const SUGGESTION_LIMIT: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum How {
    /// Use the configured launch_mode.
    Default,
    /// Open in a new tmux window.
    Tmux,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    Connect { ids: Vec<String>, how: How },
    Save(Edit),
    OpenEditor,
    Quit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Connect,
    Tmux,
    Tag,
    Note,
    Rename,
    Address,
    EditFile,
    Delete,
}

impl Action {
    pub fn key(self) -> char {
        match self {
            Action::Connect => 'c',
            Action::Tmux => 't',
            Action::Tag => 'g',
            Action::Note => 'n',
            Action::Rename => 'r',
            Action::Address => 'a',
            Action::EditFile => 'e',
            Action::Delete => 'd',
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Action::Connect => "connect",
            Action::Tmux => "open in tmux window",
            Action::Tag => "edit tags",
            Action::Note => "edit note",
            Action::Rename => "rename",
            Action::Address => "set address",
            Action::EditFile => "edit hosts.toml",
            Action::Delete => "delete",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Tags,
    Note,
    Name,
    Address,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Mode {
    List,
    Menu { selected: usize },
    Input { field: Field, text: String },
    ConfirmDelete,
    Help,
}

pub struct App {
    pub inventory: Inventory,
    pub history: History,
    pub strip_domains: Vec<String>,
    pub in_tmux: bool,
    pub now: DateTime<Utc>,
    pub query: String,
    /// Ids of hosts matching the query, best first.
    pub results: Vec<String>,
    /// Index into `results`.
    pub cursor: usize,
    /// Multi-selected host ids, in the order they were marked.
    pub marked: Vec<String>,
    pub mode: Mode,
    pub status: Option<String>,
}

impl App {
    pub fn new(
        inventory: Inventory,
        history: History,
        strip_domains: Vec<String>,
        in_tmux: bool,
        now: DateTime<Utc>,
        query: &str,
    ) -> App {
        let mut app = App {
            inventory,
            history,
            strip_domains,
            in_tmux,
            now,
            query: query.to_string(),
            results: Vec::new(),
            cursor: 0,
            marked: Vec::new(),
            mode: Mode::List,
            status: None,
        };
        app.refresh();
        app
    }

    pub fn host(&self, id: &str) -> Option<&Host> {
        self.inventory.hosts.iter().find(|h| h.id == id)
    }

    pub fn current(&self) -> Option<&Host> {
        self.results.get(self.cursor).and_then(|id| self.host(id))
    }

    /// Hosts an action applies to: the marked ones, or else the one under the cursor.
    pub fn targets(&self) -> Vec<String> {
        if !self.marked.is_empty() {
            return self.marked.clone();
        }
        self.current()
            .map(|h| vec![h.id.clone()])
            .unwrap_or_default()
    }

    pub fn display_name(&self, host: &Host) -> String {
        host.display_name(&self.strip_domains)
    }

    pub fn set_status(&mut self, message: impl Into<String>) {
        self.status = Some(message.into());
    }

    pub fn replace_inventory(&mut self, inventory: Inventory) {
        self.inventory = inventory;
        self.refresh();
    }

    /// Re-runs the search, keeping the cursor in range and dropping marks on deleted hosts.
    pub fn refresh(&mut self) {
        let query = parse_query(&self.query);
        self.results = search(
            &self.inventory.hosts,
            &self.history,
            &query,
            &self.strip_domains,
            self.now,
        )
        .into_iter()
        .map(|h| h.id.clone())
        .collect();
        self.cursor = self.cursor.min(self.results.len().saturating_sub(1));
        let hosts = &self.inventory.hosts;
        self.marked.retain(|id| hosts.iter().any(|h| &h.id == id));
    }

    /// Actions offered in the menu for the current targets.
    pub fn menu_actions(&self) -> Vec<Action> {
        let single = self.targets().len() == 1;
        let mut actions = vec![Action::Connect];
        if self.in_tmux && single {
            actions.push(Action::Tmux);
        }
        actions.push(Action::Tag);
        if single {
            actions.extend([Action::Note, Action::Rename, Action::Address]);
        }
        actions.extend([Action::EditFile, Action::Delete]);
        actions
    }

    /// Tag suggestions for the tag editor; empty in every other mode.
    pub fn suggestions(&self) -> Vec<String> {
        match &self.mode {
            Mode::Input {
                field: Field::Tags,
                text,
            } => tags::suggest(
                &self.inventory.hosts,
                tags::current_token(text),
                SUGGESTION_LIMIT,
            ),
            _ => Vec::new(),
        }
    }

    pub fn handle_key(&mut self, key: KeyEvent) -> Vec<Effect> {
        self.status = None;
        if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
            return vec![Effect::Quit];
        }
        match self.mode.clone() {
            Mode::List => self.list_key(key),
            Mode::Menu { selected } => self.menu_key(key, selected),
            Mode::Input { field, text } => self.input_key(key, field, text),
            Mode::ConfirmDelete => self.confirm_key(key),
            Mode::Help => {
                self.mode = Mode::List;
                Vec::new()
            }
        }
    }

    fn list_key(&mut self, key: KeyEvent) -> Vec<Effect> {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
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
            KeyCode::Char('p' | 'k') if ctrl => self.move_cursor(-1),
            KeyCode::Char('n' | 'j') if ctrl => self.move_cursor(1),
            KeyCode::Char('u') if ctrl => self.set_query(String::new()),
            KeyCode::Tab => self.toggle_mark(),
            KeyCode::Backspace => {
                let mut query = self.query.clone();
                query.pop();
                self.set_query(query);
            }
            KeyCode::Char('?') if self.query.is_empty() => self.mode = Mode::Help,
            KeyCode::Char(c) if !ctrl && !key.modifiers.contains(KeyModifiers::ALT) => {
                let query = format!("{}{c}", self.query);
                self.set_query(query);
            }
            _ => {}
        }
        Vec::new()
    }

    fn set_query(&mut self, query: String) {
        self.query = query;
        self.cursor = 0;
        self.refresh();
    }

    fn move_cursor(&mut self, delta: isize) {
        let last = self.results.len().saturating_sub(1);
        self.cursor = self.cursor.saturating_add_signed(delta).min(last);
    }

    fn toggle_mark(&mut self) {
        let Some(id) = self.current().map(|h| h.id.clone()) else {
            return;
        };
        if let Some(pos) = self.marked.iter().position(|m| *m == id) {
            self.marked.remove(pos);
        } else {
            self.marked.push(id);
        }
        self.move_cursor(1);
    }

    fn menu_key(&mut self, key: KeyEvent, selected: usize) -> Vec<Effect> {
        let actions = self.menu_actions();
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let last = actions.len() - 1;
        match key.code {
            KeyCode::Esc => self.mode = Mode::List,
            KeyCode::Up => {
                self.mode = Mode::Menu {
                    selected: selected.saturating_sub(1),
                }
            }
            KeyCode::Down => {
                self.mode = Mode::Menu {
                    selected: (selected + 1).min(last),
                }
            }
            KeyCode::Char('p' | 'k') if ctrl => {
                self.mode = Mode::Menu {
                    selected: selected.saturating_sub(1),
                }
            }
            KeyCode::Char('n' | 'j') if ctrl => {
                self.mode = Mode::Menu {
                    selected: (selected + 1).min(last),
                }
            }
            KeyCode::Enter => return self.run_action(actions[selected]),
            KeyCode::Char(c) => {
                if let Some(action) = actions.iter().find(|a| a.key() == c) {
                    return self.run_action(*action);
                }
            }
            _ => {}
        }
        Vec::new()
    }

    fn run_action(&mut self, action: Action) -> Vec<Effect> {
        self.mode = Mode::List;
        let targets = self.targets();
        let single = targets.len() == 1;
        let current = |app: &App, get: fn(&Host) -> Option<String>| -> String {
            app.host(&targets[0]).and_then(get).unwrap_or_default()
        };
        match action {
            Action::Connect => return self.connect(How::Default),
            Action::Tmux => return self.connect(How::Tmux),
            Action::Tag => {
                let text = if single {
                    let tags = current(self, |h| Some(h.tags.join(" ")));
                    if tags.is_empty() {
                        tags
                    } else {
                        format!("{tags} ")
                    }
                } else {
                    String::new()
                };
                self.mode = Mode::Input {
                    field: Field::Tags,
                    text,
                };
            }
            Action::Note => {
                self.mode = Mode::Input {
                    field: Field::Note,
                    text: current(self, |h| h.notes.clone()),
                }
            }
            Action::Rename => {
                self.mode = Mode::Input {
                    field: Field::Name,
                    text: current(self, |h| h.name.clone()),
                }
            }
            Action::Address => {
                self.mode = Mode::Input {
                    field: Field::Address,
                    text: current(self, |h| h.address.clone()),
                }
            }
            Action::EditFile => return vec![Effect::OpenEditor],
            Action::Delete => self.mode = Mode::ConfirmDelete,
        }
        Vec::new()
    }

    fn connect(&mut self, how: How) -> Vec<Effect> {
        let ids = self.targets();
        if ids.is_empty() {
            return Vec::new();
        }
        if ids.len() > 1 && !self.in_tmux {
            self.set_status("Opening several hosts at once needs tmux");
            return Vec::new();
        }
        let how = if ids.len() > 1 { How::Tmux } else { how };
        self.marked.clear();
        vec![Effect::Connect { ids, how }]
    }

    fn input_key(&mut self, key: KeyEvent, field: Field, mut text: String) -> Vec<Effect> {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Esc => {
                self.mode = Mode::List;
                return Vec::new();
            }
            KeyCode::Enter => {
                self.mode = Mode::List;
                let edit = self.build_edit(field, &text);
                self.marked.clear();
                return vec![Effect::Save(edit)];
            }
            KeyCode::Tab if field == Field::Tags => {
                if let Some(first) = self.suggestions().first() {
                    text = tags::complete(&text, first);
                }
            }
            KeyCode::Backspace => {
                text.pop();
            }
            KeyCode::Char('u') if ctrl => text.clear(),
            KeyCode::Char(c) if !ctrl => text.push(c),
            _ => {}
        }
        self.mode = Mode::Input { field, text };
        Vec::new()
    }

    fn build_edit(&self, field: Field, text: &str) -> Edit {
        let ids = self.targets();
        let id = ids[0].clone();
        let value = Some(text.trim().to_string()).filter(|v| !v.is_empty());
        match field {
            Field::Tags if ids.len() == 1 => Edit::SetTags {
                id,
                tags: tags::parse_list(text),
            },
            Field::Tags => {
                let (add, remove) = tags::parse_change(text);
                Edit::ChangeTags { ids, add, remove }
            }
            Field::Note => Edit::SetNote { id, note: value },
            Field::Name => Edit::Rename { id, name: value },
            Field::Address => Edit::SetAddress { id, address: value },
        }
    }

    fn confirm_key(&mut self, key: KeyEvent) -> Vec<Effect> {
        self.mode = Mode::List;
        if key.code == KeyCode::Char('y') {
            let ids = self.targets();
            self.marked.clear();
            return vec![Effect::Save(Edit::Delete { ids })];
        }
        self.set_status("Delete cancelled");
        Vec::new()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::model::SourceData;
    use std::collections::BTreeMap;

    pub(crate) fn now() -> DateTime<Utc> {
        "2026-09-25T12:00:00Z".parse().unwrap()
    }

    pub(crate) fn host(id: &str, name: &str, ip: &str, tags: &[&str]) -> Host {
        Host {
            id: id.into(),
            name: Some(name.into()),
            tags: tags.iter().map(|t| t.to_string()).collect(),
            src: BTreeMap::from([(
                "vsphere".to_string(),
                SourceData {
                    key: format!("vm-{id}"),
                    ip: Some(ip.into()),
                    ..SourceData::default()
                },
            )]),
            ..Host::default()
        }
    }

    /// Three hosts; "runner" was used recently so it ranks first on an empty query.
    pub(crate) fn sample_app(in_tmux: bool) -> App {
        let inventory = Inventory {
            hosts: vec![
                host(
                    "1",
                    "pg-main-1",
                    "10.10.30.11",
                    &["role:postgres", "env:prod"],
                ),
                host(
                    "2",
                    "pg-replica-2",
                    "10.10.30.12",
                    &["role:postgres", "env:prod"],
                ),
                host("3", "runner", "10.10.20.31", &["ci"]),
            ],
        };
        let mut history = History::default();
        history.record("3", now());
        App::new(inventory, history, vec![], in_tmux, now(), "")
    }

    pub(crate) fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    pub(crate) fn ctrl(c: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL)
    }

    pub(crate) fn type_text(app: &mut App, text: &str) {
        for c in text.chars() {
            app.handle_key(key(KeyCode::Char(c)));
        }
    }

    fn names(app: &App) -> Vec<String> {
        app.results
            .iter()
            .map(|id| app.display_name(app.host(id).unwrap()))
            .collect()
    }

    fn connect(ids: &[&str], how: How) -> Vec<Effect> {
        vec![Effect::Connect {
            ids: ids.iter().map(|s| s.to_string()).collect(),
            how,
        }]
    }

    #[test]
    fn starts_with_all_hosts_ranked_by_frecency() {
        let app = sample_app(false);
        assert_eq!(names(&app), vec!["runner", "pg-main-1", "pg-replica-2"]);
        assert_eq!(app.cursor, 0);
        assert_eq!(app.mode, Mode::List);
    }

    #[test]
    fn initial_query_filters() {
        let app = App::new(
            sample_app(false).inventory,
            History::default(),
            vec![],
            false,
            now(),
            "rep",
        );
        assert_eq!(names(&app)[0], "pg-replica-2");
    }

    #[test]
    fn typing_filters_fuzzily_and_resets_cursor() {
        let mut app = sample_app(false);
        app.handle_key(key(KeyCode::Down));
        type_text(&mut app, "pgrep");
        assert_eq!(names(&app), vec!["pg-replica-2"]);
        assert_eq!(app.cursor, 0);
        app.handle_key(key(KeyCode::Backspace));
        assert_eq!(app.query, "pgre");
    }

    #[test]
    fn tag_filters_work_in_the_tui() {
        let mut app = sample_app(false);
        type_text(&mut app, "role:post");
        assert_eq!(names(&app), vec!["pg-main-1", "pg-replica-2"]);
    }

    #[test]
    fn cursor_moves_and_stays_in_range() {
        let mut app = sample_app(false);
        app.handle_key(key(KeyCode::Up));
        assert_eq!(app.cursor, 0);
        app.handle_key(ctrl('n'));
        app.handle_key(ctrl('j'));
        app.handle_key(key(KeyCode::Down));
        assert_eq!(app.cursor, 2);
        app.handle_key(ctrl('p'));
        app.handle_key(ctrl('k'));
        assert_eq!(app.cursor, 0);
    }

    #[test]
    fn enter_enter_connects_with_default_mode() {
        let mut app = sample_app(false);
        assert!(app.handle_key(key(KeyCode::Enter)).is_empty());
        assert_eq!(app.mode, Mode::Menu { selected: 0 });
        assert_eq!(
            app.handle_key(key(KeyCode::Enter)),
            connect(&["3"], How::Default)
        );
        assert_eq!(app.mode, Mode::List);
    }

    #[test]
    fn shift_or_ctrl_enter_connects_directly() {
        let mut app = sample_app(false);
        let shift_enter = KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT);
        assert_eq!(app.handle_key(shift_enter), connect(&["3"], How::Default));
        let ctrl_enter = KeyEvent::new(KeyCode::Enter, KeyModifiers::CONTROL);
        assert_eq!(app.handle_key(ctrl_enter), connect(&["3"], How::Default));
    }

    #[test]
    fn enter_with_no_results_does_nothing() {
        let mut app = sample_app(false);
        type_text(&mut app, "zzzz");
        assert!(app.handle_key(key(KeyCode::Enter)).is_empty());
        assert_eq!(app.mode, Mode::List);
    }

    #[test]
    fn menu_letter_picks_action() {
        let mut app = sample_app(true);
        app.handle_key(key(KeyCode::Enter));
        assert_eq!(
            app.handle_key(key(KeyCode::Char('t'))),
            connect(&["3"], How::Tmux)
        );
    }

    #[test]
    fn menu_arrows_then_enter() {
        let mut app = sample_app(false);
        app.handle_key(key(KeyCode::Enter));
        app.handle_key(key(KeyCode::Down));
        assert_eq!(app.mode, Mode::Menu { selected: 1 });
        app.handle_key(key(KeyCode::Enter));
        assert_eq!(
            app.mode,
            Mode::Input {
                field: Field::Tags,
                text: "ci ".into()
            }
        );
    }

    #[test]
    fn menu_hides_tmux_outside_tmux_and_single_host_actions_for_many() {
        let mut app = sample_app(false);
        assert_eq!(
            app.menu_actions(),
            vec![
                Action::Connect,
                Action::Tag,
                Action::Note,
                Action::Rename,
                Action::Address,
                Action::EditFile,
                Action::Delete
            ]
        );
        app.handle_key(key(KeyCode::Tab));
        app.handle_key(key(KeyCode::Tab));
        assert_eq!(
            app.menu_actions(),
            vec![
                Action::Connect,
                Action::Tag,
                Action::EditFile,
                Action::Delete
            ]
        );
    }

    #[test]
    fn esc_closes_menu_then_clears_query_then_quits() {
        let mut app = sample_app(false);
        type_text(&mut app, "pg");
        app.handle_key(key(KeyCode::Enter));
        assert!(app.handle_key(key(KeyCode::Esc)).is_empty());
        assert_eq!(app.mode, Mode::List);
        assert!(app.handle_key(key(KeyCode::Esc)).is_empty());
        assert_eq!(app.query, "");
        assert_eq!(app.handle_key(key(KeyCode::Esc)), vec![Effect::Quit]);
    }

    #[test]
    fn ctrl_c_quits_from_any_mode() {
        let mut app = sample_app(false);
        app.handle_key(key(KeyCode::Enter));
        assert_eq!(app.handle_key(ctrl('c')), vec![Effect::Quit]);
    }

    #[test]
    fn ctrl_u_clears_query() {
        let mut app = sample_app(false);
        type_text(&mut app, "pg");
        app.handle_key(ctrl('u'));
        assert_eq!(app.query, "");
        assert_eq!(app.results.len(), 3);
    }

    #[test]
    fn question_mark_opens_help_only_on_empty_query() {
        let mut app = sample_app(false);
        type_text(&mut app, "pg?");
        assert_eq!(app.query, "pg?");
        app.handle_key(ctrl('u'));
        app.handle_key(key(KeyCode::Char('?')));
        assert_eq!(app.mode, Mode::Help);
        app.handle_key(key(KeyCode::Char('x')));
        assert_eq!(app.mode, Mode::List);
        assert_eq!(app.query, "");
    }

    #[test]
    fn tab_marks_and_moves_down() {
        let mut app = sample_app(false);
        app.handle_key(key(KeyCode::Tab));
        assert_eq!(app.marked, vec!["3"]);
        assert_eq!(app.cursor, 1);
        app.handle_key(key(KeyCode::Up));
        app.handle_key(key(KeyCode::Tab));
        assert!(app.marked.is_empty(), "tab again unmarks");
    }

    #[test]
    fn connecting_several_hosts_needs_tmux() {
        let mut app = sample_app(false);
        app.handle_key(key(KeyCode::Tab));
        app.handle_key(key(KeyCode::Tab));
        app.handle_key(key(KeyCode::Enter));
        assert!(app.handle_key(key(KeyCode::Enter)).is_empty());
        assert_eq!(
            app.status.as_deref(),
            Some("Opening several hosts at once needs tmux")
        );
        assert_eq!(app.marked.len(), 2, "marks kept so the user can retry");
    }

    #[test]
    fn connecting_several_hosts_in_tmux_opens_windows() {
        let mut app = sample_app(true);
        app.handle_key(key(KeyCode::Tab));
        app.handle_key(key(KeyCode::Tab));
        app.handle_key(key(KeyCode::Enter));
        assert_eq!(
            app.handle_key(key(KeyCode::Enter)),
            connect(&["3", "1"], How::Tmux)
        );
        assert!(app.marked.is_empty());
    }

    #[test]
    fn single_host_tag_editor_replaces_tags() {
        let mut app = sample_app(false);
        app.handle_key(key(KeyCode::Enter));
        app.handle_key(key(KeyCode::Char('g')));
        type_text(&mut app, "project:foo");
        assert_eq!(
            app.handle_key(key(KeyCode::Enter)),
            vec![Effect::Save(Edit::SetTags {
                id: "3".into(),
                tags: vec!["ci".into(), "project:foo".into()],
            })]
        );
        assert_eq!(app.mode, Mode::List);
    }

    #[test]
    fn multi_host_tag_editor_adds_and_removes() {
        let mut app = sample_app(false);
        app.handle_key(key(KeyCode::Tab));
        app.handle_key(key(KeyCode::Tab));
        app.handle_key(key(KeyCode::Enter));
        app.handle_key(key(KeyCode::Char('g')));
        assert_eq!(
            app.mode,
            Mode::Input {
                field: Field::Tags,
                text: String::new()
            }
        );
        type_text(&mut app, "+env:prod -ci");
        assert_eq!(
            app.handle_key(key(KeyCode::Enter)),
            vec![Effect::Save(Edit::ChangeTags {
                ids: vec!["3".into(), "1".into()],
                add: vec!["env:prod".into()],
                remove: vec!["ci".into()],
            })]
        );
        assert!(app.marked.is_empty());
    }

    #[test]
    fn tab_completes_most_used_tag() {
        let mut app = sample_app(false);
        app.handle_key(key(KeyCode::Enter));
        app.handle_key(key(KeyCode::Char('g')));
        type_text(&mut app, "ro");
        assert_eq!(app.suggestions(), vec!["role:postgres"]);
        app.handle_key(key(KeyCode::Tab));
        assert_eq!(
            app.mode,
            Mode::Input {
                field: Field::Tags,
                text: "ci role:postgres ".into()
            }
        );
    }

    #[test]
    fn note_rename_and_address_editors() {
        let mut app = sample_app(false);
        for (letter, text, expected) in [
            (
                'n',
                "backups at 02:00",
                Edit::SetNote {
                    id: "3".into(),
                    note: Some("backups at 02:00".into()),
                },
            ),
            (
                'a',
                "192.168.1.5",
                Edit::SetAddress {
                    id: "3".into(),
                    address: Some("192.168.1.5".into()),
                },
            ),
        ] {
            app.handle_key(key(KeyCode::Enter));
            app.handle_key(key(KeyCode::Char(letter)));
            type_text(&mut app, text);
            assert_eq!(
                app.handle_key(key(KeyCode::Enter)),
                vec![Effect::Save(expected)]
            );
        }

        // Rename starts with the current name; clearing it removes the name.
        app.handle_key(key(KeyCode::Enter));
        app.handle_key(key(KeyCode::Char('r')));
        assert_eq!(
            app.mode,
            Mode::Input {
                field: Field::Name,
                text: "runner".into()
            }
        );
        app.handle_key(ctrl('u'));
        assert_eq!(
            app.handle_key(key(KeyCode::Enter)),
            vec![Effect::Save(Edit::Rename {
                id: "3".into(),
                name: None
            })]
        );
    }

    #[test]
    fn esc_cancels_input_without_saving() {
        let mut app = sample_app(false);
        app.handle_key(key(KeyCode::Enter));
        app.handle_key(key(KeyCode::Char('n')));
        type_text(&mut app, "draft");
        assert!(app.handle_key(key(KeyCode::Esc)).is_empty());
        assert_eq!(app.mode, Mode::List);
    }

    #[test]
    fn edit_file_action() {
        let mut app = sample_app(false);
        app.handle_key(key(KeyCode::Enter));
        assert_eq!(
            app.handle_key(key(KeyCode::Char('e'))),
            vec![Effect::OpenEditor]
        );
    }

    #[test]
    fn delete_requires_confirmation() {
        let mut app = sample_app(false);
        app.handle_key(key(KeyCode::Enter));
        app.handle_key(key(KeyCode::Char('d')));
        assert_eq!(app.mode, Mode::ConfirmDelete);
        assert!(app.handle_key(key(KeyCode::Char('n'))).is_empty());
        assert_eq!(app.status.as_deref(), Some("Delete cancelled"));

        app.handle_key(key(KeyCode::Enter));
        app.handle_key(key(KeyCode::Char('d')));
        assert_eq!(
            app.handle_key(key(KeyCode::Char('y'))),
            vec![Effect::Save(Edit::Delete {
                ids: vec!["3".into()]
            })]
        );
    }

    #[test]
    fn replace_inventory_refreshes_and_drops_stale_marks() {
        let mut app = sample_app(false);
        app.handle_key(key(KeyCode::Tab));
        app.handle_key(key(KeyCode::Down));
        let mut inventory = app.inventory.clone();
        inventory.hosts.retain(|h| h.id != "3");
        app.replace_inventory(inventory);
        assert!(app.marked.is_empty());
        assert_eq!(app.results.len(), 2);
        assert!(app.cursor <= 1);
    }

    #[test]
    fn any_key_clears_status() {
        let mut app = sample_app(false);
        app.set_status("Saved");
        app.handle_key(key(KeyCode::Down));
        assert_eq!(app.status, None);
    }
}
