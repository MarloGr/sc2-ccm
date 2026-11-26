mod browser;
mod view;

use std::{
    ffi::OsString,
    io::{self, IsTerminal},
    path::{Path, PathBuf},
    thread::{self, JoinHandle},
    time::Duration,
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
    manager::Manager,
};

use browser::{Browser, Purpose};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Focus {
    Campaigns,
    Packages,
}

enum Overlay {
    Help,
    Message { text: String, scroll: u16 },
    Filter(String),
    Path(String),
    Confirm(String, Action),
}

impl Overlay {
    fn message(text: String) -> Self {
        Self::Message { text, scroll: 0 }
    }
}

enum Action {
    Import(Vec<PathBuf>),
    Activate(OsString),
    Reset,
    Remove(OsString),
}

struct Outcome {
    message: String,
    selected: Option<(Campaign, PathBuf)>,
}

struct App {
    install: Option<PathBuf>,
    active: [Option<Result<Metadata>>; 4],
    packages: Vec<Package>,
    issues: Vec<String>,
    campaign: usize,
    focus: Focus,
    selection: usize,
    filter: String,
    preview_scroll: u16,
    browser: Option<Browser>,
    import_start: PathBuf,
    overlay: Option<Overlay>,
    status: String,
    job: Option<JoinHandle<Result<Outcome>>>,
}

impl App {
    fn new() -> Self {
        let home = locations::home();
        let downloads = home.join("Downloads");
        let mut app = Self {
            install: None,
            active: std::array::from_fn(|_| None),
            packages: Vec::new(),
            issues: Vec::new(),
            campaign: 0,
            focus: Focus::Campaigns,
            selection: 0,
            filter: String::new(),
            preview_scroll: 0,
            browser: None,
            import_start: if downloads.is_dir() { downloads } else { home },
            overlay: None,
            status: String::new(),
            job: None,
        };
        match locations::resolve().and_then(|root| Manager::new(&root)) {
            Ok(manager) => {
                app.install = Some(manager.root.clone());
                app.refresh();
            }
            Err(error) => {
                app.status = error
                    .to_string()
                    .lines()
                    .next()
                    .unwrap_or_default()
                    .to_owned();
                if let Err(error) = app.open_browser(Purpose::Install) {
                    app.overlay = Some(Overlay::message(format!("{error:#}")));
                }
            }
        }
        app
    }

    fn campaign(&self) -> Campaign {
        Campaign::ALL[self.campaign]
    }

    fn active_title(&self, index: usize) -> &str {
        match &self.active[index] {
            Some(Ok(info)) => info.title(),
            Some(Err(_)) => "Unavailable",
            None => "",
        }
    }

    fn filtered(&self) -> impl Iterator<Item = &Package> {
        let filter = self.filter.to_lowercase();
        self.packages.iter().filter(move |package| {
            package.campaign == self.campaign()
                && (filter.is_empty()
                    || package.metadata.title().to_lowercase().contains(&filter)
                    || package
                        .path
                        .file_name()
                        .unwrap()
                        .to_string_lossy()
                        .to_lowercase()
                        .contains(&filter))
        })
    }

    fn selected(&self) -> Option<&Package> {
        self.selection
            .checked_sub(1)
            .and_then(|index| self.filtered().nth(index))
    }

    fn manager(&self) -> Result<Manager> {
        Manager::new(
            self.install
                .as_deref()
                .context("Select the StarCraft II installation with s.")?,
        )
    }

    fn refresh(&mut self) {
        let selected = self.selected().map(|package| package.path.clone());
        self.issues.clear();
        self.active = std::array::from_fn(|_| None);
        let result = self.manager().and_then(|manager| {
            self.active = Campaign::ALL.map(|campaign| Some(manager.active(campaign)));
            let (packages, issues) = manager.library()?;
            self.packages = packages;
            self.issues = issues;
            Ok(())
        });
        if let Err(error) = result {
            self.packages.clear();
            self.issues.push(format!("{error:#}"));
        }
        self.selection = selected
            .and_then(|path| self.filtered().position(|package| package.path == path))
            .map_or(0, |index| index + 1);
    }

    fn move_campaign(&mut self, delta: isize) {
        let index = self
            .campaign
            .saturating_add_signed(delta)
            .min(Campaign::ALL.len() - 1);
        if index != self.campaign {
            self.campaign = index;
            self.selection = 0;
            self.preview_scroll = 0;
        }
    }

    fn open_browser(&mut self, purpose: Purpose) -> Result<()> {
        let start = match purpose {
            Purpose::Import => {
                self.manager()?;
                self.import_start.clone()
            }
            Purpose::Install => self.install.clone().unwrap_or_else(locations::home),
        };
        let start = if start.is_dir() {
            start
        } else {
            std::env::current_dir()?
        };
        self.browser = Some(Browser::new(purpose, &start)?);
        Ok(())
    }

    fn handle(&mut self, key: KeyEvent) -> Result<bool> {
        if self.job.is_some() {
            return Ok(false);
        }
        if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
            return Ok(true);
        }
        if let Some(overlay) = self.overlay.take() {
            self.handle_overlay(overlay, key)?;
            return Ok(false);
        }
        if key.code == KeyCode::Char('q') {
            return Ok(true);
        }
        if self.browser.is_some() {
            self.handle_browser(key.code)?;
        } else {
            self.handle_library(key.code)?;
        }
        Ok(false)
    }

    fn handle_overlay(&mut self, overlay: Overlay, key: KeyEvent) -> Result<()> {
        if key.code == KeyCode::Esc {
            return Ok(());
        }
        match overlay {
            Overlay::Help => (),
            Overlay::Message { text, scroll } => {
                let scroll = match key.code {
                    KeyCode::Char('j') | KeyCode::Down => scroll.saturating_add(1),
                    KeyCode::Char('k') | KeyCode::Up => scroll.saturating_sub(1),
                    KeyCode::PageDown => scroll.saturating_add(8),
                    KeyCode::PageUp => scroll.saturating_sub(8),
                    KeyCode::Enter | KeyCode::Char('q') => return Ok(()),
                    _ => scroll,
                };
                self.overlay = Some(Overlay::Message { text, scroll });
            }
            Overlay::Confirm(prompt, action) => match key.code {
                KeyCode::Char('y') | KeyCode::Char('Y') | KeyCode::Enter => self.start(action)?,
                KeyCode::Char('n') | KeyCode::Char('N') => (),
                _ => self.overlay = Some(Overlay::Confirm(prompt, action)),
            },
            Overlay::Filter(mut text) => {
                if key.code == KeyCode::Enter {
                    self.filter = text;
                    self.selection = 0;
                    self.preview_scroll = 0;
                } else {
                    edit(&mut text, key);
                    self.overlay = Some(Overlay::Filter(text));
                }
            }
            Overlay::Path(mut text) => {
                if key.code == KeyCode::Enter {
                    if let Err(error) = self.browser.as_mut().unwrap().open(Path::new(&text)) {
                        self.status = format!("{error:#}");
                        self.overlay = Some(Overlay::Path(text));
                    }
                } else {
                    edit(&mut text, key);
                    self.overlay = Some(Overlay::Path(text));
                }
            }
        }
        Ok(())
    }

    fn handle_library(&mut self, key: KeyCode) -> Result<()> {
        match key {
            KeyCode::Char('j') | KeyCode::Down => self.move_selection(1),
            KeyCode::Char('k') | KeyCode::Up => self.move_selection(-1),
            KeyCode::Char('g') => self.move_selection(isize::MIN),
            KeyCode::Char('G') => self.move_selection(isize::MAX),
            KeyCode::PageDown => self.preview_scroll = self.preview_scroll.saturating_add(8),
            KeyCode::PageUp => self.preview_scroll = self.preview_scroll.saturating_sub(8),
            KeyCode::Char('h') | KeyCode::Left => self.focus = Focus::Campaigns,
            KeyCode::Char('l') | KeyCode::Right => self.focus = Focus::Packages,
            KeyCode::Tab => {
                self.focus = if self.focus == Focus::Campaigns {
                    Focus::Packages
                } else {
                    Focus::Campaigns
                }
            }
            KeyCode::Enter if self.focus == Focus::Campaigns => self.focus = Focus::Packages,
            KeyCode::Enter => {
                self.overlay = Some(match self.selected() {
                    Some(package) => Overlay::Confirm(
                        format!(
                            "Activate {} for {}?\nClose StarCraft II before switching.",
                            package.metadata.title(),
                            package.campaign.name()
                        ),
                        Action::Activate(package.path.file_name().unwrap().to_owned()),
                    ),
                    None => Overlay::Confirm(
                        format!(
                            "Restore {} to default?\nClose StarCraft II before restoring.",
                            self.campaign().name()
                        ),
                        Action::Reset,
                    ),
                });
            }
            KeyCode::Char('i') => self.open_browser(Purpose::Import)?,
            KeyCode::Char('s') => self.open_browser(Purpose::Install)?,
            KeyCode::Char('r') => {
                self.manager()?;
                self.refresh();
                self.status = "Library refreshed.".to_owned();
            }
            KeyCode::Char('/') => {
                self.focus = Focus::Packages;
                self.overlay = Some(Overlay::Filter(self.filter.clone()));
            }
            KeyCode::Esc => {
                self.filter.clear();
                self.selection = 0;
                self.preview_scroll = 0;
            }
            KeyCode::Char('d') if self.focus == Focus::Packages => {
                if let Some(package) = self.selected() {
                    self.overlay = Some(Overlay::Confirm(
                        format!(
                            "Remove {} from the library?\nThe active campaign stays installed.",
                            package.metadata.title()
                        ),
                        Action::Remove(package.path.file_name().unwrap().to_owned()),
                    ));
                }
            }
            KeyCode::Char('p') => {
                let info = match self.selected() {
                    Some(package) => &package.metadata,
                    None => self.active[self.campaign]
                        .as_ref()
                        .context("Select a StarCraft II installation with s.")?
                        .as_ref()
                        .map_err(|error| anyhow::anyhow!("{error:#}"))?,
                };
                let text = info
                    .fields()
                    .iter()
                    .map(|(key, value)| format!("{key}  {value}"))
                    .collect::<Vec<_>>()
                    .join("\n");
                self.overlay = Some(Overlay::message(text));
            }
            KeyCode::Char('!') if !self.issues.is_empty() => {
                self.overlay = Some(Overlay::message(self.issues.join("\n\n")))
            }
            KeyCode::Char('?') => self.overlay = Some(Overlay::Help),
            _ => (),
        }
        Ok(())
    }

    fn move_selection(&mut self, delta: isize) {
        if self.focus == Focus::Campaigns {
            self.move_campaign(delta);
        } else {
            self.selection = self
                .selection
                .saturating_add_signed(delta)
                .min(self.filtered().count());
            self.preview_scroll = 0;
        }
    }

    fn handle_browser(&mut self, key: KeyCode) -> Result<()> {
        let browser = self.browser.as_mut().unwrap();
        let importing = browser.purpose == Purpose::Import;
        match key {
            KeyCode::Esc => self.browser = None,
            KeyCode::Char('j') | KeyCode::Down => browser.move_by(1),
            KeyCode::Char('k') | KeyCode::Up => browser.move_by(-1),
            KeyCode::Char('g') => browser.move_by(isize::MIN),
            KeyCode::Char('G') => browser.move_by(isize::MAX),
            KeyCode::PageDown => browser.move_by(10),
            KeyCode::PageUp => browser.move_by(-10),
            KeyCode::Char('h') | KeyCode::Left | KeyCode::Backspace => browser.up()?,
            KeyCode::Char('l') | KeyCode::Right | KeyCode::Enter => {
                if let Some(path) = browser.current().map(Path::to_owned) {
                    if path.is_dir() {
                        browser.open(&path)?;
                    } else if key == KeyCode::Enter && importing {
                        self.start_import(false)?;
                    }
                }
            }
            KeyCode::Char(' ') if importing => {
                if let Some(path) = browser.current().map(Path::to_owned) {
                    if !browser.marked.remove(&path) {
                        browser.marked.insert(path);
                    }
                    browser.move_by(1);
                }
            }
            KeyCode::Char('i') if importing => self.start_import(false)?,
            KeyCode::Char('I') if importing => self.start_import(true)?,
            KeyCode::Char('i') if !importing => {
                let manager = Manager::new(&browser.cwd)?;
                locations::save(&manager.root)?;
                self.status = format!("Using {}", manager.root.display());
                self.install = Some(manager.root);
                self.selection = 0;
                self.filter.clear();
                self.browser = None;
                self.refresh();
            }
            KeyCode::Char(':') => self.overlay = Some(Overlay::Path(String::new())),
            KeyCode::Char('.') => browser.toggle_hidden()?,
            KeyCode::Char('~') => browser.open(&locations::home())?,
            KeyCode::Tab if !importing => browser.next_install()?,
            KeyCode::Char('?') => self.overlay = Some(Overlay::Help),
            _ => (),
        }
        Ok(())
    }

    fn start_import(&mut self, current_dir: bool) -> Result<()> {
        let browser = self.browser.as_ref().unwrap();
        let paths = if current_dir {
            vec![browser.cwd.clone()]
        } else if browser.marked.is_empty() {
            vec![
                browser
                    .current()
                    .context("Select a ZIP or campaign folder.")?
                    .to_owned(),
            ]
        } else {
            browser.marked.iter().cloned().collect()
        };
        self.import_start = browser.cwd.clone();
        self.start(Action::Import(paths))?;
        self.browser = None;
        Ok(())
    }

    fn start(&mut self, action: Action) -> Result<()> {
        let manager = self.manager()?;
        let campaign = self.campaign();
        self.status = match &action {
            Action::Import(_) => "Importing packages…",
            Action::Activate(_) => "Activating campaign…",
            Action::Reset => "Restoring campaign…",
            Action::Remove(_) => "Removing package…",
        }
        .to_owned();
        self.job = Some(thread::spawn(move || {
            let mut selected = None;
            let message = match action {
                Action::Import(paths) => {
                    let mut titles = Vec::new();
                    let mut errors = Vec::new();
                    for path in paths {
                        match manager.import(&path) {
                            Ok(package) => {
                                titles.push(package.metadata.title().to_owned());
                                selected = Some((package.campaign, package.path));
                            }
                            Err(error) => errors.push(format!("{}: {error:#}", path.display())),
                        }
                    }
                    if !errors.is_empty() {
                        bail!(
                            "Imported {} package(s).\n\n{}",
                            titles.len(),
                            errors.join("\n\n")
                        );
                    }
                    format!("Imported {}.", titles.join(", "))
                }
                Action::Activate(name) => format!(
                    "Activated {}.",
                    manager.activate(&name, Some(campaign))?.title()
                ),
                Action::Reset => {
                    manager.reset(campaign)?;
                    format!("Restored {} to default.", campaign.name())
                }
                Action::Remove(name) => {
                    format!("Removed {}.", manager.remove_package(&name)?.title())
                }
            };
            Ok(Outcome { message, selected })
        }));
        Ok(())
    }

    fn complete_job(&mut self) {
        if !self.job.as_ref().is_some_and(JoinHandle::is_finished) {
            return;
        }
        let job = self.job.take().unwrap();
        self.refresh();
        match job.join() {
            Ok(Ok(outcome)) => {
                self.status = outcome.message;
                if let Some((campaign, path)) = outcome.selected {
                    self.move_campaign(
                        Campaign::ALL
                            .iter()
                            .position(|item| *item == campaign)
                            .unwrap() as isize
                            - self.campaign as isize,
                    );
                    self.filter.clear();
                    let selection = self
                        .filtered()
                        .position(|package| package.path == path)
                        .map_or(0, |index| index + 1);
                    self.selection = selection;
                    self.focus = Focus::Packages;
                }
            }
            Ok(Err(error)) => {
                self.status = "Campaign operation failed.".to_owned();
                self.overlay = Some(Overlay::message(format!("{error:#}")));
            }
            Err(_) => {
                self.overlay = Some(Overlay::message(
                    "The campaign operation stopped unexpectedly.".to_owned(),
                ))
            }
        }
    }
}

fn edit(text: &mut String, key: KeyEvent) {
    match key.code {
        KeyCode::Backspace => {
            text.pop();
        }
        KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => text.clear(),
        KeyCode::Char(ch)
            if !key
                .modifiers
                .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
        {
            text.push(ch)
        }
        _ => (),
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
    // Let transactions finish even if the terminal disconnects mid-operation.
    if let Some(job) = app.job.take() {
        let _ = job.join();
    }
    result?;
    paste_restored?;
    Ok(restored?)
}

fn event_loop(terminal: &mut DefaultTerminal, app: &mut App) -> Result<()> {
    loop {
        app.complete_job();
        terminal.draw(|frame| view::draw(frame, app))?;
        if app.job.is_some() && !event::poll(Duration::from_millis(150))? {
            continue;
        }
        match event::read()? {
            Event::Key(key) if key.kind != KeyEventKind::Release => match app.handle(key) {
                Ok(true) => return Ok(()),
                Ok(false) => (),
                Err(error) => app.overlay = Some(Overlay::message(format!("{error:#}"))),
            },
            Event::Paste(paste) => {
                if let Some(Overlay::Filter(text) | Overlay::Path(text)) = &mut app.overlay {
                    text.extend(paste.chars().filter(|ch| !ch.is_control()));
                }
            }
            _ => (),
        }
    }
}
