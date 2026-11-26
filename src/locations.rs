use std::{
    collections::BTreeSet,
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail, ensure};

use crate::files::{child, entries};

pub fn home() -> PathBuf {
    env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn expand(path: &Path) -> PathBuf {
    match path.strip_prefix("~") {
        Ok(suffix) => home().join(suffix),
        Err(_) => path.to_path_buf(),
    }
}

fn config_path() -> PathBuf {
    env::var_os("XDG_CONFIG_HOME")
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home().join(".config"))
        .join("sc2ccm/dir")
}

pub fn validate(path: &Path) -> Result<PathBuf> {
    let path = expand(path);
    let location = path
        .canonicalize()
        .with_context(|| format!("Opening {}", path.display()))?;
    let executable = child(&location, "StarCraft II.exe")?;
    ensure!(
        executable.is_file(),
        "Select the folder containing StarCraft II.exe: {}",
        location.display()
    );
    Ok(location)
}

pub fn discover() -> Vec<PathBuf> {
    let home = home();
    let mut prefixes = vec![home.join(".wine")];
    if let Some(prefix) = env::var_os("WINEPREFIX").filter(|path| !path.is_empty()) {
        prefixes.push(expand(Path::new(&prefix)));
    }
    for entry in entries(&home.join("Games")).unwrap_or_default() {
        prefixes.extend([entry.join("prefix"), entry.join("pfx"), entry]);
    }
    for folder in [
        ".local/share/lutris/prefixes",
        ".local/share/bottles/bottles",
        ".var/app/com.usebottles.bottles/data/bottles/bottles",
    ] {
        prefixes.extend(entries(&home.join(folder)).unwrap_or_default());
    }
    for folder in [
        ".steam/steam/steamapps/compatdata",
        ".local/share/Steam/steamapps/compatdata",
        ".var/app/com.valvesoftware.Steam/data/Steam/steamapps/compatdata",
    ] {
        prefixes.extend(
            entries(&home.join(folder))
                .unwrap_or_default()
                .into_iter()
                .map(|entry| entry.join("pfx")),
        );
    }

    let mut candidates = BTreeSet::new();
    for parent in
        [home.clone(), home.join("Games")]
            .into_iter()
            .chain(prefixes.into_iter().flat_map(|prefix| {
                ["Program Files (x86)", "Program Files", "Games"]
                    .map(|folder| prefix.join("drive_c").join(folder))
            }))
    {
        if let Ok(location) = child(&parent, "StarCraft II").and_then(|path| validate(&path)) {
            candidates.insert(location);
        }
    }
    candidates.into_iter().collect()
}

pub fn resolve() -> Result<PathBuf> {
    let config = config_path();
    match fs::read_to_string(&config) {
        Ok(value) => return validate(Path::new(value.trim())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => (),
        Err(error) => return Err(error).with_context(|| format!("Reading {}", config.display())),
    }
    match discover().as_slice() {
        [only] => Ok(only.clone()),
        [] => bail!("No SC2 installation found. Run sc2ccm dir PATH."),
        paths => {
            let locations: Vec<_> = paths.iter().map(|path| path.to_string_lossy()).collect();
            bail!(
                "Multiple SC2 installations found. Select one with sc2ccm dir PATH:\n{}",
                locations.join("\n")
            );
        }
    }
}

pub fn save(path: &Path) -> Result<PathBuf> {
    let location = validate(path)?;
    let path = config_path();
    let folder = path.parent().unwrap();
    let location_text = location
        .to_str()
        .context("The SC2 path must be valid UTF-8 to save it")?;
    fs::create_dir_all(folder)?;
    let mut file = tempfile::NamedTempFile::new_in(folder)?;
    writeln!(file, "{location_text}")?;
    file.persist(path)?;
    Ok(location)
}
