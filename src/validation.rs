//! Validate an EPUB and check its readiness for supported stores.

mod catalog;
mod stores;
pub use stores::{
    AutomaticStatus, Store, StoreDiagnostic, StoreParseError, StorePreview, StoreReport,
    StoreValidationReport, UncheckedRule, validate_epub_for_stores,
};
#[cfg(test)]
mod tests;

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
    Error,
    Warning,
    Notice,
    Info,
}

impl DiagnosticSeverity {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warning => "warning",
            Self::Notice => "notice",
            Self::Info => "info",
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
    pub source_severity: String,
    pub source_message: String,
    pub severity: DiagnosticSeverity,
    pub message: String,
    pub remedy: Option<&'static str>,
    pub locations: Vec<DiagnosticLocation>,
    pub additional_locations: u64,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
pub struct ValidationCounts {
    pub error: u64,
    pub warning: u64,
    pub notice: u64,
    pub info: u64,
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
        self.counts.error == 0 && (!fail_on_warnings || self.counts.warning == 0)
    }

    /// Whether validation found no errors or warnings that block publication.
    pub const fn passes_strict(&self) -> bool {
        self.passes(true)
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
    #[serde(rename = "nUsage")]
    _n_usage: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CheckerDiagnostic {
    #[serde(rename = "ID")]
    id: String,
    severity: CheckerSeverity,
    message: String,
    locations: Vec<CheckerLocation>,
    additional_locations: u64,
}

#[derive(Deserialize)]
struct CheckerLocation {
    path: Option<String>,
    line: Option<i64>,
    column: Option<i64>,
    context: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CheckerLevel {
    Fatal,
    Error,
    Warning,
    Usage,
    Info,
    Suppressed,
}

impl CheckerLevel {
    fn public_severity(self) -> Option<DiagnosticSeverity> {
        match self {
            Self::Fatal | Self::Error => Some(DiagnosticSeverity::Error),
            Self::Warning => Some(DiagnosticSeverity::Warning),
            Self::Usage => Some(DiagnosticSeverity::Notice),
            Self::Info => Some(DiagnosticSeverity::Info),
            Self::Suppressed => None,
        }
    }
}

#[derive(Deserialize)]
#[serde(try_from = "String")]
struct CheckerSeverity {
    raw: String,
    level: CheckerLevel,
}

impl TryFrom<String> for CheckerSeverity {
    type Error = String;

    fn try_from(raw: String) -> Result<Self, Self::Error> {
        let level = match raw.to_ascii_uppercase().as_str() {
            "FATAL" => CheckerLevel::Fatal,
            "ERROR" => CheckerLevel::Error,
            "WARNING" => CheckerLevel::Warning,
            "USAGE" => CheckerLevel::Usage,
            "INFO" => CheckerLevel::Info,
            "SUPPRESSED" => CheckerLevel::Suppressed,
            _ => return Err(format!("unknown EPUBCheck severity: {raw:?}")),
        };
        Ok(Self { raw, level })
    }
}

impl CheckerLocation {
    fn normalize(self, checker_input: &Path, original_input: &Path) -> DiagnosticLocation {
        fn known_position(value: Option<i64>) -> Option<u64> {
            value.and_then(|value| u64::try_from(value).ok())
        }

        DiagnosticLocation {
            path: self
                .path
                .map(|path| report_path(path, checker_input, original_input)),
            line: known_position(self.line),
            column: known_position(self.column),
        }
    }
}

fn file_label(path: &Path) -> std::borrow::Cow<'_, str> {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
}

fn report_path(path: String, checker_input: &Path, original_input: &Path) -> String {
    if path.starts_with("https://") || path.starts_with("http://") {
        return path;
    }
    // EPUBCheck reports archive and filesystem paths as URI paths.
    let decoded =
        crate::archive::decode_percent(&path).unwrap_or(std::borrow::Cow::Borrowed(&path));
    let filesystem_path = Path::new(decoded.strip_prefix("file:").unwrap_or(&decoded));

    if let Ok(relative) = filesystem_path.strip_prefix(checker_input) {
        return if relative.as_os_str().is_empty() {
            file_label(original_input).into_owned()
        } else {
            relative.to_string_lossy().into_owned()
        };
    }
    // A checker may return an absolute location under the private snapshot directory.
    if checker_input != original_input
        && let Some(directory) = checker_input.parent()
        && let Ok(relative) = filesystem_path.strip_prefix(directory)
        && !relative.as_os_str().is_empty()
    {
        return relative.to_string_lossy().into_owned();
    }
    decoded.into_owned()
}

fn checker_context(context: &str) -> &str {
    let context = context.trim();
    let Some((host, path)) = context
        .strip_prefix("https://")
        .and_then(|uri| uri.split_once('/'))
    else {
        return context;
    };
    let Some(token) = host.strip_suffix(".epubcheck.w3c.org") else {
        return context;
    };
    let is_uuid = token.len() == 36
        && token.bytes().enumerate().all(|(index, byte)| {
            if matches!(index, 8 | 13 | 18 | 23) {
                byte == b'-'
            } else {
                byte.is_ascii_hexdigit()
            }
        });
    if is_uuid { path } else { context }
}

fn report_text(message: &str, checker_input: &Path, original_input: &Path) -> String {
    if checker_input != original_input {
        return message.replace(
            &*checker_input.to_string_lossy(),
            &file_label(original_input),
        );
    }
    message.to_owned()
}

/// Validate a local, packaged EPUB with an installed EPUBCheck.
pub fn validate_epub(
    input: &Path,
    options: &ValidationOptions,
) -> Result<ValidationReport, ValidationError> {
    let path = resolve_input(input)?;
    run_epubcheck(&path, &path, options)
}

fn run_epubcheck(
    checker_input: &Path,
    original_input: &Path,
    options: &ValidationOptions,
) -> Result<ValidationReport, ValidationError> {
    let executable = options
        .epubcheck
        .as_deref()
        .map(std::path::absolute)
        .transpose()
        .map_err(|error| ValidationError::new(CHECKER_START, error))?;
    let executable = executable.as_deref().unwrap_or(Path::new("epubcheck"));
    let output = Command::new(executable)
        .args(["--failonwarnings", "--usage", "--json", "-"])
        .arg(checker_input)
        .output()
        .map_err(|error| {
            let code = match error.kind() {
                io::ErrorKind::NotFound => CHECKER_MISSING,
                _ => CHECKER_START,
            };
            ValidationError::new(code, format_args!("{}: {error}", executable.display()))
        })?;
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stderr = report_text(&stderr, checker_input, original_input);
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
    let report = parse_report(&output.stdout)?;
    verify_status(&report, status)?;
    Ok(normalize(report, checker_input, original_input))
}

fn verify_status(report: &CheckerReport, status: i32) -> Result<(), ValidationError> {
    let checker = &report.checker;
    for (level, name, count) in [
        (CheckerLevel::Fatal, "fatal", checker.n_fatal),
        (CheckerLevel::Error, "error", checker.n_error),
        (CheckerLevel::Warning, "warning", checker.n_warning),
    ] {
        let has_diagnostic = report
            .messages
            .iter()
            .any(|message| message.severity.level == level);
        if has_diagnostic != (count != 0) {
            let availability = if has_diagnostic {
                "contains"
            } else {
                "does not contain"
            };
            return Err(ValidationError::new(
                REPORT_COUNTS,
                format_args!(
                    "EPUBCheck reported {count} {name} diagnostics but the report {availability} a {name} diagnostic"
                ),
            ));
        }
    }
    let passes = checker.n_fatal == 0 && checker.n_error == 0 && checker.n_warning == 0;
    if (status == 0) != passes {
        return Err(ValidationError::new(
            REPORT_STATUS,
            format_args!(
                "EPUBCheck exited with {status} and reported {} fatal, {} error, and {} warning diagnostics",
                checker.n_fatal, checker.n_error, checker.n_warning
            ),
        ));
    }
    Ok(())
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

fn normalize(
    report: CheckerReport,
    checker_input: &Path,
    original_input: &Path,
) -> ValidationReport {
    let CheckerReport { checker, messages } = report;
    let mut counts = ValidationCounts::default();
    let mut diagnostics: Vec<Diagnostic> = messages
        .into_iter()
        .filter_map(|item| {
            let severity = item.severity.level.public_severity()?;
            let count = match severity {
                DiagnosticSeverity::Error => &mut counts.error,
                DiagnosticSeverity::Warning => &mut counts.warning,
                DiagnosticSeverity::Notice => &mut counts.notice,
                DiagnosticSeverity::Info => &mut counts.info,
            };
            *count += 1;
            let code = from_source(&checker.checker_version, &item.id);
            let context = item.locations
                .first()
                .and_then(|location| location.context.as_deref())
                .map(checker_context)
                .filter(|context| !context.is_empty())
                .map(|context| report_text(context, checker_input, original_input));
            let locations: Vec<_> = item
.locations
                .into_iter()
                .map(|location| location.normalize(checker_input, original_input))
                .collect();
            let mut message = report_text(&item.message, checker_input, original_input);
            let remedy = match severity {
                DiagnosticSeverity::Error | DiagnosticSeverity::Warning => {
                    let file_name = file_label(original_input);
                    let target = locations
                        .first()
                        .and_then(|location| location.path.as_deref())
                        .unwrap_or(&file_name);
                    if !message.contains(target) {
                        use std::fmt::Write;
                        let _ = write!(message, " (target: {target})");
                    }
                    if let Some(context) = context
                        && !message.contains(&context)
                    {
                        use std::fmt::Write;
                        let _ = write!(message, " (context: {context})");
                    }
                    Some(code.map_or(

                        "Inspect the reported target and compare the diagnostic ID with the EPUBCheck documentation",
                        DiagnosticCode::remedy,
                    ))
                }
                DiagnosticSeverity::Notice | DiagnosticSeverity::Info => None,
            };
            Some(Diagnostic {
                code,
                source_code: item.id,
                source_severity: item.severity.raw,
                source_message: item.message,
                severity,
                message,
                remedy,
                locations,
                additional_locations: item.additional_locations,
            })
        })
        .collect();
    diagnostics.sort_by(compare_diagnostics);
    ValidationReport {
        schema_version: 2,
        checker_version: checker.checker_version,
        counts,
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
