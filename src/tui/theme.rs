// ABOUTME: Every color and text style the TUI uses, in one place.
// ABOUTME: ANSI named colors only, so the terminal's own theme and background still apply.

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
pub const KEYBAR_KEY: Style = Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD);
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
