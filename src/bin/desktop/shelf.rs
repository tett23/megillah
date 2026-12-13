use super::legacy_position_file;
use megillah::{BookId, ImportOutcome, Library, LibraryEntry, LibraryError, OpenedLibraryBook};
use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Default)]
pub(super) struct Shelf {
    entries: Vec<LibraryEntry>,
    diagnostics: Vec<String>,
    activity: Vec<ImportReport>,
    pub(super) query: String,
}

#[derive(Serialize)]
pub(super) struct ShelfView<'a> {
    pub(super) entries: Vec<ShelfRow<'a>>,
    pub(super) diagnostics: &'a [String],
    pub(super) activity: &'a [ImportReport],
    empty: bool,
}

#[derive(Serialize)]
pub(super) struct ShelfRow<'a> {
    pub(super) id: String,
    pub(super) title: &'a str,
    creators: &'a [String],
    imported_at: u64,
    last_opened_at: Option<u64>,
}

impl<'a> From<&'a LibraryEntry> for ShelfRow<'a> {
    fn from(entry: &'a LibraryEntry) -> Self {
        Self {
            id: entry.id.to_string(),
            title: &entry.title,
            creators: &entry.creators,
            imported_at: entry.imported_at,
            last_opened_at: entry.last_opened_at,
        }
    }
}

#[derive(Serialize)]
pub(super) struct ImportReport {
    pub(super) label: &'static str,
    pub(super) message: String,
}

impl Shelf {
    pub(super) fn view(&self) -> ShelfView<'_> {
        ShelfView {
            entries: self
                .entries
                .iter()
                .filter(|entry| entry.matches(&self.query))
                .map(ShelfRow::from)
                .collect(),
            diagnostics: &self.diagnostics,
            activity: &self.activity,
            empty: self.entries.is_empty(),
        }
    }

    pub(super) fn refresh(&mut self, data_dir: Option<&Path>) {
        (self.entries, self.diagnostics) =
            match library(data_dir).and_then(|library| library.list().map_err(diagnostic)) {
                Ok(listing) => (
                    listing.entries,
                    listing.diagnostics.into_iter().map(diagnostic).collect(),
                ),
                Err(error) => (Vec::new(), vec![error]),
            };
    }

    pub(super) fn import(&mut self, data_dir: Option<&Path>, paths: &[PathBuf]) {
        let result = library(data_dir).and_then(|library| {
            let sources = paths
                .iter()
                .map(|path| {
                    let position = path
                        .canonicalize()
                        .ok()
                        .and_then(|path| legacy_position_file(data_dir, &path))
                        .and_then(|path| super::read_position(&path));
                    (path.clone(), position)
                })
                .collect::<Vec<_>>();
            library.import_with_positions(&sources).map_err(diagnostic)
        });
        self.activity = match result {
            Ok(outcomes) => outcomes.into_iter().map(ImportReport::from).collect(),
            Err(error) => paths
                .iter()
                .map(|path| ImportReport {
                    label: "Failed",
                    message: format!("{} — {error}", path.display()),
                })
                .collect(),
        };
        self.refresh(data_dir);
    }

    pub(super) fn entry(&self, id: &BookId) -> Option<&LibraryEntry> {
        self.entries.iter().find(|entry| &entry.id == id)
    }

    pub(super) fn open_book(
        data_dir: Option<&Path>,
        id: &BookId,
    ) -> Result<OpenedLibraryBook, String> {
        library(data_dir)?.open_book(id).map_err(diagnostic)
    }

    pub(super) fn remove(&mut self, data_dir: Option<&Path>, id: &BookId) -> Result<(), String> {
        let result = library(data_dir).and_then(|library| library.remove(id).map_err(diagnostic));
        self.refresh(data_dir);
        result
    }
}

impl From<ImportOutcome> for ImportReport {
    fn from(outcome: ImportOutcome) -> Self {
        match outcome {
            ImportOutcome::Added { path, .. } => Self {
                label: "Added",
                message: path.display().to_string(),
            },
            ImportOutcome::Duplicate { path, .. } => Self {
                label: "Already in library",
                message: path.display().to_string(),
            },
            ImportOutcome::Failed { error, .. } => Self {
                label: "Failed",
                message: diagnostic(error),
            },
        }
    }
}

pub(super) fn library(data_dir: Option<&Path>) -> Result<Library, String> {
    let directory = data_dir.ok_or_else(|| {
        "error: Megillah library — the application data directory is unavailable. Check the macOS user account’s Library access."
            .to_owned()
    })?;
    Library::open(&directory.join("library")).map_err(diagnostic)
}

pub(super) fn diagnostic(error: LibraryError) -> String {
    error.to_string()
}
