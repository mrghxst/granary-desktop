//! The reader's book parsing, after the WebView's `lib/books.ts` (itself after the web reader `@749db96a`): EPUB
//! package, contents and chapters, comic page order, and the saved position. Nothing here touches the network or
//! the UI. EPUB chapters are reflowed into native text blocks; nothing in a book runs.
use roxmltree::{Document, Node, ParsingOptions};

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

fn percent_decode(s: &str) -> String {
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

/// HTML entities XHTML books use without declaring them (XML knows only five).
const ENTITIES: &[(&str, &str)] = &[
    ("&nbsp;", "\u{a0}"),
    ("&mdash;", "—"),
    ("&ndash;", "–"),
    ("&hellip;", "…"),
    ("&lsquo;", "‘"),
    ("&rsquo;", "’"),
    ("&ldquo;", "“"),
    ("&rdquo;", "”"),
    ("&laquo;", "«"),
    ("&raquo;", "»"),
    ("&copy;", "©"),
    ("&shy;", "\u{ad}"),
    ("&Auml;", "Ä"),
    ("&auml;", "ä"),
    ("&Ouml;", "Ö"),
    ("&ouml;", "ö"),
    ("&Uuml;", "Ü"),
    ("&uuml;", "ü"),
    ("&szlig;", "ß"),
    ("&egrave;", "è"),
    ("&eacute;", "é"),
    ("&ecirc;", "ê"),
    ("&agrave;", "à"),
    ("&ccedil;", "ç"),
    ("&ntilde;", "ñ"),
    ("&oacute;", "ó"),
    ("&aacute;", "á"),
    ("&iacute;", "í"),
    ("&uacute;", "ú"),
    ("&euro;", "€"),
    ("&bull;", "•"),
];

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
    let doc = parse(xml)?;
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
    let Some(doc) = parse(xml) else {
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
    let mut s = text.to_owned();
    for (from, to) in ENTITIES {
        if s.contains(from) {
            s = s.replace(from, to);
        }
    }
    s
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

struct Flow {
    path: String,
    out: Vec<Block>,
    line: String,
    kind: Kind,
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
    fn flush(&mut self) {
        let text = if self.kind == Kind::Pre {
            self.line.trim_matches('\n').to_owned()
        } else {
            self.line
                .split('\n')
                .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
                .collect::<Vec<_>>()
                .join("\n")
                .trim()
                .to_owned()
        };
        self.line.clear();
        if text.is_empty() {
            return;
        }
        self.out.push(match self.kind {
            Kind::Para => Block::Para(text),
            Kind::Heading(l) => Block::Heading(l, text),
            Kind::Quote => Block::Quote(text),
            Kind::Item => Block::Item(text),
            Kind::Pre => Block::Pre(text),
        });
    }

    fn walk(&mut self, n: Node) {
        for c in n.children() {
            if c.is_text() {
                let text = c.text().unwrap_or_default();
                if self.kind == Kind::Pre {
                    self.line.push_str(text);
                } else {
                    for ch in text.chars() {
                        self.line.push(if matches!(ch, '\n' | '\r') { ' ' } else { ch });
                    }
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
            match name {
                "br" => self.line.push('\n'),
                "img" | "image" => {
                    let src = c
                        .attributes()
                        .find(|a| a.name() == "src" || a.name() == "href")
                        .map(|a| a.value());
                    if let Some(p) = src.and_then(|s| resolve_href(&self.path, s)) {
                        let alt = c.attribute("alt").unwrap_or_default().trim().to_owned();
                        self.flush();
                        self.out.push(Block::Image(p, alt));
                    }
                }
                "hr" => {
                    self.flush();
                    self.out.push(Block::Rule);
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
                    self.walk(c);
                    self.flush();
                    self.kind = outer;
                }
                _ => self.walk(c),
            }
        }
    }
}

/// A chapter as text blocks and images, in reading order; `None` when it is not XHTML this reader can read.
// shortcut: inline styling (italics, bold, links) and book CSS are dropped; render runs of text if readers miss them.
pub fn chapter_blocks(xhtml: &str, path: &str) -> Option<Vec<Block>> {
    let fixed = entities(xhtml);
    let doc = parse(&fixed)?;
    let body = named(doc.root(), "body").next().unwrap_or(doc.root_element());
    let mut flow = Flow {
        path: path.to_owned(),
        out: Vec::new(),
        line: String::new(),
        kind: Kind::Para,
    };
    flow.walk(body);
    flow.flush();
    Some(flow.out)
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
    const IMAGE: &[&str] = &["jpg", "jpeg", "png", "webp", "gif", "avif", "bmp"];
    let mut pages: Vec<String> = entries
        .iter()
        .filter(|e| {
            let lower = e.to_ascii_lowercase();
            let file = lower.rsplit('/').next().unwrap_or_default();
            !lower.starts_with("__macosx/")
                && !file.starts_with('.')
                && file.rsplit_once('.').is_some_and(|(_, x)| IMAGE.contains(&x))
        })
        .cloned()
        .collect();
    pages.sort_by(|a, b| natural(a, b));
    pages
}

/// The saved location for a fraction of the book.
pub fn fraction_location(fraction: f64) -> String {
    format!("fraction:{:.6}", fraction.clamp(0.0, 1.0))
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
}
