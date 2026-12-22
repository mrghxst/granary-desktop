//! The reader page, after the WebView's `Reader.tsx` and its EPUB, PDF and comic views. The saved place is read before
//! anything opens (so page 1 is never saved over it) and saved a second after the reader settles and when it closes,
//! as a `fraction:` location. An EPUB position is the chapter index plus the scrolled share of it, over the spine; a
//! page position counts the page on screen as read. Look (text size, colours, right to left) stays on this computer.
use crate::app::{ctx, spawn};
use crate::nav::Route;
use crate::reader::{self, Block, ChapterBlock, Footnote, TocEntry};
use crate::silo::CommandError;
use crate::{AppWindow, ReadBlock, Reader, TocLine};
use granary_silo_api::catalog::{CatalogItemDetail, FileVersion};
use serde::{Deserialize, Serialize};
use slint::{ComponentHandle, Image, Model, ModelRc, SharedString, StyledText, Timer, TimerMode, VecModel};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

const FONT_SIZES: [i32; 8] = [80, 90, 100, 110, 120, 135, 150, 170];
/// Images inside a chapter and comic pages are decoded no larger than this (they are shown fitted).
const MAX_IMAGE: (u32, u32) = (2400, 3200);

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Look {
    theme: String,
    font_size: i32,
    rtl: bool,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            theme: "dark".into(),
            font_size: 110,
            rtl: false,
        }
    }
}

fn look_path() -> std::path::PathBuf {
    crate::paths::config_dir().join("reader.json")
}

fn load_look() -> Look {
    let mut l: Look = std::fs::read(look_path())
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    if !["dark", "sepia", "light"].contains(&l.theme.as_str()) {
        l.theme = "dark".into();
    }
    if !FONT_SIZES.contains(&l.font_size) {
        l.font_size = 110;
    }
    l
}

fn save_look(l: &Look) {
    let path = look_path();
    if let Ok(json) = serde_json::to_vec_pretty(l)
        && let Err(e) = granary_silo_api::registry::write_atomic(&path, &json)
    {
        tracing::warn!(%e, "reader look not saved");
    }
}

#[derive(Default)]
enum Body {
    #[default]
    None,
    Epub {
        spine: Vec<String>,
        toc: Vec<TocEntry>,
        chapter: usize,
        share: f64,
        anchors: HashMap<String, i32>,
        footnotes: HashMap<String, Footnote>,
        jump_history: Vec<(usize, f64)>,
        footnote_target: Option<String>,
    },
    Pdf {
        bytes: Arc<Vec<u8>>,
        pages: u32,
        page: u32,
        /// The width the page on screen was rendered at.
        shown: u32,
    },
    Comic {
        pages: Vec<String>,
        page: usize,
    },
}

type PendingSave = (f64, String, Option<(usize, f64)>);

#[derive(Default)]
struct Book {
    /// Bumped per book: results for an earlier one are dropped (and its handle closed).
    generation: u64,
    render: u64,
    target: Option<crate::silo::SaveTarget>,
    revision: u64,
    sending: bool,
    picture_scope: Arc<()>,
    pictures: HashMap<usize, String>,
    nearby: std::collections::HashSet<usize>,
    content: String,
    file: String,
    handle: Option<String>,
    body: Body,
    fraction: f64,
    saved: f64,
    saved_epub: Option<(usize, f64)>,
    pending: Option<PendingSave>,
    timer: Timer,
    next: Option<String>,
    width: u32,
    look: Look,
}

thread_local! {
    static BOOK: RefCell<Book> = RefCell::new(Book::default());
}

fn with<T>(f: impl FnOnce(&mut Book) -> T) -> T {
    BOOK.with(|b| f(&mut b.borrow_mut()))
}

fn ui(f: impl FnOnce(&Reader)) {
    if let Some(w) = ctx().win.upgrade() {
        f(&w.global::<Reader>());
    }
}

/// The file to read: EPUB first, then PDF, then a comic archive (the web reader prefers EPUB).
pub(crate) fn reader_file(versions: &[FileVersion]) -> Option<&FileVersion> {
    let format = |v: &FileVersion| v.container.trim().trim_start_matches('.').to_ascii_lowercase();
    ["epub", "pdf", "cbz"]
        .iter()
        .find_map(|f| versions.iter().find(|v| format(v) == *f))
        .or(versions.first())
}

/// A client event time a few seconds behind the clock (the server refuses future times and keeps only newer ones).
fn event_time() -> String {
    crate::dates::iso_ms(crate::dates::now_millis() - 3000)
}

fn error_text(e: &CommandError) -> SharedString {
    let detail = crate::app::error_detail(e);
    ctx()
        .win
        .upgrade()
        .map(|w| {
            w.global::<crate::Errors>()
                .invoke_message(e.code.clone().into(), detail.into())
        })
        .unwrap_or_default()
}

fn fail(generation: u64, e: &CommandError) {
    if with(|b| b.generation) != generation || crate::app::reauth(e) {
        return;
    }
    let text = error_text(e);
    ui(|r| r.set_error(text));
}

/// One page or chapter failed while the book is open: say so in its place and leave the others reachable.
fn fail_page(generation: u64, e: &CommandError) {
    if with(|b| b.generation) != generation || crate::app::reauth(e) {
        return;
    }
    let network = (e.code != "damaged_book").then(|| error_text(e));
    ui(|r| {
        r.set_page(Image::default());
        r.set_blocks(ModelRc::default());
        r.set_page_error(network.unwrap_or_else(|| r.invoke_damaged()));
    });
}

/// Load the page or chapter on screen again, at the same place in it.
fn retry_page() {
    let (generation, epub) = with(|b| {
        let epub = match &b.body {
            Body::Epub { chapter, share, .. } => Some((*chapter, *share)),
            _ => None,
        };
        (b.generation, epub)
    });
    match epub {
        Some((index, share)) => chapter(generation, index, share, None, false),
        None => step(0),
    }
}

fn show_look() {
    let l = with(|b| b.look.clone());
    ui(|r| {
        r.set_theme(l.theme.clone().into());
        r.set_font_size(l.font_size);
        r.set_smaller_ok(l.font_size > FONT_SIZES[0]);
        r.set_larger_ok(l.font_size < FONT_SIZES[FONT_SIZES.len() - 1]);
        r.set_rtl(l.rtl);
    });
}

pub fn load(w: &AppWindow, id: &str) {
    close_book();
    let generation = with(|b| {
        b.generation += 1;
        b.content = id.to_owned();
        b.target = ctx().state::<crate::silo::SiloState>().save_target(&ctx().server());
        b.sending = false;
        b.pending = None;
        b.body = Body::None;
        b.next = None;
        b.fraction = 0.0;
        b.look = load_look();
        b.generation
    });
    let r = w.global::<Reader>();
    r.set_title(SharedString::default());
    r.set_format(SharedString::default());
    r.set_error(SharedString::default());
    r.set_page_error(SharedString::default());
    r.set_no_file(false);
    r.set_has_next(false);
    r.set_fraction(0.0);
    r.set_blocks(ModelRc::default());
    r.set_toc(ModelRc::default());
    r.set_page(Image::default());
    r.set_page_index(0);
    r.set_pages(0);
    r.set_can_go_back(false);
    r.set_footnote_open(false);
    show_look();
    let (server, content) = (ctx().server(), id.to_owned());
    let saved = crate::app::saved(crate::app::Save::Reader);
    let page = ctx().page_gen();
    spawn(
        async move {
            let c = ctx();
            let item = crate::catalog::catalog_item(c.state(), server.clone(), content.clone()).await?;
            let series = match &item.series_id {
                Some(s) => crate::catalog::catalog_item(c.state(), server.clone(), s.clone())
                    .await
                    .ok(),
                None => None,
            };
            let Some(file) = reader_file(&item.versions).map(|v| v.file_id.clone()) else {
                return Ok((item, series, None));
            };
            // Reopened right after closing: the place just left has to reach the server first.
            let _ = tokio::time::timeout(Duration::from_secs(3), saved).await;
            // The position first: without it nothing opens, or page 1 would be saved over the reader's place.
            let saved = crate::books::ebook_progress(c.state(), server.clone(), content.clone()).await?;
            // A book can be hundreds of megabytes: leaving the page ends its download.
            let book = tokio::select! {
                book = crate::books::book_open(c.state(), c.state(), server, content, file.clone()) => book?,
                () = crate::app::page_left(page) => return Err(CommandError::plain("book_closed", "page left".into())),
            };
            let (location, progress) = saved.map_or((String::new(), 0.0), |p| (p.location, p.progress));
            Ok((item, series, Some((file, book, location, progress))))
        },
        move |_, r: Result<(CatalogItemDetail, Option<CatalogItemDetail>, Option<_>), CommandError>| match r {
            Err(e) => fail(generation, &e),
            Ok((item, series, opened)) => opened_book(generation, &item, series.as_ref(), opened),
        },
    );
}

fn opened_book(
    generation: u64,
    item: &CatalogItemDetail,
    series: Option<&CatalogItemDetail>,
    opened: Option<(String, crate::books::BookInfo, String, f64)>,
) {
    let Some((file, book, location, progress)) = opened else {
        if with(|b| b.generation) == generation {
            ui(|r| r.set_no_file(true));
        }
        return;
    };
    let start = reader::restore_fraction(&location, progress);
    if with(|b| b.generation) != generation {
        let _ = crate::books::book_close(ctx().state(), book.handle);
        return;
    }
    let title = match series {
        Some(s) => format!("{} · {}", s.title, item.title),
        None => item.title.clone(),
    };
    let chapters = series
        .and_then(|s| s.manga.as_ref())
        .map(|m| m.chapters.clone())
        .unwrap_or_default();
    let next = chapters
        .iter()
        .position(|c| c.content_id == item.content_id)
        .and_then(|i| chapters.get(i + 1))
        .map(|c| c.content_id.clone());
    with(|b| {
        b.file = file;
        b.handle = Some(book.handle.clone());
        b.fraction = start;
        b.saved = start;
        b.saved_epub = None;
        b.next = next.clone();
    });
    ui(|r| {
        r.set_title(title.into());
        r.set_has_next(next.is_some());
        r.set_fraction(start as f32);
    });
    match book.format {
        crate::books::BookFormat::Epub => open_epub(generation, book.handle, location, progress),
        crate::books::BookFormat::Pdf => match crate::books::pdf_bytes(ctx().state(), &book.handle) {
            Ok(bytes) => {
                with(|b| {
                    b.body = Body::Pdf {
                        bytes,
                        pages: 0,
                        page: 0,
                        shown: 0,
                    }
                });
                ui(|r| r.set_format("pdf".into()));
                pdf_page(generation, None, start);
            }
            Err(e) => fail(generation, &e),
        },
        crate::books::BookFormat::Comic => {
            let pages = reader::comic_pages(&book.entries);
            let page = reader::page_for(start, pages.len());
            let count = pages.len();
            with(|b| b.body = Body::Comic { pages, page });
            ui(|r| {
                r.set_format("comic".into());
                r.set_pages(count as i32);
            });
            comic_page(generation, page);
        }
    }
}

async fn entry_text(handle: &str, name: &str) -> Result<String, CommandError> {
    let bytes = crate::books::book_entry(ctx().state(), handle.to_owned(), name.to_owned()).await?;
    // A whole novel is about 1 MiB of text; laying out far more would take gigabytes.
    if bytes.len() > 16 * 1024 * 1024 {
        return Err(CommandError::plain("book_too_large", "book chapter too large".into()));
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn bad_book() -> CommandError {
    CommandError::plain("damaged_book", "this book could not be read".into())
}

fn open_epub(generation: u64, handle: String, location: String, progress: f64) {
    let h = handle.clone();
    spawn(
        async move {
            let container = entry_text(&h, "META-INF/container.xml").await?;
            let opf_path = reader::container_rootfile(&container).ok_or_else(bad_book)?;
            let pkg = reader::parse_opf(&entry_text(&h, &opf_path).await?, &opf_path).ok_or_else(bad_book)?;
            if pkg.spine.is_empty() {
                return Err(bad_book());
            }
            let mut toc = Vec::new();
            if let Some(nav) = &pkg.nav {
                toc = reader::parse_nav(&entry_text(&h, nav).await.unwrap_or_default(), nav);
            }
            if toc.is_empty()
                && let Some(ncx) = &pkg.ncx
            {
                toc = reader::parse_ncx(&entry_text(&h, ncx).await.unwrap_or_default(), ncx);
            }
            Ok((pkg.spine, toc))
        },
        move |_, r| match r {
            Err(e) => fail(generation, &e),
            Ok((spine, toc)) => {
                if with(|b| b.generation) != generation {
                    return;
                }
                let n = spine.len();
                let (at, share) = reader::restore_epub_position(&location, progress, n);
                let exact_fraction = ((at as f64 + share) / n.max(1) as f64).clamp(0.0, 1.0);
                with(|b| {
                    b.fraction = exact_fraction;
                    b.saved = exact_fraction;
                    b.saved_epub = Some((at, share));
                    b.body = Body::Epub {
                        spine,
                        toc,
                        chapter: at,
                        share,
                        anchors: HashMap::new(),
                        footnotes: HashMap::new(),
                        jump_history: Vec::new(),
                        footnote_target: None,
                    }
                });
                ui(|r| {
                    r.set_format("epub".into());
                    r.set_chapters(n as i32);
                    r.set_fraction(exact_fraction as f32);
                });
                chapter(generation, at, share, None, false);
            }
        },
    );
}

fn chapter(generation: u64, index: usize, share: f64, anchor: Option<String>, jump: bool) {
    with(|b| {
        b.picture_scope = Arc::new(());
        b.pictures.clear();
    });
    let render = with(|b| {
        b.render += 1;
        b.render
    });
    let Some((handle, path)) = with(|b| match &b.body {
        Body::Epub { spine, .. } => Some((b.handle.clone()?, spine.get(index)?.clone())),
        _ => None,
    }) else {
        return;
    };
    with(|b| {
        if let Body::Epub {
            chapter,
            share: s,
            anchors,
            footnotes,
            ..
        } = &mut b.body
        {
            *chapter = index;
            *s = share;
            anchors.clear();
            footnotes.clear();
        }
    });
    ui(|r| {
        r.set_chapter(index as i32);
        r.set_page_error(SharedString::default());
    });
    toc_marks();
    spawn(
        async move {
            let text = entry_text(&handle, &path).await?;
            let parsed = reader::chapter_content(&text, &path).ok_or_else(bad_book)?;
            Ok((parsed.blocks, parsed.footnotes))
        },
        move |_, r: Result<_, CommandError>| match r {
            _ if with(|b| b.render) != render => (),
            Err(e) => fail_page(generation, &e),
            Ok((blocks, footnotes)) => {
                if with(|b| b.generation) != generation {
                    return;
                }
                let mut anchors = HashMap::new();
                let mut pictures = HashMap::new();
                for (idx, cb) in blocks.iter().enumerate() {
                    if let Block::Image(path, _) = &cb.block {
                        pictures.insert(idx, path.clone());
                    }
                    for a in &cb.anchors {
                        anchors.entry(a.clone()).or_insert(idx as i32);
                    }
                }
                let block = anchor.as_ref().and_then(|a| anchors.get(a)).copied().unwrap_or(-1);
                let target_share = share.clamp(0.0, 1.0);
                with(|b| {
                    b.pictures = pictures;
                    b.nearby.clear();
                    if let Body::Epub {
                        anchors: dst_anchors,
                        footnotes: dst_notes,
                        share: s,
                        ..
                    } = &mut b.body
                    {
                        *dst_anchors = anchors;
                        *dst_notes = footnotes;
                        *s = target_share;
                    }
                });
                let rows: Vec<ReadBlock> = blocks.into_iter().map(read_block).collect();
                ui(|r| {
                    r.set_anchor_block(block);
                    r.set_picture_token(r.get_picture_token() + 1);
                    r.set_blocks(ModelRc::new(VecModel::from(rows)));
                    r.set_scroll_to(target_share as f32);
                    r.set_scroll_token(r.get_scroll_token() + 1);
                });
                if jump {
                    scrolled(target_share as f32);
                }
            }
        },
    );
}

fn picture(index: i32, near: bool, token: i32) {
    let index = index as usize;
    let Some(w) = ctx().win.upgrade() else {
        return;
    };
    let r = w.global::<Reader>();
    if token != r.get_picture_token() {
        return;
    }
    if !near {
        if with(|b| b.nearby.remove(&index))
            && let Some(mut row) = r.get_blocks().row_data(index)
        {
            row.image = Image::default();
            r.get_blocks().set_row_data(index, row);
        }
        return;
    }
    let Some((handle, path, width, scope)) = with(|b| {
        let path = b.pictures.get(&index)?.clone();
        if !b.nearby.insert(index) {
            return None;
        }
        Some((
            b.handle.clone()?,
            path,
            b.width.clamp(800, 1600),
            Arc::downgrade(&b.picture_scope),
        ))
    }) else {
        return;
    };
    spawn(
        async move {
            static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
            let _permit = SLOTS.acquire().await.ok()?;
            scope.upgrade()?;
            let bytes = crate::books::book_entry(ctx().state(), handle, path).await.ok()?;
            tokio::task::spawn_blocking(move || {
                scope.upgrade()?;
                let img = image::load_from_memory(&bytes).ok()?.thumbnail(width, 1800).to_rgba8();
                Some(crate::art::Pixels::clone_from_slice(
                    img.as_raw(),
                    img.width(),
                    img.height(),
                ))
            })
            .await
            .ok()?
        },
        move |w, px| {
            let r = w.global::<Reader>();
            if with(|b| b.nearby.contains(&index) && b.pictures.contains_key(&index))
                && token == r.get_picture_token()
                && let Some(mut row) = r.get_blocks().row_data(index)
                && let Some(px) = px
            {
                row.image = Image::from_rgba8(px);
                r.get_blocks().set_row_data(index, row);
            }
        },
    );
}

fn to_styled(kind: &str, markup: &str, plain: &str) -> StyledText {
    let md = match kind {
        "h1" | "h2" | "h3" if !markup.is_empty() => format!("**{markup}**"),
        "quote" if !markup.is_empty() => format!("*{markup}*"),
        "li" => format!("•  {markup}"),
        "pre" => return StyledText::from_plain_text(plain),
        _ => markup.to_owned(),
    };
    StyledText::from_markdown(&md).unwrap_or_else(|_| {
        if kind == "li" {
            StyledText::from_plain_text(&format!("•  {plain}"))
        } else {
            StyledText::from_plain_text(plain)
        }
    })
}

fn read_block(cb: ChapterBlock) -> ReadBlock {
    let (kind, text) = match cb.block {
        Block::Heading(l, t) => (format!("h{l}"), t),
        Block::Para(t) => ("p".into(), t),
        Block::Quote(t) => ("quote".into(), t),
        Block::Item(t) => ("li".into(), t),
        Block::Pre(t) => ("pre".into(), t),
        Block::Image(_, alt) => ("img".into(), alt),
        Block::Rule => ("hr".into(), String::new()),
    };
    let styled = if kind == "img" || kind == "hr" {
        StyledText::default()
    } else {
        to_styled(&kind, &cb.markup, &text)
    };
    ReadBlock {
        kind: kind.into(),
        text: text.into(),
        styled,
        image: Image::default(),
        ratio: 0.9,
    }
}

fn toc_marks() {
    let lines = with(|b| match &b.body {
        Body::Epub {
            spine, toc, chapter, ..
        } => {
            let here = spine.get(*chapter).cloned().unwrap_or_default();
            toc.iter()
                .map(|t| TocLine {
                    label: t.label.clone().into(),
                    path: t.path.clone().into(),
                    depth: t.depth as i32,
                    current: t.path.split('#').next() == Some(here.as_str()),
                })
                .collect::<Vec<_>>()
        }
        _ => Vec::new(),
    });
    ui(|r| r.set_toc(ModelRc::new(VecModel::from(lines))));
}

fn comic_page(generation: u64, page: usize) {
    let render = with(|b| {
        b.render += 1;
        b.render
    });
    let Some((handle, name, count)) = with(|b| match &b.body {
        Body::Comic { pages, .. } => Some((b.handle.clone()?, pages.get(page)?.clone(), pages.len())),
        _ => None,
    }) else {
        return;
    };
    with(|b| {
        if let Body::Comic { page: p, .. } = &mut b.body {
            *p = page;
        }
    });
    ui(|r| {
        r.set_page_index(page as i32);
        r.set_page_error(SharedString::default());
        r.set_page_loading(true);
    });

    spawn(
        async move {
            let bytes = crate::books::book_entry(ctx().state(), handle, name).await?;
            crate::shim::async_runtime::spawn_blocking(move || crate::art::decode(&bytes, MAX_IMAGE.0, MAX_IMAGE.1))
                .await
                .ok()
                .flatten()
                .ok_or_else(bad_book)
        },
        move |_, r| {
            if with(|b| (b.generation, b.render)) != (generation, render) {
                return;
            }
            ui(|r| r.set_page_loading(false));
            match r {
                Ok(px) => {
                    ui(|r| r.set_page(Image::from_rgba8(px)));
                    position((page + 1) as f64 / count as f64, None);
                }
                Err(e) => fail_page(generation, &e),
            }
        },
    );
}

/// Render a PDF page: `page`, or the one `start` falls on once the page count is known.
fn pdf_page(generation: u64, page: Option<u32>, start: f64) {
    let render = with(|b| {
        b.render += 1;
        b.render
    });
    let Some((bytes, width)) = with(|b| match &mut b.body {
        Body::Pdf {
            bytes, page: requested, ..
        } => {
            if let Some(p) = page {
                *requested = p;
            }
            Some((bytes.clone(), b.width.max(800)))
        }
        _ => None,
    }) else {
        return;
    };
    ui(|r| {
        r.set_page_error(SharedString::default());
        r.set_page_loading(true);
    });
    spawn(
        async move {
            let shown = crate::pdf::render(bytes, page, start, width).await?;
            let want = shown.page;
            let px =
                crate::shim::async_runtime::spawn_blocking(move || crate::art::decode(&shown.png, u32::MAX, u32::MAX))
                    .await
                    .ok()
                    .flatten()
                    .ok_or("the page could not be shown")?;
            Ok::<_, String>((want, shown.pages, px))
        },
        move |_, r| {
            if with(|b| (b.generation, b.render)) != (generation, render) {
                return;
            }
            ui(|r| r.set_page_loading(false));
            match r {
                Ok((page, pages, px)) => {
                    with(|b| {
                        if let Body::Pdf {
                            pages: n,
                            page: p,
                            shown,
                            ..
                        } = &mut b.body
                        {
                            (*n, *p, *shown) = (pages, page, width);
                        }
                    });
                    ui(|r| {
                        r.set_page(Image::from_rgba8(px));
                        r.set_page_index(page as i32);
                        r.set_pages(pages as i32);
                    });
                    position(f64::from(page + 1) / f64::from(pages.max(1)), None);
                    // The page's width is only known once it is on screen, after the first one was asked for.
                    refit();
                }
                Err(e) => {
                    let e = CommandError::plain("damaged_book", e);
                    // Before the first page is shown the file itself cannot be read.
                    match page {
                        Some(p) => {
                            ui(|r| r.set_page_index(p as i32));
                            fail_page(generation, &e);
                        }
                        None => fail(generation, &e),
                    }
                }
            }
        },
    );
}

/// The reader moved: show it, and save it a second after it settles.
fn position(f: f64, epub: Option<(usize, f64)>) {
    let f = f.clamp(0.0, 1.0);
    ui(|r| r.set_fraction(f as f32));
    let due = with(|b| {
        b.fraction = f;
        let same_epub = match (epub, b.saved_epub) {
            (Some((c1, s1)), Some((c2, s2))) => c1 == c2 && (s1 - s2).abs() < 0.0005,
            (None, None) => true,
            _ => false,
        };
        if (f - b.saved).abs() < 0.0005 && same_epub && !b.sending && b.pending.is_none() {
            return false;
        }
        b.revision += 1;
        b.pending = Some((f, event_time(), epub));
        true
    });
    if due {
        with(|b| b.timer.start(TimerMode::SingleShot, Duration::from_secs(1), flush));
    }
}

impl Book {
    fn acknowledge(&mut self, generation: u64, revision: u64, event: PendingSave, success: bool) {
        if (self.generation, self.revision) != (generation, revision) {
            return;
        }
        self.sending = false;
        if success {
            self.saved = event.0;
            self.saved_epub = event.2;
        } else {
            self.pending = Some(event);
        }
    }
}

/// While the book stays open, a save the network or the server lost is tried again after this long.
const SAVE_RETRY: Duration = Duration::from_secs(15);

pub(crate) fn flush() {
    let Some((target, content, file, generation, revision, (f, at, epub))) = with(|b| {
        let target = b.target.clone()?;
        let p = b.pending.take()?;
        b.sending = true;
        Some((target, b.content.clone(), b.file.clone(), b.generation, b.revision, p))
    }) else {
        return;
    };
    let location = match epub {
        Some((ch, sh)) => reader::epub_location(ch, sh),
        None => reader::fraction_location(f),
    };
    crate::app::save(crate::app::Save::Reader, async move {
        let send = || {
            crate::books::ebook_progress_save(&target, content.clone(), file.clone(), location.clone(), f, at.clone())
        };
        let lost = |r: &Result<_, CommandError>| r.as_ref().is_err_and(|e| e.status.is_none_or(|s| s >= 500));
        let mut saved = send().await;
        if lost(&saved) {
            tokio::time::sleep(Duration::from_millis(450)).await;
            saved = send().await;
        }
        if let Err(e) = &saved {
            tracing::warn!(code = %e.code, "reading progress not saved");
        }
        let again = lost(&saved);
        let _ = slint::invoke_from_event_loop(move || {
            with(|b| {
                b.acknowledge(generation, revision, (f, at, epub), saved.is_ok());
                if again && (b.generation, b.revision) == (generation, revision) {
                    b.timer.start(TimerMode::SingleShot, SAVE_RETRY, flush);
                }
            })
        });
    });
}

/// Save the place and let the book go (leaving the reader, or opening another).
fn close_book() {
    with(|b| {
        b.picture_scope = Arc::new(());
        b.pictures.clear();
        b.nearby.clear();
    });
    with(|b| b.timer.stop());
    flush();
    if let Some(h) = with(|b| b.handle.take()) {
        let _ = crate::books::book_close(ctx().state(), h);
    }
}

/// The reader was left for another page.
pub fn left() {
    close_book();
    with(|b| {
        b.body = Body::None;
        b.generation += 1;
    });
}

fn step(by: i32) {
    let generation = with(|b| b.generation);
    let target = with(|b| match &b.body {
        Body::Epub { spine, chapter, .. } => {
            let to = *chapter as i64 + i64::from(by);
            (0..spine.len() as i64).contains(&to).then_some(("epub", to as usize))
        }
        Body::Comic { pages, page } => {
            let to = *page as i64 + i64::from(by);
            (0..pages.len() as i64).contains(&to).then_some(("comic", to as usize))
        }
        Body::Pdf { pages, page, .. } => {
            let to = i64::from(*page) + i64::from(by);
            (0..i64::from(*pages)).contains(&to).then_some(("pdf", to as usize))
        }
        Body::None => None,
    });
    match target {
        Some(("epub", i)) => chapter(generation, i, 0.0, None, true),
        Some(("comic", i)) => comic_page(generation, i),
        Some((_, i)) => pdf_page(generation, Some(i as u32), 0.0),
        None => {}
    }
}

fn scrolled(share: f32) {
    let clamped = f64::from(share).clamp(0.0, 1.0);
    let update = with(|b| match &mut b.body {
        Body::Epub {
            spine,
            chapter,
            share: cur,
            ..
        } => {
            *cur = clamped;
            Some((
                (*chapter as f64 + clamped) / spine.len().max(1) as f64,
                Some((*chapter, clamped)),
            ))
        }
        _ => None,
    });
    if let Some((f, epub)) = update {
        position(f, epub);
    }
}

fn push_history() {
    let can_back = with(|b| match &mut b.body {
        Body::Epub {
            chapter,
            share,
            jump_history,
            ..
        } => {
            jump_history.push((*chapter, *share));
            if jump_history.len() > 32 {
                jump_history.remove(0);
            }
            true
        }
        _ => false,
    });
    ui(|r| r.set_can_go_back(can_back));
}

fn go_back() {
    let generation = with(|b| b.generation);
    let prev = with(|b| match &mut b.body {
        Body::Epub { jump_history, .. } => {
            let entry = jump_history.pop();
            (entry, !jump_history.is_empty())
        }
        _ => (None, false),
    });
    ui(|r| r.set_can_go_back(prev.1));
    if let Some((ch, sh)) = prev.0 {
        chapter(generation, ch, sh, None, true);
    }
}

fn jump_internal(path: &str, record_history: bool) {
    let generation = with(|b| b.generation);
    let (file, anchor) = match path.split_once('#') {
        Some((f, a)) if !a.is_empty() => (f, Some(a.to_owned())),
        _ => (path, None),
    };
    let same_chapter = with(|b| match &b.body {
        Body::Epub {
            spine,
            chapter,
            anchors,
            ..
        } => {
            let cur_file = spine.get(*chapter).map(String::as_str).unwrap_or_default();
            if file == cur_file
                && let Some(a) = anchor.as_deref()
                && let Some(target_share) = anchors.get(a).copied()
            {
                return Some(target_share);
            }
            None
        }
        _ => None,
    });
    if let Some(block) = same_chapter {
        if record_history {
            push_history();
        }
        ui(|r| {
            r.set_anchor_block(block);
            r.set_scroll_token(r.get_scroll_token() + 1);
        });
        return;
    }
    let at = with(|b| match &b.body {
        Body::Epub { spine, .. } => spine.iter().position(|s| s == file),
        _ => None,
    });
    if let Some(i) = at {
        if record_history {
            push_history();
        }
        chapter(generation, i, 0.0, anchor, true);
    }
}

fn jump(path: &str) {
    jump_internal(path, false);
}

fn show_footnote(note: &Footnote) {
    with(|b| {
        if let Body::Epub { footnote_target, .. } = &mut b.body {
            *footnote_target = Some(note.target.clone());
        }
    });
    let styled = StyledText::from_markdown(&note.markup).unwrap_or_else(|_| StyledText::from_plain_text(&note.text));
    let plain = note.text.clone();
    ui(|r| {
        r.set_footnote_styled(styled);
        r.set_footnote_plain(plain.into());
        r.set_footnote_has_target(true);
        r.set_footnote_open(true);
    });
}

fn close_footnote() {
    with(|b| {
        if let Body::Epub { footnote_target, .. } = &mut b.body {
            *footnote_target = None;
        }
    });
    ui(|r| r.set_footnote_open(false));
}

fn open_footnote_target() {
    let target = with(|b| match &mut b.body {
        Body::Epub { footnote_target, .. } => footnote_target.take(),
        _ => None,
    });
    ui(|r| r.set_footnote_open(false));
    if let Some(t) = target {
        jump_internal(&t, true);
    }
}

fn link_clicked(url: &str) {
    // The markup's link targets are percent-encoded (`push_link`); the book's file names are not.
    let url = &reader::percent_decode(url);
    if let Some(target) = url.strip_prefix("granary-book:") {
        close_footnote();
        jump_internal(target, true);
        return;
    }
    let Some(target) = url.strip_prefix("granary-note:") else {
        return;
    };
    let Some((file, frag)) = target.split_once('#') else {
        jump_internal(target, true);
        return;
    };
    let (generation, handle, local_note, in_spine) = with(|b| match &b.body {
        Body::Epub {
            spine,
            chapter,
            footnotes,
            ..
        } => {
            let cur_file = spine.get(*chapter).map(String::as_str).unwrap_or_default();
            let note = if file == cur_file {
                footnotes.get(frag).cloned()
            } else {
                None
            };
            let valid = spine.iter().any(|s| s == file);
            (b.generation, b.handle.clone(), note, valid)
        }
        _ => (b.generation, None, None, false),
    });
    if let Some(note) = local_note {
        show_footnote(&note);
        return;
    }
    if !in_spine {
        return;
    }
    let Some(handle) = handle else {
        return;
    };
    let file_owned = file.to_owned();
    let frag_owned = frag.to_owned();
    let target_owned = target.to_owned();
    spawn(
        async move {
            let text = entry_text(&handle, &file_owned).await.ok()?;
            let parsed = reader::chapter_content(&text, &file_owned)?;
            parsed.footnotes.get(&frag_owned).cloned()
        },
        move |_, note: Option<Footnote>| {
            if with(|b| b.generation) != generation {
                return;
            }
            if let Some(n) = note {
                show_footnote(&n);
            } else {
                jump_internal(&target_owned, true);
            }
        },
    );
}

fn width_changed(logical: f32) {
    // No page is drawn narrower than 800 px.
    let px = ((logical * ctx().scale()).round() as u32).max(800);
    with(|b| b.width = px);
    refit();
}

/// Draws the PDF page again when it was drawn for a clearly different width.
fn refit() {
    let rerender = with(|b| {
        let px = b.width.max(800);
        match &mut b.body {
            Body::Pdf { shown, pages, page, .. } if *pages > 0 && px.abs_diff(*shown) * 100 > *shown * 15 => {
                // At once: dragging the window edge must not queue a render per step.
                *shown = px;
                Some(*page)
            }
            _ => None,
        }
    });
    if let Some(p) = rerender {
        pdf_page(with(|b| b.generation), Some(p), 0.0);
    }
}

fn change_look(f: impl FnOnce(&mut Look)) {
    let l = with(|b| {
        f(&mut b.look);
        b.look.clone()
    });
    save_look(&l);
    show_look();
}

fn font_step(by: i32) {
    change_look(|l| {
        let i = FONT_SIZES.iter().position(|s| *s == l.font_size).unwrap_or(3) as i32 + by;
        l.font_size = FONT_SIZES[i.clamp(0, FONT_SIZES.len() as i32 - 1) as usize];
    });
}

pub fn wire(w: &AppWindow) {
    let r = w.global::<Reader>();
    r.on_retry(crate::app::reload);
    r.on_close(|| {
        left();
        crate::app::back();
    });
    r.on_smaller(|| font_step(-1));
    r.on_larger(|| font_step(1));
    r.on_theme_chosen(|t| change_look(|l| l.theme = t.to_string()));
    r.on_toggle_rtl(|| change_look(|l| l.rtl = !l.rtl));
    r.on_next_book(|| {
        if let Some(id) = with(|b| b.next.clone()) {
            crate::app::navigate_replace(Route::Reader { id });
        }
    });
    r.on_retry_page(retry_page);
    r.on_step(step);
    r.on_scrolled(scrolled);
    r.on_picture(picture);
    r.on_jump(|p| jump(&p));
    r.on_link_clicked(|u| link_clicked(&u));
    r.on_go_back(go_back);
    r.on_close_footnote(close_footnote);
    r.on_open_footnote_target(open_footnote_target);
    r.on_width_changed(width_changed);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emphasis_inside_headings_and_quotes_shows_no_asterisks() {
        for text in [
            "**Bold** title",
            "a **bold** word",
            "**Bold**",
            "an *italic* word",
            "*It*",
            "ends *here*",
        ] {
            for kind in ["h1", "quote"] {
                let shown = format!("{:?}", to_styled(kind, text, "plain"));
                assert!(
                    !shown.contains('*') && !shown.contains("plain"),
                    "{kind} {text}: {shown}"
                );
            }
        }
    }

    #[test]
    fn a_damaged_chapter_never_panics() {
        let good = r##"<html><body><h1 id="a">O*n_e</h1><p>x <b>b<i>o</i></b> <a href="b%20c.xhtml#n">[1]</a> &nbsp;<u>u</u><code>`c`</code></p>
            <aside id="n">né</aside><ul><li>- i</li></ul><pre># p</pre><blockquote>&gt; q</blockquote><img src="../i.png"/></body></html>"##;
        let pieces = [
            "<", ">", "&", "*", "**", "[", "](", ")", "`", "#", "<u>", "</b>", "\n", "\u{e9}", "%", "&#0;", "~~", "\\",
        ];
        // xorshift64: the same damage on every run.
        let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
        let mut next = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        let rounds: usize = std::env::var("GRANARY_FUZZ_ROUNDS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(300);
        for _ in 0..rounds {
            let mut bad: Vec<char> = good.chars().collect();
            for _ in 0..=next(4) {
                let at = next(bad.len());
                let cut = next(3);
                let to = (at + cut).min(bad.len());
                bad.splice(at..to, pieces[next(pieces.len())].chars());
            }
            let bad: String = bad.into_iter().collect();
            let _ = (
                reader::parse_opf(&bad, "a/b"),
                reader::parse_nav(&bad, "a/b"),
                reader::parse_ncx(&bad, "a/b"),
            );
            for block in reader::chapter_content(&bad, "a/b.xhtml").unwrap_or_default().blocks {
                let _ = read_block(block);
            }
        }
    }

    #[test]
    fn only_the_current_successful_save_advances_the_book() {
        let mut book = Book {
            generation: 3,
            revision: 2,
            sending: true,
            ..Book::default()
        };
        let event = (0.5, "original time".to_owned(), Some((2, 0.0)));
        book.acknowledge(2, 2, event.clone(), true);
        book.acknowledge(3, 1, event.clone(), true);
        assert!(book.sending);
        book.acknowledge(3, 2, event.clone(), false);
        assert_eq!(book.saved, 0.0);
        assert_eq!(book.pending.take(), Some(event.clone()));
        book.acknowledge(3, 2, event, true);
        assert_eq!(book.saved_epub, Some((2, 0.0)));
        assert_eq!(book.saved, 0.5);
    }

    #[test]
    fn epub_is_preferred_then_pdf_then_comics() {
        let v = |id: &str, c: &str| FileVersion {
            file_id: id.into(),
            container: c.into(),
            ..FileVersion::default()
        };
        assert_eq!(
            reader_file(&[v("a", "cbz"), v("b", ".PDF")]).map(|f| f.file_id.as_str()),
            Some("b")
        );
        assert_eq!(
            reader_file(&[v("a", "pdf"), v("b", "epub")]).map(|f| f.file_id.as_str()),
            Some("b")
        );
        assert_eq!(reader_file(&[v("a", "mobi")]).map(|f| f.file_id.as_str()), Some("a"));
        assert!(reader_file(&[]).is_none());
    }
}
