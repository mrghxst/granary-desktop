//! The reader page, after the WebView's `Reader.tsx` and its EPUB, PDF and comic views. The saved place is read before
//! anything opens (so page 1 is never saved over it) and saved a second after the reader settles and when it closes,
//! as a `fraction:` location. An EPUB position is the chapter index plus the scrolled share of it, over the spine; a
//! page position counts the page on screen as read. Look (text size, colours, right to left) stays on this computer.
use crate::app::{ctx, spawn};
use crate::nav::Route;
use crate::reader::{self, Block, TocEntry};
use crate::silo::CommandError;
use crate::{AppWindow, ReadBlock, Reader, TocLine};
use granary_silo_api::catalog::{CatalogItemDetail, FileVersion};
use serde::{Deserialize, Serialize};
use slint::{ComponentHandle, Image, ModelRc, SharedString, Timer, TimerMode, VecModel};
use std::cell::RefCell;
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

#[derive(Default)]
struct Book {
    /// Bumped per book: results for an earlier one are dropped (and its handle closed).
    generation: u64,
    render: u64,
    server: String,
    content: String,
    file: String,
    handle: Option<String>,
    body: Body,
    fraction: f64,
    saved: f64,
    pending: Option<(f64, String)>,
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
        b.server = ctx().server();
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
    r.set_no_file(false);
    r.set_has_next(false);
    r.set_fraction(0.0);
    r.set_blocks(ModelRc::default());
    r.set_toc(ModelRc::default());
    r.set_page(Image::default());
    show_look();
    let (server, content) = (ctx().server(), id.to_owned());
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
            // The position first: without it nothing opens, or page 1 would be saved over the reader's place.
            let saved = crate::books::ebook_progress(c.state(), server.clone(), content.clone()).await?;
            let book = crate::books::book_open(c.state(), c.state(), server, content, file.clone()).await?;
            let start = saved.map_or(0.0, |p| reader::restore_fraction(&p.location, p.progress));
            Ok((item, series, Some((file, book, start))))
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
    opened: Option<(String, crate::books::BookInfo, f64)>,
) {
    let Some((file, book, start)) = opened else {
        ui(|r| r.set_no_file(true));
        return;
    };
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
        b.next = next.clone();
    });
    ui(|r| {
        r.set_title(title.into());
        r.set_has_next(next.is_some());
        r.set_fraction(start as f32);
    });
    match book.format {
        crate::books::BookFormat::Epub => open_epub(generation, book.handle, start),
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
    Ok(String::from_utf8_lossy(&bytes.0).into_owned())
}

fn bad_book() -> CommandError {
    CommandError::plain("unsupported_book", "this book could not be read".into())
}

fn open_epub(generation: u64, handle: String, start: f64) {
    let h = handle.clone();
    spawn(
        async move {
            let container = entry_text(&h, "META-INF/container.xml").await?;
            let opf_path = reader::container_rootfile(&container).ok_or_else(bad_book)?;
            let pkg = reader::parse_opf(&entry_text(&h, &opf_path).await?, &opf_path).ok_or_else(bad_book)?;
            if pkg.spine.is_empty() {
                return Err(bad_book());
            }
            let toc = match (&pkg.nav, &pkg.ncx) {
                (Some(nav), _) => reader::parse_nav(&entry_text(&h, nav).await.unwrap_or_default(), nav),
                (None, Some(ncx)) => reader::parse_ncx(&entry_text(&h, ncx).await.unwrap_or_default(), ncx),
                _ => Vec::new(),
            };
            Ok((pkg.spine, toc))
        },
        move |_, r| match r {
            Err(e) => fail(generation, &e),
            Ok((spine, toc)) => {
                if with(|b| b.generation) != generation {
                    return;
                }
                let n = spine.len();
                let at = ((start * n as f64).floor() as usize).min(n - 1);
                let share = start * n as f64 - at as f64;
                with(|b| {
                    b.body = Body::Epub {
                        spine,
                        toc,
                        chapter: at,
                    }
                });
                ui(|r| {
                    r.set_format("epub".into());
                    r.set_chapters(n as i32);
                });
                chapter(generation, at, share.clamp(0.0, 1.0));
            }
        },
    );
}

/// A chapter's blocks, with its images decoded.
type Decoded = Vec<(Block, Option<crate::art::Pixels>)>;

fn chapter(generation: u64, index: usize, share: f64) {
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
        if let Body::Epub { chapter, .. } = &mut b.body {
            *chapter = index;
        }
    });
    toc_marks();
    spawn(
        async move {
            let text = entry_text(&handle, &path).await?;
            let blocks = reader::chapter_blocks(&text, &path).ok_or_else(bad_book)?;
            let mut out: Decoded = Vec::with_capacity(blocks.len());
            for b in blocks {
                let px = match &b {
                    Block::Image(p, _) => crate::books::book_entry(ctx().state(), handle.clone(), p.clone())
                        .await
                        .ok()
                        .and_then(|bytes| crate::art::decode(&bytes.0, MAX_IMAGE.0, MAX_IMAGE.1)),
                    _ => None,
                };
                // An image that cannot be shown is left out.
                if matches!(b, Block::Image(..)) && px.is_none() {
                    continue;
                }
                out.push((b, px));
            }
            Ok(out)
        },
        move |_, r: Result<Decoded, CommandError>| match r {
            _ if with(|b| b.render) != render => (),
            Err(e) => fail(generation, &e),
            Ok(blocks) => {
                if with(|b| b.generation) != generation {
                    return;
                }
                let rows: Vec<ReadBlock> = blocks.into_iter().map(read_block).collect();
                ui(|r| {
                    r.set_chapter(index as i32);
                    r.set_blocks(ModelRc::new(VecModel::from(rows)));
                    r.set_scroll_to(share as f32);
                    r.set_scroll_token(r.get_scroll_token() + 1);
                });
            }
        },
    );
}

fn read_block((b, px): (Block, Option<crate::art::Pixels>)) -> ReadBlock {
    let (kind, text) = match b {
        Block::Heading(l, t) => (format!("h{l}"), t),
        Block::Para(t) => ("p".into(), t),
        Block::Quote(t) => ("quote".into(), t),
        Block::Item(t) => ("li".into(), t),
        Block::Pre(t) => ("pre".into(), t),
        Block::Image(_, alt) => ("img".into(), alt),
        Block::Rule => ("hr".into(), String::new()),
    };
    let ratio = px.as_ref().map_or(0.0, |p| p.height() as f32 / p.width().max(1) as f32);
    ReadBlock {
        kind: kind.into(),
        text: text.into(),
        image: px.map(Image::from_rgba8).unwrap_or_default(),
        ratio,
    }
}

fn toc_marks() {
    let lines = with(|b| match &b.body {
        Body::Epub { spine, toc, chapter } => {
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
        r.set_page_loading(true);
    });
    position((page + 1) as f64 / count as f64);
    spawn(
        async move {
            let bytes = crate::books::book_entry(ctx().state(), handle, name).await?;
            crate::art::decode(&bytes.0, MAX_IMAGE.0, MAX_IMAGE.1).ok_or_else(bad_book)
        },
        move |_, r| {
            if with(|b| (b.generation, b.render)) != (generation, render) {
                return;
            }
            ui(|r| r.set_page_loading(false));
            match r {
                Ok(px) => ui(|r| r.set_page(Image::from_rgba8(px))),
                Err(e) => fail(generation, &e),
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
    ui(|r| r.set_page_loading(true));
    spawn(
        async move {
            let first = crate::pdf::render(bytes.clone(), page.unwrap_or(0), width).await?;
            let want = page.unwrap_or_else(|| reader::page_for(start, first.pages as usize) as u32);
            let shown = if want == page.unwrap_or(0) {
                first
            } else {
                crate::pdf::render(bytes, want, width).await?
            };
            let px = crate::art::decode(&shown.png, u32::MAX, u32::MAX).ok_or("the page could not be shown")?;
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
                    position(f64::from(page + 1) / f64::from(pages.max(1)));
                }
                Err(e) => fail(generation, &CommandError::plain("unsupported_book", e)),
            }
        },
    );
}

/// The reader moved: show it, and save it a second after it settles.
fn position(f: f64) {
    let f = f.clamp(0.0, 1.0);
    ui(|r| r.set_fraction(f as f32));
    let due = with(|b| {
        b.fraction = f;
        if (f - b.saved).abs() < 0.0005 && b.pending.is_none() {
            return false;
        }
        b.pending = Some((f, event_time()));
        true
    });
    if due {
        with(|b| b.timer.start(TimerMode::SingleShot, Duration::from_secs(1), flush));
    }
}

pub(crate) fn flush() {
    let Some((server, content, file, (f, at))) = with(|b| {
        let p = b.pending.take()?;
        b.saved = p.0;
        Some((b.server.clone(), b.content.clone(), b.file.clone(), p))
    }) else {
        return;
    };
    crate::app::save(crate::app::Save::Reader, async move {
        let saved = crate::books::ebook_progress_save(
            ctx().state(),
            server,
            content,
            file,
            reader::fraction_location(f),
            f,
            at,
        )
        .await;
        if let Err(e) = saved {
            tracing::warn!(code = %e.code, "reading progress not saved");
        }
    });
}

/// Save the place and let the book go (leaving the reader, or opening another).
fn close_book() {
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
        Some(("epub", i)) => chapter(generation, i, 0.0),
        Some(("comic", i)) => comic_page(generation, i),
        Some((_, i)) => pdf_page(generation, Some(i as u32), 0.0),
        None => {}
    }
}

fn scrolled(share: f32) {
    let f = with(|b| match &b.body {
        Body::Epub { spine, chapter, .. } => {
            Some((*chapter as f64 + f64::from(share).clamp(0.0, 1.0)) / spine.len().max(1) as f64)
        }
        _ => None,
    });
    if let Some(f) = f {
        position(f);
    }
}

fn jump(path: &str) {
    let generation = with(|b| b.generation);
    let file = path.split('#').next().unwrap_or_default();
    let at = with(|b| match &b.body {
        Body::Epub { spine, .. } => spine.iter().position(|s| s == file),
        _ => None,
    });
    // shortcut: a link to a place inside a chapter opens the chapter at its top; scroll to the anchor if asked.
    if let Some(i) = at {
        chapter(generation, i, 0.0);
    }
}

fn width_changed(logical: f32) {
    let px = (logical * ctx().scale()).round() as u32;
    let rerender = with(|b| {
        b.width = px;
        match &b.body {
            Body::Pdf { shown, pages, page, .. } if *pages > 0 && px.abs_diff(*shown) * 100 > shown * 15 => Some(*page),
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
    r.on_step(step);
    r.on_scrolled(scrolled);
    r.on_jump(|p| jump(&p));
    r.on_width_changed(width_changed);
}

#[cfg(test)]
mod tests {
    use super::*;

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
