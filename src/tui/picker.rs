use std::{
    collections::VecDeque,
    env, fs,
    io::{BufWriter, Write},
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
};

use anyhow::{Context, Result, bail};
use tempfile::tempdir;

use crate::{files::has_ext, locations};

#[derive(Clone, Copy)]
pub(super) enum Mode {
    Source,
    Import,
}

pub(super) enum Selection {
    Source(PathBuf),
    Imported,
    Cancelled(Option<String>),
}

impl Mode {
    pub(super) fn pick(
        self,
        install: &Path,
        height: u16,
        last_error: Option<&str>,
    ) -> Result<Selection> {
        let state = tempdir()?;
        let (prompt, operation) = match self {
            Self::Source => (
                "StarCraft II executable> ",
                r#""$SC2CCM_EXE" --source -- {}"#,
            ),
            Self::Import => (
                "Import mod> ",
                r#""$SC2CCM_EXE" --game-dir "$SC2CCM_INSTALL" --import -- {}"#,
            ),
        };
        // fzf shell-quotes the selected path. Keep command arguments separate and return
        // a fixed fzf action so that error text is never interpreted as an action.
        let select = format!(
            r#"transform[if {operation} >"$SC2CCM_STATE/output" 2>"$SC2CCM_STATE/attempt"; then
                printf accept
            else
                mv -- "$SC2CCM_STATE/attempt" "$SC2CCM_STATE/error"
                printf '%s' 'transform-footer:head -n 3 "$SC2CCM_STATE/error" | tr -d "\000-\010\013-\037\177"'
            fi]"#
        );
        let binding = format!("enter:{select},double-click:{select}");
        let mut fzf = Command::new("fzf");
        fzf.args([
            "--layout=reverse",
            "--scheme=path",
            "--read0",
            "--no-multi-line",
            "--with-shell=sh -c",
            "--color=footer:1",
            "--height",
            &height.to_string(),
            "--prompt",
            prompt,
            "--bind",
            &binding,
        ])
        .env_remove("FZF_DEFAULT_OPTS")
        .env_remove("FZF_DEFAULT_OPTS_FILE")
        .env("SC2CCM_EXE", env::current_exe()?)
        .env("SC2CCM_INSTALL", install)
        .env("SC2CCM_STATE", state.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::null());
        if let Some(error) = last_error {
            fzf.arg("--footer").arg(footer(error));
        }
        let mut child = fzf.spawn().context("Starting fzf")?;
        let candidates = child.stdin.take().unwrap();
        let roots = search_roots(install);
        let status = thread::scope(|scope| {
            scope.spawn(move || self.write_matches(roots, BufWriter::new(candidates)));
            child.wait()
        })?;
        if status.success() {
            Ok(match self {
                Self::Source => {
                    let output = fs::read_to_string(state.path().join("output"))?;
                    Selection::Source(PathBuf::from(output.strip_suffix('\n').unwrap_or(&output)))
                }
                Self::Import => Selection::Imported,
            })
        } else if matches!(status.code(), Some(1 | 130)) {
            Ok(Selection::Cancelled(
                fs::read_to_string(state.path().join("error")).ok(),
            ))
        } else {
            bail!("fzf stopped with {status}.");
        }
    }

    fn write_matches(self, roots: Vec<PathBuf>, mut output: impl Write) {
        let mut pending = VecDeque::from(roots);
        while let Some(path) = pending.pop_front() {
            let Ok(info) = fs::symlink_metadata(&path) else {
                continue;
            };
            let directory = info.is_dir();
            let selectable = match self {
                Self::Source => {
                    has_ext(&path, "exe")
                        && (info.is_file() || (info.is_symlink() && path.is_file()))
                }
                Self::Import => info.is_file() && has_ext(&path, "zip"),
            };
            if selectable
                && output
                    .write_all(path.as_os_str().as_bytes())
                    .and_then(|()| output.write_all(&[0]))
                    .is_err()
            {
                return;
            }
            if directory && let Ok(entries) = fs::read_dir(&path) {
                pending.extend(entries.filter_map(|entry| entry.ok().map(|entry| entry.path())));
            }
        }
        let _ = output.flush();
    }
}

fn search_roots(install: &Path) -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = [locations::home(), install.to_path_buf()]
        .into_iter()
        .chain(env::current_dir().ok())
        .chain(["/mnt", "/media", "/run/media"].map(PathBuf::from))
        .filter_map(|path| path.canonicalize().ok())
        .filter(|path| path.is_dir())
        .collect();
    roots.sort();
    roots.dedup();
    let mut disjoint: Vec<PathBuf> = Vec::new();
    for root in roots {
        if !disjoint.iter().any(|parent| root.starts_with(parent)) {
            disjoint.push(root);
        }
    }
    disjoint
}

fn footer(error: &str) -> String {
    error
        .lines()
        .take(3)
        .map(|line| {
            line.chars()
                .filter(|ch| !ch.is_control())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}
