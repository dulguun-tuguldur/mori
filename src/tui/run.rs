// ABOUTME: Runs the TUI: owns the terminal (/dev/tty), reads keys, and performs app effects.
// ABOUTME: Restores the terminal on exit, on error, before running ssh or $EDITOR, and on panic.

use std::fs::{File, OpenOptions};
use std::process::Command;

use anyhow::{Context as _, anyhow};
use chrono::Utc;
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use ratatui::crossterm::event::{
    self, Event, KeyEventKind, KeyboardEnhancementFlags, PopKeyboardEnhancementFlags,
    PushKeyboardEnhancementFlags,
};
use ratatui::crossterm::terminal::{
    Clear, ClearType, EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use ratatui::crossterm::{cursor, execute};
use ratatui::layout::Rect;

use crate::config::{Config, LaunchMode, Paths};
use crate::edit::{Edit, save_edit};
use crate::launch::{exec_ssh, open_tmux_window, run_ssh, shell_command, ssh_args, ssh_binary};
use crate::store::Inventory;
use crate::tui::app::{App, Effect, How};
use crate::tui::view;

pub struct Context<'a> {
    pub paths: &'a Paths,
    pub config: &'a Config,
    /// `mori pick`: print the chosen ssh command instead of running it.
    pub pick: bool,
}

#[derive(Debug, PartialEq)]
pub enum Outcome {
    Quit,
    /// The ssh command line chosen in pick mode.
    Picked(String),
}

/// The terminal while the TUI owns it. Drawing goes to /dev/tty so stdout stays
/// free for `mori pick` output.
///
/// Enhanced keys (kitty keyboard protocol, which reports Shift+Enter distinctly) are
/// requested without asking first: terminals that lack the protocol ignore the request,
/// while asking would mean waiting for an answer some terminals never send.
struct Screen {
    tty: File,
    terminal: Terminal<CrosstermBackend<File>>,
    active: bool,
}

impl Screen {
    fn open() -> anyhow::Result<Screen> {
        let tty = OpenOptions::new()
            .read(true)
            .write(true)
            .open("/dev/tty")
            .context("the TUI needs a terminal (/dev/tty)")?;
        let terminal = Terminal::new(CrosstermBackend::new(tty.try_clone()?))?;
        let mut screen = Screen {
            tty,
            terminal,
            active: false,
        };
        screen.enter()?;
        Ok(screen)
    }

    fn enter(&mut self) -> anyhow::Result<()> {
        enable_raw_mode()?;
        self.active = true;
        execute!(
            self.tty,
            EnterAlternateScreen,
            Clear(ClearType::All),
            cursor::Hide,
            PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES)
        )?;
        // A fresh Terminal has empty buffers, so the next draw repaints everything.
        // (Terminal::clear would ask the terminal for the cursor position, which some
        // terminals never answer.)
        self.terminal = Terminal::new(CrosstermBackend::new(self.tty.try_clone()?))?;
        Ok(())
    }

    fn leave(&mut self) -> anyhow::Result<()> {
        if !self.active {
            return Ok(());
        }
        self.active = false;
        execute!(
            self.tty,
            PopKeyboardEnhancementFlags,
            LeaveAlternateScreen,
            cursor::Show
        )?;
        disable_raw_mode()?;
        Ok(())
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        let _ = self.leave();
    }
}

/// Makes a panic leave a usable terminal behind instead of raw mode.
fn install_panic_hook() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = disable_raw_mode();
        if let Ok(mut tty) = OpenOptions::new().write(true).open("/dev/tty") {
            let _ = execute!(
                tty,
                PopKeyboardEnhancementFlags,
                LeaveAlternateScreen,
                cursor::Show
            );
        }
        default_hook(info);
    }));
}

pub fn run(mut app: App, ctx: &Context) -> anyhow::Result<Outcome> {
    install_panic_hook();
    let mut screen = Screen::open()?;
    loop {
        let size = screen.terminal.size()?;
        app.page_rows = view::host_rows(Rect::new(0, 0, size.width, size.height));
        screen.terminal.draw(|frame| view::render(frame, &app))?;
        let Event::Key(key) = event::read()? else {
            continue;
        };
        if key.kind != KeyEventKind::Press {
            continue;
        }
        app.now = Utc::now();
        for effect in app.handle_key(key) {
            match effect {
                Effect::Quit => return Ok(Outcome::Quit),
                Effect::Save(edit) => save(&mut app, ctx, &edit),
                Effect::OpenEditor => open_editor(&mut screen, &mut app, ctx)?,
                Effect::Connect { ids, how } => {
                    if let Some(command) = connect(&mut screen, &mut app, ctx, &ids, how)? {
                        return Ok(Outcome::Picked(command));
                    }
                }
            }
        }
    }
}

fn save(app: &mut App, ctx: &Context, edit: &Edit) {
    match save_edit(&ctx.paths.hosts_file(), &app.inventory, edit) {
        Ok(saved) => {
            let message = if saved.reloaded {
                "hosts.toml changed on disk; reloaded and applied your change"
            } else {
                "Saved"
            };
            app.replace_inventory(saved.inventory);
            if let Edit::Add { host } = edit {
                app.select(&host.id);
            }
            app.set_status(message);
        }
        Err(err) => app.set_status(format!("Not saved: {err:#}")),
    }
}

fn open_editor(screen: &mut Screen, app: &mut App, ctx: &Context) -> anyhow::Result<()> {
    let path = ctx.paths.hosts_file();
    let editor = ["VISUAL", "EDITOR"]
        .iter()
        .find_map(|name| std::env::var(name).ok().filter(|v| !v.is_empty()))
        .unwrap_or_else(|| "vi".to_string());
    screen.leave()?;
    // Through sh so EDITOR may carry arguments, e.g. "code --wait".
    let status = Command::new("sh")
        .arg("-c")
        .arg(format!("{editor} \"$1\""))
        .arg("sh")
        .arg(&path)
        .status();
    screen.enter()?;
    match status {
        Err(err) => app.set_status(format!("Could not start {editor}: {err}")),
        Ok(status) if !status.success() => app.set_status(format!("{editor} exited with {status}")),
        Ok(_) => match Inventory::load(&path) {
            Ok(inventory) => {
                app.replace_inventory(inventory);
                app.set_status("Reloaded hosts.toml");
            }
            Err(err) => app.set_status(format!("{err:#}; fix the file before saving")),
        },
    }
    Ok(())
}

/// Returns the command line in pick mode; otherwise launches and returns None.
fn connect(
    screen: &mut Screen,
    app: &mut App,
    ctx: &Context,
    ids: &[String],
    how: How,
) -> anyhow::Result<Option<String>> {
    let mut launches: Vec<(String, String, Vec<String>)> = Vec::new();
    for id in ids {
        let Some(host) = app.host(id) else { continue };
        let name = app.display_name(host);
        match ssh_args(host, ctx.config.default_user.as_deref()) {
            Some(args) => launches.push((id.clone(), name, args)),
            None => {
                app.set_status(format!("{name} has no address to connect to"));
                return Ok(None);
            }
        }
    }
    if launches.is_empty() {
        return Ok(None);
    }
    if ctx.pick && launches.len() > 1 {
        app.set_status("mori pick chooses one host at a time");
        return Ok(None);
    }

    record_history(app, ctx, launches.iter().map(|(id, _, _)| id.as_str()));
    let (_, _, first_args) = &launches[0];
    if ctx.pick {
        return Ok(Some(shell_command(
            &ssh_binary().to_string_lossy(),
            first_args,
        )));
    }

    let mode = match how {
        How::Tmux => LaunchMode::Tmux,
        How::Default => ctx.config.launch_mode,
    };
    match mode {
        LaunchMode::Tmux if app.in_tmux => {
            for (_, name, args) in &launches {
                if let Err(err) = open_tmux_window(name, args) {
                    app.set_status(format!("{err:#}"));
                    return Ok(None);
                }
            }
            let count = launches.len();
            let plural = if count == 1 { "" } else { "s" };
            app.set_status(format!("Opened {count} tmux window{plural}"));
        }
        LaunchMode::Return => {
            screen.leave()?;
            let result = run_ssh(first_args);
            screen.enter()?;
            match result {
                Err(err) => app.set_status(format!("Could not start ssh: {err}")),
                Ok(status) if !status.success() => {
                    app.set_status(format!("ssh exited with {status}"))
                }
                Ok(_) => {}
            }
        }
        // tmux mode outside tmux falls back to exec.
        LaunchMode::Exec | LaunchMode::Tmux => {
            screen.leave()?;
            let err = exec_ssh(first_args);
            return Err(anyhow!(err).context(format!("failed to start {:?}", ssh_binary())));
        }
    }
    Ok(None)
}

fn record_history<'a>(app: &mut App, ctx: &Context, ids: impl Iterator<Item = &'a str>) {
    for id in ids {
        app.history.record(id, app.now);
    }
    let hosts = &app.inventory.hosts;
    app.history
        .retain_hosts(|id| hosts.iter().any(|h| h.id == id));
    if let Err(err) = app.history.save(&ctx.paths.history_file()) {
        app.set_status(format!("History not saved: {err:#}"));
    }
    app.refresh();
}
