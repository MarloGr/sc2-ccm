mod campaign;
mod files;
mod locations;
mod manager;
mod package;
mod tui;

use std::{
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
    process::ExitCode,
};

use anyhow::{Result, bail, ensure};
use clap::{Parser, ValueEnum, error::ErrorKind};

use crate::{campaign::Campaign, manager::Manager};

const HELP: &str = "usage: sc2ccm [<options>]

Manage StarCraft II custom campaigns from the terminal
Run without options to open the interactive manager

Installation:
  -s, --source [PATH]       Show or set the StarCraft II installation folder
                            With PATH, search up to two levels above and below it

Library and campaigns:
  -i, --import <PATH>...    Add ZIP archives or unpacked mods to the library
  -a, --apply <MOD>         Activate a mod by the name shown in --library
                            With --import, import and activate a single package
  -d, --delete <MOD>        Remove a mod's files from the library
                            Active maps stay installed until you switch or restore
  -r, --restore [CAMPAIGN]  Restore the original maps for wol, hots, lotv, or nco
                            Omit CAMPAIGN to restore all four campaigns

Listing:
  -l, --list                Show the active campaign for each of the four slots
  -L, --library             List available mods by campaign and show their names
                            for use with --apply and --delete

General:
  -h, --help                Show this help
      --version             Show the version

Examples:
  Save a StarCraft II installation using its parent folder
    sc2ccm --source \"$HOME/Games/battlenet/drive_c/Program Files (x86)\"

  Import an archive and an unpacked mod, then list the library
    sc2ccm --import ./TerranRemix.zip './Protoss Remix' --library

  Activate a previously imported mod and show what is active
    sc2ccm --apply 'Protoss Remix' --list

  Import and activate an archive in one invocation
    sc2ccm --import --apply ./TerranRemix.zip

  Restore the original Legacy of the Void campaign
    sc2ccm --restore lotv

  Delete the library entry named Protoss Remix
    sc2ccm --delete 'Protoss Remix'

Press ? for controls while application is running
";

#[derive(Parser)]
#[command(version, override_help = HELP)]
struct Cli {
    #[arg(short, long)]
    import: bool,
    #[arg(short, long)]
    apply: bool,
    #[arg(short, long)]
    list: bool,
    #[arg(short = 'L', long)]
    library: bool,
    #[arg(short, long)]
    restore: bool,
    #[arg(short, long)]
    source: bool,
    #[arg(short, long)]
    delete: bool,
    #[arg(long, hide = true)]
    game_dir: Option<PathBuf>,
    #[arg(long, hide = true)]
    campaign: Option<Campaign>,
    args: Vec<OsString>,
}

impl Cli {
    fn run(self) -> Result<()> {
        let operations = [
            self.import || self.apply,
            self.restore,
            self.source,
            self.delete,
        ]
        .into_iter()
        .filter(|flag| *flag)
        .count();

        // An explicit valid path can configure a fresh installation.
        let root = if self.source
            && operations == 1
            && let [path] = self.args.as_slice()
        {
            let path = Path::new(path);
            match locations::find_near(path) {
                Ok(root) => root,
                Err(error) if error.is::<locations::Unavailable>() => {
                    locations::resolve()?;
                    bail!(
                        "No StarCraft II installation within two directory levels of {}",
                        path.display()
                    );
                }
                Err(error) => return Err(error),
            }
        } else if let Some(path) = self.game_dir {
            locations::validate(&path).map_err(|_| locations::Unavailable)?
        } else {
            locations::resolve()?
        };

        ensure!(
            operations <= 1,
            "Combine one operation with --list or --library."
        );
        let manager = Manager::new(&root)?;
        match () {
            _ if self.source => {
                ensure!(self.args.len() <= 1, "--source accepts one game path.");
                if !self.args.is_empty() {
                    locations::save(&root)?;
                }
                println!("{}", root.display());
            }
            _ if self.import => {
                ensure!(
                    !self.args.is_empty(),
                    "--import needs at least one ZIP or folder."
                );
                ensure!(
                    !self.apply || self.args.len() == 1,
                    "Import and apply accepts one ZIP or folder."
                );
                for path in &self.args {
                    let package = manager.import(Path::new(path))?;
                    let name = package.path.file_name().unwrap();
                    println!(
                        "Imported {} ({}) as {}.",
                        package.metadata.title(),
                        package.campaign,
                        name.to_string_lossy()
                    );
                    if self.apply {
                        let info = manager.activate(name, Some(package.campaign))?;
                        println!("Activated {}.", info.title());
                    }
                }
            }
            _ if self.apply => {
                let info = manager.activate(one_mod(&self.args)?, self.campaign)?;
                println!("Activated {}.", info.title());
            }
            _ if self.delete => {
                let info = manager.remove_package(one_mod(&self.args)?, self.campaign)?;
                println!("Deleted {} from the library.", info.title());
            }
            _ if self.restore => {
                let campaigns = match self.args.as_slice() {
                    [] => Campaign::ALL.as_slice(),
                    [name] => &[Campaign::from_str(&name.to_string_lossy(), true)
                        .map_err(anyhow::Error::msg)?],
                    _ => bail!("--restore accepts one campaign."),
                };
                manager.restore(campaigns)?;
                for campaign in campaigns {
                    println!("Restored {campaign} to default.");
                }
            }
            _ => {
                ensure!(
                    self.args.is_empty(),
                    "Use a flag with arguments. See sc2ccm -h."
                );
                if !self.list && !self.library {
                    return tui::run(manager);
                }
            }
        }
        if self.list {
            for campaign in Campaign::ALL {
                println!("{campaign}:");
                for (key, value) in manager.active(campaign)?.fields() {
                    println!("  {key}={value}");
                }
            }
        }
        if self.library {
            let (packages, errors) = manager.library()?;
            for campaign in Campaign::ALL {
                println!("{} ({campaign})", campaign.name());
                for package in packages.iter().filter(|item| item.campaign == campaign) {
                    println!(
                        "  {}\t{}",
                        package.path.file_name().unwrap().to_string_lossy(),
                        package.metadata.title()
                    );
                }
            }
            for error in errors {
                eprintln!("sc2ccm: {error}");
            }
        }
        Ok(())
    }
}

fn one_mod(args: &[OsString]) -> Result<&OsStr> {
    match args {
        [name] => Ok(name),
        _ => bail!("Specify one mod by its library name."),
    }
}

fn main() -> ExitCode {
    let result = match Cli::try_parse() {
        Ok(cli) => cli.run(),
        Err(error) => match error.kind() {
            ErrorKind::DisplayHelp | ErrorKind::DisplayVersion => error.exit(),
            _ => match locations::resolve() {
                Ok(_) => error.exit(),
                Err(error) => Err(error),
            },
        },
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            if error.is::<locations::Unavailable>() {
                eprintln!("sc2-ccm: {error}");
            } else {
                eprintln!("sc2ccm: {error:#}");
            }
            ExitCode::FAILURE
        }
    }
}
