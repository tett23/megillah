use megillah::{Limits, ProfileTimings, profile_chapter};
use serde::Serialize;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

const HELP: &str = "Usage: megillah profile <EPUB> [OPTIONS]

Options:
  --spine <INDEX>        Zero-based spine index [default: 0]
  --runs <COUNT>         Number of measured runs [default: 1, range: 1–100]
  --format <human|json>  Report format [default: human]
  -h, --help             Show this help";

#[derive(Clone, Copy, Default)]
enum Format {
    #[default]
    Human,
    Json,
}

struct Options {
    input: PathBuf,
    spine_index: usize,
    runs: usize,
    format: Format,
}

enum Action {
    Help,
    Profile(Options),
}

fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Action, &'static str> {
    let mut input = None;
    let mut spine = None;
    let mut runs = None;
    let mut format = None;
    let mut positional = false;
    while let Some(arg) = args.next() {
        match arg.to_str().filter(|_| !positional) {
            Some("-h" | "--help") => return Ok(Action::Help),
            Some("--") => positional = true,
            Some("--spine") if spine.is_none() => {
                spine = Some(next_number(&mut args).ok_or("--spine expects a zero-based index")?);
            }
            Some("--runs") if runs.is_none() => {
                let count = next_number(&mut args)
                    .filter(|count| (1..=100).contains(count))
                    .ok_or("--runs expects a count from 1 to 100")?;
                runs = Some(count);
            }
            Some("--format") if format.is_none() => {
                format = Some(
                    match args.next().as_deref().and_then(|value| value.to_str()) {
                        Some("human") => Format::Human,
                        Some("json") => Format::Json,
                        _ => return Err("--format expects human or json"),
                    },
                );
            }
            _ if !positional && arg.as_encoded_bytes().starts_with(b"-") => {
                return Err("unknown or repeated option");
            }
            _ if input.is_none() => input = Some(arg.into()),
            _ => return Err("expected exactly one EPUB path"),
        }
    }

    Ok(Action::Profile(Options {
        input: input.ok_or("an EPUB path is required")?,
        spine_index: spine.unwrap_or(0),
        runs: runs.unwrap_or(1),
        format: format.unwrap_or_default(),
    }))
}

fn next_number(args: &mut impl Iterator<Item = OsString>) -> Option<usize> {
    args.next()?.to_str()?.parse().ok()
}

#[derive(Serialize)]
struct Report {
    schema_version: u32,
    sha256: String,
    input_bytes: usize,
    spine_index: usize,
    samples: Vec<Sample>,
}

#[derive(Serialize)]
struct Sample {
    read_file: u128,
    #[serde(flatten)]
    core: ProfileTimings,
}

const STAGES: [(&str, fn(&Sample) -> u128); 6] = [
    ("read_file", |sample| sample.read_file),
    ("archive", |sample| sample.core.archive),
    ("package", |sample| sample.core.package),
    ("decode_spine", |sample| sample.core.decode_spine),
    ("sha256", |sample| sample.core.sha256),
    ("render_chapter", |sample| sample.core.render_chapter),
];

pub(super) fn run(args: impl Iterator<Item = OsString>) -> ExitCode {
    let options = match parse(args) {
        Ok(Action::Help) => {
            println!("{HELP}");
            return ExitCode::SUCCESS;
        }
        Ok(Action::Profile(options)) => options,
        Err(error) => {
            eprintln!("{error}\n\n{HELP}");
            return ExitCode::from(2);
        }
    };
    match profile(&options).and_then(|report| {
        write_report(&report, options.format, &mut io::stdout().lock())?;
        Ok(())
    }) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!(
                "Could not profile EPUB: {}",
                error.to_string().escape_debug()
            );
            ExitCode::FAILURE
        }
    }
}

fn profile(options: &Options) -> Result<Report, Box<dyn std::error::Error>> {
    let limits = Limits::default();
    let mut report = Report {
        schema_version: 1,
        sha256: String::new(),
        input_bytes: 0,
        spine_index: options.spine_index,
        samples: Vec::with_capacity(options.runs),
    };
    for _ in 0..options.runs {
        let start = Instant::now();
        let bytes = read_epub(&options.input, limits.input_bytes)?;
        let read_file = start.elapsed().as_nanos();
        let result = profile_chapter(&bytes, limits, options.spine_index)?;
        if report.samples.is_empty() {
            report.sha256 = result.sha256;
            report.input_bytes = bytes.len();
        } else if report.sha256 != result.sha256 {
            return Err("input EPUB changed between measured runs".into());
        }
        report.samples.push(Sample {
            read_file,
            core: result.timings,
        });
    }
    Ok(report)
}

fn read_epub(path: &Path, limit: usize) -> io::Result<Vec<u8>> {
    let metadata = fs::metadata(path)?;
    if !metadata.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "input is not a regular file",
        ));
    }
    if metadata.len() > limit as u64 {
        return Err(input_limit_error());
    }
    let mut bytes = Vec::new();
    File::open(path)?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(input_limit_error());
    }
    Ok(bytes)
}

fn input_limit_error() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "input exceeds the EPUB size limit",
    )
}

fn write_report(report: &Report, format: Format, writer: &mut impl Write) -> io::Result<()> {
    match format {
        Format::Human => {
            writeln!(
                writer,
                "EPUB {} ({} bytes), spine {}, {} measured runs",
                report.sha256,
                report.input_bytes,
                report.spine_index,
                report.samples.len()
            )?;
            for (name, time) in STAGES {
                let mut values: Vec<_> = report.samples.iter().map(time).collect();
                values.sort_unstable();
                let lower = values[(values.len() - 1) / 2];
                let upper = values[values.len() / 2];
                let median = lower + (upper - lower) / 2;
                writeln!(writer, "{name}: {median} ns (median)")?;
            }
        }
        Format::Json => {
            serde_json::to_writer(&mut *writer, report)?;
            writeln!(writer)?;
        }
    }
    writer.flush()
}
