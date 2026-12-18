use megillah::{
    DiagnosticLocation, Store, StoreValidationReport, ValidationOptions, ValidationReport,
    validate_epub, validate_epub_for_stores,
};
use serde::Serialize;
use std::ffi::OsString;
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;

pub(super) const HELP: &str = "Usage: megillah validate <EPUB> [OPTIONS]

Options:
  --format <human|text|json>  Report format [default: human]. text is an alias for human.
  --fail-on-warnings         Fail on EPUBCheck warnings [default]
  --store <STORE>            Check kindle, apple-books, kobo, or google-play-books. Repeatable.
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
    stores: Vec<Store>,
}

enum Action {
    Help,
    Validate(Options),
}

#[derive(Serialize)]
#[serde(untagged)]
enum Report {
    Common(ValidationReport),
    Stores(StoreValidationReport),
}

impl Report {
    fn passes_strict(&self) -> bool {
        match self {
            Self::Common(report) => report.passes_strict(),
            Self::Stores(report) => report.passes_strict(),
        }
    }
}

fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Action, &'static str> {
    let mut input = None;
    let mut executable = None;
    let mut format = None;
    let mut fail_on_warnings = false;
    let mut stores = Vec::new();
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
            Some("--store") => {
                let store = args
                    .next()
                    .as_deref()
                    .and_then(|value| value.to_str())
                    .and_then(|value| value.parse::<Store>().ok())
                    .ok_or("--store expects kindle, apple-books, kobo, or google-play-books")?;
                if stores.contains(&store) {
                    return Err("each store must be specified only once");
                }
                stores.push(store);
            }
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
        stores,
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
    let result = if opts.stores.is_empty() {
        validate_epub(&opts.input, &opts.validation).map(Report::Common)
    } else {
        validate_epub_for_stores(&opts.input, &opts.validation, &opts.stores).map(Report::Stores)
    };
    let report = match result {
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
    ExitCode::from(u8::from(!report.passes_strict()))
}

fn write_report(report: &Report, format: Format, writer: &mut impl Write) -> io::Result<()> {
    match format {
        Format::Human => match report {
            Report::Common(report) => write_text(report, writer)?,
            Report::Stores(report) => write_store_text(report, writer)?,
        },
        Format::Json => {
            serde_json::to_writer(&mut *writer, report)?;
            writeln!(writer)?;
        }
    }
    writer.flush()
}

fn write_text(report: &ValidationReport, writer: &mut impl Write) -> io::Result<()> {
    for diagnostic in &report.diagnostics {
        if let Some(location) = diagnostic.locations.first().and_then(location_text) {
            write!(writer, "{location}: ")?;
        }
        let source = terminal_text(&diagnostic.source_code);
        let message = terminal_text(&diagnostic.message);
        let severity = diagnostic.severity.as_str();
        match diagnostic.code {
            Some(code) => writeln!(writer, "{severity}[{code}]: {message} (EPUBCheck {source})")?,
            None => writeln!(writer, "{severity}[EPUBCheck {source}]: {message}")?,
        }
        if let Some(remedy) = diagnostic.remedy {
            writeln!(writer, "  Suggested fix: {}", terminal_text(remedy))?;
        }
        for location in diagnostic
            .locations
            .iter()
            .skip(1)
            .filter_map(location_text)
        {
            writeln!(writer, "  Also at {location}")?;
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
        "EPUBCheck {}: {} error, {} warning, {} notice, {} info",
        terminal_text(&report.checker_version),
        counts.error,
        counts.warning,
        counts.notice,
        counts.info
    )
}

fn write_store_text(report: &StoreValidationReport, writer: &mut impl Write) -> io::Result<()> {
    write_text(&report.epubcheck, writer)?;
    writeln!(writer, "EPUB SHA-256: {}", report.sha256)?;
    for store in &report.stores {
        writeln!(
            writer,
            "{} (profile {}): {}",
            store.store.as_str(),
            store.profile_version,
            store.automatic_status.as_str()
        )?;
        if !store.checked_rules.is_empty() {
            writeln!(
                writer,
                "  Checked rules: {}",
                store.checked_rules.join(", ")
            )?;
        }
        for unchecked in &store.unchecked_rules {
            writeln!(
                writer,
                "  Not checked {}: {}",
                unchecked.rule,
                terminal_text(&unchecked.reason)
            )?;
        }
        for diagnostic in &store.diagnostics {
            if let Some(location) = location_text(&diagnostic.location) {
                write!(writer, "{location}: ")?;
            }
            writeln!(
                writer,
                "{}[{}]: {} ({})",
                diagnostic.severity.as_str(),
                diagnostic.code,
                terminal_text(&diagnostic.message),
                diagnostic.rule
            )?;
            writeln!(
                writer,
                "  Suggested fix: {}",
                terminal_text(&diagnostic.remedy)
            )?;
        }
        writeln!(
            writer,
            "  Preview: {} ({})",
            store.preview.instruction, store.preview.reference_url
        )?;
    }
    Ok(())
}

fn location_text(location: &DiagnosticLocation) -> Option<String> {
    use std::fmt::Write as _;

    let mut text = location.path.as_deref().map(terminal_text)?.into_owned();
    if let Some(line) = location.line {
        write!(text, ":{line}").unwrap();
        if let Some(column) = location.column {
            write!(text, ":{column}").unwrap();
        }
    }
    Some(text)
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
