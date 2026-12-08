mod view;

use std::{
    io::{self, IsTerminal},
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread::{self, JoinHandle},
    time::{Duration, SystemTime},
};

use anyhow::{Context, Result, bail, ensure};
use crossterm::{
    event::{
        self, DisableBracketedPaste, EnableBracketedPaste, Event, KeyCode, KeyEvent, KeyEventKind,
        KeyModifiers,
    },
    execute,
};
use ratatui::DefaultTerminal;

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
        added_at: Option<SystemTime>,
    },
}

struct App {
    install: Option<PathBuf>,
    screen: Screen,
    campaign: usize,
    selection: usize,
    packages: Vec<Package>,
    active: [Option<Installed>; 4],
    path_input: Option<String>,
    notice: String,
    library_issue: String,
    job: Option<JoinHandle<Result<String>>>,
}

impl App {
    fn new() -> Self {
        let mut app = Self {
            install: None,
            screen: Screen::Campaigns,
            campaign: 0,
            selection: 0,
            packages: Vec::new(),
            active: std::array::from_fn(|_| None),
            path_input: None,
            notice: String::new(),
            library_issue: String::new(),
            job: None,
        };
        match locations::resolve() {
            Ok(root) => {
                app.install = Some(root);
                app.refresh();
            }
            Err(error) => app.notice = format!("{error:#} Press s to set the game folder."),
        }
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

    fn manager(&self) -> Result<Manager> {
        Manager::new(
            self.install
                .as_deref()
                .context("Press s to set the StarCraft II game folder.")?,
        )
    }

    fn refresh(&mut self) {
        let selected = self.selected_mod().map(|package| package.path.clone());
        self.packages.clear();
        self.active = std::array::from_fn(|_| None);
        self.library_issue.clear();

        let result = self.manager().map(|manager| {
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
                        added_at: package.and_then(|item| item.added_at),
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
                self.selection = self
                    .selection
                    .saturating_add_signed(step)
                    .min(self.mods().count());
            }
        }
    }

    fn handle(&mut self, key: KeyEvent) -> Result<bool> {
        if key.code == KeyCode::Char('Q')
            || (key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL))
        {
            return Ok(true);
        }
        if let Some(input) = &mut self.path_input {
            match key.code {
                KeyCode::Esc => self.path_input = None,
                KeyCode::Enter => {
                    let root = locations::validate(Path::new(input.trim()))?;
                    Manager::new(&root)?;
                    self.install = Some(locations::save(&root)?);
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
            KeyCode::Esc => match self.screen {
                Screen::Campaigns => return Ok(true),
                Screen::Mods => self.screen = Screen::Campaigns,
            },
            KeyCode::Down | KeyCode::Char('j' | 'J') => self.move_by(1),
            KeyCode::Up | KeyCode::Char('k' | 'K') => self.move_by(-1),
            KeyCode::Right | KeyCode::Char('l' | 'L')
                if matches!(self.screen, Screen::Campaigns) =>
            {
                self.open_mods()
            }
            KeyCode::Enter | KeyCode::Char(' ') => match self.screen {
                Screen::Campaigns => self.open_mods(),
                Screen::Mods if self.job.is_none() => self.activate()?,
                Screen::Mods => (),
            },
            KeyCode::Char('r') if self.job.is_none() => {
                self.notice.clear();
                self.refresh();
            }
            KeyCode::Char('s') if self.job.is_none() => {
                self.path_input = Some(String::new());
                self.notice.clear();
            }
            _ => (),
        }
        Ok(false)
    }

    fn open_mods(&mut self) {
        self.selection = 0;
        self.screen = Screen::Mods;
    }

    fn activate(&mut self) -> Result<()> {
        let root = self.manager()?.root;
        let campaign = self.campaign().to_string();
        // The CLI operation can finish its transaction after the TUI exits.
        let mut command = Command::new(std::env::current_exe()?);
        command
            .arg("--game-dir")
            .arg(root)
            .process_group(0)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let notice = if let Some(package) = self.selected_mod() {
            command.args(["activate", "--campaign", &campaign, "--"]);
            command.arg(package.path.file_name().unwrap());
            "Activating campaign…"
        } else {
            command.args(["reset", &campaign]);
            "Restoring campaign…"
        };
        let child = command.spawn()?;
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

pub fn run() -> Result<()> {
    ensure!(
        io::stdin().is_terminal() && io::stdout().is_terminal(),
        "The TUI needs an interactive terminal. Run sc2ccm --help for CLI commands."
    );
    let mut app = App::new();
    let mut terminal = ratatui::try_init()?;
    let result = execute!(io::stdout(), EnableBracketedPaste)
        .map_err(anyhow::Error::from)
        .and_then(|()| event_loop(&mut terminal, &mut app));
    let paste_restored = execute!(io::stdout(), DisableBracketedPaste);
    let restored = ratatui::try_restore();
    result?;
    paste_restored?;
    Ok(restored?)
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
