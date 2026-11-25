// ABOUTME: Renders App state with ratatui: header, search box, hosts table, detail box, keybar, popups.
// ABOUTME: Pure function of state; tests render into a TestBackend and check text and styles.

use chrono::{DateTime, Duration, Utc};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Cell, Clear, Padding, Paragraph, Row, Table};

use crate::model::Host;
use crate::tui::app::{AddForm, App, Field, Mode};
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
        Mode::Add(form) => render_add(frame, area, form),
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
    frame.render_widget(
        Paragraph::new(lines).block(panel(&title, theme::BORDER)),
        area,
    );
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
                ("a", "add"),
                ("/", "search"),
                ("?", "help"),
                ("q", "quit"),
            ]);
            let edit = vec![
                ("w", "tags"),
                ("n", "note"),
                ("r", "rename"),
                ("p", "address"),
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
        Mode::Add(_) => vec![(
            "Add",
            vec![("⏎", "save"), ("Tab", "next field"), ("Esc", "cancel")],
        )],
        Mode::ConfirmDelete => vec![("Delete", vec![("y", "delete"), ("any other key", "cancel")])],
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

fn render_add(frame: &mut Frame, area: Rect, form: &AddForm) {
    let mut lines: Vec<Line> = AddForm::LABELS
        .iter()
        .zip(&form.values)
        .enumerate()
        .map(|(index, (label, value))| {
            let value = if index == form.focus {
                format!("> {value}█")
            } else {
                format!("  {value}")
            };
            Line::from(vec![
                Span::styled(format!("{label:<9}"), theme::DIM),
                Span::raw(value),
            ])
        })
        .collect();
    lines.push(Line::raw(""));
    lines.push(Line::styled("address takes [user@]host[:port]", theme::DIM));
    popup(frame, area, "Add host", lines, 50);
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
    "  a  add   w  tags   n  note   r  rename   p  address",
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
        row.find(text)
            .map(|byte| row[..byte].chars().count() as u16)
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
            inside(
                &table_row("▶", "●", "runner", "10.10.20.31", "ci", "now"),
                W,
            ),
            inside(
                &table_row(" ", "○", "pg-main-1", "10.10.30.11", tags, ""),
                W,
            ),
            inside(
                &table_row(" ", "○", "pg-replica-2", "10.10.30.12", tags, ""),
                W,
            ),
        ];
        expected.extend(std::iter::repeat_n(inside("", W), 4));
        expected.extend([
            bottom(W),
            top("runner", W),
            inside("10.10.20.31 · vsphere · 1× · last just now", W),
            inside("note: —", W),
            bottom(W),
            " [Host] ⏎ connect • Space mark • a add • / search • ? help • q quit".to_string(),
            " [Edit] w tags • n note • r rename • p address • e edit hosts.toml • d delete"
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
        assert_eq!(
            buffer[(tags_x, y)].fg,
            Color::DarkGray,
            "no tag colors on gone rows"
        );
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
        assert_eq!(
            screen(&app, W, 20)[2],
            inside(">", W),
            "no placeholder while typing"
        );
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
        assert!(
            rows[10].starts_with("╭ "),
            "detail box at 16 rows: {}",
            rows[10]
        );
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
            " [Host] ⏎ connect • t tmux • Space mark • a add • / search • ? help • q quit"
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
    fn add_form_shows_every_field_and_marks_the_focused_one() {
        let mut app = sample_app(false);
        app.handle_key(key(KeyCode::Char('a')));
        type_text(&mut app, "root@10.0.0.9");
        app.handle_key(key(KeyCode::Tab));
        type_text(&mut app, "db9");
        let terminal = draw(&app, W, 20);
        let buffer = terminal.backend().buffer();
        let rows = lines(buffer);
        let text = rows.join("\n");
        assert!(text.contains("╭ Add host ─"), "{text}");
        let address = rows
            .iter()
            .position(|r| r.contains("address    root@10.0.0.9"))
            .unwrap_or_else(|| panic!("{text}"));
        assert!(rows[address + 1].contains("name     > db9█"), "{text}");
        assert!(rows[address + 2].contains("user"), "{text}");
        assert!(rows[address + 3].contains("port"), "{text}");
        assert!(rows[address + 4].contains("tags"), "{text}");
        assert!(text.contains("address takes [user@]host[:port]"), "{text}");
        let (x, y) = find(buffer, "user");
        assert_eq!(buffer[(x, y)].fg, Color::DarkGray, "labels are dim");
        assert_eq!(rows[18], " [Add] ⏎ save • Tab next field • Esc cancel");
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
