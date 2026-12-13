use base64::engine::general_purpose::STANDARD as BASE64;
use megillah::{Limits, Position, Reader, RenderSettings, Resume};
use std::collections::HashSet;
use std::ffi::OsString;
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicU64, Ordering};

mod codec;
#[cfg(all(target_os = "macos", feature = "desktop"))]
mod snapshot;
#[cfg(test)]
mod tests;

const HELP: &str = "Usage: megillah export <EPUB> --format <png|json|cbor> --output <FILE|->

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

#[derive(Clone, Copy, PartialEq, Eq)]
enum Format {
    Png,
    Json,
    Cbor,
}

struct Options {
    input: PathBuf,
    output: PathBuf,
    format: Format,
    spine_index: u32,
    anchor: Option<String>,
    width: u32,
    height: u32,
    scale: u32,
    font_size: u16,
    vertical: bool,
    stream: bool,
}

enum Action {
    Help,
    Export(Options),
}

fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Action, &'static str> {
    let (mut input, mut output, mut format) = (None, None, None);
    let mut spine_index = 0;
    let mut anchor = None;
    let (mut width, mut height, mut scale, mut font_size) = (1200, 900, 1, 18);
    let (mut vertical, mut stream) = (false, false);
    let mut seen = HashSet::new();
    let mut positional = false;
    while let Some(arg) = args.next() {
        if !positional && arg.as_encoded_bytes().starts_with(b"-") && arg != "-" {
            let flag = arg.to_str().ok_or("unknown option")?;
            if !seen.insert(arg.clone()) {
                return Err("repeated option");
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
                        return Err("--output expects a file path or -");
                    }
                    output = Some(value.into());
                }
                "--format" => {
                    format = Some(match text()? {
                        "png" => Format::Png,
                        "json" => Format::Json,
                        "cbor" => Format::Cbor,
                        _ => return Err("--format expects png, json, or cbor"),
                    });
                }
                "--spine" => {
                    spine_index = text()?
                        .parse()
                        .map_err(|_| "--spine expects a zero-based index")?
                }
                "--anchor" => {
                    let id = text()?;
                    if id.is_empty() {
                        return Err("--anchor expects an element ID");
                    }
                    anchor = Some(id.to_owned());
                }
                "--width" => width = text()?.parse().map_err(|_| "--width expects an integer")?,
                "--height" => {
                    height = text()?.parse().map_err(|_| "--height expects an integer")?
                }
                "--scale" => scale = text()?.parse().map_err(|_| "--scale expects 1 or 2")?,
                "--font-size" => {
                    font_size = text()?
                        .parse()
                        .map_err(|_| "--font-size expects an integer")?
                }
                "--writing-mode" => {
                    vertical = match text()? {
                        "horizontal" => false,
                        "vertical" => true,
                        _ => return Err("--writing-mode expects horizontal or vertical"),
                    };
                }
                _ => return Err("unknown option"),
            }
        } else if input.replace(arg.into()).is_some() {
            return Err("expected exactly one EPUB path");
        }
    }
    let format = format.ok_or("--format is required")?;
    if stream && format != Format::Cbor {
        return Err("--stream requires --format cbor");
    }
    if !matches!(scale, 1 | 2) {
        return Err("--scale expects 1 or 2");
    }
    if !(10..=48).contains(&font_size) {
        return Err("--font-size expects 10–48");
    }
    let out_width = u64::from(width) * u64::from(scale);
    let out_height = u64::from(height) * u64::from(scale);
    if !(1..=8192).contains(&out_width)
        || !(1..=8192).contains(&out_height)
        || out_width * out_height > 16_777_216
    {
        return Err("output must be 1–8192 pixels per side and at most 16777216 pixels total");
    }

    Ok(Action::Export(Options {
        input: input.ok_or("an EPUB path is required")?,
        output: output.ok_or("--output is required")?,
        format,
        spine_index,
        anchor,
        width,
        height,
        scale,
        font_size,
        vertical,
        stream,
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
                error.to_string().escape_debug()
            );
            ExitCode::FAILURE
        }
    }
}

#[derive(Debug)]
struct Prepared {
    document: String,
    sha256: String,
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
    let spine_index = options.spine_index as usize;
    if book.chapter_path(spine_index).is_none() {
        return Err(io::Error::other("chapter is outside the reading order").into());
    }

    let mut reader = Reader::new(book);
    reader.set_settings(RenderSettings {
        vertical: options.vertical,
        font_size: options.font_size,
    });
    let position = Position {
        sha256: reader.book().sha256().to_owned(),
        spine_index,
        element_id: options.anchor.clone(),
        utf8_offset: 0,
    };
    if reader.restore(&position) != Resume::Restored {
        return Err(io::Error::other("anchor is unavailable in the selected chapter").into());
    }
    Ok(Prepared {
        document: reader.document()?,
        sha256: position.sha256,
        source,
        metadata,
        output,
    })
}

fn export(options: &Options) -> Result<(), Error> {
    let prepared = prepare(options)?;
    let rgba = snapshot::capture(
        &prepared.document,
        options.width,
        options.height,
        options.scale,
        options.anchor.as_deref(),
        options.vertical,
    )?;
    let header = codec::Header::new(
        &prepared.sha256,
        options.spine_index,
        options.anchor.as_deref(),
        options.width * options.scale,
        options.height * options.scale,
        options.scale,
    );
    if let Some(output) = &prepared.output {
        atomic_write(output, &prepared.source, &prepared.metadata, |file| {
            codec::write(file, options.format, options.stream, &header, &rgba)?;
            Ok(())
        })
    } else {
        let mut out = io::stdout().lock();
        codec::write(&mut out, options.format, options.stream, &header, &rgba)?;
        out.flush()?;
        Ok(())
    }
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

#[cfg(not(all(target_os = "macos", feature = "desktop")))]
mod snapshot {
    use super::Error;
    use std::io;

    pub(super) fn capture(
        _: &str,
        _: u32,
        _: u32,
        _: u32,
        _: Option<&str>,
        _: bool,
    ) -> Result<Vec<u8>, Error> {
        Err(io::Error::other("export requires a macOS build with the desktop Cargo feature").into())
    }
}
