//! Seek-bar previews in the player (the WebView build's `previews.ts` and `useLocalPreview.ts`): tries the
//! enabled preview sources (`seekr` tiles, `local` frame decoding) in the order saved in Settings (ADR-0009,
//! ADR-0011). Server trickplay is not offered: the owner does not generate it (2026-11-16).
use crate::app::ctx;
use crate::seekr::SeekrTrack;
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
    seekr: Arc<Previews>,
}

thread_local! {
    static LIVE: RefCell<Live> = RefCell::new(Live::default());
}

/// Cap on decoded Seekr sprite sheets kept in RAM for the current title.
const MAX_SHEETS: usize = 8;
static SEQ: AtomicU64 = AtomicU64::new(0);

type Sheet = tokio::sync::OnceCell<Result<image::RgbaImage, crate::seekr::SeekrError>>;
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

    async fn tile(&self, server: &str, item: &str, duration: f64, seconds: f64, seq: u64) -> Option<image::RgbaImage> {
        for attempt in 0..2 {
            let track = {
                let mut active = self.track.lock().await;
                if active.is_none() {
                    let t = crate::seekr::preview_seekr(
                        ctx().state(),
                        ctx().state(),
                        ctx().state(),
                        server.to_owned(),
                        item.to_owned(),
                        (duration * 1000.0) as u64,
                    )
                    .await
                    .ok()
                    .flatten();
                    *active = Some(t.map(Arc::new));
                }
                active.clone().flatten()?
            };
            if SEQ.load(Ordering::Relaxed) != seq {
                return None;
            }
            match self.crop(&track, seconds).await {
                Ok(tile) => return tile,
                Err(crate::seekr::SeekrError::Unauthorized) => {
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

/// The Seekr cue for a playing position (`source = client / scale`): the last one starting at or before it.
fn seekr_cue(track: &SeekrTrack, seconds: f64) -> Option<&crate::seekr::SeekrCue> {
    let scale = if track.scale > 0.0 { track.scale } else { 1.0 };
    let s = (seconds / scale).max(0.0);
    let i = track.cues.partition_point(|c| c.start <= s);
    track.cues.get(i.saturating_sub(1))
}

/// The Seekr tile for `seconds`, its sheet fetched once per title.
impl Previews {
    async fn crop(
        &self,
        track: &SeekrTrack,
        seconds: f64,
    ) -> Result<Option<image::RgbaImage>, crate::seekr::SeekrError> {
        use crate::seekr::SeekrError;
        let Some(cue) = seekr_cue(track, seconds) else {
            return Ok(None);
        };
        let cell = self.sheet(&cue.url);
        let result = cell
            .get_or_init(|| async {
                let data = ctx().state::<crate::seekr::SeekrState>().sheet(&cue.url).await?;
                tokio::task::spawn_blocking(move || image::load_from_memory(&data.bytes).map(|img| img.to_rgba8()))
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
        Ok(fits.then(|| image::imageops::crop_imm(sheet, cue.x, cue.y, cue.w, cue.h).to_image()))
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

/// Active client-side preview providers (`seekr` and/or `local`) in the order configured in Settings.
fn ordered_providers(player: &crate::settings::PlayerSettings) -> Vec<&'static str> {
    if !player.seek_previews {
        return Vec::new();
    }
    player
        .preview_sources
        .iter()
        .filter(|s| s.enabled)
        .filter_map(|s| match s.id.as_str() {
            "seekr" => Some("seekr"),
            "local" => Some("local"),
            _ => None,
        })
        .collect()
}

/// Fill the bar with this computer's previews in the background, once playback has settled. Only where they come
/// first: with another provider in front they are a fallback, not worth the extra traffic.
pub fn warm() {
    let mine = crate::player::generation();
    crate::shim::async_runtime::spawn(async move {
        // Again while the file does not open: the server may be busy with the film itself.
        for wait in [4, 16, 16, 30, 60] {
            tokio::time::sleep(std::time::Duration::from_secs(wait)).await;
            let store = ctx().state::<crate::settings::SettingsStore>();
            if crate::player::generation() != mine
                || ordered_providers(&store.current().player).first() != Some(&"local")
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
    let providers = ordered_providers(&ctx().state::<crate::settings::SettingsStore>().current().player);
    let seekr_first = providers.first() == Some(&"seekr");
    let local_on = providers.contains(&"local");
    let previews = LIVE.with(|l| l.borrow().seekr.clone());
    let at = spot as f64 * AMBIENT_STEP;
    crate::shim::async_runtime::spawn(async move {
        let track = if seekr_first {
            previews.track.lock().await.clone().flatten()
        } else {
            None
        };
        let frame = match track {
            Some(t) => previews.crop(&t, at).await.ok().flatten(),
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
    let providers = ordered_providers(&ctx().state::<crate::settings::SettingsStore>().current().player);
    if providers.is_empty() {
        return;
    }
    let server = ctx().server();
    let seq = SEQ.fetch_add(1, Ordering::Relaxed) + 1;
    let previews = LIVE.with_borrow_mut(|l| {
        if l.item != item {
            *l = Live {
                item: item.clone(),
                ..Live::default()
            };
        }
        l.seq = seq;
        l.target = seconds;
        l.seekr.clone()
    });
    crate::shim::async_runtime::spawn(async move {
        for provider in providers {
            if SEQ.load(Ordering::Relaxed) != seq {
                return;
            }
            if provider == "seekr" {
                if duration >= 1.0
                    && let Some(tile) = previews.tile(&server, &item, duration, seconds, seq).await
                {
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
    use crate::seekr::SeekrCue;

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
        assert_eq!(ordered_providers(&p), vec!["local", "seekr"]);
        p.preview_sources[0].enabled = false;
        assert_eq!(ordered_providers(&p), vec!["seekr"]);
        p.seek_previews = false;
        assert!(ordered_providers(&p).is_empty());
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
