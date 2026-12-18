use megillah::{
    LibraryProfileReport, LibraryProfileSample, ProfileOptions, ProfileReport, ProfileSample,
    profile_epub_file, profile_library_file,
};
use std::ffi::OsString;
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;

pub(super) const HELP: &str = "Usage: megillah profile <EPUB> [OPTIONS]

Options:
  --spine <INDEX>        Zero-based spine index [default: 0]
  --runs <COUNT>         Number of measured runs [default: 1, range: 1–100]
  --format <human|json>  Report format [default: human]
  -h, --help             Show this help";

pub(super) const LIBRARY_HELP: &str = "Usage: megillah profile-library <EPUB> [OPTIONS]

Options:
  --runs <COUNT>         Number of measured runs [default: 1, range: 1–100]
  --format <human|json>  Report format [default: human]
  -h, --help             Show this help";

#[derive(Clone, Copy)]
enum Command {
    Epub,
    Library,
}

impl Command {
    fn help(self) -> &'static str {
        match self {
            Self::Epub => HELP,
            Self::Library => LIBRARY_HELP,
        }
    }
}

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

fn parse(
    command: Command,
    mut args: impl Iterator<Item = OsString>,
) -> Result<Action, &'static str> {
    let mut input = None;
    let mut spine = None;
    let mut runs = None;
    let mut format = None;
    let mut positional = false;
    while let Some(arg) = args.next() {
        match arg.to_str().filter(|_| !positional) {
            Some("-h" | "--help") => return Ok(Action::Help),
            Some("--") => positional = true,
            Some("--spine") if matches!(command, Command::Epub) && spine.is_none() => {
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

type Stage<T> = (&'static str, fn(&T) -> u128);

const STAGES: [Stage<ProfileSample>; 6] = [
    ("read_file", |sample| sample.read_file),
    ("archive", |sample| sample.core.archive),
    ("package", |sample| sample.core.package),
    ("decode_spine", |sample| sample.core.decode_spine),
    ("sha256", |sample| sample.core.sha256),
    ("render_chapter", |sample| sample.core.render_chapter),
];

const LIBRARY_STAGES: [Stage<LibraryProfileSample>; 6] = [
    ("import_read", |sample| sample.import_read),
    ("import_inspect", |sample| sample.import_inspect),
    ("import_commit", |sample| sample.import_commit),
    ("list", |sample| sample.list),
    ("save_position", |sample| sample.save_position),
    ("reopen", |sample| sample.reopen),
];

pub(super) fn run(args: impl Iterator<Item = OsString>) -> ExitCode {
    run_command(Command::Epub, args)
}

pub(super) fn run_library(args: impl Iterator<Item = OsString>) -> ExitCode {
    run_command(Command::Library, args)
}

fn run_command(command: Command, args: impl Iterator<Item = OsString>) -> ExitCode {
    let help = command.help();
    let options = match parse(command, args) {
        Ok(Action::Help) => {
            return match writeln!(io::stdout().lock(), "{help}") {
                Ok(()) => ExitCode::SUCCESS,
                Err(error) => {
                    eprintln!(
                        "error: Could not write profile help to stdout: {error}. Check the output destination."
                    );
                    ExitCode::FAILURE
                }
            };
        }
        Ok(Action::Profile(options)) => options,
        Err(error) => {
            match command {
                Command::Epub => eprintln!("{error}\n\n{help}"),
                Command::Library => eprintln!("error: {error}\n\n{help}"),
            }
            return ExitCode::from(2);
        }
    };
    let result = run_profile(command, &options);
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let error = error.to_string();
            match command {
                Command::Epub => eprintln!("Could not profile EPUB: {}", error.escape_debug()),
                Command::Library => {
                    eprintln!("error: Could not profile library: {}", error.escape_debug())
                }
            }
            ExitCode::FAILURE
        }
    }
}

fn run_profile(command: Command, options: &Options) -> Result<(), Box<dyn std::error::Error>> {
    let result = match command {
        Command::Epub => {
            let profile_options = ProfileOptions {
                runs: options.runs,
                spine_index: options.spine_index,
                ..ProfileOptions::default()
            };
            let report = profile_epub_file(&options.input, &profile_options)?;
            write_report(&report, options.format, &mut io::stdout().lock())
        }
        Command::Library => {
            let report = profile_library_file(&options.input, options.runs)?;
            write_library_report(&report, options.format, &mut io::stdout().lock()).map_err(|e| {
                io::Error::other(format!(
                    "Could not write the report for {} to stdout: {e}. Check the output destination.",
                    options.input.display(),
                ))
            })
        }
    };
    result.map_err(Into::into)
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
            write_medians(writer, &report.samples, &STAGES)?;
        }
        Format::Json => write_json(writer, report)?,
    }
    writer.flush()
}

fn write_library_report(
    report: &LibraryProfileReport,
    format: Format,
    writer: &mut impl Write,
) -> io::Result<()> {
    match format {
        Format::Human => {
            writeln!(
                writer,
                "EPUB {} ({} bytes), {} measured runs",
                report.sha256,
                report.input_bytes,
                report.samples.len()
            )?;
            write_medians(writer, &report.samples, &LIBRARY_STAGES)?;
        }
        Format::Json => write_json(writer, report)?,
    }
    writer.flush()
}

fn write_json(writer: &mut impl Write, report: &impl serde::Serialize) -> io::Result<()> {
    serde_json::to_writer(&mut *writer, report)?;
    writeln!(writer)
}

fn write_medians<T>(writer: &mut impl Write, samples: &[T], stages: &[Stage<T>]) -> io::Result<()> {
    for (name, time) in stages {
        let mut values: Vec<_> = samples.iter().map(time).collect();
        values.sort_unstable();
        let lower = values[(values.len() - 1) / 2];
        let upper = values[values.len() / 2];
        let median = lower + (upper - lower) / 2;
        writeln!(writer, "{name}: {median} ns (median)")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adr0012_i1_medians_round_down_without_overflow() {
        let mut output = Vec::new();
        write_medians(
            &mut output,
            &[u128::MAX, u128::MAX - 3],
            &[("reopen", |sample| *sample)],
        )
        .unwrap();
        assert_eq!(
            String::from_utf8(output).unwrap(),
            format!("reopen: {} ns (median)\n", u128::MAX - 2),
        );
    }
}
