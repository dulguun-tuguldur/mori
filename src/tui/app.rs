// ABOUTME: TUI state machine: key events in, state changes and effects out.
// ABOUTME: Effects (connect, save, open editor, quit) are performed by tui::run, not here.

use chrono::{DateTime, Utc};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::edit::Edit;
use crate::history::History;
use crate::model::{Host, parse_destination, parse_port};
use crate::search::{parse_query, search};
use crate::store::Inventory;
use crate::tags;

/// How many tag suggestions the tag editor shows.
pub const SUGGESTION_LIMIT: usize = 5;

/// Status shown when a single-host action is used with several hosts marked.
const SINGLE_HOST_ONLY: &str = "Needs a single host";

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
pub enum Field {
    Tags,
    Note,
    Name,
    Address,
}

/// Values typed into the add-host form, one per `AddForm::LABELS` entry.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AddForm {
    pub values: [String; 5],
    /// Index of the field being typed into.
    pub focus: usize,
}

impl AddForm {
    /// Field labels, in the order Tab visits them.
    pub const LABELS: [&'static str; 5] = ["address", "name", "user", "port", "tags"];
    const ADDRESS: usize = 0;
    const NAME: usize = 1;
    const USER: usize = 2;
    const PORT: usize = 3;
    const TAGS: usize = 4;

    fn move_focus(&mut self, delta: isize) {
        let count = Self::LABELS.len() as isize;
        self.focus = (self.focus as isize + delta).rem_euclid(count) as usize;
    }

    /// Builds the host, or says what is wrong. The address may carry `user@` and
    /// `:port`; the user and port fields win when filled in.
    fn to_host(&self) -> Result<Host, String> {
        let destination = parse_destination(&self.values[Self::ADDRESS])?;
        let value =
            |index: usize| Some(self.values[index].trim().to_string()).filter(|v| !v.is_empty());
        let port = match value(Self::PORT) {
            Some(port) => Some(parse_port(&port)?),
            None => destination.port,
        };
        let mut host = Host::with_address(&destination.host);
        host.name = value(Self::NAME);
        host.user = value(Self::USER).or(destination.user);
        host.port = port;
        host.tags = tags::parse_list(&self.values[Self::TAGS]);
        Ok(host)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Mode {
    List,
    /// Typing edits the query; `⏎` or `Esc` returns to the list.
    Search,
    Input {
        field: Field,
        text: String,
    },
    /// The add-host form; `⏎` saves, `Esc` cancels.
    Add(AddForm),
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
    /// Host rows visible in the table; tui::run sets it before each key. Half-page moves use it.
    pub page_rows: usize,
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
            page_rows: 10,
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
            Mode::Search => self.search_key(key),
            Mode::Input { field, text } => self.input_key(key, field, text),
            Mode::Add(form) => self.add_key(key, form),
            Mode::ConfirmDelete => self.confirm_key(key),
            Mode::Help => {
                self.mode = Mode::List;
                Vec::new()
            }
        }
    }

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
            // Swallows ^j/^k/^n/^p etc. before the letter arms below can match them.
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
            KeyCode::Char('a') => self.mode = Mode::Add(AddForm::default()),
            KeyCode::Char('p') => self.edit_single(Field::Address),
            KeyCode::Char('e') => return vec![Effect::OpenEditor],
            KeyCode::Char('d') if !self.targets().is_empty() => {
                self.mode = Mode::ConfirmDelete;
            }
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

    /// Puts the cursor on host `id`, clearing the filter first if it hides that host.
    pub fn select(&mut self, id: &str) {
        if !self.results.iter().any(|r| r == id) && !self.query.is_empty() {
            self.set_query(String::new());
        }
        if let Some(index) = self.results.iter().position(|r| r == id) {
            self.cursor = index;
        }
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

    fn cursor_to_end(&mut self) {
        self.cursor = self.results.len().saturating_sub(1);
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

    /// `n`, `r`, `p`: edits one field of a single host, starting from its current value.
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

    fn add_key(&mut self, key: KeyEvent, mut form: AddForm) -> Vec<Effect> {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Esc => {
                self.mode = Mode::List;
                return Vec::new();
            }
            KeyCode::Enter => match form.to_host() {
                Ok(host) => {
                    self.mode = Mode::List;
                    return vec![Effect::Save(Edit::Add { host })];
                }
                Err(message) => self.set_status(message),
            },
            KeyCode::Tab | KeyCode::Down => form.move_focus(1),
            KeyCode::BackTab | KeyCode::Up => form.move_focus(-1),
            KeyCode::Backspace => {
                form.values[form.focus].pop();
            }
            KeyCode::Char('u') if ctrl => form.values[form.focus].clear(),
            KeyCode::Char(c) if !ctrl => form.values[form.focus].push(c),
            _ => {}
        }
        self.mode = Mode::Add(form);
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
    fn enter_with_no_results_does_nothing() {
        let mut app = sample_app(false);
        search(&mut app, "zzzz");
        assert!(app.handle_key(key(KeyCode::Enter)).is_empty());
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
        for letter in ['n', 'r', 'p'] {
            assert!(app.handle_key(key(KeyCode::Char(letter))).is_empty());
            assert_eq!(app.mode, Mode::List);
            assert_eq!(app.status.as_deref(), Some("Needs a single host"));
        }
    }

    #[test]
    fn host_actions_do_nothing_without_hosts() {
        let mut app = sample_app(true);
        search(&mut app, "zzzz");
        for letter in ['t', 'w', 'n', 'r', 'p', 'd'] {
            assert!(app.handle_key(key(KeyCode::Char(letter))).is_empty());
            assert_eq!(app.mode, Mode::List);
            assert_eq!(app.status, None);
        }
    }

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
        assert_eq!(
            app.handle_key(key(KeyCode::Enter)),
            connect(&["3", "1"], How::Tmux)
        );
        assert!(app.marked.is_empty());
    }

    #[test]
    fn single_host_tag_editor_replaces_tags() {
        let mut app = sample_app(false);
        app.handle_key(key(KeyCode::Char('w')));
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
        app.handle_key(key(KeyCode::Char('w')));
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
        app.handle_key(key(KeyCode::Char('w')));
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
                'p',
                "192.168.1.5",
                Edit::SetAddress {
                    id: "3".into(),
                    address: Some("192.168.1.5".into()),
                },
            ),
        ] {
            app.handle_key(key(KeyCode::Char(letter)));
            type_text(&mut app, text);
            assert_eq!(
                app.handle_key(key(KeyCode::Enter)),
                vec![Effect::Save(expected)]
            );
        }

        // Rename starts with the current name; clearing it removes the name.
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

    fn add_form(focus: usize, values: [&str; 5]) -> Mode {
        Mode::Add(AddForm {
            values: values.map(String::from),
            focus,
        })
    }

    /// The host an `Effect::Save(Edit::Add)` would add.
    fn added_host(effects: Vec<Effect>) -> Host {
        match effects.as_slice() {
            [Effect::Save(Edit::Add { host })] => host.clone(),
            other => panic!("expected one add, got {other:?}"),
        }
    }

    #[test]
    fn a_opens_the_add_form_even_without_hosts() {
        let mut app = sample_app(false);
        search(&mut app, "zzzz");
        assert!(app.handle_key(key(KeyCode::Char('a'))).is_empty());
        assert_eq!(app.mode, add_form(0, ["", "", "", "", ""]));
    }

    #[test]
    fn add_form_types_into_the_focused_field_and_cycles() {
        let mut app = sample_app(false);
        app.handle_key(key(KeyCode::Char('a')));
        type_text(&mut app, "10.0.0.9q");
        app.handle_key(key(KeyCode::Backspace));
        app.handle_key(key(KeyCode::Tab));
        type_text(&mut app, "db9");
        app.handle_key(key(KeyCode::Down));
        assert_eq!(app.mode, add_form(2, ["10.0.0.9", "db9", "", "", ""]));
        app.handle_key(key(KeyCode::Up));
        app.handle_key(ctrl('u'));
        assert_eq!(app.mode, add_form(1, ["10.0.0.9", "", "", "", ""]));
        app.handle_key(key(KeyCode::BackTab));
        app.handle_key(key(KeyCode::BackTab));
        assert_eq!(app.mode, add_form(4, ["10.0.0.9", "", "", "", ""]), "wraps");
        app.handle_key(key(KeyCode::Tab));
        assert_eq!(app.mode, add_form(0, ["10.0.0.9", "", "", "", ""]), "wraps");
    }

    #[test]
    fn add_form_saves_a_host() {
        let mut app = sample_app(false);
        app.handle_key(key(KeyCode::Char('a')));
        for (index, text) in ["10.0.0.9", "db9", "deploy", "2222", "env:dev ci"]
            .iter()
            .enumerate()
        {
            if index > 0 {
                app.handle_key(key(KeyCode::Tab));
            }
            type_text(&mut app, text);
        }
        let host = added_host(app.handle_key(key(KeyCode::Enter)));
        assert!(!host.id.is_empty());
        assert_eq!(
            host,
            Host {
                id: host.id.clone(),
                name: Some("db9".into()),
                tags: vec!["env:dev".into(), "ci".into()],
                address: Some("10.0.0.9".into()),
                user: Some("deploy".into()),
                port: Some(2222),
                ..Host::default()
            }
        );
        assert_eq!(app.mode, Mode::List);
    }

    #[test]
    fn add_form_reads_user_and_port_from_the_address() {
        let mut app = sample_app(false);
        app.handle_key(key(KeyCode::Char('a')));
        type_text(&mut app, "root@db9.lan:2200");
        let host = added_host(app.handle_key(key(KeyCode::Enter)));
        assert_eq!(host.address.as_deref(), Some("db9.lan"));
        assert_eq!(host.user.as_deref(), Some("root"));
        assert_eq!(host.port, Some(2200));
        assert_eq!(host.name, None);
        assert!(host.tags.is_empty());

        // Filled-in user and port fields win over the address.
        app.handle_key(key(KeyCode::Char('a')));
        type_text(&mut app, "root@db9.lan:2200");
        app.handle_key(key(KeyCode::Tab));
        app.handle_key(key(KeyCode::Tab));
        type_text(&mut app, "admin");
        app.handle_key(key(KeyCode::Tab));
        type_text(&mut app, "22");
        let host = added_host(app.handle_key(key(KeyCode::Enter)));
        assert_eq!(host.user.as_deref(), Some("admin"));
        assert_eq!(host.port, Some(22));
    }

    #[test]
    fn add_form_reports_errors_and_stays_open() {
        let mut app = sample_app(false);
        app.handle_key(key(KeyCode::Char('a')));
        assert!(app.handle_key(key(KeyCode::Enter)).is_empty());
        assert_eq!(app.status.as_deref(), Some("Address is required"));
        assert_eq!(app.mode, add_form(0, ["", "", "", "", ""]));

        type_text(&mut app, "db9");
        for _ in 0..3 {
            app.handle_key(key(KeyCode::Tab));
        }
        type_text(&mut app, "ssh");
        assert!(app.handle_key(key(KeyCode::Enter)).is_empty());
        assert_eq!(
            app.status.as_deref(),
            Some("Port must be a number from 1 to 65535")
        );
        assert_eq!(app.mode, add_form(3, ["db9", "", "", "ssh", ""]));
    }

    #[test]
    fn esc_cancels_the_add_form() {
        let mut app = sample_app(false);
        app.handle_key(key(KeyCode::Char('a')));
        type_text(&mut app, "db9");
        assert!(app.handle_key(key(KeyCode::Esc)).is_empty());
        assert_eq!(app.mode, Mode::List);
    }

    #[test]
    fn select_moves_the_cursor_and_clears_a_filter_that_hides_the_host() {
        let mut app = sample_app(false);
        app.select("2");
        assert_eq!(app.current().unwrap().id, "2");

        search(&mut app, "runner");
        app.select("2");
        assert_eq!(app.query, "");
        assert_eq!(app.current().unwrap().id, "2");

        search(&mut app, "pg");
        app.select("2");
        assert_eq!(app.query, "pg", "filter kept when the host is visible");
        assert_eq!(app.current().unwrap().id, "2");
    }

    #[test]
    fn esc_cancels_input_without_saving() {
        let mut app = sample_app(false);
        app.handle_key(key(KeyCode::Char('n')));
        type_text(&mut app, "draft");
        assert!(app.handle_key(key(KeyCode::Esc)).is_empty());
        assert_eq!(app.mode, Mode::List);
    }

    #[test]
    fn edit_file_action() {
        let mut app = sample_app(false);
        assert_eq!(
            app.handle_key(key(KeyCode::Char('e'))),
            vec![Effect::OpenEditor]
        );
    }

    #[test]
    fn delete_requires_confirmation() {
        let mut app = sample_app(false);
        app.handle_key(key(KeyCode::Char('d')));
        assert_eq!(app.mode, Mode::ConfirmDelete);
        assert!(app.handle_key(key(KeyCode::Char('n'))).is_empty());
        assert_eq!(app.status.as_deref(), Some("Delete cancelled"));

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
