use std::{
    fs::{self, File},
    io::Write,
    os::unix::fs::symlink,
    path::{Path, PathBuf},
    process::{Command, Output},
};

use tempfile::TempDir;
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

struct TestGame {
    temp: TempDir,
    root: PathBuf,
}

impl TestGame {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("install/StarCraft II");
        fs::create_dir_all(&root).unwrap();
        File::create(root.join("StarCraft II.exe")).unwrap();
        let game = Self { temp, root };
        game.ok(&["--source", game.root.to_str().unwrap()]);
        game
    }

    fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_sc2ccm"));
        command
            .current_dir(self.temp.path())
            .env("HOME", self.temp.path())
            .env("XDG_CONFIG_HOME", self.temp.path().join("config"))
            .env_remove("WINEPREFIX")
            .env_remove("XDG_DATA_HOME");
        command
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command().args(args).output().unwrap()
    }

    fn ok(&self, args: &[&str]) -> String {
        let output = self.run(args);
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    }

    fn fails(&self, args: &[&str], error: &str) {
        let output = self.run(args);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            !output.status.success() && stderr.contains(error),
            "{args:?}: {stderr}"
        );
    }

    fn zip(&self, name: &str, campaign: &str, files: &[(&str, &str)]) -> PathBuf {
        let path = self.temp.path().join(name);
        let metadata = format!(
            "title=Test {campaign}\ncampaign={campaign}\nversion=1.2\nauthor=Test\ndesc=A=B\n"
        );
        let mut entries = vec![
            ("bundle/metadata.txt", metadata.as_str()),
            ("bundle/mission.SC2Map", "mission"),
        ];
        entries.extend_from_slice(files);
        write_zip(&path, &entries);
        path
    }

    fn at(&self, suffix: &str) -> PathBuf {
        self.root.join(suffix)
    }

    fn apply(&self, archive: &Path) {
        self.ok(&["-ia", archive.to_str().unwrap()]);
    }
}

fn write_zip(path: &Path, entries: &[(&str, &str)]) {
    let mut zip = ZipWriter::new(File::create(path).unwrap());
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for (name, contents) in entries {
        zip.start_file(*name, options).unwrap();
        zip.write_all(contents.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
}

#[test]
fn all_campaigns_are_isolated_and_restore_their_overrides() {
    let game = TestGame::new();
    let campaigns = [
        ("wol", "Maps/Campaign", vec![]),
        (
            "hots",
            "Maps/Campaign/swarm",
            vec![("bundle/evolution/evolve.SC2Map", "evolve")],
        ),
        (
            "lotv",
            "Maps/Campaign/void",
            vec![("bundle/voidprologue/prologue.SC2Map", "prologue")],
        ),
        ("nco", "Maps/Campaign/nova", vec![]),
    ];
    for (campaign, dest, entries) in &campaigns {
        let archive = game.zip(&format!("{campaign}.zip"), campaign, entries);
        game.apply(&archive);
        assert!(game.at(dest).join("mission.SC2Map").is_file());
    }
    assert!(
        game.at("Maps/Campaign/voidprologue/prologue.SC2Map")
            .is_file()
    );
    assert!(
        game.at("Maps/Campaign/void/voidprologue/prologue.SC2Map")
            .is_file()
    );
    assert!(
        game.at("Maps/Campaign/swarm/evolution/evolve.SC2Map")
            .is_file()
    );
    let active = game.ok(&["--list"]);
    for (campaign, dest, _) in &campaigns {
        assert!(active.contains(&format!("{campaign}:\n  title=Test {campaign}\n  campaign={campaign}\n  version=1.2\n  author=Test\n  desc=A=B")));
        assert!(game.at(dest).join("mission.SC2Map").is_file());
        game.ok(&["--restore", campaign]);
        assert!(!game.at(dest).join("mission.SC2Map").exists());
    }
    assert_eq!(game.ok(&["--list"]).matches("title=Default").count(), 4);
    assert!(!game.at("Maps/Campaign/voidprologue").exists());
    assert!(game.at("StarCraft II.exe").is_file());
}

#[test]
fn switching_cleans_maps_and_replaces_packed_dependencies_with_unpacked_dependencies() {
    let game = TestGame::new();
    let first = game.zip(
        "first.zip",
        "wol",
        &[
            ("bundle/old.SC2Map", "old"),
            ("deps/shared.SC2Mod", "packed"),
            ("bundle/inside.SC2Mod", "dep"),
        ],
    );
    let second = game.temp.path().join("second");
    write_zip(
        &second,
        &[
            (
                "bundle/metadata.txt",
                "title=Test wol\ncampaign=wol\nversion=1.3\n",
            ),
            ("shared.SC2Mod/data", "unpacked"),
            ("bundle/map.SC2Map/data", "map"),
        ],
    );
    game.apply(&first);
    assert_eq!(
        fs::read_to_string(game.at("Mods/shared.SC2Mod")).unwrap(),
        "packed"
    );
    assert!(!game.at("Maps/Campaign/inside.SC2Mod").exists());
    game.apply(&second);
    assert!(!game.at("Maps/Campaign/old.SC2Map").exists());
    assert!(game.at("Maps/Campaign/map.SC2Map/data").is_file());
    game.ok(&["--restore", "wol"]);
    assert_eq!(
        fs::read_to_string(game.at("Mods/shared.SC2Mod/data")).unwrap(),
        "unpacked"
    );
}

#[test]
fn library_import_is_persistent_and_activation_does_not_consume_the_package() {
    let game = TestGame::new();
    let archive = game.zip("A mod.zip", "nco", &[("shared.SC2Mod", "dependency")]);
    game.ok(&["--import", archive.to_str().unwrap()]);
    assert!(
        game.ok(&["--library"])
            .contains("Nova Covert Ops (nco)\n  A mod\tTest nco")
    );
    assert!(!game.at("Mods").exists());
    assert!(!game.at("Maps/Campaign").exists());

    fs::remove_file(archive).unwrap();
    for _ in 0..2 {
        game.ok(&["--apply", "A mod"]);
        assert!(game.at("Maps/Campaign/nova/mission.SC2Map").is_file());
        assert!(
            game.at("Maps/CustomCampaigns/A mod/shared.SC2Mod")
                .is_file()
        );
        game.ok(&["--restore", "nco"]);
    }
    game.ok(&["--apply", "A mod"]);
    game.ok(&["--delete", "A mod"]);
    assert!(!game.ok(&["--library"]).contains("A mod"));
    assert!(!game.at("Maps/Campaign/nova").exists());
    assert!(!game.at(".sc2ccm/active-nco").exists());
    assert!(game.at("Mods/shared.SC2Mod").is_file());
}

#[test]
fn library_browses_existing_ccm_folders_and_drop_in_archives() {
    let game = TestGame::new();
    let bundle = game.at("maps/customcampaigns/Old mod/payload");
    fs::create_dir_all(&bundle).unwrap();
    fs::write(
        bundle.join("Metadata.TXT"),
        "\u{feff}title=Existing CCM\ncampaign=Legacy of the Void\nwebsite=\n",
    )
    .unwrap();
    let incoming = game.zip("Drop.zip", "hots", &[]);
    fs::rename(incoming, game.at("maps/customcampaigns/Drop.zip")).unwrap();
    fs::create_dir(game.at("maps/customcampaigns/Unrecognized")).unwrap();

    let library = game.run(&["--library"]);
    assert!(library.status.success());
    let stdout = String::from_utf8(library.stdout).unwrap();
    assert!(stdout.contains("Legacy of the Void (lotv)\n  Old mod\tExisting CCM"));
    assert!(stdout.contains("Heart of the Swarm (hots)\n  Drop.zip\tTest hots"));
    assert!(
        String::from_utf8(library.stderr)
            .unwrap()
            .contains("Unrecognized")
    );
    game.ok(&["--apply", "Old mod"]);
    game.ok(&["--apply", "Drop.zip"]);
    assert!(
        game.ok(&["--list"])
            .contains("title=Existing CCM\n  campaign=Legacy of the Void\n  website=\n")
    );
    assert!(game.at("maps/Campaign/swarm/mission.SC2Map").is_file());
    assert!(!game.at("Maps").exists());
}

#[test]
fn folder_import_keeps_the_original_and_uses_a_new_name_on_collision() {
    let game = TestGame::new();
    let source = game.temp.path().join("Payload");
    fs::create_dir(&source).unwrap();
    fs::write(source.join("metadata.txt"), "title=Folder\ncampaign=wol\n").unwrap();
    fs::write(source.join("mission.SC2Map"), "map").unwrap();
    game.ok(&["--import", source.to_str().unwrap()]);
    game.fails(&["--import", source.to_str().unwrap()], "Duplicate mod");
    assert!(!game.at("Maps/CustomCampaigns/Payload (2)").exists());
    fs::write(
        source.join("metadata.txt"),
        "title=Folder\ncampaign=wol\nversion=2\n",
    )
    .unwrap();
    game.ok(&["--import", source.to_str().unwrap()]);
    assert!(
        game.at("Maps/CustomCampaigns/Payload/metadata.txt")
            .is_file()
    );
    assert!(
        game.at("Maps/CustomCampaigns/Payload (2)/metadata.txt")
            .is_file()
    );
    fs::write(source.join("mission.SC2Map"), "modified source").unwrap();
    game.ok(&["--apply", "payload (2)"]);
    assert_eq!(
        fs::read_to_string(game.at("Maps/Campaign/mission.SC2Map")).unwrap(),
        "map"
    );
}

#[test]
fn import_rejects_matching_metadata_in_an_existing_library_zip() {
    let game = TestGame::new();
    let existing = game.at("Maps/CustomCampaigns/Existing.zip");
    fs::create_dir_all(existing.parent().unwrap()).unwrap();
    write_zip(
        &existing,
        &[("metadata.txt", "title=Test mod\ncampaign=wol\nversion=1\n")],
    );
    let incoming = game.temp.path().join("Incoming.zip");
    write_zip(
        &incoming,
        &[
            (
                "wrapper/metadata.txt",
                "\u{feff}VERSION = 1\r\nTITLE= Test mod\r\nCampaign=wol\r\n",
            ),
            ("wrapper/mission.SC2Map", "a different map"),
        ],
    );
    game.fails(
        &["--import", incoming.to_str().unwrap()],
        "Duplicate mod: Test mod (version 1) already exists in the library as Existing.zip",
    );
    assert_eq!(fs::read_dir(existing.parent().unwrap()).unwrap().count(), 1);
}

#[test]
fn invalid_archives_preserve_active_maps_and_publish_no_library_entry() {
    let game = TestGame::new();
    let good = game.zip("good.zip", "wol", &[]);
    game.apply(&good);
    for (name, files, expected) in [
        ("traversal", vec![("../escape", "bad")], "Unsafe ZIP path"),
        ("absolute", vec![("/absolute", "bad")], "Unsafe ZIP path"),
        ("drive", vec![("C:\\escape", "bad")], "Unsafe ZIP path"),
        (
            "case",
            vec![("Foo/a", "bad"), ("foo/b", "bad")],
            "case-conflicting",
        ),
        (
            "reserved",
            vec![("bundle/swarm/other.SC2Map", "bad")],
            "another campaign",
        ),
        (
            "dependency",
            vec![("a/shared.SC2Mod", "bad"), ("b/Shared.SC2Mod", "bad")],
            "Duplicate dependency",
        ),
    ] {
        let path = game.zip(&format!("{name}.zip"), "wol", &files);
        game.fails(&["-ai", path.to_str().unwrap()], expected);
        game.fails(&["--import", path.to_str().unwrap()], expected);
        assert_eq!(
            fs::read_to_string(game.at("Maps/Campaign/mission.SC2Map")).unwrap(),
            "mission"
        );
    }
    let path = game.temp.path().join("symlink.zip");
    let mut zip = ZipWriter::new(File::create(&path).unwrap());
    zip.add_symlink("link", "/tmp", SimpleFileOptions::default())
        .unwrap();
    zip.finish().unwrap();
    game.fails(
        &["--import", path.to_str().unwrap()],
        "link or special file",
    );
    let blank = game.temp.path().join("blank.zip");
    write_zip(&blank, &[("mission.SC2Map", "map")]);
    game.fails(&["-ai", blank.to_str().unwrap()], "metadata.txt");
    game.fails(&["--apply", "--campaign", "nco", "good"], "campaign=nco");
    assert_eq!(
        fs::read_dir(game.at("Maps/CustomCampaigns"))
            .unwrap()
            .count(),
        1
    );
}

#[test]
fn install_mutations_refuse_links_and_respect_the_existing_lock() {
    let game = TestGame::new();
    let archive = game.zip("good.zip", "wol", &[]);
    game.apply(&archive);
    let lock = File::open(game.at(".sc2ccm/lock")).unwrap();
    rustix::fs::flock(&lock, rustix::fs::FlockOperation::NonBlockingLockExclusive).unwrap();
    game.fails(&["--restore", "wol"], "Another sc2ccm");
    drop(lock);
    let external = game.temp.path().join("external");
    fs::create_dir(&external).unwrap();
    symlink(&external, game.at("Maps/Campaign/nova")).unwrap();
    game.fails(&["--restore", "nco"], "link or special file");
    game.fails(&["--delete", "../Campaign"], "package name");
    assert!(game.at("Maps/Campaign/mission.SC2Map").is_file());
}

#[test]
fn discovers_wine_locations_and_reads_the_previous_config_format() {
    let game = TestGame::new();
    let config = game.temp.path().join("config/sc2ccm/dir");
    assert_eq!(game.ok(&["--source"]).trim(), game.root.to_str().unwrap());
    fs::write(&config, "/stale/StarCraft II\n").unwrap();
    let create = |prefix: &str| {
        let install = game
            .temp
            .path()
            .join(prefix)
            .join("drive_c/Program Files (x86)/StarCraft II");
        fs::create_dir_all(&install).unwrap();
        File::create(install.join("STARCRAFT II.EXE")).unwrap();
        install
    };
    let first = create("Games/battlenet/pfx");
    assert_eq!(game.ok(&["--source"]).trim(), first.to_str().unwrap());
    let second = create(".local/share/Steam/steamapps/compatdata/1/pfx");
    game.fails(&["--source"], "Multiple SC2 installations");
    game.ok(&["--source", second.to_str().unwrap()]);
    assert_eq!(game.ok(&["--source"]).trim(), second.to_str().unwrap());
}

#[test]
fn identifies_unmanaged_loose_maps() {
    let game = TestGame::new();
    fs::create_dir_all(game.at("Maps/Campaign")).unwrap();
    fs::write(game.at("Maps/Campaign/loose.SC2Map"), "existing").unwrap();
    assert!(
        game.ok(&["--list"])
            .contains("wol:\n  title=Unknown loose overrides")
    );
}

#[test]
fn zip_rejects_identical_member_names_even_if_the_reader_deduplicates_them() {
    let game = TestGame::new();
    let archive = game.zip(
        "duplicate.zip",
        "wol",
        &[("file-A", "test"), ("file-B", "test")],
    );
    let mut data = fs::read(&archive).unwrap();
    for index in 0..data.len() - 6 {
        if &data[index..index + 6] == b"file-B" {
            data[index + 5] = b'A';
        }
    }
    fs::write(&archive, data).unwrap();
    game.fails(
        &["--import", archive.to_str().unwrap()],
        "Duplicate ZIP entries",
    );
}

#[test]
fn combines_flags_and_restores_all_campaigns() {
    let game = TestGame::new();
    let wol = game.zip("first.zip", "wol", &[]);
    let lotv = game.zip("second.zip", "lotv", &[]);
    let paths = [wol.to_str().unwrap(), lotv.to_str().unwrap()];

    game.fails(&["-ai", paths[0], paths[1]], "accepts one");
    assert!(!game.at("Maps/CustomCampaigns").exists());
    let summary = game.ok(&["-ai", paths[0], "-lL"]);
    assert!(summary.contains("wol:\n  title=Test wol"));
    assert!(summary.contains("Wings of Liberty (wol)\n  first\tTest wol"));
    game.ok(&["-ia", paths[1]]);
    assert_eq!(game.ok(&["-rl"]).matches("title=Default").count(), 4);
    assert!(!game.at("Maps/Campaign/void").exists());

    assert_eq!(game.ok(&["-s"]).trim(), game.root.to_str().unwrap());
    assert_eq!(
        game.ok(&["-s", game.root.to_str().unwrap()]).trim(),
        game.root.to_str().unwrap()
    );
    let listing = game.ok(&["-dL", "first"]);
    assert!(!listing.contains("  first\t"));
    assert!(!game.at("Maps/CustomCampaigns/first").exists());
    assert!(listing.contains("  second\t"));
}

#[test]
fn missing_game_uses_one_diagnostic_and_help_needs_no_installation() {
    let game = TestGame::new();
    fs::remove_file(game.root.join("StarCraft II.exe")).unwrap();

    for args in [
        &[][..],
        &["-s"],
        &["-d"],
        &["-i", "test.zip"],
        &["--delete", "a mod"],
        &["--unknown"],
    ] {
        let output = game.run(args);
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
        assert_eq!(
            String::from_utf8_lossy(&output.stderr),
            "sc2-ccm: Unable to locate StarCraft 2 game files. Use 'sc2-ccm -h' for help\n"
        );
    }
    assert!(game.ok(&["-h"]).starts_with("usage: sc2ccm [<options>]"));
    assert_eq!(game.ok(&["--help"]), game.ok(&["-h"]));
    assert!(game.ok(&["--version"]).starts_with("sc2ccm "));
}

#[test]
fn discovers_custom_wine_paths_from_the_registry() {
    let game = TestGame::new();
    fs::remove_file(game.temp.path().join("config/sc2ccm/dir")).unwrap();
    let prefix = game.temp.path().join("Custom Prefix");
    let install = prefix.join("drive_c/Battle.net Games/SC2 Client");
    fs::create_dir_all(&install).unwrap();
    File::create(install.join("StarCraft II.exe")).unwrap();
    fs::write(
        prefix.join("system.reg"),
        concat!(
            "WINE REGISTRY Version 2\n",
            r"[Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\StarCraft II] 123",
            "\n",
            r#""InstallLocation"="C:\\Battle.net Games\\SC2 Client""#,
            "\n",
        ),
    )
    .unwrap();
    let output = game
        .command()
        .env("WINEPREFIX", prefix)
        .arg("-s")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        install.to_str().unwrap()
    );
}

#[test]
fn source_requires_the_exact_installation_path() {
    let game = TestGame::new();
    let nearby = game.root.join("Versions/Base123");
    let executable = game.root.join("StarCraft II.exe");
    fs::create_dir_all(&nearby).unwrap();
    let parent = game.root.parent().unwrap();
    for path in [nearby.as_path(), parent] {
        game.fails(
            &["--source", path.to_str().unwrap()],
            "Select the folder containing StarCraft II.exe",
        );
    }
    assert_eq!(
        game.ok(&["--source", executable.to_str().unwrap()]).trim(),
        game.root.to_str().unwrap()
    );
    assert_eq!(game.ok(&["-s"]).trim(), game.root.to_str().unwrap());
}

#[test]
fn source_resolves_the_game_root_from_recognized_executables() {
    let game = TestGame::new();
    for relative in ["Versions/Base123/SC2_x64.exe", "Support/SC2Switcher.exe"] {
        let executable = game.at(relative);
        fs::create_dir_all(executable.parent().unwrap()).unwrap();
        File::create(&executable).unwrap();
        assert_eq!(
            game.ok(&["--source", executable.to_str().unwrap()]).trim(),
            game.root.to_str().unwrap()
        );
    }

    let unrelated = game.at("StarCraft II Editor.exe");
    File::create(&unrelated).unwrap();
    game.fails(
        &["--source", unrelated.to_str().unwrap()],
        "Select a StarCraft II game executable",
    );
    assert_eq!(game.ok(&["-s"]).trim(), game.root.to_str().unwrap());
}

#[test]
fn restore_all_preserves_other_overrides_when_one_campaign_has_an_unsafe_path() {
    let game = TestGame::new();
    for campaign in ["wol", "hots"] {
        let archive = game.zip(&format!("{campaign}.zip"), campaign, &[]);
        game.apply(&archive);
    }

    let external = game.temp.path().join("external");
    fs::create_dir(&external).unwrap();
    fs::write(external.join("untouched.SC2Map"), "external").unwrap();
    symlink(&external, game.at("Maps/Campaign/nova")).unwrap();

    game.fails(&["--restore"], "link or special file");
    for path in [
        "Maps/Campaign/mission.SC2Map",
        "Maps/Campaign/swarm/mission.SC2Map",
    ] {
        assert_eq!(fs::read_to_string(game.at(path)).unwrap(), "mission");
    }
    assert!(game.at(".sc2ccm/active-wol").is_file());
    assert!(game.at(".sc2ccm/active-hots").is_file());
    assert_eq!(
        fs::read_to_string(external.join("untouched.SC2Map")).unwrap(),
        "external"
    );
}
