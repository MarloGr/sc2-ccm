use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

use anyhow::{Result, ensure};

use crate::{
    files::{entries, has_ext},
    locations,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    Import,
    Install,
}

pub struct Browser {
    pub purpose: Purpose,
    pub cwd: PathBuf,
    pub paths: Vec<PathBuf>,
    pub selected: usize,
    pub parent: Vec<PathBuf>,
    pub preview: Vec<PathBuf>,
    pub marked: BTreeSet<PathBuf>,
    pub hidden: bool,
    installs: Vec<PathBuf>,
}

impl Browser {
    pub fn new(purpose: Purpose, start: &Path) -> Result<Self> {
        let installs = if purpose == Purpose::Install {
            locations::discover()
        } else {
            Vec::new()
        };
        let start = if installs.iter().any(|install| install == start) {
            start.to_owned()
        } else {
            installs
                .first()
                .cloned()
                .unwrap_or_else(|| start.to_owned())
        };
        let mut browser = Self {
            purpose,
            cwd: PathBuf::new(),
            paths: Vec::new(),
            selected: 0,
            parent: Vec::new(),
            preview: Vec::new(),
            marked: BTreeSet::new(),
            hidden: false,
            installs,
        };
        browser.open(&start)?;
        Ok(browser)
    }

    pub fn current(&self) -> Option<&Path> {
        self.paths.get(self.selected).map(PathBuf::as_path)
    }

    fn browse(&self, path: &Path, limit: bool) -> Result<Vec<PathBuf>> {
        let mut paths = entries(path)?;
        paths.retain(|path| {
            (self.hidden
                || !path
                    .file_name()
                    .unwrap()
                    .as_encoded_bytes()
                    .starts_with(b"."))
                && (!limit
                    || path.is_dir()
                    || self.purpose == Purpose::Import && has_ext(path, "zip"))
        });
        paths.sort_by_cached_key(|path| {
            (
                !path.is_dir(),
                path.file_name().unwrap().to_string_lossy().to_lowercase(),
            )
        });
        Ok(paths)
    }

    pub fn open(&mut self, path: &Path) -> Result<()> {
        let candidate = locations::expand(path);
        let candidate = if candidate.is_absolute() {
            candidate
        } else {
            self.cwd.join(candidate)
        };
        let path = candidate.canonicalize()?;
        let mut selected = None;
        let directory = if path.is_dir() {
            path
        } else {
            ensure!(
                self.purpose == Purpose::Import && has_ext(&path, "zip"),
                "Select a directory or a ZIP."
            );
            selected = Some(path.clone());
            path.parent().unwrap().to_owned()
        };
        let mut paths = self.browse(&directory, true)?;
        if let Some(path) = selected.as_ref().filter(|path| !paths.contains(path)) {
            paths.insert(0, path.clone());
        }
        let parent = directory
            .parent()
            .and_then(|path| self.browse(path, true).ok())
            .unwrap_or_default();
        self.cwd = directory;
        self.paths = paths;
        self.parent = parent;
        self.selected = selected
            .and_then(|path| self.paths.iter().position(|option| *option == path))
            .unwrap_or(0);
        self.update_preview();
        Ok(())
    }

    pub fn up(&mut self) -> Result<()> {
        let previous = self.cwd.clone();
        if let Some(parent) = previous.parent() {
            self.open(parent)?;
            self.select_path(&previous);
        }
        Ok(())
    }

    pub fn move_by(&mut self, delta: isize) {
        self.selected = self
            .selected
            .saturating_add_signed(delta)
            .min(self.paths.len().saturating_sub(1));
        self.update_preview();
    }

    pub fn select_path(&mut self, path: &Path) {
        if let Some(index) = self.paths.iter().position(|option| option == path) {
            self.selected = index;
        }
        self.update_preview();
    }

    pub fn toggle_hidden(&mut self) -> Result<()> {
        let selected = self.current().map(Path::to_owned);
        self.hidden = !self.hidden;
        self.open(&self.cwd.clone())?;
        if let Some(path) = selected {
            self.select_path(&path);
        }
        Ok(())
    }

    pub fn next_install(&mut self) -> Result<()> {
        if !self.installs.is_empty() {
            let index = self
                .installs
                .iter()
                .position(|path| *path == self.cwd)
                .map_or(0, |index| (index + 1) % self.installs.len());
            self.open(&self.installs[index].clone())?;
        }
        Ok(())
    }

    fn update_preview(&mut self) {
        self.preview = self
            .current()
            .filter(|path| path.is_dir())
            .and_then(|path| self.browse(path, false).ok())
            .unwrap_or_default();
    }
}
