use std::{
    collections::HashMap,
    ffi::OsStr,
    fs::{self, File},
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail, ensure};
use rustix::{
    fs::{FlockOperation, Mode, OFlags, flock, open},
    io::Errno,
};
use tempfile::TempDir;

use crate::{
    campaign::{Campaign, Metadata, Package},
    files::{child, copy_tree, entries, folded, has_ext, name_is, real_dir, remove, stat, walk},
    locations,
    package::{inspect, payload, read_metadata, read_zip, validate_payload},
};

pub enum Active<'a> {
    Default,
    Custom {
        metadata: Metadata,
        package: Option<&'a Package>,
    },
}

pub struct Manager {
    pub root: PathBuf,
    maps: PathBuf,
    base: PathBuf,
    mods: PathBuf,
    state: PathBuf,
}

impl Manager {
    pub fn new(root: &Path) -> Result<Self> {
        let root = locations::validate(root)?;
        let maps = child(&root, "Maps")?;
        real_dir(&maps)?;
        let base = child(&maps, "Campaign")?;
        let mods = child(&root, "Mods")?;
        let state = root.join(".sc2ccm");
        for path in [&base, &mods, &state] {
            real_dir(path)?;
        }
        Ok(Self {
            root,
            maps,
            base,
            mods,
            state,
        })
    }

    fn target(&self, campaign: Campaign) -> Result<PathBuf> {
        match campaign.folder() {
            Some(folder) => child(&self.base, folder),
            None => Ok(self.base.clone()),
        }
    }

    fn owned(&self, campaign: Campaign) -> Result<Vec<PathBuf>> {
        if campaign == Campaign::Wol {
            return Ok(if stat(&self.base)?.is_some() {
                entries(&self.base)?
                    .into_iter()
                    .filter(|path| !Campaign::RESERVED.iter().any(|name| name_is(path, name)))
                    .collect()
            } else {
                Vec::new()
            });
        }

        let mut candidates = vec![self.target(campaign)?];
        if campaign == Campaign::Lotv {
            candidates.push(child(&self.base, "voidprologue")?);
        }
        let mut owned = Vec::new();
        for path in candidates {
            if stat(&path)?.is_some() {
                owned.push(path);
            }
        }
        Ok(owned)
    }

    pub fn active(&self, campaign: Campaign) -> Result<Metadata> {
        Ok(self
            .active_overrides(campaign)?
            .unwrap_or_else(|| Metadata::parse("title=Default")))
    }

    fn active_overrides(&self, campaign: Campaign) -> Result<Option<Metadata>> {
        let mut has_files = false;
        for path in self.owned(campaign)? {
            walk(&path, &mut |_, is_dir| {
                has_files |= !is_dir;
                Ok(true)
            })?;
        }
        let metadata = child(&self.target(campaign)?, "metadata.txt")?;
        if metadata.is_file() {
            let info = read_metadata(File::open(&metadata)?)
                .with_context(|| format!("Reading {}", metadata.display()))?;
            if !info.fields().is_empty() {
                return Ok(Some(info));
            }
        }
        Ok(has_files.then(|| Metadata::parse("title=Unknown loose overrides")))
    }

    fn active_record(&self, campaign: Campaign) -> PathBuf {
        self.state.join(format!("active-{campaign}"))
    }

    pub fn active_campaign<'a>(
        &self,
        campaign: Campaign,
        packages: &'a [Package],
    ) -> Result<Active<'a>> {
        let Some(active) = self.active_overrides(campaign)? else {
            return Ok(Active::Default);
        };
        let matches = || {
            packages.iter().filter(|package| {
                package.campaign == campaign && package.metadata.fields() == active.fields()
            })
        };
        let unique_match = || {
            let mut candidates = matches();
            let first = candidates.next();
            first.filter(|_| candidates.next().is_none())
        };
        let record = self.active_record(campaign);
        let package = if let Some(info) = stat(&record)? {
            ensure!(
                info.is_file() && info.len() <= 255,
                "Invalid active package record: {}",
                record.display()
            );
            let name = fs::read(&record)?;
            let name = Some(OsStr::from_bytes(&name));
            matches()
                .find(|package| package.path.file_name() == name)
                .or_else(|| {
                    packages
                        .iter()
                        .any(|package| package.path.file_name() == name)
                        .then(unique_match)
                        .flatten()
                })
        } else {
            unique_match()
        };
        Ok(Active::Custom {
            metadata: active,
            package,
        })
    }

    fn library_path(&self) -> Result<PathBuf> {
        let path = child(&self.maps, "CustomCampaigns")?;
        real_dir(&path)?;
        Ok(path)
    }

    pub fn library(&self) -> Result<(Vec<Package>, Vec<String>)> {
        let library = self.library_path()?;
        let mut packages = Vec::new();
        let mut errors = Vec::new();
        if library.is_dir() {
            for path in entries(&library)? {
                if path.is_dir() || has_ext(&path, "zip") {
                    match inspect(&path) {
                        Ok(package) => packages.push(package),
                        Err(error) => errors.push(format!(
                            "{}: {error:#}",
                            path.file_name().unwrap().to_string_lossy()
                        )),
                    }
                }
            }
        }
        packages.sort_by_cached_key(|package| package.metadata.title().to_lowercase());
        Ok((packages, errors))
    }

    fn lock(&self) -> Result<std::os::fd::OwnedFd> {
        match fs::create_dir(&self.state) {
            Ok(()) => (),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => (),
            Err(error) => {
                return Err(error).with_context(|| format!("Creating {}", self.state.display()));
            }
        }
        real_dir(&self.state)?;
        let lock_path = self.state.join("lock");
        let lock = open(
            &lock_path,
            OFlags::WRONLY | OFlags::CREATE | OFlags::NOFOLLOW | OFlags::NONBLOCK,
            Mode::RUSR | Mode::WUSR,
        )
        .with_context(|| format!("Opening lock {}", lock_path.display()))?;
        ensure!(
            rustix::fs::fstat(&lock)?.st_mode & 0o170000 == 0o100000,
            "Expected a regular lock file: {}",
            lock_path.display()
        );
        match flock(&lock, FlockOperation::NonBlockingLockExclusive) {
            Ok(()) => Ok(lock),
            Err(Errno::WOULDBLOCK) => bail!("Another sc2ccm command is using this installation."),
            Err(error) => Err(error.into()),
        }
    }

    fn stage(&self) -> Result<TempDir> {
        Ok(tempfile::Builder::new()
            .prefix("stage-")
            .tempdir_in(&self.state)?)
    }

    fn locked(&self) -> Result<(std::os::fd::OwnedFd, Self)> {
        let lock = self.lock()?;
        Ok((lock, Self::new(&self.root)?))
    }

    pub fn import(&self, source: &Path) -> Result<Package> {
        let (_lock, manager) = self.locked()?;
        let source = locations::expand(source);
        let basename = if source.is_dir() {
            source.canonicalize()?.file_name().map(OsStr::to_owned)
        } else {
            source.file_stem().map(OsStr::to_owned)
        }
        .filter(|name| !name.is_empty())
        .context("Package needs a file or directory name")?;
        let library = manager.library_path()?;
        let stage = manager.stage()?;
        let staged = stage.path().join("package");
        manager.stage_source(&source, &staged)?;
        let (payload_path, campaign, metadata) = payload(&staged, None)?;
        validate_payload(&staged, &payload_path, campaign)?;

        let (packages, _) = manager.library()?;
        if let Some(existing) = packages
            .iter()
            .find(|package| metadata.same_fields(&package.metadata))
        {
            let version = metadata
                .get("version")
                .filter(|value| !value.is_empty())
                .unwrap_or("unknown");
            bail!(
                "Duplicate mod: {} (version {version}) already exists in the library as {}.",
                metadata.title(),
                existing.path.file_name().unwrap().to_string_lossy()
            );
        }

        fs::create_dir_all(&library)?;
        let mut dest = child(&library, &basename)?;
        let mut suffix = 2;
        while stat(&dest)?.is_some() {
            let mut name = basename.to_os_string();
            name.push(format!(" ({suffix})"));
            dest = child(&library, name)?;
            suffix += 1;
        }
        fs::rename(&staged, &dest).with_context(|| format!("Importing {}", dest.display()))?;
        Ok(Package {
            path: dest,
            campaign,
            metadata,
        })
    }

    pub fn remove_package(&self, name: &OsStr, campaign: Option<Campaign>) -> Result<Metadata> {
        let (_lock, manager) = self.locked()?;
        let path = manager.package_path(name)?;
        let package = inspect(&path)?;
        ensure!(
            campaign.is_none_or(|campaign| campaign == package.campaign),
            "The library entry belongs to a different campaign."
        );
        let (packages, _) = manager.library()?;
        let active = manager.active_campaign(package.campaign, &packages)?;
        let stage = manager.stage()?;
        if matches!(active, Active::Custom { package: Some(active), .. } if active.path == path) {
            let mut replacements = manager.restore_replacements(&[package.campaign])?;
            replacements.push((path, None));
            replace(stage, replacements, |from, to| fs::rename(from, to))?;
        } else {
            fs::rename(path, stage.path().join("deleted"))?;
        }
        Ok(package.metadata)
    }

    pub fn activate(&self, name: &OsStr, campaign: Option<Campaign>) -> Result<Metadata> {
        let (_lock, manager) = self.locked()?;
        let path = manager.package_path(name)?;
        manager.apply_locked(&path, campaign)
    }

    fn package_path(&self, name: &OsStr) -> Result<PathBuf> {
        ensure!(
            Path::new(name).file_name() == Some(name),
            "Use the package name shown in the library."
        );
        child(&self.library_path()?, name)
    }

    fn stage_source(&self, source: &Path, dest: &Path) -> Result<()> {
        let info = fs::symlink_metadata(source)
            .with_context(|| format!("Opening {}", source.display()))?;
        if info.is_dir() {
            let directory = source.canonicalize()?;
            ensure!(
                !dest.starts_with(&directory),
                "Select a campaign package folder inside or outside the game directory."
            );
            copy_tree(&directory, dest)?;
        } else if info.is_file() {
            fs::create_dir(dest)?;
            read_zip(source, Some(dest))?;
        } else {
            bail!(
                "Select a ZIP or a real campaign directory: {}",
                source.display()
            );
        }
        Ok(())
    }

    pub fn restore(&self, campaigns: &[Campaign]) -> Result<()> {
        let (_lock, manager) = self.locked()?;
        let stage = manager.stage()?;
        let replacements = manager.restore_replacements(campaigns)?;
        replace(stage, replacements, |from, to| fs::rename(from, to))
    }

    fn restore_replacements(&self, campaigns: &[Campaign]) -> Result<Vec<Replacement>> {
        let mut replacements = Vec::new();
        for &campaign in campaigns {
            replacements.extend(self.owned(campaign)?.into_iter().map(|path| (path, None)));
            replacements.push((self.active_record(campaign), None));
        }
        Ok(replacements)
    }

    fn apply_locked(&self, package: &Path, expected: Option<Campaign>) -> Result<Metadata> {
        let stage = self.stage()?;
        let unpacked = stage.path().join("package");
        self.stage_source(package, &unpacked)?;
        let (source, campaign, metadata) = payload(&unpacked, expected)?;
        let (deps, prologue) = validate_payload(&unpacked, &source, campaign)?;
        let staged_deps = stage.path().join("deps");
        fs::create_dir(&staged_deps)?;
        let mut replacements = Vec::new();
        for path in deps {
            let name = path.file_name().unwrap();
            let staged = staged_deps.join(name);
            fs::rename(&path, &staged)?;
            replacements.push((child(&self.mods, name)?, Some(staged)));
        }

        let mut maps = Vec::new();
        if campaign == Campaign::Wol {
            let payload = entries(&source)?;
            let mut paths = HashMap::new();
            for path in payload {
                let name = path.file_name().unwrap();
                let dst = child(&self.base, name)?;
                ensure!(
                    paths.insert(folded(name), ()).is_none(),
                    "Case-conflicting campaign files: {}",
                    path.display()
                );
                maps.push((dst, Some(path)));
            }
            for path in self.owned(campaign)? {
                if !paths.contains_key(&folded(path.file_name().unwrap())) {
                    maps.push((path, None));
                }
            }
        } else {
            if campaign == Campaign::Lotv {
                let staged = stage.path().join("prologue");
                if let Some(path) = prologue {
                    copy_tree(&path, &staged)?;
                } else {
                    fs::create_dir(&staged)?;
                }
                maps.push((child(&self.base, "voidprologue")?, Some(staged)));
            }
            maps.push((self.target(campaign)?, Some(source)));
        }
        maps.extend(replacements);
        let record = stage.path().join("active-package");
        fs::write(&record, package.file_name().unwrap().as_bytes())?;
        maps.push((self.active_record(campaign), Some(record)));
        replace(stage, maps, |from, to| fs::rename(from, to))?;
        Ok(metadata)
    }
}

type Replacement = (PathBuf, Option<PathBuf>);

fn replace(
    stage: TempDir,
    replacements: Vec<Replacement>,
    mut rename: impl FnMut(&Path, &Path) -> std::io::Result<()>,
) -> Result<()> {
    for (dest, _) in &replacements {
        if stat(dest)?.is_some() {
            walk(dest, &mut |_, _| Ok(true))?;
        }
    }

    let backup = stage.path().join("backup");
    fs::create_dir(&backup)?;
    let mut moved = Vec::new();
    let mut installed = Vec::new();
    let result: Result<()> = (|| {
        for (index, (dest, source)) in replacements.iter().enumerate() {
            if stat(dest)?.is_some() {
                let original = backup.join(index.to_string());
                rename(dest, &original)
                    .with_context(|| format!("Backing up {}", dest.display()))?;
                moved.push((original, dest));
            }
            if let Some(source) = source {
                fs::create_dir_all(dest.parent().unwrap())?;
                rename(source, dest).with_context(|| format!("Installing {}", dest.display()))?;
                installed.push(dest);
            }
        }
        Ok(())
    })();
    if let Err(error) = result {
        let rollback: Result<()> = (|| {
            for dest in installed.into_iter().rev() {
                remove(dest)?;
            }
            for (original, dest) in moved.into_iter().rev() {
                rename(&original, dest).with_context(|| format!("Restoring {}", dest.display()))?;
            }
            Ok(())
        })();
        if let Err(rollback) = rollback {
            let recovery = stage.keep().join("backup");
            bail!(
                "{error:#}. Rollback failed: {rollback:#}. Originals retained in {}",
                recovery.display()
            );
        }
        return Err(error);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::{fs, io};

    use super::{Active, Manager, replace};
    use crate::campaign::Campaign;

    #[test]
    fn active_library_tracks_the_exact_package_across_sessions() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("StarCraft II.exe"), "").unwrap();
        let manager = Manager::new(root.path()).unwrap();
        let first = root.path().join("Maps/CustomCampaigns/First");
        let second = first.with_file_name("Second");
        for path in [&first, &second] {
            fs::create_dir_all(path).unwrap();
            fs::write(
                path.join("metadata.txt"),
                "title=Shared title\ncampaign=wol\n",
            )
            .unwrap();
        }
        let (packages, _) = manager.library().unwrap();
        let campaign = Campaign::Wol;

        let maps = root.path().join("Maps/Campaign");
        fs::create_dir_all(&maps).unwrap();
        fs::copy(first.join("metadata.txt"), maps.join("metadata.txt")).unwrap();
        assert!(matches!(
            manager.active_campaign(campaign, &packages).unwrap(),
            Active::Custom { package: None, .. }
        ));
        assert!(matches!(
            manager.active_campaign(campaign, &packages[..1]).unwrap(),
            Active::Custom {
                package: Some(_),
                ..
            }
        ));

        manager.activate("Second".as_ref(), None).unwrap();
        let manager = Manager::new(root.path()).unwrap();
        assert!(matches!(
            manager.active_campaign(campaign, &packages).unwrap(),
            Active::Custom { package: Some(package), .. } if package.path == second
        ));
        manager.remove_package("First".as_ref(), None).unwrap();
        let (packages, _) = manager.library().unwrap();
        assert!(matches!(
            manager.active_campaign(campaign, &packages).unwrap(),
            Active::Custom { package: Some(package), .. } if package.path == second
        ));
        manager.remove_package("Second".as_ref(), None).unwrap();
        let (packages, _) = manager.library().unwrap();
        assert!(packages.is_empty());
        assert!(matches!(
            manager.active_campaign(campaign, &packages).unwrap(),
            Active::Default
        ));
    }

    #[test]
    fn failed_dependency_install_restores_the_old_campaign_and_dependency() {
        let root = tempfile::tempdir().unwrap();
        let stage = tempfile::tempdir_in(root.path()).unwrap();
        let map = root.path().join("mission.SC2Map");
        let dependency = root.path().join("shared.SC2Mod");
        let new_map = stage.path().join("new_map");
        let new_dependency = stage.path().join("new_dep");
        fs::write(&map, "old map").unwrap();
        fs::write(&dependency, "old dependency").unwrap();
        fs::write(&new_map, "new map").unwrap();
        fs::write(&new_dependency, "new dependency").unwrap();

        let error = replace(
            stage,
            vec![
                (map.clone(), Some(new_map)),
                (dependency.clone(), Some(new_dependency.clone())),
            ],
            |from, to| {
                if from == new_dependency {
                    return Err(io::Error::other("injected failure"));
                }
                fs::rename(from, to)
            },
        )
        .unwrap_err();

        assert!(format!("{error:#}").contains("injected failure"));
        assert_eq!(fs::read_to_string(map).unwrap(), "old map");
        assert_eq!(fs::read_to_string(dependency).unwrap(), "old dependency");
    }
}
