use megillah::{DiagnosticLocation, ValidationOptions, ValidationReport, validate_epub};
use std::ffi::OsString;
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;

const HELP: &str = "Usage: megillah validate <EPUB> [OPTIONS]

Options:
  --format <human|text|json>  Report format [default: human]. text is an alias for human.
  --fail-on-warnings         Exit with status 1 when warnings are present
  --epubcheck <PATH>          Path to the EPUBCheck executable [default: epubcheck]
  -h, --help                 Show this help";

#[derive(Clone, Copy, Default)]
enum Format {
    #[default]
    Human,
    Json,
}

struct Options {
    input: PathBuf,
    validation: ValidationOptions,
    format: Format,
    fail_on_warnings: bool,
}

enum Action {
    Help,
    Validate(Options),
}

fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Action, &'static str> {
    let mut input = None;
    let mut executable = None;
    let mut format = None;
    let mut fail_on_warnings = false;
    let mut positional = false;
    while let Some(arg) = args.next() {
        match arg.to_str().filter(|_| !positional) {
            Some("-h" | "--help") => return Ok(Action::Help),
            Some("--") => positional = true,
            Some("--format") if format.is_none() => {
                format = Some(
                    match args.next().as_deref().and_then(|value| value.to_str()) {
                        Some("human" | "text") => Format::Human,
                        Some("json") => Format::Json,
                        _ => return Err("--format expects human, text, or json"),
                    },
                );
            }
            Some("--epubcheck") if executable.is_none() => {
                let path = args
                    .next()
                    .ok_or("--epubcheck expects an executable path")?;
                if path.is_empty() || path.as_encoded_bytes().starts_with(b"-") {
                    return Err("--epubcheck expects an executable path");
                }
                executable = Some(path.into());
            }
            Some("--fail-on-warnings") if !fail_on_warnings => fail_on_warnings = true,
            _ if !positional && arg.as_encoded_bytes().starts_with(b"-") => {
                return Err("unknown or repeated option");
            }
            _ if input.is_none() => input = Some(arg.into()),
            _ => return Err("expected exactly one EPUB path"),
        }
    }

    Ok(Action::Validate(Options {
        input: input.ok_or("an EPUB path is required")?,
        validation: ValidationOptions {
            epubcheck: executable,
        },
        format: format.unwrap_or_default(),
        fail_on_warnings,
    }))
}

pub(super) fn run(args: impl Iterator<Item = OsString>) -> ExitCode {
    let opts = match parse(args) {
        Ok(Action::Help) => {
            println!("{HELP}");
            return ExitCode::SUCCESS;
        }
        Ok(Action::Validate(opts)) => opts,
        Err(error) => {
            eprintln!("{error}\n\n{HELP}");
            return ExitCode::from(2);
        }
    };
    let report = match validate_epub(&opts.input, &opts.validation) {
        Ok(report) => report,
        Err(error) => {
            eprintln!("{}", terminal_text(&error.to_string()));
            return ExitCode::from(2);
        }
    };
    let output = write_report(&report, opts.format, &mut io::stdout().lock());
    if let Err(error) = output {
        eprintln!("Could not write the report: {error}");
        return ExitCode::from(2);
    }
    ExitCode::from(u8::from(!report.passes(opts.fail_on_warnings)))
}

fn write_report(
    report: &ValidationReport,
    format: Format,
    writer: &mut impl Write,
) -> io::Result<()> {
    match format {
        Format::Human => write_text(report, writer)?,
        Format::Json => {
            serde_json::to_writer(&mut *writer, report)?;
            writeln!(writer)?;
        }
    }
    writer.flush()
}

fn write_text(report: &ValidationReport, writer: &mut impl Write) -> io::Result<()> {
    for diagnostic in &report.diagnostics {
        if let Some(location) = diagnostic.locations.first() {
            write_location(writer, location)?;
        }
        let source = terminal_text(&diagnostic.source_code);
        let message = terminal_text(&diagnostic.message);
        let severity = diagnostic.severity.as_str();
        match diagnostic.code {
            Some(code) => writeln!(writer, "{severity}[{code}]: {message} (EPUBCheck {source})")?,
            None => writeln!(writer, "{severity}[EPUBCheck {source}]: {message}")?,
        }
        for location in diagnostic.locations.iter().skip(1) {
            write!(writer, "  Also at ")?;
            write_location(writer, location)?;
            writeln!(writer)?;
        }
        if diagnostic.additional_locations != 0 {
            writeln!(
                writer,
                "  Additional locations: {}",
                diagnostic.additional_locations
            )?;
        }
    }

    let counts = report.counts;
    writeln!(
        writer,
        "EPUBCheck {}: {} fatal, {} error, {} warning, {} usage",
        terminal_text(&report.checker_version),
        counts.fatal,
        counts.error,
        counts.warning,
        counts.usage
    )
}

fn write_location(writer: &mut impl Write, location: &DiagnosticLocation) -> io::Result<()> {
    let Some(path) = &location.path else {
        return Ok(());
    };
    write!(writer, "{}", terminal_text(path))?;
    if let Some(line) = location.line {
        write!(writer, ":{line}")?;
        if let Some(column) = location.column {
            write!(writer, ":{column}")?;
        }
    }
    write!(writer, ": ")
}

// Diagnostic text can contain characters taken from the input book.
fn terminal_text(text: &str) -> std::borrow::Cow<'_, str> {
    if !text.chars().any(char::is_control) {
        return text.into();
    }
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        if character.is_control() {
            escaped.extend(character.escape_default());
        } else {
            escaped.push(character);
        }
    }
    escaped.into()
}
