use crate::{Error, Limits, RenderSettings, RenderedChapter, open_book, render_chapter};
use serde::Serialize;
use std::time::Instant;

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
