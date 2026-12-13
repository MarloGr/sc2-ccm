mod picker;
mod view;

use std::{
    io::{self, IsTerminal},
    os::unix::process::CommandExt,
    path::PathBuf,
    process::{Command, Stdio},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use anyhow::{Result, bail, ensure};
use crossterm::{
    cursor::Show,
    event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers},
    execute,
    terminal::{disable_raw_mode, enable_raw_mode, size},
};
use ratatui::{DefaultTerminal, Terminal, TerminalOptions, Viewport, backend::CrosstermBackend};

use crate::{
    campaign::{Campaign, Metadata, Package},
    manager::{Active, Manager},
};

pub const DEFAULT_MOD_LINES: u16 = 5;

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
    mod_lines: u16,
    delete_staged: bool,
    packages: Vec<Package>,
    active: [Option<Installed>; 4],
    show_help: bool,
    refresh_flash_until: Option<Instant>,
    last_error: Option<String>,
    job: Option<JoinHandle<Result<bool>>>,
}

impl App {
    fn new(install: PathBuf, mod_lines: u16) -> Self {
        let mut app = Self {
            install,
            screen: Screen::Campaigns,
            campaign: 0,
            selection: 0,
            mod_lines,
            delete_staged: false,
            packages: Vec::new(),
            active: std::array::from_fn(|_| None),
            show_help: false,
            refresh_flash_until: None,
            last_error: None,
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
        self.last_error = None;
        self.delete_staged = false;
        let selected = self.selected_mod().map(|package| package.path.clone());
        self.packages.clear();
        self.active = std::array::from_fn(|_| None);

        let result = Manager::new(&self.install).map(|manager| {
            match manager.library() {
                Ok((packages, mut errors)) => {
                    self.packages = packages;
                    if let Some(error) = errors.pop() {
                        self.last_error = Some(error);
                    }
                }
                Err(error) => self.last_error = Some(format!("{error:#}")),
            }

            for (index, campaign) in Campaign::ALL.into_iter().enumerate() {
                self.active[index] = match manager.active_campaign(campaign, &self.packages) {
                    Ok(Active::Default) => Some(Installed::Default),
                    Ok(Active::Custom { metadata, package }) => Some(Installed::Custom {
                        metadata,
                        package: package.map(|item| item.path.clone()),
                    }),
                    Err(error) => {
                        self.last_error = Some(format!("{}: {error:#}", campaign.name()));
                        None
                    }
                };
            }
        });
        if let Err(error) = result {
            self.last_error = Some(format!("{error:#}"));
        }
        self.selection = selected
            .and_then(|path| self.mods().position(|package| package.path == path))
            .map_or(0, |index| index + 1);
    }

    fn move_by(&mut self, step: isize) {
        let wrap =
            |index: usize, len: usize| (index as isize + step).rem_euclid(len as isize) as usize;
        match self.screen {
            Screen::Campaigns => {
                self.campaign = wrap(self.campaign, Campaign::ALL.len());
            }
            Screen::Mods => {
                let selection = wrap(self.selection, self.mods().count() + 1);
                if selection != self.selection {
                    self.selection = selection;
                    self.delete_staged = false;
                }
            }
        }
    }

    fn handle(&mut self, key: KeyEvent, terminal: &mut DefaultTerminal) -> Result<bool> {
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
        match key.code {
            KeyCode::Char('q') => return Ok(true),
            KeyCode::Char('?') if key.kind == KeyEventKind::Press => self.show_help = true,
            KeyCode::Esc | KeyCode::Left | KeyCode::Char('h' | 'H')
                if matches!(self.screen, Screen::Mods) =>
            {
                self.screen = Screen::Campaigns;
                self.delete_staged = false;
            }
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
                }
            }
            KeyCode::Char('r') if self.job.is_none() => {
                self.refresh();
                self.refresh_flash_until = Some(Instant::now() + Duration::from_millis(500));
            }
            KeyCode::Char('s') if self.job.is_none() => {
                self.open_picker(terminal, picker::Mode::Source)?;
            }
            KeyCode::Char('i') if self.job.is_none() => {
                self.open_picker(terminal, picker::Mode::Import)?;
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

    fn open_picker(&mut self, terminal: &mut DefaultTerminal, mode: picker::Mode) -> Result<()> {
        self.delete_staged = false;
        let frame = terminal.draw(|frame| frame.set_cursor_position(frame.area().as_position()))?;
        let height = frame.buffer.area.height;
        disable_raw_mode()?;
        let picked = mode.pick(&self.install, height, self.last_error.as_deref());
        enable_raw_mode()?;

        match picked? {
            picker::Selection::Source(root) => {
                self.install = root;
                self.screen = Screen::Campaigns;
                self.refresh();
            }
            picker::Selection::Imported => self.refresh(),
            picker::Selection::Cancelled(Some(error)) => self.last_error = Some(error),
            picker::Selection::Cancelled(None) => (),
        }
        Ok(())
    }

    fn run_mod_action(&mut self, delete: bool) -> Result<()> {
        let campaign = self.campaign().to_string();
        let mut command = Command::new(std::env::current_exe()?);
        command
            .arg("--game-dir")
            .arg(&self.install)
            .process_group(0)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        if let Some(package) = self.selected_mod() {
            let flag = if delete { "--delete" } else { "--apply" };
            command.args([flag, "--campaign", &campaign, "--"]);
            command.arg(package.path.file_name().unwrap());
        } else {
            command.args(["--restore", &campaign]);
        }
        let child = command.spawn()?;
        self.delete_staged = false;
        self.job = Some(thread::spawn(move || {
            let output = child.wait_with_output()?;
            if !output.status.success() {
                let error = String::from_utf8_lossy(&output.stderr);
                if error.trim().is_empty() {
                    bail!("Campaign operation ended with {}.", output.status);
                }
                bail!("{}", error.trim());
            }
            Ok(delete)
        }));
        Ok(())
    }

    fn complete_job(&mut self) {
        if !self.job.as_ref().is_some_and(JoinHandle::is_finished) {
            return;
        }
        let result = self.job.take().unwrap().join();
        let previous_selection = self.selection;
        self.refresh();
        match result {
            Ok(Ok(true)) if self.selection == 0 => {
                self.selection = previous_selection.min(self.mods().count());
            }
            Ok(Ok(_)) => (),
            Ok(Err(error)) => self.last_error = Some(format!("{error:#}")),
            Err(_) => {
                self.last_error = Some("The campaign operation stopped unexpectedly.".to_owned())
            }
        }
    }
}

pub fn run(manager: Manager, mod_lines: u16) -> Result<()> {
    ensure!(
        io::stdin().is_terminal() && io::stdout().is_terminal(),
        "The TUI needs an interactive terminal. Run sc2ccm -h for flags."
    );
    let mut app = App::new(manager.root, mod_lines);
    let (_, rows) = size()?;
    let requested_height = mod_lines.max(DEFAULT_MOD_LINES).saturating_add(6);
    let height = rows.saturating_sub(2).clamp(1, requested_height);
    enable_raw_mode()?;
    let _mode = TerminalMode;
    let mut terminal = Terminal::with_options(
        CrosstermBackend::new(io::stdout()),
        TerminalOptions {
            viewport: Viewport::Inline(height),
        },
    )?;
    let result = event_loop(&mut terminal, &mut app);
    let cleared = terminal.draw(|frame| frame.set_cursor_position(frame.area().as_position()));
    result?;
    cleared?;
    Ok(())
}

struct TerminalMode;

impl Drop for TerminalMode {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        let _ = execute!(io::stdout(), Show);
    }
}

fn event_loop(terminal: &mut DefaultTerminal, app: &mut App) -> Result<()> {
    loop {
        app.complete_job();
        if app
            .refresh_flash_until
            .is_some_and(|deadline| deadline <= Instant::now())
        {
            app.refresh_flash_until = None;
        }
        terminal.draw(|frame| view::draw(frame, app))?;
        let mut timeout = app
            .refresh_flash_until
            .map(|deadline| deadline.saturating_duration_since(Instant::now()));
        if app.job.is_some() {
            let job_poll = Duration::from_millis(100);
            timeout = Some(timeout.map_or(job_poll, |duration| duration.min(job_poll)));
        }
        if let Some(duration) = timeout
            && !event::poll(duration)?
        {
            continue;
        }
        match event::read()? {
            Event::Key(key) if key.kind != KeyEventKind::Release => match app.handle(key, terminal)
            {
                Ok(true) => return Ok(()),
                Ok(false) => (),
                Err(error) => app.last_error = Some(format!("{error:#}")),
            },
            _ => (),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, path::Path};

    use ratatui::{
        Terminal,
        backend::TestBackend,
        style::{Color, Modifier},
    };
    use tempfile::TempDir;

    use super::{App, DEFAULT_MOD_LINES, Screen, view};
    use crate::{campaign::Campaign, manager::Manager};

    fn game() -> TempDir {
        let game = tempfile::tempdir().unwrap();
        fs::write(game.path().join("StarCraft II.exe"), "").unwrap();
        let package = game.path().join("Maps/CustomCampaigns/Fixture");
        fs::create_dir_all(&package).unwrap();
        fs::write(
            package.join("metadata.txt"),
            "title=Fixture\ncampaign=wol\nauthor=Test Author\nversion=2.3.4\ndesc=Test description\n",
        )
        .unwrap();
        game
    }

    fn render(app: &App) -> Terminal<TestBackend> {
        let mut terminal = Terminal::new(TestBackend::new(72, 11)).unwrap();
        terminal.draw(|frame| view::draw(frame, app)).unwrap();
        terminal
    }

    fn lines(terminal: &Terminal<TestBackend>) -> Vec<String> {
        let buffer = terminal.backend().buffer();
        (0..buffer.area.height)
            .map(|y| {
                (0..buffer.area.width)
                    .map(|x| buffer[(x, y)].symbol())
                    .collect::<String>()
                    .trim_end()
                    .to_owned()
            })
            .collect()
    }

    #[test]
    fn help_shows_the_requested_controls_and_styles() {
        let game = game();
        let mut app = App::new(game.path().to_path_buf(), DEFAULT_MOD_LINES);
        app.show_help = true;
        let terminal = render(&app);
        assert_eq!(
            &lines(&terminal)[..8],
            [
                "navigation: ← ↓ ↑ → (h,j,k,l)",
                "quit: q",
                "delete: d",
                "refresh: r",
                "import zip: i",
                "set SC2 exe path: s",
                "",
                "press any key to return.",
            ]
        );
        let buffer = terminal.backend().buffer();
        assert!(buffer[(0, 0)].modifier.contains(Modifier::DIM));
        assert_eq!(buffer[(12, 0)].fg, Color::Indexed(3));
    }

    #[test]
    fn both_lists_wrap_and_moving_cancels_staged_deletion() {
        let game = game();
        let mut app = App::new(game.path().to_path_buf(), DEFAULT_MOD_LINES);

        app.move_by(-1);
        assert_eq!(app.campaign(), Campaign::Nco);
        app.move_by(1);
        assert_eq!(app.campaign(), Campaign::Wol);

        app.open_mods();
        app.move_by(-1);
        assert_eq!(app.selected_mod().unwrap().metadata.title(), "Fixture");
        app.delete_staged = true;
        app.move_by(1);
        assert_eq!(app.selection, 0);
        assert!(!app.delete_staged);

        app.screen = Screen::Campaigns;
        app.move_by(1);
        app.open_mods();
        app.move_by(-1);
        assert_eq!(app.selection, 0);
    }

    #[test]
    fn campaign_and_mod_render_metadata_and_hide_unknown_version() {
        let game = game();
        Manager::new(game.path())
            .unwrap()
            .activate(Path::new("Fixture").as_os_str(), Some(Campaign::Wol))
            .unwrap();
        let mut app = App::new(game.path().to_path_buf(), DEFAULT_MOD_LINES);

        let terminal = render(&app);
        let campaign_lines = lines(&terminal);
        assert_eq!(campaign_lines[1], "> [WoL ] Fixture 2.3.4");
        assert_eq!(
            &campaign_lines[6..9],
            ["Author Test Author", "Version 2.3.4", "1 Mods"]
        );
        let buffer = terminal.backend().buffer();
        assert!(buffer[(0, 7)].modifier.contains(Modifier::DIM));
        assert_eq!(buffer[(8, 7)].fg, Color::Indexed(7));

        app.open_mods();
        let defaults = lines(&render(&app));
        assert_eq!(defaults[0], "Wings of Liberty");
        assert!(
            defaults
                .iter()
                .any(|line| line == "Author Blizzard Entertainment")
        );
        assert!(!defaults.iter().any(|line| line.starts_with("Version")));

        app.move_by(1);
        let mods = lines(&render(&app));
        assert_eq!(
            &mods[2..7],
            [
                "> [*] Fixture",
                "",
                "Author Test Author",
                "Version 2.3.4",
                "Test description"
            ]
        );
    }

    #[test]
    fn staged_deletion_and_latest_error_render_in_red() {
        let game = game();
        let mut app = App::new(game.path().to_path_buf(), DEFAULT_MOD_LINES);
        app.open_mods();
        app.move_by(1);
        app.delete_staged = true;
        app.last_error = Some("A recoverable error".to_owned());

        let terminal = render(&app);
        let rendered = lines(&terminal);
        assert_eq!(rendered[2], "  > [ ] Fixture");
        assert_eq!(rendered[6], "Confirm deletion?");
        assert_eq!(rendered[10], "A recoverable error");
        for (x, y) in [(2, 2), (8, 2), (0, 6), (0, 10)] {
            assert_eq!(terminal.backend().buffer()[(x, y)].fg, Color::Indexed(1));
        }

        app.refresh();
        assert!(app.last_error.is_none());
        assert!(!app.delete_staged);
        assert_eq!(app.selected_mod().unwrap().metadata.title(), "Fixture");
    }
}
