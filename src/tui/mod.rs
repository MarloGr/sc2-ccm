mod view;

use std::{
    io::{self, IsTerminal},
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread::{self, JoinHandle},
    time::Duration,
};

use anyhow::{Result, bail, ensure};
use crossterm::{
    cursor::Show,
    event::{
        self, DisableBracketedPaste, EnableBracketedPaste, Event, KeyCode, KeyEvent, KeyEventKind,
        KeyModifiers,
    },
    execute,
    terminal::{disable_raw_mode, enable_raw_mode, size},
};
use ratatui::{DefaultTerminal, Terminal, TerminalOptions, Viewport, backend::CrosstermBackend};

use crate::{
    campaign::{Campaign, Metadata, Package},
    locations,
    manager::{Active, Manager},
};

enum Screen {
    Campaigns,
    Mods,
}

enum Installed {
    Default,
    Custom {
        metadata: Metadata,
        package: Option<PathBuf>,
    },
}

struct App {
    install: PathBuf,
    screen: Screen,
    campaign: usize,
    selection: usize,
    delete_staged: bool,
    packages: Vec<Package>,
    active: [Option<Installed>; 4],
    path_input: Option<String>,
    show_help: bool,
    notice: String,
    library_issue: String,
    job: Option<JoinHandle<Result<String>>>,
}

impl App {
    fn new(install: PathBuf) -> Self {
        let mut app = Self {
            install,
            screen: Screen::Campaigns,
            campaign: 0,
            selection: 0,
            delete_staged: false,
            packages: Vec::new(),
            active: std::array::from_fn(|_| None),
            path_input: None,
            show_help: false,
            notice: String::new(),
            library_issue: String::new(),
            job: None,
        };
        app.refresh();
        app
    }

    fn campaign(&self) -> Campaign {
        Campaign::ALL[self.campaign]
    }

    fn mods(&self) -> impl Iterator<Item = &Package> {
        self.packages
            .iter()
            .filter(|package| package.campaign == self.campaign())
    }

    fn selected_mod(&self) -> Option<&Package> {
        self.selection
            .checked_sub(1)
            .and_then(|index| self.mods().nth(index))
    }

    fn refresh(&mut self) {
        self.delete_staged = false;
        let selected = self.selected_mod().map(|package| package.path.clone());
        self.packages.clear();
        self.active = std::array::from_fn(|_| None);
        self.library_issue.clear();

        let result = Manager::new(&self.install).map(|manager| {
            match manager.library() {
                Ok((packages, issues)) => {
                    self.packages = packages;
                    self.library_issue = issues.join("\n");
                }
                Err(error) => self.library_issue = format!("{error:#}"),
            }

            for (index, campaign) in Campaign::ALL.into_iter().enumerate() {
                self.active[index] = match manager.active_campaign(campaign, &self.packages) {
                    Ok(Active::Default) => Some(Installed::Default),
                    Ok(Active::Custom { metadata, package }) => Some(Installed::Custom {
                        metadata,
                        package: package.map(|item| item.path.clone()),
                    }),
                    Err(error) => {
                        use std::fmt::Write as _;
                        let _ = write!(self.library_issue, "\n{}: {error:#}", campaign.name());
                        None
                    }
                };
            }
        });
        if let Err(error) = result {
            self.library_issue = format!("{error:#}");
        }
        self.selection = selected
            .and_then(|path| self.mods().position(|package| package.path == path))
            .map_or(0, |index| index + 1);
    }

    fn move_by(&mut self, step: isize) {
        match self.screen {
            Screen::Campaigns => {
                self.campaign = self
                    .campaign
                    .saturating_add_signed(step)
                    .min(Campaign::ALL.len() - 1);
            }
            Screen::Mods => {
                let selection = self
                    .selection
                    .saturating_add_signed(step)
                    .min(self.mods().count());
                if selection != self.selection {
                    self.selection = selection;
                    self.delete_staged = false;
                }
            }
        }
    }

    fn handle(&mut self, key: KeyEvent) -> Result<bool> {
        if key.code == KeyCode::Char('Q')
            || (key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL))
        {
            return Ok(true);
        }
        if self.show_help {
            if key.kind == KeyEventKind::Press {
                self.show_help = false;
            }
            return Ok(false);
        }
        if let Some(input) = &mut self.path_input {
            match key.code {
                KeyCode::Esc => self.path_input = None,
                KeyCode::Enter => {
                    let root = locations::find_near(Path::new(input.trim()))?;
                    Manager::new(&root)?;
                    self.install = locations::save(&root)?;
                    self.path_input = None;
                    self.notice.clear();
                    self.screen = Screen::Campaigns;
                    self.refresh();
                }
                KeyCode::Backspace => {
                    input.pop();
                }
                KeyCode::Char(ch)
                    if !key
                        .modifiers
                        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
                {
                    input.push(ch);
                }
                _ => (),
            }
            return Ok(false);
        }

        match key.code {
            KeyCode::Char('q') => return Ok(true),
            KeyCode::Char('?') if key.kind == KeyEventKind::Press => self.show_help = true,
            KeyCode::Esc | KeyCode::Left if matches!(self.screen, Screen::Mods) => {
                self.screen = Screen::Campaigns;
                self.delete_staged = false;
            }
            KeyCode::Esc => return Ok(true),
            KeyCode::Down | KeyCode::Char('j' | 'J') => self.move_by(1),
            KeyCode::Up | KeyCode::Char('k' | 'K') => self.move_by(-1),
            KeyCode::Right | KeyCode::Char('l' | 'L')
                if matches!(self.screen, Screen::Campaigns) =>
            {
                self.open_mods()
            }
            KeyCode::Enter | KeyCode::Char(' ') => match self.screen {
                Screen::Campaigns => self.open_mods(),
                Screen::Mods if self.job.is_none() && key.kind == KeyEventKind::Press => {
                    self.run_mod_action(self.delete_staged)?;
                }
                Screen::Mods => (),
            },
            KeyCode::Delete | KeyCode::Char('d' | 'D')
                if matches!(self.screen, Screen::Mods)
                    && key.kind == KeyEventKind::Press
                    && self.job.is_none()
                    && self.selected_mod().is_some() =>
            {
                if self.delete_staged {
                    self.run_mod_action(true)?;
                } else {
                    self.delete_staged = true;
                    self.notice.clear();
                }
            }
            KeyCode::Char('r') if self.job.is_none() => {
                self.notice.clear();
                self.refresh();
            }
            KeyCode::Char('s') if self.job.is_none() => {
                self.delete_staged = false;
                self.path_input = Some(String::new());
                self.notice.clear();
            }
            _ => (),
        }
        Ok(false)
    }

    fn open_mods(&mut self) {
        self.selection = 0;
        self.delete_staged = false;
        self.screen = Screen::Mods;
    }

    fn run_mod_action(&mut self, delete: bool) -> Result<()> {
        let campaign = self.campaign().to_string();
        // The CLI operation can finish its transaction after the TUI exits.
        let mut command = Command::new(std::env::current_exe()?);
        command
            .arg("--game-dir")
            .arg(&self.install)
            .process_group(0)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let notice = if let Some(package) = self.selected_mod() {
            let (flag, message) = if delete {
                ("--delete", "Deleting mod…")
            } else {
                ("--apply", "Activating campaign…")
            };
            command.args([flag, "--campaign", &campaign, "--"]);
            command.arg(package.path.file_name().unwrap());
            message
        } else {
            command.args(["--restore", &campaign]);
            "Restoring campaign…"
        };
        let child = command.spawn()?;
        self.delete_staged = false;
        self.notice = notice.into();
        self.job = Some(thread::spawn(move || {
            let output = child.wait_with_output()?;
            if !output.status.success() {
                let error = String::from_utf8_lossy(&output.stderr);
                if error.trim().is_empty() {
                    bail!("Campaign operation ended with {}.", output.status);
                }
                bail!("{}", error.trim());
            }
            Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
        }));
        Ok(())
    }

    fn complete_job(&mut self) {
        if !self.job.as_ref().is_some_and(JoinHandle::is_finished) {
            return;
        }
        self.notice = match self.job.take().unwrap().join() {
            Ok(Ok(message)) => message,
            Ok(Err(error)) => format!("{error:#}"),
            Err(_) => "The campaign operation stopped unexpectedly.".to_owned(),
        };
        self.refresh();
    }
}

pub fn run(manager: Manager) -> Result<()> {
    ensure!(
        io::stdin().is_terminal() && io::stdout().is_terminal(),
        "The TUI needs an interactive terminal. Run sc2ccm -h for flags."
    );
    let mut app = App::new(manager.root);
    let (_, rows) = size()?;
    let height = rows.saturating_sub(2).clamp(1, 11);
    enable_raw_mode()?;
    let _mode = TerminalMode;
    execute!(io::stdout(), EnableBracketedPaste)?;
    let mut terminal = Terminal::with_options(
        CrosstermBackend::new(io::stdout()),
        TerminalOptions {
            viewport: Viewport::Inline(height),
        },
    )?;
    let result = event_loop(&mut terminal, &mut app);
    // Erase the prompt's own cells and return the cursor to the line below the command.
    let cleared = terminal.draw(|frame| frame.set_cursor_position(frame.area().as_position()));
    result?;
    cleared?;
    Ok(())
}

struct TerminalMode;

impl Drop for TerminalMode {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        let _ = execute!(io::stdout(), DisableBracketedPaste, Show);
    }
}

fn event_loop(terminal: &mut DefaultTerminal, app: &mut App) -> Result<()> {
    loop {
        app.complete_job();
        terminal.draw(|frame| view::draw(frame, app))?;
        if app.job.is_some() && !event::poll(Duration::from_millis(100))? {
            continue;
        }
        match event::read()? {
            Event::Key(key) if key.kind != KeyEventKind::Release => match app.handle(key) {
                Ok(true) => return Ok(()),
                Ok(false) => (),
                Err(error) => app.notice = format!("{error:#}"),
            },
            Event::Paste(paste) => {
                if let Some(input) = &mut app.path_input {
                    input.extend(paste.chars().filter(|ch| !ch.is_control()));
                }
            }
            _ => (),
        }
    }
}
