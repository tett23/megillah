use megillah::{Book, Error, Limits, RenderSettings, RenderedChapter, open, render_chapter};
use std::io::{Cursor, Write};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

pub const MAX_INPUT_BYTES: usize = 64 * 1024;

const LIMITS: Limits = Limits {
    entries: 128,
    input_bytes: 256 * 1024,
    expanded_bytes: 4 * 1024 * 1024,
    entry_bytes: 1024 * 1024,
};

const CONTAINER: &[u8] = br#"<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
  <rootfiles><rootfile full-path="EPUB/book.opf" media-type="application/oebps-package+xml"/></rootfiles>
</container>"#;

const PACKAGE: &[u8] =
    br#"<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="identifier">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
    <dc:identifier id="identifier">urn:megillah:test:fuzz</dc:identifier>
    <dc:title>Fuzz seed</dc:title><dc:language>en</dc:language>
    <meta property="dcterms:modified">2026-12-13T00:00:00Z</meta>
  </metadata>
  <manifest>
    <item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>
    <item id="chapter" href="chapter.xhtml" media-type="application/xhtml+xml"/>
    <item id="css" href="style.css" media-type="text/css"/>
  </manifest>
  <spine><itemref idref="chapter"/></spine>
</package>"#;

const NAV: &[u8] =
    br#"<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops">
  <head><title>Contents</title></head>
  <body><nav epub:type="toc"><h1>Contents</h1><ol>
    <li><a href="chapter.xhtml">Chapter</a></li>
  </ol></nav></body>
</html>"#;

fn make_epub(chapter: &[u8], css: &[u8]) -> Vec<u8> {
    let mut archive = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    for (path, contents) in [
        ("mimetype", b"application/epub+zip".as_slice()),
        ("META-INF/container.xml", CONTAINER),
        ("EPUB/book.opf", PACKAGE),
        ("EPUB/nav.xhtml", NAV),
        ("EPUB/chapter.xhtml", chapter),
        ("EPUB/style.css", css),
    ] {
        archive.start_file(path, options).expect("fixed entry path");
        archive.write_all(contents).expect("in-memory entry");
    }
    archive.finish().expect("in-memory archive").into_inner()
}

/// Inputs rejected by the harness itself are skipped.
pub fn open_epub(input: &[u8]) -> Option<Result<Book, Error>> {
    (input.len() <= MAX_INPUT_BYTES).then(|| open(input, LIMITS))
}

/// The first null byte separates XHTML from CSS. Without it the CSS is empty.
pub fn render_epub_chapter(input: &[u8]) -> Option<Result<[RenderedChapter; 2], Error>> {
    if input.len() > MAX_INPUT_BYTES {
        return None;
    }
    let (chapter, css) = match input.iter().position(|&byte| byte == 0) {
        Some(split) => (&input[..split], &input[split + 1..]),
        None => (input, &[][..]),
    };
    Some(open(&make_epub(chapter, css), LIMITS).and_then(|book| {
        let horizontal = render_chapter(&book, 0, RenderSettings::default())?;
        let vertical = render_chapter(
            &book,
            0,
            RenderSettings {
                vertical: true,
                ..RenderSettings::default()
            },
        )?;
        Ok([horizontal, vertical])
    }))
}

#[cfg(test)]
pub fn short_mutations(seed: &[u8]) -> impl Iterator<Item = Vec<u8>> + '_ {
    let seed = &seed[..seed.len().min(MAX_INPUT_BYTES)];
    const STEPS: usize = 30;
    std::iter::once(seed.to_vec())
        .chain(std::iter::once(Vec::new()))
        .chain((0..STEPS).filter_map(move |step| {
            let index = step * seed.len() / STEPS;
            let byte = seed.get(index)?;
            if step % 2 == 0 {
                let mut candidate = seed.to_vec();
                candidate[index] = byte ^ (1 << (step % 8));
                Some(candidate)
            } else {
                Some(seed[..index].to_vec())
            }
        }))
}
