use megillah::{
    ErrorKind, Limits, NavigationSource, PackageVersion, Reader, RenderSettings, Resume, Target,
    open,
};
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

fn zip_entries(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in entries {
        zip.start_file(
            *name,
            SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
        )
        .unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

const EPUB2_OPF: &str = r#"<package xmlns="http://www.idpf.org/2007/opf" version="2.0" unique-identifier="identifier">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
    <dc:identifier id="identifier">urn:megillah:test:epub2</dc:identifier>
    <dc:title>EPUB 2 Edition</dc:title>
    <dc:creator>Author Two</dc:creator>
    <dc:language>ja</dc:language>
  </metadata>
  <manifest>
    <item id="ncx" href="toc.ncx" media-type="application/x-dtbncx+xml"/>
    <item id="main" href="main.xhtml" media-type="application/xhtml+xml"/>
    <item id="note" href="note.xhtml" media-type="application/xhtml+xml"/>
    <item id="img" href="images/cover.png" media-type="image/png"/>
  </manifest>
  <spine toc="ncx"><itemref idref="main"/><itemref idref="note"/></spine>
</package>"#;

const EPUB2_NCX: &str = r#"<ncx xmlns="http://www.daisy.org/z3986/2005/ncx/" version="2005-1">
  <head><meta name="dtb:uid" content="urn:megillah:test:epub2"/></head>
  <docTitle><text>EPUB 2 Edition</text></docTitle>
  <navMap>
    <navPoint id="p1" playOrder="1">
      <navLabel><text>  Part   One  </text></navLabel>
      <content src="main.xhtml#start"/>
      <navPoint id="p1-1" playOrder="2">
        <navLabel><text>Notes</text></navLabel>
        <content src="note.xhtml#note"/>
      </navPoint>
    </navPoint>
  </navMap>
</ncx>"#;

const EPUB2_MAIN: &str = r#"<html xmlns="http://www.w3.org/1999/xhtml">
  <head><title>Main</title></head>
  <body>
    <p id="start">本文<img src="images/cover.png" alt="Cover"/><a href="note.xhtml#note">注へ</a>。</p>
  </body>
</html>"#;

// 1x1 transparent PNG.
const TINY_PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4,
    0x89, 0x00, 0x00, 0x00, 0x0a, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0x00, 0x01, 0x00, 0x00,
    0x05, 0x00, 0x01, 0x0d, 0x0a, 0x2d, 0xb4, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae,
    0x42, 0x60, 0x82,
];

fn epub2_bytes() -> Vec<u8> {
    zip_entries(&[
        ("mimetype", b"application/epub+zip"),
        ("META-INF/container.xml", CONTAINER.as_bytes()),
        ("EPUB/book.opf", EPUB2_OPF.as_bytes()),
        ("EPUB/toc.ncx", EPUB2_NCX.as_bytes()),
        ("EPUB/main.xhtml", EPUB2_MAIN.as_bytes()),
        ("EPUB/note.xhtml", NOTE.as_bytes()),
        ("EPUB/images/cover.png", TINY_PNG),
    ])
}

fn epub3_compat_ncx_only_bytes() -> Vec<u8> {
    let opf = EPUB2_OPF.replace("version=\"2.0\"", "version=\"3.0\"");
    zip_entries(&[
        ("mimetype", b"application/epub+zip"),
        ("META-INF/container.xml", CONTAINER.as_bytes()),
        ("EPUB/book.opf", opf.as_bytes()),
        ("EPUB/toc.ncx", EPUB2_NCX.as_bytes()),
        ("EPUB/main.xhtml", EPUB2_MAIN.as_bytes()),
        ("EPUB/note.xhtml", NOTE.as_bytes()),
        ("EPUB/images/cover.png", TINY_PNG),
    ])
}

fn nested_ncx(depth: usize) -> String {
    let mut xml = String::from(
        r#"<ncx xmlns="http://www.daisy.org/z3986/2005/ncx/" version="2005-1"><navMap>"#,
    );
    for i in 0..depth {
        xml.push_str(&format!(
            r#"<navPoint id="p{i}"><navLabel><text>Item {i}</text></navLabel><content src="main.xhtml"/>"#
        ));
    }
    for _ in 0..depth {
        xml.push_str("</navPoint>");
    }
    xml.push_str("</navMap></ncx>");
    xml
}

#[test]
fn adr0014_i1_opens_epub2_ncx_without_conversion() {
    let bytes = epub2_bytes();
    let book = open(&bytes, Limits::default()).unwrap();
    assert_eq!(book.package_version(), PackageVersion::Epub2);
    assert_eq!(book.navigation_source(), NavigationSource::Ncx);
    assert_eq!(book.chapter_count(), 2);
    assert_eq!(book.chapter_path(0), Some("EPUB/main.xhtml"));
    assert_eq!(book.chapter_path(1), Some("EPUB/note.xhtml"));
    assert_eq!(book.contents().len(), 1);
    let top = &book.contents()[0];
    assert_eq!(top.label, "Part One");
    assert_eq!(
        top.target,
        Some(Target {
            path: "EPUB/main.xhtml".into(),
            fragment: Some("start".into()),
        })
    );
    assert_eq!(top.children.len(), 1);
    assert_eq!(top.children[0].label, "Notes");
    assert_eq!(
        top.children[0].target,
        Some(Target {
            path: "EPUB/note.xhtml".into(),
            fragment: Some("note".into()),
        })
    );
}

#[test]
fn adr0014_i1_rejects_unsupported_package_versions() {
    for opf in [
        EPUB2_OPF.replace("version=\"2.0\"", "version=\"1.0\""),
        EPUB2_OPF.replace("version=\"2.0\"", "version=\"4.0\""),
        EPUB2_OPF.replace("version=\"2.0\"", ""),
    ] {
        let bytes = zip_entries(&[
            ("mimetype", b"application/epub+zip"),
            ("META-INF/container.xml", CONTAINER.as_bytes()),
            ("EPUB/book.opf", opf.as_bytes()),
            ("EPUB/toc.ncx", EPUB2_NCX.as_bytes()),
            ("EPUB/main.xhtml", EPUB2_MAIN.as_bytes()),
            ("EPUB/note.xhtml", NOTE.as_bytes()),
            ("EPUB/images/cover.png", TINY_PNG),
        ]);
        assert_eq!(
            open(&bytes, Limits::default()).unwrap_err().kind,
            ErrorKind::Unsupported
        );
    }
}

#[test]
fn adr0014_i2_prefers_nav_over_ncx_and_falls_back_to_ncx() {
    let both_opf = PACKAGE
        .replace(
            "</manifest>",
            r#"  <item id="ncx" href="toc.ncx" media-type="application/x-dtbncx+xml"/>
  </manifest>"#,
        )
        .replace("<spine>", r#"<spine toc="ncx">"#);
    let both_bytes = zip_entries(&[
        ("mimetype", b"application/epub+zip"),
        ("META-INF/container.xml", CONTAINER.as_bytes()),
        ("EPUB/book.opf", both_opf.as_bytes()),
        ("EPUB/nav.xhtml", NAV.as_bytes()),
        ("EPUB/toc.ncx", EPUB2_NCX.as_bytes()),
        ("EPUB/main.xhtml", CHAPTER.as_bytes()),
        ("EPUB/note.xhtml", NOTE.as_bytes()),
    ]);
    let both_book = open(&both_bytes, Limits::default()).unwrap();
    assert_eq!(both_book.package_version(), PackageVersion::Epub3);
    assert_eq!(both_book.navigation_source(), NavigationSource::Nav);
    assert_eq!(both_book.contents()[0].label, "本文");

    let ncx_only = open(&epub3_compat_ncx_only_bytes(), Limits::default()).unwrap();
    assert_eq!(ncx_only.package_version(), PackageVersion::Epub3);
    assert_eq!(ncx_only.navigation_source(), NavigationSource::Ncx);
    assert_eq!(ncx_only.contents()[0].label, "Part One");

    let neither_opf = PACKAGE.replace(r#" properties="nav""#, "");
    let neither_bytes = zip_entries(&[
        ("mimetype", b"application/epub+zip"),
        ("META-INF/container.xml", CONTAINER.as_bytes()),
        ("EPUB/book.opf", neither_opf.as_bytes()),
        ("EPUB/nav.xhtml", NAV.as_bytes()),
        ("EPUB/main.xhtml", CHAPTER.as_bytes()),
        ("EPUB/note.xhtml", NOTE.as_bytes()),
    ]);
    assert_eq!(
        open(&neither_bytes, Limits::default()).unwrap_err().kind,
        ErrorKind::Invalid
    );

    let epub2_no_toc = EPUB2_OPF.replace(r#" toc="ncx""#, "");
    let epub2_no_toc_bytes = zip_entries(&[
        ("mimetype", b"application/epub+zip"),
        ("META-INF/container.xml", CONTAINER.as_bytes()),
        ("EPUB/book.opf", epub2_no_toc.as_bytes()),
        ("EPUB/toc.ncx", EPUB2_NCX.as_bytes()),
        ("EPUB/main.xhtml", EPUB2_MAIN.as_bytes()),
        ("EPUB/note.xhtml", NOTE.as_bytes()),
        ("EPUB/images/cover.png", TINY_PNG),
    ]);
    assert_eq!(
        open(&epub2_no_toc_bytes, Limits::default())
            .unwrap_err()
            .kind,
        ErrorKind::Invalid
    );

    let missing_toc_opf = EPUB2_OPF.replace(r#"toc="ncx""#, r#"toc="missing""#);
    let missing_toc_bytes = zip_entries(&[
        ("mimetype", b"application/epub+zip"),
        ("META-INF/container.xml", CONTAINER.as_bytes()),
        ("EPUB/book.opf", missing_toc_opf.as_bytes()),
        ("EPUB/toc.ncx", EPUB2_NCX.as_bytes()),
        ("EPUB/main.xhtml", EPUB2_MAIN.as_bytes()),
        ("EPUB/note.xhtml", NOTE.as_bytes()),
        ("EPUB/images/cover.png", TINY_PNG),
    ]);
    assert_eq!(
        open(&missing_toc_bytes, Limits::default())
            .unwrap_err()
            .kind,
        ErrorKind::Missing
    );

    let wrong_media_opf = EPUB2_OPF.replace("application/x-dtbncx+xml", "application/xml");
    let wrong_media_bytes = zip_entries(&[
        ("mimetype", b"application/epub+zip"),
        ("META-INF/container.xml", CONTAINER.as_bytes()),
        ("EPUB/book.opf", wrong_media_opf.as_bytes()),
        ("EPUB/toc.ncx", EPUB2_NCX.as_bytes()),
        ("EPUB/main.xhtml", EPUB2_MAIN.as_bytes()),
        ("EPUB/note.xhtml", NOTE.as_bytes()),
        ("EPUB/images/cover.png", TINY_PNG),
    ]);
    assert_eq!(
        open(&wrong_media_bytes, Limits::default())
            .unwrap_err()
            .kind,
        ErrorKind::Invalid
    );

    let remote_ncx_opf = EPUB2_OPF.replace(
        r#"href="toc.ncx""#,
        r#"href="https://example.invalid/toc.ncx""#,
    );
    let remote_ncx_bytes = zip_entries(&[
        ("mimetype", b"application/epub+zip"),
        ("META-INF/container.xml", CONTAINER.as_bytes()),
        ("EPUB/book.opf", remote_ncx_opf.as_bytes()),
        ("EPUB/main.xhtml", EPUB2_MAIN.as_bytes()),
        ("EPUB/note.xhtml", NOTE.as_bytes()),
        ("EPUB/images/cover.png", TINY_PNG),
    ]);
    assert_eq!(
        open(&remote_ncx_bytes, Limits::default()).unwrap_err().kind,
        ErrorKind::Unsupported
    );
}

#[test]
fn adr0014_i3_ncx_depth_spine_target_and_resource_limits() {
    let ok_128 = nested_ncx(128);
    let ok_bytes = zip_entries(&[
        ("mimetype", b"application/epub+zip"),
        ("META-INF/container.xml", CONTAINER.as_bytes()),
        ("EPUB/book.opf", EPUB2_OPF.as_bytes()),
        ("EPUB/toc.ncx", ok_128.as_bytes()),
        ("EPUB/main.xhtml", EPUB2_MAIN.as_bytes()),
        ("EPUB/note.xhtml", NOTE.as_bytes()),
        ("EPUB/images/cover.png", TINY_PNG),
    ]);
    assert!(open(&ok_bytes, Limits::default()).is_ok());

    let too_deep_129 = nested_ncx(129);
    let deep_bytes = zip_entries(&[
        ("mimetype", b"application/epub+zip"),
        ("META-INF/container.xml", CONTAINER.as_bytes()),
        ("EPUB/book.opf", EPUB2_OPF.as_bytes()),
        ("EPUB/toc.ncx", too_deep_129.as_bytes()),
        ("EPUB/main.xhtml", EPUB2_MAIN.as_bytes()),
        ("EPUB/note.xhtml", NOTE.as_bytes()),
        ("EPUB/images/cover.png", TINY_PNG),
    ]);
    assert_eq!(
        open(&deep_bytes, Limits::default()).unwrap_err().kind,
        ErrorKind::ResourceLimit
    );

    let empty_nav_map =
        r#"<ncx xmlns="http://www.daisy.org/z3986/2005/ncx/" version="2005-1"><navMap/></ncx>"#;
    let empty_bytes = zip_entries(&[
        ("mimetype", b"application/epub+zip"),
        ("META-INF/container.xml", CONTAINER.as_bytes()),
        ("EPUB/book.opf", EPUB2_OPF.as_bytes()),
        ("EPUB/toc.ncx", empty_nav_map.as_bytes()),
        ("EPUB/main.xhtml", EPUB2_MAIN.as_bytes()),
        ("EPUB/note.xhtml", NOTE.as_bytes()),
        ("EPUB/images/cover.png", TINY_PNG),
    ]);
    assert_eq!(
        open(&empty_bytes, Limits::default()).unwrap_err().kind,
        ErrorKind::Invalid
    );

    let outside_ncx = EPUB2_NCX.replace("note.xhtml#note", "images/cover.png");
    let outside_bytes = zip_entries(&[
        ("mimetype", b"application/epub+zip"),
        ("META-INF/container.xml", CONTAINER.as_bytes()),
        ("EPUB/book.opf", EPUB2_OPF.as_bytes()),
        ("EPUB/toc.ncx", outside_ncx.as_bytes()),
        ("EPUB/main.xhtml", EPUB2_MAIN.as_bytes()),
        ("EPUB/note.xhtml", NOTE.as_bytes()),
        ("EPUB/images/cover.png", TINY_PNG),
    ]);
    assert_eq!(
        open(&outside_bytes, Limits::default()).unwrap_err().kind,
        ErrorKind::Invalid
    );

    let small_limit = Limits {
        entry_bytes: 64,
        ..Limits::default()
    };
    assert_eq!(
        open(&epub2_bytes(), small_limit).unwrap_err().kind,
        ErrorKind::ResourceLimit
    );
}

#[test]
fn adr0014_i4_rejects_external_entities_encryption_and_fixed_layout_on_epub2() {
    let dtd_ncx = format!(r#"<!DOCTYPE ncx SYSTEM "https://example.invalid/ncx.dtd">{EPUB2_NCX}"#);
    let dtd_bytes = zip_entries(&[
        ("mimetype", b"application/epub+zip"),
        ("META-INF/container.xml", CONTAINER.as_bytes()),
        ("EPUB/book.opf", EPUB2_OPF.as_bytes()),
        ("EPUB/toc.ncx", dtd_ncx.as_bytes()),
        ("EPUB/main.xhtml", EPUB2_MAIN.as_bytes()),
        ("EPUB/note.xhtml", NOTE.as_bytes()),
        ("EPUB/images/cover.png", TINY_PNG),
    ]);
    assert_eq!(
        open(&dtd_bytes, Limits::default()).unwrap_err().kind,
        ErrorKind::Unsupported
    );

    let enc_bytes = zip_entries(&[
        ("mimetype", b"application/epub+zip"),
        ("META-INF/container.xml", CONTAINER.as_bytes()),
        ("META-INF/encryption.xml", b"<encryption/>"),
        ("EPUB/book.opf", EPUB2_OPF.as_bytes()),
        ("EPUB/toc.ncx", EPUB2_NCX.as_bytes()),
        ("EPUB/main.xhtml", EPUB2_MAIN.as_bytes()),
        ("EPUB/note.xhtml", NOTE.as_bytes()),
        ("EPUB/images/cover.png", TINY_PNG),
    ]);
    assert_eq!(
        open(&enc_bytes, Limits::default()).unwrap_err().kind,
        ErrorKind::Unsupported
    );

    let fixed_opf = EPUB2_OPF.replace(
        "</metadata>",
        r#"  <meta property="rendition:layout">pre-paginated</meta>
  </metadata>"#,
    );
    let fixed_bytes = zip_entries(&[
        ("mimetype", b"application/epub+zip"),
        ("META-INF/container.xml", CONTAINER.as_bytes()),
        ("EPUB/book.opf", fixed_opf.as_bytes()),
        ("EPUB/toc.ncx", EPUB2_NCX.as_bytes()),
        ("EPUB/main.xhtml", EPUB2_MAIN.as_bytes()),
        ("EPUB/note.xhtml", NOTE.as_bytes()),
        ("EPUB/images/cover.png", TINY_PNG),
    ]);
    assert_eq!(
        open(&fixed_bytes, Limits::default()).unwrap_err().kind,
        ErrorKind::Unsupported
    );

    let xml_base_ncx = EPUB2_NCX.replace("<ncx ", r#"<ncx xml:base="https://example.invalid/" "#);
    let xml_base_bytes = zip_entries(&[
        ("mimetype", b"application/epub+zip"),
        ("META-INF/container.xml", CONTAINER.as_bytes()),
        ("EPUB/book.opf", EPUB2_OPF.as_bytes()),
        ("EPUB/toc.ncx", xml_base_ncx.as_bytes()),
        ("EPUB/main.xhtml", EPUB2_MAIN.as_bytes()),
        ("EPUB/note.xhtml", NOTE.as_bytes()),
        ("EPUB/images/cover.png", TINY_PNG),
    ]);
    assert_eq!(
        open(&xml_base_bytes, Limits::default()).unwrap_err().kind,
        ErrorKind::Unsupported
    );

    let remote_font_opf = EPUB2_OPF.replace(
        "</manifest>",
        r#"  <item id="font" href="https://example.invalid/font.woff2" media-type="font/woff2"/>
  </manifest>"#,
    );
    let scripted_main = EPUB2_MAIN.replace("</body>", r#"<script>alert(1)</script></body>"#);
    let offline_bytes = zip_entries(&[
        ("mimetype", b"application/epub+zip"),
        ("META-INF/container.xml", CONTAINER.as_bytes()),
        ("EPUB/book.opf", remote_font_opf.as_bytes()),
        ("EPUB/toc.ncx", EPUB2_NCX.as_bytes()),
        ("EPUB/main.xhtml", scripted_main.as_bytes()),
        ("EPUB/note.xhtml", NOTE.as_bytes()),
        ("EPUB/images/cover.png", TINY_PNG),
    ]);
    let offline_book = open(&offline_bytes, Limits::default()).unwrap();
    assert!(
        offline_book
            .resource("https://example.invalid/font.woff2")
            .is_none()
    );
    let reader = Reader::new(offline_book);
    let doc = reader.document().unwrap();
    assert!(!doc.contains("<script"));
}

#[test]
fn adr0014_i5_preserves_position_across_settings_and_isolates_editions() {
    let epub2 = open(&epub2_bytes(), Limits::default()).unwrap();
    let mut reader2 = Reader::new(epub2);
    assert!(reader2.record_position(Some("start"), 3));
    let pos2 = reader2.position().clone();
    reader2.set_settings(RenderSettings {
        vertical: true,
        font_size: 26,
    });
    assert_eq!(reader2.position(), &pos2);

    let epub3_compat = open(&epub3_compat_ncx_only_bytes(), Limits::default()).unwrap();
    let mut reader3 = Reader::new(epub3_compat);
    assert_eq!(reader3.restore(&pos2), Resume::DifferentEdition);
}

#[test]
fn adr0014_a1_epub2_ncx_chapters_images_and_links() {
    let book = open(&epub2_bytes(), Limits::default()).unwrap();
    assert!(book.resource("EPUB/images/cover.png").is_some());
    let entry_target = book.contents()[0].target.clone().unwrap();
    let mut reader = Reader::new(book);
    reader.open_target(entry_target).unwrap();
    let rendered = reader.render().unwrap();
    assert!(rendered.body.contains("本文"));
    assert!(rendered.body.contains("<img"));

    reader.follow("note.xhtml#note").unwrap();
    assert_eq!(reader.position().spine_index, 1);
    assert_eq!(reader.position().element_id.as_deref(), Some("note"));
    assert!(reader.render().unwrap().body.contains("脚注"));

    assert!(reader.back());
    assert_eq!(reader.position().spine_index, 0);
    assert_eq!(reader.position().element_id.as_deref(), Some("start"));
}

#[test]
fn adr0014_a2_epub3_compat_ncx_only_package() {
    let book = open(&epub3_compat_ncx_only_bytes(), Limits::default()).unwrap();
    assert_eq!(book.package_version(), PackageVersion::Epub3);
    assert_eq!(book.navigation_source(), NavigationSource::Ncx);
    assert_eq!(book.contents()[0].label, "Part One");
    let reader = Reader::new(book);
    assert!(reader.render().unwrap().body.contains("本文"));
}

#[test]
fn adr0014_a3_layout_changes_preserve_reading_position() {
    for bytes in [epub2_bytes(), epub3_compat_ncx_only_bytes()] {
        let mut reader = Reader::new(open(&bytes, Limits::default()).unwrap());
        assert!(reader.record_position(Some("start"), 3));
        reader.set_settings(RenderSettings {
            vertical: true,
            font_size: 28,
        });
        let _ = reader.render().unwrap();
        assert_eq!(reader.position().spine_index, 0);
        assert_eq!(reader.position().element_id.as_deref(), Some("start"));
        assert_eq!(reader.position().utf8_offset, 3);
    }
}
