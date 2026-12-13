use std::ffi::OsStr;
use std::process::ExitCode;

#[path = "profile/mod.rs"]
mod profile;

#[path = "export/mod.rs"]
mod export;

#[path = "validate/mod.rs"]
mod validate;

#[cfg(all(target_os = "macos", feature = "desktop"))]
#[path = "desktop/mod.rs"]
mod desktop;

fn main() -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    match args.next().as_deref() {
        Some(command) if command == OsStr::new("validate") => Ok(validate::run(args)),
        Some(command) if command == OsStr::new("profile") => Ok(profile::run(args)),
        Some(command) if command == OsStr::new("profile-library") => Ok(profile::run_library(args)),
        Some(command) if command == OsStr::new("export") => Ok(export::run(args)),
        _ => launch_reader(),
    }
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
    eprintln!(
        "Run `megillah validate --help`, `megillah profile --help`, `megillah profile-library --help`, or `megillah export --help` for command usage."
    );
    Ok(ExitCode::FAILURE)
}
