use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use roxmltree::{Document, Node, ParsingOptions};

use crate::archive::resolve_uri;
use crate::{BookMetadata, ContentsEntry, Error, ErrorKind, NavigationSource, PackageVersion};

pub(crate) const OCF: &str = "urn:oasis:names:tc:opendocument:xmlns:container";
pub(crate) const OPF: &str = "http://www.idpf.org/2007/opf";
const DUBLIN_CORE: &str = "http://purl.org/dc/elements/1.1/";
const EPUB: &str = "http://www.idpf.org/2007/ops";
const HTML: &str = "http://www.w3.org/1999/xhtml";
const XML: &str = "http://www.w3.org/XML/1998/namespace";
pub(crate) const XHTML: &str = "application/xhtml+xml";
pub(crate) const SVG: &str = "image/svg+xml";
const RENDITION: &str = "http://www.idpf.org/vocab/rendition/#";
const NCX: &str = "http://www.daisy.org/z3986/2005/ncx/";
const NCX_MEDIA_TYPE: &str = "application/x-dtbncx+xml";
pub(crate) const CONTAINER: &str = "META-INF/container.xml";
const ENCRYPTION: &str = "META-INF/encryption.xml";
const MAX_TOC_DEPTH: usize = 128;

#[derive(Debug)]
pub(crate) struct Package {
    pub(crate) version: PackageVersion,
    pub(crate) navigation_source: NavigationSource,
    pub(crate) metadata: BookMetadata,
    pub(crate) manifest: BTreeMap<String, String>,
    pub(crate) spine: Vec<String>,
    pub(crate) contents: Vec<ContentsEntry>,
    pub(crate) fallbacks: BTreeMap<String, String>,
}

pub(crate) fn parse_package(items: &BTreeMap<String, Vec<u8>>) -> Result<Package, Error> {
    let text = xml_item(items, CONTAINER)?;
    let container = parse_xml(&text, CONTAINER)?;
    let root = container.root_element();
    if !is(root, OCF, "container") || root.attribute("version") != Some("1.0") {
        return Err(invalid(CONTAINER, "expected an OCF 1.0 container"));
    }
    reject_xml_base(&container, CONTAINER)?;

    let rootfiles = child(root, OCF, "rootfiles", CONTAINER)?;
    let first = rootfiles
        .first_element_child()
        .filter(|node| is(*node, OCF, "rootfile"))
        .ok_or_else(|| invalid(CONTAINER, "missing default rootfile"))?;
    if first.attribute("media-type") != Some("application/oebps-package+xml") {
        return Err(invalid(CONTAINER, "invalid default rootfile media type"));
    }
    let target = resolve_uri("", attr(first, "full-path", CONTAINER)?)?;
    if target.fragment.is_some() {
        return Err(invalid(CONTAINER, "fragment in rootfile path"));
    }
    if items.contains_key(ENCRYPTION) {
        return Err(unsupported(ENCRYPTION, "encrypted or obfuscated resources"));
    }

    let path = target.path.as_str();
    let text = xml_item(items, path)?;
    let document = parse_xml(&text, path)?;
    let package = document.root_element();
    if !is(package, OPF, "package") {
        return Err(invalid(path, "expected an OPF package"));
    }
    let version = match package.attribute("version") {
        Some("2.0") => PackageVersion::Epub2,
        Some("3.0") => PackageVersion::Epub3,
        _ => {
            return Err(unsupported(
                path,
                "expected an EPUB 2.0 or 3.0 package version",
            ));
        }
    };
    reject_xml_base(&document, path)?;

    let metadata = child(package, OPF, "metadata", path)?;
    let manifest_node = child(package, OPF, "manifest", path)?;
    let spine_node = child(package, OPF, "spine", path)?;
    let mut package_children = package.children().filter(Node::is_element);
    if package_children.next() != Some(metadata)
        || package_children.next() != Some(manifest_node)
        || package_children.next() != Some(spine_node)
    {
        return Err(invalid(
            path,
            "expected metadata, manifest and spine in order",
        ));
    }

    let manifest = read_manifest(manifest_node, items, path)?;
    let chains = follow_fallbacks(&manifest.by_id, path)?;
    let rendition = rendition_prefixes(package.attribute("prefix").unwrap_or(""));
    let spine = read_spine(
        spine_node,
        metadata,
        &manifest.by_id,
        &chains,
        &rendition,
        path,
    )?;
    let (navigation_source, contents) = match (version, manifest.nav_path.as_deref()) {
        (PackageVersion::Epub3, Some(nav_path)) => (
            NavigationSource::Nav,
            read_contents(items, nav_path, &spine)?,
        ),
        (PackageVersion::Epub3, None) | (PackageVersion::Epub2, _) => {
            let toc_id = spine_node
                .attribute("toc")
                .filter(|value| !value.is_empty())
                .ok_or_else(|| invalid(path, "missing navigation item"))?;
            let entry = manifest.by_id.get(toc_id).ok_or_else(|| {
                Error::new(
                    ErrorKind::Missing,
                    path,
                    format!("missing spine toc manifest item {toc_id}"),
                )
            })?;
            let ncx_path = entry
                .path
                .as_deref()
                .ok_or_else(|| unsupported(path, "remote NCX navigation is unavailable"))?;
            if entry.media_type != NCX_MEDIA_TYPE {
                return Err(invalid(
                    ncx_path,
                    "spine toc item must have media-type application/x-dtbncx+xml",
                ));
            }
            (
                NavigationSource::Ncx,
                read_ncx_contents(items, ncx_path, &spine)?,
            )
        }
    };
    let fallbacks = manifest
        .by_id
        .iter()
        .filter_map(|(id, entry)| {
            let source = entry.path.as_deref()?;
            let fallback = chains[id].xhtml?;
            (fallback != source).then(|| (source.to_owned(), fallback.to_owned()))
        })
        .collect();
    Ok(Package {
        version,
        navigation_source,
        metadata: display_metadata(metadata),
        manifest: manifest.media_by_path,
        spine,
        contents,
        fallbacks,
    })
}

fn display_metadata(metadata: Node<'_, '_>) -> BookMetadata {
    let text = |element: Node<'_, '_>| {
        let value: String = element
            .descendants()
            .filter(Node::is_text)
            .filter_map(|node| node.text())
            .collect();
        let trimmed = value.trim();
        (!trimmed.is_empty()).then(|| trimmed.to_owned())
    };
    BookMetadata {
        title: metadata
            .children()
            .find(|node| is(*node, DUBLIN_CORE, "title"))
            .and_then(text),
        creators: metadata
            .children()
            .filter(|node| is(*node, DUBLIN_CORE, "creator"))
            .filter_map(text)
            .collect(),
    }
}

fn xml_item<'a>(items: &'a BTreeMap<String, Vec<u8>>, path: &str) -> Result<Cow<'a, str>, Error> {
    let bytes = items
        .get(path)
        .ok_or_else(|| Error::new(ErrorKind::Missing, path, "XML document is missing"))?;
    xml_text(bytes, path)
}

pub(crate) fn xml_text<'a>(bytes: &'a [u8], path: &str) -> Result<Cow<'a, str>, Error> {
    let (bytes, little_endian) = match bytes {
        [0xff, 0xfe, rest @ ..] => (rest, true),
        [0xfe, 0xff, rest @ ..] => (rest, false),
        [b'<', 0, ..] => (bytes, true),
        [0, b'<', ..] => (bytes, false),
        _ => {
            return std::str::from_utf8(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes))
                .map(Cow::Borrowed)
                .map_err(|_| invalid(path, "invalid UTF-8 XML"));
        }
    };
    if bytes.len() % 2 != 0 {
        return Err(invalid(path, "truncated UTF-16 XML"));
    }
    let words = bytes.chunks_exact(2).map(|word| {
        if little_endian {
            u16::from_le_bytes([word[0], word[1]])
        } else {
            u16::from_be_bytes([word[0], word[1]])
        }
    });
    char::decode_utf16(words)
        .collect::<Result<String, _>>()
        .map(Cow::Owned)
        .map_err(|_| invalid(path, "invalid UTF-16 XML"))
}

pub(crate) fn parse_xml<'a>(text: &'a str, path: &str) -> Result<Document<'a>, Error> {
    // Allow the standard XHTML DOCTYPE without enabling an actual DTD.
    let options = ParsingOptions {
        allow_dtd: has_plain_html_doctype(text),
        ..ParsingOptions::default()
    };
    Document::parse_with_options(text, options).map_err(|error| match error {
        roxmltree::Error::DtdDetected => unsupported(path, "XML DTDs and external entities"),
        _ => invalid(path, error.to_string()),
    })
}

fn has_plain_html_doctype(mut text: &str) -> bool {
    loop {
        text = text.trim_start_matches([' ', '\t', '\r', '\n']);
        let terminator = if text.starts_with("<!--") {
            "-->"
        } else if text.starts_with("<?") {
            "?>"
        } else {
            break;
        };
        let Some((_, rest)) = text.split_once(terminator) else {
            return false;
        };
        text = rest;
    }
    text.strip_prefix("<!DOCTYPE")
        .and_then(|declaration| declaration.split_once('>'))
        .is_some_and(|(name, _)| name.split_ascii_whitespace().eq(["html"]))
}

fn is(node: Node<'_, '_>, namespace: &str, name: &str) -> bool {
    node.has_tag_name((namespace, name))
}

fn child<'a, 'input>(
    node: Node<'a, 'input>,
    namespace: &str,
    name: &str,
    path: &str,
) -> Result<Node<'a, 'input>, Error> {
    let mut matches = node.children().filter(|node| is(*node, namespace, name));
    let child = matches
        .next()
        .ok_or_else(|| invalid(path, format!("missing {name} element")))?;
    if matches.next().is_some() {
        return Err(invalid(path, format!("duplicate {name} element")));
    }
    Ok(child)
}

fn attr<'a>(node: Node<'a, '_>, name: &str, path: &str) -> Result<&'a str, Error> {
    node.attribute(name)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| invalid(path, format!("missing {name} attribute")))
}

pub(crate) fn reject_xml_base(document: &Document<'_>, path: &str) -> Result<(), Error> {
    if document
        .descendants()
        .any(|node| node.has_attribute((XML, "base")))
    {
        return Err(unsupported(path, "XML base URL overrides"));
    }
    Ok(())
}

fn invalid(path: &str, message: impl Into<String>) -> Error {
    Error::new(ErrorKind::Invalid, path, message)
}

fn unsupported(path: &str, message: impl Into<String>) -> Error {
    Error::new(ErrorKind::Unsupported, path, message)
}

struct ManifestEntry<'a> {
    path: Option<String>,
    media_type: String,
    fallback: Option<&'a str>,
}

struct Manifest<'a> {
    by_id: BTreeMap<&'a str, ManifestEntry<'a>>,
    media_by_path: BTreeMap<String, String>,
    nav_path: Option<String>,
}

fn read_manifest<'a>(
    node: Node<'a, '_>,
    items: &BTreeMap<String, Vec<u8>>,
    path: &str,
) -> Result<Manifest<'a>, Error> {
    let mut by_id = BTreeMap::new();
    let mut media_by_path = BTreeMap::new();
    let mut remote_items = BTreeSet::new();
    let mut nav_path = None;
    for item in node.children().filter(Node::is_element) {
        if !is(item, OPF, "item") {
            return Err(invalid(path, "non-item element in manifest"));
        }
        let id = attr(item, "id", path)?;
        let href = attr(item, "href", path)?;
        let media_type = attr(item, "media-type", path)?.to_ascii_lowercase();
        if href.contains('#') {
            return Err(invalid(path, "fragment in manifest href"));
        }
        let item_path = if is_remote_resource(href, &media_type) {
            if !remote_items.insert(href) {
                return Err(invalid(path, "duplicate remote manifest resource"));
            }
            None
        } else {
            let target = resolve_uri(path, href)?;
            if target.path == "mimetype" || target.path.starts_with("META-INF/") {
                return Err(invalid(
                    &target.path,
                    "OCF metadata is not a publication resource",
                ));
            }
            if !items.contains_key(&target.path) {
                return Err(Error::new(
                    ErrorKind::Missing,
                    &target.path,
                    "manifest item is missing",
                ));
            }
            if media_by_path
                .insert(target.path.clone(), media_type.clone())
                .is_some()
            {
                return Err(invalid(&target.path, "duplicate manifest path"));
            }
            Some(target.path)
        };
        if has_token(item.attribute("properties"), "nav") {
            let nav = item_path
                .as_ref()
                .filter(|_| media_type == XHTML)
                .ok_or_else(|| invalid(path, "the navigation item must be local XHTML"))?;
            if nav_path.replace(nav.clone()).is_some() {
                return Err(invalid(path, "duplicate navigation item"));
            }
        }
        if by_id
            .insert(
                id,
                ManifestEntry {
                    path: item_path,
                    media_type,
                    fallback: item.attribute("fallback"),
                },
            )
            .is_some()
        {
            return Err(invalid(path, format!("duplicate manifest id {id}")));
        }
    }
    Ok(Manifest {
        by_id,
        media_by_path,
        nav_path,
    })
}

fn has_token(tokens: Option<&str>, token: &str) -> bool {
    tokens.is_some_and(|tokens| tokens.split_ascii_whitespace().any(|entry| entry == token))
}

fn is_remote_resource(href: &str, media_type: &str) -> bool {
    let is_web = href.split_once("://").is_some_and(|(scheme, location)| {
        !location.is_empty()
            && (scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http"))
    });
    is_web
        && (["audio/", "video/", "font/"]
            .iter()
            .any(|prefix| media_type.starts_with(prefix))
            || matches!(media_type, "application/javascript" | "text/javascript"))
}

#[derive(Clone, Copy, Default)]
struct Fallback<'a> {
    content_document: bool,
    xhtml: Option<&'a str>,
}

fn follow_fallbacks<'a>(
    by_id: &'a BTreeMap<&'a str, ManifestEntry<'_>>,
    path: &str,
) -> Result<BTreeMap<&'a str, Fallback<'a>>, Error> {
    let mut known = BTreeMap::new();
    for first in by_id.keys().copied() {
        let mut ids = Vec::new();
        let mut seen = BTreeSet::new();
        let mut next = Some(first);
        let mut result = Fallback::default();
        while let Some(id) = next {
            if let Some(cached) = known.get(id) {
                result = *cached;
                break;
            }
            if !seen.insert(id) {
                return Err(invalid(path, format!("cyclic manifest fallback at {id}")));
            }
            let entry = by_id
                .get(id)
                .ok_or_else(|| invalid(path, format!("unknown manifest fallback {id}")))?;
            ids.push((id, entry));
            next = entry.fallback;
        }
        for (id, entry) in ids.into_iter().rev() {
            if let Some(target) = entry.path.as_deref() {
                match entry.media_type.as_str() {
                    XHTML => {
                        result = Fallback {
                            content_document: true,
                            xhtml: Some(target),
                        }
                    }
                    SVG => result.content_document = true,
                    _ => {}
                }
            }
            known.insert(id, result);
        }
    }
    Ok(known)
}

fn read_spine(
    spine: Node<'_, '_>,
    metadata: Node<'_, '_>,
    by_id: &BTreeMap<&str, ManifestEntry<'_>>,
    fallbacks: &BTreeMap<&str, Fallback<'_>>,
    rendition: &BTreeSet<&str>,
    path: &str,
) -> Result<Vec<String>, Error> {
    let mut layouts = metadata.children().filter(|node| {
        is(*node, OPF, "meta")
            && has_rendition_property(node.attribute("property"), rendition, "layout")
    });
    let global_fixed = match layouts.next().map(|node| node.text().unwrap_or("").trim()) {
        Some("pre-paginated") => true,
        None | Some("reflowable") => false,
        Some(_) => return Err(invalid(path, "unknown rendition layout")),
    };
    if layouts.next().is_some() {
        return Err(invalid(path, "duplicate rendition layout"));
    }

    let mut order = Vec::new();
    let mut used = BTreeSet::new();
    let mut linear = false;
    for item in spine.children().filter(Node::is_element) {
        if !is(item, OPF, "itemref") {
            return Err(invalid(path, "non-itemref element in spine"));
        }
        let id = attr(item, "idref", path)?;
        if !used.insert(id) {
            return Err(invalid(path, format!("duplicate spine idref {id}")));
        }
        let target = by_id
            .get(id)
            .ok_or_else(|| invalid(path, format!("unknown spine idref {id}")))?
            .path
            .as_ref()
            .ok_or_else(|| unsupported(path, "remote spine resource"))?;
        if !fallbacks[id].content_document {
            return Err(invalid(
                target,
                "spine item has no EPUB content document fallback",
            ));
        }
        let properties = item.attribute("properties");
        let fixed = has_rendition_property(properties, rendition, "layout-pre-paginated");
        let reflow = has_rendition_property(properties, rendition, "layout-reflowable");
        if fixed && reflow {
            return Err(invalid(target, "conflicting spine layout overrides"));
        }
        if fixed || (global_fixed && !reflow) {
            return Err(unsupported(target, "fixed-layout spine item"));
        }
        match item.attribute("linear") {
            None | Some("yes") => linear = true,
            Some("no") => {}
            Some(_) => return Err(invalid(target, "invalid linear spine attribute")),
        }
        order.push(target.clone());
    }
    if !linear {
        return Err(invalid(path, "spine requires a linear item"));
    }
    Ok(order)
}

pub(crate) fn rendition_prefixes(declarations: &str) -> BTreeSet<&str> {
    let mut prefixes = BTreeSet::from(["rendition"]);
    let mut mappings = declarations.split_ascii_whitespace();
    while let (Some(name), Some(iri)) = (mappings.next(), mappings.next()) {
        if let Some(prefix) = name.strip_suffix(':') {
            if iri == RENDITION {
                prefixes.insert(prefix);
            } else {
                prefixes.remove(prefix);
            }
        }
    }
    prefixes
}

pub(crate) fn has_rendition_property(
    tokens: Option<&str>,
    prefixes: &BTreeSet<&str>,
    name: &str,
) -> bool {
    tokens
        .into_iter()
        .flat_map(str::split_ascii_whitespace)
        .any(|token| {
            token
                .split_once(':')
                .is_some_and(|(prefix, property)| property == name && prefixes.contains(prefix))
        })
}

fn read_contents(
    items: &BTreeMap<String, Vec<u8>>,
    path: &str,
    spine: &[String],
) -> Result<Vec<ContentsEntry>, Error> {
    let text = xml_item(items, path)?;
    let document = parse_xml(&text, path)?;
    let root = document.root_element();
    if !is(root, HTML, "html") {
        return Err(invalid(path, "expected an XHTML navigation document"));
    }
    reject_xml_base(&document, path)?;
    if document
        .descendants()
        .any(|node| is(node, HTML, "base") && node.has_attribute("href"))
    {
        return Err(unsupported(path, "HTML base URL overrides"));
    }
    let body = child(root, HTML, "body", path)?;
    let mut tocs = body
        .descendants()
        .filter(|node| is(*node, HTML, "nav") && has_token(node.attribute((EPUB, "type")), "toc"));
    let toc = tocs
        .next()
        .ok_or_else(|| invalid(path, "missing toc nav"))?;
    if tocs.next().is_some() {
        return Err(invalid(path, "duplicate toc nav"));
    }
    let mut children = toc.children().filter(Node::is_element);
    if children.clone().next().is_some_and(heading) {
        children.next();
    }
    let list = children
        .next()
        .filter(|node| is(*node, HTML, "ol"))
        .ok_or_else(|| invalid(path, "missing ordered list in toc nav"))?;
    if children.next().is_some() {
        return Err(invalid(path, "unexpected element in toc nav"));
    }
    let spine = spine.iter().map(String::as_str).collect();
    read_nav_list(list, path, &spine, 1)
}

fn heading(node: Node<'_, '_>) -> bool {
    node.tag_name().namespace() == Some(HTML)
        && matches!(
            node.tag_name().name(),
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6"
        )
}

fn read_nav_list(
    list: Node<'_, '_>,
    path: &str,
    spine: &BTreeSet<&str>,
    depth: usize,
) -> Result<Vec<ContentsEntry>, Error> {
    if depth > MAX_TOC_DEPTH {
        return Err(Error::new(
            ErrorKind::ResourceLimit,
            path,
            "too many nested navigation lists",
        ));
    }
    let entries: Vec<_> = list
        .children()
        .filter(Node::is_element)
        .map(|entry| read_nav_entry(entry, path, spine, depth))
        .collect::<Result<_, _>>()?;
    if entries.is_empty() {
        return Err(invalid(path, "empty ordered list in toc nav"));
    }
    Ok(entries)
}

fn read_nav_entry(
    entry: Node<'_, '_>,
    path: &str,
    spine: &BTreeSet<&str>,
    depth: usize,
) -> Result<ContentsEntry, Error> {
    if !is(entry, HTML, "li") {
        return Err(invalid(path, "non-list item in toc nav"));
    }
    let mut parts = entry.children().filter(Node::is_element);
    let title = parts
        .next()
        .ok_or_else(|| invalid(path, "empty toc entry"))?;
    let target = if is(title, HTML, "a") {
        let target = resolve_uri(path, attr(title, "href", path)?)?;
        if !spine.contains(target.path.as_str()) {
            return Err(invalid(&target.path, "toc target is not in the spine"));
        }
        Some(target)
    } else if is(title, HTML, "span") {
        None
    } else {
        return Err(invalid(path, "toc entry must start with a link or a span"));
    };
    let children = match parts.next() {
        Some(sublist) if is(sublist, HTML, "ol") => read_nav_list(sublist, path, spine, depth + 1)?,
        None if target.is_some() => Vec::new(),
        _ => return Err(invalid(path, "invalid toc sublist")),
    };
    if parts.next().is_some() {
        return Err(invalid(path, "unexpected element after toc sublist"));
    }
    let label = nav_label(title);
    if label.is_empty() {
        return Err(invalid(path, "missing toc link label"));
    }
    Ok(ContentsEntry {
        label,
        target,
        children,
    })
}

fn nav_label(title: Node<'_, '_>) -> String {
    let mut raw = String::new();
    for node in title.descendants() {
        if node.is_text() {
            raw.push_str(node.text().unwrap_or(""));
        } else if is(node, HTML, "img") {
            raw.push_str(node.attribute("alt").unwrap_or(""));
        }
    }
    let content = if raw.trim().is_empty() {
        title.attribute("title").unwrap_or("")
    } else {
        &raw
    };
    content.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn read_ncx_contents(
    items: &BTreeMap<String, Vec<u8>>,
    path: &str,
    spine: &[String],
) -> Result<Vec<ContentsEntry>, Error> {
    let text = xml_item(items, path)?;
    let document = parse_xml(&text, path)?;
    let root = document.root_element();
    if !is(root, NCX, "ncx") {
        return Err(invalid(path, "expected an NCX document"));
    }
    reject_xml_base(&document, path)?;
    let nav_map = child(root, NCX, "navMap", path)?;
    let spine = spine.iter().map(String::as_str).collect();
    let entries = read_ncx_points(nav_map, path, &spine, 1)?;
    if entries.is_empty() {
        return Err(invalid(path, "empty navMap in NCX"));
    }
    Ok(entries)
}

fn read_ncx_points(
    parent: Node<'_, '_>,
    path: &str,
    spine: &BTreeSet<&str>,
    depth: usize,
) -> Result<Vec<ContentsEntry>, Error> {
    parent
        .children()
        .filter(|node| is(*node, NCX, "navPoint"))
        .map(|point| read_ncx_point(point, path, spine, depth))
        .collect()
}

fn read_ncx_point(
    point: Node<'_, '_>,
    path: &str,
    spine: &BTreeSet<&str>,
    depth: usize,
) -> Result<ContentsEntry, Error> {
    if depth > MAX_TOC_DEPTH {
        return Err(Error::new(
            ErrorKind::ResourceLimit,
            path,
            "too many nested NCX navPoints",
        ));
    }
    let nav_label = child(point, NCX, "navLabel", path)?;
    let text_node = child(nav_label, NCX, "text", path)?;
    let label = text_node
        .descendants()
        .filter(Node::is_text)
        .filter_map(|node| node.text())
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if label.is_empty() {
        return Err(invalid(path, "missing NCX navPoint label"));
    }
    let content = child(point, NCX, "content", path)?;
    let src = attr(content, "src", path)?;
    let target = resolve_uri(path, src)?;
    if !spine.contains(target.path.as_str()) {
        return Err(invalid(&target.path, "ncx target is not in the spine"));
    }
    let children = read_ncx_points(point, path, spine, depth + 1)?;
    Ok(ContentsEntry {
        label,
        target: Some(target),
        children,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ErrorKind, Target};

    const CONTAINER: &str = r#"<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container" version="1.0">
        <rootfiles>
            <rootfile full-path="OPS/book.opf" media-type="application/oebps-package+xml"/>
            <rootfile full-path="other.opf" media-type="application/oebps-package+xml"/>
        </rootfiles>
    </container>"#;

    const OPF: &str = r#"<package xmlns="http://www.idpf.org/2007/opf" version="3.0">
        <metadata/>
        <manifest>
            <item id="second" href="notes.xhtml" media-type="application/xhtml+xml"/>
            <item id="nav" href="navigation/toc.xhtml" media-type="application/xhtml+xml" properties="nav"/>
            <item id="first" href="%E6%9C%AC.xhtml" media-type="application/xhtml+xml"/>
        </manifest>
        <spine><itemref idref="first"/><itemref idref="second" linear="no"/></spine>
    </package>"#;

    const NAV: &str = r##"<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops">
        <head><title>Contents</title></head>
        <body><nav epub:type="toc">
            <h1>Table of contents</h1>
            <ol><li><span><em>Part</em>  one</span><ol>
                <li><a href="../%E6%9C%AC.xhtml">Opening</a></li>
                <li><a href="../notes.xhtml#n%C3%B3te"><img alt="Book"/> Note</a></li>
            </ol></li></ol>
        </nav></body>
    </html>"##;

    fn fixture() -> BTreeMap<String, Vec<u8>> {
        [
            ("META-INF/container.xml", CONTAINER),
            ("OPS/book.opf", OPF),
            ("OPS/navigation/toc.xhtml", NAV),
            ("OPS/本.xhtml", "<html/>"),
            ("OPS/notes.xhtml", "<html/>"),
        ]
        .into_iter()
        .map(|(path, text)| (path.to_owned(), text.as_bytes().to_vec()))
        .collect()
    }

    fn replace_opf(items: &mut BTreeMap<String, Vec<u8>>, from: &str, to: &str) {
        assert!(OPF.contains(from));
        items.insert("OPS/book.opf".into(), OPF.replace(from, to).into_bytes());
    }

    fn error(items: &BTreeMap<String, Vec<u8>>) -> ErrorKind {
        parse_package(items).err().expect("invalid package").kind
    }

    #[test]
    fn adr0001_i1_first_rendition_spine_and_nested_navigation() {
        let package = parse_package(&fixture()).expect("package opens");
        assert_eq!(package.spine, ["OPS/本.xhtml", "OPS/notes.xhtml"]);
        assert_eq!(package.manifest["OPS/本.xhtml"], "application/xhtml+xml");
        let group = &package.contents[0];
        assert_eq!(group.label, "Part one");
        assert!(group.target.is_none());
        assert_eq!(group.children[0].label, "Opening");
        assert_eq!(group.children[1].label, "Book Note");
        assert_eq!(
            group.children[1].target,
            Some(Target {
                path: "OPS/notes.xhtml".into(),
                fragment: Some("nóte".into()),
            })
        );
    }

    #[test]
    fn adr0001_i1_utf16_navigation() {
        let mut items = fixture();
        let utf16 = [0xff, 0xfe]
            .into_iter()
            .chain(NAV.encode_utf16().flat_map(u16::to_le_bytes))
            .collect();
        items.insert("OPS/navigation/toc.xhtml".into(), utf16);
        assert!(parse_package(&items).is_ok());
    }

    #[test]
    fn adr0001_i1_nav_target_must_be_in_spine() {
        let mut items = fixture();
        items.insert(
            "OPS/navigation/toc.xhtml".into(),
            NAV.replace("../notes.xhtml#", "toc.xhtml#").into_bytes(),
        );
        assert_eq!(error(&items), ErrorKind::Invalid);
    }

    #[test]
    fn adr0001_i1_remote_manifest_resources_are_never_loaded() {
        let mut items = fixture();
        replace_opf(
            &mut items,
            "</manifest>",
            r#"<item id="font" href="https://example.invalid/font.woff2" media-type="font/woff2"/></manifest>"#,
        );
        let package = parse_package(&items).expect("offline book opens");
        assert!(
            !package
                .manifest
                .contains_key("https://example.invalid/font.woff2")
        );
    }

    #[test]
    fn adr0001_i1_rejects_missing_and_duplicate_manifest_targets() {
        let mut items = fixture();
        replace_opf(&mut items, "notes.xhtml", "missing.xhtml");
        assert_eq!(error(&items), ErrorKind::Missing);
        replace_opf(&mut items, "%E6%9C%AC.xhtml", "./notes.xhtml");
        assert_eq!(error(&items), ErrorKind::Invalid);
    }

    #[test]
    fn adr0001_i1_rejects_duplicate_spine_entries_and_unknown_ids() {
        let mut items = fixture();
        replace_opf(&mut items, "idref=\"second\"", "idref=\"first\"");
        assert_eq!(error(&items), ErrorKind::Invalid);
        replace_opf(&mut items, "idref=\"second\"", "idref=\"missing\"");
        assert_eq!(error(&items), ErrorKind::Invalid);
    }

    #[test]
    fn adr0001_i1_detects_effectively_fixed_layout() {
        let mut items = fixture();
        replace_opf(
            &mut items,
            "<metadata/>",
            r#"<metadata><meta property="rendition:layout">pre-paginated</meta></metadata>"#,
        );
        assert_eq!(error(&items), ErrorKind::Unsupported);
        replace_opf(
            &mut items,
            "idref=\"second\"",
            r#"idref="second" properties="rendition:layout-pre-paginated""#,
        );
        assert_eq!(error(&items), ErrorKind::Unsupported);
        let aliased = OPF
            .replace(
                "version=\"3.0\"",
                "version=\"3.0\" prefix=\"rd: http://www.idpf.org/vocab/rendition/#\"",
            )
            .replace(
                "idref=\"second\"",
                "idref=\"second\" properties=\"rd:layout-pre-paginated\"",
            );
        items.insert("OPS/book.opf".into(), aliased.into_bytes());
        assert_eq!(error(&items), ErrorKind::Unsupported);
    }

    #[test]
    fn adr0001_i1_follows_manifest_fallbacks_without_reindexing_spine() {
        let mut items = fixture();
        replace_opf(
            &mut items,
            r#"id="second" href="notes.xhtml" media-type="application/xhtml+xml""#,
            r#"id="second" href="notes.xhtml" media-type="application/example" fallback="first""#,
        );
        let package = parse_package(&items).expect("foreign content has an XHTML fallback");
        assert_eq!(package.spine, ["OPS/本.xhtml", "OPS/notes.xhtml"]);
        assert_eq!(package.fallbacks["OPS/notes.xhtml"], "OPS/本.xhtml");
        replace_opf(
            &mut items,
            r#"id="second" href="notes.xhtml""#,
            r#"id="second" fallback="second" href="notes.xhtml""#,
        );
        assert_eq!(error(&items), ErrorKind::Invalid);
    }

    #[test]
    fn adr0001_i2_standard_html_doctype_needs_no_external_entities() {
        let mut items = fixture();
        items.insert(
            "OPS/navigation/toc.xhtml".into(),
            format!("<?xml version=\"1.0\"?><!-- production -->\n<!DOCTYPE html>\n{NAV}")
                .into_bytes(),
        );
        assert!(parse_package(&items).is_ok());
    }

    #[test]
    fn adr0001_i2_encryption_and_external_entities_are_reported() {
        let mut items = fixture();
        items.insert("META-INF/encryption.xml".into(), Vec::new());
        assert_eq!(error(&items), ErrorKind::Unsupported);
        items.remove("META-INF/encryption.xml");
        items.insert(
            "OPS/navigation/toc.xhtml".into(),
            format!(r#"<!DOCTYPE html SYSTEM "https://example.invalid/catalog.dtd">{NAV}"#)
                .into_bytes(),
        );
        assert_eq!(error(&items), ErrorKind::Unsupported);
    }
}
