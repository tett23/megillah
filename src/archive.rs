use crate::{Error, ErrorKind, Limits, Target};
use flate2::{Decompress, FlushDecompress, Status};
use icu_casemap::CaseMapper;
use icu_normalizer::DecomposingNormalizer;
use std::{borrow::Cow, collections::BTreeMap, io::Cursor};
use zip::{CompressionMethod, ZipArchive};

const MIME: &[u8] = b"application/epub+zip";

pub(crate) fn read_archive(
    bytes: &[u8],
    limits: Limits,
) -> Result<BTreeMap<String, Vec<u8>>, Error> {
    if bytes.len() > limits.input_bytes {
        return Err(limit("archive", "input bytes exceed the configured limit"));
    }

    let mut archive = ZipArchive::new(Cursor::new(bytes))
        .map_err(|error| invalid("archive", error.to_string()))?;
    if archive.len() > limits.entries {
        let entry = archive.by_index_data(limits.entries).ok();
        let item = entry
            .as_ref()
            .and_then(|entry| std::str::from_utf8(entry.name_raw()).ok())
            .unwrap_or("archive");
        return Err(limit(item, "ZIP entry count exceeds the configured limit"));
    }
    archive
        .validate_header_consistency()
        .map_err(|error| invalid("archive", error.to_string()))?;

    let mime_index = archive
        .index_for_name_raw(b"mimetype")
        .ok_or_else(|| Error::new(ErrorKind::Missing, "mimetype", "missing EPUB media type"))?;
    let mime = archive
        .by_index_data(mime_index)
        .map_err(|error| invalid("mimetype", error.to_string()))?;
    if mime.header_start() != 0
        || mime.compression() != CompressionMethod::Stored
        || mime.encrypted()
        || bytes.get(28..30) != Some(&[0, 0][..])
    {
        return Err(invalid(
            "mimetype",
            "EPUB media type must be the first entry, stored without encryption or a local extra field",
        ));
    }

    let mut items = BTreeMap::new();
    let mut names = BTreeMap::new();
    let mut declared_remaining = limits.expanded_bytes;
    let mut actual_remaining = limits.expanded_bytes;
    let count = archive.len();
    let indices =
        std::iter::once(mime_index).chain((0..count).filter(|&index| index != mime_index));
    for index in indices {
        let entry = archive
            .by_index_raw(index)
            .map_err(|error| invalid("archive", error.to_string()))?;
        let name = std::str::from_utf8(entry.name_raw())
            .map_err(|_| invalid("archive", "ZIP names must be UTF-8"))?;
        if header_name(bytes, entry.header_start(), 30, 26) != Some(name.as_bytes())
            || header_name(bytes, entry.central_header_start(), 46, 28) != Some(name.as_bytes())
        {
            return Err(invalid(name, "inconsistent ZIP entry name"));
        }

        let directory = name.ends_with('/');
        let path = name.strip_suffix('/').unwrap_or(name);
        if !valid_path(path) {
            return Err(invalid(name, "invalid OCF path"));
        }
        if entry.is_symlink()
            || entry
                .unix_mode()
                .is_some_and(|mode| !matches!(mode & 0o170000, 0 | 0o040000 | 0o100000))
        {
            return Err(invalid(name, "ZIP links and special files are unsupported"));
        }
        if entry.encrypted() {
            return Err(Error::new(
                ErrorKind::Unsupported,
                name,
                "ZIP encryption is unsupported",
            ));
        }

        let folded = folded_path(path);
        if names.insert(folded, (path.to_owned(), directory)).is_some() {
            return Err(invalid(name, "duplicate normalized OCF path"));
        }

        let declared = entry.size();
        if declared > limits.entry_bytes || declared > declared_remaining {
            return Err(limit(
                name,
                "declared expansion exceeds the configured limit",
            ));
        }
        declared_remaining -= declared;

        let compressed = entry
            .data_start()
            .and_then(|start| slice(bytes, start, entry.compressed_size()))
            .ok_or_else(|| invalid(name, "truncated ZIP entry"))?;
        let maximum = limits.entry_bytes.min(actual_remaining);
        let payload = match entry.compression() {
            CompressionMethod::Stored if compressed.len() as u64 <= maximum => compressed.to_vec(),
            CompressionMethod::Stored => {
                return Err(limit(name, "stored data exceeds the configured limit"));
            }
            CompressionMethod::Deflated => inflate(compressed, maximum, name)?,
            _ => {
                return Err(Error::new(
                    ErrorKind::Unsupported,
                    name,
                    "OCF ZIP entries must be stored or Deflate-compressed",
                ));
            }
        };

        let actual = payload.len() as u64;
        if actual != declared || crc32fast::hash(&payload) != entry.crc32() {
            return Err(invalid(
                name,
                "ZIP entry size or CRC does not match its contents",
            ));
        }
        actual_remaining -= actual;

        if index == mime_index && payload != MIME {
            return Err(invalid(
                name,
                "mimetype does not contain application/epub+zip",
            ));
        }
        if directory {
            if !payload.is_empty() {
                return Err(invalid(name, "ZIP directory entry contains data"));
            }
        } else {
            items.insert(path.to_owned(), payload);
        }
    }

    validate_prefixes(&names)?;
    Ok(items)
}

fn inflate(compressed: &[u8], maximum: u64, item: &str) -> Result<Vec<u8>, Error> {
    let mut decoder = Decompress::new(false);
    let mut payload = Vec::new();
    let mut buffer = [0; 8192];
    loop {
        let start_in = decoder.total_in();
        let start_out = decoder.total_out();
        // Allow exactly one byte past the limit so an exact-size stream can finish.
        let capacity = (maximum - start_out)
            .saturating_add(1)
            .min(buffer.len() as u64);
        let status = decoder
            .decompress(
                &compressed[start_in as usize..],
                &mut buffer[..capacity as usize],
                FlushDecompress::None,
            )
            .map_err(|error| invalid(item, format!("invalid Deflate stream: {error}")))?;

        if decoder.total_out() > maximum {
            return Err(limit(item, "actual expansion exceeds the configured limit"));
        }
        let written = (decoder.total_out() - start_out) as usize;
        payload.extend_from_slice(&buffer[..written]);
        if status == Status::StreamEnd {
            if decoder.total_in() != compressed.len() as u64 {
                return Err(invalid(item, "trailing bytes after Deflate stream"));
            }
            return Ok(payload);
        }
        if decoder.total_in() == start_in && written == 0 {
            return Err(invalid(item, "incomplete Deflate stream"));
        }
    }
}

fn header_name(bytes: &[u8], start: u64, fixed_size: u64, name_length_at: u64) -> Option<&[u8]> {
    let length_bytes = slice(bytes, start.checked_add(name_length_at)?, 2)?;
    let length = u16::from_le_bytes(length_bytes.try_into().ok()?);
    slice(bytes, start.checked_add(fixed_size)?, u64::from(length))
}

fn slice(bytes: &[u8], start: u64, size: u64) -> Option<&[u8]> {
    let end = usize::try_from(start.checked_add(size)?).ok()?;
    bytes.get(usize::try_from(start).ok()?..end)
}

fn folded_path(path: &str) -> String {
    let normalizer = DecomposingNormalizer::new_nfd();
    let decomposed = normalizer.normalize(path);
    let folded = CaseMapper::new().fold_string(decomposed.as_ref());
    // Sort parents immediately before their descendants, including names such as a and a-.
    folded.replace('/', "\0")
}

fn validate_prefixes(names: &BTreeMap<String, (String, bool)>) -> Result<(), Error> {
    let mut previous: Option<(&str, &str, bool)> = None;
    for (key, (path, directory)) in names {
        if let Some((prev_key, prev_path, prev_directory)) = previous {
            let normalized = prev_key.split('\0').zip(key.split('\0'));
            let original = prev_path.split('/').zip(path.split('/'));
            for ((left, right), (left_name, right_name)) in normalized.zip(original) {
                if left != right {
                    break;
                }
                if left_name != right_name {
                    return Err(invalid(path, "duplicate normalized OCF directory"));
                }
            }
            if !prev_directory
                && let Some(suffix) = key.strip_prefix(prev_key)
                && suffix.starts_with('\0')
            {
                return Err(invalid(path, "OCF file is also used as a directory"));
            }
        }
        previous = Some((key, path, *directory));
    }
    Ok(())
}

fn valid_segment(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 255
        && !name.ends_with('.')
        && !name.chars().any(|character| {
            character.is_control()
                || matches!(
                    character,
                    '/' | '"' | '*' | ':' | '<' | '>' | '?' | '\\' | '|'
                )
                || matches!(
                    u32::from(character),
                    0xE000..=0xF8FF | 0xFDD0..=0xFDEF | 0xFFF0..=0xFFFF | 0xF0000..=0x10FFFF
                )
                || u32::from(character) & 0xFFFF >= 0xFFFE
        })
}

fn valid_path(path: &str) -> bool {
    path.len() <= usize::from(u16::MAX) && path.split('/').all(valid_segment)
}

pub(crate) fn resolve_uri(base: &str, href: &str) -> Result<Target, Error> {
    let href = href.trim_matches(|character: char| character.is_ascii_whitespace());
    let (path_and_query, fragment) = match href.split_once('#') {
        Some((before, fragment)) => (before, Some(fragment)),
        None => (href, None),
    };
    let (path, query) = match path_and_query.split_once('?') {
        Some((path, query)) => (path, Some(query)),
        None => (path_and_query, None),
    };
    let first_segment = path.split('/').next().unwrap_or_default();
    if path.starts_with("//") || has_scheme(first_segment) {
        return Err(Error::new(
            ErrorKind::Unsupported,
            base,
            "external URL is unavailable",
        ));
    }
    if path.starts_with('/') || (!base.is_empty() && !valid_path(base)) {
        return Err(invalid(base, "absolute or invalid OCF path"));
    }
    if let Some(query) = query {
        decode_percent(query).ok_or_else(|| invalid(base, "invalid URL query"))?;
    }
    let fragment = fragment
        .map(|part| {
            decode_percent(part)
                .map(Cow::into_owned)
                .ok_or_else(|| invalid(base, "invalid URL fragment"))
        })
        .transpose()?;

    if path.is_empty() {
        if base.is_empty() {
            return Err(invalid(base, "URL must resolve to a file"));
        }
        return Ok(Target {
            path: base.into(),
            fragment,
        });
    }

    let mut segments = base.rsplit_once('/').map_or_else(Vec::new, |(parent, _)| {
        parent.split('/').map(Cow::Borrowed).collect()
    });
    let mut components = path.split('/').peekable();
    while let Some(segment) = components.next() {
        let decoded =
            decode_percent(segment).ok_or_else(|| invalid(base, "invalid URL path encoding"))?;
        match decoded.as_ref() {
            "." | ".." if components.peek().is_none() => {
                return Err(invalid(base, "URL must resolve to a file"));
            }
            "." => {}
            ".." => {
                segments
                    .pop()
                    .ok_or_else(|| invalid(base, "URL escapes the OCF container"))?;
            }
            name if valid_segment(name) => segments.push(decoded),
            _ => return Err(invalid(base, "invalid OCF URL path segment")),
        }
    }

    let path = segments.join("/");
    if path.len() > usize::from(u16::MAX) {
        return Err(invalid(base, "OCF URL path is too long"));
    }
    Ok(Target { path, fragment })
}

fn has_scheme(segment: &str) -> bool {
    let Some((scheme, _)) = segment.split_once(':') else {
        return false;
    };
    let mut bytes = scheme.bytes();
    bytes
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic())
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.'))
}

pub(crate) fn decode_percent(text: &str) -> Option<Cow<'_, str>> {
    if text.chars().any(char::is_control) {
        return None;
    }
    if !text.contains('%') {
        return Some(Cow::Borrowed(text));
    }

    let mut bytes = text.bytes();
    let mut decoded = Vec::with_capacity(text.len());
    while let Some(byte) = bytes.next() {
        decoded.push(if byte == b'%' {
            let high = char::from(bytes.next()?).to_digit(16)?;
            let low = char::from(bytes.next()?).to_digit(16)?;
            (high * 16 + low) as u8
        } else {
            byte
        });
    }
    let decoded = String::from_utf8(decoded).ok()?;
    if decoded.chars().any(char::is_control) {
        return None;
    }
    Some(Cow::Owned(decoded))
}

fn invalid(item: &str, message: impl Into<String>) -> Error {
    Error::new(ErrorKind::Invalid, item, message)
}

fn limit(item: &str, message: impl Into<String>) -> Error {
    Error::new(ErrorKind::ResourceLimit, item, message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};
    use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

    const MIME: &[u8] = b"application/epub+zip";
    const PAYLOAD: &[u8] = &[b'x'; 65];

    fn archive(files: &[(&str, &[u8], CompressionMethod)]) -> Vec<u8> {
        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, content, method) in files {
            let options = SimpleFileOptions::default().compression_method(*method);
            writer.start_file(*name, options).unwrap();
            writer.write_all(content).unwrap();
        }
        writer.finish().unwrap().into_inner()
    }

    fn example_archive() -> Vec<u8> {
        archive(&[
            ("mimetype", MIME, CompressionMethod::Stored),
            ("OEBPS/章.xhtml", PAYLOAD, CompressionMethod::Deflated),
        ])
    }

    fn limits(bytes: &[u8]) -> Limits {
        Limits {
            entries: 2,
            input_bytes: bytes.len(),
            expanded_bytes: (MIME.len() + PAYLOAD.len()) as u64,
            entry_bytes: PAYLOAD.len() as u64,
        }
    }

    fn assert_limit(error: Error, item: &str) {
        assert!(matches!(error.kind, ErrorKind::ResourceLimit));
        assert_eq!(error.item.as_deref(), Some(item));
    }

    #[test]
    fn adr0001_i2_limit_accepts_exact_boundaries() {
        let bytes = example_archive();
        let entries = read_archive(&bytes, limits(&bytes)).unwrap();
        assert_eq!(entries["mimetype"], MIME);
        assert_eq!(entries["OEBPS/章.xhtml"], PAYLOAD);
    }

    #[test]
    fn adr0001_i2_limit_rejects_declared_sizes_and_counts() {
        let bytes = example_archive();
        let mut boundary = limits(&bytes);
        boundary.entry_bytes -= 1;
        assert_limit(
            read_archive(&bytes, boundary).unwrap_err(),
            "OEBPS/章.xhtml",
        );
        boundary = limits(&bytes);
        boundary.expanded_bytes -= 1;
        assert_limit(
            read_archive(&bytes, boundary).unwrap_err(),
            "OEBPS/章.xhtml",
        );
        boundary = limits(&bytes);
        boundary.input_bytes -= 1;
        assert_limit(read_archive(&bytes, boundary).unwrap_err(), "archive");
        boundary = limits(&bytes);
        boundary.entries -= 1;
        assert_limit(
            read_archive(&bytes, boundary).unwrap_err(),
            "OEBPS/章.xhtml",
        );
    }

    #[test]
    fn adr0001_i2_limit_bounds_actual_expansion_when_declared_size_is_smaller() {
        let mut bytes = example_archive();
        let (local, central) = {
            let reader = ZipArchive::new(Cursor::new(bytes.as_slice())).unwrap();
            let entry = reader.by_index_data(1).unwrap();
            (
                entry.header_start() as usize,
                entry.central_header_start() as usize,
            )
        };
        bytes[local + 22..local + 26].copy_from_slice(&32u32.to_le_bytes());
        bytes[central + 24..central + 28].copy_from_slice(&32u32.to_le_bytes());

        let mut boundary = limits(&bytes);
        boundary.entry_bytes -= 1;
        assert_limit(
            read_archive(&bytes, boundary).unwrap_err(),
            "OEBPS/章.xhtml",
        );
        assert!(matches!(
            read_archive(&bytes, limits(&bytes)).unwrap_err().kind,
            ErrorKind::Invalid
        ));
    }

    #[test]
    fn adr0001_i2_rejects_bad_mimetype_and_archive_paths() {
        use CompressionMethod::{Deflated, Stored};

        for files in [
            vec![("mimetype", MIME, Deflated)],
            vec![("mimetype", b"application/epub+zip\n", Stored)],
            vec![("book", b"body", Stored), ("mimetype", MIME, Stored)],
            vec![("mimetype", MIME, Stored), ("/book", b"body", Stored)],
            vec![("mimetype", MIME, Stored), ("../book", b"body", Stored)],
            vec![("mimetype", MIME, Stored), ("a/../book", b"body", Stored)],
            vec![("mimetype", MIME, Stored), ("a//book", b"body", Stored)],
            vec![("mimetype", MIME, Stored), ("a\\book", b"body", Stored)],
            vec![
                ("mimetype", MIME, Stored),
                ("a", b"file", Stored),
                ("a/b", b"body", Stored),
            ],
        ] {
            let bytes = archive(&files);
            assert!(matches!(
                read_archive(&bytes, Limits::default()).unwrap_err().kind,
                ErrorKind::Invalid
            ));
        }

        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
        let options = SimpleFileOptions::default().compression_method(Stored);
        writer.start_file("mimetype", options).unwrap();
        writer.write_all(MIME).unwrap();
        writer.add_symlink("path", "file", options).unwrap();
        let bytes = writer.finish().unwrap().into_inner();
        assert!(matches!(
            read_archive(&bytes, Limits::default()).unwrap_err().kind,
            ErrorKind::Invalid
        ));
    }

    #[test]
    fn adr0001_i2_rejects_normalized_name_and_directory_collisions() {
        for (left, right) in [
            ("OEBPS/café.xhtml", "OEBPS/cafe\u{0301}.xhtml"),
            ("OEBPS/Straße.xhtml", "OEBPS/STRASSE.xhtml"),
            ("OEBPS/chapter.xhtml", "oebps/notes.xhtml"),
        ] {
            let bytes = archive(&[
                ("mimetype", MIME, CompressionMethod::Stored),
                (left, b"chapter", CompressionMethod::Stored),
                (right, b"notes", CompressionMethod::Stored),
            ]);
            assert!(
                matches!(
                    read_archive(&bytes, Limits::default()).unwrap_err().kind,
                    ErrorKind::Invalid
                ),
                "{left} and {right}"
            );
        }
    }

    #[test]
    fn adr0001_i1_resolves_percent_encoding_and_fragments_once() {
        let target = resolve_uri(
            "EPUB/text/一.xhtml",
            "../notes/%E6%B3%A8%252F.xhtml?x=1#%E6%B3%A8",
        )
        .unwrap();
        assert_eq!(target.path, "EPUB/notes/注%2F.xhtml");
        assert_eq!(target.fragment.as_deref(), Some("注"));
        assert_eq!(resolve_uri("a.xhtml", "#note").unwrap().path, "a.xhtml");
        assert_eq!(resolve_uri("", "book.opf").unwrap().path, "book.opf");
        assert_eq!(resolve_uri("a/b", "%2E%2E/book").unwrap().path, "book");
    }

    #[test]
    fn adr0001_i1_rejects_navigation_outside_container() {
        for href in [
            "../a", "%2e%2e/a", "/a", "a%2fb", "a%5cb", "%ff", "%zz", "a//b", "a\\b",
        ] {
            assert!(
                matches!(
                    resolve_uri("book.opf", href).unwrap_err().kind,
                    ErrorKind::Invalid
                ),
                "{href}"
            );
        }
        for href in [
            "https://example.test/a",
            "//example.test/a",
            "javascript:noop",
        ] {
            assert!(
                matches!(
                    resolve_uri("book.opf", href).unwrap_err().kind,
                    ErrorKind::Unsupported
                ),
                "{href}"
            );
        }
    }
}
