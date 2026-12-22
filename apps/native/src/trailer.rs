//! Resolves YouTube trailer IDs to direct playable streams and serves them through Granary's loopback relay
//! with bounded 512 KiB HTTP range requests (required by YouTube's iOS adaptive endpoints, which return 403 on
//! HEAD or open-ended GET requests). Tries InnerTube iOS Producer then iOS (pure HTTP)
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
const PRODUCER_UA: &str = "com.google.ios.youtubeproducer/0.147.945 (iPhone16,2; U; CPU iOS 18_3_2 like Mac OS X;)";
const BLOCK_TIMEOUT: Duration = Duration::from_secs(5);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(12);
const CHUNK_BYTES: u64 = 512 * 1024;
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

/// A YouTube video id as TMDB/the server reports it: 11 URL-safe characters (some older ids are shorter).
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
/// requests into bounded 512 KiB ranged `GET` requests so YouTube's `googlevideo.com` CDN returns 206 instead of 403.
#[derive(Clone)]
pub struct TrailerSource {
    cache: Arc<std::sync::Mutex<std::collections::VecDeque<(u64, Bytes)>>>,
    client: reqwest::Client,
    user_agent: Option<String>,
    content_length: Option<u64>,
    content_type: Option<String>,
}

impl TrailerSource {
    pub fn new(track: &TrailerTrack, user_agent: Option<String>) -> Result<Arc<Self>, String> {
        let client = media_client().ok_or_else(|| "media http client unavailable".to_owned())?;
        Ok(Arc::new(Self {
            cache: Arc::default(),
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

impl TrailerSource {
    // Align reads so a seek back into an already downloaded region needs no CDN round trip.
    async fn read_at(&self, url: &str, total: u64, pos: u64, end: u64) -> std::io::Result<Bytes> {
        let start = pos / CHUNK_BYTES * CHUNK_BYTES;
        let last = start.saturating_add(CHUNK_BYTES - 1).min(total - 1);
        let cached = self.cache.lock().ok().and_then(|cache| {
            cache
                .iter()
                .find(|(offset, _)| *offset == start)
                .map(|(_, data)| data.clone())
        });
        let data = if let Some(data) = cached {
            data
        } else {
            let mut attempts = 0;
            let data = loop {
                match self.download(url, total, start, last).await {
                    Ok(data) => break data,
                    Err(e) if attempts >= 2 => return Err(e),
                    Err(_) => {
                        attempts += 1;
                        tokio::time::sleep(Duration::from_millis(150 * attempts)).await;
                    }
                }
            };
            if let Ok(mut cache) = self.cache.lock() {
                if cache.len() >= 32 {
                    cache.pop_front();
                }
                cache.push_back((start, data.clone()));
            }
            data
        };
        Ok(data.slice((pos - start) as usize..=(end.min(last) - start) as usize))
    }

    async fn download(&self, url: &str, total: u64, start: u64, last: u64) -> std::io::Result<Bytes> {
        use std::io::Error;
        let clean = |e: reqwest::Error| Error::other(e.without_url());
        let mut resp = upstream_get(&self.client, url, self.user_agent.as_deref(), Some((start, last)))
            .timeout(BLOCK_TIMEOUT)
            .send()
            .await
            .map_err(clean)?;
        let expected = format!("bytes {start}-{last}/{total}");
        match resp.status().as_u16() {
            206 if resp
                .headers()
                .get(reqwest::header::CONTENT_RANGE)
                .and_then(|h| h.to_str().ok())
                == Some(expected.as_str()) => {}
            200 if start == 0 && last + 1 == total => {}
            status => return Err(Error::other(format!("invalid trailer range response (HTTP {status})"))),
        }
        // Publish only complete blocks. A retry must never duplicate bytes already sent to mpv.
        let size = (last - start + 1) as usize;
        let mut data = Vec::with_capacity(size);
        while let Some(chunk) = resp.chunk().await.map_err(clean)? {
            if chunk.len() > size - data.len() {
                return Err(Error::other("oversized trailer range"));
            }
            data.extend_from_slice(&chunk);
        }
        if data.len() != size {
            return Err(Error::other("truncated trailer range"));
        }
        Ok(Bytes::from(data))
    }
}

impl MediaSource for TrailerSource {
    fn fetch(&self, url: String, head: bool, headers: Vec<(String, String)>) -> FetchFuture {
        let source = self.clone();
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
                        if !resp.status().is_success() {
                            return Ok(MediaResponse {
                                status: resp.status().as_u16(),
                                headers: Vec::new(),
                                body: Box::pin(stream::empty()),
                            });
                        }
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

            // Known-length adaptive stream: fetch consecutive bounded 512 KiB ranges from upstream.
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
                if let Some(ct) = content_type {
                    out_headers.push(("content-type".into(), ct));
                }

                // Keep one block in flight ahead of playback. buffered preserves order
                // and dropping the response on seek cancels both requests.
                let blocks = (req_start / CHUNK_BYTES)..=(req_end / CHUNK_BYTES);
                let body = stream::iter(blocks)
                    .map(move |block| {
                        let source = source.clone();
                        let url = url.clone();
                        async move {
                            source
                                .read_at(&url, total, req_start.max(block * CHUNK_BYTES), req_end)
                                .await
                        }
                    })
                    .buffered(2);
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
    // Prefer the reliable HD endpoint. If it stalls, let the alternate client
    // compete without waiting through another full request timeout.
    let primary = resolve_innertube(key, "IOS_PRODUCER", "0.147.945", PRODUCER_UA);
    let alternate = resolve_innertube(key, "IOS", "20.10.4", IOS_UA);
    tokio::pin!(primary, alternate);
    let result = tokio::select! {
        r = &mut primary => match r {
            Ok(stream) => Ok(stream),
            Err(_) => alternate.await,
        },
        () = tokio::time::sleep(Duration::from_millis(800)) => tokio::select! {
            r = &mut primary => match r { Ok(stream) => Ok(stream), Err(_) => alternate.await },
            r = &mut alternate => match r { Ok(stream) => Ok(stream), Err(_) => primary.await },
        }
    };
    match result {
        Ok(stream) => return Ok(stream),
        Err(err) => tracing::debug!(error = %err, "trailer sources unavailable"),
    }
    resolve_ytdlp(key).await
}

async fn probe_tail(track: &TrailerTrack, ua: &str) -> Result<(), String> {
    let Some(total) = track.content_length.filter(|n| *n > 0) else {
        return Ok(());
    };
    let client = media_client().ok_or_else(|| "media client unavailable".to_owned())?;
    let start = total.saturating_sub(1024);
    let resp = upstream_get(&client, &track.url, Some(ua), Some((start, total - 1)))
        .timeout(Duration::from_secs(4))
        .send()
        .await
        .map_err(|e| e.without_url().to_string())?;
    let expected = format!("bytes {start}-{}/{total}", total - 1);
    if resp.status() != 206
        || resp
            .headers()
            .get(reqwest::header::CONTENT_RANGE)
            .and_then(|v| v.to_str().ok())
            != Some(expected.as_str())
    {
        return Err(format!("trailer tail unavailable (HTTP {})", resp.status()));
    }
    let bytes = resp.bytes().await.map_err(|e| e.without_url().to_string())?;
    if bytes.len() as u64 != total - start {
        return Err("truncated trailer probe".into());
    }
    Ok(())
}

async fn resolve_innertube(key: &str, name: &str, version: &str, ua: &str) -> Result<TrailerStream, String> {
    let http = api_client().ok_or_else(|| "http client unavailable".to_owned())?;
    let body = serde_json::json!({
        "context": {
            "client": {
                "clientName": name,
                "userAgent": ua,
                "clientVersion": version,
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
        .header(reqwest::header::USER_AGENT, ua)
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
    let stream = parse_innertube(&bytes, ua)?;
    tokio::try_join!(probe_tail(&stream.video, ua), async {
        if let Some(audio) = &stream.audio {
            probe_tail(audio, ua).await?;
        }
        Ok(())
    })?;
    Ok(stream)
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

fn parse_innertube(bytes: &[u8], ua: &str) -> Result<TrailerStream, String> {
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
            user_agent: Some(ua.to_owned()),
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
            user_agent: Some(ua.to_owned()),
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
            user_agent: Some(ua.to_owned()),
        });
    }
    Err("no direct trailer stream found".into())
}

async fn helper_output(mut cmd: tokio::process::Command, timeout: Duration) -> Result<std::process::Output, String> {
    tokio::time::timeout(timeout, cmd.kill_on_drop(true).output())
        .await
        .map_err(|_| "yt-dlp timed out".to_owned())?
        .map_err(|e| e.to_string())
}

async fn resolve_ytdlp(key: &str) -> Result<TrailerStream, String> {
    let url = format!("https://www.youtube.com/watch?v={key}");
    let mut cmd = tokio::process::Command::new("yt-dlp");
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
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let output = helper_output(cmd, REQUEST_TIMEOUT).await?;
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
#[allow(clippy::unwrap_used)] // test code
mod tests {
    use super::*;

    #[tokio::test]
    async fn delayed_helper_times_out() {
        #[cfg(windows)]
        let cmd = {
            let mut cmd = tokio::process::Command::new("powershell.exe");
            cmd.args(["-NoProfile", "-Command", "Start-Sleep -Seconds 5"])
                .creation_flags(0x0800_0000);
            cmd
        };
        #[cfg(not(windows))]
        let cmd = {
            let mut cmd = tokio::process::Command::new("sleep");
            cmd.arg("5");
            cmd
        };
        assert_eq!(
            helper_output(cmd, Duration::from_millis(100)).await.unwrap_err(),
            "yt-dlp timed out"
        );
    }

    #[tokio::test]
    async fn trailer_seek_retries_bad_ranges_and_reuses_complete_blocks() {
        use futures_util::TryStreamExt;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/video", listener.local_addr().unwrap());
        let total = CHUNK_BYTES + 4;
        let server = tokio::spawn(async move {
            for attempt in 0..4 {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut buf = [0; 2048];
                let n = socket.read(&mut buf).await.unwrap();
                let request = String::from_utf8_lossy(&buf[..n]);
                let (start, end) = if attempt == 0 {
                    (0, CHUNK_BYTES - 1)
                } else {
                    (CHUNK_BYTES, total - 1)
                };
                assert!(request.contains(&format!("bytes={start}-{end}")));
                let range = if attempt == 1 {
                    "0-3".into()
                } else {
                    format!("{start}-{end}")
                };
                let len = end - start + 1;
                let response = format!(
                    "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {range}/{total}\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n"
                );
                socket.write_all(response.as_bytes()).await.unwrap();
                let size = if attempt == 2 { 1 } else { len as usize };
                socket.write_all(&vec![attempt; size]).await.unwrap();
            }
        });
        let source = TrailerSource::new(
            &TrailerTrack {
                url: url.clone(),
                content_length: Some(total),
                content_type: None,
            },
            None,
        )
        .unwrap();
        for pos in [CHUNK_BYTES - 2, CHUNK_BYTES + 1, CHUNK_BYTES - 2] {
            let resp = source
                .fetch(url.clone(), false, vec![("Range".into(), format!("bytes={pos}-"))])
                .await
                .unwrap();
            assert_eq!(resp.status, 206);
            let chunks = resp.body.try_collect::<Vec<_>>().await.unwrap();
            let expected = if pos < CHUNK_BYTES {
                vec![0, 0, 3, 3, 3, 3]
            } else {
                vec![3, 3, 3]
            };
            assert_eq!(chunks.concat(), expected);
        }
        server.await.unwrap();
    }

    #[tokio::test]
    #[ignore = "requires live YouTube access"]
    async fn trailer_live_seek() {
        use futures_util::TryStreamExt;
        let stream = resolve("aqz-KE-bpKQ").await.unwrap();
        for track in std::iter::once(&stream.video).chain(stream.audio.iter()) {
            let source = TrailerSource::new(track, stream.user_agent.clone()).unwrap();
            let total = track.content_length.unwrap();
            for pos in [0, total / 2, total - 1024, 1024] {
                let resp = source
                    .fetch(
                        track.url.clone(),
                        false,
                        vec![("Range".into(), format!("bytes={pos}-{}", pos + 1023))],
                    )
                    .await
                    .unwrap();
                assert_eq!(resp.body.try_collect::<Vec<_>>().await.unwrap().concat().len(), 1024);
            }
        }
    }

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
        let stream = parse_innertube(json, IOS_UA).ok();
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
        let got = parse_innertube(hls, IOS_UA).ok();
        assert_eq!(
            got.as_ref().map(|s| s.video.url.as_str()),
            Some("https://manifest.example/master.m3u8")
        );
        assert_eq!(got.and_then(|s| s.audio), None);

        let blocked = br#"{"playabilityStatus": {"status": "LOGIN_REQUIRED", "reason": "Sign in"}}"#;
        assert!(parse_innertube(blocked, IOS_UA).is_err());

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
