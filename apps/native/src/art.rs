//! Artwork for the UI: fetched by `catalog::artwork` (the bounded disk cache, stale-while-revalidate, credential-free
//! fetch, raster types only), decoded and scaled down to the size it
//! is drawn at on a worker thread, and kept in a small in-memory cache of decoded pictures.
use crate::shim::{AppHandle, async_runtime};
use crate::silo::CommandError;
use slint::{Rgba8Pixel, SharedPixelBuffer};
use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::oneshot;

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

// Leave CPU and disk capacity for scrolling, playback and input during cold starts.
// Duplicate cards share a fetch and decode. Bounded lock stripes avoid retaining URL keys.
static FLIGHTS: LazyLock<[tokio::sync::Mutex<()>; 128]> =
    LazyLock::new(|| std::array::from_fn(|_| tokio::sync::Mutex::new(())));
static LOADS: Turns = Turns::new(8);
static DECODES: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(3);

/// Places for downloads. The pictures asked for last get the next free one: after a scroll they are the ones on screen.
/// Those asked for within the same moment, like the rows of one page, keep their order.
struct Turns(Mutex<Queue>);

struct Queue {
    free: usize,
    waiting: BTreeMap<(Reverse<u64>, u64), oneshot::Sender<Turn>>,
    asked: u64,
}

/// A place taken; dropped, it goes to the next in line.
struct Turn(&'static Turns);

const MOMENT: Duration = Duration::from_millis(150);

fn moment() -> u64 {
    static START: LazyLock<Instant> = LazyLock::new(Instant::now);
    (START.elapsed().as_millis() / MOMENT.as_millis()) as u64
}

impl Turns {
    const fn new(free: usize) -> Self {
        Self(Mutex::new(Queue {
            free,
            waiting: BTreeMap::new(),
            asked: 0,
        }))
    }

    async fn take(&'static self, moment: u64) -> Option<Turn> {
        let turn = {
            let mut q = self.0.lock().unwrap_or_else(|e| e.into_inner());
            if q.free > 0 {
                q.free -= 1;
                return Some(Turn(self));
            }
            let (tx, rx) = oneshot::channel();
            q.asked += 1;
            let place = (Reverse(moment), q.asked);
            q.waiting.insert(place, tx);
            rx
        };
        turn.await.ok()
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        let mut q = self.0.0.lock().unwrap_or_else(|e| e.into_inner());
        let Some((_, next)) = q.waiting.pop_first() else {
            q.free += 1;
            return;
        };
        drop(q);
        // One that no longer waits drops the place at once, which passes it on.
        let _ = next.send(Turn(self.0));
    }
}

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
static FOREGROUND: Turns = Turns::new(3);
static PRIORITY_FLIGHTS: LazyLock<[tokio::sync::Mutex<()>; 128]> =
    LazyLock::new(|| std::array::from_fn(|_| tokio::sync::Mutex::new(())));

pub async fn foreground(app: &AppHandle, server: &str, reference: &str, w: u32, h: u32) -> Option<Pixels> {
    for delay in [0, 350, 1200] {
        if delay > 0 {
            tokio::time::sleep(Duration::from_millis(delay)).await;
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

fn is_permanent(e: &CommandError) -> bool {
    match e.status {
        Some(s) => matches!(s, 400 | 401 | 403 | 404 | 410 | 415),
        None => !matches!(e.code.as_str(), "timeout" | "unreachable"),
    }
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
    // The place first: a picture still in line must not hold up a newer one that shares its lock stripe.
    let Some(_load) = loads.take(moment()).await else {
        return LoadResult::Retryable;
    };
    let _flight = flights[hash.finish() as usize % flights.len()].lock().await;
    if let Some(hit) = mem_get(&key) {
        return LoadResult::Ready(hit);
    }
    // A stalled poster should not occupy a slot for the API client's full timeout.
    let fetched = tokio::time::timeout(
        Duration::from_secs(7),
        crate::catalog::artwork(app, server_id, reference),
    )
    .await;
    let bytes = match fetched {
        Ok(Ok(bytes)) => bytes,
        Ok(Err(e)) if is_permanent(&e) => {
            tracing::debug!(code = %e.code, status = ?e.status, "artwork unavailable");
            return LoadResult::Missing;
        }
        _ => return LoadResult::Retryable,
    };
    let Ok(_decode) = DECODES.acquire().await else {
        return LoadResult::Retryable;
    };
    if let Some(hit) = mem_get(&key) {
        return LoadResult::Ready(hit);
    }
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

    #[tokio::test]
    async fn the_pictures_asked_for_last_come_first() {
        static TURNS: Turns = Turns::new(1);
        let first = TURNS.take(0).await.unwrap();
        let (tx, mut done) = tokio::sync::mpsc::unbounded_channel();
        let mut waiting = Vec::new();
        for (moment, name) in [(1, "old a"), (1, "old b"), (2, "gone"), (2, "new a"), (2, "new b")] {
            let tx = tx.clone();
            waiting.push(tokio::spawn(async move {
                let _turn = TURNS.take(moment).await;
                let _ = tx.send(name);
            }));
            tokio::task::yield_now().await;
        }
        waiting[2].abort();
        tokio::task::yield_now().await;
        drop(first);
        for name in ["new a", "new b", "old a", "old b"] {
            assert_eq!(done.recv().await, Some(name));
        }
        waiting.remove(4).await.unwrap();
        waiting.remove(1).await.unwrap();
        assert_eq!(TURNS.0.lock().unwrap().free, 1, "the place is free again");
    }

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
    fn classifies_permanent_vs_retryable_artwork_errors() {
        let status = |s| CommandError {
            status: Some(s),
            ..CommandError::plain("http", String::new())
        };
        for s in [400, 401, 403, 404, 410, 415] {
            assert!(is_permanent(&status(s)), "{s}");
        }
        for s in [408, 429, 502, 503] {
            assert!(!is_permanent(&status(s)), "{s}");
        }
        assert!(!is_permanent(&granary_silo_api::ApiError::Timeout.into()));
        assert!(is_permanent(&CommandError::invalid("artwork type".into())));
    }
}
