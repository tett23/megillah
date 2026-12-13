use megillah::{ProfileOptions, ProfileReport, ProfileSample, profile_epub_file};
use std::ffi::OsString;
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;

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

const STAGES: [(&str, fn(&ProfileSample) -> u128); 6] = [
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
    let profile_options = ProfileOptions {
        runs: options.runs,
        spine_index: options.spine_index,
        ..ProfileOptions::default()
    };
    let result = (|| -> Result<(), Box<dyn std::error::Error>> {
        let report = profile_epub_file(&options.input, &profile_options)?;
        write_report(&report, options.format, &mut io::stdout().lock())?;
        Ok(())
    })();
    match result {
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

fn write_report(report: &ProfileReport, format: Format, writer: &mut impl Write) -> io::Result<()> {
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
