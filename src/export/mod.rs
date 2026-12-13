use crate::{Book, RenderSettings, reader};
use std::{error::Error, fmt, io::Write};

mod codec;
#[cfg(all(target_os = "macos", feature = "macos-capture"))]
mod snapshot;
#[cfg(test)]
mod tests;

/// CSS viewport and reading location. Scale determines the output pixel dimensions.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ViewportOptions {
    pub spine_index: u32,
    pub anchor: Option<String>,
    pub width: u32,
    pub height: u32,
    pub scale: u32,
    pub font_size: u16,
    pub vertical: bool,
}

impl Default for ViewportOptions {
    fn default() -> Self {
        Self {
            spine_index: 0,
            anchor: None,
            width: 1200,
            height: 900,
            scale: 1,
            font_size: 18,
            vertical: false,
        }
    }
}

impl ViewportOptions {
    /// Checks viewport bounds independently of the EPUB's reading order.
    pub fn validate(&self) -> Result<(), ExportError> {
        self.pixel_dimensions().map(|_| ())
    }

    fn pixel_dimensions(&self) -> Result<(u32, u32), ExportError> {
        if !matches!(self.scale, 1 | 2) {
            return Err(ExportError::invalid(
                "viewport scale",
                "scale must be 1 or 2",
                "choose scale 1 or 2",
            ));
        }
        if !(10..=48).contains(&self.font_size) {
            return Err(ExportError::invalid(
                "viewport font size",
                "font size is outside the supported range",
                "choose a font size from 10 to 48 CSS pixels",
            ));
        }
        let width = u64::from(self.width) * u64::from(self.scale);
        let height = u64::from(self.height) * u64::from(self.scale);
        if !(1..=8192).contains(&width)
            || !(1..=8192).contains(&height)
            || width * height > 16_777_216
        {
            return Err(ExportError::invalid(
                "viewport dimensions",
                "output must be 1–8192 pixels per side and at most 16777216 pixels total",
                "adjust the width, height, or scale",
            ));
        }
        Ok((width as u32, height as u32))
    }
}

/// The export target, known chapter location, underlying cause, and suggested repair.
#[derive(Debug)]
pub struct ExportError {
    pub target: String,
    pub location: Option<String>,
    pub remedy: &'static str,
    cause: Box<dyn Error + Send + Sync>,
}

impl ExportError {
    fn invalid(target: impl Into<String>, cause: impl Into<String>, remedy: &'static str) -> Self {
        Self::new(target, None, std::io::Error::other(cause.into()), remedy)
    }

    fn new(
        target: impl Into<String>,
        location: Option<String>,
        cause: impl Error + Send + Sync + 'static,
        remedy: &'static str,
    ) -> Self {
        Self {
            target: target.into(),
            location,
            cause: Box::new(cause),
            remedy,
        }
    }
}

impl fmt::Display for ExportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.target)?;
        if let Some(location) = &self.location {
            write!(f, " ({location})")?;
        }
        write!(f, ": {}. {}", self.cause, self.remedy)
    }
}

impl Error for ExportError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        Some(self.cause.as_ref())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ExportFormat {
    Png,
    Json,
    Cbor,
    CborSequence,
}

/// A validated reading location and the self-contained document for a host's capture engine.
#[derive(Debug)]
pub struct PreparedViewport {
    document: String,
    sha256: String,
    options: ViewportOptions,
    pixels: (u32, u32),
}

pub fn prepare_viewport(
    book: &Book,
    options: &ViewportOptions,
) -> Result<PreparedViewport, ExportError> {
    let pixels = options.pixel_dimensions()?;
    let spine_index = options.spine_index as usize;
    let path = book.chapter_path(spine_index).ok_or_else(|| {
        ExportError::invalid(
            format!("chapter at spine index {spine_index}"),
            "chapter is outside the reading order",
            "choose an existing spine index",
        )
    })?;
    let chapter_error = |cause: crate::Error| {
        let location = cause.item.clone().or_else(|| Some(path.to_owned()));
        ExportError::new(
            "chapter document",
            location,
            cause,
            "repair the chapter or choose another spine index",
        )
    };
    let anchor = options.anchor.as_deref();
    if let Some(anchor) = anchor {
        if !reader::valid_position(book, spine_index, Some(anchor), 0).map_err(chapter_error)? {
            return Err(ExportError::new(
                format!("anchor {anchor:?}"),
                Some(path.to_owned()),
                std::io::Error::other("anchor is unavailable in the selected chapter"),
                "choose an ID in the chapter or omit the anchor",
            ));
        }
    }
    let settings = RenderSettings {
        vertical: options.vertical,
        font_size: options.font_size,
    };
    let document = reader::chapter_document(book, spine_index, settings).map_err(chapter_error)?;
    Ok(PreparedViewport {
        document,
        sha256: book.sha256().to_owned(),
        options: options.clone(),
        pixels,
    })
}

impl PreparedViewport {
    pub fn document(&self) -> &str {
        &self.document
    }

    pub fn options(&self) -> &ViewportOptions {
        &self.options
    }

    /// Accepts tightly packed, row-major sRGB RGBA8 pixels at the selected scale.
    pub fn with_rgba8(self, rgba: Vec<u8>) -> Result<CapturedViewport, ExportError> {
        let (width, height) = self.pixels;
        let expected = width as usize * height as usize * 4;
        if rgba.len() != expected {
            return Err(ExportError::invalid(
                format!("{width} × {height} viewport RGBA8 buffer"),
                format!("received {} bytes, expected {expected}", rgba.len()),
                "supply four RGBA8 bytes per pixel with no row padding",
            ));
        }
        Ok(CapturedViewport {
            rgba,
            sha256: self.sha256,
            spine_index: self.options.spine_index,
            anchor: self.options.anchor,
            width,
            height,
            scale: self.options.scale,
        })
    }
}

/// A captured viewport ready to encode. The destination and its lifetime belong to the caller.
#[derive(Debug)]
pub struct CapturedViewport {
    rgba: Vec<u8>,
    sha256: String,
    spine_index: u32,
    anchor: Option<String>,
    width: u32,
    height: u32,
    scale: u32,
}

impl CapturedViewport {
    /// Encodes the selected format and flushes the output on success.
    pub fn write(&self, format: ExportFormat, mut out: impl Write) -> Result<(), ExportError> {
        let header = codec::Header::new(
            &self.sha256,
            self.spine_index,
            self.anchor.as_deref(),
            self.width,
            self.height,
            self.scale,
        );
        codec::write(&mut out, format, &header, &self.rgba)
            .and_then(|()| {
                if format == ExportFormat::CborSequence {
                    Ok(())
                } else {
                    out.flush()
                }
            })
            .map_err(|cause| {
                ExportError::new(
                    format!("{format:?} output"),
                    None,
                    cause,
                    "discard the partial data and retry with a writable destination",
                )
            })
    }
}

/// Captures the prepared document in a hidden WebView on the host's macOS main thread.
#[cfg(all(target_os = "macos", feature = "macos-capture"))]
pub fn capture_macos(viewport: PreparedViewport) -> Result<CapturedViewport, ExportError> {
    let options = viewport.options();
    let pixels = snapshot::capture(
        viewport.document(),
        options.width,
        options.height,
        options.scale,
        options.anchor.as_deref(),
        options.vertical,
    )
    .map_err(|cause| {
        let location = options
            .anchor
            .as_ref()
            .map(|anchor| format!("anchor {anchor:?}"));
        ExportError::new(
            format!("WebKit viewport for spine index {}", options.spine_index),
            location,
            cause,
            "run capture on a supported macOS main thread and check the chapter or anchor",
        )
    })?;
    viewport.with_rgba8(pixels)
}
