//! Resolves YouTube trailer IDs to direct playable stream URLs for Granary's native libmpv player.
//! Tries YouTube's InnerTube iOS player endpoint first (pure HTTP, zero external binaries) and falls back to
//! `yt-dlp` on `PATH` if installed; callers fall back to opening the browser if both fail.
use serde::Deserialize;
use std::sync::OnceLock;
use std::time::Duration;

const INNERTUBE_URL: &str = "https://www.youtube.com/youtubei/v1/player?prettyPrint=false";
const IOS_UA: &str = "com.google.ios.youtube/20.10.4 (iPhone16,2; U; CPU iOS 18_3_2 like Mac OS X;)";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(12);
const MAX_BODY: usize = 4 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrailerStream {
    pub video_url: String,
    pub audio_url: Option<String>,
    pub user_agent: Option<String>,
}

/// Same YouTube video-id validation as `about::open_trailer`.
pub fn valid_key(key: &str) -> bool {
    (6..=16).contains(&key.len()) && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn client() -> Option<&'static reqwest::Client> {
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
    let http = client().ok_or_else(|| "http client unavailable".to_owned())?;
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
    bitrate: Option<u64>,
    audio_track: Option<AudioTrackMeta>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AudioTrackMeta {
    audio_is_default: Option<bool>,
}

fn codec_rank(mime: &str) -> u8 {
    // Prefer widely hardware-accelerated codecs (H.264 > VP9 > AV1 > other) at the same resolution.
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
                && f.height.unwrap_or(0) <= 2160
        })
        .max_by_key(|f| {
            let mime = f.mime_type.as_deref().unwrap_or_default();
            (f.height.unwrap_or(0), codec_rank(mime), f.bitrate.unwrap_or(0))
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
    if let (Some(v), Some(a)) = (
        best_video.and_then(|f| f.url.clone()),
        best_audio.and_then(|f| f.url.clone()),
    ) {
        return Ok(TrailerStream {
            video_url: v,
            audio_url: Some(a),
            user_agent: Some(IOS_UA.to_owned()),
        });
    }
    if let Some(hls) = data.hls_manifest_url.filter(|u| u.starts_with("https://")) {
        return Ok(TrailerStream {
            video_url: hls,
            audio_url: None,
            user_agent: Some(IOS_UA.to_owned()),
        });
    }
    if let Some(muxed) = data
        .formats
        .iter()
        .filter(|f| f.url.as_deref().is_some_and(|u| u.starts_with("https://")))
        .max_by_key(|f| (f.height.unwrap_or(0), f.bitrate.unwrap_or(0)))
        .and_then(|f| f.url.clone())
    {
        return Ok(TrailerStream {
            video_url: muxed,
            audio_url: None,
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
            "bestvideo[height<=1080]+bestaudio/best[height<=1080]/best",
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
    let audio_url = lines.next().map(str::to_owned);
    Ok(TrailerStream {
        video_url,
        audio_url,
        user_agent: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_best_adaptive_video_and_default_audio() {
        let json = br#"{
            "playabilityStatus": { "status": "OK" },
            "streamingData": {
                "adaptiveFormats": [
                    { "url": "https://v.example/720", "mimeType": "video/mp4; codecs=\"avc1.4D401F\"", "height": 720, "bitrate": 800000 },
                    { "url": "https://v.example/1080-vp9", "mimeType": "video/webm; codecs=\"vp09\"", "height": 1080, "bitrate": 2000000 },
                    { "url": "https://v.example/1080-avc", "mimeType": "video/mp4; codecs=\"avc1.640028\"", "height": 1080, "bitrate": 1800000 },
                    { "url": "https://a.example/dub", "mimeType": "audio/webm; codecs=\"opus\"", "bitrate": 160000, "audioTrack": { "audioIsDefault": false } },
                    { "url": "https://a.example/orig", "mimeType": "audio/mp4; codecs=\"mp4a.40.2\"", "bitrate": 128000, "audioTrack": { "audioIsDefault": true } }
                ]
            }
        }"#;
        let stream = parse_innertube(json).ok();
        assert_eq!(
            stream,
            Some(TrailerStream {
                video_url: "https://v.example/1080-avc".into(),
                audio_url: Some("https://a.example/orig".into()),
                user_agent: Some(IOS_UA.into()),
            })
        );
    }

    #[test]
    fn falls_back_to_hls_and_rejects_unplayable() {
        let hls = br#"{
            "playabilityStatus": { "status": "OK" },
            "streamingData": { "hlsManifestUrl": "https://manifest.example/master.m3u8" }
        }"#;
        let got = parse_innertube(hls).ok();
        assert_eq!(
            got.as_ref().map(|s| s.video_url.as_str()),
            Some("https://manifest.example/master.m3u8")
        );
        assert_eq!(got.and_then(|s| s.audio_url), None);

        let blocked = br#"{"playabilityStatus": {"status": "LOGIN_REQUIRED", "reason": "Sign in"}}"#;
        assert!(parse_innertube(blocked).is_err());
    }
}
