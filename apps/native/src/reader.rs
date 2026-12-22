//! The reader's book parsing, after the WebView's `lib/books.ts` (itself after the web reader `@749db96a`): EPUB
//! package, contents and chapters, comic page order, and the saved position. Nothing here touches the network or
//! the UI. EPUB chapters are reflowed into native text blocks; nothing in a book runs.
use roxmltree::{Document, Node, ParsingOptions};
use std::collections::HashMap;

/// Resolve `href` against the archive path `base` (a file), dropping any fragment; `None` when it leaves the book.
pub fn resolve_href(base: &str, href: &str) -> Option<String> {
    let clean = href.split('#').next()?.split('?').next()?;
    let scheme = clean
        .split_once(':')
        .is_some_and(|(s, _)| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c)));
    if clean.is_empty() || scheme {
        return None;
    }
    let decoded = percent_decode(clean);
    let mut parts: Vec<&str> = if decoded.starts_with('/') {
        Vec::new()
    } else {
        base.split('/')
            .collect::<Vec<_>>()
            .split_last()
            .map(|(_, d)| d.to_vec())
            .unwrap_or_default()
    };
    for seg in decoded.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            s => parts.push(s),
        }
    }
    Some(parts.join("/"))
}

pub(crate) fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |c: u8| (c as char).to_digit(16);
        if b[i] == b'%'
            && let (Some(h), Some(l)) = (b.get(i + 1).and_then(|c| hex(*c)), b.get(i + 2).and_then(|c| hex(*c)))
        {
            out.push((h * 16 + l) as u8);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_owned())
}

/// `path` with the fragment of the link it was resolved from.
fn with_fragment(path: String, href: &str) -> String {
    match href.split_once('#') {
        Some((_, f)) if !f.is_empty() => format!("{path}#{f}"),
        _ => path,
    }
}

fn parse(text: &str) -> Option<Document<'_>> {
    let opt = ParsingOptions {
        allow_dtd: true,
        ..ParsingOptions::default()
    };
    Document::parse_with_options(text, opt).ok()
}

fn named<'a, 'i>(root: Node<'a, 'i>, name: &'a str) -> impl Iterator<Item = Node<'a, 'i>> + 'a {
    root.descendants().filter(move |n| n.tag_name().name() == name)
}

fn text_of(n: Node) -> String {
    n.descendants()
        .filter(|d| d.is_text())
        .filter_map(|d| d.text())
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// The package document's path from `META-INF/container.xml`.
pub fn container_rootfile(xml: &str) -> Option<String> {
    let doc = parse(xml)?;
    named(doc.root(), "rootfile")
        .next()?
        .attribute("full-path")
        .map(str::to_owned)
}

#[derive(Debug, Default, PartialEq)]
pub struct Package {
    pub spine: Vec<String>,
    pub nav: Option<String>,
    pub ncx: Option<String>,
}

/// The reading order and contents documents of an OPF package at `opf_path`.
pub fn parse_opf(xml: &str, opf_path: &str) -> Option<Package> {
    let fixed = entities(xml);
    let doc = parse(&fixed)?;
    let mut manifest = Vec::new();
    for item in named(doc.root(), "item") {
        if let (Some(id), Some(path)) = (
            item.attribute("id"),
            item.attribute("href").and_then(|h| resolve_href(opf_path, h)),
        ) {
            let kind = item.attribute("media-type").unwrap_or_default();
            let props = item.attribute("properties").unwrap_or_default();
            manifest.push((id, path, kind, props));
        }
    }
    let find = |id: &str| manifest.iter().find(|m| m.0 == id);
    let spine = named(doc.root(), "itemref")
        .filter(|r| r.attribute("linear") != Some("no"))
        .filter_map(|r| find(r.attribute("idref")?).map(|m| m.1.clone()))
        .collect();
    let nav = manifest
        .iter()
        .find(|m| m.3.split_whitespace().any(|p| p == "nav"))
        .map(|m| m.1.clone());
    let toc = named(doc.root(), "spine").next().and_then(|s| s.attribute("toc"));
    let ncx = toc
        .and_then(find)
        .or_else(|| manifest.iter().find(|m| m.2 == "application/x-dtbncx+xml"))
        .map(|m| m.1.clone());
    Some(Package { spine, nav, ncx })
}

#[derive(Debug, Clone, PartialEq)]
pub struct TocEntry {
    pub label: String,
    /// The spine document (with the fragment the entry points at).
    pub path: String,
    pub depth: usize,
}

/// The table of contents of an EPUB 3 nav document.
pub fn parse_nav(xhtml: &str, nav_path: &str) -> Vec<TocEntry> {
    let fixed = entities(xhtml);
    let Some(doc) = parse(&fixed) else {
        return Vec::new();
    };
    let navs: Vec<Node> = named(doc.root(), "nav").collect();
    let is_toc = |n: &Node| {
        n.attributes()
            .any(|a| a.name() == "type" && a.value().split_whitespace().any(|v| v == "toc"))
    };
    let Some(toc) = navs.iter().find(|n| is_toc(n)).or(navs.first()).copied() else {
        return Vec::new();
    };
    named(toc, "a")
        .filter_map(|a| {
            let href = a.attribute("href")?;
            let path = resolve_href(nav_path, href)?;
            let label = text_of(a);
            let depth = a
                .ancestors()
                .take_while(|p| *p != toc)
                .filter(|p| p.tag_name().name() == "ol")
                .count();
            (!label.is_empty()).then(|| TocEntry {
                label,
                path: with_fragment(path, href),
                depth: depth.saturating_sub(1),
            })
        })
        .collect()
}

/// The table of contents of an EPUB 2 NCX document.
pub fn parse_ncx(xml: &str, ncx_path: &str) -> Vec<TocEntry> {
    let fixed = entities(xml);
    let Some(doc) = parse(&fixed) else {
        return Vec::new();
    };
    named(doc.root(), "navPoint")
        .filter_map(|p| {
            let label = named(p, "text").next().map(text_of).unwrap_or_default();
            let src = named(p, "content").next()?.attribute("src")?;
            let path = resolve_href(ncx_path, src)?;
            let depth = p
                .ancestors()
                .skip(1)
                .filter(|a| a.tag_name().name() == "navPoint")
                .count();
            (!label.is_empty()).then(|| TocEntry {
                label,
                path: with_fragment(path, src),
                depth,
            })
        })
        .collect()
}

/// One block of a reflowed chapter.
#[derive(Debug, Clone, PartialEq)]
pub enum Block {
    Heading(u8, String),
    Para(String),
    Quote(String),
    Item(String),
    Pre(String),
    /// An image, by its archive path.
    // The archive path and the alt text.
    Image(String, String),
    Rule,
}

fn entities(text: &str) -> String {
    crate::reader_entities::decode_named_entities(text)
}

/// A parsed chapter: its rendered blocks (with anchors and inline markup) plus extracted footnotes.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Chapter {
    pub blocks: Vec<ChapterBlock>,
    pub footnotes: HashMap<String, Footnote>,
}

/// One chapter block paired with Slint `StyledText` markdown and any HTML `id`/`xml:id` anchors it contains.
#[derive(Debug, Clone, PartialEq)]
pub struct ChapterBlock {
    pub block: Block,
    pub markup: String,
    pub anchors: Vec<String>,
}

/// An inline footnote/endnote extracted from an EPUB chapter.
#[derive(Debug, Clone, PartialEq)]
pub struct Footnote {
    pub id: String,
    pub text: String,
    pub markup: String,
    pub target: String,
}

#[derive(Clone, Copy, Default)]
struct InlineState {
    bold: bool,
    italic: bool,
    underline: bool,
    code: bool,
    sup: bool,
    /// How many elements deep; see `MAX_DEPTH`.
    depth: u16,
}

/// Elements nested deeper than this are left out: a broken book must not overflow the stack.
const MAX_DEPTH: u16 = 256;

/// `[text](granary-…:target)` for a link inside the book, else the text alone.
fn push_link(md: &mut String, c: Node, base: &str, state: InlineState, plain: &str, inner: &str) {
    let target = c.attribute("href").and_then(|h| resolve_link_target(base, h));
    let Some(target) = target.filter(|_| !inner.trim().is_empty()) else {
        md.push_str(inner);
        return;
    };
    let plain = plain.trim();
    let is_noteref = has_attr_token(c, "type", &["noteref"])
        || has_attr_token(c, "role", &["doc-noteref"])
        || state.sup
        || (plain.starts_with('[') && plain.ends_with(']') && plain.len() <= 8);
    let scheme = if is_noteref { "granary-note" } else { "granary-book" };
    md.push_str(&format!("[{}]({scheme}:{})", inner.trim(), escape_link_dest(&target)));
}

fn push_md_escaped(out: &mut String, text: &str) {
    for ch in text.chars() {
        match ch {
            '\\' | '*' | '_' | '[' | ']' | '`' | '<' | '>' | '~' => {
                out.push('\\');
                out.push(ch);
            }
            _ => out.push(ch),
        }
    }
}

fn escape_link_dest(url: &str) -> String {
    let mut out = String::with_capacity(url.len());
    for ch in url.chars() {
        match ch {
            '%' => out.push_str("%25"),
            ' ' => out.push_str("%20"),
            '(' => out.push_str("%28"),
            ')' => out.push_str("%29"),
            '<' => out.push_str("%3C"),
            '>' => out.push_str("%3E"),
            '\\' => out.push_str("%5C"),
            _ => out.push(ch),
        }
    }
    out
}

fn escape_leading_block_marker(md: &str) -> String {
    let trimmed = md.trim_start_matches(' ');
    let prefix_len = md.len() - trimmed.len();
    let needs_escape = trimmed.starts_with('#')
        || trimmed.starts_with('>')
        || trimmed.starts_with("---")
        || trimmed.starts_with("***")
        || trimmed.starts_with("___")
        || trimmed.starts_with("- ")
        || trimmed.starts_with("+ ");
    if !needs_escape {
        return md.to_owned();
    }
    let mut out = String::with_capacity(md.len() + 2);
    out.push_str(&md[..prefix_len]);
    out.push('\\');
    out.push_str(trimmed);
    out
}

fn has_attr_token(n: Node, attr_name: &str, tokens: &[&str]) -> bool {
    n.attributes().any(|a| {
        a.name() == attr_name
            && a.value()
                .split_whitespace()
                .any(|v| tokens.iter().any(|t| v.eq_ignore_ascii_case(t)))
    })
}

fn node_id<'a, 'i>(n: Node<'a, 'i>) -> Option<&'a str> {
    n.attributes()
        .find(|a| a.name() == "id")
        .map(|a| a.value())
        .filter(|v| !v.is_empty())
}

fn is_footnote_node(n: Node) -> bool {
    let name = n.tag_name().name();
    if has_attr_token(n, "type", &["footnote", "endnote", "rearnote", "note"])
        || has_attr_token(n, "role", &["doc-footnote", "doc-endnote"])
    {
        return true;
    }
    name == "aside" && node_id(n).is_some()
}

fn resolve_link_target(base: &str, href: &str) -> Option<String> {
    let trimmed = href.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(frag) = trimmed.strip_prefix('#') {
        if frag.is_empty() {
            return None;
        }
        return Some(format!("{base}#{frag}"));
    }
    let path = resolve_href(base, trimmed)?;
    Some(with_fragment(path, trimmed))
}

fn extract_node_plain_and_md(n: Node, base: &str, mut state: InlineState, plain: &mut String, md: &mut String) {
    if state.depth >= MAX_DEPTH {
        return;
    }
    state.depth += 1;
    for c in n.children() {
        if c.is_text() {
            let text = c.text().unwrap_or_default();
            let norm: String = text
                .chars()
                .map(|ch| if matches!(ch, '\n' | '\r') { ' ' } else { ch })
                .collect();
            plain.push_str(&norm);
            push_inline_md(md, &norm, state);
            continue;
        }
        if !c.is_element() {
            continue;
        }
        let name = c.tag_name().name();
        if SKIP.contains(&name) {
            continue;
        }
        match name {
            "br" => {
                plain.push('\n');
                md.push('\n');
            }
            "a" => {
                let mut inner_plain = String::new();
                let mut inner_md = String::new();
                extract_node_plain_and_md(c, base, state, &mut inner_plain, &mut inner_md);
                plain.push_str(&inner_plain);
                push_link(md, c, base, state, &inner_plain, &inner_md);
            }
            "b" | "strong" => {
                let mut next = state;
                next.bold = true;
                extract_node_plain_and_md(c, base, next, plain, md);
            }
            "i" | "em" | "cite" | "var" | "dfn" => {
                let mut next = state;
                next.italic = true;
                extract_node_plain_and_md(c, base, next, plain, md);
            }
            "u" | "ins" => {
                let mut next = state;
                next.underline = true;
                extract_node_plain_and_md(c, base, next, plain, md);
            }
            "code" | "kbd" | "samp" | "tt" => {
                let mut next = state;
                next.code = true;
                extract_node_plain_and_md(c, base, next, plain, md);
            }
            "sup" => {
                let mut next = state;
                next.sup = true;
                extract_node_plain_and_md(c, base, next, plain, md);
            }
            _ => extract_node_plain_and_md(c, base, state, plain, md),
        }
    }
}

fn push_inline_md(out: &mut String, text: &str, state: InlineState) {
    if text.is_empty() {
        return;
    }
    let trimmed = text.trim();
    if trimmed.is_empty() {
        out.push(' ');
        return;
    }
    let lead = text.starts_with(char::is_whitespace);
    let trail = text.ends_with(char::is_whitespace);
    if lead {
        out.push(' ');
    }
    let mut wrapped = String::new();
    if state.code {
        wrapped.push('`');
        wrapped.push_str(&trimmed.replace('`', "'"));
        wrapped.push('`');
    } else {
        push_md_escaped(&mut wrapped, trimmed);
    }
    let styled = if state.code {
        wrapped
    } else {
        let mut s = wrapped;
        if state.italic {
            s = format!("*{s}*");
        }
        if state.bold {
            s = format!("**{s}**");
        }
        if state.underline {
            s = format!("<u>{s}</u>");
        }
        s
    };
    out.push_str(&styled);
    if trail {
        out.push(' ');
    }
}

fn normalize_plain(raw: &str, pre: bool) -> String {
    if pre {
        raw.trim_matches('\n').to_owned()
    } else {
        raw.split('\n')
            .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
            .collect::<Vec<_>>()
            .join("\n")
            .trim()
            .to_owned()
    }
}

fn normalize_md(raw: &str, pre: bool) -> String {
    if pre {
        return raw.trim_matches('\n').to_owned();
    }
    let joined = raw
        .split('\n')
        .map(|l| escape_leading_block_marker(&l.split_whitespace().collect::<Vec<_>>().join(" ")))
        .collect::<Vec<_>>()
        .join("\n");
    joined.trim().to_owned()
}

const SKIP: &[&str] = &[
    "head", "script", "style", "iframe", "frame", "object", "embed", "form", "noscript", "audio", "video", "template",
];
const BLOCKS: &[&str] = &[
    "p",
    "div",
    "section",
    "article",
    "aside",
    "header",
    "footer",
    "main",
    "body",
    "blockquote",
    "li",
    "ul",
    "ol",
    "dl",
    "dt",
    "dd",
    "figure",
    "figcaption",
    "table",
    "tr",
    "td",
    "th",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "pre",
    "nav",
    "hr",
];

fn holds_blocks(n: Node) -> bool {
    n.descendants().skip(1).any(|d| {
        let name = d.tag_name().name();
        matches!(name, "img" | "image") || BLOCKS.contains(&name)
    })
}

struct Flow {
    path: String,
    out: Vec<ChapterBlock>,
    footnotes: HashMap<String, Footnote>,
    line: String,
    md: String,
    anchors: Vec<String>,
    kind: Kind,
    inline: InlineState,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Para,
    Heading(u8),
    Quote,
    Item,
    Pre,
}

impl Flow {
    fn record_anchor(&mut self, n: Node) {
        if let Some(id) = node_id(n)
            && !self.anchors.iter().any(|a| a == id)
        {
            self.anchors.push(id.to_owned());
        }
    }

    fn record_footnote(&mut self, n: Node) {
        let Some(id) = node_id(n) else {
            return;
        };
        let mut plain = String::new();
        let mut md = String::new();
        extract_node_plain_and_md(n, &self.path, InlineState::default(), &mut plain, &mut md);
        let text = normalize_plain(&plain, false);
        let markup = normalize_md(&md, false);
        if !text.is_empty() {
            self.footnotes.insert(
                id.to_owned(),
                Footnote {
                    id: id.to_owned(),
                    text,
                    markup,
                    target: format!("{}#{id}", self.path),
                },
            );
        }
    }

    fn flush(&mut self) {
        let pre = self.kind == Kind::Pre;
        let text = normalize_plain(&self.line, pre);
        let markup = normalize_md(&self.md, pre);
        self.line.clear();
        self.md.clear();
        // The ids of a wrapper without text of its own belong to the next block.
        if text.is_empty() {
            return;
        }
        let anchors = std::mem::take(&mut self.anchors);
        let block = match self.kind {
            Kind::Para => Block::Para(text),
            Kind::Heading(l) => Block::Heading(l, text),
            Kind::Quote => Block::Quote(text),
            Kind::Item => Block::Item(text),
            Kind::Pre => Block::Pre(text),
        };
        self.out.push(ChapterBlock { block, markup, anchors });
    }

    fn walk(&mut self, n: Node) {
        if self.inline.depth >= MAX_DEPTH {
            return;
        }
        self.inline.depth += 1;
        for c in n.children() {
            if c.is_text() {
                let text = c.text().unwrap_or_default();
                if self.kind == Kind::Pre {
                    self.line.push_str(text);
                    self.md.push_str(text);
                } else {
                    let norm: String = text
                        .chars()
                        .map(|ch| if matches!(ch, '\n' | '\r') { ' ' } else { ch })
                        .collect();
                    self.line.push_str(&norm);
                    push_inline_md(&mut self.md, &norm, self.inline);
                }
                continue;
            }
            if !c.is_element() {
                continue;
            }
            let name = c.tag_name().name();
            if SKIP.contains(&name) {
                continue;
            }
            if is_footnote_node(c) {
                self.record_footnote(c);
            }
            match name {
                "br" => {
                    self.line.push('\n');
                    self.md.push('\n');
                }
                "img" | "image" => {
                    let src = c
                        .attributes()
                        .find(|a| a.name() == "src" || a.name() == "href")
                        .map(|a| a.value());
                    if let Some(p) = src.and_then(|s| resolve_href(&self.path, s)) {
                        let alt = c.attribute("alt").unwrap_or_default().trim().to_owned();
                        self.flush();
                        self.record_anchor(c);
                        let anchors = std::mem::take(&mut self.anchors);
                        self.out.push(ChapterBlock {
                            block: Block::Image(p, alt),
                            markup: String::new(),
                            anchors,
                        });
                    }
                }
                "hr" => {
                    self.flush();
                    self.record_anchor(c);
                    let anchors = std::mem::take(&mut self.anchors);
                    self.out.push(ChapterBlock {
                        block: Block::Rule,
                        markup: String::new(),
                        anchors,
                    });
                }
                // A link around a picture or a whole block is walked like any wrapper below, or its content would be lost.
                "a" if self.kind != Kind::Pre && !holds_blocks(c) => {
                    self.record_anchor(c);
                    let mut inner_plain = String::new();
                    let mut inner_md = String::new();
                    extract_node_plain_and_md(c, &self.path, self.inline, &mut inner_plain, &mut inner_md);
                    self.line.push_str(&inner_plain);
                    push_link(&mut self.md, c, &self.path, self.inline, &inner_plain, &inner_md);
                }
                "b" | "strong" if self.kind != Kind::Pre => {
                    self.record_anchor(c);
                    let prev = self.inline;
                    self.inline.bold = true;
                    self.walk(c);
                    self.inline = prev;
                }
                "i" | "em" | "cite" | "var" | "dfn" if self.kind != Kind::Pre => {
                    self.record_anchor(c);
                    let prev = self.inline;
                    self.inline.italic = true;
                    self.walk(c);
                    self.inline = prev;
                }
                "u" | "ins" if self.kind != Kind::Pre => {
                    self.record_anchor(c);
                    let prev = self.inline;
                    self.inline.underline = true;
                    self.walk(c);
                    self.inline = prev;
                }
                "code" | "kbd" | "samp" | "tt" if self.kind != Kind::Pre => {
                    self.record_anchor(c);
                    let prev = self.inline;
                    self.inline.code = true;
                    self.walk(c);
                    self.inline = prev;
                }
                "sup" if self.kind != Kind::Pre => {
                    self.record_anchor(c);
                    let prev = self.inline;
                    self.inline.sup = true;
                    self.walk(c);
                    self.inline = prev;
                }
                _ if BLOCKS.contains(&name) => {
                    self.flush();
                    let outer = self.kind;
                    self.kind = match name {
                        "h1" => Kind::Heading(1),
                        "h2" => Kind::Heading(2),
                        "h3" | "h4" | "h5" | "h6" => Kind::Heading(3),
                        "blockquote" => Kind::Quote,
                        "li" | "dd" => Kind::Item,
                        "pre" => Kind::Pre,
                        _ => outer,
                    };
                    self.record_anchor(c);
                    self.walk(c);
                    self.flush();
                    self.kind = outer;
                }
                _ => {
                    self.record_anchor(c);
                    self.walk(c);
                }
            }
        }
        self.inline.depth -= 1;
    }
}

/// Parse an EPUB chapter into styled blocks, anchors, and footnotes; `None` when it is not readable XHTML.
pub fn chapter_content(xhtml: &str, path: &str) -> Option<Chapter> {
    let fixed = entities(xhtml);
    let doc = parse(&fixed)?;
    let body = named(doc.root(), "body").next().unwrap_or(doc.root_element());
    let mut flow = Flow {
        path: path.to_owned(),
        out: Vec::new(),
        footnotes: HashMap::new(),
        line: String::new(),
        md: String::new(),
        anchors: Vec::new(),
        kind: Kind::Para,
        inline: InlineState::default(),
    };
    flow.record_anchor(body);
    flow.walk(body);
    flow.flush();
    Some(Chapter {
        blocks: flow.out,
        footnotes: flow.footnotes,
    })
}

#[cfg(test)]
fn chapter_blocks(xhtml: &str, path: &str) -> Option<Vec<Block>> {
    chapter_content(xhtml, path).map(|c| c.blocks.into_iter().map(|b| b.block).collect())
}

/// Compare names the way people number pages (`page2` before `page10`), case-insensitively.
fn natural(a: &str, b: &str) -> std::cmp::Ordering {
    let (mut x, mut y) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (x.peek().copied(), y.peek().copied()) {
            (None, None) => return std::cmp::Ordering::Equal,
            (None, Some(_)) => return std::cmp::Ordering::Less,
            (Some(_), None) => return std::cmp::Ordering::Greater,
            (Some(c), Some(d)) if c.is_ascii_digit() && d.is_ascii_digit() => {
                let take = |it: &mut std::iter::Peekable<std::str::Chars>| {
                    let mut s = String::new();
                    while let Some(c) = it.peek().copied().filter(char::is_ascii_digit) {
                        s.push(c);
                        it.next();
                    }
                    s.trim_start_matches('0').to_owned()
                };
                let (m, n) = (take(&mut x), take(&mut y));
                let o = m.len().cmp(&n.len()).then_with(|| m.cmp(&n));
                if o.is_ne() {
                    return o;
                }
            }
            (Some(c), Some(d)) => {
                let o = c.to_lowercase().cmp(d.to_lowercase());
                if o.is_ne() {
                    return o;
                }
                x.next();
                y.next();
            }
        }
    }
}

/// A comic's pages: its images in natural order, skipping macOS metadata and hidden files.
pub fn comic_pages(entries: &[String]) -> Vec<String> {
    let mut pages: Vec<String> = entries.iter().filter(|e| crate::books::is_image(e)).cloned().collect();
    pages.sort_by(|a, b| natural(a, b));
    pages
}

/// The saved location for a fraction of the book.
pub fn fraction_location(fraction: f64) -> String {
    format!("fraction:{:.6}", fraction.clamp(0.0, 1.0))
}

/// Exact saved location for an EPUB chapter and scroll share, avoiding end-of-chapter rounding drift.
pub fn epub_location(chapter: usize, share: f64) -> String {
    format!("epub:{chapter}:{:.6}", share.clamp(0.0, 1.0))
}

/// Where to reopen a book: a `fraction:` location, else the stored progress (a CFI from the web reader is not
/// understood here).
pub fn restore_fraction(location: &str, progress: f64) -> f64 {
    location
        .trim()
        .strip_prefix("fraction:")
        .and_then(|v| v.parse::<f64>().ok())
        .filter(|v| v.is_finite())
        .or(Some(progress).filter(|p| p.is_finite()))
        .unwrap_or(0.0)
        .clamp(0.0, 1.0)
}

/// Restore an EPUB `(chapter, share)` position from `epub:<chapter>:<share>`, `fraction:<f>`, or `progress`.
pub fn restore_epub_position(location: &str, progress: f64, chapters: usize) -> (usize, f64) {
    if chapters == 0 {
        return (0, 0.0);
    }
    if let Some(rest) = location.trim().strip_prefix("epub:")
        && let Some((ch_s, sh_s)) = rest.split_once(':')
        && let (Ok(ch), Ok(sh)) = (ch_s.parse::<usize>(), sh_s.parse::<f64>())
        && sh.is_finite()
    {
        return (ch.min(chapters - 1), sh.clamp(0.0, 1.0));
    }
    let start = restore_fraction(location, progress);
    if start >= 1.0 - 1e-6 {
        return (chapters - 1, 1.0);
    }
    let scaled = start * chapters as f64;
    let at = (scaled.floor() as usize).min(chapters - 1);
    (at, (scaled - at as f64).clamp(0.0, 1.0))
}

/// The page (0-based) a fraction falls on, a page counting as read once shown.
pub fn page_for(fraction: f64, count: usize) -> usize {
    if count == 0 {
        return 0;
    }
    let p = (fraction * count as f64 - 0.0000005 * count as f64 - 1e-9).ceil() as i64 - 1;
    p.clamp(0, count as i64 - 1) as usize
}

#[cfg(test)]
#[allow(clippy::unwrap_used)] // test code
mod tests {
    use super::*;

    #[test]
    fn a_link_to_a_section_lands_on_its_first_block() {
        let html = r#"<html><body><p>One</p><section id="two"><div id="in"><h1>Two</h1></div></section></body></html>"#;
        let c = chapter_content(html, "a.xhtml").unwrap();
        assert_eq!(c.blocks[1].anchors, ["two", "in"]);
    }

    #[test]
    fn a_link_around_a_picture_or_heading_keeps_it() {
        let html = r#"<html><body><a href="big.xhtml"><img src="a.jpg" alt="Map"/></a><a href="b"><h1>One</h1></a></body></html>"#;
        assert_eq!(
            chapter_blocks(html, "a.xhtml").unwrap(),
            [
                Block::Image("a.jpg".into(), "Map".into()),
                Block::Heading(1, "One".into())
            ]
        );
    }

    #[test]
    fn package_and_contents_may_hold_html_entities() {
        let opf = r#"<package><metadata><title>A&nbsp;B</title></metadata><manifest><item id="c" href="c.xhtml"/></manifest><spine><itemref idref="c"/></spine></package>"#;
        assert_eq!(parse_opf(opf, "x.opf").unwrap().spine, ["c.xhtml"]);
        let ncx = r#"<ncx><navMap><navPoint><navLabel><text>A&nbsp;B</text></navLabel><content src="c.xhtml"/></navPoint></navMap></ncx>"#;
        assert_eq!(parse_ncx(ncx, "x.ncx")[0].path, "c.xhtml");
    }

    #[test]
    fn a_very_deep_chapter_is_cut_instead_of_overflowing_the_stack() {
        let deep = |tag: &str| {
            let (open, close) = (format!("<{tag}>").repeat(20_000), format!("</{tag}>").repeat(20_000));
            format!("<html><body><p>Before</p>{open}deep{close}<p>After</p></body></html>")
        };
        for tag in ["div", "span", "a"] {
            let text = deep(tag);
            // The size of a runtime worker's stack.
            let blocks = std::thread::Builder::new()
                .stack_size(2 * 1024 * 1024)
                .spawn(move || chapter_blocks(&text, "c.xhtml"))
                .unwrap()
                .join()
                .unwrap();
            if let Some(blocks) = blocks {
                assert_eq!(blocks.first(), Some(&Block::Para("Before".into())), "{tag}");
                assert_eq!(blocks.last(), Some(&Block::Para("After".into())), "{tag}");
            }
        }
    }

    #[test]
    fn links_to_file_names_with_spaces_come_back_unchanged() {
        let page = r##"<html><body><p>See <a href="part%201%20(a).xhtml#n%25">there</a><br/># not a heading</p></body></html>"##;
        let c = chapter_content(page, "c.xhtml").unwrap();
        let markup = &c.blocks[0].markup;
        let target = markup.split("granary-book:").nth(1).unwrap().split(')').next().unwrap();
        assert_eq!(percent_decode(target), "part 1 (a).xhtml#n%25");
        assert!(markup.contains("\n\\# not a heading"), "{markup}");
    }

    #[test]
    fn hrefs_resolve_inside_the_book() {
        assert_eq!(
            resolve_href("OEBPS/content.opf", "text/one.xhtml").unwrap(),
            "OEBPS/text/one.xhtml"
        );
        assert_eq!(
            resolve_href("OEBPS/text/one.xhtml", "../images/a%20b.jpg#x").unwrap(),
            "OEBPS/images/a b.jpg"
        );
        assert_eq!(resolve_href("a.xhtml", "../../etc/passwd"), None);
        assert_eq!(resolve_href("a.xhtml", "https://example.com/x"), None);
        assert_eq!(resolve_href("a.xhtml", "#note"), None);
    }

    #[test]
    fn package_contents_and_chapters() {
        let opf = r#"<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf"><manifest>
            <item id="nav" href="text/nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>
            <item id="c1" href="text/one.xhtml" media-type="application/xhtml+xml"/>
            <item id="c0" href="text/cover.xhtml" media-type="application/xhtml+xml"/>
            </manifest><spine><itemref idref="c0" linear="no"/><itemref idref="c1"/></spine></package>"#;
        let p = parse_opf(opf, "OEBPS/content.opf").unwrap();
        assert_eq!(p.spine, vec!["OEBPS/text/one.xhtml"]);
        assert_eq!(p.nav.as_deref(), Some("OEBPS/text/nav.xhtml"));

        let nav = r#"<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops"><body>
            <nav epub:type="toc"><ol><li><a href="one.xhtml">One</a><ol><li><a href="one.xhtml#b">Part&nbsp;B</a></li></ol></li></ol></nav>
            </body></html>"#;
        let toc = parse_nav(nav, "OEBPS/text/nav.xhtml");
        assert_eq!(toc[0].path, "OEBPS/text/one.xhtml");
        assert_eq!((toc[1].path.as_str(), toc[1].depth), ("OEBPS/text/one.xhtml#b", 1));

        let ch = r#"<html xmlns="http://www.w3.org/1999/xhtml"><head><title>x</title><style>p{}</style></head><body>
            <h1>One</h1><p>First
            <em>line</em><br/>second
            part</p><pre>code
line 2</pre><script>evil()</script>
            <div><img src="../images/cover.jpg" alt=" Cover "/></div><ul><li>a</li></ul><hr/><blockquote><p>q</p></blockquote></body></html>"#;
        let blocks = chapter_blocks(ch, "OEBPS/text/one.xhtml").unwrap();
        assert_eq!(
            blocks,
            vec![
                Block::Heading(1, "One".into()),
                Block::Para("First line\nsecond part".into()),
                Block::Pre("code\nline 2".into()),
                Block::Image("OEBPS/images/cover.jpg".into(), "Cover".into()),
                Block::Item("a".into()),
                Block::Rule,
                Block::Quote("q".into()),
            ]
        );
    }

    #[test]
    fn pages_sort_naturally_and_positions_round_trip() {
        let e: Vec<String> = [
            "p10.jpg",
            "p2.jpg",
            "__MACOSX/p1.jpg",
            "notes.txt",
            "dir/.hidden.png",
            "P1.PNG",
        ]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
        assert_eq!(comic_pages(&e), vec!["P1.PNG", "p2.jpg", "p10.jpg"]);
        for i in 1..=777 {
            assert_eq!(
                page_for(restore_fraction(&fraction_location(i as f64 / 777.0), 0.0), 777),
                i - 1
            );
        }
        assert_eq!(fraction_location(0.25), "fraction:0.250000");
        assert_eq!(restore_fraction("fraction:0.5", 0.1), 0.5);
        assert_eq!(restore_fraction("epubcfi(/6/4)", 0.3), 0.3);
        assert_eq!(restore_fraction("fraction:7", 0.0), 1.0);
        assert_eq!((page_for(0.0, 10), page_for(0.3, 10), page_for(1.0, 10)), (0, 2, 9));
    }

    #[test]
    fn html5_entities_inline_styles_links_footnotes_and_exact_restore() {
        // Direct entity decoder checks: preserves XML predefined entities, comments, CDATA, and unknown names.
        assert_eq!(
            entities("&trade; &rarr; &alpha; &LT;tag&GT; &amp; &unknown; <!-- &hearts; --> <![CDATA[&copy;]]>"),
            "™ → α &lt;tag&gt; &amp; &unknown; <!-- &hearts; --> <![CDATA[&copy;]]>"
        );

        let ch = r##"<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops"><body>
            <!-- &hearts; in comment -->
            <p id="intro"><strong>Bold</strong> and <em>italic</em> &trade; &rarr; &alpha; &LT;tag&GT; &amp;
            <code>x_1</code> <u>note</u>
            <a href="#fn1" epub:type="noteref">[1]</a>
            <a href="two.xhtml#sec">Ch&nbsp;2</a>
            <a href="https://example.com">ext</a></p>
            <aside id="fn1" epub:type="footnote"><p>Footnote body with <em>emphasis</em>.</p></aside>
            <pre>&lt;raw&gt; <![CDATA[&copy;]]></pre>
            </body></html>"##;
        let parsed = chapter_content(ch, "OEBPS/text/one.xhtml").unwrap();
        assert!(parsed.blocks[0].anchors.iter().any(|a| a == "intro"));
        assert!(parsed.blocks[0].markup.contains("**Bold**"));
        assert!(parsed.blocks[0].markup.contains("*italic*"));
        assert!(parsed.blocks[0].markup.contains("™"));
        assert!(parsed.blocks[0].markup.contains("→"));
        assert!(parsed.blocks[0].markup.contains("α"));
        assert!(parsed.blocks[0].markup.contains("`x_1`"));
        assert!(parsed.blocks[0].markup.contains("<u>note</u>"));
        assert!(
            parsed.blocks[0]
                .markup
                .contains("(granary-note:OEBPS/text/one.xhtml#fn1)")
        );
        assert!(
            parsed.blocks[0]
                .markup
                .contains("(granary-book:OEBPS/text/two.xhtml#sec)")
        );
        assert!(!parsed.blocks[0].markup.contains("https://example.com"));
        let note = parsed.footnotes.get("fn1").unwrap();
        assert!(note.text.contains("Footnote body with emphasis."));
        assert!(note.markup.contains("*emphasis*"));
        assert_eq!(note.target, "OEBPS/text/one.xhtml#fn1");

        // Pre block kept raw XML entities + literal CDATA.
        match &parsed.blocks.last().unwrap().block {
            Block::Pre(t) => assert_eq!(t, "<raw> &copy;"),
            other => panic!("expected pre block, got {other:?}"),
        }

        // Exact end-of-chapter restoration (zero drift across chapter boundary).
        let loc = epub_location(0, 1.0);
        assert_eq!(loc, "epub:0:1.000000");
        assert_eq!(restore_epub_position(&loc, 0.25, 4), (0, 1.0));
        assert_eq!(restore_epub_position(&epub_location(2, 0.375), 0.5, 4), (2, 0.375));
        assert_eq!(restore_epub_position("fraction:1.000000", 1.0, 4), (3, 1.0));
        assert_eq!(restore_epub_position("epubcfi(/6/4)", 0.5, 4), (2, 0.0));
        assert_eq!(restore_epub_position("epub:99:0.5", 0.0, 4), (3, 0.5));
    }
}
