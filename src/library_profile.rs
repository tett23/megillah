use std::{io, path::Path};

use serde::Serialize;

use crate::library::LibraryImportTimings;
use crate::profile::measure;
use crate::{BookId, Library, LibraryError, ProfileError, Resume};

/// Versioned timing report for one EPUB measured in fresh, temporary bookshelves.
#[derive(Debug, Serialize)]
pub struct LibraryProfileReport {
    pub schema_version: u32,
    pub sha256: BookId,
    pub input_bytes: u64,
    pub samples: Vec<LibraryProfileSample>,
}

/// Elapsed nanoseconds for each operation in one trial.
#[derive(Debug, Default, Serialize)]
pub struct LibraryProfileSample {
    pub import_read: u128,
    pub import_inspect: u128,
    pub import_commit: u128,
    pub list: u128,
    pub save_position: u128,
    pub reopen: u128,
}

struct Trial {
    id: BookId,
    input_bytes: u64,
    sample: LibraryProfileSample,
}

const SCRATCH_REMEDY: &str = "Check the system temporary folder permissions and available storage.";

/// Profiles registration, listing, and reading resumption without writing to the host's bookshelf.
pub fn profile_library_file(
    input: &Path,
    runs: usize,
) -> Result<LibraryProfileReport, ProfileError> {
    if !(1..=100).contains(&runs) {
        return Err(ProfileError::new(
            input,
            "library profile run count",
            None,
            io::Error::other(format!("{runs} runs requested")),
            "Choose a count from 1 to 100.",
        ));
    }
    collect_trials(input, runs, run_in_temporary_library)
}

fn collect_trials(
    input: &Path,
    runs: usize,
    mut trial: impl FnMut(&Path) -> Result<Trial, ProfileError>,
) -> Result<LibraryProfileReport, ProfileError> {
    let first = trial(input)?;
    let mut samples = Vec::with_capacity(runs);
    samples.push(first.sample);
    for run in 2..=runs {
        let next = trial(input)?;
        if next.id != first.id {
            return Err(ProfileError::new(
                input,
                format!("EPUB input for run {run}"),
                None,
                io::Error::other("input EPUB changed between measured runs"),
                "Keep the EPUB unchanged throughout the measurement and retry.",
            ));
        }
        samples.push(next.sample);
    }

    Ok(LibraryProfileReport {
        schema_version: 1,
        sha256: first.id,
        input_bytes: first.input_bytes,
        samples,
    })
}

fn run_in_temporary_library(input: &Path) -> Result<Trial, ProfileError> {
    let scratch = tempfile::Builder::new()
        .prefix("megillah-library-profile-")
        .tempdir()
        .map_err(|cause| {
            ProfileError::new(
                input,
                "temporary library creation",
                None,
                cause,
                SCRATCH_REMEDY,
            )
        })?;
    let library = Library::open(scratch.path())
        .map_err(|cause| library_error(input, "temporary library opening", cause))?;
    let trial = measure_trial(input, &library)?;
    scratch.close().map_err(|cause| {
        ProfileError::new(
            input,
            "temporary library cleanup",
            None,
            cause,
            SCRATCH_REMEDY,
        )
    })?;
    Ok(trial)
}

fn measure_trial(input: &Path, library: &Library) -> Result<Trial, ProfileError> {
    let mut import = LibraryImportTimings::default();
    let (id, added, input_bytes) = library
        .profile_import(input, &mut import)
        .map_err(|cause| library_error(input, "library import", cause))?;
    if !added {
        return Err(trial_error(
            input,
            "library import",
            "book already exists in the temporary library",
        ));
    }
    let mut sample = LibraryProfileSample {
        import_read: import.read,
        import_inspect: import.inspect,
        import_commit: import.commit,
        ..LibraryProfileSample::default()
    };
    let listing = measure(Some(&mut sample.list), || library.list())
        .map_err(|cause| library_error(input, "library list", cause))?;
    if let Some(cause) = listing.diagnostics.into_iter().next() {
        return Err(library_error(input, "library list", cause));
    }
    if listing.entries.len() != 1 || listing.entries[0].id != id {
        return Err(trial_error(
            input,
            "library list",
            "the temporary library did not list exactly the imported EPUB",
        ));
    }

    let mut opened = library
        .open_book(&id)
        .map_err(|cause| library_error(input, "opening the imported EPUB", cause))?;
    if let Some(cause) = opened.diagnostic.take() {
        return Err(library_error(input, "opening the imported EPUB", cause));
    }
    if opened.reader.book().chapter_count() > 1 {
        opened.reader.step(1).map_err(|cause| {
            let location = cause.item.clone();
            ProfileError::new(
                input,
                "preparing the second chapter position",
                location,
                cause,
                "Repair the EPUB at the reported location and retry.",
            )
        })?;
    }

    let position = opened.reader.position().clone();
    drop(opened);
    measure(Some(&mut sample.save_position), || {
        library.save_position(&id, &position)
    })
    .map_err(|cause| library_error(input, "saving the reading position", cause))?;

    let reopened = measure(Some(&mut sample.reopen), || library.open_book(&id))
        .map_err(|cause| library_error(input, "reopening the EPUB", cause))?;
    if let Some(cause) = reopened.diagnostic {
        return Err(library_error(input, "reopening the EPUB", cause));
    }
    if reopened.resume != Some(Resume::Restored) || reopened.reader.position() != &position {
        return Err(trial_error(
            input,
            "restoring the reading position",
            "the reopened EPUB did not restore the saved chapter start",
        ));
    }

    Ok(Trial {
        id,
        input_bytes: input_bytes as u64,
        sample,
    })
}

fn library_error(input: &Path, target: &str, cause: LibraryError) -> ProfileError {
    let mut location = String::new();
    if cause.path != input {
        location.push_str(&cause.path.to_string_lossy());
    }
    if let Some(item) = cause.item {
        if !location.is_empty() {
            location.push_str(" / ");
        }
        location.push_str(&item);
    }
    if let Some(line) = cause.line {
        location.push_str(&format!(":{line}"));
        if let Some(column) = cause.column {
            location.push_str(&format!(":{column}"));
        }
    }
    ProfileError::new(
        input,
        target,
        (!location.is_empty()).then_some(location),
        io::Error::other(cause.cause),
        cause.suggestion,
    )
}

fn trial_error(input: &Path, stage: &str, cause: &'static str) -> ProfileError {
    ProfileError::new(input, stage, None, io::Error::other(cause), SCRATCH_REMEDY)
}

#[cfg(test)]
mod tests;
