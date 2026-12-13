#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("The standalone Megillah application currently requires macOS.");
    std::process::exit(1);
}

#[cfg(target_os = "macos")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    desktop::run()
}

#[cfg(target_os = "macos")]
#[path = "desktop/mod.rs"]
mod desktop;
