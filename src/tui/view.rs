// ABOUTME: Renders App state with ratatui: header, query, host list, detail pane, footer, popups.
// ABOUTME: Pure function of state; tests render into a TestBackend and compare screen text.

use chrono::{DateTime, Duration, Utc};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Paragraph};

use crate::model::Host;
use crate::tui::app::{App, Field, Mode};

/// Below this height the detail pane is hidden.
pub const DETAIL_MIN_HEIGHT: u16 = 16;
/// Below this width the tag column is hidden.
pub const TAGS_MIN_WIDTH: u16 = 70;

const NAME_WIDTH: usize = 22;
const TARGET_WIDTH: usize = 26;

pub fn render(frame: &mut Frame, app: &App) {
    let area = frame.area();
    let show_detail = area.height >= DETAIL_MIN_HEIGHT;
    let mut constraints = vec![
        Constraint::Length(1), // header
        Constraint::Length(1), // query
        Constraint::Length(1), // rule
        Constraint::Min(1),    // list
    ];
    if show_detail {
        constraints.extend([Constraint::Length(1), Constraint::Length(3)]);
    }
    constraints.extend([Constraint::Length(1), Constraint::Length(1)]);
    let rows = Layout::vertical(constraints).split(area);

    render_header(frame, rows[0], app);
    render_query(frame, rows[1], app);
    frame.render_widget(rule(area.width), rows[2]);
    render_list(frame, rows[3], app, area.width >= TAGS_MIN_WIDTH);
    let mut next = 4;
    if show_detail {
        frame.render_widget(rule(area.width), rows[next]);
        render_detail(frame, rows[next + 1], app);
        next += 2;
    }
    frame.render_widget(rule(area.width), rows[next]);
    render_footer(frame, rows[next + 1], app);

    match &app.mode {
        Mode::List | Mode::Search => {}
        Mode::Menu { selected } => render_menu(frame, area, app, *selected),
        Mode::Input { field, text } => render_input(frame, area, app, *field, text),
        Mode::ConfirmDelete => render_confirm(frame, area, app),
        Mode::Help => render_help(frame, area),
    }
}

fn rule(width: u16) -> Paragraph<'static> {
    Paragraph::new("─".repeat(width as usize)).style(Style::new().fg(Color::DarkGray))
}

fn render_header(frame: &mut Frame, area: Rect, app: &App) {
    let right = format!("{} hosts ", app.inventory.hosts.len());
    let left = " mori";
    let gap = (area.width as usize).saturating_sub(left.len() + right.len());
    let line = Line::from(vec![
        Span::styled(left, Style::new().add_modifier(Modifier::BOLD)),
        Span::raw(" ".repeat(gap)),
        Span::raw(right),
    ]);
    frame.render_widget(Paragraph::new(line), area);
}

fn render_query(frame: &mut Frame, area: Rect, app: &App) {
    let left = format!(" > {}█", app.query);
    let right = format!("{} / {} ", app.results.len(), app.inventory.hosts.len());
    let gap = (area.width as usize).saturating_sub(left.chars().count() + right.len());
    frame.render_widget(
        Paragraph::new(format!("{left}{}{right}", " ".repeat(gap))),
        area,
    );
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

fn render_list(frame: &mut Frame, area: Rect, app: &App, show_tags: bool) {
    let height = area.height as usize;
    let offset = (app.cursor + 1).saturating_sub(height);
    let lines: Vec<Line> = app
        .results
        .iter()
        .enumerate()
        .skip(offset)
        .take(height)
        .filter_map(|(index, id)| app.host(id).map(|h| (index, h)))
        .map(|(index, host)| list_line(app, host, index == app.cursor, show_tags))
        .collect();
    frame.render_widget(Paragraph::new(lines), area);
}

fn list_line<'a>(app: &App, host: &'a Host, selected: bool, show_tags: bool) -> Line<'a> {
    let pointer = if selected { "▶" } else { " " };
    let mark = if app.marked.contains(&host.id) {
        "+"
    } else {
        " "
    };
    let recent = if is_recent(app, host) { "●" } else { " " };
    let base = if host.is_gone() {
        Style::new().fg(Color::DarkGray)
    } else {
        Style::new()
    };
    let base = if selected {
        base.add_modifier(Modifier::REVERSED)
    } else {
        base
    };
    let mut spans = vec![
        Span::styled(format!("{pointer}{mark}{recent} "), base),
        Span::styled(fit(&app.display_name(host), NAME_WIDTH), base),
        Span::styled(" ", base),
        Span::styled(
            fit(host.connect_target().unwrap_or("no address"), TARGET_WIDTH),
            base,
        ),
    ];
    if show_tags {
        for tag in host.effective_tags() {
            let style = if host.tags.iter().any(|t| t == tag) {
                base
            } else {
                base.fg(Color::DarkGray)
            };
            spans.push(Span::styled(format!(" {tag}"), style));
        }
    }
    if host.is_gone() {
        spans.push(Span::styled(" ⚠ gone", base));
    }
    Line::from(spans)
}

/// "just now", "5m ago", "3h ago", "2d ago".
pub fn ago(now: DateTime<Utc>, then: DateTime<Utc>) -> String {
    let age = now - then;
    if age < Duration::minutes(1) {
        "just now".to_string()
    } else if age < Duration::hours(1) {
        format!("{}m ago", age.num_minutes())
    } else if age < Duration::days(1) {
        format!("{}h ago", age.num_hours())
    } else {
        format!("{}d ago", age.num_days())
    }
}

fn render_detail(frame: &mut Frame, area: Rect, app: &App) {
    let Some(host) = app.current() else {
        frame.render_widget(Paragraph::new(" no matching hosts"), area);
        return;
    };
    let mut place: Vec<String> = Vec::new();
    place.extend(host.fqdn().map(String::from));
    place.extend(host.ip().map(String::from));
    place.extend(host.src.values().find_map(|s| s.folder.clone()));
    let sources: Vec<&str> = host.src.keys().map(String::as_str).collect();
    let last = match app.history.usage(&host.id) {
        Some(usage) => match usage.last_used {
            Some(t) => format!("{} · {}×", ago(app.now, t), usage.count),
            None => format!("{}×", usage.count),
        },
        None => "never".to_string(),
    };
    let lines = vec![
        Line::from(format!(" {}", place.join(" · "))),
        Line::from(format!(" sources: {}   last: {last}", sources.join(" "))),
        Line::from(format!(" notes: {}", host.notes.as_deref().unwrap_or(""))),
    ];
    frame.render_widget(Paragraph::new(lines), area);
}

fn render_footer(frame: &mut Frame, area: Rect, app: &App) {
    let text = match (&app.status, &app.mode) {
        (Some(status), _) => format!(" {status}"),
        (None, Mode::List) => " ⏎ actions  tab select  ^u clear  ? help  esc quit".to_string(),
        (None, Mode::Search) => " ⏎ done  esc clear  ^u clear".to_string(),
        (None, Mode::Menu { .. }) => " ⏎ run  letter picks  esc back".to_string(),
        (
            None,
            Mode::Input {
                field: Field::Tags, ..
            },
        ) => " ⏎ save  tab complete  esc cancel".to_string(),
        (None, Mode::Input { .. }) => " ⏎ save  esc cancel".to_string(),
        (None, Mode::ConfirmDelete) => " y delete  any other key cancels".to_string(),
        (None, Mode::Help) => " any key closes help".to_string(),
    };
    frame.render_widget(Paragraph::new(text), area);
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

fn popup(frame: &mut Frame, area: Rect, title: String, lines: Vec<Line>, width: u16) {
    let height = lines.len() as u16 + 2;
    let rect = centered(area, width, height);
    frame.render_widget(Clear, rect);
    frame.render_widget(
        Paragraph::new(lines).block(Block::default().borders(Borders::ALL).title(title)),
        rect,
    );
}

fn targets_title(app: &App) -> String {
    let targets = app.targets();
    match targets.as_slice() {
        [id] => app
            .host(id)
            .map(|h| format!(" {} ", app.display_name(h)))
            .unwrap_or_default(),
        many => format!(" {} hosts ", many.len()),
    }
}

fn render_menu(frame: &mut Frame, area: Rect, app: &App, selected: usize) {
    let lines: Vec<Line> = app
        .menu_actions()
        .iter()
        .enumerate()
        .map(|(i, action)| {
            let text = format!(" {}  {}", action.key(), action.label());
            if i == selected {
                Line::styled(text, Style::new().add_modifier(Modifier::REVERSED))
            } else {
                Line::from(text)
            }
        })
        .collect();
    popup(frame, area, targets_title(app), lines, 32);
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
        Line::from(format!(" {label}")),
        Line::from(format!(" > {text}█")),
    ];
    for suggestion in app.suggestions() {
        lines.push(Line::styled(
            format!("   {suggestion}"),
            Style::new().fg(Color::DarkGray),
        ));
    }
    popup(frame, area, targets_title(app), lines, 48);
}

fn render_confirm(frame: &mut Frame, area: Rect, app: &App) {
    let count = app.targets().len();
    let what = if count == 1 {
        "this host".to_string()
    } else {
        format!("{count} hosts")
    };
    let lines = vec![Line::from(format!(" Delete {what}? [y/N]"))];
    popup(frame, area, targets_title(app), lines, 32);
}

fn render_help(frame: &mut Frame, area: Rect) {
    let lines: Vec<Line> = [
        "type        search (key:value filters tags)",
        "is:recent   is:untagged   is:gone",
        "↑↓ ^n ^p    move",
        "tab         select several",
        "⏎           actions (⏎ again connects)",
        "shift+⏎     connect (if terminal supports it)",
        "^u          clear search",
        "esc         clear search, then quit",
    ]
    .iter()
    .map(|l| Line::from(format!(" {l}")))
    .collect();
    popup(frame, area, " help ".to_string(), lines, 52);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::app::tests::{key, now, sample_app, search, type_text};
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::crossterm::event::KeyCode;

    fn screen(app: &App, width: u16, height: u16) -> Vec<String> {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|frame| render(frame, app)).unwrap();
        let buffer = terminal.backend().buffer();
        (0..height)
            .map(|y| {
                let line: String = (0..width).map(|x| buffer[(x, y)].symbol()).collect();
                line.trim_end().to_string()
            })
            .collect()
    }

    #[test]
    fn main_screen() {
        let app = sample_app(false);
        let rule = "─".repeat(80);
        let expected = vec![
            " mori                                                                   3 hosts"
                .to_string(),
            " > █                                                                      3 / 3"
                .to_string(),
            rule.clone(),
            "▶ ● runner                 10.10.20.31                ci".to_string(),
            "    pg-main-1              10.10.30.11                role:postgres env:prod"
                .to_string(),
            "    pg-replica-2           10.10.30.12                role:postgres env:prod"
                .to_string(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            rule.clone(),
            " 10.10.20.31".to_string(),
            " sources: vsphere   last: just now · 1×".to_string(),
            " notes:".to_string(),
            rule,
            " ⏎ actions  tab select  ^u clear  ? help  esc quit".to_string(),
        ];
        assert_eq!(screen(&app, 80, 20), expected);
    }

    #[test]
    fn small_terminal_hides_detail_pane_and_tags() {
        let mut app = sample_app(false);
        search(&mut app, "pg");
        let rule = "─".repeat(60);
        assert_eq!(
            screen(&app, 60, 8),
            vec![
                " mori                                               3 hosts".to_string(),
                " > pg█                                                2 / 3".to_string(),
                rule.clone(),
                "▶   pg-main-1              10.10.30.11".to_string(),
                "    pg-replica-2           10.10.30.12".to_string(),
                String::new(),
                rule,
                " ⏎ actions  tab select  ^u clear  ? help  esc quit".to_string(),
            ]
        );
    }

    #[test]
    fn list_scrolls_to_keep_cursor_visible() {
        let mut app = sample_app(false);
        app.handle_key(key(KeyCode::Down));
        app.handle_key(key(KeyCode::Down));
        let lines = screen(&app, 60, 7);
        assert_eq!(lines[3], "    pg-main-1              10.10.30.11");
        assert_eq!(lines[4], "▶   pg-replica-2           10.10.30.12");
    }

    #[test]
    fn marked_hosts_show_plus() {
        let mut app = sample_app(false);
        app.handle_key(key(KeyCode::Tab));
        assert!(screen(&app, 80, 20)[3].starts_with(" +● runner"));
    }

    #[test]
    fn menu_popup_lists_actions_with_connect_selected() {
        let mut app = sample_app(true);
        app.handle_key(key(KeyCode::Enter));
        let text = screen(&app, 80, 20).join("\n");
        assert!(text.contains("┌ runner ──"), "{text}");
        assert!(text.contains(" c  connect"), "{text}");
        assert!(text.contains(" t  open in tmux window"), "{text}");
        assert!(text.contains(" d  delete"), "{text}");
        assert!(text.contains(" ⏎ run  letter picks  esc back"), "{text}");
    }

    #[test]
    fn tag_editor_shows_input_and_suggestions() {
        let mut app = sample_app(false);
        app.handle_key(key(KeyCode::Enter));
        app.handle_key(key(KeyCode::Char('g')));
        type_text(&mut app, "ro");
        let text = screen(&app, 80, 20).join("\n");
        assert!(text.contains(" > ci ro█"), "{text}");
        assert!(text.contains("   role:postgres"), "{text}");
        assert!(text.contains(" ⏎ save  tab complete  esc cancel"), "{text}");
    }

    #[test]
    fn multi_host_tag_editor_explains_signs() {
        let mut app = sample_app(false);
        app.handle_key(key(KeyCode::Tab));
        app.handle_key(key(KeyCode::Tab));
        app.handle_key(key(KeyCode::Enter));
        app.handle_key(key(KeyCode::Char('g')));
        let text = screen(&app, 80, 20).join("\n");
        assert!(text.contains("┌ 2 hosts ──"), "{text}");
        assert!(text.contains(" tags: +add -remove"), "{text}");
    }

    #[test]
    fn delete_confirmation() {
        let mut app = sample_app(false);
        app.handle_key(key(KeyCode::Enter));
        app.handle_key(key(KeyCode::Char('d')));
        assert!(
            screen(&app, 80, 20)
                .join("\n")
                .contains(" Delete this host? [y/N]")
        );
    }

    #[test]
    fn help_popup() {
        let mut app = sample_app(false);
        app.handle_key(key(KeyCode::Char('?')));
        let text = screen(&app, 80, 20).join("\n");
        assert!(text.contains("┌ help ──"), "{text}");
        assert!(text.contains("is:recent   is:untagged   is:gone"), "{text}");
    }

    #[test]
    fn status_replaces_footer_hint() {
        let mut app = sample_app(false);
        app.set_status("Saved");
        assert_eq!(screen(&app, 80, 20)[19], " Saved");
    }

    #[test]
    fn empty_results_detail() {
        let mut app = sample_app(false);
        search(&mut app, "zzzz");
        assert_eq!(screen(&app, 80, 20)[15], " no matching hosts");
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
    fn fit_pads_and_truncates() {
        assert_eq!(fit("ab", 4), "ab  ");
        assert_eq!(fit("abcdef", 4), "abc…");
    }
}
