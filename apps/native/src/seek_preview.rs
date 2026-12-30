//! Seek-bar previews in the player (the WebView build's `previews.ts` and `useLocalPreview.ts`): tries the
//! enabled preview sources (`server` and `seekr` tiles, `local` frame decoding) in the order saved in Settings
//! (ADR-0009, ADR-0011).
use crate::app::ctx;
use crate::seekr::{SeekrCue, SeekrError, SeekrTrack};
use granary_silo_api::api::ImageData;
use granary_silo_api::playback::WatchTrickplay;
use slint::{Rgba8Pixel, SharedPixelBuffer};
use std::cell::RefCell;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

type Pixels = SharedPixelBuffer<Rgba8Pixel>;

#[derive(Default)]
struct Live {
    /// The title the previews belong to; a new one starts over.
    item: String,
    /// Rises with every hover position; an answer for an older one only shows when it is closer than the picture
    /// on screen.
    seq: u64,
    /// The spot under the pointer: the time asked for, then the keyframe time that shows it, once known.
    target: f64,
    /// Local previews: the source generation of the newest answer.
    generation: Option<u64>,
    /// The time of the picture on screen.
    shown: Option<f64>,
    /// Tiles the server made for the file, and those from Seekr.
    server: Arc<Previews>,
    seekr: Arc<Previews>,
}

impl Live {
    /// The tiles of a provider; local frames have none.
    fn tiles(&self, provider: &Provider) -> Option<Arc<Previews>> {
        match provider {
            Provider::Server(_) => Some(self.server.clone()),
            Provider::Seekr => Some(self.seekr.clone()),
            Provider::Local => None,
        }
    }
}

/// A preview source that is on and can have something for the playing file.
#[derive(Debug, Clone, PartialEq)]
enum Provider {
    /// The server's own previews of this file id.
    Server(String),
    Seekr,
    Local,
}

thread_local! {
    static LIVE: RefCell<Live> = RefCell::new(Live::default());
}

/// Cap on decoded sprite sheets kept in RAM for the current title.
const MAX_SHEETS: usize = 8;
static SEQ: AtomicU64 = AtomicU64::new(0);

type Sheet = tokio::sync::OnceCell<Result<image::RgbImage, SeekrError>>;
#[derive(Default)]
struct Previews {
    track: tokio::sync::Mutex<Option<Option<Arc<SeekrTrack>>>>,
    sheets: Mutex<Vec<(String, Arc<Sheet>)>>,
}

impl Previews {
    fn sheet(&self, url: &str) -> Arc<Sheet> {
        let mut sheets = self.sheets.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, cell)) = sheets.iter().find(|(u, _)| u == url) {
            return cell.clone();
        }
        if sheets.len() >= MAX_SHEETS {
            sheets.remove(0);
        }
        let cell = Arc::new(Sheet::new());
        sheets.push((url.to_owned(), cell.clone()));
        cell
    }

    /// The tile for `seconds`; `wanted` turns false once the pointer has moved on.
    async fn tile(
        &self,
        provider: &Provider,
        server: &str,
        item: &str,
        duration: f64,
        seconds: f64,
        wanted: impl Fn() -> bool,
    ) -> Option<image::RgbaImage> {
        // Seekr needs the length, which is not known in the first moments: ask again then.
        if *provider == Provider::Seekr && duration < 1.0 {
            return None;
        }
        for attempt in 0..2 {
            let track = {
                let mut active = self.track.lock().await;
                if active.is_none() {
                    *active = Some(load(provider, server, item, duration).await.map(Arc::new));
                }
                active.clone().flatten()?
            };
            if !wanted() {
                return None;
            }
            match self.crop(provider, server, &track, seconds).await {
                Ok(tile) => return tile,
                Err(SeekrError::Unauthorized) => {
                    let mut active = self.track.lock().await;
                    if active
                        .as_ref()
                        .and_then(Option::as_ref)
                        .is_some_and(|t| Arc::ptr_eq(t, &track))
                    {
                        *active = if attempt == 0 { None } else { Some(None) };
                    }
                }
                Err(_) => return None,
            }
        }
        None
    }
}

/// Where the tiles of a title are, from the provider that made them.
async fn load(provider: &Provider, server: &str, item: &str, duration: f64) -> Option<SeekrTrack> {
    match provider {
        Provider::Server(file) => {
            let (item, file) = (item.to_owned(), file.clone());
            let found = ctx()
                .state::<crate::silo::SiloState>()
                .with_session(server, |s| async move { s.watch_trickplay(&item, &file).await })
                .await;
            match found {
                Ok(t) => Some(server_track(&t)).filter(|t| !t.cues.is_empty()),
                Err(e) => {
                    tracing::debug!(error = %e.message, "server previews unavailable");
                    None
                }
            }
        }
        Provider::Seekr => crate::seekr::preview_seekr(
            ctx().state(),
            ctx().state(),
            ctx().state(),
            server.to_owned(),
            item.to_owned(),
            (duration * 1000.0) as u64,
        )
        .await
        .ok()
        .flatten(),
        Provider::Local => None,
    }
}

/// The server's sheets as cues: thumbnail `n` covers `n*interval_ms` onward and sits on sheet
/// `n / (columns*rows)`, left to right and top to bottom (`docs/research/silo-api.md` §10).
fn server_track(t: &WatchTrickplay) -> SeekrTrack {
    let size = |v: i64| u32::try_from(v).ok().filter(|v| *v > 0);
    let cues = || -> Option<Vec<SeekrCue>> {
        let (columns, rows) = (size(t.tile_columns)?, size(t.tile_rows)?);
        let (w, h) = (size(t.thumbnail_width)?, size(t.thumbnail_height)?);
        let per_sheet = columns.checked_mul(rows)?;
        let interval = f64::from(size(t.interval_ms)?) / 1000.0;
        let mut sheets: Vec<_> = t.sheets.iter().collect();
        sheets.sort_by_key(|s| s.index);
        // Far more than the longest film has, so a broken answer cannot fill the memory.
        (0..size(t.thumbnail_count)?.min(100_000))
            .map_while(|n| sheets.get((n / per_sheet) as usize).map(|s| (n, s)))
            .map(|(n, sheet)| {
                let cell = n % per_sheet;
                Some(SeekrCue {
                    start: f64::from(n) * interval,
                    end: f64::from(n + 1) * interval,
                    url: sheet.url.clone(),
                    x: (cell % columns).checked_mul(w)?,
                    y: (cell / columns).checked_mul(h)?,
                    w,
                    h,
                })
            })
            .collect()
    };
    SeekrTrack {
        scale: 1.0,
        cues: cues().unwrap_or_default(),
    }
}

/// One sprite sheet, from the provider that made it. An expired link is `Unauthorized`: the caller asks for new ones.
async fn fetch_sheet(provider: &Provider, server: &str, url: &str) -> Result<Arc<ImageData>, SeekrError> {
    if !matches!(provider, Provider::Server(_)) {
        return ctx().state::<crate::seekr::SeekrState>().sheet(url).await;
    }
    let silo = ctx().state::<crate::silo::SiloState>();
    silo.artwork(server, url)
        .await
        .map(Arc::new)
        .map_err(|e| match e.status {
            Some(401 | 403 | 404 | 410) => SeekrError::Unauthorized,
            _ => SeekrError::Other(e.message),
        })
}

/// Whether a picture of `at` belongs on screen: it is at least as close to the pointer as the one there. The pointer
/// may have moved on while it was made; waiting for one that matches exactly would leave a sweep without pictures.
fn closer(at: f64, shown: Option<f64>, target: f64) -> bool {
    shown.is_none_or(|s| (at - target).abs() <= (s - target).abs())
}

/// Show a picture of `at` made for `item`, when it belongs on screen ([`closer`]).
fn show(item: String, at: f64, pixels: Pixels) {
    let _ = slint::invoke_from_event_loop(move || {
        let fits = LIVE.with_borrow_mut(|l| {
            let fits = l.item == item && closer(at, l.shown, l.target);
            if fits {
                l.shown = Some(at);
            }
            fits
        });
        if fits {
            crate::player::with_global(|p| {
                p.set_preview(slint::Image::from_rgba8(pixels));
                p.set_has_preview(true);
            });
        }
    });
}

fn pixels(img: &image::RgbaImage) -> Pixels {
    Pixels::clone_from_slice(img.as_raw(), img.width(), img.height())
}

/// A frame of the local previews, decoded off the async threads.
async fn decode(jpeg: crate::playback::preview::Jpeg) -> Option<image::RgbaImage> {
    crate::shim::async_runtime::spawn_blocking(move || {
        image::load_from_memory_with_format(&jpeg, image::ImageFormat::Jpeg)
            .ok()
            .map(|i| i.to_rgba8())
    })
    .await
    .ok()
    .flatten()
}

/// The cue for a playing position (`source = client / scale`): the last one starting at or before it.
fn seekr_cue(track: &SeekrTrack, seconds: f64) -> Option<&SeekrCue> {
    let scale = if track.scale > 0.0 { track.scale } else { 1.0 };
    let s = (seconds / scale).max(0.0);
    let i = track.cues.partition_point(|c| c.start <= s);
    track.cues.get(i.saturating_sub(1))
}

/// The tile for `seconds`, its sheet fetched once per title.
impl Previews {
    async fn crop(
        &self,
        provider: &Provider,
        server: &str,
        track: &SeekrTrack,
        seconds: f64,
    ) -> Result<Option<image::RgbaImage>, SeekrError> {
        let Some(cue) = seekr_cue(track, seconds) else {
            return Ok(None);
        };
        let cell = self.sheet(&cue.url);
        let result = cell
            .get_or_init(|| async {
                let data = fetch_sheet(provider, server, &cue.url).await?;
                tokio::task::spawn_blocking(move || image::load_from_memory(&data.bytes).map(|img| img.into_rgb8()))
                    .await
                    .ok()
                    .and_then(Result::ok)
                    .ok_or_else(|| SeekrError::Other("invalid sheet".into()))
            })
            .await;
        let sheet = match result {
            Ok(img) => img,
            Err(e) => {
                if let Ok(mut cache) = self.sheets.lock() {
                    cache.retain(|(_, s)| !Arc::ptr_eq(s, &cell));
                }
                return Err(e.clone());
            }
        };
        let fits = cue.w > 0
            && cue.h > 0
            && cue.x.checked_add(cue.w).is_some_and(|x| x <= sheet.width())
            && cue.y.checked_add(cue.h).is_some_and(|y| y <= sheet.height());
        Ok(fits.then(|| {
            let tile = image::imageops::crop_imm(sheet, cue.x, cue.y, cue.w, cue.h).to_image();
            image::DynamicImage::ImageRgb8(tile).into_rgba8()
        }))
    }
}

/// Media seconds between two pictures for the ambient bands: the glow follows the scene, not every frame.
const AMBIENT_STEP: f64 = 10.0;
/// Share of the picture's height each band samples from the edge it touches (as the web app).
const EDGE_SHARE: f64 = 0.3;

thread_local! {
    /// The spot the ambient bands show or wait for.
    static AMBIENT: std::cell::Cell<Option<i64>> = const { std::cell::Cell::new(None) };
}

/// The two bands of a frame: the strip at each edge, shrunk to 24×8 (drawn stretched, that is the blur) and
/// mirrored so the colour nearest the picture sits next to it.
fn bands(img: &image::RgbaImage) -> Option<(Pixels, Pixels)> {
    let (w, h) = img.dimensions();
    let strip = ((f64::from(h) * EDGE_SHARE).round() as u32).max(1);
    if w == 0 || h <= strip {
        return None;
    }
    let band = |y: u32| {
        let cut = image::imageops::crop_imm(img, 0, y, w, strip).to_image();
        let small = image::imageops::resize(&cut, 24, 8, image::imageops::FilterType::Triangle);
        pixels(&image::imageops::flip_vertical(&small))
    };
    Some((band(0), band(h - strip)))
}

/// The preview sources that are on, in the order configured in Settings. `server_file` is the playing file when the
/// server has previews of it; without one the server is left out, so what comes next counts as first.
fn ordered_providers(player: &crate::settings::PlayerSettings, server_file: Option<&str>) -> Vec<Provider> {
    if !player.seek_previews {
        return Vec::new();
    }
    player
        .preview_sources
        .iter()
        .filter(|s| s.enabled)
        .filter_map(|s| match s.id.as_str() {
            "server" => server_file.map(|f| Provider::Server(f.to_owned())),
            "seekr" => Some(Provider::Seekr),
            "local" => Some(Provider::Local),
            _ => None,
        })
        .collect()
}

/// Fill the bar with this computer's previews in the background, once playback has settled. Only where they come
/// first: with another provider in front they are a fallback, not worth the extra traffic.
pub fn warm() {
    let mine = crate::player::generation();
    let server_file = crate::player::server_previews();
    crate::shim::async_runtime::spawn(async move {
        // Again while the file does not open: the server may be busy with the film itself.
        for wait in [4, 16, 16, 30, 60] {
            tokio::time::sleep(std::time::Duration::from_secs(wait)).await;
            let store = ctx().state::<crate::settings::SettingsStore>();
            if crate::player::generation() != mine
                || ordered_providers(&store.current().player, server_file.as_deref()).first() != Some(&Provider::Local)
                || crate::playback::preview::player_preview_warm(ctx().app.clone(), ctx().state(), store).await
            {
                return;
            }
        }
    });
}

/// Ambient letterbox (UI thread, on every player state): while `on`, the bands show the picture of the current
/// spot, asked for every [`AMBIENT_STEP`] seconds of video.
pub fn ambient(position: f64, on: bool) {
    if !on {
        if AMBIENT.with(|a| a.take()).is_some() {
            crate::player::with_global(|p| p.set_has_ambient(false));
        }
        return;
    }
    let spot = (position / AMBIENT_STEP).floor().max(0.0) as i64;
    if AMBIENT.with(|a| a.replace(Some(spot))) == Some(spot) {
        return;
    }
    let Some(item) = crate::player::playing_id() else {
        return;
    };
    let file = crate::player::server_previews();
    let player = ctx().state::<crate::settings::SettingsStore>().current().player;
    let providers = ordered_providers(&player, file.as_deref());
    let first = providers.first().cloned();
    let local_on = providers.contains(&Provider::Local);
    let (own, previews) = LIVE.with_borrow(|l| (l.server.clone(), l.seekr.clone()));
    let server = ctx().server();
    let at = spot as f64 * AMBIENT_STEP;
    crate::shim::async_runtime::spawn(async move {
        let tile = match &first {
            Some(p @ Provider::Server(_)) => own.tile(p, &server, &item, 0.0, at, || true).await,
            // A lookup counts against the user's daily limit: the glow only uses one the seek bar has made.
            Some(p @ Provider::Seekr) => {
                let track = previews.track.lock().await.clone().flatten();
                match track {
                    Some(t) => previews.crop(p, &server, &t, at).await.ok().flatten(),
                    None => None,
                }
            }
            _ => None,
        };
        let frame = match tile {
            Some(t) => Some(t),
            None if local_on => {
                let reply = crate::playback::preview::player_preview_want(
                    ctx().app.clone(),
                    ctx().state(),
                    ctx().state(),
                    at,
                    None,
                )
                .await;
                match reply.ok().flatten().and_then(|r| r.frame) {
                    Some((_, jpeg)) => decode(jpeg).await,
                    None => None,
                }
            }
            None => None,
        };
        let Some((top, bottom)) = frame.as_ref().and_then(bands) else {
            return;
        };
        let _ = slint::invoke_from_event_loop(move || {
            if AMBIENT.with(std::cell::Cell::get) == Some(spot)
                && LIVE.with(|l| Arc::ptr_eq(&previews, &l.borrow().seekr))
            {
                crate::player::with_global(|p| {
                    p.set_ambient_top(slint::Image::from_rgba8(top));
                    p.set_ambient_bottom(slint::Image::from_rgba8(bottom));
                    p.set_has_ambient(true);
                });
            }
        });
    });
}

/// Forget the previous title's previews.
pub fn reset() {
    LIVE.with(|l| *l.borrow_mut() = Live::default());
    SEQ.fetch_add(1, Ordering::Relaxed);
    AMBIENT.with(|a| a.set(None));
    crate::player::with_global(|p| {
        p.set_has_preview(false);
        p.set_has_ambient(false);
    });
}

/// The pointer is over `seconds` of the bar (UI thread).
pub fn want(seconds: f64, duration: f64) {
    let Some(item) = crate::player::playing_id() else {
        return;
    };
    let file = crate::player::server_previews();
    let player = ctx().state::<crate::settings::SettingsStore>().current().player;
    let providers = ordered_providers(&player, file.as_deref());
    if providers.is_empty() {
        return;
    }
    let server = ctx().server();
    let seq = SEQ.fetch_add(1, Ordering::Relaxed) + 1;
    let providers: Vec<_> = LIVE.with_borrow_mut(|l| {
        if l.item != item {
            *l = Live {
                item: item.clone(),
                ..Live::default()
            };
        }
        l.seq = seq;
        l.target = seconds;
        providers.into_iter().map(|p| (l.tiles(&p), p)).collect()
    });
    crate::shim::async_runtime::spawn(async move {
        let wanted = || SEQ.load(Ordering::Relaxed) == seq;
        for (tiles, provider) in providers {
            if !wanted() {
                return;
            }
            if let Some(tiles) = tiles {
                if let Some(tile) = tiles.tile(&provider, &server, &item, duration, seconds, wanted).await {
                    show(item, seconds, pixels(&tile));
                    return;
                }
                continue;
            }
            let Ok(Some(r)) = crate::playback::preview::player_preview_want(
                ctx().app.clone(),
                ctx().state(),
                ctx().state(),
                seconds,
                Some(seq),
            )
            .await
            else {
                continue;
            };
            let (generation, key) = (r.generation, r.key);
            let _ = slint::invoke_from_event_loop(move || {
                LIVE.with_borrow_mut(|l| {
                    if l.generation.replace(generation) != Some(generation) {
                        l.shown = None;
                    }
                    if l.seq == seq
                        && let Some(key) = key
                    {
                        l.target = key;
                    }
                })
            });
            if let Some((at, jpeg)) = r.frame
                && let Some(img) = decode(jpeg).await
            {
                show(item, at, pixels(&img));
                return;
            }
            // Opening has no key yet, so a pushed frame cannot be matched to this hover.
            // As long as opening may take (20 s).
            for _ in 0..200 {
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                if SEQ.load(Ordering::Relaxed) != seq {
                    return;
                }
                if let Some(frame) = ctx()
                    .state::<crate::playback::preview::PreviewState>()
                    .pending_frame(generation, seconds)
                {
                    if let Some(jpeg) = frame
                        && let Some(img) = decode(jpeg).await
                    {
                        show(item, key.unwrap_or(seconds), pixels(&img));
                        return;
                    }
                    break;
                }
            }
        }
    });
}

/// A local frame finished decoding: shown when it is closer to the pointer than the picture on screen.
pub fn pushed(generation: u64, at: f64, jpeg: crate::playback::preview::Jpeg) {
    let _ = slint::invoke_from_event_loop(move || {
        let item = LIVE.with_borrow(|l| {
            (l.generation == Some(generation) && closer(at, l.shown, l.target)).then(|| l.item.clone())
        });
        if let Some(item) = item {
            crate::shim::async_runtime::spawn(async move {
                if let Some(img) = decode(jpeg).await {
                    show(item, at, pixels(&img));
                }
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use granary_silo_api::playback::TrickplaySheet;

    #[test]
    fn a_picture_only_replaces_one_farther_from_the_pointer() {
        assert!(closer(50.0, None, 10.0));
        assert!(closer(20.0, Some(50.0), 10.0));
        assert!(!closer(50.0, Some(20.0), 10.0));
        assert!(closer(20.0, Some(20.0), 10.0));
    }

    #[test]
    fn seekr_cue_is_the_last_started_one() {
        let cue = |start: f64| SeekrCue {
            start,
            end: start + 10.0,
            url: String::new(),
            x: 0,
            y: 0,
            w: 1,
            h: 1,
        };
        let t = SeekrTrack {
            scale: 2.0,
            cues: vec![cue(0.0), cue(10.0), cue(20.0)],
        };
        assert_eq!(seekr_cue(&t, 0.0).map(|c| c.start), Some(0.0));
        assert_eq!(seekr_cue(&t, 30.0).map(|c| c.start), Some(10.0));
        assert_eq!(seekr_cue(&t, 999.0).map(|c| c.start), Some(20.0));
        assert!(
            seekr_cue(
                &SeekrTrack {
                    scale: 1.0,
                    cues: vec![]
                },
                5.0
            )
            .is_none()
        );
    }

    #[test]
    fn server_sheets_are_cut_as_the_server_lays_them_out() {
        let sheet = |index, url: &str| TrickplaySheet { index, url: url.into() };
        let t = WatchTrickplay {
            interval_ms: 10_000,
            thumbnail_width: 300,
            thumbnail_height: 126,
            tile_columns: 10,
            tile_rows: 8,
            thumbnail_count: 100,
            sheets: vec![sheet(1, "b"), sheet(0, "a")],
            ..WatchTrickplay::default()
        };
        let track = server_track(&t);
        assert_eq!(track.cues.len(), 100);
        let at = |s: f64| seekr_cue(&track, s).map(|c| (c.url.as_str(), c.x, c.y));
        assert_eq!(at(0.0), Some(("a", 0, 0)));
        assert_eq!(
            at(129.0),
            Some(("a", 600, 126)),
            "thumbnail 12: third in the second row"
        );
        assert_eq!(at(805.0), Some(("b", 0, 0)));
        assert_eq!(at(9999.0), Some(("b", 2700, 126)), "past the end: the last one");
        let short = WatchTrickplay {
            sheets: vec![sheet(0, "a")],
            ..t.clone()
        };
        assert_eq!(server_track(&short).cues.len(), 80, "only what the sheets hold");
        let broken = WatchTrickplay { tile_columns: 0, ..t };
        assert!(server_track(&broken).cues.is_empty());
    }

    #[test]
    fn sheets_are_shared_only_within_one_title() {
        let title = Previews::default();
        let first = title.sheet("url");
        for _ in 0..10 {
            assert!(Arc::ptr_eq(&first, &title.sheet("url")));
        }
        assert!(!Arc::ptr_eq(&first, &Previews::default().sheet("url")));
    }

    #[test]
    fn bands_take_the_edges_mirrored() {
        let mut img = image::RgbaImage::from_pixel(40, 20, image::Rgba([0, 0, 255, 255]));
        for x in 0..40 {
            img.put_pixel(x, 0, image::Rgba([255, 0, 0, 255]));
        }
        let Some((top, bottom)) = bands(&img) else {
            panic!("a 40×20 frame has bands");
        };
        assert_eq!((top.width(), top.height()), (24, 8));
        let px = |p: &Pixels, y: usize| p.as_slice()[y * 24];
        // Mirrored: the red top edge ends up at the band's bottom, next to the picture.
        assert!(px(&top, 7).r > px(&top, 0).r);
        assert_eq!(px(&bottom, 0).b, 255);
        assert!(bands(&image::RgbaImage::new(4, 1)).is_none());
    }

    #[test]
    fn ordered_providers_respects_saved_order_and_enabled_flags() {
        use crate::settings::{PlayerSettings, PreviewSource};
        let mut p = PlayerSettings {
            seek_previews: true,
            preview_sources: vec![
                PreviewSource {
                    id: "local".into(),
                    enabled: true,
                },
                PreviewSource {
                    id: "seekr".into(),
                    enabled: true,
                },
                PreviewSource {
                    id: "server".into(),
                    enabled: true,
                },
            ],
            ..PlayerSettings::default()
        };
        let server = || Provider::Server("f1".into());
        assert_eq!(
            ordered_providers(&p, Some("f1")),
            vec![Provider::Local, Provider::Seekr, server()]
        );
        assert_eq!(ordered_providers(&p, None), vec![Provider::Local, Provider::Seekr]);
        p.preview_sources[0].enabled = false;
        assert_eq!(ordered_providers(&p, Some("f1")), vec![Provider::Seekr, server()]);
        p.seek_previews = false;
        assert!(ordered_providers(&p, Some("f1")).is_empty());
    }

    #[tokio::test]
    async fn local_frames_are_jpegs() {
        let img = image::RgbImage::from_pixel(4, 2, image::Rgb([200, 10, 10]));
        let mut jpeg = Vec::new();
        image::DynamicImage::ImageRgb8(img)
            .write_to(&mut std::io::Cursor::new(&mut jpeg), image::ImageFormat::Jpeg)
            .ok();
        assert_eq!(decode(jpeg.into()).await.map(|p| (p.width(), p.height())), Some((4, 2)));
        assert!(decode(b"not a picture".as_slice().into()).await.is_none());
    }
}
