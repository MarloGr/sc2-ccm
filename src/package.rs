use std::{
    collections::HashMap,
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail, ensure};
use zip::ZipArchive;

use crate::{
    campaign::{Campaign, Metadata, Package},
    files::{entries, folded, has_ext, name_is, walk},
};

const MAX_ENTRIES: usize = 150_000;
const MAX_BYTES: u64 = 32 * 1024 * 1024 * 1024;
const MAX_METADATA: u64 = 1024 * 1024;

pub fn is_asset(path: &Path) -> bool {
    has_ext(path, "sc2map") || has_ext(path, "sc2mod")
}

pub fn read_metadata(reader: impl Read) -> Result<Metadata> {
    let mut text = String::new();
    reader.take(MAX_METADATA + 1).read_to_string(&mut text)?;
    ensure!(
        text.len() as u64 <= MAX_METADATA,
        "metadata.txt exceeds 1 MiB"
    );
    Ok(Metadata::parse(&text))
}

fn choose(
    candidates: Vec<(PathBuf, Metadata)>,
    expected: Option<Campaign>,
) -> Result<(PathBuf, Campaign, Metadata)> {
    let mut matches = candidates.into_iter().filter_map(|(path, info)| {
        let campaign = Campaign::from_metadata(info.get("campaign")?)?;
        (expected.is_none() || expected == Some(campaign)).then_some((path, campaign, info))
    });
    let campaign_hint = expected.map_or_else(
        || "a supported campaign".to_owned(),
        |campaign| format!("campaign={campaign}"),
    );
    match matches.next() {
        Some(entry)
            if entry.2.get("title").is_some_and(|title| !title.is_empty())
                && matches.next().is_none() =>
        {
            Ok(entry)
        }
        _ => bail!("Package needs exactly one metadata.txt with a title and {campaign_hint}."),
    }
}

pub fn inspect(path: &Path) -> Result<Package> {
    let info = fs::symlink_metadata(path)?;
    let file_type = info.file_type();
    let candidates = if file_type.is_dir() {
        directory_metadata(path)?
    } else if file_type.is_file() && has_ext(path, "zip") {
        read_zip(path, None)?
    } else {
        bail!("Select a ZIP or a campaign directory: {}", path.display());
    };
    let (_, campaign, metadata) = choose(candidates, None)?;
    Ok(Package {
        path: path.to_path_buf(),
        campaign,
        metadata,
        added_at: info.created().or_else(|_| info.modified()).ok(),
    })
}

pub fn payload(root: &Path, expected: Option<Campaign>) -> Result<(PathBuf, Campaign, Metadata)> {
    choose(directory_metadata(root)?, expected)
}

pub fn validate_payload(
    root: &Path,
    source: &Path,
    campaign: Campaign,
) -> Result<(Vec<PathBuf>, Option<PathBuf>)> {
    if campaign == Campaign::Wol {
        ensure!(
            !entries(source)?
                .iter()
                .any(|path| Campaign::RESERVED.iter().any(|name| name_is(path, name))),
            "WoL package contains folders belonging to another campaign."
        );
    }

    let mut deps = Vec::new();
    let mut names = HashMap::new();
    let mut prologue = None;
    walk(root, &mut |path, is_dir| {
        if path != root && has_ext(path, "sc2mod") {
            let name = path.file_name().unwrap();
            ensure!(
                names.insert(folded(name), ()).is_none(),
                "Duplicate dependency name: {}",
                name.to_string_lossy()
            );
            deps.push(path.to_owned());
            return Ok(false);
        }
        if path != root && is_asset(path) {
            return Ok(false);
        }
        if campaign == Campaign::Lotv
            && is_dir
            && path != source
            && path.starts_with(source)
            && name_is(path, "voidprologue")
        {
            ensure!(
                prologue.replace(path.to_owned()).is_none(),
                "Multiple voidprologue folders are ambiguous."
            );
        }
        Ok(true)
    })?;
    Ok((deps, prologue))
}

fn directory_metadata(root: &Path) -> Result<Vec<(PathBuf, Metadata)>> {
    let mut candidates = Vec::new();
    walk(root, &mut |path, is_dir| {
        if path != root && is_asset(path) {
            return Ok(false);
        }
        if !is_dir && name_is(path, "metadata.txt") {
            let metadata = read_metadata(File::open(path)?)
                .with_context(|| format!("Reading {}", path.display()))?;
            candidates.push((path.parent().unwrap().to_owned(), metadata));
        }
        Ok(true)
    })?;
    Ok(candidates)
}

pub fn read_zip(path: &Path, dest: Option<&Path>) -> Result<Vec<(PathBuf, Metadata)>> {
    let file = File::open(path)?;
    let mut archive = ZipArchive::new(file.try_clone()?)
        .with_context(|| format!("Opening ZIP {}", path.display()))?;
    verify_zip_directory(file, archive.central_directory_start(), archive.len())?;
    let mut seen = HashMap::new();
    let mut total = 0;
    let mut candidates = Vec::new();
    for index in 0..archive.len() {
        let mut member = archive.by_index(index)?;
        let name = member.name().replace('\\', "/");
        let is_dir = name.ends_with('/');
        let parts: Vec<_> = name.strip_suffix('/').unwrap_or(&name).split('/').collect();
        ensure!(
            parts
                .iter()
                .all(|part| !matches!(*part, "" | "." | "..") && !part.contains([':', '\0'])),
            "Unsafe ZIP path: {name:?}"
        );
        ensure!(
            matches!(
                member.unix_mode().unwrap_or(0) & 0o170000,
                0 | 0o100000 | 0o040000
            ),
            "ZIP contains a link or special file: {name}"
        );
        total += member.size().min(MAX_BYTES + 1);
        ensure!(total <= MAX_BYTES, "ZIP exceeds 32 GiB expanded size.");

        let mut relative = PathBuf::new();
        for (i, part) in parts.iter().enumerate() {
            relative.push(part);
            let dir = i + 1 < parts.len() || is_dir;
            let key = folded(relative.as_os_str());
            let previous = seen
                .entry(key)
                .or_insert_with(|| (relative.clone(), dir, false));
            ensure!(
                previous.0 == relative && previous.1 == dir && (dir || !previous.2),
                "Duplicate or case-conflicting ZIP path: {name}"
            );
            if !dir {
                previous.2 = true;
            }
        }

        if let Some(dest) = dest {
            let target = dest.join(&relative);
            if is_dir {
                fs::create_dir_all(target)?;
            } else {
                fs::create_dir_all(target.parent().unwrap())?;
                let size = member.size();
                let written = io::copy(&mut member.take(size + 1), &mut File::create_new(target)?)?;
                ensure!(
                    written == size,
                    "ZIP entry has an incorrect expanded size: {name}"
                );
            }
        } else if !is_dir && name_is(&relative, "metadata.txt") {
            let parent = relative.parent().unwrap();
            if !parent.ancestors().any(is_asset) {
                candidates.push((parent.to_owned(), read_metadata(&mut member)?));
            }
        }
    }

    Ok(candidates)
}

fn verify_zip_directory(mut reader: File, mut offset: u64, count: usize) -> Result<()> {
    ensure!(count <= MAX_ENTRIES, "ZIP exceeds {MAX_ENTRIES} entries.");
    // ZipArchive collapses entries with identical names. Count the physical
    // directory records before relying on its name index.
    for _ in 0..count {
        reader.seek(SeekFrom::Start(offset))?;
        let mut header = [0; 46];
        reader.read_exact(&mut header)?;
        ensure!(
            &header[..4] == b"PK\x01\x02",
            "Invalid ZIP directory header"
        );
        let variable_size = [28, 30, 32]
            .into_iter()
            .map(|i| u64::from(u16::from_le_bytes([header[i], header[i + 1]])))
            .sum::<u64>();
        offset += 46 + variable_size;
    }
    reader.seek(SeekFrom::Start(offset))?;
    let mut signature = [0; 4];
    reader.read_exact(&mut signature)?;
    ensure!(&signature != b"PK\x01\x02", "Duplicate ZIP entries");
    Ok(())
}
