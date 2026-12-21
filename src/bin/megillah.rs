use std::ffi::{OsStr, OsString};
use std::io::{self, Write};
use std::process::ExitCode;

#[path = "profile/mod.rs"]
mod profile;

#[path = "export/mod.rs"]
mod export;

#[path = "validate/mod.rs"]
mod validate;

#[path = "help/mod.rs"]
mod help;

#[path = "message/mod.rs"]
mod message;

#[cfg(all(target_os = "macos", feature = "desktop"))]
#[path = "desktop/mod.rs"]
mod desktop;

fn main() -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    match args.next().as_deref() {
        None => Ok(help::print_root_human()),
        Some(command) if command == OsStr::new("-h") || command == OsStr::new("--help") => {
            Ok(help::print_root_human())
        }
        Some(command) if command == OsStr::new("open") => run_open(args),
        Some(command) if command == OsStr::new("validate") => Ok(validate::run(args)),
        Some(command) if command == OsStr::new("profile") => Ok(profile::run(args)),
        Some(command) if command == OsStr::new("profile-library") => Ok(profile::run_library(args)),
        Some(command) if command == OsStr::new("export") => Ok(export::run(args)),
        Some(command) if command == OsStr::new("help") => Ok(help::run(args)),
        Some(command) => {
            eprintln!("error: unknown subcommand `{}`", command.to_string_lossy());
            eprintln!("Run `megillah --help` for usage.");
            Ok(ExitCode::FAILURE)
        }
    }
}

fn run_open(args: impl Iterator<Item = OsString>) -> Result<ExitCode, Box<dyn std::error::Error>> {
    for arg in args {
        if arg == OsStr::new("-h") || arg == OsStr::new("--help") {
            if writeln!(io::stdout().lock(), "{}", help::OPEN_HELP).is_err() {
                return Ok(ExitCode::FAILURE);
            }
            return Ok(ExitCode::SUCCESS);
        }
    }
    launch_reader()
}

#[cfg(all(target_os = "macos", feature = "desktop"))]
fn launch_reader() -> Result<ExitCode, Box<dyn std::error::Error>> {
    desktop::run()?;
    Ok(ExitCode::SUCCESS)
}

#[cfg(not(all(target_os = "macos", feature = "desktop")))]
fn launch_reader() -> Result<ExitCode, Box<dyn std::error::Error>> {
    #[cfg(not(target_os = "macos"))]
    eprintln!("The standalone Megillah application currently requires macOS.");
    #[cfg(target_os = "macos")]
    eprintln!("The standalone Megillah application requires the desktop Cargo feature.");
    eprintln!("Run `megillah --help` for available commands.");
    Ok(ExitCode::FAILURE)
}
