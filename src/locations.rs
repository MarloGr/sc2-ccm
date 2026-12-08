use std::{
    collections::BTreeSet,
    env, fs,
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail, ensure};

use crate::files::{child, entries};

#[derive(Debug)]
pub struct Unavailable;

impl std::fmt::Display for Unavailable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Unable to locate StarCraft 2 game files. Use 'sc2-ccm -h' for help")
    }
}

impl std::error::Error for Unavailable {}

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
    let location = if location.is_file() && crate::files::name_is(&location, "StarCraft II.exe") {
        location.parent().unwrap().to_path_buf()
    } else {
        location
    };
    let executable = child(&location, "StarCraft II.exe")?;
    ensure!(
        executable.is_file(),
        "Select the folder containing StarCraft II.exe: {}",
        location.display()
    );
    Ok(location)
}

pub fn find_near(path: &Path) -> Result<PathBuf> {
    if path.as_os_str().is_empty() {
        return Err(Unavailable.into());
    }
    let path = std::path::absolute(expand(path))?;
    let path = path.canonicalize().unwrap_or(path);
    if let Ok(location) = validate(&path) {
        return Ok(location);
    }

    let mut descendants = vec![path.clone()];
    let mut ancestors = path.ancestors().skip(1);
    for depth in 1..=2 {
        descendants = descendants
            .iter()
            .flat_map(|directory| entries(directory).unwrap_or_default())
            .filter(|entry| entry.is_dir())
            .collect();
        let matches: BTreeSet<_> = ancestors
            .next()
            .into_iter()
            .chain(descendants.iter().map(PathBuf::as_path))
            .filter_map(|candidate| validate(candidate).ok())
            .collect();
        match matches.len() {
            0 => (),
            1 => return Ok(matches.into_iter().next().unwrap()),
            _ => {
                let locations: Vec<_> = matches.iter().map(|path| path.to_string_lossy()).collect();
                bail!(
                    "Multiple StarCraft II installations found at distance {depth} from {}. Specify one of these paths:\n{}",
                    path.display(),
                    locations.join("\n")
                );
            }
        }
    }
    Err(Unavailable.into())
}

fn wine_installations(prefix: &Path) -> BTreeSet<PathBuf> {
    let mut candidates = BTreeSet::new();
    let drive = prefix.join("drive_c");
    for folder in ["Program Files (x86)", "Program Files", "Games"] {
        if let Ok(location) = child(&drive, folder)
            .and_then(|path| child(&path, "StarCraft II"))
            .and_then(|path| validate(&path))
        {
            candidates.insert(location);
        }
    }
    if let Some(location) = registry_installation(prefix) {
        candidates.insert(location);
    }
    candidates
}

fn registry_installation(prefix: &Path) -> Option<PathBuf> {
    let registry = fs::File::open(prefix.join("system.reg")).ok()?;
    let mut starcraft = false;
    for line in BufReader::new(registry)
        .lines()
        .map_while(std::result::Result::ok)
    {
        if line.starts_with('[') {
            starcraft = line.split_once(']').is_some_and(|(key, _)| {
                key.to_ascii_lowercase()
                    .ends_with(r"\\uninstall\\starcraft ii")
            });
        } else if starcraft
            && let Some(value) = line
                .strip_prefix("\"InstallLocation\"=\"")
                .and_then(|value| value.strip_suffix('"'))
            && let Some((letter, relative)) = value.split_once(r":\\")
            && letter.len() == 1
            && letter.as_bytes()[0].is_ascii_alphabetic()
        {
            let letter = letter.to_ascii_lowercase();
            let drive = if letter == "c" {
                prefix.join("drive_c")
            } else {
                prefix.join("dosdevices").join(format!("{letter}:"))
            };
            let path = relative
                .split(r"\\")
                .filter(|part| !part.is_empty())
                .try_fold(drive, |parent, part| child(&parent, part));
            if let Ok(location) = path.and_then(|path| validate(&path)) {
                return Some(location);
            }
        }
    }
    None
}

fn discover() -> BTreeSet<PathBuf> {
    let home = home();
    let mut prefixes = vec![home.join(".wine")];
    let games = entries(&home.join("Games")).unwrap_or_default();
    prefixes.extend(games.iter().cloned());
    let data = env::var_os("XDG_DATA_HOME")
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".local/share"));
    for folder in [
        data.join("lutris/prefixes"),
        data.join("bottles/bottles"),
        home.join(".var/app/com.usebottles.bottles/data/bottles/bottles"),
        home.join(".steam/steam/steamapps/compatdata"),
        data.join("Steam/steamapps/compatdata"),
        home.join(".var/app/com.valvesoftware.Steam/data/Steam/steamapps/compatdata"),
    ] {
        prefixes.extend(entries(&folder).unwrap_or_default());
    }

    let prefixes: BTreeSet<_> = prefixes
        .into_iter()
        .flat_map(|prefix| [prefix.join("prefix"), prefix.join("pfx"), prefix])
        .filter_map(|path| path.canonicalize().ok())
        .filter(|path| path.join("drive_c").is_dir())
        .collect();
    let mut candidates: BTreeSet<_> = games
        .iter()
        .filter_map(|path| validate(path).ok())
        .collect();
    if let Ok(location) = child(&home, "StarCraft II").and_then(|path| validate(&path)) {
        candidates.insert(location);
    }
    candidates.extend(
        prefixes
            .iter()
            .flat_map(|prefix| wine_installations(prefix)),
    );
    candidates
}

pub fn resolve() -> Result<PathBuf> {
    if let Ok(value) = fs::read_to_string(config_path())
        && let Ok(location) = validate(Path::new(value.trim()))
    {
        return Ok(location);
    }
    if let Ok(cwd) = env::current_dir()
        && let Some(location) = cwd.ancestors().find_map(|path| validate(path).ok())
    {
        return Ok(location);
    }
    if let Some(prefix) = env::var_os("WINEPREFIX").filter(|path| !path.is_empty()) {
        let locations = wine_installations(&expand(Path::new(&prefix)));
        if locations.len() == 1 {
            return Ok(locations.into_iter().next().unwrap());
        }
    }
    let paths = discover();
    match paths.len() {
        0 => Err(Unavailable.into()),
        1 => Ok(paths.into_iter().next().unwrap()),
        _ => {
            let locations: Vec<_> = paths.iter().map(|path| path.to_string_lossy()).collect();
            bail!(
                "Multiple SC2 installations found. Use sc2ccm --source PATH to select one.\n{}",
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
