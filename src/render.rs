#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: &str = "<html xmlns='http://www.w3.org/1999/xhtml'><head></head>";
    fn xhtml(body: &str) -> String {
        format!("{HEAD}<body>{body}</body></html>")
    }

    #[test]
    fn adr0001_i1_inert_markup_preserves_only_internal_links() {
        let source = xhtml(
            "<script>alarm()</script><form action='https://bad.test'><input /></form><p id='note' onclick='alarm()'><a href='chapter.xhtml#note'>Note</a><a href='https://bad.test'>External</a><img alt='Missing' src='https://bad.test/img.png' /></p>",
        );
        let rendered = render_source(
            &source,
            "chapter.xhtml",
            RenderSettings::default(),
            &|_, href| (href == "chapter.xhtml#note").then(|| ("text/html", &b""[..])),
        )
        .unwrap();
        assert!(rendered.body.contains("id=\"note\""));
        assert!(
            rendered
                .body
                .contains("data-megillah-href=\"chapter.xhtml#note\"")
        );
        assert!(rendered.body.contains("href=\"megillah-link://reader/"));
        assert!(rendered.body.contains("Missing"));
        for forbidden in ["<script", "<form", "<input", "onclick", "bad.test", "alarm"] {
            assert!(!rendered.body.contains(forbidden), "{forbidden}");
        }
    }

    #[test]
    fn adr0001_a1_layout_controls_preserve_ruby_and_math() {
        let source = xhtml(
            "<ruby>本<rt>ほん</rt></ruby><math xmlns='http://www.w3.org/1998/Math/MathML'><mfrac><mn>1</mn><mi>x</mi></mfrac></math>",
        );
        let rendered = render_source(
            &source,
            "chapter.xhtml",
            RenderSettings {
                vertical: true,
                font_size: 26,
            },
            &|_, _| None,
        )
        .unwrap();
        assert!(rendered.style.contains("vertical-rl"));
        assert!(rendered.style.contains("26px"));
        assert!(rendered.body.contains("<rt>ほん</rt>"));
        assert!(
            rendered
                .body
                .contains("<mfrac><mn>1</mn><mi>x</mi></mfrac>")
        );
    }

    #[test]
    fn adr0001_i1_svg_content_uses_a_safe_fallback() {
        let source = "<svg xmlns='http://www.w3.org/2000/svg'><title>&lt;Map&gt;</title><script>alarm()</script></svg>";
        assert!(matches!(
            parse_chapter(source, "map.svg").unwrap(),
            Node::Fallback(label, path) if label == "<Map>" && path == "map.svg"
        ));
        let rendered =
            render_source(source, "map.svg", RenderSettings::default(), &|_, _| None).unwrap();
        assert!(rendered.body.contains("&lt;Map&gt; (map.svg)"));
        assert!(!rendered.body.contains("alarm"));
    }

    #[test]
    fn adr0001_i1_styles_embed_only_book_resources() {
        let source = xhtml(
            "<style>@import 'https://bad.test';@font-face{font-family:Test;src:url(font.woff2)}p{color:/*# sourceMappingURL=https://bad.test/map */red;background-image:url(https://bad.test/p.png)} em{background-image:url(pic.png)}</style><p><em>test</em></p>",
        );
        let rendered = render_source(
            &source,
            "chapter.xhtml",
            RenderSettings::default(),
            &|_, href| match href {
                "font.woff2" => Some(("font/woff2", &b"font"[..])),
                "pic.png" => Some(("image/png", &b"image"[..])),
                _ => None,
            },
        )
        .unwrap();
        assert!(rendered.style.contains("data:font/woff2;base64,"));
        assert!(rendered.style.contains("data:image/png;base64,"));
        assert!(rendered.style.contains("color:red"));
        assert!(!rendered.style.contains("bad.test"));
        assert!(!rendered.style.contains("@import"));
    }
}

use std::fmt::Write;

use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use cssparser::{Delimiter, ParseError, Parser, Token};
use roxmltree::{Document, Node as XmlNode};

use crate::{Book, Error, ErrorKind, Node, package::parse_xml};

const XHTML: &str = "http://www.w3.org/1999/xhtml";
const SVG: &str = "http://www.w3.org/2000/svg";
const MATHML: &str = "http://www.w3.org/1998/Math/MathML";
const MAX_DEPTH: usize = 128;
const MAX_EMBED_BYTES: usize = 64 * 1024 * 1024;

#[derive(Clone, Copy, Debug)]
pub struct RenderSettings {
    pub vertical: bool,
    pub font_size: u16,
}

impl Default for RenderSettings {
    fn default() -> Self {
        Self {
            vertical: false,
            font_size: 18,
        }
    }
}

#[derive(Debug)]
pub struct RenderedChapter {
    pub body: String,
    pub style: String,
}

pub fn render_chapter(
    book: &Book,
    index: usize,
    settings: RenderSettings,
) -> Result<RenderedChapter, Error> {
    let (path, source) = book.source(index)?;
    render_source(source, path, settings, &|base, href| {
        let target = book.resolve(base, href).ok()?;
        book.resource(&target.path)
    })
}

fn xhtml_body<'a, 'input>(
    document: &'a Document<'input>,
    path: &str,
) -> Result<XmlNode<'a, 'input>, Error> {
    let html = document.root_element();
    if !html.has_tag_name((XHTML, "html")) {
        return Err(Error::new(
            ErrorKind::Invalid,
            path,
            "expected XHTML html element",
        ));
    }
    html.children()
        .find(|child| child.has_tag_name((XHTML, "body")))
        .ok_or_else(|| Error::new(ErrorKind::Invalid, path, "expected XHTML body"))
}

fn svg_alternative<'a>(document: &'a Document<'_>) -> Option<&'a str> {
    let svg = document.root_element();
    svg.has_tag_name((SVG, "svg")).then(|| {
        svg.children()
            .find(|node| node.has_tag_name((SVG, "title")))
            .and_then(|node| node.text())
            .unwrap_or("Unsupported SVG content")
    })
}

pub(crate) fn parse_chapter(source: &str, path: &str) -> Result<Node, Error> {
    let document = parse_xml(source, path)?;
    if let Some(label) = svg_alternative(&document) {
        return Ok(Node::Fallback(label.into(), path.into()));
    }
    Ok(project_node(xhtml_body(&document, path)?, path, 0)
        .unwrap_or_else(|| Node::Element("body".into(), Vec::new())))
}

fn project_node(node: XmlNode<'_, '_>, path: &str, depth: usize) -> Option<Node> {
    if node.is_text() {
        return Some(Node::TextRun(node.text()?.into()));
    }
    if !node.is_element() || silently_omit(node) {
        return None;
    }
    if depth > MAX_DEPTH {
        return Some(Node::Fallback(
            "Content nesting is too deep".into(),
            path.into(),
        ));
    }
    if node.has_tag_name((XHTML, "img")) {
        let alt = node.attribute("alt").unwrap_or_default();
        let Some(target) = node
            .attribute("src")
            .and_then(|src| crate::archive::resolve_uri(path, src).ok())
        else {
            return Some(Node::Fallback(alternative(node).into(), path.into()));
        };
        return Some(Node::Image(target.path, alt.into()));
    }
    let Some(name) = allowed_element(node) else {
        return Some(Node::Fallback(alternative(node).into(), path.into()));
    };
    Some(Node::Element(
        name.into(),
        node.children()
            .filter_map(|child| project_node(child, path, depth + 1))
            .collect(),
    ))
}

type Resource<'a> = dyn Fn(&str, &str) -> Option<(&'a str, &'a [u8])> + 'a;

fn render_source<'a>(
    source: &str,
    path: &str,
    settings: RenderSettings,
    resource: &Resource<'a>,
) -> Result<RenderedChapter, Error> {
    let document = parse_xml(source, path)?;
    let mode = if settings.vertical {
        "vertical-rl"
    } else {
        "horizontal-tb"
    };
    let size = settings.font_size.clamp(8, 96);
    let layout =
        format!(".megillah-chapter{{writing-mode:{mode}!important;font-size:{size}px!important}}");
    if let Some(label) = svg_alternative(&document) {
        let mut body =
            String::from("<div class=\"megillah-chapter\"><p class=\"megillah-fallback\">");
        escape(&mut body, label);
        body.push_str(" (");
        escape(&mut body, path);
        body.push_str(")</p></div>");
        return Ok(RenderedChapter {
            body,
            style: layout,
        });
    }
    let body = xhtml_body(&document, path)?;
    let root = document.root_element();
    let mut renderer = Renderer {
        resource,
        embedded_bytes: 0,
        chapter_path: path,
    };
    let mut style = String::new();

    for node in root
        .children()
        .filter(|node| node.has_tag_name((XHTML, "head")))
        .flat_map(|head| head.children())
        .chain(body.children())
    {
        if node.has_tag_name((XHTML, "style")) {
            if let Some(css) = node.text() {
                style.push_str(&renderer.stylesheet(css, path));
            }
        } else if node.has_tag_name((XHTML, "link"))
            && node
                .attribute("rel")
                .unwrap_or_default()
                .split_ascii_whitespace()
                .any(|value| value.eq_ignore_ascii_case("stylesheet"))
            && let Some(href) = node.attribute("href")
            && let Some(("text/css", bytes)) = resource(path, href)
            && let Ok(css) = std::str::from_utf8(bytes)
        {
            let css_path = crate::archive::resolve_uri(path, href)?.path;
            style.push_str(&renderer.stylesheet(css, &css_path));
        }
    }

    style.push_str(&layout);
    let mut html = String::from("<div");
    let classes = format!(
        "megillah-chapter {}",
        body.attribute("class").unwrap_or_default()
    );
    attribute(&mut html, "class", classes.trim_end());
    if let Some(inline) = body.attribute("style").filter(|css| !css.contains('<')) {
        let sheet = renderer.declarations(&mut Parser::new(inline), path, false);
        if !sheet.is_empty() {
            attribute(&mut html, "style", &sheet);
        }
    }
    for name in ["id", "dir", "lang"] {
        if let Some(value) = body.attribute(name).or_else(|| root.attribute(name)) {
            attribute(&mut html, name, value);
        }
    }
    html.push('>');
    for child in body.children() {
        renderer.html(child, 0, &mut html);
    }
    html.push_str("</div>");
    Ok(RenderedChapter { body: html, style })
}

fn silently_omit(node: XmlNode<'_, '_>) -> bool {
    matches!(
        node.tag_name().name(),
        "head" | "style" | "script" | "template" | "link" | "meta" | "base"
    )
}

fn allowed_element<'a>(node: XmlNode<'a, '_>) -> Option<&'a str> {
    let tag = node.tag_name();
    let name = tag.name();
    match tag.namespace() {
        Some(XHTML)
            if matches!(
                name,
                "body"
                    | "a"
                    | "abbr"
                    | "address"
                    | "article"
                    | "aside"
                    | "b"
                    | "bdi"
                    | "bdo"
                    | "blockquote"
                    | "br"
                    | "caption"
                    | "cite"
                    | "code"
                    | "col"
                    | "colgroup"
                    | "dd"
                    | "dfn"
                    | "div"
                    | "dl"
                    | "dt"
                    | "em"
                    | "figcaption"
                    | "figure"
                    | "footer"
                    | "h1"
                    | "h2"
                    | "h3"
                    | "h4"
                    | "h5"
                    | "h6"
                    | "header"
                    | "hr"
                    | "i"
                    | "img"
                    | "kbd"
                    | "li"
                    | "main"
                    | "mark"
                    | "nav"
                    | "ol"
                    | "p"
                    | "pre"
                    | "q"
                    | "rp"
                    | "rt"
                    | "ruby"
                    | "s"
                    | "samp"
                    | "section"
                    | "small"
                    | "span"
                    | "strong"
                    | "sub"
                    | "sup"
                    | "table"
                    | "tbody"
                    | "td"
                    | "tfoot"
                    | "th"
                    | "thead"
                    | "time"
                    | "tr"
                    | "u"
                    | "ul"
                    | "var"
                    | "wbr"
            ) =>
        {
            Some(name)
        }
        Some(MATHML)
            if matches!(
                name,
                "math"
                    | "merror"
                    | "mfrac"
                    | "mi"
                    | "mmultiscripts"
                    | "mn"
                    | "mo"
                    | "mover"
                    | "mpadded"
                    | "mphantom"
                    | "mprescripts"
                    | "mroot"
                    | "mrow"
                    | "ms"
                    | "mspace"
                    | "msqrt"
                    | "mstyle"
                    | "msub"
                    | "msubsup"
                    | "msup"
                    | "mtable"
                    | "mtd"
                    | "mtext"
                    | "mtr"
                    | "munder"
                    | "munderover"
                    | "none"
                    | "semantics"
            ) =>
        {
            Some(name)
        }
        _ => None,
    }
}

fn alternative<'a>(node: XmlNode<'a, '_>) -> &'a str {
    node.attribute("alt")
        .or_else(|| node.attribute("aria-label"))
        .unwrap_or("Unsupported content")
}

fn attribute(html: &mut String, name: &str, value: &str) {
    write!(html, " {name}=\"").unwrap();
    escape(html, value);
    html.push('"');
}

fn escape(html: &mut String, text: &str) {
    for char in text.chars() {
        match char {
            '&' => html.push_str("&amp;"),
            '<' => html.push_str("&lt;"),
            '>' => html.push_str("&gt;"),
            '"' => html.push_str("&quot;"),
            '\'' => html.push_str("&#39;"),
            _ => html.push(char),
        }
    }
}

struct Renderer<'a, 'r> {
    resource: &'r Resource<'a>,
    embedded_bytes: usize,
    chapter_path: &'r str,
}

impl Renderer<'_, '_> {
    fn fallback(&self, html: &mut String, node: XmlNode<'_, '_>, label: &str) {
        html.push_str("<span class=\"megillah-fallback\"");
        if let Some(id) = node.attribute("id") {
            attribute(html, "id", id);
        }
        html.push('>');
        escape(html, label);
        html.push_str(" (");
        escape(html, self.chapter_path);
        html.push_str(")</span>");
    }

    fn html(&mut self, node: XmlNode<'_, '_>, depth: usize, html: &mut String) {
        if let Some(text) = node.text().filter(|_| node.is_text()) {
            escape(html, text);
            return;
        }
        if !node.is_element() || silently_omit(node) {
            return;
        }
        if depth > MAX_DEPTH {
            self.fallback(html, node, "Content nesting is too deep");
            return;
        }
        let Some(name) = allowed_element(node) else {
            self.fallback(html, node, alternative(node));
            return;
        };
        let name = if name == "body" { "div" } else { name };

        let image = if name == "img" {
            let Some(uri) = node
                .attribute("src")
                .and_then(|href| self.data_uri(self.chapter_path, href, false))
            else {
                self.fallback(html, node, alternative(node));
                return;
            };
            Some(uri)
        } else {
            None
        };
        write!(html, "<{name}").unwrap();
        for key in ["id", "class", "title", "dir", "lang"] {
            if let Some(value) = node.attribute(key).or_else(|| match key {
                "lang" => node.attribute(("http://www.w3.org/XML/1998/namespace", "lang")),
                _ => None,
            }) {
                attribute(html, key, value);
            }
        }
        if name == "a"
            && let Some(href) = node.attribute("href")
            && (self.resource)(self.chapter_path, href).is_some()
        {
            let link = format!(
                "{}{}",
                crate::CHAPTER_LINK_PREFIX,
                URL_SAFE_NO_PAD.encode(href)
            );
            attribute(html, "href", &link);
            attribute(html, "data-megillah-href", href);
        }
        if matches!(name, "td" | "th" | "col" | "colgroup") {
            for key in ["colspan", "rowspan", "span"] {
                if let Some(value) = node
                    .attribute(key)
                    .filter(|value| value.parse::<u16>().is_ok())
                {
                    attribute(html, key, value);
                }
            }
        }
        if name == "math"
            && let Some(display @ ("block" | "inline")) = node.attribute("display")
        {
            attribute(html, "display", display);
        }
        if let Some(inline) = node.attribute("style").filter(|css| !css.contains('<')) {
            let style = self.declarations(&mut Parser::new(inline), self.chapter_path, false);
            if !style.is_empty() {
                attribute(html, "style", &style);
            }
        }
        if let Some(image) = image {
            attribute(html, "alt", node.attribute("alt").unwrap_or_default());
            attribute(html, "src", &image);
            for key in ["width", "height"] {
                if let Some(value) = node
                    .attribute(key)
                    .filter(|value| value.parse::<u16>().is_ok())
                {
                    attribute(html, key, value);
                }
            }
        }
        html.push('>');
        if !matches!(name, "br" | "col" | "hr" | "img" | "wbr") {
            for child in node.children() {
                self.html(child, depth + 1, html);
            }
            write!(html, "</{name}>").unwrap();
        }
    }

    fn data_uri(&mut self, base: &str, href: &str, font: bool) -> Option<String> {
        let (mime, bytes) = (self.resource)(base, href)?;
        let allowed = if font {
            matches!(
                mime,
                "font/otf"
                    | "font/ttf"
                    | "font/woff"
                    | "font/woff2"
                    | "application/font-woff"
                    | "application/vnd.ms-opentype"
            )
        } else {
            matches!(
                mime,
                "image/png" | "image/jpeg" | "image/gif" | "image/webp" | "image/avif"
            )
        };
        let total = self.embedded_bytes.checked_add(bytes.len())?;
        if !allowed || total > MAX_EMBED_BYTES {
            return None;
        }
        self.embedded_bytes = total;
        Some(format!("data:{mime};base64,{}", STANDARD.encode(bytes)))
    }

    fn stylesheet(&mut self, css: &str, base: &str) -> String {
        let mut output = String::new();
        // A style element contains raw text in HTML. Never return an HTML opener.
        if css.contains('<') {
            return output;
        }
        let mut parser = Parser::new(css);
        let mut rule_start = parser.position();
        while let Ok(token) = parser.next() {
            match token {
                Token::Semicolon => rule_start = parser.position(),
                Token::CurlyBracketBlock => {
                    let prefix = parser.slice_from(rule_start).trim_end_matches('{').trim();
                    let font = prefix.eq_ignore_ascii_case("@font-face");
                    let ordinary = !prefix.is_empty()
                        && !prefix.starts_with('@')
                        && !prefix.contains([';', '{', '}', '@', '(', ')'])
                        && !prefix.contains("/*");
                    if font || ordinary {
                        let declarations: Result<_, ParseError<()>> = parser
                            .parse_nested_block(|input| Ok(self.declarations(input, base, font)));
                        if let Ok(declarations) = declarations
                            && !declarations.is_empty()
                        {
                            if font {
                                write!(output, "@font-face{{{declarations}}}").unwrap();
                            } else {
                                let prefix = if matches!(prefix, "html" | "body" | ":root") {
                                    ".megillah-chapter".to_string()
                                } else {
                                    format!(":where(.megillah-chapter) :is({prefix})")
                                };
                                write!(output, "{prefix}{{{declarations}}}").unwrap();
                            }
                        }
                    } else {
                        let _: Result<_, ParseError<()>> = parser.parse_nested_block(|nested| {
                            while nested.next().is_ok() {}
                            Ok(())
                        });
                    }
                    rule_start = parser.position();
                }
                _ => {}
            }
        }
        output
    }

    fn declarations(&mut self, input: &mut Parser<'_>, base: &str, font: bool) -> String {
        let mut output = String::new();
        while !input.is_exhausted() {
            if let Ok(declaration) = input.parse_until_after(Delimiter::Semicolon, |input| {
                let property = input.expect_ident_cloned()?.to_ascii_lowercase();
                input.expect_colon()?;
                if !allowed_property(&property, font) {
                    return Err(ParseError::custom(()));
                }
                let value = self.css_value(input, base, font, 0)?;
                Ok(format!("{property}:{};", value.trim()))
            }) {
                output.push_str(&declaration);
            }
        }
        output
    }

    fn css_value<'i>(
        &mut self,
        input: &mut Parser<'i>,
        base: &str,
        font: bool,
        depth: usize,
    ) -> Result<String, ParseError<()>> {
        if depth > MAX_DEPTH {
            return Err(ParseError::custom(()));
        }
        let mut value = String::new();
        while !input.is_exhausted() {
            let start = input.position();
            let token = input.next_including_whitespace_and_comments()?.clone();
            match token {
                Token::Comment(_) => value.push(' '),
                Token::UnquotedUrl(href) => {
                    let url = self
                        .data_uri(base, &href, font)
                        .ok_or_else(|| ParseError::custom(()))?;
                    write!(value, "url(\"{url}\")").unwrap();
                }
                Token::Function(name) if name.eq_ignore_ascii_case("url") => {
                    let href =
                        input.parse_nested_block(|nested| Ok(nested.expect_string_cloned()?))?;
                    let url = self
                        .data_uri(base, &href, font)
                        .ok_or_else(|| ParseError::custom(()))?;
                    write!(value, "url(\"{url}\")").unwrap();
                }
                Token::Function(name)
                    if matches!(
                        name.to_ascii_lowercase().as_str(),
                        "rgb"
                            | "rgba"
                            | "hsl"
                            | "hsla"
                            | "format"
                            | "calc"
                            | "min"
                            | "max"
                            | "clamp"
                            | "linear-gradient"
                            | "radial-gradient"
                    ) =>
                {
                    let nested = input.parse_nested_block(|nested| {
                        self.css_value(nested, base, font, depth + 1)
                    })?;
                    write!(value, "{name}({nested})").unwrap();
                }
                Token::Ident(_)
                | Token::Hash(_)
                | Token::IDHash(_)
                | Token::QuotedString(_)
                | Token::Number { .. }
                | Token::Percentage { .. }
                | Token::Dimension { .. }
                | Token::WhiteSpace(_)
                | Token::Comma
                | Token::Delim('+' | '-' | '/' | '*' | '!') => {
                    value.push_str(input.slice_from(start))
                }
                _ => return Err(ParseError::custom(())),
            }
        }
        Ok(value)
    }
}

fn allowed_property(property: &str, font: bool) -> bool {
    if font {
        return matches!(
            property,
            "font-family"
                | "font-style"
                | "font-weight"
                | "font-display"
                | "font-stretch"
                | "src"
                | "unicode-range"
        );
    }
    matches!(
        property,
        "background"
            | "background-color"
            | "background-image"
            | "border"
            | "border-collapse"
            | "border-color"
            | "border-radius"
            | "border-spacing"
            | "border-style"
            | "border-width"
            | "color"
            | "direction"
            | "display"
            | "float"
            | "clear"
            | "font"
            | "font-family"
            | "font-size"
            | "font-style"
            | "font-variant"
            | "font-variant-caps"
            | "font-weight"
            | "height"
            | "hyphens"
            | "letter-spacing"
            | "line-height"
            | "list-style"
            | "list-style-image"
            | "list-style-position"
            | "list-style-type"
            | "margin"
            | "margin-block"
            | "margin-inline"
            | "margin-top"
            | "margin-right"
            | "margin-bottom"
            | "margin-left"
            | "max-height"
            | "max-width"
            | "min-height"
            | "min-width"
            | "opacity"
            | "overflow-wrap"
            | "padding"
            | "padding-block"
            | "padding-inline"
            | "padding-top"
            | "padding-right"
            | "padding-bottom"
            | "padding-left"
            | "ruby-align"
            | "ruby-position"
            | "text-align"
            | "text-combine-upright"
            | "text-decoration"
            | "text-emphasis"
            | "text-indent"
            | "text-orientation"
            | "text-shadow"
            | "text-transform"
            | "vertical-align"
            | "white-space"
            | "width"
            | "word-break"
            | "word-spacing"
    )
}
