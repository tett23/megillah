use super::DiagnosticCode;

/// Source codes are aliases only when they identify the same cause in EPUBCheck 5.3.0.
pub(super) struct Entry {
    pub code: DiagnosticCode,
    pub source_codes: &'static [&'static str],
}

macro_rules! catalog {
    ($($name:ident, $code:literal, $remedy:literal $(, $source:literal)*;)*) => {
        $(pub(super) const $name: DiagnosticCode = DiagnosticCode { code: $code, remedy: $remedy };)*
        pub(super) const ENTRIES: &[Entry] = &[
            $(Entry { code: $name, source_codes: &[$($source),*] },)*
        ];
    };
}

catalog! {
    INPUT_MISSING, "M01100", "Select an existing EPUB file";
    INPUT_NOT_FILE, "M01101", "Select a packaged EPUB file";
    INPUT_PATH, "M01102", "Check the input path and access to its parent directories";
    INPUT_READ, "M01103", "Check read access to the EPUB file";
    PROPERTY_MISSING, "M09100", "Declare the required property on the manifest item", "OPF-014";
    CONTAINER_MISSING, "M09101", "Include META-INF/container.xml in the archive", "RSC-002";
    RESOURCE_MISSING, "M09102", "Include the referenced resource or correct its reference", "RSC-007", "RSC-007w";
    RESOURCE_UNDECLARED, "M09103", "Declare the referenced resource in the manifest", "RSC-008";
    FRAGMENT_MISSING, "M09104", "Add the fragment ID to the target document or correct the reference", "RSC-012";
    IDENTIFIER_UUID, "M09105", "Use a valid UUID in the urn:uuid identifier", "OPF-085";
    CHECKER_MISSING, "M10100", "Install EPUBCheck or specify its executable path";
    CHECKER_START, "M10101", "Check whether the EPUBCheck executable can run";
    CHECKER_SIGNAL, "M10102", "Check why EPUBCheck was interrupted";
    CHECKER_STATUS, "M10103", "Inspect the EPUBCheck exit status and its error output";
    REPORT_EMPTY, "M10104", "Check why EPUBCheck did not produce a JSON report";
    REPORT_SYNTAX, "M10105", "Check that EPUBCheck emits only the JSON report to standard output";
    REPORT_SHAPE, "M10106", "Use an EPUBCheck version that emits the expected JSON fields";
    REPORT_STATUS, "M10107", "Check why the EPUBCheck exit status and diagnostic counts disagree";
    REPORT_COUNTS, "M10108", "Check why EPUBCheck omitted diagnostics or reported inconsistent counts";
    SELECT_STORES, "M10109", "Choose one or more distinct stores";
    CREATE_SNAPSHOT, "M10110", "Check available space and access to the system temporary directory";
    READ_INPUT_FOR_SNAPSHOT, "M10111", "Check read access and make sure the EPUB is a regular file";
    READ_SNAPSHOT, "M10112", "Check access to the validation snapshot and run validation again";
    INPUT_TOO_LARGE, "M10113", "Reduce the compressed EPUB size before checking store rules";
    SNAPSHOT_CHANGED, "M10114", "Use an EPUBCheck executable that leaves the staged EPUB unchanged";
    INSPECT_PUBLICATION, "M10115", "Check the reported EPUB resource or format and run validation again";
    EPUB3_REQUIRED, "M10116", "Prepare an EPUB 3 publication before checking store rules";
    KINDLE_LAYOUT, "M10117", "Use Kindle Previewer for fixed-layout Kindle publications";
    KINDLE_MATHML_CODE, "M12100", "Replace the element with supported MathML markup or provide an accessible fallback";
    APPLE_PIXELS_CODE, "M12101", "Resize the source image so its width times height is at most 5,600,000 pixels";
    KOBO_SIZE_CODE, "M12102", "Optimize the assets and rebuild the EPUB to at most 100,000,000 bytes";
    GOOGLE_COVER_CODE, "M12103", "Include an image in the EPUB and declare it with the manifest cover-image property";
    GOOGLE_MATHML_CODE, "M12104", "Replace MathML with content that Google Play Books can render";
    GOOGLE_SCRIPTED_CODE, "M12105", "Replace active content and forms with a static alternative, then update the manifest";
}

pub(super) fn from_source(version: &str, source_code: &str) -> Option<DiagnosticCode> {
    if version != "5.3.0" {
        return None;
    }
    ENTRIES
        .iter()
        .find(|entry| entry.source_codes.contains(&source_code))
        .map(|entry| entry.code)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn adr0004_i4_catalog_codes_and_sources_are_unique() {
        let mut codes = BTreeSet::new();
        let mut sources = BTreeSet::new();
        for entry in ENTRIES {
            let code = entry.code.as_str();
            let digits = code.strip_prefix('M').unwrap();
            assert_eq!(digits.len(), 5);
            assert!(digits.bytes().all(|digit| digit.is_ascii_digit()));
            assert!(matches!(&digits[..2], "01" | "09" | "10" | "12"));
            assert!(digits[2..].parse::<u16>().unwrap() >= 100);
            assert_eq!(&digits[..2] == "09", !entry.source_codes.is_empty());
            assert!(codes.insert(code));
            assert!(!entry.code.remedy().is_empty());
            for source in entry.source_codes {
                assert!(sources.insert(source));
            }
        }
    }
}
