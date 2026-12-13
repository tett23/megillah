//! Run an installed EPUBCheck without starting the desktop application.

mod catalog;

use serde::{Deserialize, Serialize, Serializer};
use std::cmp::Ordering;
use std::fmt;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use catalog::*;

#[derive(Clone, Debug, Default)]
pub struct ValidationOptions {
    /// Explicit executable path. The default searches PATH for epubcheck.
    pub epubcheck: Option<PathBuf>,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct DiagnosticCode {
    code: &'static str,
    remedy: &'static str,
}

impl DiagnosticCode {
    pub const fn as_str(self) -> &'static str {
        self.code
    }

    pub const fn remedy(self) -> &'static str {
        self.remedy
    }
}

impl fmt::Display for DiagnosticCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl Serialize for DiagnosticCode {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum DiagnosticSeverity {
    #[serde(alias = "FATAL")]
    Fatal,
    #[serde(alias = "ERROR")]
    Error,
    #[serde(alias = "WARNING")]
    Warning,
    #[serde(alias = "USAGE")]
    Usage,
    #[serde(alias = "INFO")]
    Info,
    #[serde(alias = "SUPPRESSED")]
    Suppressed,
}

impl DiagnosticSeverity {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Fatal => "fatal",
            Self::Error => "error",
            Self::Warning => "warning",
            Self::Usage => "usage",
            Self::Info => "info",
            Self::Suppressed => "suppressed",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct DiagnosticLocation {
    pub path: Option<String>,
    pub line: Option<u64>,
    pub column: Option<u64>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Diagnostic {
    pub code: Option<DiagnosticCode>,
    pub source_code: String,
    pub severity: DiagnosticSeverity,
    pub message: String,
    pub locations: Vec<DiagnosticLocation>,
    pub additional_locations: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct ValidationCounts {
    pub fatal: u64,
    pub error: u64,
    pub warning: u64,
    pub usage: u64,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ValidationReport {
    pub schema_version: u32,
    pub checker_version: String,
    pub counts: ValidationCounts,
    pub diagnostics: Vec<Diagnostic>,
}

impl ValidationReport {
    /// A completed check can still fail because of errors or, optionally, warnings.
    pub const fn passes(&self, fail_on_warnings: bool) -> bool {
        self.counts.fatal == 0
            && self.counts.error == 0
            && (!fail_on_warnings || self.counts.warning == 0)
    }
}

#[derive(Debug)]
pub struct ValidationError {
    code: DiagnosticCode,
    detail: String,
}

impl ValidationError {
    fn new(code: DiagnosticCode, detail: impl fmt::Display) -> Self {
        Self {
            code,
            detail: detail.to_string(),
        }
    }

    pub const fn code(&self) -> DiagnosticCode {
        self.code
    }
}

impl fmt::Display for ValidationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "error[{}]: {}. {}",
            self.code,
            self.detail,
            self.code.remedy()
        )
    }
}

impl std::error::Error for ValidationError {}

#[derive(Deserialize)]
struct CheckerReport {
    checker: CheckerSummary,
    messages: Vec<CheckerDiagnostic>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CheckerSummary {
    checker_version: String,
    n_fatal: u64,
    n_error: u64,
    n_warning: u64,
    n_usage: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CheckerDiagnostic {
    #[serde(rename = "ID")]
    id: String,
    severity: DiagnosticSeverity,
    message: String,
    locations: Vec<CheckerLocation>,
    additional_locations: u64,
}

#[derive(Deserialize)]
struct CheckerLocation {
    path: Option<String>,
    line: Option<i64>,
    column: Option<i64>,
}

impl From<CheckerLocation> for DiagnosticLocation {
    fn from(location: CheckerLocation) -> Self {
        fn known_position(value: Option<i64>) -> Option<u64> {
            value.and_then(|value| u64::try_from(value).ok())
        }

        Self {
            path: location.path,
            line: known_position(location.line),
            column: known_position(location.column),
        }
    }
}

/// Validate a local, packaged EPUB with an installed EPUBCheck.
pub fn validate_epub(
    input: &Path,
    options: &ValidationOptions,
) -> Result<ValidationReport, ValidationError> {
    let path = resolve_input(input)?;
    let executable = options
        .epubcheck
        .as_deref()
        .map(std::path::absolute)
        .transpose()
        .map_err(|error| ValidationError::new(CHECKER_START, error))?;
    let executable = executable.as_deref().unwrap_or(Path::new("epubcheck"));
    let output = Command::new(executable)
        .args(["--json", "-"])
        .arg(path)
        .output()
        .map_err(|error| {
            let code = match error.kind() {
                io::ErrorKind::NotFound => CHECKER_MISSING,
                _ => CHECKER_START,
            };
            ValidationError::new(code, format_args!("{}: {error}", executable.display()))
        })?;
    let stderr = String::from_utf8_lossy(&output.stderr);
    let status = match output.status.code() {
        Some(status @ (0 | 1)) => status,
        Some(status) => {
            return Err(ValidationError::new(
                CHECKER_STATUS,
                format_args!("EPUBCheck exited with {status}: {}", stderr.trim()),
            ));
        }
        None => {
            return Err(ValidationError::new(
                CHECKER_SIGNAL,
                format_args!("EPUBCheck ended without an exit code: {}", stderr.trim()),
            ));
        }
    };

    if output.stdout.iter().all(u8::is_ascii_whitespace) {
        return Err(ValidationError::new(
            REPORT_EMPTY,
            format_args!("EPUBCheck produced an empty report: {}", stderr.trim()),
        ));
    }
    let report = normalize(parse_report(&output.stdout)?);
    if (status == 0) != report.passes(false) {
        return Err(ValidationError::new(
            REPORT_STATUS,
            format_args!(
                "EPUBCheck exited with {status} and reported {} fatal and {} error diagnostics",
                report.counts.fatal, report.counts.error
            ),
        ));
    }
    Ok(report)
}

fn parse_report(bytes: &[u8]) -> Result<CheckerReport, ValidationError> {
    match serde_json::from_slice::<CheckerReport>(bytes) {
        Ok(report) => Ok(report),
        Err(error) if error.is_data() => {
            // A shape error can occur before an invalid part of the JSON is reached.
            serde_json::from_slice::<serde::de::IgnoredAny>(bytes)
                .map_err(|syntax| ValidationError::new(REPORT_SYNTAX, syntax))?;
            Err(ValidationError::new(REPORT_SHAPE, error))
        }
        Err(error) => Err(ValidationError::new(REPORT_SYNTAX, error)),
    }
}

fn resolve_input(input: &Path) -> Result<PathBuf, ValidationError> {
    let path = input.canonicalize().map_err(|error| {
        let code = match error.kind() {
            io::ErrorKind::NotFound => INPUT_MISSING,
            _ => INPUT_PATH,
        };
        ValidationError::new(code, format_args!("{}: {error}", input.display()))
    })?;

    let metadata = fs::metadata(&path).map_err(|error| {
        ValidationError::new(INPUT_READ, format_args!("{}: {error}", path.display()))
    })?;
    if !metadata.is_file() {
        return Err(ValidationError::new(
            INPUT_NOT_FILE,
            format_args!("{} is not a regular file", path.display()),
        ));
    }
    File::open(&path).map_err(|error| {
        ValidationError::new(INPUT_READ, format_args!("{}: {error}", path.display()))
    })?;
    Ok(path)
}

fn normalize(report: CheckerReport) -> ValidationReport {
    let CheckerReport { checker, messages } = report;
    let mut diagnostics: Vec<Diagnostic> = messages
        .into_iter()
        .map(|message| Diagnostic {
            code: from_source(&checker.checker_version, &message.id),
            source_code: message.id,
            severity: message.severity,
            message: message.message,
            locations: message.locations.into_iter().map(Into::into).collect(),
            additional_locations: message.additional_locations,
        })
        .collect();
    diagnostics.sort_by(compare_diagnostics);
    ValidationReport {
        schema_version: 1,
        checker_version: checker.checker_version,
        counts: ValidationCounts {
            fatal: checker.n_fatal,
            error: checker.n_error,
            warning: checker.n_warning,
            usage: checker.n_usage,
        },
        diagnostics,
    }
}

fn compare_diagnostics(left: &Diagnostic, right: &Diagnostic) -> Ordering {
    // Option normally sorts None first. Reverse just the presence key to put unknowns last.
    fn known_first<T: Ord>(left: Option<T>, right: Option<T>) -> Ordering {
        left.is_none()
            .cmp(&right.is_none())
            .then_with(|| left.cmp(&right))
    }

    let a = left.locations.first();
    let b = right.locations.first();
    known_first(
        a.and_then(|location| location.path.as_deref()),
        b.and_then(|location| location.path.as_deref()),
    )
    .then_with(|| {
        known_first(
            a.and_then(|location| location.line),
            b.and_then(|location| location.line),
        )
    })
    .then_with(|| {
        known_first(
            a.and_then(|location| location.column),
            b.and_then(|location| location.column),
        )
    })
    .then_with(|| known_first(left.code, right.code))
    .then_with(|| left.source_code.cmp(&right.source_code))
}
