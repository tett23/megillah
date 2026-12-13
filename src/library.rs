//! A local EPUB bookshelf with a storage root supplied by its host.

use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::time::{SystemTime, UNIX_EPOCH};

use icu_casemap::CaseMapper;
use icu_normalizer::ComposingNormalizer;
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::profile::measure;
use crate::{Book, DiagnosticSeverity, Error, Limits, Position, Reader, Resume};

const SCHEMA_VERSION: u8 = 1;
const BOOK_FILE: &str = "book.epub";
const ENTRY_FILE: &str = "entry.json";
const READING_FILE: &str = "reading.json";
const STORAGE_REMEDY: &str = "Check the library folder permissions and available storage.";
const SOURCE_REMEDY: &str =
    "Check that the original EPUB is a readable local file within the size limit.";
const EPUB_REMEDY: &str = "Open a repaired copy of the EPUB or check it with megillah validate.";
const ENTRY_REMEDY: &str = "Remove the damaged library entry and add the original EPUB again.";
const POSITION_REMEDY: &str = "Resume from the beginning and save a new reading position.";

/// The lower-case SHA-256 of one complete EPUB file.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct BookId(String);

impl AsRef<str> for BookId {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for BookId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for BookId {
    type Err = InvalidBookId;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        value.to_owned().try_into()
    }
}

impl TryFrom<String> for BookId {
    type Error = InvalidBookId;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        if value.len() == 64
            && value
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
        {
            Ok(Self(value))
        } else {
            Err(InvalidBookId)
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InvalidBookId;

impl fmt::Display for InvalidBookId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("expected a 64-character lower-case hexadecimal SHA-256")
    }
}

impl std::error::Error for InvalidBookId {}

/// A problem in a source EPUB or an item in the local bookshelf.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LibraryError {
    pub severity: DiagnosticSeverity,
    pub path: PathBuf,
    /// A resource within an EPUB, when known.
    pub item: Option<String>,
    pub line: Option<usize>,
    pub column: Option<usize>,
    pub cause: String,
    pub suggestion: &'static str,
}

impl LibraryError {
    fn new(path: &Path, cause: impl fmt::Display, suggestion: &'static str) -> Self {
        Self {
            severity: DiagnosticSeverity::Error,
            path: path.to_owned(),
            item: None,
            line: None,
            column: None,
            cause: cause.to_string(),
            suggestion,
        }
    }

    fn epub(path: &Path, error: Error, suggestion: &'static str) -> Self {
        Self {
            item: error.item,
            ..Self::new(path, error.message, suggestion)
        }
    }

    fn warning(mut self) -> Self {
        self.severity = DiagnosticSeverity::Warning;
        self
    }
}

impl fmt::Display for LibraryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.severity.as_str(), self.path.display())?;
        if let Some(item) = &self.item {
            write!(f, " ({item})")?;
        }
        if let Some(line) = self.line {
            write!(f, ":{line}")?;
            if let Some(column) = self.column {
                write!(f, ":{column}")?;
            }
        }
        write!(f, ": {}. {}", self.cause, self.suggestion)
    }
}

impl std::error::Error for LibraryError {}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct LibraryEntry {
    schema_version: u8,
    #[serde(rename = "sha256")]
    pub id: BookId,
    pub title: String,
    pub creators: Vec<String>,
    pub original_file_name: String,
    /// Milliseconds since the UNIX epoch.
    pub imported_at: u64,
    /// Milliseconds since the UNIX epoch, if the book was opened.
    #[serde(skip)]
    pub last_opened_at: Option<u64>,
}

impl LibraryEntry {
    /// Tests a title or creator for a Unicode-normalized, case-insensitive substring.
    pub fn matches(&self, query: &str) -> bool {
        let query = search_key(query);
        query.is_empty()
            || std::iter::once(&self.title)
                .chain(&self.creators)
                .any(|text| search_key(text).contains(&query))
    }
}

#[derive(Debug, Default)]
pub struct LibraryListing {
    pub entries: Vec<LibraryEntry>,
    pub diagnostics: Vec<LibraryError>,
}

#[derive(Debug)]
pub enum ImportOutcome {
    Added { path: PathBuf, id: BookId },
    Duplicate { path: PathBuf, id: BookId },
    Failed { path: PathBuf, error: LibraryError },
}

pub struct OpenedLibraryBook {
    pub reader: Reader,
    pub resume: Option<Resume>,
    pub diagnostic: Option<LibraryError>,
}

#[derive(Deserialize, Serialize)]
struct ReadingState {
    schema_version: u8,
    last_opened_at: Option<u64>,
    position: Option<Position>,
}

impl Default for ReadingState {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            last_opened_at: None,
            position: None,
        }
    }
}

#[derive(Default)]
pub(crate) struct LibraryImportTimings {
    pub(crate) read: u128,
    pub(crate) inspect: u128,
    pub(crate) commit: u128,
}

/// A host-managed directory of immutable copies of registered EPUBs.
pub struct Library {
    root: PathBuf,
}

impl Library {
    pub fn open(root: &Path) -> Result<Self, LibraryError> {
        let create = || {
            let mut builder = fs::DirBuilder::new();
            builder.recursive(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            builder.create(root)?;
            root.canonicalize()
        };
        Ok(Self {
            root: create().map_err(|e| LibraryError::new(root, e, STORAGE_REMEDY))?,
        })
    }

    pub fn list(&self) -> Result<LibraryListing, LibraryError> {
        let _lock = self.lock()?;
        let items = fs::read_dir(&self.root)
            .map_err(|e| LibraryError::new(&self.root, e, STORAGE_REMEDY))?;
        let mut listing = LibraryListing::default();
        for item in items {
            let item = match item {
                Ok(item) => item,
                Err(error) => {
                    listing
                        .diagnostics
                        .push(LibraryError::new(&self.root, error, ENTRY_REMEDY));
                    continue;
                }
            };
            let Ok(id) = item.file_name().to_string_lossy().parse::<BookId>() else {
                continue;
            };
            let directory = item.path();
            match read_entry(&directory, &id) {
                Ok(mut entry) => {
                    match read_state(&directory.join(READING_FILE)) {
                        Ok(state) => entry.last_opened_at = state.last_opened_at,
                        Err(error) => listing.diagnostics.push(error.warning()),
                    }
                    listing.entries.push(entry);
                }
                Err(error) => listing.diagnostics.push(error),
            }
        }
        listing.entries.sort_unstable_by(|a, b| {
            b.last_opened_at
                .is_some()
                .cmp(&a.last_opened_at.is_some())
                .then_with(|| {
                    b.last_opened_at
                        .unwrap_or(b.imported_at)
                        .cmp(&a.last_opened_at.unwrap_or(a.imported_at))
                })
                .then_with(|| a.id.cmp(&b.id))
        });
        listing.diagnostics.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(listing)
    }

    pub fn import(&self, paths: &[PathBuf]) -> Result<Vec<ImportOutcome>, LibraryError> {
        self.import_paths(paths.iter().map(|path| (path.as_path(), None)))
    }

    /// Imports EPUBs and optionally takes a same-edition position from a host's previous storage.
    pub fn import_with_positions(
        &self,
        sources: &[(PathBuf, Option<Position>)],
    ) -> Result<Vec<ImportOutcome>, LibraryError> {
        self.import_paths(
            sources
                .iter()
                .map(|(path, position)| (path.as_path(), position.as_ref())),
        )
    }

    pub fn open_book(&self, id: &BookId) -> Result<OpenedLibraryBook, LibraryError> {
        let directory = self.root.join(id.as_ref());
        let _lock = self.lock()?;
        read_entry(&directory, id)?;
        let source = directory.join(BOOK_FILE);
        let limits = Limits::default();
        let bytes = read_epub(&source, limits.input_bytes)
            .map_err(|e| LibraryError::new(&source, e, ENTRY_REMEDY))?;
        let book = crate::open(&bytes, limits)
            .map_err(|e| LibraryError::epub(&source, e, ENTRY_REMEDY))?;
        if book.sha256() != id.as_ref() {
            return Err(LibraryError::new(
                &source,
                "the EPUB does not match the registered SHA-256",
                ENTRY_REMEDY,
            ));
        }

        let mut reader = Reader::new(book);
        let state_path = directory.join(READING_FILE);
        let (mut state, mut diagnostic) = match read_state(&state_path) {
            Ok(state) => (state, None),
            Err(error) => (ReadingState::default(), Some(error.warning())),
        };
        let resume = state
            .position
            .as_ref()
            .map(|position| reader.restore(position));
        let reason = match resume {
            Some(Resume::DifferentEdition) => {
                Some("the saved position belongs to a different EPUB edition")
            }
            Some(Resume::InvalidPosition) => Some("the saved chapter, anchor or offset is invalid"),
            _ => None,
        };
        if let Some(reason) = reason {
            state.position = None;
            diagnostic = Some(LibraryError::new(&state_path, reason, POSITION_REMEDY).warning());
        }
        state.last_opened_at = Some(now_millis());
        if let Err(error) = write_state(&directory, &state) {
            diagnostic = Some(diagnostic.unwrap_or_else(|| error.warning()));
        }
        Ok(OpenedLibraryBook {
            reader,
            resume,
            diagnostic,
        })
    }

    pub fn save_position(&self, id: &BookId, position: &Position) -> Result<(), LibraryError> {
        let directory = self.root.join(id.as_ref());
        let state_path = directory.join(READING_FILE);
        let _lock = self.lock()?;
        read_entry(&directory, id)?;
        if position.sha256 != id.as_ref() {
            return Err(LibraryError::new(
                &state_path,
                "the position belongs to a different EPUB edition",
                "Save a position from the corresponding library book.",
            ));
        }
        let mut state = read_state(&state_path)?;
        state.position = Some(position.clone());
        write_state(&directory, &state)
    }

    pub fn remove(&self, id: &BookId) -> Result<(), LibraryError> {
        let directory = self.root.join(id.as_ref());
        let _lock = self.lock()?;
        require_kind(&directory, |kind| kind.is_dir(), "a directory")?;
        let slot = tempfile::Builder::new()
            .prefix(".remove-")
            .tempdir_in(&self.root)
            .map_err(|e| LibraryError::new(&self.root, e, STORAGE_REMEDY))?;
        fs::rename(&directory, slot.path().join("entry"))
            .map_err(|e| LibraryError::new(&directory, e, STORAGE_REMEDY))?;
        let path = slot.path().to_owned();
        slot.close()
            .map_err(|e| LibraryError::new(&path, e, STORAGE_REMEDY))
    }

    fn import_paths<'a>(
        &self,
        sources: impl Iterator<Item = (&'a Path, Option<&'a Position>)>,
    ) -> Result<Vec<ImportOutcome>, LibraryError> {
        require_kind(&self.root, |kind| kind.is_dir(), "a directory")?;
        Ok(sources
            .map(|(path, position)| {
                let result = self.import_one(path, position, None);
                let path = path.to_owned();
                match result {
                    Ok((id, true, _)) => ImportOutcome::Added { path, id },
                    Ok((id, false, _)) => ImportOutcome::Duplicate { path, id },
                    Err(error) => ImportOutcome::Failed { path, error },
                }
            })
            .collect())
    }

    pub(crate) fn profile_import(
        &self,
        path: &Path,
        timings: &mut LibraryImportTimings,
    ) -> Result<(BookId, bool, usize), LibraryError> {
        self.import_one(path, None, Some(timings))
    }

    fn import_one(
        &self,
        path: &Path,
        position: Option<&Position>,
        mut timings: Option<&mut LibraryImportTimings>,
    ) -> Result<(BookId, bool, usize), LibraryError> {
        let limits = Limits::default();
        let bytes = measure(timings.as_deref_mut().map(|stage| &mut stage.read), || {
            read_epub(path, limits.input_bytes)
        })
        .map_err(|e| LibraryError::new(path, e, SOURCE_REMEDY))?;
        let (entry, position) = measure(
            timings.as_deref_mut().map(|stage| &mut stage.inspect),
            || inspect_source(path, &bytes, limits, position),
        )?;
        let added = measure(timings.map(|stage| &mut stage.commit), || {
            self.commit_import(&entry, &bytes, position)
        })?;
        Ok((entry.id, added, bytes.len()))
    }

    fn commit_import(
        &self,
        entry: &LibraryEntry,
        bytes: &[u8],
        position: Option<Position>,
    ) -> Result<bool, LibraryError> {
        let _lock = self.lock()?;
        let destination = self.root.join(entry.id.as_ref());
        match fs::symlink_metadata(&destination) {
            Ok(_) => {
                read_entry(&destination, &entry.id)?;
                if let Some(position) = position {
                    let mut state = read_state(&destination.join(READING_FILE))?;
                    if state.position.is_none() {
                        state.position = Some(position);
                        write_state(&destination, &state)?;
                    }
                }
                return Ok(false);
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(LibraryError::new(&destination, error, STORAGE_REMEDY)),
        }

        let staging = tempfile::Builder::new()
            .prefix(".import-")
            .tempdir_in(&self.root)
            .map_err(|e| LibraryError::new(&self.root, e, STORAGE_REMEDY))?;
        let book_path = staging.path().join(BOOK_FILE);
        File::create(&book_path)
            .and_then(|mut file| {
                file.write_all(bytes)?;
                file.sync_all()
            })
            .map_err(|e| LibraryError::new(&book_path, e, STORAGE_REMEDY))?;
        write_json(&staging.path().join(ENTRY_FILE), entry)?;
        if let Some(position) = position {
            write_state(
                staging.path(),
                &ReadingState {
                    position: Some(position),
                    ..ReadingState::default()
                },
            )?;
        }
        fs::rename(staging.path(), &destination)
            .map_err(|e| LibraryError::new(&destination, e, STORAGE_REMEDY))?;
        Ok(true)
    }

    // Keep read-modify-write operations and deletion ordered across host processes.
    fn lock(&self) -> Result<File, LibraryError> {
        let path = self.root.join(".lock");
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)
            .map_err(|e| LibraryError::new(&path, e, STORAGE_REMEDY))?;
        file.lock()
            .map_err(|e| LibraryError::new(&path, e, STORAGE_REMEDY))?;
        Ok(file)
    }
}

fn inspect_source(
    path: &Path,
    bytes: &[u8],
    limits: Limits,
    legacy_position: Option<&Position>,
) -> Result<(LibraryEntry, Option<Position>), LibraryError> {
    let book = crate::open(bytes, limits).map_err(|e| LibraryError::epub(path, e, EPUB_REMEDY))?;
    check_chapters(path, &book)?;
    let original_file_name = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let title = book
        .metadata()
        .title
        .clone()
        .unwrap_or_else(|| original_file_name.clone());
    let entry = LibraryEntry {
        schema_version: SCHEMA_VERSION,
        id: BookId(book.sha256().to_owned()),
        title,
        creators: book.metadata().creators.clone(),
        original_file_name,
        imported_at: now_millis(),
        last_opened_at: None,
    };
    let position = legacy_position
        .filter(|position| Reader::new(book).restore(position) == Resume::Restored)
        .cloned();
    Ok((entry, position))
}

fn check_chapters(path: &Path, book: &Book) -> Result<(), LibraryError> {
    for index in 0..book.chapter_count() {
        book.chapter(index)
            .map_err(|e| LibraryError::epub(path, e, EPUB_REMEDY))?;
    }
    Ok(())
}

pub(crate) fn read_epub(path: &Path, limit: usize) -> io::Result<Vec<u8>> {
    let metadata = fs::metadata(path)?;
    if !metadata.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "input is not a regular file",
        ));
    }
    let size_error = || {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "input exceeds the EPUB size limit",
        )
    };
    if metadata.len() > limit as u64 {
        return Err(size_error());
    }
    let mut bytes = Vec::new();
    File::open(path)?
        .take((limit as u64).saturating_add(1))
        .read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(size_error());
    }
    Ok(bytes)
}

fn read_entry(directory: &Path, id: &BookId) -> Result<LibraryEntry, LibraryError> {
    require_kind(directory, |kind| kind.is_dir(), "a directory")?;
    let path = directory.join(ENTRY_FILE);
    require_kind(&path, |kind| kind.is_file(), "a regular file")?;
    let entry: LibraryEntry = read_json(&path, ENTRY_REMEDY)?;
    if entry.schema_version != SCHEMA_VERSION || &entry.id != id {
        return Err(LibraryError::new(
            &path,
            "the entry schema or edition identifier is invalid",
            ENTRY_REMEDY,
        ));
    }
    require_kind(
        &directory.join(BOOK_FILE),
        |kind| kind.is_file(),
        "a regular file",
    )?;
    Ok(entry)
}

fn require_kind(
    path: &Path,
    has_kind: impl FnOnce(fs::FileType) -> bool,
    kind: &str,
) -> Result<(), LibraryError> {
    let metadata =
        fs::symlink_metadata(path).map_err(|e| LibraryError::new(path, e, ENTRY_REMEDY))?;
    if !has_kind(metadata.file_type()) {
        return Err(LibraryError::new(
            path,
            format!("expected {kind}"),
            ENTRY_REMEDY,
        ));
    }
    Ok(())
}

fn read_state(path: &Path) -> Result<ReadingState, LibraryError> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() => {}
        Ok(_) => {
            return Err(LibraryError::new(
                path,
                "expected a regular reading-state file",
                POSITION_REMEDY,
            ));
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(ReadingState::default()),
        Err(error) => return Err(LibraryError::new(path, error, POSITION_REMEDY)),
    }
    let state: ReadingState = read_json(path, POSITION_REMEDY)?;
    if state.schema_version != SCHEMA_VERSION {
        return Err(LibraryError::new(
            path,
            "unsupported reading-state schema version",
            POSITION_REMEDY,
        ));
    }
    Ok(state)
}

fn read_json<T: DeserializeOwned>(
    path: &Path,
    suggestion: &'static str,
) -> Result<T, LibraryError> {
    let file = File::open(path).map_err(|e| LibraryError::new(path, e, suggestion))?;
    serde_json::from_reader(BufReader::new(file)).map_err(|error| LibraryError {
        line: (error.line() > 0).then(|| error.line()),
        column: (error.column() > 0).then(|| error.column()),
        ..LibraryError::new(path, error, suggestion)
    })
}

fn write_state(directory: &Path, state: &ReadingState) -> Result<(), LibraryError> {
    write_json(&directory.join(READING_FILE), state)
}

fn write_json(path: &Path, value: &impl Serialize) -> Result<(), LibraryError> {
    let write = || -> io::Result<()> {
        let mut temporary =
            tempfile::NamedTempFile::new_in(path.parent().expect("library JSON has a parent"))?;
        serde_json::to_writer(temporary.as_file_mut(), value)?;
        temporary.as_file().sync_all()?;
        temporary.persist(path)?;
        Ok(())
    };
    write().map_err(|e| LibraryError::new(path, e, STORAGE_REMEDY))
}

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn search_key(text: &str) -> String {
    let normalizer = ComposingNormalizer::new_nfkc();
    let normalized = normalizer.normalize(text);
    let folded = CaseMapper::new().fold_string(&normalized);
    normalizer.normalize(&folded).into_owned()
}

#[cfg(test)]
pub(crate) mod tests;
