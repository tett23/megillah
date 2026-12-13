//! Preflight rules for store submission.

mod images;
mod publication;

#[cfg(test)]
mod tests;

use std::fmt;
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::Path;
use std::str::FromStr;

use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::{Limits, archive::read_archive};
use publication::{Availability, Package, inspect_packages};

use super::catalog::{
    APPLE_PIXELS_CODE, CREATE_SNAPSHOT, EPUB3_REQUIRED, GOOGLE_COVER_CODE, GOOGLE_MATHML_CODE,
    GOOGLE_SCRIPTED_CODE, INPUT_TOO_LARGE, INSPECT_PUBLICATION, KINDLE_LAYOUT, KINDLE_MATHML_CODE,
    KOBO_SIZE_CODE, READ_INPUT_FOR_SNAPSHOT, READ_SNAPSHOT, SELECT_STORES, SNAPSHOT_CHANGED,
};
use super::{
    DiagnosticCode, DiagnosticLocation, DiagnosticSeverity, ValidationError, ValidationOptions,
    ValidationReport, resolve_input, run_epubcheck,
};

macro_rules! preview_instruction {
    ($action:literal) => {
        concat!(
            $action,
            " Check the body text, table of contents, notes, cover, and any vertical text, ruby, equations, or illustrations."
        )
    };
}

const KOBO_MAX_BYTES: u64 = 100_000_000;
const APPLE_MAX_PIXELS: u64 = 5_600_000;

const KINDLE_MATHML: &str = "kindle.mathml-element";
const APPLE_PIXELS: &str = "apple-books.image-pixels";
const KOBO_SIZE: &str = "kobo.file-size";
const GOOGLE_COVER: &str = "google-play-books.cover-image";
const GOOGLE_MATHML: &str = "google-play-books.mathml";
const GOOGLE_SCRIPTED: &str = "google-play-books.scripted";

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Store {
    Kindle,
    AppleBooks,
    Kobo,
    GooglePlayBooks,
}

impl Store {
    const ALL: [Self; 4] = [
        Self::Kindle,
        Self::AppleBooks,
        Self::Kobo,
        Self::GooglePlayBooks,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Kindle => "kindle",
            Self::AppleBooks => "apple-books",
            Self::Kobo => "kobo",
            Self::GooglePlayBooks => "google-play-books",
        }
    }

    const fn rules(self) -> &'static [&'static str] {
        match self {
            Self::Kindle => &[KINDLE_MATHML],
            Self::AppleBooks => &[APPLE_PIXELS],
            Self::Kobo => &[KOBO_SIZE],
            Self::GooglePlayBooks => &[GOOGLE_COVER, GOOGLE_MATHML, GOOGLE_SCRIPTED],
        }
    }

    const fn preview(self) -> StorePreview {
        let (instruction, reference_url) = match self {
            Self::Kindle => (
                preview_instruction!("Preview the converted book in Kindle Previewer."),
                "https://kdp.amazon.com/en_US/help/topic/G200634390/",
            ),
            Self::AppleBooks => (
                preview_instruction!("Run the latest EPUBCheck and open the book in Apple Books."),
                "https://authors.apple.com/support/4574-publish-book-from-web",
            ),
            Self::Kobo => (
                preview_instruction!(
                    "Download the converted EPUB from Kobo Writing Life and preview it in a Kobo reader."
                ),
                "https://kobowritinglife.zendesk.com/hc/en-us/articles/360058976112-Validating-and-Testing-Your-eBooks",
            ),
            Self::GooglePlayBooks => (
                preview_instruction!(
                    "Check the upload in Partner Center and preview the book in a Google Play Books reader."
                ),
                "https://support.google.com/books/partner/answer/3316879?hl=en-GB",
            ),
        };
        StorePreview {
            instruction,
            reference_url,
        }
    }
}

impl fmt::Display for Store {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StoreParseError;

impl fmt::Display for StoreParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("choose kindle, apple-books, kobo, or google-play-books")
    }
}

impl std::error::Error for StoreParseError {}

impl FromStr for Store {
    type Err = StoreParseError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|store| store.as_str() == value)
            .ok_or(StoreParseError)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AutomaticStatus {
    Passed,
    Failed,
    Incomplete,
    NotRun,
}

impl AutomaticStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Passed => "passed",
            Self::Failed => "failed",
            Self::Incomplete => "incomplete",
            Self::NotRun => "not_run",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct StorePreview {
    pub instruction: &'static str,
    pub reference_url: &'static str,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct UncheckedRule {
    pub rule: &'static str,
    pub reason: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct StoreDiagnostic {
    pub rule: &'static str,
    pub code: DiagnosticCode,
    pub severity: DiagnosticSeverity,
    pub message: String,
    pub remedy: String,
    pub location: DiagnosticLocation,
}

impl StoreDiagnostic {
    fn new(
        rule: &'static str,
        code: DiagnosticCode,
        severity: DiagnosticSeverity,
        message: String,
        location: DiagnosticLocation,
    ) -> Self {
        Self {
            rule,
            code,
            severity,
            message,
            remedy: code.remedy().to_owned(),
            location,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct StoreReport {
    pub store: Store,
    pub profile_version: u32,
    pub automatic_status: AutomaticStatus,
    pub checked_rules: Vec<&'static str>,
    pub unchecked_rules: Vec<UncheckedRule>,
    pub diagnostics: Vec<StoreDiagnostic>,
    pub preview: StorePreview,
}

impl StoreReport {
    fn new(store: Store) -> Self {
        Self {
            store,
            profile_version: 1,
            automatic_status: AutomaticStatus::NotRun,
            checked_rules: Vec::new(),
            unchecked_rules: Vec::new(),
            diagnostics: Vec::new(),
            preview: store.preview(),
        }
    }

    fn record(&mut self, rule: &'static str, mut result: Outcome) {
        if result.blocked.is_empty() {
            self.checked_rules.push(rule);
        } else {
            result.blocked.sort_unstable();
            result.blocked.dedup();
            self.unchecked_rules.push(UncheckedRule {
                rule,
                reason: result.blocked.join("; "),
            });
        }
        self.diagnostics.append(&mut result.diagnostics);
        self.automatic_status = if !self.diagnostics.is_empty() {
            AutomaticStatus::Failed
        } else if self.unchecked_rules.is_empty() {
            AutomaticStatus::Passed
        } else if self.checked_rules.is_empty() {
            AutomaticStatus::NotRun
        } else {
            AutomaticStatus::Incomplete
        };
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct StoreValidationReport {
    pub schema_version: u32,
    pub sha256: String,
    pub epubcheck: ValidationReport,
    pub stores: Vec<StoreReport>,
}

impl StoreValidationReport {
    pub fn passes_strict(&self) -> bool {
        self.epubcheck.passes_strict()
            && self
                .stores
                .iter()
                .all(|report| report.automatic_status == AutomaticStatus::Passed)
    }
}

/// Run EPUBCheck and local store rules against a private snapshot of an EPUB 3 file.
pub fn validate_epub_for_stores(
    input: &Path,
    options: &ValidationOptions,
    stores: &[Store],
) -> Result<StoreValidationReport, ValidationError> {
    validate_selection(stores)?;
    let source = resolve_input(input)?;
    let file_name = input
        .file_name()
        .or_else(|| source.file_name())
        .ok_or_else(|| {
            ValidationError::new(
                READ_INPUT_FOR_SNAPSHOT,
                format_args!("EPUB file name is missing: {}", input.display()),
            )
        })?;
    let mut temp = tempfile::Builder::new();
    temp.prefix("megillah-validation-");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        temp.permissions(std::fs::Permissions::from_mode(0o700));
    }
    let directory = temp
        .tempdir()
        .map_err(|error| ValidationError::new(CREATE_SNAPSHOT, error))?;
    // Some platforms report the canonical temporary pathname in external diagnostics.
    let snapshot = directory
        .path()
        .canonicalize()
        .map_err(|error| ValidationError::new(CREATE_SNAPSHOT, error))?
        .join(file_name);
    let limits = Limits::default();
    let (digest, size) = copy_snapshot(&source, &snapshot, limits.input_bytes)?;
    let epubcheck = run_epubcheck(&snapshot, input, options)?;
    let input_bytes = read_snapshot(&snapshot, input, limits.input_bytes, size, &digest)?;

    let publications = match read_archive(&input_bytes, limits) {
        Ok(items) => {
            drop(input_bytes);
            inspect_packages(items, &epubcheck)?
        }
        Err(error) => {
            Availability::Blocked(publication::archive_failure(error, &epubcheck, input)?)
        }
    };
    let reports = stores
        .iter()
        .copied()
        .map(|store| inspect_store(store, &publications, size, input, &epubcheck))
        .collect::<Result<_, _>>()?;
    Ok(StoreValidationReport {
        schema_version: 2,
        sha256: format!("{digest:x}"),
        epubcheck,
        stores: reports,
    })
}

fn validate_selection(stores: &[Store]) -> Result<(), ValidationError> {
    if stores.is_empty() {
        return Err(ValidationError::new(SELECT_STORES, "no store was selected"));
    }
    for (index, store) in stores.iter().enumerate() {
        if stores[..index].contains(store) {
            return Err(ValidationError::new(
                SELECT_STORES,
                format_args!("store {store} was selected more than once"),
            ));
        }
    }
    Ok(())
}

fn copy_snapshot(
    source: &Path,
    snapshot: &Path,
    limit: usize,
) -> Result<(impl fmt::LowerHex + AsRef<[u8]>, u64), ValidationError> {
    let read_error = |error| {
        ValidationError::new(
            READ_INPUT_FOR_SNAPSHOT,
            format_args!("{}: {error}", source.display()),
        )
    };
    let reader = File::open(source).map_err(read_error)?;
    if !reader.metadata().map_err(read_error)?.is_file() {
        return Err(ValidationError::new(
            READ_INPUT_FOR_SNAPSHOT,
            format_args!("{} is not a regular file", source.display()),
        ));
    }
    let mut bounded = reader.take(limit as u64 + 1);
    let mut writer = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(snapshot)
        .map_err(|error| ValidationError::new(CREATE_SNAPSHOT, error))?;
    let mut digest = Sha256::new();
    let mut size = 0;
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = bounded.read(&mut buffer).map_err(read_error)?;
        if read == 0 {
            break;
        }
        size += read as u64;
        if size > limit as u64 {
            return Err(ValidationError::new(
                INPUT_TOO_LARGE,
                format_args!("{} exceeds {limit} compressed bytes", source.display()),
            ));
        }
        writer
            .write_all(&buffer[..read])
            .map_err(|error| ValidationError::new(CREATE_SNAPSHOT, error))?;
        digest.update(&buffer[..read]);
    }
    writer
        .flush()
        .map_err(|error| ValidationError::new(CREATE_SNAPSHOT, error))?;
    Ok((digest.finalize(), size))
}

fn read_snapshot(
    snapshot: &Path,
    input: &Path,
    limit: usize,
    expected_size: u64,
    digest: &impl AsRef<[u8]>,
) -> Result<Vec<u8>, ValidationError> {
    let read_error =
        |error| ValidationError::new(READ_SNAPSHOT, format_args!("{}: {error}", input.display()));
    let mut bytes = Vec::new();
    File::open(snapshot)
        .map_err(read_error)?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(read_error)?;
    if bytes.len() as u64 != expected_size || Sha256::digest(&bytes).as_slice() != digest.as_ref() {
        return Err(ValidationError::new(
            SNAPSHOT_CHANGED,
            format_args!("validation snapshot of {} changed", input.display()),
        ));
    }
    Ok(bytes)
}

#[derive(Default)]
struct Outcome {
    diagnostics: Vec<StoreDiagnostic>,
    blocked: Vec<String>,
}

fn inspect_store(
    store: Store,
    publications: &Availability<publication::Publication>,
    size: u64,
    input: &Path,
    epubcheck: &ValidationReport,
) -> Result<StoreReport, ValidationError> {
    let mut report = StoreReport::new(store);
    for &rule in store.rules() {
        let mut result = Outcome::default();
        if rule == KOBO_SIZE {
            result.diagnostics.extend(kobo_size(size, input));
        } else {
            match publications {
                Availability::Blocked(reason) => result.blocked.push(reason.clone()),
                Availability::Ready(publication) => {
                    for package in &publication.packages {
                        match package {
                            Availability::Blocked(reason) => result.blocked.push(reason.clone()),
                            Availability::Ready(package) => {
                                examine_rule(
                                    rule,
                                    package,
                                    &publication.items,
                                    epubcheck,
                                    &mut result,
                                )?;
                            }
                        }
                    }
                }
            }
        }
        report.record(rule, result);
    }
    Ok(report)
}

fn examine_rule(
    rule: &'static str,
    package: &Package,
    items: &publication::Items,
    epubcheck: &ValidationReport,
    result: &mut Outcome,
) -> Result<(), ValidationError> {
    match rule {
        APPLE_PIXELS => images::check_apple_images(package, items, epubcheck, result),
        KINDLE_MATHML => publication::check_kindle(package, items, epubcheck, result),
        GOOGLE_COVER => publication::check_cover(package, items, epubcheck, result),
        GOOGLE_MATHML | GOOGLE_SCRIPTED => {
            publication::check_google_property(rule, package, result);
            Ok(())
        }
        _ => unreachable!("store rule {rule}"),
    }
}

fn kobo_size(size: u64, input: &Path) -> Option<StoreDiagnostic> {
    (size > KOBO_MAX_BYTES).then(|| {
        StoreDiagnostic::new(
            KOBO_SIZE,
            KOBO_SIZE_CODE,
            DiagnosticSeverity::Error,
            format!(
                "{} is {size} bytes, above Kobo's EPUB limit of {KOBO_MAX_BYTES} bytes",
                input.display()
            ),
            file_location(&input.to_string_lossy()),
        )
    })
}

fn file_location(path: &str) -> DiagnosticLocation {
    DiagnosticLocation {
        path: Some(path.to_owned()),
        line: None,
        column: None,
    }
}
