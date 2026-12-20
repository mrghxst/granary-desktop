//! Artwork for the UI: fetched through the same path the WebView used (`catalog::serve_image`: the bounded disk
//! cache, stale-while-revalidate, credential-free fetch, raster types only), decoded and scaled down to the size it
//! is drawn at on a worker thread, and kept in a small in-memory cache of decoded pictures.
use crate::shim::{AppHandle, async_runtime};
use slint::{Rgba8Pixel, SharedPixelBuffer};
use std::collections::{HashMap, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{LazyLock, Mutex};

pub type Pixels = SharedPixelBuffer<Rgba8Pixel>;

/// Decoded pictures kept in memory (least recently used dropped first).
const MEM_BYTES: usize = 160 * 1024 * 1024;

#[derive(Default)]
struct Mem {
    map: HashMap<String, Pixels>,
    order: VecDeque<String>,
    bytes: usize,
}

static MEM: Mutex<Option<Mem>> = Mutex::new(None);

fn mem_get(key: &str) -> Option<Pixels> {
    let mut g = MEM.lock().unwrap_or_else(|e| e.into_inner());
    let m = g.get_or_insert_with(Mem::default);
    let hit = m.map.get(key).cloned()?;
    if let Some(pos) = m.order.iter().position(|k| k == key) {
        m.order.remove(pos);
    }
    m.order.push_back(key.to_owned());
    Some(hit)
}

fn mem_put(key: String, px: Pixels) {
    let size = px.as_bytes().len();
    let mut g = MEM.lock().unwrap_or_else(|e| e.into_inner());
    let m = g.get_or_insert_with(Mem::default);
    if let Some(old) = m.map.insert(key.clone(), px) {
        m.bytes = m.bytes.saturating_sub(old.as_bytes().len());
        m.order.retain(|k| k != &key);
    }
    m.bytes += size;
    m.order.push_back(key);
    while m.bytes > MEM_BYTES {
        let Some(old) = m.order.pop_front() else { break };
        if let Some(p) = m.map.remove(&old) {
            m.bytes = m.bytes.saturating_sub(p.as_bytes().len());
        }
    }
}

/// Drop every decoded picture (artwork cache cleared in Settings).
pub fn clear_memory() {
    *MEM.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// The URI `catalog::serve_image` understands (`http://granary-img.localhost/<serverId>?u=<reference>`).
pub fn uri(server_id: &str, reference: &str) -> String {
    let mut u = url::Url::parse("http://granary-img.localhost/").unwrap_or_else(|_| unreachable_url());
    if let Ok(mut seg) = u.path_segments_mut() {
        seg.clear().push(server_id);
    }
    u.query_pairs_mut().append_pair("u", reference);
    u.into()
}

fn unreachable_url() -> url::Url {
    // The literal above always parses; this keeps the code free of unwrap.
    url::Url::parse("http://localhost/").unwrap_or_else(|_| std::process::abort())
}

// Leave CPU and disk capacity for scrolling, playback and input during cold starts.
// Duplicate cards share a fetch and decode. Bounded lock stripes avoid retaining URL keys.
static FLIGHTS: LazyLock<[tokio::sync::Mutex<()>; 128]> =
    LazyLock::new(|| std::array::from_fn(|_| tokio::sync::Mutex::new(())));
static LOADS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(8);
static DECODES: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(3);

fn key(server: &str, reference: &str, w: u32, h: u32) -> String {
    format!("{}|{w}x{h}", crate::artcache::cache_key(server, reference))
}

pub fn cached(server: &str, reference: &str, w: u32, h: u32) -> Option<Pixels> {
    mem_get(&key(server, reference, w, h))
}

/// Reuse an already decoded card on the first paint, before a larger copy is ready.
pub fn preview(server: &str, reference: &str) -> Option<Pixels> {
    let prefix = format!("{}|", crate::artcache::cache_key(server, reference));
    let g = MEM.lock().unwrap_or_else(|e| e.into_inner());
    g.as_ref()?
        .map
        .iter()
        .filter(|(k, px)| k.starts_with(&prefix) && px.width() >= 64)
        .map(|(_, px)| px)
        .max_by_key(|px| px.width())
        .cloned()
}

// Reserve capacity for the selected title even when hundreds of cards are queued.
// Separate flight locks prevent an unrelated queued card from blocking a foreground fetch.
static FOREGROUND: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(3);
static PRIORITY_FLIGHTS: LazyLock<[tokio::sync::Mutex<()>; 128]> =
    LazyLock::new(|| std::array::from_fn(|_| tokio::sync::Mutex::new(())));

pub async fn foreground(app: &AppHandle, server: &str, reference: &str, w: u32, h: u32) -> Option<Pixels> {
    for delay in [0, 350, 1200] {
        if delay > 0 {
            tokio::time::sleep(std::time::Duration::from_millis(delay)).await;
        }
        match fetch(app, server, reference, w, h, true).await {
            LoadResult::Ready(px) => return Some(px),
            LoadResult::Missing => return None,
            LoadResult::Retryable => {}
        }
    }
    None
}

/// Outcome of an artwork fetch so callers can retry transient errors without hammering permanently missing images.
pub enum LoadResult {
    Ready(Pixels),
    Missing,
    Retryable,
}

pub fn is_permanent_status(status: crate::shim::http::StatusCode) -> bool {
    matches!(status.0, 400 | 401 | 403 | 404 | 410 | 415)
}

/// Fetch, decode and scale one picture so it covers `w`×`h` physical pixels (aspect kept), distinguishing permanent
/// misses from transient failures.
pub async fn load_status(app: &AppHandle, server_id: &str, reference: &str, w: u32, h: u32) -> LoadResult {
    fetch(app, server_id, reference, w, h, false).await
}

async fn fetch(app: &AppHandle, server_id: &str, reference: &str, w: u32, h: u32, priority: bool) -> LoadResult {
    if reference.is_empty() || server_id.is_empty() {
        return LoadResult::Missing;
    }
    let key = key(server_id, reference, w, h);
    if let Some(hit) = mem_get(&key) {
        return LoadResult::Ready(hit);
    }
    let mut hash = DefaultHasher::new();
    key.hash(&mut hash);
    let (flights, loads) = if priority {
        (&PRIORITY_FLIGHTS, &FOREGROUND)
    } else {
        (&FLIGHTS, &LOADS)
    };
    let _flight = flights[hash.finish() as usize % flights.len()].lock().await;
    if let Some(hit) = mem_get(&key) {
        return LoadResult::Ready(hit);
    }
    let Ok(_load) = loads.acquire().await else {
        return LoadResult::Retryable;
    };
    if let Some(hit) = mem_get(&key) {
        return LoadResult::Ready(hit);
    }
    // A stalled poster should not occupy a slot for the API client's full timeout.
    let request = uri(server_id, reference);
    let Ok(resp) = tokio::time::timeout(
        std::time::Duration::from_secs(7),
        crate::catalog::serve_image(app, &request),
    )
    .await
    else {
        return LoadResult::Retryable;
    };
    if resp.status() != crate::shim::http::StatusCode::OK {
        tracing::debug!(status = ?resp.status(), "artwork unavailable");
        return if is_permanent_status(resp.status()) {
            LoadResult::Missing
        } else {
            LoadResult::Retryable
        };
    }
    let Ok(_decode) = DECODES.acquire().await else {
        return LoadResult::Retryable;
    };
    if let Some(hit) = mem_get(&key) {
        return LoadResult::Ready(hit);
    }
    let bytes = resp.body;
    let Some(px) = async_runtime::spawn_blocking(move || decode(&bytes, w, h))
        .await
        .ok()
        .flatten()
    else {
        tracing::debug!("artwork could not be decoded");
        return LoadResult::Missing;
    };
    mem_put(key, px.clone());
    LoadResult::Ready(px)
}

/// Fetch, decode and scale one picture so it covers `w`×`h` physical pixels (aspect kept). `None` when it is missing
/// or not an image.
pub async fn load(app: &AppHandle, server_id: &str, reference: &str, w: u32, h: u32) -> Option<Pixels> {
    match load_status(app, server_id, reference, w, h).await {
        LoadResult::Ready(px) => Some(px),
        LoadResult::Missing | LoadResult::Retryable => None,
    }
}

/// Decode and scale to cover `w`×`h` (never up). Exposed for tests.
pub fn decode(bytes: &[u8], w: u32, h: u32) -> Option<Pixels> {
    let img = image::load_from_memory(bytes).ok()?;
    let (iw, ih) = (img.width().max(1), img.height().max(1));
    let scale = (w as f32 / iw as f32).max(h as f32 / ih as f32).min(1.0);
    let img = if scale < 0.98 {
        img.resize(
            ((iw as f32 * scale).round() as u32).max(1),
            ((ih as f32 * scale).round() as u32).max(1),
            image::imageops::FilterType::Triangle,
        )
    } else {
        img
    };
    let rgba = img.into_rgba8();
    Some(SharedPixelBuffer::clone_from_slice(
        rgba.as_raw(),
        rgba.width(),
        rgba.height(),
    ))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)] // test code
mod tests {
    use super::*;

    #[test]
    fn refreshed_signatures_reuse_pixels_but_sizes_and_servers_are_isolated() {
        let a = key("one", "poster?id=5&sig=old", 160, 240);
        assert_eq!(a, key("one", "poster?sig=new&id=5", 160, 240));
        assert_ne!(a, key("two", "poster?id=5", 160, 240));
        assert_ne!(a, key("one", "poster?id=5", 320, 480));
        assert_ne!(a, key("one", "poster?id=6", 160, 240));
    }

    #[test]
    fn preview_reuses_the_largest_card_only_for_the_same_server_and_image() {
        for width in [200, 280, 12] {
            mem_put(key("preview", "art?id=5&sig=old", width, 300), Pixels::new(width, 300));
        }
        assert_eq!(preview("preview", "art?sig=new&id=5").unwrap().width(), 280);
        assert!(preview("preview", "art?id=50").is_none());
        assert!(preview("other", "art?id=5").is_none());
    }

    #[test]
    fn the_uri_round_trips_through_the_artwork_handler_format() {
        let u = uri("srv 1", "/api/v2/images/a?x=1&y=2");
        let parsed = url::Url::parse(&u).unwrap();
        assert_eq!(parsed.host_str(), Some("granary-img.localhost"));
        assert_eq!(parsed.path_segments().unwrap().next(), Some("srv%201"));
        assert_eq!(
            parsed.query_pairs().find(|(k, _)| k == "u").unwrap().1,
            "/api/v2/images/a?x=1&y=2"
        );
    }

    #[test]
    fn pictures_are_scaled_down_to_cover_never_up() {
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(400, 600, image::Rgba([1, 2, 3, 255]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let px = decode(&png, 200, 200).unwrap();
        assert_eq!((px.width(), px.height()), (200, 300));
        let px = decode(&png, 800, 800).unwrap();
        assert_eq!((px.width(), px.height()), (400, 600));
        assert!(decode(b"not an image", 10, 10).is_none());
    }

    #[test]
    fn classifies_permanent_vs_retryable_artwork_statuses() {
        use crate::shim::http::StatusCode;
        assert!(is_permanent_status(StatusCode(404)));
        assert!(is_permanent_status(StatusCode(410)));
        assert!(is_permanent_status(StatusCode(400)));
        assert!(is_permanent_status(StatusCode(401)));
        assert!(is_permanent_status(StatusCode(403)));
        assert!(is_permanent_status(StatusCode(415)));
        assert!(!is_permanent_status(StatusCode(408)));
        assert!(!is_permanent_status(StatusCode(429)));
        assert!(!is_permanent_status(StatusCode(502)));
        assert!(!is_permanent_status(StatusCode(503)));
    }
}
