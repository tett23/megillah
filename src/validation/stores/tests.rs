use super::images::image_pixels;
use super::publication::{MATHML, xml_location};
use super::*;
use crate::package::parse_xml;

fn png_header(width: u32, height: u32) -> Vec<u8> {
    let mut chunk = b"IHDR".to_vec();
    chunk.extend_from_slice(&width.to_be_bytes());
    chunk.extend_from_slice(&height.to_be_bytes());
    chunk.extend([8, 2, 0, 0, 0]);
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    png.extend_from_slice(&13u32.to_be_bytes());
    png.extend_from_slice(&chunk);
    png.extend_from_slice(&crc32fast::hash(&chunk).to_be_bytes());
    png
}

#[test]
fn adr0009_i3_store_rule_boundaries() {
    assert_eq!(
        image_pixels("image/png", &png_header(2_800, 2_000)),
        Some(5_600_000)
    );
    assert_eq!(
        image_pixels("image/png", &png_header(3, 1_866_667)),
        Some(5_600_001)
    );
    assert_eq!(image_pixels("image/png", &png_header(0, 2_000)), None);
    let mut corrupt = png_header(25, 50);
    corrupt[32] ^= 1;
    assert_eq!(image_pixels("image/png", &corrupt), None);
    let jpeg = [
        0xff, 0xd8, 0xff, 0xe0, 0, 4, 0x42, 0x13, 0xff, 0xc0, 0, 11, 8, 0, 20, 0, 50, 1, 1, 0x11, 0,
    ];
    assert_eq!(image_pixels("image/jpeg", &jpeg), Some(1000));
    assert_eq!(image_pixels("image/jpeg", &jpeg[..20]), None);
    assert!(kobo_size(KOBO_MAX_BYTES, Path::new("book.epub")).is_none());
    let over = kobo_size(KOBO_MAX_BYTES + 1, Path::new("book.epub")).unwrap();
    assert_eq!(over.rule, "kobo.file-size");
    assert_eq!(over.location.path.as_deref(), Some("book.epub"));
    assert!(over.message.contains("100000001"));
}

#[test]
fn adr0009_i4_partial_profile_marks_checked_and_unchecked_rules() {
    let mut report = StoreReport::new(Store::GooglePlayBooks);
    report.record("google-play-books.cover-image", Outcome::default());
    report.record(
        "google-play-books.mathml",
        Outcome {
            diagnostics: vec![],
            blocked: vec!["package entry missing".to_owned()],
        },
    );
    assert_eq!(report.checked_rules, ["google-play-books.cover-image"]);
    assert_eq!(report.unchecked_rules[0].rule, "google-play-books.mathml");
    assert_eq!(report.automatic_status, AutomaticStatus::Incomplete);
    assert!(report.preview.reference_url.contains("support.google.com"));
}

#[test]
fn adr0009_i5_store_locations_use_the_original_xml() {
    let text = "<?xml version='1.0'?><html xmlns='http://www.w3.org/1999/xhtml'>\n<body>日本語<math xmlns='http://www.w3.org/1998/Math/MathML'><mstack/></math></body></html>";
    let document = parse_xml(text, "OPS/chapter.xhtml").unwrap();
    let node = document
        .descendants()
        .find(|node| node.has_tag_name((MATHML, "mstack")))
        .unwrap();
    let location = xml_location("OPS/chapter.xhtml", &document, node.range().start);
    assert_eq!(location.path.as_deref(), Some("OPS/chapter.xhtml"));
    assert_eq!(location.line, Some(2));
    let start = text
        .lines()
        .nth(1)
        .unwrap()
        .split("<mstack")
        .next()
        .unwrap();
    assert_eq!(location.column, Some(start.chars().count() as u64 + 1));
}

#[test]
fn adr0009_i3_store_rules_continue_after_manifest_failure() {
    let items = publication::Items::from([
        (
            "META-INF/container.xml".to_owned(),
            br#"<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container" version="1.0">
            <rootfiles><rootfile full-path="EPUB/book.opf" media-type="application/oebps-package+xml"/></rootfiles>
            </container>"#
                .to_vec(),
        ),
        (
            "EPUB/book.opf".to_owned(),
            br#"<package xmlns="http://www.idpf.org/2007/opf" version="3.0"><manifest></package>"#
                .to_vec(),
        ),
    ]);
    let epubcheck = ValidationReport {
        schema_version: 2,
        checker_version: "5.3.0".to_owned(),
        counts: crate::ValidationCounts {
            error: 1,
            ..Default::default()
        },
        diagnostics: vec![crate::Diagnostic {
            code: None,
            source_code: "RSC-016".to_owned(),
            source_severity: "FATAL".to_owned(),
            source_message: "could not parse the package document".to_owned(),
            severity: DiagnosticSeverity::Error,
            message: "the package document has malformed XML".to_owned(),
            remedy: Some("Correct the XML structure"),
            locations: vec![file_location("EPUB/book.opf")],
            additional_locations: 0,
        }],
    };
    let packages = inspect_packages(items, &epubcheck).unwrap();
    let check = |store| {
        inspect_store(
            store,
            &packages,
            KOBO_MAX_BYTES + 1,
            Path::new("book.epub"),
            &epubcheck,
        )
        .unwrap()
    };
    let apple = check(Store::AppleBooks);
    assert_eq!(apple.automatic_status, AutomaticStatus::NotRun);
    assert_eq!(apple.unchecked_rules[0].rule, APPLE_PIXELS);
    assert!(apple.unchecked_rules[0].reason.contains("RSC-016"));
    assert!(apple.diagnostics.is_empty());

    let kobo = check(Store::Kobo);
    assert_eq!(kobo.automatic_status, AutomaticStatus::Failed);
    assert_eq!(kobo.checked_rules, [KOBO_SIZE]);
    assert_eq!(kobo.diagnostics[0].code, KOBO_SIZE_CODE);
}
