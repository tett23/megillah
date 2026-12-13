use crate::{Error, ErrorKind};

use super::publication::{Availability, Items, Package, blocked_or_error, load_resource};
use super::{
    APPLE_MAX_PIXELS, APPLE_PIXELS, APPLE_PIXELS_CODE, DiagnosticSeverity, Outcome,
    StoreDiagnostic, ValidationError, ValidationReport, file_location,
};

pub(super) fn check_apple_images(
    package: &Package,
    items: &Items,
    epubcheck: &ValidationReport,
    outcome: &mut Outcome,
) -> Result<(), ValidationError> {
    for resource in &package.resources {
        let resource = match resource {
            Availability::Ready(resource)
                if matches!(resource.media_type.as_str(), "image/png" | "image/jpeg")
                    && !resource.is_remote() =>
            {
                resource
            }
            Availability::Ready(_) => continue,
            Availability::Blocked(reason) => {
                outcome.blocked.push(reason.clone());
                continue;
            }
        };
        let Some((path, bytes)) = load_resource(resource, items, epubcheck, outcome)? else {
            continue;
        };
        let Some((width, height)) = image_dimensions(&resource.media_type, bytes) else {
            let error = Error::new(
                ErrorKind::Invalid,
                path,
                "could not determine the image's pixel dimensions",
            );
            outcome.blocked.push(blocked_or_error(
                error,
                &file_location(path),
                &["MED-004", "PKG-021"],
                epubcheck,
            )?);
            continue;
        };
        let pixels = pixel_count(width, height);
        if pixels > APPLE_MAX_PIXELS {
            outcome.diagnostics.push(StoreDiagnostic::new(
                APPLE_PIXELS,
                APPLE_PIXELS_CODE,
                DiagnosticSeverity::Error,
                format!("{path} measures {width} × {height} pixels ({pixels} total), above the Apple Books limit of {APPLE_MAX_PIXELS}"),
                file_location(path),
            ));
        }
    }
    Ok(())
}

const fn pixel_count(width: u32, height: u32) -> u64 {
    width as u64 * height as u64
}

#[cfg(test)]
pub(super) fn image_pixels(media_type: &str, bytes: &[u8]) -> Option<u64> {
    let (width, height) = image_dimensions(media_type, bytes)?;
    Some(pixel_count(width, height))
}

fn image_dimensions(media_type: &str, bytes: &[u8]) -> Option<(u32, u32)> {
    match media_type {
        "image/png" => png_dimensions(bytes),
        "image/jpeg" => jpeg_dimensions(bytes),
        _ => None,
    }
}

fn png_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    let image_header = bytes.strip_prefix(b"\x89PNG\r\n\x1a\n\0\0\0\x0d")?;
    if !image_header.starts_with(b"IHDR") {
        return None;
    }
    let header = image_header.get(..17)?;
    let expected = u32::from_be_bytes(image_header.get(17..21)?.try_into().ok()?);
    if crc32fast::hash(header) != expected {
        return None;
    }
    let width = u32::from_be_bytes(header[4..8].try_into().ok()?);
    let height = u32::from_be_bytes(header[8..12].try_into().ok()?);
    let valid = 1..=i32::MAX as u32;
    (valid.contains(&width) && valid.contains(&height)).then_some((width, height))
}

fn jpeg_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    let mut remaining = bytes.strip_prefix(b"\xff\xd8")?;
    loop {
        remaining = remaining.strip_prefix(b"\xff")?;
        let fill = remaining.iter().take_while(|&&byte| byte == 0xff).count();
        let (&marker, data) = remaining.get(fill..)?.split_first()?;
        if matches!(marker, 0x00 | 0xd0..=0xda) {
            return None;
        }
        if marker == 0x01 {
            remaining = data;
            continue;
        }
        let length = u16::from_be_bytes(data.get(..2)?.try_into().ok()?) as usize;
        let segment = data.get(2..length)?;
        if matches!(marker, 0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf) {
            let height = u16::from_be_bytes(segment.get(1..3)?.try_into().ok()?);
            let width = u16::from_be_bytes(segment.get(3..5)?.try_into().ok()?);
            let components = usize::from(*segment.get(5)?);
            return (width != 0
                && height != 0
                && components != 0
                && segment.len() == 6 + 3 * components)
                .then_some((u32::from(width), u32::from(height)));
        }
        remaining = data.get(length..)?;
    }
}
