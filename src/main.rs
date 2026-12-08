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

const HELP: &str = "usage: sc2ccm [<flags>] [<args> ...]

Flags:
  -h, --help     Show help.
      --version  Show application version.
  -i, --import   Import one or more ZIPs or folders.
  -a, --apply    Apply an imported mod by its library name.
  -ia, -ai       Import and apply one ZIP or folder.
  -l, --list     Show active mods for all campaigns.
  -L, --library  List campaigns and their available mods.
  -r, --restore  Restore wol, hots, lotv, nco, or all without an argument.
  -d, --dir      Show the game folder, or set it with a path.
  -d, --delete   Delete a mod by its library name.

Run sc2ccm without flags to open the campaign manager.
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
    #[arg(short = 'd', conflicts_with_all = ["dir", "delete"])]
    dir_or_delete: bool,
    #[arg(long)]
    dir: bool,
    #[arg(long)]
    delete: bool,
    #[arg(long, hide = true)]
    game_dir: Option<PathBuf>,
    #[arg(long, hide = true)]
    campaign: Option<Campaign>,
    args: Vec<OsString>,
}

impl Cli {
    fn run(self) -> Result<()> {
        let path = self.args.first().map(Path::new);
        let short_dir = self.dir_or_delete
            && path.is_none_or(|path| {
                path.file_name() != Some(path.as_os_str())
                    || locations::expand(path).is_dir()
                    || locations::validate(path).is_ok()
            });
        let dir = self.dir || short_dir;
        let delete = self.delete || (self.dir_or_delete && !short_dir);
        let operations = [self.import || self.apply, self.restore, dir, delete]
            .into_iter()
            .filter(|flag| *flag)
            .count();

        // An explicit valid path can configure a fresh installation.
        let root = if dir && operations == 1 && self.args.len() == 1 {
            match locations::validate(path.unwrap()) {
                Ok(root) => root,
                Err(error) => {
                    locations::resolve()?;
                    return Err(error);
                }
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
            _ if dir => {
                ensure!(self.args.len() <= 1, "--dir accepts one game path.");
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
            _ if delete => {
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
