use crate::library::read_epub;
use crate::{Error, Limits, RenderSettings, RenderedChapter, open_book, render_chapter};
use serde::Serialize;
use std::{
    fmt, io,
    path::{Path, PathBuf},
    time::Instant,
};

/// Elapsed nanoseconds for the shared-core stages of opening an EPUB and rendering a chapter.
#[derive(Debug, Default, Serialize)]
pub struct ProfileTimings {
    pub archive: u128,
    pub package: u128,
    pub decode_spine: u128,
    pub sha256: u128,
    pub render_chapter: u128,
}

#[derive(Debug)]
pub struct ProfiledChapter {
    pub sha256: String,
    pub chapter: RenderedChapter,
    pub timings: ProfileTimings,
}

/// Renders one spine item at default settings and measures the shared-core processing stages.
pub fn profile_chapter(
    bytes: &[u8],
    limits: Limits,
    spine_index: usize,
) -> Result<ProfiledChapter, Error> {
    let mut timings = ProfileTimings::default();
    let book = open_book(bytes, limits, Some(&mut timings))?;
    let chapter = measure(Some(&mut timings.render_chapter), || {
        render_chapter(&book, spine_index, RenderSettings::default())
    })?;
    Ok(ProfiledChapter {
        sha256: book.sha256,
        chapter,
        timings,
    })
}

#[inline]
pub(super) fn measure<T>(elapsed: Option<&mut u128>, operation: impl FnOnce() -> T) -> T {
    let Some(elapsed) = elapsed else {
        return operation();
    };
    let start = Instant::now();
    let value = operation();
    *elapsed = start.elapsed().as_nanos();
    value
}

/// Options for repeated file-based EPUB profiling.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProfileOptions {
    pub limits: Limits,
    pub spine_index: usize,
    pub runs: usize,
}

impl Default for ProfileOptions {
    fn default() -> Self {
        Self {
            limits: Limits::default(),
            spine_index: 0,
            runs: 1,
        }
    }
}

/// The versioned report shared with the CLI's JSON format. Timings are nanoseconds.
#[derive(Debug, Serialize)]
pub struct ProfileReport {
    pub schema_version: u32,
    pub sha256: String,
    pub input_bytes: usize,
    pub spine_index: usize,
    pub samples: Vec<ProfileSample>,
}

#[derive(Debug, Serialize)]
pub struct ProfileSample {
    pub read_file: u128,
    #[serde(flatten)]
    pub core: ProfileTimings,
}

/// A profiling failure with its file, affected section, and suggested repair.
#[derive(Debug)]
pub struct ProfileError {
    input: PathBuf,
    pub target: String,
    pub location: Option<String>,
    pub remedy: &'static str,
    cause: Box<dyn std::error::Error + Send + Sync>,
}

impl ProfileError {
    pub(super) fn new(
        input: &Path,
        target: impl Into<String>,
        location: Option<String>,
        cause: impl std::error::Error + Send + Sync + 'static,
        remedy: &'static str,
    ) -> Self {
        Self {
            input: input.to_path_buf(),
            target: target.into(),
            location,
            cause: Box::new(cause),
            remedy,
        }
    }

    pub fn input(&self) -> &Path {
        &self.input
    }
}

impl fmt::Display for ProfileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} in {}", self.target, self.input.display())?;
        if let Some(location) = &self.location {
            write!(f, " ({location})")?;
        }
        write!(f, ": {}. {}", self.cause, self.remedy)
    }
}

impl std::error::Error for ProfileError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(self.cause.as_ref())
    }
}

/// Profiles a regular EPUB file using an independent read and core processing per run.
pub fn profile_epub_file(
    input: &Path,
    options: &ProfileOptions,
) -> Result<ProfileReport, ProfileError> {
    if !(1..=100).contains(&options.runs) {
        return Err(ProfileError::new(
            input,
            "profile run count",
            None,
            io::Error::other(format!("{} runs requested", options.runs)),
            "choose a count from 1 to 100",
        ));
    }
    let limit = options
        .limits
        .input_bytes
        .min(Limits::default().input_bytes);
    let mut report = ProfileReport {
        schema_version: 1,
        sha256: String::new(),
        input_bytes: 0,
        spine_index: options.spine_index,
        samples: Vec::with_capacity(options.runs),
    };
    for run in 1..=options.runs {
        let mut read_file = 0;
        let bytes = measure(Some(&mut read_file), || read_epub(input, limit)).map_err(|cause| {
            ProfileError::new(
                input,
                format!("EPUB input for run {run}"),
                None,
                cause,
                "choose a readable regular EPUB file within the size limit",
            )
        })?;
        let result =
            profile_chapter(&bytes, options.limits, options.spine_index).map_err(|cause| {
                let location = cause.item.clone();
                ProfileError::new(
                    input,
                    format!("EPUB processing at spine index {}", options.spine_index),
                    location,
                    cause,
                    "repair the EPUB at the reported location or choose an existing spine index",
                )
            })?;
        if run == 1 {
            report.sha256 = result.sha256;
            report.input_bytes = bytes.len();
        } else if report.sha256 != result.sha256 {
            return Err(ProfileError::new(
                input,
                format!("EPUB input for run {run}"),
                None,
                io::Error::other("input EPUB changed between measured runs"),
                "keep the EPUB unchanged throughout the measurement and retry",
            ));
        }
        report.samples.push(ProfileSample {
            read_file,
            core: result.timings,
        });
    }
    Ok(report)
}
