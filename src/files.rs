use std::{
    collections::HashSet,
    ffi::OsStr,
    fs::{self, Metadata},
    io,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail, ensure};

pub fn stat(path: &Path) -> Result<Option<Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(info) => Ok(Some(info)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).with_context(|| format!("Reading {}", path.display())),
    }
}

pub fn entries(path: &Path) -> Result<Vec<PathBuf>> {
    let mut paths = fs::read_dir(path)
        .with_context(|| format!("Reading {}", path.display()))?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<io::Result<Vec<_>>>()?;
    paths.sort();
    Ok(paths)
}

pub fn folded(name: &OsStr) -> Vec<u8> {
    // Preserve non-UTF-8 Linux names and still compare their ASCII extensions.
    match name.to_str() {
        Some(name) => name.to_lowercase().into_bytes(),
        None => name.as_encoded_bytes().to_ascii_lowercase(),
    }
}

pub fn child(parent: &Path, name: impl AsRef<OsStr>) -> Result<PathBuf> {
    let name = name.as_ref();
    if !parent.is_dir() {
        return Ok(parent.join(name));
    }
    let key = folded(name);
    let mut matches = entries(parent)?
        .into_iter()
        .filter(|path| folded(path.file_name().unwrap()) == key);
    let result = matches.next().unwrap_or_else(|| parent.join(name));
    ensure!(
        matches.next().is_none(),
        "Case-conflicting paths in {}: {}",
        parent.display(),
        name.to_string_lossy()
    );
    Ok(result)
}

pub fn name_is(path: &Path, name: &str) -> bool {
    path.file_name()
        .is_some_and(|part| part.eq_ignore_ascii_case(name))
}

pub fn has_ext(path: &Path, extension: &str) -> bool {
    path.extension()
        .is_some_and(|part| part.eq_ignore_ascii_case(extension))
}

pub fn real_dir(path: &Path) -> Result<()> {
    if let Some(info) = stat(path)? {
        ensure!(
            info.is_dir(),
            "Expected a real directory: {}",
            path.display()
        );
    }
    Ok(())
}

pub fn walk(path: &Path, visit: &mut impl FnMut(&Path, bool) -> Result<bool>) -> Result<()> {
    let mut pending = vec![path.to_path_buf()];
    while let Some(path) = pending.pop() {
        let info =
            fs::symlink_metadata(&path).with_context(|| format!("Reading {}", path.display()))?;
        ensure!(
            info.is_dir() || info.is_file(),
            "Refusing link or special file: {}",
            path.display()
        );
        if visit(&path, info.is_dir())? && info.is_dir() {
            pending.extend(entries(&path)?.into_iter().rev());
        }
    }
    Ok(())
}

pub fn copy_tree(source: &Path, dest: &Path) -> Result<()> {
    let mut names = HashSet::new();
    walk(source, &mut |path, is_dir| {
        let relative = path.strip_prefix(source)?;
        ensure!(
            names.insert(folded(relative.as_os_str())),
            "Case-conflicting package path: {}",
            path.display()
        );
        let target = dest.join(relative);
        if is_dir {
            fs::create_dir(&target)?;
        } else {
            // Borrow the root name directly for a packed asset.
            let target = if path == source { dest } else { &target };
            fs::copy(path, target).with_context(|| format!("Copying {}", path.display()))?;
        }
        Ok(true)
    })
}

pub fn remove(path: &Path) -> Result<()> {
    match stat(path)? {
        Some(info) if info.is_dir() => fs::remove_dir_all(path)?,
        Some(_) => fs::remove_file(path)?,
        None => bail!("Path disappeared: {}", path.display()),
    }
    Ok(())
}
