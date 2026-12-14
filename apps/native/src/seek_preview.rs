//! Seek-bar previews in the player (the WebView build's `previews.ts` and `useLocalPreview.ts`): Seekr tiles when the
//! user saved a key and Seekr knows the title (ADR-0011), otherwise frames decoded from the file itself (ADR-0009,
//! `playback::preview`). Server trickplay is not offered: the owner does not generate it (2026-11-16).
//! shortcut: Seekr is tried before local whatever order Settings lists, upgrade when someone reorders the sources.
use crate::app::ctx;
use crate::seekr::SeekrTrack;
use slint::{Rgba8Pixel, SharedPixelBuffer};
use std::cell::RefCell;
use std::collections::HashMap;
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

/// Decoded Seekr sheets of the playing title, shared with the decode tasks.
static SHEETS: Mutex<Option<HashMap<String, Arc<image::RgbaImage>>>> = Mutex::new(None);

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
fn decode_data_url(url: &str) -> Option<Pixels> {
    use base64::Engine;
    let b64 = url.split_once(";base64,")?.1;
    let bytes = base64::engine::general_purpose::STANDARD.decode(b64).ok()?;
    let img = image::load_from_memory_with_format(&bytes, image::ImageFormat::Jpeg).ok()?;
    Some(pixels(&img.to_rgba8()))
}

/// The Seekr cue for a playing position (`source = client / scale`): the last one starting at or before it.
fn seekr_cue(track: &SeekrTrack, seconds: f64) -> Option<&crate::seekr::SeekrCue> {
    let scale = if track.scale > 0.0 { track.scale } else { 1.0 };
    let s = (seconds / scale).max(0.0);
    let i = track.cues.partition_point(|c| c.start <= s);
    track.cues.get(i.saturating_sub(1))
}

/// Forget the previous title's previews.
pub fn reset() {
    LIVE.with(|l| *l.borrow_mut() = Live::default());
    if let Ok(mut s) = SHEETS.lock() {
        *s = None;
    }
    crate::player::with_global(|p| p.set_has_preview(false));
}

/// The pointer is over `seconds` of the bar (UI thread).
pub fn want(seconds: f64, duration: f64) {
    let Some(item) = crate::player::playing_id() else {
        return;
    };
    let server = ctx().server();
    let (seq, seekr, ask_seekr) = LIVE.with(|l| {
        let mut l = l.borrow_mut();
        if l.item != item {
            *l = Live {
                item: item.clone(),
                ..Live::default()
            };
        }
        l.seq += 1;
        let ask = !l.seekr_asked && duration >= 1.0;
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
    match seekr {
        Some(track) => crate::shim::async_runtime::spawn(async move {
            let Some(cue) = seekr_cue(&track, seconds).cloned() else {
                return;
            };
            let cached = SHEETS.lock().ok().and_then(|s| s.as_ref()?.get(&cue.url).cloned());
            let sheet = match cached {
                Some(s) => s,
                None => {
                    let Ok(data) = crate::seekr::serve_sheet(&ctx().app, &cue.url).await else {
                        return;
                    };
                    let Ok(img) = image::load_from_memory(&data.bytes) else {
                        return;
                    };
                    let img = Arc::new(img.to_rgba8());
                    if let Ok(mut s) = SHEETS.lock() {
                        s.get_or_insert_with(HashMap::new)
                            .insert(cue.url.clone(), Arc::clone(&img));
                    }
                    img
                }
            };
            if cue.x + cue.w <= sheet.width() && cue.y + cue.h <= sheet.height() && cue.w > 0 && cue.h > 0 {
                let tile = image::imageops::crop_imm(&*sheet, cue.x, cue.y, cue.w, cue.h).to_image();
                show(seq, pixels(&tile));
            }
        }),
        None => crate::shim::async_runtime::spawn(async move {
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
        }),
    };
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
