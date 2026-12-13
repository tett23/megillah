use std::{collections::BTreeMap, path::Path};

use roxmltree::{Document, Node};

use crate::archive::resolve_uri;
use crate::package::{
    CONTAINER, OCF, OPF, SVG, XHTML, has_rendition_property, parse_xml, rendition_prefixes,
    xml_text,
};
use crate::{Error, ErrorKind};

use super::{
    DiagnosticLocation, DiagnosticSeverity, EPUB3_REQUIRED, GOOGLE_COVER, GOOGLE_COVER_CODE,
    GOOGLE_MATHML, GOOGLE_MATHML_CODE, GOOGLE_SCRIPTED_CODE, INSPECT_PUBLICATION, KINDLE_LAYOUT,
    KINDLE_MATHML, KINDLE_MATHML_CODE, Outcome, StoreDiagnostic, ValidationError, ValidationReport,
};

pub(super) const MATHML: &str = "http://www.w3.org/1998/Math/MathML";

const ARCHIVE_CODES: &[&str] = &[
    "PKG-003", "PKG-004", "PKG-005", "PKG-006", "PKG-007", "PKG-008", "PKG-009", "PKG-011",
    "PKG-015", "PKG-027",
];
const CONTAINER_CODES: &[&str] = &["RSC-002", "RSC-003", "RSC-005", "RSC-016", "RSC-020"];
const PACKAGE_CODES: &[&str] = &[
    "OPF-001", "OPF-002", "PKG-020", "RSC-005", "RSC-016", "RSC-020",
];
const RESOURCE_CODES: &[&str] = &[
    "RSC-001", "RSC-005", "RSC-007", "RSC-007w", "RSC-016", "RSC-020",
];
const GLOBAL_CODES: &[&str] = &["RSC-002", "RSC-003", "OPF-002", "PKG-020"];

pub(super) enum Availability<T> {
    Ready(T),
    Blocked(String),
}

pub(super) type Items = BTreeMap<String, Vec<u8>>;

pub(super) struct Publication {
    pub packages: Vec<Availability<Package>>,
    pub items: Items,
}

pub(super) struct Package {
    path: String,
    manifest: DiagnosticLocation,
    pub resources: Vec<Availability<Resource>>,
    fixed_layout: Option<DiagnosticLocation>,
}

pub(super) struct Resource {
    pub href: String,
    pub local_path: Result<String, Error>,
    pub media_type: String,
    pub location: DiagnosticLocation,
    cover_image: bool,
    mathml: Option<DiagnosticLocation>,
    scripted: Option<DiagnosticLocation>,
}

pub(super) fn archive_failure(
    issue: Error,
    report: &ValidationReport,
    original: &Path,
) -> Result<String, ValidationError> {
    let archive = issue.item.as_deref().unwrap_or("archive");
    let location = super::file_location(archive);
    let input = original.to_string_lossy();
    if issue.kind != ErrorKind::ResourceLimit {
        let related = report.diagnostics.iter().find(|diagnostic| {
            diagnostic.severity == DiagnosticSeverity::Error
                && ARCHIVE_CODES.contains(&diagnostic.source_code.as_str())
                && (archive == "archive"
                    || diagnostic.locations.is_empty()
                    || diagnostic.locations.iter().any(|candidate| {
                        matches_path(candidate, &location)
                            || candidate.path.as_deref() == Some(input.as_ref())
                    }))
        });
        if let Some(diagnostic) = related {
            return Ok(format!(
                "{} prevents opening the EPUB archive",
                diagnostic.source_code
            ));
        }
    }
    Err(ValidationError::new(
        INSPECT_PUBLICATION,
        format_args!("{}: {issue}", original.display()),
    ))
}

pub(super) fn inspect_packages(
    items: Items,
    report: &ValidationReport,
) -> Result<Availability<Publication>, ValidationError> {
    let paths = match read_container(&items) {
        Ok(paths) => paths,
        Err(issue) => {
            return blocked_or_error(
                issue,
                &super::file_location(CONTAINER),
                CONTAINER_CODES,
                report,
            )
            .map(Availability::Blocked);
        }
    };
    let packages = paths
        .into_iter()
        .map(|path| read_package(&items, &path, report))
        .collect::<Result<_, _>>()?;
    Ok(Availability::Ready(Publication { packages, items }))
}

fn read_container(items: &Items) -> Result<Vec<String>, Error> {
    let text = xml(items, CONTAINER)?;
    let document = parse_xml(&text, CONTAINER)?;
    let root = document.root_element();
    if !root.has_tag_name((OCF, "container")) || root.attribute("version") != Some("1.0") {
        return Err(invalid(CONTAINER, "expected an OCF 1.0 container"));
    }
    crate::package::reject_xml_base(&document, CONTAINER)?;
    let rootfiles = root
        .children()
        .find(|node| node.has_tag_name((OCF, "rootfiles")))
        .ok_or_else(|| invalid(CONTAINER, "rootfiles is missing"))?;
    let mut paths = Vec::new();
    for node in rootfiles.children().filter(|node| {
        node.has_tag_name((OCF, "rootfile"))
            && node.attribute("media-type") == Some("application/oebps-package+xml")
    }) {
        let href = required_attribute(node, "full-path", CONTAINER)?;
        let target = resolve_uri("", href)?;
        if target.fragment.is_some() {
            return Err(invalid(CONTAINER, "fragment in rootfile path"));
        }
        if !paths.contains(&target.path) {
            paths.push(target.path);
        }
    }
    if paths.is_empty() {
        return Err(invalid(CONTAINER, "no EPUB package rootfile"));
    }
    Ok(paths)
}

fn read_package(
    items: &Items,
    path: &str,
    report: &ValidationReport,
) -> Result<Availability<Package>, ValidationError> {
    let parse_package = || {
        let text = xml(items, path)?;
        let document = parse_xml(&text, path)?;
        crate::package::reject_xml_base(&document, path)?;
        let root = document.root_element();
        if !root.has_tag_name((OPF, "package")) {
            return Err(invalid(path, "expected an OPF package"));
        }
        if root
            .attribute("version")
            .is_some_and(|version| version != "3.0")
        {
            return Ok(Err(ValidationError::new(
                EPUB3_REQUIRED,
                format_args!("{path} is not an EPUB 3 package"),
            )));
        }
        required_attribute(root, "version", path)?;
        let manifest = root
            .children()
            .find(|node| node.has_tag_name((OPF, "manifest")))
            .ok_or_else(|| invalid(path, "manifest is missing"))?;
        let resources = manifest
            .children()
            .filter(|node| node.has_tag_name((OPF, "item")))
            .map(|item| {
                let location = xml_location(path, &document, item.range().start);
                match read_resource(path, &document, item) {
                    Ok(resource) => Ok(Availability::Ready(resource)),
                    Err(issue) => blocked_or_error(issue, &location, PACKAGE_CODES, report)
                        .map(Availability::Blocked),
                }
            })
            .collect::<Result<_, _>>();
        Ok(resources.map(|resources| Package {
            path: path.to_owned(),
            manifest: xml_location(path, &document, manifest.range().start),
            resources,
            fixed_layout: fixed_layout(path, &document, root),
        }))
    };
    match parse_package() {
        Ok(package) => package.map(Availability::Ready),
        Err(issue) => blocked_or_error(issue, &super::file_location(path), PACKAGE_CODES, report)
            .map(Availability::Blocked),
    }
}

fn read_resource(
    path: &str,
    document: &Document<'_>,
    item: Node<'_, '_>,
) -> Result<Resource, Error> {
    let href = required_attribute(item, "href", path)?.to_owned();
    let media_type = required_attribute(item, "media-type", path)?.to_ascii_lowercase();
    let property = |name| {
        let attribute = item.attribute_node("properties")?;
        if !attribute
            .value()
            .split_ascii_whitespace()
            .any(|token| token == name)
        {
            return None;
        }
        let range = attribute.range_value();
        let mut start = range.start;
        let source_token = document.input_text()[range]
            .split_inclusive(|character: char| character.is_ascii_whitespace())
            .find_map(|part| {
                let matches = part.trim_ascii_end() == name;
                let position = start;
                start += part.len();
                matches.then_some(position)
            });
        Some(xml_location(
            path,
            document,
            source_token.unwrap_or(attribute.range_value().start),
        ))
    };
    let local_path = resolve_uri(path, &href).and_then(|target| {
        if target.fragment.is_some() {
            return Err(invalid(path, "fragment in manifest href"));
        }
        Ok(target.path)
    });
    Ok(Resource {
        href,
        local_path,
        media_type,
        location: xml_location(path, document, item.range().start),
        cover_image: property("cover-image").is_some(),
        mathml: property("mathml"),
        scripted: property("scripted"),
    })
}

fn fixed_layout(
    path: &str,
    document: &Document<'_>,
    package: Node<'_, '_>,
) -> Option<DiagnosticLocation> {
    let rendition = rendition_prefixes(package.attribute("prefix").unwrap_or(""));
    let metadata = package
        .children()
        .find(|node| node.has_tag_name((OPF, "metadata")));
    let default_fixed = metadata
        .into_iter()
        .flat_map(|node| node.children())
        .find(|node| {
            node.has_tag_name((OPF, "meta"))
                && has_rendition_property(node.attribute("property"), &rendition, "layout")
        })
        .filter(|node| {
            node.text()
                .is_some_and(|text| text.trim() == "pre-paginated")
        });
    let spine = package
        .children()
        .find(|node| node.has_tag_name((OPF, "spine")));
    let fixed_item = spine
        .into_iter()
        .flat_map(|node| node.children())
        .filter(|node| node.has_tag_name((OPF, "itemref")))
        .find(|node| {
            let properties = node.attribute("properties");
            has_rendition_property(properties, &rendition, "layout-pre-paginated")
                || (default_fixed.is_some()
                    && !has_rendition_property(properties, &rendition, "layout-reflowable"))
        });
    fixed_item.map(|node| xml_location(path, document, node.range().start))
}

pub(super) fn xml_location(
    path: &str,
    document: &Document<'_>,
    offset: usize,
) -> DiagnosticLocation {
    let position = document.text_pos_at(offset);
    DiagnosticLocation {
        path: Some(path.to_owned()),
        line: Some(u64::from(position.row)),
        column: Some(u64::from(position.col)),
    }
}

pub(super) fn check_kindle(
    package: &Package,
    items: &Items,
    epubcheck: &ValidationReport,
    outcome: &mut Outcome,
) -> Result<(), ValidationError> {
    if let Some(position) = &package.fixed_layout {
        return Err(ValidationError::new(
            KINDLE_LAYOUT,
            format_args!(
                "{}:{} contains a fixed-layout spine item",
                package.path,
                position.line.unwrap_or_default()
            ),
        ));
    }
    for resource in &package.resources {
        let resource = match resource {
            Availability::Ready(resource) if resource.media_type == XHTML => resource,
            Availability::Ready(_) => continue,
            Availability::Blocked(reason) => {
                outcome.blocked.push(reason.clone());
                continue;
            }
        };
        let Some((path, bytes)) = load_resource(resource, items, epubcheck, outcome)? else {
            continue;
        };
        let text = match xml_text(bytes, path) {
            Ok(text) => text,
            Err(error) => {
                outcome.blocked.push(blocked_or_error(
                    error,
                    &super::file_location(path),
                    RESOURCE_CODES,
                    epubcheck,
                )?);
                continue;
            }
        };
        let document = match parse_xml(&text, path) {
            Ok(document) => document,
            Err(error) => {
                outcome.blocked.push(blocked_or_error(
                    error,
                    &super::file_location(path),
                    RESOURCE_CODES,
                    epubcheck,
                )?);
                continue;
            }
        };
        for element in document.descendants().filter(|node| {
            node.tag_name().namespace() == Some(MATHML)
                && matches!(
                    node.tag_name().name(),
                    "maction" | "mglyph" | "mlongdiv" | "msgroup" | "mstack"
                )
        }) {
            let name = element.tag_name().name();
            outcome.diagnostics.push(StoreDiagnostic::new(
                KINDLE_MATHML,
                KINDLE_MATHML_CODE,
                DiagnosticSeverity::Error,
                format!(
                    "Kindle Enhanced Typesetting does not support MathML element {name} in {path}"
                ),
                xml_location(path, &document, element.range().start),
            ));
        }
    }
    Ok(())
}

pub(super) fn check_cover(
    package: &Package,
    items: &Items,
    epubcheck: &ValidationReport,
    outcome: &mut Outcome,
) -> Result<(), ValidationError> {
    let mut found = false;
    for resource in &package.resources {
        match resource {
            Availability::Ready(resource)
                if resource.cover_image
                    && resource.media_type.starts_with("image/")
                    && !resource.is_remote() =>
            {
                found |= load_resource(resource, items, epubcheck, outcome)?.is_some();
            }
            Availability::Blocked(reason) => outcome.blocked.push(reason.clone()),
            _ => {}
        }
    }
    if !found && outcome.blocked.is_empty() {
        outcome.diagnostics.push(StoreDiagnostic::new(
            GOOGLE_COVER,
            GOOGLE_COVER_CODE,
            DiagnosticSeverity::Warning,
            format!("Google Play Books requires a front cover, but {} has no cover-image item identifying a local image", package.path),
            package.manifest.clone(),
        ));
    }
    Ok(())
}

pub(super) fn check_google_property(rule: &'static str, package: &Package, outcome: &mut Outcome) {
    for resource in &package.resources {
        let resource = match resource {
            Availability::Ready(resource)
                if matches!(resource.media_type.as_str(), XHTML | SVG) =>
            {
                resource
            }
            Availability::Ready(_) => continue,
            Availability::Blocked(reason) => {
                outcome.blocked.push(reason.clone());
                continue;
            }
        };
        let (location, code, severity, reason) = if rule == GOOGLE_MATHML {
            (
                &resource.mathml,
                GOOGLE_MATHML_CODE,
                DiagnosticSeverity::Error,
                "Google Play Books does not support MathML",
            )
        } else {
            (
                &resource.scripted,
                GOOGLE_SCRIPTED_CODE,
                DiagnosticSeverity::Warning,
                "scripted content may lose interactive behavior in Google Play Books",
            )
        };
        if let Some(location) = location {
            outcome.diagnostics.push(StoreDiagnostic::new(
                rule,
                code,
                severity,
                format!("{}: {reason}", resource.href),
                location.clone(),
            ));
        }
    }
}

pub(super) fn load_resource<'a>(
    resource: &'a Resource,
    items: &'a Items,
    epubcheck: &ValidationReport,
    outcome: &mut Outcome,
) -> Result<Option<(&'a str, &'a [u8])>, ValidationError> {
    match &resource.local_path {
        Ok(path) => {
            if let Some(bytes) = items.get(path) {
                return Ok(Some((path, bytes)));
            }
            let error = Error::new(ErrorKind::Missing, path, "manifest resource is missing");
            outcome.blocked.push(blocked_or_error(
                error,
                &resource.location,
                RESOURCE_CODES,
                epubcheck,
            )?);
        }
        Err(error) => {
            outcome.blocked.push(blocked_or_error(
                error.clone(),
                &resource.location,
                RESOURCE_CODES,
                epubcheck,
            )?);
        }
    }
    Ok(None)
}

pub(super) fn blocked_or_error(
    issue: Error,
    reference: &DiagnosticLocation,
    codes: &[&str],
    report: &ValidationReport,
) -> Result<String, ValidationError> {
    let known = report.diagnostics.iter().find(|diagnostic| {
        matches!(
            diagnostic.severity,
            DiagnosticSeverity::Error | DiagnosticSeverity::Warning
        ) && codes.contains(&diagnostic.source_code.as_str())
            && (diagnostic.locations.iter().any(|candidate| {
                matches_path(candidate, reference)
                    || issue
                        .item
                        .as_ref()
                        .is_some_and(|path| candidate.path.as_ref() == Some(path))
            }) || GLOBAL_CODES.contains(&diagnostic.source_code.as_str()))
    });
    if let Some(diagnostic) = known {
        let path = issue
            .item
            .as_deref()
            .or(reference.path.as_deref())
            .unwrap_or("EPUB");
        Ok(format!(
            "{} at {path}: {}",
            diagnostic.source_code, issue.message
        ))
    } else {
        Err(ValidationError::new(INSPECT_PUBLICATION, issue))
    }
}

fn matches_path(candidate: &DiagnosticLocation, reference: &DiagnosticLocation) -> bool {
    candidate.path.is_some()
        && candidate.path == reference.path
        && (candidate.line.is_none()
            || reference.line.is_none()
            || candidate.line == reference.line)
}

impl Resource {
    pub(super) fn is_remote(&self) -> bool {
        self.local_path
            .as_ref()
            .is_err_and(|error| error.kind == ErrorKind::Unsupported)
    }
}

fn xml<'a>(items: &'a Items, path: &str) -> Result<std::borrow::Cow<'a, str>, Error> {
    let bytes = items
        .get(path)
        .ok_or_else(|| Error::new(ErrorKind::Missing, path, "XML document is missing"))?;
    xml_text(bytes, path)
}

fn required_attribute<'a>(node: Node<'a, '_>, name: &str, path: &str) -> Result<&'a str, Error> {
    node.attribute(name)
        .ok_or_else(|| invalid(path, format!("missing {name} attribute")))
}

fn invalid(path: &str, message: impl Into<String>) -> Error {
    Error::new(ErrorKind::Invalid, path, message)
}
