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
    /// Rises with every hover position; an answer for an older one is dropped.
    seq: u64,
    /// Local previews: the source generation and the keyframe time the newest request wants.
    generation: Option<u64>,
    key: Option<f64>,
    /// Seekr: looked up once per title (None while unknown or when it has nothing).
    seekr_asked: bool,
    seekr: Option<Arc<SeekrTrack>>,
}

thread_local! {
    static LIVE: RefCell<Live> = RefCell::new(Live::default());
}

/// Cap on decoded Seekr sprite sheets kept in RAM for the current title.
const MAX_SHEETS: usize = 8;
/// Decoded Seekr sheets of the playing title, shared with the decode tasks.
static SHEETS: Mutex<Vec<(String, Arc<image::RgbaImage>)>> = Mutex::new(Vec::new());
/// Bumped whenever the active title changes or resets so late fetches never populate stale sheets.
static SHEET_GEN: AtomicU64 = AtomicU64::new(0);

fn clear_sheets() {
    SHEET_GEN.fetch_add(1, Ordering::SeqCst);
    if let Ok(mut s) = SHEETS.lock() {
        s.clear();
    }
}

/// Show `pixels` for request `seq`, unless a newer position was asked for meanwhile.
fn show(seq: u64, pixels: Pixels) {
    let _ = slint::invoke_from_event_loop(move || {
        if LIVE.with(|l| l.borrow().seq) == seq {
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

/// A frame of the local previews (`data:image/jpeg;base64,…`).
fn decode_rgba(url: &str) -> Option<image::RgbaImage> {
    use base64::Engine;
    let b64 = url.split_once(";base64,")?.1;
    let bytes = base64::engine::general_purpose::STANDARD.decode(b64).ok()?;
    Some(
        image::load_from_memory_with_format(&bytes, image::ImageFormat::Jpeg)
            .ok()?
            .to_rgba8(),
    )
}

fn decode_data_url(url: &str) -> Option<Pixels> {
    decode_rgba(url).map(|i| pixels(&i))
}

/// The Seekr cue for a playing position (`source = client / scale`): the last one starting at or before it.
fn seekr_cue(track: &SeekrTrack, seconds: f64) -> Option<&crate::seekr::SeekrCue> {
    let scale = if track.scale > 0.0 { track.scale } else { 1.0 };
    let s = (seconds / scale).max(0.0);
    let i = track.cues.partition_point(|c| c.start <= s);
    track.cues.get(i.saturating_sub(1))
}

/// The Seekr tile for `seconds`, its sheet fetched once per title.
async fn seekr_tile(track: &SeekrTrack, seconds: f64) -> Option<image::RgbaImage> {
    let cue = seekr_cue(track, seconds).cloned()?;
    let epoch = SHEET_GEN.load(Ordering::SeqCst);
    let cached = SHEETS
        .lock()
        .ok()
        .and_then(|s| s.iter().find(|(u, _)| u == &cue.url).map(|(_, img)| Arc::clone(img)));
    let sheet = match cached {
        Some(s) => s,
        None => {
            let data = crate::seekr::serve_sheet(&ctx().app, &cue.url).await.ok()?;
            let img = Arc::new(image::load_from_memory(&data.bytes).ok()?.to_rgba8());
            if SHEET_GEN.load(Ordering::SeqCst) == epoch
                && let Ok(mut s) = SHEETS.lock()
                && !s.iter().any(|(u, _)| u == &cue.url)
            {
                if s.len() >= MAX_SHEETS {
                    s.remove(0);
                }
                s.push((cue.url.clone(), Arc::clone(&img)));
            }
            img
        }
    };
    let fits = cue.w > 0
        && cue.h > 0
        && cue.x.checked_add(cue.w).is_some_and(|x| x <= sheet.width())
        && cue.y.checked_add(cue.h).is_some_and(|y| y <= sheet.height());
    fits.then(|| image::imageops::crop_imm(&*sheet, cue.x, cue.y, cue.w, cue.h).to_image())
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
    let seekr = seekr_first.then(|| LIVE.with(|l| l.borrow().seekr.clone())).flatten();
    let at = spot as f64 * AMBIENT_STEP;
    crate::shim::async_runtime::spawn(async move {
        let frame = match seekr {
            Some(t) => seekr_tile(&t, at).await,
            None if local_on => {
                let reply = crate::playback::preview::player_preview_want(
                    ctx().app.clone(),
                    ctx().state(),
                    ctx().state(),
                    at,
                    None,
                )
                .await;
                let url = reply.ok().flatten().and_then(|r| r.url.or(r.near.map(|n| n.url)));
                url.as_deref().and_then(decode_rgba)
            }
            None => None,
        };
        let Some((top, bottom)) = frame.as_ref().and_then(bands) else {
            return;
        };
        let _ = slint::invoke_from_event_loop(move || {
            if AMBIENT.with(std::cell::Cell::get) == Some(spot) {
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
    clear_sheets();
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
    let seekr_on = providers.contains(&"seekr");
    let local_on = providers.contains(&"local");
    let local_first = providers.first() == Some(&"local");
    let server = ctx().server();
    let (seq, seekr, ask_seekr) = LIVE.with(|l| {
        let mut l = l.borrow_mut();
        if l.item != item {
            clear_sheets();
            *l = Live {
                item: item.clone(),
                ..Live::default()
            };
        }
        l.seq += 1;
        let ask = seekr_on && !local_first && !l.seekr_asked && duration >= 1.0;
        l.seekr_asked |= ask;
        (l.seq, l.seekr.clone(), ask)
    });
    if ask_seekr {
        let (server, item) = (server.clone(), item.clone());
        crate::shim::async_runtime::spawn(async move {
            let track = crate::seekr::preview_seekr(
                ctx().state(),
                ctx().state(),
                ctx().state(),
                server,
                item.clone(),
                (duration * 1000.0) as u64,
            )
            .await;
            if let Ok(Some(t)) = track {
                tracing::debug!(cues = t.cues.len(), "seek previews from Seekr");
                let _ = slint::invoke_from_event_loop(move || {
                    LIVE.with(|l| {
                        let mut l = l.borrow_mut();
                        if l.item == item {
                            l.seekr = Some(Arc::new(t));
                        }
                    });
                });
            }
        });
    }
    let use_seekr = seekr_on && !local_first;
    match (use_seekr, seekr) {
        (true, Some(track)) => {
            crate::shim::async_runtime::spawn(async move {
                if let Some(tile) = seekr_tile(&track, seconds).await {
                    show(seq, pixels(&tile));
                }
            });
        }
        _ if local_on => {
            crate::shim::async_runtime::spawn(async move {
                let reply = crate::playback::preview::player_preview_want(
                    ctx().app.clone(),
                    ctx().state(),
                    ctx().state(),
                    seconds,
                    Some(seq),
                )
                .await;
                let Ok(Some(r)) = reply else { return };
                let (generation, key) = (r.generation, r.key);
                let url = r.url.or(r.near.map(|n| n.url));
                let _ = slint::invoke_from_event_loop(move || {
                    LIVE.with(|l| {
                        let mut l = l.borrow_mut();
                        if l.seq == seq {
                            l.generation = Some(generation);
                            l.key = key;
                        }
                    });
                });
                if let Some(px) = url.as_deref().and_then(decode_data_url) {
                    show(seq, px);
                }
            });
        }
        _ => {}
    }
}

/// A local frame finished decoding (`player://preview`): shown when it is the one the pointer waits for.
pub fn pushed(payload: &serde_json::Value) {
    let num = |k: &str| payload.get(k).and_then(serde_json::Value::as_f64);
    let (Some(generation), Some(at)) = (payload.get("generation").and_then(serde_json::Value::as_u64), num("at"))
    else {
        return;
    };
    let Some(url) = payload.get("url").and_then(|v| v.as_str()).map(str::to_owned) else {
        return;
    };
    let _ = slint::invoke_from_event_loop(move || {
        let seq = LIVE.with(|l| {
            let l = l.borrow();
            let exact = l.generation == Some(generation) && l.key.is_some_and(|k| (k - at).abs() < 0.001);
            exact.then_some(l.seq)
        });
        if let Some(seq) = seq {
            crate::shim::async_runtime::spawn_blocking(move || {
                if let Some(px) = decode_data_url(&url) {
                    show(seq, px);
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

    #[test]
    fn local_frames_are_jpeg_data_urls() {
        let img = image::RgbImage::from_pixel(4, 2, image::Rgb([200, 10, 10]));
        let mut jpeg = Vec::new();
        image::DynamicImage::ImageRgb8(img)
            .write_to(&mut std::io::Cursor::new(&mut jpeg), image::ImageFormat::Jpeg)
            .ok();
        use base64::Engine;
        let url = format!(
            "data:image/jpeg;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(&jpeg)
        );
        let px = decode_data_url(&url);
        assert_eq!(px.map(|p| (p.width(), p.height())), Some((4, 2)));
        assert!(decode_data_url("not a url").is_none());
    }
}
