mod campaign;
mod files;
mod locations;
mod manager;
mod package;
mod tui;

use std::{ffi::OsString, path::PathBuf, process::ExitCode};

use anyhow::Result;
use clap::{Parser, Subcommand};

use crate::{campaign::Campaign, manager::Manager};

#[derive(Parser)]
#[command(version, about, bin_name = invoked_name())]
struct Cli {
    #[arg(long, hide = true)]
    game_dir: Option<PathBuf>,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Browse and manage campaigns in the terminal (default)
    Tui,
    /// Show the active campaign metadata
    List,
    /// Apply a ZIP or campaign folder directly
    Apply {
        campaign: Campaign,
        package: PathBuf,
    },
    /// Restore the original campaign
    Reset { campaign: Campaign },
    /// Show or set the StarCraft II installation folder
    Dir { path: Option<PathBuf> },
    /// Add ZIPs or campaign folders to the library
    Import {
        #[arg(required = true)]
        packages: Vec<PathBuf>,
    },
    /// List the campaign packages available to activate
    Library,
    /// Apply a package from the library by its package name
    Activate {
        #[arg(long)]
        campaign: Option<Campaign>,
        package: OsString,
    },
    /// Remove a package from the library
    Remove { package: OsString },
}

fn invoked_name() -> &'static str {
    if std::env::args_os()
        .next()
        .is_some_and(|path| std::path::Path::new(&path).file_name() == Some("sc2-ccm".as_ref()))
    {
        "sc2-ccm"
    } else {
        "sc2ccm"
    }
}

fn run(command: Command, game_dir: Option<PathBuf>) -> Result<()> {
    let command = match command {
        Command::Tui => return tui::run(),
        Command::Dir { path } => {
            let location = match path {
                Some(path) => locations::save(&path)?,
                None => locations::resolve()?,
            };
            println!("{}", location.display());
            return Ok(());
        }
        command => command,
    };

    let root = match game_dir {
        Some(path) => path,
        None => locations::resolve()?,
    };
    let manager = Manager::new(&root)?;
    match command {
        Command::List => {
            for campaign in Campaign::ALL {
                println!("{campaign}:");
                for (key, value) in manager.active(campaign)?.fields() {
                    println!("  {key}={value}");
                }
            }
        }
        Command::Apply { campaign, package } => {
            let info = manager.apply(&package, campaign)?;
            println!("Applied {} to {campaign}.", info.title());
        }
        Command::Reset { campaign } => {
            manager.reset(campaign)?;
            println!("Reset {campaign} to default.");
        }
        Command::Import { packages } => {
            for path in packages {
                let package = manager.import(&path)?;
                println!(
                    "Imported {} ({}) as {}.",
                    package.metadata.title(),
                    package.campaign,
                    package.path.file_name().unwrap().to_string_lossy()
                );
            }
        }
        Command::Library => {
            let (packages, errors) = manager.library()?;
            for package in packages {
                println!(
                    "{}\t{}\t{}",
                    package.campaign,
                    package.path.file_name().unwrap().to_string_lossy(),
                    package.metadata.title()
                );
            }
            for error in errors {
                eprintln!("sc2ccm: {error}");
            }
        }
        Command::Activate { campaign, package } => {
            let info = manager.activate(&package, campaign)?;
            println!("Activated {}.", info.title());
        }
        Command::Remove { package } => {
            let info = manager.remove_package(&package)?;
            println!("Removed {} from the library.", info.title());
        }
        Command::Tui | Command::Dir { .. } => unreachable!(),
    }
    Ok(())
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli.command.unwrap_or(Command::Tui), cli.game_dir) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("sc2ccm: {error:#}");
            ExitCode::FAILURE
        }
    }
}
