use megillah::{Limits, Reader, RenderSettings, Resume, Target, open};
use std::io::{Cursor, Write};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

const CONTAINER: &str = r#"<?xml version="1.0"?>
<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
  <rootfiles><rootfile full-path="EPUB/book.opf" media-type="application/oebps-package+xml"/></rootfiles>
</container>"#;
const PACKAGE: &str = r#"<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="identifier">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
    <dc:identifier id="identifier">urn:megillah:test:reading</dc:identifier><dc:title>Navigation</dc:title>
    <dc:language>ja</dc:language><meta property="dcterms:modified">2026-12-13T00:00:00Z</meta>
  </metadata>
  <manifest>
    <item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>
    <item id="main" href="main.xhtml" media-type="application/xhtml+xml"/>
    <item id="note" href="note.xhtml" media-type="application/xhtml+xml"/>
  </manifest>
  <spine><itemref idref="main"/><itemref idref="note"/></spine>
</package>"#;
const NAV: &str = r#"<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops">
  <head><title>Contents</title></head>
  <body><nav epub:type="toc"><h1>Contents</h1><ol>
    <li><a href="main.xhtml#start">本文</a></li><li><a href="note.xhtml#note">注</a></li>
  </ol></nav></body>
</html>"#;
const CHAPTER: &str = r#"<html xmlns="http://www.w3.org/1999/xhtml">
  <head><title>Chapter</title></head><body>
    <p id="start"><ruby>注<rt>ちゅう</rt></ruby>へ<a href="note.xhtml#note">進む</a>。</p>
    <math xmlns="http://www.w3.org/1998/Math/MathML"><mi>x</mi></math>
  </body>
</html>"#;
const NOTE: &str = r#"<html xmlns="http://www.w3.org/1999/xhtml">
  <head><title>Note</title></head><body><p id="note">脚注<a href="main.xhtml#start">戻る</a>。</p></body>
</html>"#;

fn epub(note: &str) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, text) in [
        ("mimetype", "application/epub+zip"),
        ("META-INF/container.xml", CONTAINER),
        ("EPUB/book.opf", PACKAGE),
        ("EPUB/nav.xhtml", NAV),
        ("EPUB/main.xhtml", CHAPTER),
        ("EPUB/note.xhtml", note),
    ] {
        zip.start_file(
            name,
            SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
        )
        .unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

#[test]
fn adr0001_i1_hosts_share_order_contents_and_links() {
    let bytes = epub(NOTE);
    let standalone = Reader::new(open(&bytes, Limits::default()).unwrap());
    let embedder = Reader::new(open(&bytes, Limits::default()).unwrap());

    assert_eq!(standalone.book().contents(), embedder.book().contents());
    assert_eq!(standalone.book().chapter_count(), 2);
    assert_eq!(standalone.book().chapter_path(0), Some("EPUB/main.xhtml"));
    assert_eq!(
        embedder
            .book()
            .resolve("EPUB/main.xhtml", "note.xhtml#note"),
        Ok(Target {
            path: "EPUB/note.xhtml".into(),
            fragment: Some("note".into()),
        })
    );
    assert_eq!(
        standalone.render().unwrap().body,
        embedder.render().unwrap().body
    );
}

#[test]
fn adr0001_a1_navigation_keeps_anchor_when_settings_change() {
    let bytes = epub(NOTE);
    let mut reader = Reader::new(open(&bytes, Limits::default()).unwrap());
    reader
        .open_target(Target {
            path: "EPUB/main.xhtml".into(),
            fragment: Some("start".into()),
        })
        .unwrap();
    reader.follow("note.xhtml#note").unwrap();
    assert_eq!(reader.position().spine_index, 1);
    assert_eq!(reader.position().element_id.as_deref(), Some("note"));

    reader.set_settings(RenderSettings {
        vertical: true,
        font_size: 24,
    });
    assert_eq!(reader.position().element_id.as_deref(), Some("note"));
    assert!(reader.render().unwrap().body.contains("脚注"));
    assert!(reader.back());
    assert_eq!(reader.position().spine_index, 0);
    assert_eq!(reader.position().element_id.as_deref(), Some("start"));
}

#[test]
fn adr0001_i1_position_resumes_only_at_valid_utf8_boundaries_of_same_edition() {
    let bytes = epub(NOTE);
    let mut reader = Reader::new(open(&bytes, Limits::default()).unwrap());
    assert!(reader.record_position(Some("start"), 3));
    let position = reader.position().clone();
    assert!(!reader.record_position(Some("start"), 1));
    assert_eq!(reader.position(), &position);
    let mut original = Reader::new(open(&bytes, Limits::default()).unwrap());
    assert_eq!(original.restore(&position), Resume::Restored);
    assert_eq!(original.position(), &position);
    let different_bytes = epub(&NOTE.replace("脚注", "別の注"));
    let mut different = Reader::new(open(&different_bytes, Limits::default()).unwrap());
    assert_eq!(different.restore(&position), Resume::DifferentEdition);
    assert_eq!(different.position().spine_index, 0);
    assert!(different.position().element_id.is_none());
}
