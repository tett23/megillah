//! An offline EPUB reading core shared by the standalone reader and embedders.

mod archive;
mod export;
mod library;
mod library_profile;
mod package;
mod profile;
mod reader;
mod render;
mod validation;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fmt;

#[cfg(all(target_os = "macos", feature = "macos-capture"))]
pub use export::capture_macos;
pub use export::{
    CapturedViewport, ExportError, ExportFormat, PreparedViewport, ViewportOptions,
    prepare_viewport,
};
pub use library::{
    BookId, ImportOutcome, InvalidBookId, Library, LibraryEntry, LibraryError, LibraryListing,
    OpenedLibraryBook,
};
pub use library_profile::{LibraryProfileReport, LibraryProfileSample, profile_library_file};
pub use profile::{
    ProfileError, ProfileOptions, ProfileReport, ProfileSample, ProfileTimings, ProfiledChapter,
    profile_chapter, profile_epub_file,
};
pub use reader::{Reader, Resume};
pub use render::{RenderSettings, RenderedChapter, render_chapter};
pub use validation::{
    AutomaticStatus, Diagnostic, DiagnosticCode, DiagnosticLocation, DiagnosticSeverity, Store,
    StoreDiagnostic, StoreParseError, StorePreview, StoreReport, StoreValidationReport,
    UncheckedRule, ValidationCounts, ValidationError, ValidationOptions, ValidationReport,
    validate_epub, validate_epub_for_stores,
};

/// Scheme and origin used by the renderer's local chapter links.
pub const CHAPTER_LINK_PREFIX: &str = "megillah-link://reader/";

/// Maximum input and decompressed resource sizes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Limits {
    pub entries: usize,
    pub input_bytes: usize,
    pub expanded_bytes: u64,
    pub entry_bytes: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            entries: 16_384,
            input_bytes: 1 << 30,
            expanded_bytes: 2 << 30,
            entry_bytes: 256 << 20,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ErrorKind {
    Invalid,
    Missing,
    Unsupported,
    ResourceLimit,
}

impl ErrorKind {
    pub fn code(self) -> &'static str {
        match self {
            Self::Invalid => "invalid_epub",
            Self::Missing => "missing_resource",
            Self::Unsupported => "unsupported",
            Self::ResourceLimit => "resource_limit",
        }
    }
}

/// A diagnostic with the affected archive item, when one is known.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Error {
    pub kind: ErrorKind,
    pub item: Option<String>,
    pub message: String,
}

impl Error {
    pub(crate) fn new(kind: ErrorKind, item: &str, message: impl Into<String>) -> Self {
        Self {
            kind,
            item: (!item.is_empty()).then(|| item.to_owned()),
            message: message.into(),
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.kind.code())?;
        if let Some(item) = &self.item {
            write!(formatter, " ({item})")?;
        }
        write!(formatter, ": {}", self.message)
    }
}

impl std::error::Error for Error {}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Target {
    pub path: String,
    pub fragment: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ContentsEntry {
    pub label: String,
    pub target: Option<Target>,
    pub children: Vec<ContentsEntry>,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct Position {
    pub sha256: String,
    pub spine_index: usize,
    pub element_id: Option<String>,
    pub utf8_offset: usize,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Node {
    TextRun(String),
    Element(String, Vec<Node>),
    Image(String, String),
    Fallback(String, String),
}

/// Package version declared by the EPUB package document.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PackageVersion {
    Epub2,
    Epub3,
}

/// Navigation document format used to build [`Book::contents`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NavigationSource {
    Nav,
    Ncx,
}

/// Display metadata from the default EPUB rendition.
#[derive(Debug, Default, Eq, PartialEq)]
pub struct BookMetadata {
    pub title: Option<String>,
    pub creators: Vec<String>,
}

/// Read-only, in-memory book. Opening never creates or writes files.
#[derive(Debug)]
pub struct Book {
    sha256: String,
    items: BTreeMap<String, Vec<u8>>,
    package: package::Package,
    decoded_chapters: BTreeMap<String, String>,
}

pub fn open(bytes: &[u8], limits: Limits) -> Result<Book, Error> {
    open_book(bytes, limits, None)
}

fn open_book(
    bytes: &[u8],
    limits: Limits,
    mut timings: Option<&mut ProfileTimings>,
) -> Result<Book, Error> {
    let defaults = Limits::default();
    let limits = Limits {
        entries: limits.entries.min(defaults.entries),
        input_bytes: limits.input_bytes.min(defaults.input_bytes),
        expanded_bytes: limits.expanded_bytes.min(defaults.expanded_bytes),
        entry_bytes: limits.entry_bytes.min(defaults.entry_bytes),
    };
    let items = profile::measure(timings.as_deref_mut().map(|t| &mut t.archive), || {
        archive::read_archive(bytes, limits)
    })?;
    let package = profile::measure(timings.as_deref_mut().map(|t| &mut t.package), || {
        package::parse_package(&items)
    })?;
    let decoded_chapters = profile::measure(
        timings.as_deref_mut().map(|t| &mut t.decode_spine),
        || -> Result<_, Error> {
            let mut decoded_chapters = BTreeMap::new();
            for chapter in &package.spine {
                let path = package.fallbacks.get(chapter).unwrap_or(chapter);
                if let std::borrow::Cow::Owned(text) = package::xml_text(&items[path], path)? {
                    decoded_chapters.insert(path.clone(), text);
                }
            }
            Ok(decoded_chapters)
        },
    )?;
    let sha256 = profile::measure(timings.map(|t| &mut t.sha256), || {
        format!("{:x}", Sha256::digest(bytes))
    });
    Ok(Book {
        sha256,
        items,
        package,
        decoded_chapters,
    })
}

impl Book {
    pub fn sha256(&self) -> &str {
        &self.sha256
    }

    pub fn package_version(&self) -> PackageVersion {
        self.package.version
    }

    pub fn navigation_source(&self) -> NavigationSource {
        self.package.navigation_source
    }

    pub fn metadata(&self) -> &BookMetadata {
        &self.package.metadata
    }

    pub fn contents(&self) -> &[ContentsEntry] {
        &self.package.contents
    }

    pub fn chapter_count(&self) -> usize {
        self.package.spine.len()
    }

    pub fn chapter_path(&self, index: usize) -> Option<&str> {
        self.package.spine.get(index).map(String::as_str)
    }

    fn effective_path(&self, index: usize) -> Option<&str> {
        let chapter = self.chapter_path(index)?;
        Some(
            self.package
                .fallbacks
                .get(chapter)
                .map_or(chapter, String::as_str),
        )
    }

    pub(crate) fn source(&self, index: usize) -> Result<(&str, &str), Error> {
        let path = self.effective_path(index).ok_or_else(|| {
            Error::new(
                ErrorKind::Missing,
                "",
                "chapter is outside the reading order",
            )
        })?;
        if let Some(decoded) = self.decoded_chapters.get(path) {
            return Ok((path, decoded));
        }
        let data = &self.items[path];
        let text = std::str::from_utf8(data.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(data))
            .map_err(|_| Error::new(ErrorKind::Invalid, path, "chapter is not valid XML text"))?;
        Ok((path, text))
    }

    pub fn chapter(&self, index: usize) -> Result<Node, Error> {
        let (path, source) = self.source(index)?;
        render::parse_chapter(source, path)
    }

    pub fn resolve(&self, base: &str, href: &str) -> Result<Target, Error> {
        let target = archive::resolve_uri(base, href)?;
        self.resource(&target.path).ok_or_else(|| {
            Error::new(
                ErrorKind::Missing,
                &target.path,
                "resource is not in the manifest",
            )
        })?;
        Ok(target)
    }

    pub fn resource(&self, path: &str) -> Option<(&str, &[u8])> {
        let media_type = self.package.manifest.get(path)?;
        let data = self.items.get(path)?;
        Some((media_type, data))
    }
}
