use std::ffi::OsStr;
use std::process::ExitCode;

#[path = "validate/mod.rs"]
mod validate;

#[cfg(all(target_os = "macos", feature = "desktop"))]
#[path = "desktop/mod.rs"]
mod desktop;

fn main() -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    if args.next().as_deref() == Some(OsStr::new("validate")) {
        return Ok(validate::run(args));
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
    eprintln!("Run `megillah validate --help` for EPUB validation usage.");
    Ok(ExitCode::FAILURE)
}
