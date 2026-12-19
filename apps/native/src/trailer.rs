//! Resolves YouTube trailer IDs to direct playable streams and serves them through Granary's loopback relay
//! with bounded 2 MiB HTTP range requests (required by YouTube's iOS adaptive endpoints, which return 403 on
//! HEAD or open-ended GET requests). Tries InnerTube iOS first (pure HTTP, up to 4K 2160p, zero external tools)
//! and falls back to `yt-dlp` on `PATH` if installed; the player falls back to the browser if playback fails.
use crate::playback::relay::{FetchFuture, MediaSource};
use bytes::Bytes;
use futures_util::{StreamExt, stream};
use granary_silo_api::ApiError;
use granary_silo_api::media::{FORWARDED_RESPONSE_HEADERS, MediaResponse};
use serde::Deserialize;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

const INNERTUBE_URL: &str = "https://www.youtube.com/youtubei/v1/player?prettyPrint=false";
const IOS_UA: &str = "com.google.ios.youtube/20.10.4 (iPhone16,2; U; CPU iOS 18_3_2 like Mac OS X;)";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(12);
const CHUNK_BYTES: u64 = 2 * 1024 * 1024;
const MAX_BODY: usize = 4 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrailerTrack {
    pub url: String,
    pub content_length: Option<u64>,
    pub content_type: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrailerStream {
    pub video: TrailerTrack,
    pub audio: Option<TrailerTrack>,
    pub user_agent: Option<String>,
}

/// Same YouTube video-id validation as `about::open_trailer`.
pub fn valid_key(key: &str) -> bool {
    (6..=16).contains(&key.len()) && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn api_client() -> Option<&'static reqwest::Client> {
    static CLIENT: OnceLock<Option<reqwest::Client>> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            reqwest::Client::builder()
                .connect_timeout(Duration::from_secs(8))
                .timeout(REQUEST_TIMEOUT)
                .build()
                .ok()
        })
        .as_ref()
}

fn media_client() -> Option<reqwest::Client> {
    static CLIENT: OnceLock<Option<reqwest::Client>> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            reqwest::Client::builder()
                .connect_timeout(Duration::from_secs(10))
                .read_timeout(Duration::from_secs(20))
                .build()
                .ok()
        })
        .clone()
}

/// Loopback relay source for a single trailer track. Translates mpv's `HEAD` and open-ended `Range: bytes=N-`
/// requests into bounded 2 MiB ranged `GET` requests so YouTube's `googlevideo.com` CDN returns 206 instead of 403.
pub struct TrailerSource {
    client: reqwest::Client,
    user_agent: Option<String>,
    content_length: Option<u64>,
    content_type: Option<String>,
}

impl TrailerSource {
    pub fn new(track: &TrailerTrack, user_agent: Option<String>) -> Result<Arc<Self>, String> {
        let client = media_client().ok_or_else(|| "media http client unavailable".to_owned())?;
        Ok(Arc::new(Self {
            client,
            user_agent,
            content_length: track.content_length,
            content_type: track.content_type.clone(),
        }))
    }
}

fn parse_range(headers: &[(String, String)]) -> Option<(u64, Option<u64>)> {
    let raw = headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("range"))
        .map(|(_, v)| v.as_str())?;
    let spec = raw.trim().strip_prefix("bytes=")?;
    let first = spec.split(',').next()?.trim();
    let (start_s, end_s) = first.split_once('-')?;
    let start: u64 = start_s.trim().parse().ok()?;
    let end = if end_s.trim().is_empty() {
        None
    } else {
        Some(end_s.trim().parse().ok()?)
    };
    Some((start, end))
}

fn parse_total_from_content_range(val: &str) -> Option<u64> {
    val.rsplit_once('/')?.1.trim().parse().ok()
}

fn extract_clen(url: &str) -> Option<u64> {
    url::Url::parse(url)
        .ok()?
        .query_pairs()
        .find(|(k, _)| k == "clen")
        .and_then(|(_, v)| v.parse().ok())
}

fn base_mime(mime: Option<&str>) -> Option<String> {
    mime.map(|m| m.split(';').next().unwrap_or(m).trim().to_owned())
        .filter(|m| !m.is_empty())
}

fn upstream_get(
    client: &reqwest::Client,
    url: &str,
    ua: Option<&str>,
    range: Option<(u64, u64)>,
) -> reqwest::RequestBuilder {
    let mut rb = client.get(url);
    if let Some(ua) = ua {
        rb = rb.header(reqwest::header::USER_AGENT, ua);
    }
    if let Some((start, end)) = range {
        rb = rb.header(reqwest::header::RANGE, format!("bytes={start}-{end}"));
    }
    rb
}

impl MediaSource for TrailerSource {
    fn fetch(&self, url: String, head: bool, headers: Vec<(String, String)>) -> FetchFuture {
        let client = self.client.clone();
        let ua = self.user_agent.clone();
        let known_len = self.content_length.or_else(|| extract_clen(&url));
        let content_type = self.content_type.clone();
        Box::pin(async move {
            // Answer HEAD without sending HEAD to YouTube (googlevideo returns 403 on HEAD).
            if head {
                let total = match known_len {
                    Some(n) => Some(n),
                    None => {
                        let resp = upstream_get(&client, &url, ua.as_deref(), Some((0, 0)))
                            .send()
                            .await
                            .map_err(|e| ApiError::Unreachable(e.without_url().to_string()))?;
                        resp.headers()
                            .get(reqwest::header::CONTENT_RANGE)
                            .and_then(|v| v.to_str().ok())
                            .and_then(parse_total_from_content_range)
                            .or_else(|| resp.content_length())
                    }
                };
                let mut out_headers = vec![("accept-ranges".into(), "bytes".into())];
                if let Some(n) = total {
                    out_headers.push(("content-length".into(), n.to_string()));
                }
                if let Some(ct) = content_type {
                    out_headers.push(("content-type".into(), ct));
                }
                return Ok(MediaResponse {
                    status: 200,
                    headers: out_headers,
                    body: Box::pin(stream::empty()),
                });
            }

            let req_range = parse_range(&headers);

            // Known-length adaptive stream: fetch consecutive bounded 2 MiB ranges from upstream.
            if let Some(total) = known_len.filter(|&n| n > 0) {
                let (req_start, req_end) = match req_range {
                    Some((s, e)) => {
                        if s >= total {
                            return Ok(MediaResponse {
                                status: 416,
                                headers: vec![("content-range".into(), format!("bytes */{total}"))],
                                body: Box::pin(stream::empty()),
                            });
                        }
                        let end = e.map_or(total - 1, |end| end.min(total - 1));
                        if s > end {
                            return Ok(MediaResponse {
                                status: 416,
                                headers: vec![("content-range".into(), format!("bytes */{total}"))],
                                body: Box::pin(stream::empty()),
                            });
                        }
                        (s, end)
                    }
                    None => (0, total - 1),
                };

                let first_end = (req_start + CHUNK_BYTES - 1).min(req_end);
                let first_resp = upstream_get(&client, &url, ua.as_deref(), Some((req_start, first_end)))
                    .send()
                    .await
                    .map_err(|e| ApiError::Unreachable(e.without_url().to_string()))?;
                let first_status = first_resp.status().as_u16();
                if !matches!(first_status, 200 | 206) {
                    return Err(ApiError::Http {
                        status: first_status,
                        problem: None,
                        retry_after: None,
                    });
                }

                let ct = content_type.or_else(|| {
                    first_resp
                        .headers()
                        .get(reqwest::header::CONTENT_TYPE)
                        .and_then(|v| v.to_str().ok())
                        .map(str::to_owned)
                });
                let resp_len = req_end - req_start + 1;
                let mut out_headers = vec![
                    ("accept-ranges".into(), "bytes".into()),
                    ("content-length".into(), resp_len.to_string()),
                ];
                let status = if req_range.is_some() {
                    out_headers.push(("content-range".into(), format!("bytes {req_start}-{req_end}/{total}")));
                    206
                } else {
                    200
                };
                if let Some(ct) = ct {
                    out_headers.push(("content-type".into(), ct));
                }

                let (tx, rx) = tokio::sync::mpsc::channel::<std::io::Result<Bytes>>(8);
                tokio::spawn(async move {
                    let mut stream_first = first_resp.bytes_stream();
                    while let Some(item) = stream_first.next().await {
                        let mapped = item.map_err(|e| std::io::Error::other(e.without_url().to_string()));
                        if tx.send(mapped).await.is_err() {
                            return;
                        }
                    }
                    let mut next_start = first_end + 1;
                    while next_start <= req_end {
                        let chunk_end = (next_start + CHUNK_BYTES - 1).min(req_end);
                        let resp = match upstream_get(&client, &url, ua.as_deref(), Some((next_start, chunk_end)))
                            .send()
                            .await
                        {
                            Ok(r) if matches!(r.status().as_u16(), 200 | 206) => r,
                            Ok(r) => {
                                let _ = tx
                                    .send(Err(std::io::Error::other(format!(
                                        "upstream HTTP {}",
                                        r.status().as_u16()
                                    ))))
                                    .await;
                                return;
                            }
                            Err(e) => {
                                let _ = tx.send(Err(std::io::Error::other(e.without_url().to_string()))).await;
                                return;
                            }
                        };
                        let mut s = resp.bytes_stream();
                        while let Some(item) = s.next().await {
                            let mapped = item.map_err(|e| std::io::Error::other(e.without_url().to_string()));
                            if tx.send(mapped).await.is_err() {
                                return;
                            }
                        }
                        next_start = chunk_end + 1;
                    }
                });

                let body = stream::unfold(rx, |mut rx| async move { rx.recv().await.map(|item| (item, rx)) });
                return Ok(MediaResponse {
                    status,
                    headers: out_headers,
                    body: Box::pin(body),
                });
            }

            // Unknown-length stream (e.g. HLS manifest): forward directly.
            let mut rb = client.get(&url);
            if let Some(ua) = ua.as_deref() {
                rb = rb.header(reqwest::header::USER_AGENT, ua);
            }
            for (k, v) in &headers {
                rb = rb.header(k.as_str(), v.as_str());
            }
            let resp = rb
                .send()
                .await
                .map_err(|e| ApiError::Unreachable(e.without_url().to_string()))?;
            let status = resp.status().as_u16();
            if !matches!(status, 200 | 206 | 304 | 416) {
                return Err(ApiError::Http {
                    status,
                    problem: None,
                    retry_after: None,
                });
            }
            let out_headers = resp
                .headers()
                .iter()
                .filter_map(|(k, v)| {
                    let name = k.as_str().to_ascii_lowercase();
                    FORWARDED_RESPONSE_HEADERS
                        .contains(&name.as_str())
                        .then(|| v.to_str().ok().map(|s| (name, s.to_owned())))
                        .flatten()
                })
                .collect();
            let body = resp
                .bytes_stream()
                .map(|r| r.map_err(|e| std::io::Error::other(e.without_url().to_string())));
            Ok(MediaResponse {
                status,
                headers: out_headers,
                body: Box::pin(body),
            })
        })
    }
}

/// Resolve a YouTube video ID to a direct stream playable by libmpv.
pub async fn resolve(key: &str) -> Result<TrailerStream, String> {
    if !valid_key(key) {
        return Err("invalid YouTube video id".into());
    }
    match resolve_innertube(key).await {
        Ok(stream) => Ok(stream),
        Err(first_err) => {
            tracing::debug!(error = %first_err, "innertube trailer resolve failed; trying yt-dlp");
            resolve_ytdlp(key).await.map_err(|_| first_err)
        }
    }
}

async fn resolve_innertube(key: &str) -> Result<TrailerStream, String> {
    let http = api_client().ok_or_else(|| "http client unavailable".to_owned())?;
    let body = serde_json::json!({
        "context": {
            "client": {
                "clientName": "IOS",
                "clientVersion": "20.10.4",
                "deviceMake": "Apple",
                "deviceModel": "iPhone16,2",
                "osName": "iPhone",
                "osVersion": "18.3.2.22D82",
                "hl": "en",
                "gl": "US"
            }
        },
        "videoId": key,
        "contentCheckOk": true,
        "racyCheckOk": true
    });
    let mut resp = http
        .post(INNERTUBE_URL)
        .header(reqwest::header::USER_AGENT, IOS_UA)
        .json(&body)
        .send()
        .await
        .map_err(|e| e.without_url().to_string())?
        .error_for_status()
        .map_err(|e| e.without_url().to_string())?;
    if resp.content_length().is_some_and(|n| n > MAX_BODY as u64) {
        return Err("trailer response too large".into());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = resp.chunk().await.map_err(|e| e.without_url().to_string())? {
        if bytes.len() + chunk.len() > MAX_BODY {
            return Err("trailer response too large".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    parse_innertube(&bytes)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlayerResponse {
    playability_status: Option<PlayabilityStatus>,
    streaming_data: Option<StreamingData>,
}

#[derive(Deserialize)]
struct PlayabilityStatus {
    status: Option<String>,
    reason: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StreamingData {
    #[serde(default)]
    formats: Vec<Format>,
    #[serde(default)]
    adaptive_formats: Vec<Format>,
    hls_manifest_url: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Format {
    url: Option<String>,
    mime_type: Option<String>,
    height: Option<u32>,
    fps: Option<u32>,
    bitrate: Option<u64>,
    content_length: Option<String>,
    audio_track: Option<AudioTrackMeta>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AudioTrackMeta {
    audio_is_default: Option<bool>,
}

fn codec_rank(mime: &str) -> u8 {
    // At the same resolution, prefer widely hardware-accelerated codecs (H.264 > VP9 > AV1).
    if mime.contains("avc1") {
        3
    } else if mime.contains("vp09") || mime.contains("vp9") {
        2
    } else if mime.contains("av01") {
        1
    } else {
        0
    }
}

fn to_track(f: &Format) -> Option<TrailerTrack> {
    let url = f.url.clone().filter(|u| u.starts_with("https://"))?;
    let content_length = f
        .content_length
        .as_deref()
        .and_then(|s| s.parse::<u64>().ok())
        .or_else(|| extract_clen(&url));
    Some(TrailerTrack {
        url,
        content_length,
        content_type: base_mime(f.mime_type.as_deref()),
    })
}

fn parse_innertube(bytes: &[u8]) -> Result<TrailerStream, String> {
    let resp: PlayerResponse = serde_json::from_slice(bytes).map_err(|e| format!("bad player json: {e}"))?;
    if let Some(ps) = &resp.playability_status
        && ps.status.as_deref() != Some("OK")
    {
        let reason = ps.reason.as_deref().unwrap_or("video not playable");
        return Err(format!("youtube: {reason}"));
    }
    let Some(data) = resp.streaming_data else {
        return Err("no streaming data".into());
    };
    let best_video = data
        .adaptive_formats
        .iter()
        .filter(|f| {
            f.url.as_deref().is_some_and(|u| u.starts_with("https://"))
                && f.mime_type.as_deref().is_some_and(|m| m.starts_with("video/"))
        })
        .max_by_key(|f| {
            let mime = f.mime_type.as_deref().unwrap_or_default();
            (
                f.height.unwrap_or(0),
                f.fps.unwrap_or(0),
                codec_rank(mime),
                f.bitrate.unwrap_or(0),
            )
        });
    let best_audio = data
        .adaptive_formats
        .iter()
        .filter(|f| {
            f.url.as_deref().is_some_and(|u| u.starts_with("https://"))
                && f.mime_type.as_deref().is_some_and(|m| m.starts_with("audio/"))
        })
        .max_by_key(|f| {
            let is_default = f.audio_track.as_ref().and_then(|t| t.audio_is_default).unwrap_or(false);
            (is_default, f.bitrate.unwrap_or(0))
        });
    if let (Some(video), Some(audio)) = (best_video.and_then(to_track), best_audio.and_then(to_track)) {
        return Ok(TrailerStream {
            video,
            audio: Some(audio),
            user_agent: Some(IOS_UA.to_owned()),
        });
    }
    if let Some(hls) = data.hls_manifest_url.filter(|u| u.starts_with("https://")) {
        return Ok(TrailerStream {
            video: TrailerTrack {
                url: hls,
                content_length: None,
                content_type: Some("application/vnd.apple.mpegurl".into()),
            },
            audio: None,
            user_agent: Some(IOS_UA.to_owned()),
        });
    }
    if let Some(muxed) = data
        .formats
        .iter()
        .filter(|f| f.url.as_deref().is_some_and(|u| u.starts_with("https://")))
        .max_by_key(|f| (f.height.unwrap_or(0), f.bitrate.unwrap_or(0)))
        .and_then(to_track)
    {
        return Ok(TrailerStream {
            video: muxed,
            audio: None,
            user_agent: Some(IOS_UA.to_owned()),
        });
    }
    Err("no direct trailer stream found".into())
}

async fn resolve_ytdlp(key: &str) -> Result<TrailerStream, String> {
    let url = format!("https://www.youtube.com/watch?v={key}");
    let output = tokio::task::spawn_blocking(move || {
        let mut cmd = std::process::Command::new("yt-dlp");
        cmd.args([
            "-g",
            "--no-playlist",
            "--no-warnings",
            "-f",
            "bestvideo+bestaudio/best",
            &url,
        ]);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        cmd.output()
    });
    let output = tokio::time::timeout(REQUEST_TIMEOUT, output)
        .await
        .map_err(|_| "yt-dlp timed out".to_owned())?
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err("yt-dlp failed".into());
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut lines = stdout
        .lines()
        .map(str::trim)
        .filter(|l| l.starts_with("https://") || l.starts_with("http://"));
    let video_url = lines
        .next()
        .ok_or_else(|| "yt-dlp returned no url".to_owned())?
        .to_owned();
    let video = TrailerTrack {
        content_length: extract_clen(&video_url),
        url: video_url,
        content_type: None,
    };
    let audio = lines.next().map(|u| TrailerTrack {
        content_length: extract_clen(u),
        url: u.to_owned(),
        content_type: None,
    });
    Ok(TrailerStream {
        video,
        audio,
        user_agent: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_highest_resolution_video_and_default_audio() {
        let json = br#"{
            "playabilityStatus": { "status": "OK" },
            "streamingData": {
                "adaptiveFormats": [
                    { "url": "https://v.example/1080", "mimeType": "video/mp4; codecs=\"avc1.640028\"", "height": 1080, "fps": 30, "bitrate": 3000000, "contentLength": "1000" },
                    { "url": "https://v.example/2160-av1", "mimeType": "video/mp4; codecs=\"av01.0.13M.10\"", "height": 2160, "fps": 60, "bitrate": 12000000, "contentLength": "4000" },
                    { "url": "https://v.example/2160-vp9", "mimeType": "video/webm; codecs=\"vp09.02.51\"", "height": 2160, "fps": 60, "bitrate": 15000000, "contentLength": "5000" },
                    { "url": "https://a.example/dub", "mimeType": "audio/webm; codecs=\"opus\"", "bitrate": 160000, "contentLength": "300", "audioTrack": { "audioIsDefault": false } },
                    { "url": "https://a.example/orig", "mimeType": "audio/mp4; codecs=\"mp4a.40.2\"", "bitrate": 128000, "contentLength": "250", "audioTrack": { "audioIsDefault": true } }
                ]
            }
        }"#;
        let stream = parse_innertube(json).ok();
        assert_eq!(
            stream,
            Some(TrailerStream {
                video: TrailerTrack {
                    url: "https://v.example/2160-vp9".into(),
                    content_length: Some(5000),
                    content_type: Some("video/webm".into()),
                },
                audio: Some(TrailerTrack {
                    url: "https://a.example/orig".into(),
                    content_length: Some(250),
                    content_type: Some("audio/mp4".into()),
                }),
                user_agent: Some(IOS_UA.into()),
            })
        );
    }

    #[test]
    fn falls_back_to_hls_and_parses_ranges() {
        let hls = br#"{
            "playabilityStatus": { "status": "OK" },
            "streamingData": { "hlsManifestUrl": "https://manifest.example/master.m3u8" }
        }"#;
        let got = parse_innertube(hls).ok();
        assert_eq!(
            got.as_ref().map(|s| s.video.url.as_str()),
            Some("https://manifest.example/master.m3u8")
        );
        assert_eq!(got.and_then(|s| s.audio), None);

        let blocked = br#"{"playabilityStatus": {"status": "LOGIN_REQUIRED", "reason": "Sign in"}}"#;
        assert!(parse_innertube(blocked).is_err());

        assert_eq!(
            parse_range(&[("range".into(), "bytes=0-1023".into())]),
            Some((0, Some(1023)))
        );
        assert_eq!(
            parse_range(&[("Range".into(), "bytes=4096-".into())]),
            Some((4096, None))
        );
        assert_eq!(
            extract_clen("https://r.googlevideo.com/videoplayback?itag=271&clen=62712994&dur=160"),
            Some(62_712_994)
        );
    }
}
