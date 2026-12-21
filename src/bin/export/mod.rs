use megillah::{
    CapturedViewport, ExportFormat, Limits, PreparedViewport, ViewportOptions, prepare_viewport,
};
use std::collections::HashSet;
use std::ffi::OsString;
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicU64, Ordering};

#[cfg(test)]
mod tests;

pub(super) const HELP: &str =
    "Usage: megillah export <EPUB> --format <png|json|cbor> --output <FILE|->

Options:
  --spine <INDEX>                Zero-based spine index [default: 0]
  --anchor <ID>                  Start near an element in the selected chapter
  --width <PX>                   Viewport width in CSS pixels [default: 1200]
  --height <PX>                  Viewport height in CSS pixels [default: 900]
  --scale <1|2>                  Output pixels per CSS pixel [default: 1]
  --font-size <PX>                Text size in CSS pixels [default: 18, range: 10–48]
  --writing-mode <horizontal|vertical>
                                 Reading direction [default: horizontal]
  --stream                       Write a CBOR Sequence [requires --format cbor]
  -h, --help                     Show this help";

type Error = Box<dyn std::error::Error>;

struct Options {
    input: PathBuf,
    output: PathBuf,
    format: ExportFormat,
    viewport: ViewportOptions,
}

enum Action {
    Help,
    Export(Options),
}

fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Action, String> {
    let (mut input, mut output, mut format) = (None, None, None);
    let mut viewport = ViewportOptions::default();
    let mut stream = false;
    let mut seen = HashSet::new();
    let mut positional = false;
    while let Some(arg) = args.next() {
        if !positional && arg.as_encoded_bytes().starts_with(b"-") && arg != "-" {
            let flag = arg.to_str().ok_or("unknown option")?;
            if !seen.insert(arg.clone()) {
                return Err("repeated option".into());
            }
            if flag == "--" {
                positional = true;
                continue;
            }
            if matches!(flag, "-h" | "--help") {
                return Ok(Action::Help);
            }
            if flag == "--stream" {
                stream = true;
                continue;
            }
            let value = args.next().ok_or("option requires a value")?;
            let text = || value.to_str().ok_or("option requires a UTF-8 value");
            match flag {
                "--output" => {
                    if value.is_empty() {
                        return Err("--output expects a file path or -".into());
                    }
                    output = Some(value.into());
                }
                "--format" => {
                    format = Some(match text()? {
                        "png" => ExportFormat::Png,
                        "json" => ExportFormat::Json,
                        "cbor" => ExportFormat::Cbor,
                        _ => return Err("--format expects png, json, or cbor".into()),
                    });
                }
                "--spine" => {
                    viewport.spine_index = text()?
                        .parse()
                        .map_err(|_| "--spine expects a zero-based index")?
                }
                "--anchor" => {
                    let id = text()?;
                    if id.is_empty() {
                        return Err("--anchor expects an element ID".into());
                    }
                    viewport.anchor = Some(id.to_owned());
                }
                "--width" => {
                    viewport.width = text()?.parse().map_err(|_| "--width expects an integer")?
                }
                "--height" => {
                    viewport.height = text()?.parse().map_err(|_| "--height expects an integer")?
                }
                "--scale" => {
                    viewport.scale = text()?.parse().map_err(|_| "--scale expects 1 or 2")?
                }
                "--font-size" => {
                    viewport.font_size = text()?
                        .parse()
                        .map_err(|_| "--font-size expects an integer")?
                }
                "--writing-mode" => {
                    viewport.vertical = match text()? {
                        "horizontal" => false,
                        "vertical" => true,
                        _ => return Err("--writing-mode expects horizontal or vertical".into()),
                    };
                }
                _ => return Err("unknown option".into()),
            }
        } else if input.replace(arg.into()).is_some() {
            return Err("expected exactly one EPUB path".into());
        }
    }
    let format = format.ok_or("--format is required")?;
    let format = match (format, stream) {
        (ExportFormat::Cbor, true) => ExportFormat::CborSequence,
        (_, true) => return Err("--stream requires --format cbor".into()),
        (format, false) => format,
    };
    viewport.validate().map_err(|error| error.to_string())?;

    Ok(Action::Export(Options {
        input: input.ok_or("an EPUB path is required")?,
        output: output.ok_or("--output is required")?,
        format,
        viewport,
    }))
}

pub(super) fn run(args: impl Iterator<Item = OsString>) -> ExitCode {
    let options = match parse(args) {
        Ok(Action::Help) => {
            println!("{HELP}");
            return ExitCode::SUCCESS;
        }
        Ok(Action::Export(options)) => options,
        Err(message) => {
            eprintln!("{message}\n\n{HELP}");
            return ExitCode::from(2);
        }
    };
    match export(&options) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!(
                "Could not export EPUB: {}",
                crate::message::escape_control(&error.to_string())
            );
            ExitCode::FAILURE
        }
    }
}

#[derive(Debug)]
struct Prepared {
    viewport: PreparedViewport,
    source: PathBuf,
    metadata: Metadata,
    output: Option<PathBuf>,
}

fn prepare(options: &Options) -> Result<Prepared, Error> {
    let source = options.input.canonicalize()?;
    let limits = Limits::default();
    let metadata = source.metadata()?;
    if !metadata.is_file() {
        return Err(io::Error::other("input is not a regular file").into());
    }
    let output = if options.output.as_os_str() == "-" {
        None
    } else {
        let path = absolute_output_path(&options.output)?;
        reject_same_file(&source, &metadata, &path)?;
        Some(path)
    };
    if metadata.len() > limits.input_bytes as u64 {
        return Err(io::Error::other("resource_limit: EPUB exceeds the input size limit").into());
    }
    let file = File::open(&source)?;
    let metadata = file.metadata()?;
    if let Some(path) = &output {
        reject_same_file(&source, &metadata, path)?;
    }
    let mut bytes = Vec::new();
    file.take(limits.input_bytes as u64 + 1)
        .read_to_end(&mut bytes)?;
    let book = megillah::open(&bytes, limits)?;
    Ok(Prepared {
        viewport: prepare_viewport(&book, &options.viewport)?,
        source,
        metadata,
        output,
    })
}

fn export(options: &Options) -> Result<(), Error> {
    let prepared = prepare(options)?;
    let captured = capture(prepared.viewport)?;
    if let Some(output) = &prepared.output {
        atomic_write(output, &prepared.source, &prepared.metadata, |file| {
            captured.write(options.format, file)?;
            Ok(())
        })
    } else {
        captured.write(options.format, io::stdout().lock())?;
        Ok(())
    }
}

#[cfg(all(target_os = "macos", feature = "macos-capture"))]
fn capture(viewport: PreparedViewport) -> Result<CapturedViewport, Error> {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};

    // The standalone CLI owns its application policy. The library leaves the host's policy alone.
    if let Some(main) = MainThreadMarker::new() {
        NSApplication::sharedApplication(main)
            .setActivationPolicy(NSApplicationActivationPolicy::Prohibited);
    }
    Ok(megillah::capture_macos(viewport)?)
}

#[cfg(not(all(target_os = "macos", feature = "macos-capture")))]
fn capture(_: PreparedViewport) -> Result<CapturedViewport, Error> {
    Err(io::Error::other(
        "export requires a macOS build with the macos-capture or desktop Cargo feature",
    )
    .into())
}

fn absolute_output_path(path: &Path) -> io::Result<PathBuf> {
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::other("output needs a file name"))?;
    let directory = path
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    Ok(directory.canonicalize()?.join(name))
}

fn reject_same_file(source: &Path, input_metadata: &Metadata, output: &Path) -> io::Result<()> {
    let identical = match fs::metadata(output) {
        Ok(output_metadata) => {
            #[cfg(unix)]
            {
                use std::os::unix::fs::MetadataExt;
                (input_metadata.dev(), input_metadata.ino())
                    == (output_metadata.dev(), output_metadata.ino())
                    || fs::canonicalize(output)? == source
            }
            #[cfg(not(unix))]
            {
                let _ = (input_metadata, output_metadata);
                fs::canonicalize(output)? == source
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => output == source,
        Err(error) => return Err(error),
    };
    if identical {
        return Err(io::Error::other("output refers to the input EPUB"));
    }
    Ok(())
}

fn atomic_write(
    output: &Path,
    source: &Path,
    metadata: &Metadata,
    encode: impl FnOnce(&mut io::BufWriter<File>) -> Result<(), Error>,
) -> Result<(), Error> {
    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);
    let parent = output
        .parent()
        .ok_or_else(|| io::Error::other("output needs a parent directory"))?;
    let (pending, file) = loop {
        let count = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
        let pending = parent.join(format!(
            ".megillah-export-{}-{count}.tmp",
            std::process::id()
        ));
        if pending == output {
            continue;
        }
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&pending)
        {
            Ok(file) => break (pending, file),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error.into()),
        }
    };
    let result = (|| {
        let mut buffered = io::BufWriter::new(file);
        encode(&mut buffered)?;
        buffered.flush()?;
        let file = buffered.into_inner()?;
        file.sync_all()?;
        drop(file);
        reject_same_file(source, metadata, output)?;
        fs::rename(&pending, output)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(pending);
    }
    result
}
