//! In-process [`SiloApi`] that behaves like a small Silo server: token rotation, expiry, revocation, PIN profiles,
//! profile-restricted libraries. Used by unit tests, the desktop host's tests and UI development without a server
//! (ADR-0004 "Consequences"). Data is synthetic.
use crate::api::{Auth, ImageData, SiloApi, UserFlag};
use crate::catalog::*;
use crate::error::{ApiError, Result};
use crate::media::{MediaRequest, MediaResponse, parse_range};
use crate::models::*;
use crate::playback::*;
use crate::secret::Secret;
use crate::together::{RoomGrant, RoomSelection, TogetherCapabilities};
use async_trait::async_trait;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

/// The mock's one personal collection.
const MOCK_COLLECTION: &str = "uc-1";

/// Problem type URI for a problem id, as the server builds it (`apiv2/problem.go@6791aac` L22).
pub fn problem(status: u16, id: &str) -> ApiError {
    ApiError::Http {
        status,
        problem: Some(Box::new(Problem {
            type_uri: format!("https://siloserver.org/docs/api/v2/problems/{id}"),
            title: id.into(),
            status: i64::from(status),
            detail: String::new(),
            instance: "urn:silo:request:mock".into(),
        })),
        retry_after: None,
    }
}

#[derive(Default)]
struct State {
    /// item id → the profile's flags and rating (one profile is enough for the mock).
    flags: HashMap<String, CatalogItemUserState>,
    ratings: HashMap<String, i64>,
    /// Items hidden from Continue Watching.
    dismissed: HashSet<String>,
    counter: u64,
    access_lifetime: i64,
    /// How long playback starts and replans take (a slow server).
    playback_delay: Duration,
    live_access: HashSet<String>,
    /// refresh token → user id
    live_refresh: HashMap<String, String>,
    /// profile token → profile id
    profile_tokens: HashMap<String, String>,
    refresh_calls: u32,
    unauthorized: u32,
    refresh_503: bool,
}

pub struct MockSiloApi {
    pub info: SystemInfo,
    pub server_id: String,
    users: Vec<(String, String, Account)>,
    profiles: Vec<Profile>,
    pins: HashMap<String, String>,
    libraries: Vec<UserLibrary>,
    /// profile id → allowed library ids (absent: all)
    restrictions: HashMap<String, Vec<String>>,
    state: Mutex<State>,
    /// Directory with the generated test clips (`scripts/gen-test-media.ps1`); media requests read from it.
    media_dir: Option<PathBuf>,
    playback: Mutex<MockPlayback>,
    /// The requests made so far, newest first.
    requests: Mutex<Vec<TitleRequest>>,
    inbox: Mutex<Vec<NotificationItem>>,
    /// The home page overrides saved so far.
    home_overrides: Mutex<Vec<HomeRowOverrideWrite>>,
    /// This device's subtitle appearance override, if any.
    subtitle_device: Mutex<Option<String>>,
    markers: Mutex<HashMap<String, FileMarkers>>,
    /// Reading positions saved so far, by book.
    ebook_progress: Mutex<HashMap<String, EbookProgress>>,
    /// Polls of the mock translation job so far (it completes on the second).
    ai_polls: Mutex<u32>,
    /// Setting values stored at `profile_device` scope (the only scope the app writes), by key.
    settings: Mutex<HashMap<String, serde_json::Value>>,
    /// The limit learned on this device after buffering (`buffering_quality_v1`).
    learned_limit: Mutex<Option<LearnedLimit>>,
    /// Simulated link speed: media is served no faster than a stream of the plan's delivered bitrate would arrive on
    /// it (`GRANARY_MOCK_LINK_KBPS`), so buffering and lowering can be tried without a slow network.
    link_kbps: Option<u64>,
}

/// The server's quality rungs (`playback-protocol-v3.md` §10 @749db96a): label, display name, height, kbps.
const QUALITY_LADDER: &[(&str, &str, i64, i64)] = &[
    ("2160p-high", "4K High", 2160, 40_000),
    ("2160p-medium", "4K Medium", 2160, 20_000),
    ("2160p-low", "4K Low", 2160, 10_000),
    ("1080p-high", "1080p High", 1080, 10_000),
    ("1080p-medium", "1080p Medium", 1080, 6_000),
    ("1080p-low", "1080p Low", 1080, 3_000),
    ("720p-high", "720p High", 720, 4_000),
    ("720p-medium", "720p Medium", 720, 2_000),
    ("720p-low", "720p Low", 720, 1_500),
    ("480p", "480p", 480, 1_500),
    ("480p-low", "480p Low", 480, 800),
    ("360p", "360p", 360, 300),
];

/// The real bitrate of `sdr_h264_1080p.mkv`, which encodes stream.
const SDR_1080P_CLIP_KBPS: i64 = 6_337;

#[derive(Debug, Clone, Copy)]
struct SourceFacts {
    width: i64,
    height: i64,
    kbps: i64,
}

/// The smallest resolution class whose bounds hold both dimensions (§10).
fn resolution_class(width: i64, height: i64) -> i64 {
    [
        (854, 480, 480),
        (1280, 962, 720),
        (2560, 1440, 1080),
        (4096, 3072, 2160),
    ]
    .into_iter()
    .find(|(w, h, _)| width <= *w && height <= *h)
    .map_or(4320, |(.., c)| c)
}

/// A class's bitrate for automatic and plain-label encodes (§10).
fn class_kbps(height: i64) -> i64 {
    match height {
        h if h >= 2160 => 20_000,
        h if h >= 1080 => 6_000,
        h if h >= 720 => 2_000,
        _ => 1_500,
    }
}

/// Installation id the mock advertises; a start/progress/stop/replan with another one is refused with 409.
pub const MOCK_INSTALLATION_ID: &str = "mock-installation-1";

#[derive(Debug, Clone, Default)]
struct MockSession {
    file_id: String,
    /// The current plan converts the file (it then streams the SDR 1080p clip).
    transcoded: bool,
    /// The current plan's delivered bitrate.
    delivered_kbps: i64,
    decision: PlaybackDecision,
    last_sequence: i64,
    accepted: Option<PlaybackAccepted>,
    stop_id: Option<String>,
    plans: u32,
}

/// What the mock playback server saw, for assertions.
#[derive(Debug, Clone, Default)]
pub struct MockPlayback {
    counter: u64,
    sessions: HashMap<String, MockSession>,
    /// attempt id → session id (start idempotency).
    attempts: HashMap<String, String>,
    /// (session, sequence, position, paused, outcome) per progress call.
    pub progress: Vec<(String, i64, f64, bool, String)>,
    /// (session, stop body) per stop call.
    pub stops: Vec<(String, PlaybackStopBody)>,
    pub starts: Vec<PlaybackStartBody>,
    pub replans: Vec<PlaybackReplanBody>,
    /// Media requests: (session, range header).
    pub media_requests: Vec<(String, Option<String>)>,
}

/// Defaults of the settings the mock defines (`contracts/settings/v1/manifest.json` @749db96a); `None` for an
/// unknown key.
fn mock_setting_default(key: &str) -> Option<serde_json::Value> {
    match key {
        "playback.preferred_quality" => Some("auto".into()),
        "playback.max_bitrate_kbps" => Some(serde_json::Value::Null),
        "playback.buffering_quality_mode" => Some("always".into()),
        _ => None,
    }
}

fn mock_setting_valid(key: &str, value: &serde_json::Value) -> bool {
    match key {
        "playback.preferred_quality" => value
            .as_str()
            .is_some_and(|v| ["auto", "480p", "720p", "1080p", "2160p", "original"].contains(&v)),
        "playback.max_bitrate_kbps" => value.is_null() || value.as_i64().is_some_and(|k| (100..=200_000).contains(&k)),
        "playback.buffering_quality_mode" => value.as_str().is_some_and(|v| ["never", "ask", "always"].contains(&v)),
        _ => false,
    }
}

fn profile(id: &str, name: &str, has_pin: bool, is_child: bool) -> Profile {
    Profile {
        id: id.into(),
        name: name.into(),
        has_pin,
        is_child,
        is_primary: id == "1",
        avatar_url: None,
        language: "en".into(),
        subtitle_language: String::new(),
        show_forced_subtitles: true,
        auto_skip_intro: false,
        auto_skip_credits: false,
        auto_skip_recap: false,
        max_playback_quality: String::new(),
    }
}

fn library(id: &str, name: &str, kind: &str, order: i64) -> UserLibrary {
    UserLibrary {
        id: id.into(),
        name: name.into(),
        kind: kind.into(),
        sort_order: order,
        box_sets_enabled: false,
        poster_url: None,
    }
}

impl MockSiloApi {
    /// A server with user `alice`/`pw`, profiles Alice (no PIN) and Kids (PIN 1234, one library), two libraries.
    pub fn demo() -> Self {
        let account = Account {
            id: "1".into(),
            username: "alice".into(),
            email: String::new(),
            role: "user".into(),
            permissions: vec!["marker_edit".into()],
            download_allowed: true,
            password_change_required: false,
        };
        Self {
            info: SystemInfo {
                api_major: 2,
                server_version: "mock".into(),
                contract_digest: crate::TESTED_CONTRACT_DIGESTS[0].into(),
                links: SystemInfoLinks {
                    openapi: "/api/v2/openapi.json".into(),
                    capabilities: "/api/v2/capabilities".into(),
                    identity: "/api/v2/system/identity".into(),
                },
                request_origin: None,
            },
            server_id: "3f2a9d5e-6b1c-4c7e-9a0d-2f4b8c1e7a35".into(),
            users: vec![("alice".into(), "pw".into(), account)],
            profiles: vec![profile("1", "Alice", false, false), profile("2", "Kids", true, true)],
            pins: HashMap::from([("2".to_owned(), "1234".to_owned())]),
            libraries: vec![
                library("1", "Movies", "movies", 0),
                library("2", "Shows", "series", 1),
                library("3", "Audiobooks", "audiobooks", 2),
                library("4", "Books", "books", 3),
            ],
            restrictions: HashMap::from([("2".to_owned(), vec!["2".to_owned()])]),
            state: Mutex::new(State {
                access_lifetime: 3600,
                ..State::default()
            }),
            media_dir: None,
            playback: Mutex::new(MockPlayback::default()),
            requests: Mutex::new(Vec::new()),
            inbox: Mutex::new(demo::inbox()),
            home_overrides: Mutex::new(Vec::new()),
            subtitle_device: Mutex::new(None),
            markers: Mutex::new(HashMap::new()),
            // The EPUB starts partway through, so a reader opens in a text chapter and the item shows "Continue".
            ebook_progress: Mutex::new(HashMap::from([(
                "k1".to_owned(),
                EbookProgress {
                    content_id: "k1".into(),
                    file_id: "k1-f1".into(),
                    location: "fraction:0.3".into(),
                    progress: 0.3,
                    updated_at: "2026-01-01T00:00:00.000Z".into(),
                },
            )])),
            ai_polls: Mutex::new(0),
            settings: Mutex::new(HashMap::new()),
            learned_limit: Mutex::new(None),
            link_kbps: None,
        }
    }

    /// Serve media as if over a link of this speed (see [`MockSiloApi::link_kbps`]).
    #[must_use]
    pub fn with_link_kbps(mut self, kbps: Option<u64>) -> Self {
        self.link_kbps = kbps.filter(|k| *k > 0);
        self
    }

    /// The demo home rows with the saved overrides applied, in order: removed rows are left out, hidden ones kept.
    fn home_row_list(&self) -> Result<Vec<HomeRowSetting>> {
        let saved = self.home_overrides.lock().map_err(|_| problem(500, "internal"))?;
        let mut rows: Vec<HomeRowSetting> = [
            ("featured", "Featured", "featured"),
            ("continue", "Continue watching", "continue_watching"),
            ("recent", "Recently added", "recently_added"),
        ]
        .into_iter()
        .zip(0_i64..)
        .filter_map(|((id, title, kind), admin_position)| {
            let o = saved.iter().find(|o| o.section_id == id);
            if o.is_some_and(|o| o.removed) {
                return None;
            }
            Some(HomeRowSetting {
                id: id.into(),
                section_type: kind.into(),
                title: title.into(),
                default_title: title.into(),
                featured: id == "featured",
                item_limit: 20,
                hidden: o.is_some_and(|o| o.hidden),
                customized: o.is_some(),
                position: o.and_then(|o| o.position).unwrap_or(admin_position),
                ..HomeRowSetting::default()
            })
        })
        .collect();
        rows.sort_by_key(|r| r.position);
        Ok(rows)
    }

    /// Serve media from this directory (test clips); without it media requests answer 404.
    pub fn with_media_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.media_dir = Some(dir.into());
        self
    }

    fn with_playback<T>(&self, f: impl FnOnce(&mut MockPlayback) -> T) -> T {
        match self.playback.lock() {
            Ok(mut p) => f(&mut p),
            Err(poisoned) => f(&mut poisoned.into_inner()),
        }
    }

    /// A copy of what the playback server recorded.
    pub fn playback_log(&self) -> MockPlayback {
        self.with_playback(|p| p.clone())
    }

    /// End a session server-side (as the liveness sweeper would): later progress answers 410.
    pub fn end_session(&self, session_id: &str) {
        self.with_playback(|p| {
            if let Some(sess) = p.sessions.get_mut(session_id) {
                sess.stop_id = Some("server-ended".into());
            }
        });
    }

    /// The clip a demo file plays: the HDR10 clip for the 2160p HDR version of the first movie, SDR clips otherwise.
    fn clip_for(&self, file_id: &str, transcoded: bool) -> Option<PathBuf> {
        let dir = self.media_dir.as_ref()?;
        let name = if transcoded {
            "sdr_h264_1080p.mkv"
        } else if file_id == "m1-f1" {
            "hdr10_hevc_main10_2160p.mkv"
        } else if file_id.ends_with("-f2") || file_id.starts_with('m') {
            "sdr_h264_1080p.mkv"
        } else {
            "sdr_h264_23976.mkv"
        };
        Some(dir.join(name))
    }

    /// Dynamic range and frame rate of the clip `clip_for` streams (the plan describes what mpv really gets, so the
    /// Phase 7 display policy can be exercised with the test clips).
    fn clip_facts(file_id: &str) -> (&'static str, f64) {
        if file_id == "m1-f1" {
            ("hdr10", 24_000.0 / 1001.0)
        } else if file_id.ends_with("-f2") || file_id.starts_with('m') {
            ("sdr", 25.0)
        } else {
            ("sdr", 24_000.0 / 1001.0)
        }
    }

    fn known_file(file_id: &str) -> Option<(String, FileVersion)> {
        let item = file_id.rsplit_once("-f")?.0;
        let detail = demo::detail(item)?;
        let version = detail.versions.into_iter().find(|v| v.file_id == file_id)?;
        Some((item.to_owned(), version))
    }

    fn plan(
        session_id: &str,
        plan_no: u32,
        version: &FileVersion,
        start: f64,
        audio: Option<i64>,
        subtitle: Option<i64>,
    ) -> PlaybackPlan {
        PlaybackPlan {
            plan_id: format!("{session_id}-plan-{plan_no}"),
            plan_attempt_key: format!("v3:{session_id}:{plan_no}"),
            delivery: "original_http".into(),
            decision_reason: "direct_play".into(),
            stream: Stream {
                url: format!("/api/v2/stream/{session_id}"),
                protocol: "http_progressive".into(),
                header_refresh: "session".into(),
                container: Some(version.container.clone()),
                mime_type: Some("video/x-matroska".into()),
                ..Stream::default()
            },
            timeline: Timeline {
                source_start_seconds: start,
                player_start_seconds: start,
                can_seek_anywhere: true,
                seek_restoration: "player".into(),
                ..Timeline::default()
            },
            selected_tracks: SelectedTracks {
                audio: audio.map(|i| TrackIdentity {
                    id: format!("a{i}"),
                    index: Some(i),
                }),
                subtitle: subtitle.map(|i| TrackIdentity {
                    id: format!("s{i}"),
                    index: Some(i),
                }),
            },
            // Like the server (`playback_v3.go@6791aac` classifySubtitleIndexV3): the request index counts external
            // subtitles first, then embedded tracks in order; the plan names the embedded track's stream index.
            subtitle: match subtitle.and_then(|i| {
                let externals = version.subtitle_tracks.iter().filter(|t| t.external).count() as i64;
                let embedded: Vec<_> = version.subtitle_tracks.iter().filter(|t| !t.external).collect();
                usize::try_from(i - externals)
                    .ok()
                    .and_then(|o| embedded.get(o))
                    .and_then(|t| t.index)
                    .map(|stream| (i, stream))
            }) {
                Some((i, stream)) => SubtitleDecision {
                    mode: "render".into(),
                    track_id: Some(format!("s{i}")),
                    embedded: Some(EmbeddedSubtitle {
                        stream_index: stream,
                        container_track_id: None,
                    }),
                    ..SubtitleDecision::default()
                },
                None => SubtitleDecision {
                    mode: "off".into(),
                    ..SubtitleDecision::default()
                },
            },
            requested_media_file_id: version.file_id.clone(),
            effective_media_file_id: version.file_id.clone(),
            source: PlaybackSource {
                media_file_id: version.file_id.clone(),
                container: Some(version.container.clone()),
                video_codec: Some(version.codec_video.clone()),
                audio_codec: Some(version.codec_audio.clone()),
                dynamic_range: Some(Self::clip_facts(&version.file_id).0.into()),
                frame_rate: Some(Self::clip_facts(&version.file_id).1),
                duration_seconds: Some(version.duration_seconds as f64),
                width: Some(Self::source_facts(&version.file_id).width),
                height: Some(Self::source_facts(&version.file_id).height),
                bitrate_kbps: Some(Self::source_facts(&version.file_id).kbps),
                ..PlaybackSource::default()
            },
            available_qualities: Self::quality_menu(&version.file_id),
            ..PlaybackPlan::default()
        }
    }

    /// Size and bitrate of the clip a file streams (the real clips': ffprobe of `scripts/gen-test-media.ps1` output).
    fn source_facts(file_id: &str) -> SourceFacts {
        if file_id == "m1-f1" {
            SourceFacts {
                width: 3840,
                height: 2160,
                kbps: 19_173,
            }
        } else if file_id.ends_with("-f2") || file_id.starts_with('m') {
            SourceFacts {
                width: 1920,
                height: 1080,
                kbps: SDR_1080P_CLIP_KBPS,
            }
        } else {
            SourceFacts {
                width: 1920,
                height: 1080,
                kbps: 5_410,
            }
        }
    }

    /// The quality menu as the server builds it (`playback-protocol-v3.md` §10 @749db96a): every rung below the
    /// source's resolution class, and those of its own class that undercut its bitrate. Audiobooks have none.
    fn quality_menu(file_id: &str) -> Vec<AvailableQuality> {
        if file_id.starts_with('b') {
            return Vec::new();
        }
        let src = Self::source_facts(file_id);
        let class = resolution_class(src.width, src.height);
        QUALITY_LADDER
            .iter()
            .filter(|(_, _, h, kbps)| *h < class || (*h == class && *kbps < src.kbps))
            .map(|(label, name, h, kbps)| AvailableQuality {
                label: (*label).into(),
                display_name: Some((*name).into()),
                height: Some(*h),
                bitrate_kbps: Some(*kbps),
                preserves_source: false,
            })
            .collect()
    }

    /// Record or clear the learned limit as the server does (`buffering_quality_v1` requests only) and return the
    /// one that applies to this request.
    fn learn(&self, features: &[String], bw: &BandwidthFields) -> Option<LearnedLimit> {
        if !features.iter().any(|f| f == BUFFERING_QUALITY_FEATURE) {
            return None;
        }
        let mut stored = self.learned_limit.lock().ok()?;
        match bw.learned_limit.as_deref() {
            Some("clear") => {
                *stored = None;
                return None;
            }
            Some("ignore") => return None,
            _ => {}
        }
        if bw.estimate_source.as_deref() == Some("observed_rebuffer")
            && let Some(estimate) = bw.estimate_kbps
        {
            let kbps = bw.observed_kbps.map_or(estimate, |o| o.min(estimate));
            *stored = Some(LearnedLimit {
                kbps,
                observed_at: "2026-11-18T12:00:00.000Z".into(),
                expires_at: "2026-11-19T12:00:00.000Z".into(),
            });
        }
        stored.clone()
    }

    /// Plan the quality the request asks for, like the server's planner in outline: a fixed rung or a resolution
    /// below the source encodes; Auto plays the source unless the cap, an estimate or the learned limit cannot carry
    /// it. Encodes stream the SDR 1080p clip.
    fn apply_quality(
        plan: &mut PlaybackPlan,
        version: &FileVersion,
        quality: &str,
        bw: &BandwidthFields,
        limit: Option<LearnedLimit>,
    ) {
        if plan.available_qualities.is_empty() {
            return;
        }
        let src = Self::source_facts(&version.file_id);
        let class = resolution_class(src.width, src.height);
        let cap = bw.cap_kbps.filter(|k| *k > 0);
        let q = match quality.to_ascii_lowercase().as_str() {
            "original" | "source" | "max" => "auto".to_owned(),
            "4k" | "uhd" => "2160p".to_owned(),
            "fhd" => "1080p".to_owned(),
            "hd" => "720p".to_owned(),
            "sd" => "480p".to_owned(),
            other => other.to_owned(),
        };
        let mut limited_by = None;
        let target: Option<(i64, i64, &str)> =
            if let Some((label, _, h, kbps)) = QUALITY_LADDER.iter().find(|(l, ..)| *l == q) {
                plan.active_quality = Some((*label).into());
                if *h >= class && *kbps >= src.kbps {
                    None
                } else {
                    Some((*h, cap.map_or(*kbps, |c| c.min(*kbps)), "quality_fixed_rung"))
                }
            } else if let Some(h) = ["2160p", "1080p", "720p", "480p"]
                .iter()
                .find(|l| **l == q)
                .and_then(|l| l.trim_end_matches('p').parse::<i64>().ok())
            {
                if h >= class && cap.is_none_or(|c| src.kbps <= c) {
                    None
                } else {
                    let h = h.min(class);
                    Some((
                        h,
                        cap.map_or(class_kbps(h), |c| c.min(class_kbps(h))),
                        "quality_fixed_rung",
                    ))
                }
            } else {
                let mut estimate = bw.estimate_kbps;
                if let Some(l) = &limit
                    && estimate.is_none_or(|e| l.kbps < e)
                {
                    estimate = Some(l.kbps);
                    limited_by = Some(l.clone());
                }
                let budget = estimate.map(|e| e * 8 / 10);
                match (budget, cap) {
                    (Some(b), _) if src.kbps > b => {
                        let h = [2160, 1080, 720, 480]
                            .into_iter()
                            .find(|h| *h <= class && class_kbps(*h) <= b)
                            .unwrap_or(360);
                        let top = QUALITY_LADDER
                            .iter()
                            .find(|(_, _, rh, _)| *rh == h)
                            .map_or(b, |(.., k)| *k);
                        Some((h, b.min(top).max(64), "quality_bandwidth_limit"))
                    }
                    (_, Some(c)) if src.kbps > c => {
                        let h = [2160, 1080, 720, 480]
                            .into_iter()
                            .find(|h| *h <= class && class_kbps(*h) <= c)
                            .unwrap_or(480);
                        Some((h, c.min(class_kbps(h)), "quality_bandwidth_cap"))
                    }
                    _ => None,
                }
            };
        let Some((height, kbps, reason)) = target else {
            return;
        };
        if plan.active_quality.is_none() {
            plan.active_quality = QUALITY_LADDER
                .iter()
                .find(|(_, _, h, k)| *h == height && *k == kbps)
                .map(|(l, ..)| (*l).into());
        }
        let width = (src.width * height / src.height.max(1) + 1) & !1;
        plan.delivery = "server_transcode_hls".into();
        plan.decision_reason = reason.into();
        plan.bandwidth_limit = limited_by.map(|l| BandwidthLimit {
            kbps: l.kbps,
            source: "observed_rebuffer".into(),
            expires_at: l.expires_at,
        });
        let hdr = plan.source.dynamic_range.as_deref().is_some_and(|r| r != "sdr");
        plan.effective_recipe = Some(EffectiveRecipe {
            video_codec: Some("h264".into()),
            audio_codec: Some("aac".into()),
            frame_rate: Some(25.0),
            dynamic_range: Some("sdr".into()),
            audio_channels: Some(2),
            bitrate_kbps: Some(kbps),
            width: Some(width),
            height: Some(height),
        });
        let t = |name: &str| Transformation {
            name: name.into(),
            executor: "server".into(),
            recipe_version: "1".into(),
            validated_claims: Vec::new(),
        };
        plan.transformations = vec![t("video_to_h264"), t("audio_to_aac")];
        if hdr {
            plan.transformations.push(t("hdr_to_sdr_tonemap"));
        }
    }

    fn check_installation(installation_id: &str) -> Result<()> {
        if installation_id == MOCK_INSTALLATION_ID {
            Ok(())
        } else {
            Err(problem(409, "installation_changed"))
        }
    }

    /// Live session or the protocol error for it (404 unknown, 410 ended).
    fn live_session(&self, session_id: &str) -> Result<MockSession> {
        self.with_playback(|p| match p.sessions.get(session_id) {
            None => Err(problem(404, "not_found")),
            Some(s) if s.stop_id.is_some() => Err(problem(410, "playback_session_ended")),
            Some(s) => Ok(s.clone()),
        })
    }

    fn with_state<T>(&self, f: impl FnOnce(&mut State) -> T) -> T {
        match self.state.lock() {
            Ok(mut s) => f(&mut s),
            Err(poisoned) => f(&mut poisoned.into_inner()),
        }
    }

    pub fn set_access_lifetime(&self, secs: i64) {
        self.with_state(|s| s.access_lifetime = secs);
    }
    /// Every issued access token becomes invalid (as after expiry).
    /// Playback starts and replans take this long from now on (a slow server).
    pub fn set_playback_delay(&self, delay: Duration) {
        self.with_state(|s| s.playback_delay = delay);
    }
    pub fn expire_access_tokens(&self) {
        self.with_state(|s| s.live_access.clear());
    }
    /// Every login session is revoked: refresh answers 401.
    pub fn revoke_all_sessions(&self) {
        self.with_state(|s| {
            s.live_access.clear();
            s.live_refresh.clear();
        });
    }
    pub fn fail_refresh_with_503(&self, on: bool) {
        self.with_state(|s| s.refresh_503 = on);
    }
    pub fn refresh_calls(&self) -> u32 {
        self.with_state(|s| s.refresh_calls)
    }
    pub fn unauthorized_responses(&self) -> u32 {
        self.with_state(|s| s.unauthorized)
    }
    pub fn live_sessions(&self) -> usize {
        self.with_state(|s| s.live_refresh.len())
    }
    pub fn is_live_refresh(&self, token: &str) -> bool {
        self.with_state(|s| s.live_refresh.contains_key(token))
    }

    fn issue(&self, user_id: &str) -> (Secret, Secret, i64) {
        self.with_state(|s| {
            s.counter += 1;
            let access = format!("mock-access-{}", s.counter);
            let refresh = format!("mock-refresh-{}", s.counter);
            s.live_access.insert(access.clone());
            s.live_refresh.insert(refresh.clone(), user_id.to_owned());
            (Secret::new(access), Secret::new(refresh), s.access_lifetime)
        })
    }

    fn check(&self, auth: &Auth) -> Result<()> {
        self.with_state(|s| {
            if s.live_access.contains(auth.access.expose()) {
                Ok(())
            } else {
                s.unauthorized += 1;
                Err(problem(401, "invalid_token"))
            }
        })
    }

    /// Profile gate: a PIN profile needs a valid profile token.
    /// Invalidate every issued profile token (PIN changed / token expired).
    pub fn revoke_profile_tokens(&self) {
        self.with_state(|s| s.profile_tokens.clear());
    }

    fn check_profile(&self, auth: &Auth) -> Result<Option<String>> {
        let Some(p) = &auth.profile else { return Ok(None) };
        if !self.profiles.iter().any(|x| x.id == p.id) {
            return Err(problem(404, "not_found"));
        }
        if self.pins.contains_key(&p.id) {
            let ok = p
                .token
                .as_ref()
                .is_some_and(|t| self.with_state(|s| s.profile_tokens.get(t.expose()) == Some(&p.id)));
            if !ok {
                return Err(problem(403, "profile_verification_required"));
            }
        }
        Ok(Some(p.id.clone()))
    }
}

/// Synthetic catalog: a dozen movies in library 1, one series (one season, three episodes) in library 2.
mod demo {
    use super::*;

    pub fn art(kind: &str, id: &str) -> Option<String> {
        Some(format!("/api/v2/artwork/{kind}-{id}?exp=4102444800&sig=mock"))
    }

    fn rollup(position: Option<f64>, duration: f64, played: bool) -> WatchRollup {
        WatchRollup {
            played,
            position_seconds: position,
            duration_seconds: Some(duration),
            is_in_progress: Some(position.is_some()),
            ..WatchRollup::default()
        }
    }

    pub struct Movie {
        pub id: &'static str,
        pub title: &'static str,
        pub year: i64,
        pub minutes: i64,
        pub overview: &'static str,
        pub genres: &'static [&'static str],
        pub position: Option<f64>,
        pub played: bool,
    }

    pub const MOVIES: &[Movie] = &[
        Movie {
            id: "m1",
            title: "Northern Lights",
            year: 2023,
            minutes: 118,
            overview: "A night-shift radio host follows a signal across the tundra, and finds that the voice on the other end has been answering calls from a station that closed thirty years ago.",
            genres: &["Drama", "Mystery"],
            position: Some(1520.0),
            played: false,
        },
        Movie {
            id: "m2",
            title: "Harbor Nights",
            year: 2021,
            minutes: 104,
            overview: "Two dock workers stumble on a smuggling ring.",
            genres: &["Thriller"],
            position: None,
            played: true,
        },
        Movie {
            id: "m3",
            title: "Glass Garden",
            year: 2024,
            minutes: 97,
            overview: "A botanist restores a ruined greenhouse and the town around it.",
            genres: &["Comedy", "Drama"],
            position: None,
            played: false,
        },
        Movie {
            id: "m4",
            title: "Paper Satellites",
            year: 2025,
            minutes: 109,
            overview: "A retired engineer and her grandson chase a signal only amateurs can hear.",
            genres: &["Adventure", "Drama"],
            position: Some(2710.0),
            played: false,
        },
        Movie {
            id: "m5",
            title: "The Tide Clock",
            year: 2022,
            minutes: 126,
            overview: "An island keeps its own time until a stranger winds it forward.",
            genres: &["Mystery", "Fantasy"],
            position: None,
            played: false,
        },
        Movie {
            id: "m6",
            title: "Ember Season",
            year: 2024,
            minutes: 113,
            overview: "A fire lookout spends one last summer above the treeline.",
            genres: &["Drama"],
            position: None,
            played: false,
        },
        Movie {
            id: "m7",
            title: "Low Orbit",
            year: 2025,
            minutes: 131,
            overview: "Three salvagers wake to find their station is no longer alone.",
            genres: &["Science Fiction", "Thriller"],
            position: None,
            played: false,
        },
        Movie {
            id: "m8",
            title: "Winter Static",
            year: 2020,
            minutes: 101,
            overview: "A snowed-in town picks up tomorrow's radio broadcasts.",
            genres: &["Mystery"],
            position: None,
            played: false,
        },
        Movie {
            id: "m9",
            title: "A Map of Rain",
            year: 2023,
            minutes: 98,
            overview: "A cartographer draws a valley that has not existed for years.",
            genres: &["Drama", "Romance"],
            position: None,
            played: false,
        },
        Movie {
            id: "m10",
            title: "Velvet Hour",
            year: 2021,
            minutes: 95,
            overview: "One night, one jazz bar, and a trumpet that everyone wants back.",
            genres: &["Comedy", "Music"],
            position: None,
            played: false,
        },
        Movie {
            id: "m11",
            title: "The Last Ferry",
            year: 2024,
            minutes: 117,
            overview: "Nine passengers miss the same boat for nine different reasons.",
            genres: &["Comedy", "Drama"],
            position: Some(4020.0),
            played: false,
        },
        Movie {
            id: "m12",
            title: "Copper Sky",
            year: 2022,
            minutes: 122,
            overview: "A desert courier carries a letter across a planet of storms.",
            genres: &["Adventure", "Science Fiction"],
            position: None,
            played: false,
        },
    ];

    pub fn movie_card(m: &Movie) -> CatalogItem {
        CatalogItem {
            content_id: m.id.into(),
            title: m.title.into(),
            kind: "movie".into(),
            year: Some(m.year),
            overview: Some(m.overview.into()),
            runtime: Some(m.minutes),
            duration_seconds: Some((m.minutes * 60) as f64),
            genres: m.genres.iter().map(|g| (*g).to_owned()).collect(),
            poster_url: art("poster", m.id),
            backdrop_url: art("backdrop", m.id),
            position_seconds: m.position,
            user_state: Some(CatalogItemUserState {
                played: m.played,
                ..CatalogItemUserState::default()
            }),
            overlay_summary: Some(CatalogItemOverlay {
                resolution: Some("4K".into()),
                hdr: Some("HDR10".into()),
                audio: Some("EAC3".into()),
                audio_channels: Some("5.1".into()),
                ..CatalogItemOverlay::default()
            }),
            ..CatalogItem::default()
        }
    }

    /// One unread "new episode" of the mock series and one read request answer.
    pub fn inbox() -> Vec<NotificationItem> {
        let series = series_card();
        vec![
            NotificationItem {
                id: "n-2".into(),
                kind: "episode.available".into(),
                created_at: "2026-01-02T03:04:05.000Z".into(),
                series_id: Some(series.content_id),
                series_title: Some(series.title),
                episode_id: Some("s1-1-3".into()),
                episode_title: Some("The Third One".into()),
                season_number: Some(1),
                episode_number: Some(3),
                ..NotificationItem::default()
            },
            NotificationItem {
                id: "n-1".into(),
                kind: "request.approved".into(),
                created_at: "2026-01-01T03:04:05.000Z".into(),
                read_at: Some("2026-01-01T04:00:00.000Z".into()),
                reason_flags: serde_json::json!({ "title": "Night Train", "media_type": "movie" }),
                ..NotificationItem::default()
            },
        ]
    }

    /// A film the mock server does not have; `requested` once the mock holds a request.
    pub fn request_result(requested: bool) -> RequestMediaResult {
        RequestMediaResult {
            tmdb_id: 949,
            media_type: "movie".into(),
            title: "Night Train".into(),
            year: Some(1995),
            availability: "missing".into(),
            request: RequestMediaState {
                requestable: !requested,
                requested_by_viewer: requested,
                reason: requested.then(|| "already_requested".into()),
                request_id: requested.then(|| "r-949".into()),
                state: requested.then(|| "pending".into()),
            },
            ..RequestMediaResult::default()
        }
    }

    pub fn series_card() -> CatalogItem {
        CatalogItem {
            content_id: "s1".into(),
            title: "The Long Field".into(),
            kind: "series".into(),
            year: Some(2022),
            overview: Some("A farming family weathers one strange year.".into()),
            genres: vec!["Drama".into()],
            poster_url: art("poster", "s1"),
            backdrop_url: art("backdrop", "s1"),
            play_content_id: Some("e2".into()),
            ..CatalogItem::default()
        }
    }

    /// A mock audiobook: (id, title, author, narrator, series index, year, parts, listened seconds).
    type Book = (
        &'static str,
        &'static str,
        &'static str,
        &'static str,
        Option<i64>,
        i64,
        i64,
        f64,
    );

    const BOOKS: [Book; 3] = [
        (
            "b1",
            "The Quiet Orchard",
            "Ada Fenwick",
            "Tom Ellery",
            Some(1),
            2022,
            3,
            0.0,
        ),
        (
            "b2",
            "Winter Grafts",
            "Ada Fenwick",
            "Tom Ellery",
            Some(2),
            2023,
            4,
            95.0,
        ),
        ("b3", "The Salt Road", "Noor Calder", "Ines Vale", None, 2021, 2, 0.0),
    ];

    fn book_card(b: &Book) -> CatalogItem {
        let (id, title, author, _, _, year, parts, listened) = *b;
        CatalogItem {
            content_id: id.into(),
            title: title.into(),
            kind: "audiobook".into(),
            year: Some(year),
            runtime: Some(parts),
            duration_seconds: Some((parts * 60) as f64),
            position_seconds: (listened > 0.0).then_some(listened),
            authors: vec![author.into()],
            genres: vec!["Fiction".into()],
            poster_url: art("poster", id),
            ..CatalogItem::default()
        }
    }

    fn related_book(b: &Book) -> AudiobookRelatedItem {
        let (id, title, _, _, index, year, parts, listened) = *b;
        AudiobookRelatedItem {
            content_id: id.into(),
            title: title.into(),
            poster_url: art("poster", id),
            duration_seconds: Some(parts * 60),
            progress_ratio: (listened > 0.0).then(|| listened / (parts * 60) as f64),
            series_index: index,
            year: Some(year),
            ..AudiobookRelatedItem::default()
        }
    }

    /// (library id, card) for every top-level item.
    pub fn cards() -> Vec<(&'static str, CatalogItem)> {
        let mut v: Vec<_> = MOVIES.iter().map(|m| ("1", movie_card(m))).collect();
        v.push(("2", series_card()));
        v.extend(BOOKS.iter().map(|b| ("3", book_card(b))));
        // The reader's books (an EPUB, a PDF and a manga series), as `detail` describes them.
        v.extend([("k1", "ebook"), ("k2", "ebook"), ("g1", "manga")].map(|(id, kind)| {
            let d = detail(id).unwrap_or_default();
            (
                "4",
                CatalogItem {
                    content_id: id.into(),
                    title: d.title,
                    kind: kind.into(),
                    year: d.year,
                    poster_url: d.poster_url,
                    ..CatalogItem::default()
                },
            )
        }));
        v
    }

    pub fn episodes() -> Vec<Episode> {
        (1..=3)
            .map(|n| Episode {
                content_id: format!("e{n}"),
                title: ["Thaw", "Seed", "Flood"][usize::try_from(n - 1).unwrap_or_default()].into(),
                season_number: 1,
                episode_number: n,
                runtime: 48,
                overview: Some(format!("Episode {n} of the first season.")),
                still_url: art("still", &format!("e{n}")),
                user_data: Some(rollup(if n == 2 { Some(600.0) } else { None }, 2880.0, n == 1)),
                ..Episode::default()
            })
            .collect()
    }

    fn audio(lang: &str, codec: &str, channels: i64, default: bool) -> AudioTrack {
        AudioTrack {
            codec: Some(codec.into()),
            channels: Some(channels),
            language: Some(lang.into()),
            default,
            ..AudioTrack::default()
        }
    }

    fn subtitle(index: i64, lang: &str, forced: bool, default: bool) -> SubtitleTrack {
        SubtitleTrack {
            index: Some(index),
            codec: Some("subrip".into()),
            language: Some(lang.into()),
            forced,
            default,
            ..SubtitleTrack::default()
        }
    }

    pub fn versions(id: &str, seconds: i64) -> Vec<FileVersion> {
        let base = FileVersion {
            file_id: format!("{id}-f1"),
            container: "mkv".into(),
            codec_video: "hevc".into(),
            codec_audio: "eac3".into(),
            resolution: "2160p".into(),
            hdr: true,
            duration_seconds: seconds,
            audio_tracks: vec![audio("eng", "eac3", 6, true), audio("deu", "ac3", 6, false)],
            subtitle_tracks: vec![subtitle(2, "eng", false, false), subtitle(3, "deu", true, false)],
            // Placed inside the 10 s test clips the mock streams, so chapters, skip-intro and the credits countdown
            // can be exercised with real playback.
            chapters: [(0.0, 3.0, "Opening"), (3.0, 6.0, "Middle"), (6.0, 10.0, "Finale")]
                .iter()
                .enumerate()
                .map(|(i, (s, e, t))| Chapter {
                    index: i as i64,
                    title: (*t).into(),
                    start_seconds: *s,
                    end_seconds: *e,
                    source: "embedded".into(),
                })
                .collect(),
            marker_segments: vec![
                MarkerOccurrence {
                    kind: "intro".into(),
                    start_seconds: 0.5,
                    end_seconds: 3.0,
                },
                MarkerOccurrence {
                    kind: "credits".into(),
                    start_seconds: 8.0,
                    end_seconds: 10.0,
                },
            ],
            trickplay_available: id == "m1",
            ..FileVersion::default()
        };
        if id == "m1" {
            let hd = FileVersion {
                file_id: format!("{id}-f2"),
                codec_video: "h264".into(),
                resolution: "1080p".into(),
                hdr: false,
                ..base.clone()
            };
            vec![base, hd]
        } else {
            vec![base]
        }
    }

    pub fn detail(id: &str) -> Option<CatalogItemDetail> {
        // Books for the reader (R10): an EPUB, a PDF, and a manga series whose chapters are CBZ ebooks.
        let book_file = |item: &str, container: &str, size: i64| FileVersion {
            file_id: format!("{item}-f1"),
            container: container.into(),
            file_size: size,
            ..FileVersion::default()
        };
        let author = |name: &str| AudiobookPerson {
            name: name.into(),
            ..AudiobookPerson::default()
        };
        match id {
            "k1" | "k2" => {
                let epub = id == "k1";
                return Some(CatalogItemDetail {
                    content_id: id.into(),
                    title: if epub {
                        "Letters from the Orchard"
                    } else {
                        "Field Notes"
                    }
                    .into(),
                    kind: "ebook".into(),
                    overview: Some("Short enough to read while the kettle boils.".into()),
                    year: Some(2021),
                    poster_url: art("poster", id),
                    ebook: Some(EbookDetail {
                        authors: vec![author("Ada Fenwick")],
                        publisher: Some("Orchard Press".into()),
                    }),
                    versions: vec![book_file(id, if epub { "epub" } else { "pdf" }, 25_000)],
                    ..CatalogItemDetail::default()
                });
            }
            "g1" => {
                let chapter = |n: u8| MangaChapter {
                    content_id: format!("g1c{n}"),
                    title: format!("Chapter {n}"),
                    chapter_index: Some(f64::from(n)),
                    volume: Some("v01".into()),
                    ..MangaChapter::default()
                };
                return Some(CatalogItemDetail {
                    content_id: "g1".into(),
                    title: "Lantern Street".into(),
                    kind: "manga".into(),
                    overview: Some("A night market, one lantern at a time.".into()),
                    year: Some(2020),
                    poster_url: art("poster", "g1"),
                    manga: Some(MangaDetail {
                        chapters: vec![chapter(1), chapter(2)],
                    }),
                    ..CatalogItemDetail::default()
                });
            }
            "g1c1" | "g1c2" => {
                return Some(CatalogItemDetail {
                    content_id: id.into(),
                    title: format!("Chapter {}", &id[3..]),
                    kind: "ebook".into(),
                    series_id: Some("g1".into()),
                    series_title: Some("Lantern Street".into()),
                    versions: vec![book_file(id, "cbz", 28_000)],
                    ..CatalogItemDetail::default()
                });
            }
            _ => {}
        }
        if let Some(b) = BOOKS.iter().find(|b| b.0 == id) {
            // Audiobooks in one-minute parts, one chapter each (as many books on real servers are split).
            let (id, title, writer, narrator, index, year, parts, listened) = *b;
            let part = |n: i64| FileVersion {
                file_id: format!("{id}-f{n}"),
                container: "mp4".into(),
                codec_audio: "aac".into(),
                duration_seconds: 60,
                chapters: vec![Chapter {
                    index: 0,
                    title: format!("Chapter {n}"),
                    start_seconds: 0.0,
                    end_seconds: 60.0,
                    source: "embedded".into(),
                }],
                ..FileVersion::default()
            };
            let others = |keep: &dyn Fn(&Book) -> bool| {
                BOOKS
                    .iter()
                    .filter(|x| x.0 != id && keep(x))
                    .map(related_book)
                    .collect::<Vec<_>>()
            };
            return Some(CatalogItemDetail {
                content_id: id.into(),
                title: title.into(),
                kind: "audiobook".into(),
                overview: Some(match id {
                    "b1" => "A keeper of old apple trees writes letters to the next one.".into(),
                    "b2" => "The orchard's second winter, and the grafts that have to survive it.".into(),
                    _ => "Two cousins walk the old salt road to the sea and argue the whole way.".into(),
                }),
                year: Some(year),
                genres: vec!["Fiction".into(), "Literary".into()],
                poster_url: art("poster", id),
                audiobook: Some(AudiobookDetail {
                    authors: vec![author(writer)],
                    narrators: vec![author(narrator)],
                    total_duration_seconds: Some(parts * 60),
                    publisher: Some("Fenwick & Vale".into()),
                    series: index.map(|_| AudiobookSeries {
                        name: Some("Orchard Letters".into()),
                        entries: BOOKS.iter().filter(|x| x.4.is_some()).map(related_book).collect(),
                    }),
                    related: AudiobookRelated {
                        also_by_author: others(&|x| x.2 == writer),
                        similar: others(&|x| x.2 != writer),
                    },
                    other_narrations: Vec::new(),
                }),
                versions: (1..=parts).map(part).collect(),
                user_data: (listened > 0.0).then(|| WatchRollup {
                    position_seconds: Some(listened),
                    duration_seconds: Some((parts * 60) as f64),
                    ..WatchRollup::default()
                }),
                ..CatalogItemDetail::default()
            });
        }
        if let Some(m) = MOVIES.iter().find(|m| m.id == id) {
            let c = movie_card(m);
            return Some(CatalogItemDetail {
                content_id: c.content_id,
                title: c.title,
                kind: c.kind,
                overview: c.overview,
                year: c.year,
                runtime: c.runtime,
                genres: c.genres,
                crew: vec![
                    CrewCredit {
                        name: "Mira Holt".into(),
                        job: "Director".into(),
                        person_id: Some("p2".into()),
                        ..CrewCredit::default()
                    },
                    CrewCredit {
                        name: "Jon Vale".into(),
                        job: "Screenplay".into(),
                        ..CrewCredit::default()
                    },
                ],
                videos: vec![ItemVideo {
                    kind: "trailer".into(),
                    name: Some("Official Trailer".into()),
                    site: "YouTube".into(),
                    site_key: "mock-trailer".into(),
                    is_official: true,
                    language: Some("en".into()),
                }],
                overlay_summary: Some(CatalogItemOverlay {
                    resolution: Some("4K".into()),
                    hdr: Some("HDR10".into()),
                    audio: Some("EAC3".into()),
                    audio_channels: Some("5.1".into()),
                    ..CatalogItemOverlay::default()
                }),
                tagline: Some("Every road ends somewhere.".into()),
                // A (silent) theme tune for the title page's theme music.
                themes: Some(ThemeSongSet {
                    owner_id: m.id.into(),
                    items: vec![ThemeSong { id: "theme-1".into() }],
                }),
                content_rating: Some("PG-13".into()),
                ratings: vec![CatalogRating {
                    source: "tmdb".into(),
                    name: "TMDB".into(),
                    display: "7.4".into(),
                    score: 74.0,
                }],
                cast: vec![
                    CastCredit {
                        name: "Ada Brook".into(),
                        character: "Lead".into(),
                        person_id: Some("p1".into()),
                        ..CastCredit::default()
                    },
                    CastCredit {
                        name: "Tom Reyes".into(),
                        character: "Friend".into(),
                        order: 1,
                        ..CastCredit::default()
                    },
                ],
                poster_url: c.poster_url,
                backdrop_url: c.backdrop_url,
                user_data: Some(rollup(m.position, (m.minutes * 60) as f64, m.played)),
                versions: versions(id, m.minutes * 60),
                ..CatalogItemDetail::default()
            });
        }
        if id == "s1" {
            let c = series_card();
            return Some(CatalogItemDetail {
                content_id: c.content_id,
                title: c.title,
                kind: c.kind,
                overview: c.overview,
                year: c.year,
                genres: c.genres,
                poster_url: c.poster_url,
                backdrop_url: c.backdrop_url,
                season_count: Some(1),
                episode_count: Some(3),
                play_content_id: Some("e2".into()),
                play_season_number: Some(1),
                ..CatalogItemDetail::default()
            });
        }
        let e = episodes().into_iter().find(|e| e.content_id == id)?;
        Some(CatalogItemDetail {
            content_id: e.content_id,
            title: e.title,
            kind: "episode".into(),
            overview: e.overview,
            runtime: Some(e.runtime),
            series_id: Some("s1".into()),
            series_title: Some("The Long Field".into()),
            season_number: Some(1),
            episode_number: Some(e.episode_number),
            backdrop_url: e.still_url,
            user_data: e.user_data,
            versions: versions(id, e.runtime * 60),
            ..CatalogItemDetail::default()
        })
    }

    /// Columns and rows of the demo preview sheet, and a thumbnail's size: small, as `encode_rgb` takes 64 KB at most.
    pub const SHEET_GRID: (u32, u32) = (5, 2);
    pub const SHEET_TILE: (u32, u32) = (60, 34);

    /// One sheet of seek-bar previews: every thumbnail has its own shade, brighter towards the end of the film.
    pub fn sheet() -> Vec<u8> {
        let ((columns, rows), (w, h)) = (SHEET_GRID, SHEET_TILE);
        let mut raw = Vec::new();
        for y in 0..rows * h {
            raw.push(0); // filter: none
            for x in 0..columns * w {
                let n = (y / h * columns + x / w) as u8;
                raw.extend_from_slice(&[25 * n, 60, 250 - 25 * n]);
            }
        }
        super::png::encode_rgb(columns * w, rows * h, &raw)
    }

    /// Placeholder poster: a 2×3 PNG (scaled up by the UI) whose colour depends on the key, with a lighter top row.
    pub fn png(key: &str) -> Vec<u8> {
        let h = key
            .bytes()
            .fold(0u32, |a, b| a.wrapping_mul(31).wrapping_add(u32::from(b)));
        let [r, g, b, _] = h.to_le_bytes().map(|c| 40 + c / 3);
        let lighter = [r.saturating_add(30), g.saturating_add(30), b.saturating_add(30)];
        let base = [r, g, b];
        let mut raw = Vec::new();
        for row in 0..3 {
            raw.push(0); // filter: none
            for _ in 0..2 {
                raw.extend_from_slice(if row == 0 { &lighter } else { &base });
            }
        }
        super::png::encode_rgb(2, 3, &raw)
    }
}

impl MockSiloApi {
    fn visible_cards(&self, auth: &Auth) -> Result<Vec<(&'static str, CatalogItem)>> {
        let profile = self
            .check_profile(auth)?
            .ok_or_else(|| problem(400, "profile_required"))?;
        let allowed = self.restrictions.get(&profile);
        Ok(demo::cards()
            .into_iter()
            .filter(|(lib, _)| allowed.is_none_or(|ids| ids.iter().any(|i| i == lib)))
            .collect())
    }
}

#[async_trait]
impl SiloApi for MockSiloApi {
    async fn system_info(&self, _origin: &str) -> Result<SystemInfo> {
        Ok(self.info.clone())
    }

    async fn server_identity(&self, _origin: &str) -> Result<ServerIdentity> {
        Ok(ServerIdentity {
            server_id: self.server_id.clone(),
        })
    }

    async fn login(&self, _origin: &str, username: &str, password: &Secret) -> Result<TokenPair> {
        let Some((_, _, user)) = self
            .users
            .iter()
            .find(|(u, p, _)| u == username && p == password.expose())
        else {
            return Err(ApiError::InvalidCredentials);
        };
        let (access_token, refresh_token, expires_in) = self.issue(&user.id);
        Ok(TokenPair {
            access_token,
            refresh_token,
            expires_in,
            user: user.clone(),
        })
    }

    async fn refresh(&self, _origin: &str, refresh_token: &Secret) -> Result<RefreshedTokens> {
        // Widen the race window so single-flight tests are meaningful.
        tokio::time::sleep(Duration::from_millis(20)).await;
        let user = self.with_state(|s| {
            s.refresh_calls += 1;
            if s.refresh_503 {
                return Err(match problem(503, "dependency_unavailable") {
                    ApiError::Http { status, problem, .. } => ApiError::Http {
                        status,
                        problem,
                        retry_after: Some(5),
                    },
                    other => other,
                });
            }
            s.live_refresh
                .remove(refresh_token.expose())
                .ok_or_else(|| problem(401, "session_expired"))
        })?;
        let (access_token, refresh_token, expires_in) = self.issue(&user);
        Ok(RefreshedTokens {
            access_token,
            refresh_token,
            expires_in,
        })
    }

    async fn logout(&self, _origin: &str, auth: &Auth) -> Result<()> {
        self.check(auth)?;
        self.with_state(|s| {
            let access = auth.access.expose();
            s.live_access.remove(access);
            // Only the caller's session, as on the server.
            s.live_refresh.remove(&access.replace("access", "refresh"));
        });
        Ok(())
    }

    async fn current_user(&self, _origin: &str, auth: &Auth) -> Result<Account> {
        self.check(auth)?;
        self.check_profile(auth)?;
        self.users
            .first()
            .map(|(_, _, a)| a.clone())
            .ok_or_else(|| problem(404, "not_found"))
    }

    async fn list_profiles(&self, _origin: &str, auth: &Auth) -> Result<ProfileCollection> {
        self.check(auth)?;
        // Upstream validates a supplied profile token on every authenticated route.
        self.check_profile(auth)?;
        Ok(ProfileCollection {
            items: self.profiles.clone(),
        })
    }

    async fn verify_profile_pin(
        &self,
        _origin: &str,
        auth: &Auth,
        profile_id: &str,
        pin: &Secret,
    ) -> Result<ProfileVerification> {
        self.check(auth)?;
        self.check_profile(auth)?;
        let Some(expected) = self.pins.get(profile_id) else {
            return Err(problem(404, "not_found"));
        };
        if expected != pin.expose() {
            return Ok(ProfileVerification {
                valid: false,
                profile_token: None,
                expires_at: None,
            });
        }
        let token = self.with_state(|s| {
            s.counter += 1;
            let t = format!("pvt_mock{}", s.counter);
            s.profile_tokens.insert(t.clone(), profile_id.to_owned());
            t
        });
        Ok(ProfileVerification {
            valid: true,
            profile_token: Some(Secret::new(token)),
            expires_at: None,
        })
    }

    async fn list_user_libraries(&self, _origin: &str, auth: &Auth) -> Result<Vec<UserLibrary>> {
        self.check(auth)?;
        let profile = self.check_profile(auth)?;
        let allowed = profile.and_then(|p| self.restrictions.get(&p));
        Ok(self
            .libraries
            .iter()
            .filter(|l| allowed.is_none_or(|ids| ids.contains(&l.id)))
            .cloned()
            .collect())
    }

    async fn home_sections(&self, _origin: &str, auth: &Auth) -> Result<SectionCollection> {
        self.check(auth)?;
        let cards: Vec<CatalogItem> = self.visible_cards(auth)?.into_iter().map(|(_, c)| c).collect();
        let dismissed = self
            .state
            .lock()
            .map_err(|_| ApiError::Internal("mock state".into()))?
            .dismissed
            .clone();
        let continuing: Vec<CatalogItem> = cards
            .iter()
            .filter(|c| c.position_seconds.is_some() && !dismissed.contains(&c.content_id))
            .cloned()
            .map(|mut c| {
                c.item_source = Some("in_progress".into());
                c.progress_updated_at = Some("2026-11-01T20:00:00Z".into());
                c
            })
            .collect();
        let section = |id: &str, title: &str, kind: &str, featured: bool, items: Vec<CatalogItem>| Section {
            id: id.into(),
            title: title.into(),
            section_type: kind.into(),
            featured,
            total_count: i64::try_from(items.len()).unwrap_or_default(),
            items,
            has_more: Some(false),
        };
        let mut sections = vec![
            section(
                "featured",
                "Featured",
                "featured",
                true,
                cards.iter().take(1).cloned().collect(),
            ),
            section("continue", "Continue watching", "continue_watching", false, continuing),
            section("recent", "Recently added", "recently_added", false, cards),
        ];
        // The profile's overrides: hidden and removed rows go, saved positions order the rest.
        let rows = self.home_row_list()?;
        sections.retain(|s| rows.iter().any(|r| r.id == s.id && !r.hidden));
        sections.sort_by_key(|s| rows.iter().position(|r| r.id == s.id));
        Ok(SectionCollection { sections })
    }

    async fn catalog_browse(
        &self,
        _origin: &str,
        auth: &Auth,
        query: &CatalogQuery,
    ) -> Result<CatalogBrowseCollection> {
        self.check(auth)?;
        let needle = query.q.as_deref().map(str::to_lowercase);
        let mut items: Vec<CatalogItem> = self
            .visible_cards(auth)?
            .into_iter()
            .filter(|(lib, _)| query.library_id.as_deref().is_none_or(|l| l == *lib))
            .filter(|(_, c)| needle.as_deref().is_none_or(|n| c.title.to_lowercase().contains(n)))
            .filter(|(_, c)| query.kind.as_deref().is_none_or(|k| c.kind == k))
            .map(|(_, c)| c)
            .collect();
        // The mock's one personal collection holds every title; any other collection does not exist.
        if query.source.as_deref() == Some("user_collection") && query.collection_id.as_deref() != Some(MOCK_COLLECTION)
        {
            return Err(problem(404, "not_found"));
        }
        // Personal lists (`source=favorites|watchlist|history`): the profile's flags pick the items.
        if let Some(source @ ("favorites" | "watchlist" | "history")) = query.source.as_deref() {
            let st = self.state.lock().map_err(|_| ApiError::Internal("mock state".into()))?;
            items.retain(|c| {
                st.flags.get(&c.content_id).is_some_and(|f| match source {
                    "favorites" => f.is_favorite,
                    "watchlist" => f.in_watchlist,
                    _ => f.played,
                })
            });
        }
        match query.sort.as_deref() {
            Some("-release_date") => items.sort_by_key(|c| std::cmp::Reverse(c.year)),
            _ => items.sort_by(|a, b| a.title.cmp(&b.title)),
        }
        // Cursor = offset as a string (opaque to the client).
        let start = query
            .cursor
            .as_deref()
            .and_then(|c| c.parse::<usize>().ok())
            .unwrap_or(0);
        let limit = query
            .limit
            .and_then(|l| usize::try_from(l).ok())
            .filter(|l| *l > 0)
            .unwrap_or(60);
        let total = i64::try_from(items.len()).unwrap_or_default();
        let end = (start + limit).min(items.len());
        let page: Vec<CatalogItem> = items.get(start..end).map(<[CatalogItem]>::to_vec).unwrap_or_default();
        Ok(CatalogBrowseCollection {
            items: page,
            page: Some(PageInfo {
                has_more: end < items.len(),
                next_cursor: (end < items.len()).then(|| end.to_string()),
            }),
            total,
            total_exact: true,
        })
    }

    async fn catalog_item(&self, _origin: &str, auth: &Auth, id: &str) -> Result<CatalogItemDetail> {
        self.check(auth)?;
        self.check_profile(auth)?;
        let mut detail = demo::detail(id).ok_or_else(|| problem(404, "not_found"))?;
        let st = self.state.lock().map_err(|_| ApiError::Internal("mock state".into()))?;
        if let Some(flags) = st.flags.get(id) {
            detail.user_state = Some(flags.clone());
        }
        detail.user_rating = st.ratings.get(id).copied();
        Ok(detail)
    }

    async fn series_seasons(&self, _origin: &str, auth: &Auth, series_id: &str) -> Result<SeasonCollection> {
        self.check(auth)?;
        self.check_profile(auth)?;
        if series_id != "s1" {
            return Err(problem(404, "not_found"));
        }
        Ok(SeasonCollection {
            items: vec![Season {
                content_id: "s1-1".into(),
                title: "Season 1".into(),
                season_number: 1,
                episode_count: 3,
                poster_url: demo::art("poster", "s1"),
                play_content_id: Some("e2".into()),
                ..Season::default()
            }],
            page: None,
        })
    }

    async fn season_episodes(
        &self,
        _origin: &str,
        auth: &Auth,
        series_id: &str,
        season: i64,
    ) -> Result<EpisodeCollection> {
        self.check(auth)?;
        self.check_profile(auth)?;
        if series_id != "s1" || season != 1 {
            return Err(problem(404, "not_found"));
        }
        Ok(EpisodeCollection {
            items: demo::episodes(),
            page: None,
        })
    }

    async fn watch_state(&self, _origin: &str, auth: &Auth, id: &str) -> Result<WatchDetail> {
        self.check(auth)?;
        self.check_profile(auth)?;
        let d = demo::detail(id)
            .filter(|d| !d.versions.is_empty())
            .ok_or_else(|| problem(404, "not_found"))?;
        Ok(WatchDetail {
            content_id: d.content_id,
            title: d.title,
            kind: d.kind,
            series_id: d.series_id,
            series_title: d.series_title,
            backdrop_url: d.backdrop_url,
            season_number: d.season_number,
            episode_number: d.episode_number,
            versions: d.versions,
            user_data: d.user_data,
            effective_subtitle_language: None,
            effective_subtitle_mode: Some("auto".into()),
            ..WatchDetail::default()
        })
    }

    async fn fetch_image(&self, url: &str) -> Result<ImageData> {
        let key = url
            .split("/api/v2/artwork/")
            .nth(1)
            .and_then(|rest| rest.split('?').next())
            .ok_or_else(|| problem(404, "not_found"))?;
        // `GRANARY_MOCK_ART`: a directory with `<key>.png` files (scripts/gen-mock-art.py), for the website's screenshots.
        // The key is joined only when it is a plain name, so it cannot leave the directory.
        let drawn = std::env::var_os("GRANARY_MOCK_ART")
            .filter(|_| key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
            .and_then(|dir| std::fs::read(PathBuf::from(dir).join(format!("{key}.png"))).ok());
        Ok(ImageData {
            content_type: "image/png".into(),
            bytes: drawn.unwrap_or_else(|| {
                if key.starts_with("trickplay/") {
                    demo::sheet()
                } else {
                    demo::png(key)
                }
            }),
        })
    }

    async fn playback_capabilities(&self, _origin: &str, auth: &Auth) -> Result<PlaybackCapabilities> {
        self.check(auth)?;
        self.check_profile(auth)?;
        Ok(PlaybackCapabilities {
            state: "available".into(),
            allowed: true,
            revision: "mock-1".into(),
            installation_id: Some(MOCK_INSTALLATION_ID.into()),
            protocol_versions: vec![PROTOCOL_VERSION],
            features: [
                "sequenced_progress_v1",
                "fixed_media_file_v1",
                "header_authenticated_media_v1",
                "seek_reanchor_v1",
                "embedded_subtitles_v1",
                "marker_segments_v1",
                "trickplay_v1",
                BUFFERING_QUALITY_FEATURE,
                "plan_active_quality_v1",
            ]
            .map(String::from)
            .to_vec(),
            deliveries: vec!["original_http".into(), "server_transcode_hls".into()],
        })
    }

    async fn start_playback(&self, _origin: &str, auth: &Auth, body: &PlaybackStartBody) -> Result<PlaybackDecision> {
        tokio::time::sleep(self.with_state(|s| s.playback_delay)).await;
        self.check(auth)?;
        self.check_profile(auth)?
            .ok_or_else(|| problem(400, "profile_required"))?;
        Self::check_installation(&body.installation_id)?;
        let id_ok = (8..=128).contains(&body.playback_attempt_id.len())
            && body
                .playback_attempt_id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "._:-".contains(c));
        if !id_ok || body.protocol_version != PROTOCOL_VERSION {
            return Err(problem(422, "validation_failed"));
        }
        let (_, version) = Self::known_file(&body.file_id).ok_or_else(|| problem(404, "not_found"))?;
        self.with_playback(|p| {
            p.starts.push(body.clone());
            if let Some(sid) = p.attempts.get(&body.playback_attempt_id).cloned() {
                let sess = p.sessions.get(&sid).cloned().unwrap_or_default();
                if sess.file_id != body.file_id {
                    return Err(problem(409, "playback_attempt_conflict"));
                }
                return Ok(sess.decision);
            }
            p.counter += 1;
            let sid = format!("ps-{}", p.counter);
            let start = body.start_position.unwrap_or(0.0);
            let mut plan = Self::plan(
                &sid,
                1,
                &version,
                start,
                body.audio_track_index,
                body.subtitle_track_index,
            );
            let limit = self.learn(&body.client_features, &body.bandwidth);
            Self::apply_quality(&mut plan, &version, &body.quality_preference, &body.bandwidth, limit);
            let (transcoded, delivered_kbps) = (!plan.is_direct(), plan.delivered_kbps().unwrap_or(0));
            let decision = PlaybackDecision {
                protocol_version: PROTOCOL_VERSION,
                outcome: "playable".into(),
                session_id: Some(sid.clone()),
                server_features: vec!["sequenced_progress_v1".into(), "header_authenticated_media_v1".into()],
                terminal: None,
                playback_plan: Some(plan),
            };
            p.attempts.insert(body.playback_attempt_id.clone(), sid.clone());
            p.sessions.insert(
                sid,
                MockSession {
                    file_id: body.file_id.clone(),
                    decision: decision.clone(),
                    plans: 1,
                    transcoded,
                    delivered_kbps,
                    ..MockSession::default()
                },
            );
            Ok(decision)
        })
    }

    async fn playback_progress(
        &self,
        _origin: &str,
        auth: &Auth,
        session_id: &str,
        body: &PlaybackProgressBody,
    ) -> Result<PlaybackMutation> {
        self.check(auth)?;
        self.check_profile(auth)?;
        Self::check_installation(&body.installation_id)?;
        if body.sequence <= 0 || !body.position.is_finite() || body.position < 0.0 {
            return Err(problem(422, "validation_failed"));
        }
        self.live_session(session_id)?;
        self.with_playback(|p| {
            let Some(sess) = p.sessions.get_mut(session_id) else {
                return Err(problem(404, "not_found"));
            };
            // protocol_store_v3.go@6791aac L44-55, L522: newer → applied, exact repeat → replayed, same sequence with
            // another sample → 409 progress_conflict, older → stale_sample.
            if body.sequence == sess.last_sequence
                && sess
                    .accepted
                    .as_ref()
                    .is_some_and(|a| a.position != body.position || a.is_paused != body.is_paused)
            {
                return Err(problem(409, "progress_conflict"));
            }
            let sample = PlaybackAccepted {
                sequence: body.sequence,
                position: body.position,
                is_paused: body.is_paused,
            };
            let outcome = if body.sequence > sess.last_sequence {
                sess.last_sequence = body.sequence;
                sess.accepted = Some(sample);
                "applied"
            } else if sess.accepted.as_ref() == Some(&sample) {
                "replayed"
            } else {
                "stale_sample"
            };
            let accepted = sess.accepted.clone();
            p.progress.push((
                session_id.to_owned(),
                body.sequence,
                body.position,
                body.is_paused,
                outcome.into(),
            ));
            Ok(PlaybackMutation {
                outcome: outcome.into(),
                accepted,
                ..PlaybackMutation::default()
            })
        })
    }

    async fn stop_playback(
        &self,
        _origin: &str,
        auth: &Auth,
        session_id: &str,
        body: &PlaybackStopBody,
    ) -> Result<PlaybackMutation> {
        self.check(auth)?;
        self.check_profile(auth)?;
        Self::check_installation(&body.installation_id)?;
        // playback_service.go@6791aac L542-552: canonical UUID stop id; sequence and position come together.
        let canonical = uuid::Uuid::parse_str(&body.stop_id)
            .map(|u| !u.is_nil() && u.to_string() == body.stop_id)
            .unwrap_or(false);
        let sample_ok = body.sequence.is_some() == body.position.is_some()
            && body.position.is_none_or(|p| p.is_finite() && p >= 0.0);
        if !canonical || !sample_ok {
            return Err(problem(400, "bad_request"));
        }
        self.with_playback(|p| {
            p.stops.push((session_id.to_owned(), body.clone()));
            let Some(sess) = p.sessions.get_mut(session_id) else {
                return Err(problem(404, "not_found"));
            };
            // A repeated stop (any stop id, or after the server ended the attempt) replays the stored receipt
            // (protocol_store_v3.go@6791aac StopAttempt).
            if let Some(done) = &sess.stop_id {
                return Ok(PlaybackMutation {
                    outcome: "replayed".into(),
                    accepted: sess.accepted.clone(),
                    stop_id: Some(done.clone()),
                    history_id: Some(format!("h-{session_id}")),
                });
            }
            if let (Some(seq), Some(pos)) = (body.sequence, body.position)
                && seq > sess.last_sequence
            {
                sess.last_sequence = seq;
                sess.accepted = Some(PlaybackAccepted {
                    sequence: seq,
                    position: pos,
                    is_paused: body.is_paused.unwrap_or(false),
                });
            }
            sess.stop_id = Some(body.stop_id.clone());
            Ok(PlaybackMutation {
                outcome: "stopped".into(),
                accepted: sess.accepted.clone(),
                stop_id: Some(body.stop_id.clone()),
                history_id: Some(format!("h-{session_id}")),
            })
        })
    }

    async fn replan_playback(
        &self,
        _origin: &str,
        auth: &Auth,
        session_id: &str,
        body: &PlaybackReplanBody,
    ) -> Result<PlaybackDecision> {
        tokio::time::sleep(self.with_state(|s| s.playback_delay)).await;
        self.check(auth)?;
        self.check_profile(auth)?;
        Self::check_installation(&body.installation_id)?;
        // protocol_v3.go@6791aac L1371-1400: recoveries need a failure classification, user intents must not carry
        // one, a seek reanchor accepts either.
        let failure_ok = match &body.operation[..] {
            "failure_recovery" | "seek_failure_recovery" => {
                body.failure.as_ref().is_some_and(|f| !f.classification.is_empty())
            }
            "track_change" | "quality_change" | "output_change" => body.failure.is_none(),
            "seek_reanchor" => true,
            _ => false,
        };
        if !(1..=8).contains(&body.attempt_count) || !failure_ok || !body.plan_attempt_key.starts_with("v3:") {
            return Err(problem(422, "validation_failed"));
        }
        let sess = self.live_session(session_id)?;
        let (_, version) = Self::known_file(&sess.file_id).ok_or_else(|| problem(404, "not_found"))?;
        let limit = self.learn(&body.client_features, &body.bandwidth);
        self.with_playback(|p| {
            p.replans.push(body.clone());
            let Some(s) = p.sessions.get_mut(session_id) else {
                return Err(problem(404, "not_found"));
            };
            s.plans += 1;
            let audio = body.selected_tracks.audio.as_ref().and_then(|t| t.index);
            let subtitle = body.selected_tracks.subtitle.as_ref().and_then(|t| t.index);
            let mut plan = Self::plan(session_id, s.plans, &version, body.position_seconds, audio, subtitle);
            Self::apply_quality(&mut plan, &version, &body.quality_preference, &body.bandwidth, limit);
            s.transcoded = !plan.is_direct();
            s.delivered_kbps = plan.delivered_kbps().unwrap_or(0);
            s.decision.playback_plan = Some(plan);
            Ok(s.decision.clone())
        })
    }

    async fn sync_progress(
        &self,
        _origin: &str,
        auth: &Auth,
        items: &[ProgressSyncItem],
    ) -> Result<ProgressSyncResult> {
        self.check(auth)?;
        self.check_profile(auth)?;
        Ok(ProgressSyncResult {
            items: items
                .iter()
                .enumerate()
                .map(|(i, it)| ProgressSyncOutcome {
                    index: i as i64,
                    media_item_id: it.media_item_id.clone(),
                    status: "success".into(),
                    failure: None,
                })
                .collect(),
        })
    }

    async fn together_capabilities(&self, _origin: &str, auth: &Auth) -> Result<TogetherCapabilities> {
        self.check(auth)?;
        Ok(TogetherCapabilities {
            revision: "mock".into(),
            state: "available".into(),
            allowed: true,
            connection_replaced: true,
            socket_protocol: crate::together::PROTOCOL.into(),
        })
    }

    async fn together_create(
        &self,
        _origin: &str,
        auth: &Auth,
        room_id: &str,
        selection_mode: &str,
    ) -> Result<RoomGrant> {
        self.check(auth)?;
        Ok(mock_room(room_id, "host", selection_mode, None))
    }

    async fn together_join(&self, _origin: &str, auth: &Auth, code: &str) -> Result<RoomGrant> {
        self.check(auth)?;
        if !code.eq_ignore_ascii_case("MOCK42") {
            return Err(problem(404, "not_found"));
        }
        Ok(mock_room(
            "6b0c8d4e-1f2a-4c3b-9d8e-7f6a5b4c3d2e",
            "guest",
            "host_pick",
            Some(("m2", "m2-f1")),
        ))
    }

    async fn together_select(
        &self,
        _origin: &str,
        auth: &Auth,
        room_id: &str,
        selection: &RoomSelection,
    ) -> Result<RoomGrant> {
        self.check(auth)?;
        let file = selection
            .file_id
            .clone()
            .unwrap_or_else(|| format!("{}-f1", selection.content_id));
        Ok(mock_room(
            room_id,
            "host",
            "host_pick",
            Some((&selection.content_id, &file)),
        ))
    }

    async fn together_close(&self, _origin: &str, auth: &Auth, _room_id: &str) -> Result<()> {
        self.check(auth)?;
        Ok(())
    }

    async fn together_ticket(
        &self,
        _origin: &str,
        auth: &Auth,
        _room_id: &str,
        _room_token: &Secret,
    ) -> Result<EventsSocketTicket> {
        self.check(auth)?;
        // The mock server has no room socket.
        Err(problem(503, "service_unavailable"))
    }

    async fn watch_trickplay(&self, _origin: &str, auth: &Auth, id: &str, file_id: &str) -> Result<WatchTrickplay> {
        self.check(auth)?;
        self.check_profile(auth)?;
        if id != "m1" {
            return Err(problem(404, "not_found"));
        }
        let (columns, rows) = demo::SHEET_GRID;
        let (width, height) = demo::SHEET_TILE;
        Ok(WatchTrickplay {
            file_id: file_id.into(),
            interval_ms: 6000,
            thumbnail_width: width.into(),
            thumbnail_height: height.into(),
            tile_columns: columns.into(),
            tile_rows: rows.into(),
            thumbnail_count: (columns * rows).into(),
            sheets: vec![TrickplaySheet {
                index: 0,
                url: "/api/v2/artwork/trickplay/1/1/0.1.jpg?exp=1&sig=a".into(),
            }],
        })
    }

    async fn events_ticket(&self, _origin: &str, auth: &Auth) -> Result<EventsSocketTicket> {
        self.check(auth)?;
        Ok(EventsSocketTicket {
            ticket: crate::Secret::new("mock-ticket"),
            expires_in: 60,
            max_connection_seconds: 3600,
            protocol: "silo.events.v2".into(),
        })
    }

    async fn fetch_media(&self, request: MediaRequest) -> Result<MediaResponse> {
        use tokio::io::{AsyncReadExt, AsyncSeekExt};
        let auth = request.auth.as_ref().ok_or_else(|| problem(401, "invalid_token"))?;
        self.check(auth)?;
        self.check_profile(auth)?;
        let path = request.url.split('?').next().unwrap_or_default();
        let session_id = path
            .split("/api/v2/stream/")
            .nth(1)
            .filter(|s| !s.is_empty() && !s.contains('/'))
            .ok_or_else(|| problem(404, "not_found"))?;
        let sess = self.live_session(session_id)?;
        let range_header = request
            .headers
            .iter()
            .find(|(k, _)| k == "range")
            .map(|(_, v)| v.clone());
        self.with_playback(|p| p.media_requests.push((session_id.to_owned(), range_header.clone())));
        let file = self
            .clip_for(&sess.file_id, sess.transcoded)
            .ok_or_else(|| problem(404, "not_found"))?;
        // Bytes per second the simulated link carries for this plan: the clip's real bitrate stands in for the plan's
        // delivered bitrate, so a lower plan arrives proportionally faster.
        let clip_kbps = if sess.transcoded {
            SDR_1080P_CLIP_KBPS
        } else {
            Self::source_facts(&sess.file_id).kbps
        };
        let throttle = self.link_kbps.map(|link| {
            let delivered = u64::try_from(sess.delivered_kbps.max(1)).unwrap_or(1);
            (link * 125).saturating_mul(u64::try_from(clip_kbps).unwrap_or(1)) / delivered
        });
        let mut f = tokio::fs::File::open(&file)
            .await
            .map_err(|_| problem(404, "not_found"))?;
        let len = f.metadata().await.map_err(|e| ApiError::Internal(e.to_string()))?.len();
        let mut headers = vec![
            ("content-type".to_owned(), "video/x-matroska".to_owned()),
            ("accept-ranges".to_owned(), "bytes".to_owned()),
            (
                "etag".to_owned(),
                format!("\"{}-{}-{len}\"", sess.file_id, u8::from(sess.transcoded)),
            ),
        ];
        let (status, start, count) = match parse_range(range_header.as_deref(), len) {
            None => (200, 0, len),
            Some(Ok(r)) => {
                headers.push(("content-range".into(), format!("bytes {}-{}/{len}", r.start, r.end)));
                (206, r.start, r.end - r.start + 1)
            }
            Some(Err(())) => {
                headers.push(("content-range".into(), format!("bytes */{len}")));
                headers.push(("content-length".into(), "0".into()));
                return Ok(MediaResponse {
                    status: 416,
                    headers,
                    body: Box::pin(futures_util::stream::empty()),
                });
            }
        };
        headers.push(("content-length".into(), count.to_string()));
        if request.head {
            return Ok(MediaResponse {
                status,
                headers,
                body: Box::pin(futures_util::stream::empty()),
            });
        }
        f.seek(std::io::SeekFrom::Start(start))
            .await
            .map_err(|e| ApiError::Internal(e.to_string()))?;
        let body = futures_util::stream::unfold((f, count), move |(mut f, left)| async move {
            if left == 0 {
                return None;
            }
            let want = usize::try_from(left.min(256 * 1024)).unwrap_or(256 * 1024);
            if let Some(rate) = throttle.filter(|r| *r > 0) {
                tokio::time::sleep(Duration::from_secs_f64(want as f64 / rate as f64)).await;
            }
            let mut buf = vec![0u8; want];
            match f.read(&mut buf).await {
                Ok(0) => None,
                Ok(n) => {
                    buf.truncate(n);
                    Some((Ok(bytes::Bytes::from(buf)), (f, left - n as u64)))
                }
                Err(e) => Some((Err(e), (f, 0))),
            }
        });
        Ok(MediaResponse {
            status,
            headers,
            body: Box::pin(body),
        })
    }

    async fn set_flag(&self, _origin: &str, auth: &Auth, flag: UserFlag, id: &str, on: bool) -> Result<()> {
        self.check(auth)?;
        self.check_profile(auth)?;
        demo::detail(id).ok_or_else(|| problem(404, "not_found"))?;
        let mut st = self.state.lock().map_err(|_| ApiError::Internal("mock state".into()))?;
        let flags = st.flags.entry(id.to_owned()).or_default();
        match flag {
            UserFlag::Favorite => flags.is_favorite = on,
            UserFlag::Watchlist => flags.in_watchlist = on,
            UserFlag::Watched => flags.played = on,
            UserFlag::NotInterested => flags.not_interested = on,
        }
        Ok(())
    }

    async fn dismiss_home(&self, _origin: &str, auth: &Auth, d: &HomeDismissal) -> Result<()> {
        self.check(auth)?;
        self.check_profile(auth)?;
        demo::detail(&d.item_id).ok_or_else(|| problem(404, "not_found"))?;
        let anchored = match d.surface {
            HomeSurface::ContinueWatching => d.progress_updated_at.is_some(),
            HomeSurface::NextUp => d.series_id.is_some(),
        };
        if !anchored {
            return Err(problem(400, "bad_request"));
        }
        let mut st = self.state.lock().map_err(|_| ApiError::Internal("mock state".into()))?;
        st.dismissed.insert(d.item_id.clone());
        Ok(())
    }

    async fn set_rating(&self, _origin: &str, auth: &Auth, id: &str, rating: Option<i64>) -> Result<()> {
        self.check(auth)?;
        self.check_profile(auth)?;
        let mut st = self.state.lock().map_err(|_| ApiError::Internal("mock state".into()))?;
        match rating {
            Some(r) if (1..=5).contains(&r) => {
                st.ratings.insert(id.to_owned(), r);
            }
            Some(_) => return Err(problem(422, "validation_failed")),
            None => {
                st.ratings.remove(id);
            }
        }
        Ok(())
    }

    async fn person(&self, _origin: &str, auth: &Auth, id: &str) -> Result<Person> {
        self.check(auth)?;
        self.check_profile(auth)?;
        let (name, bio) = match id {
            "p1" => (
                "Ada Brook",
                "Ada Brook is a fictional actor in the Granary demo catalogue.",
            ),
            "p2" => (
                "Mira Holt",
                "Mira Holt is a fictional director in the Granary demo catalogue.",
            ),
            _ => return Err(problem(404, "not_found")),
        };
        Ok(Person {
            id: id.into(),
            name: name.into(),
            bio: Some(bio.into()),
            birth_date: Some("1980-04-12".into()),
            birthplace: Some("Lyon, France".into()),
            ..Person::default()
        })
    }

    async fn library_sections(&self, _origin: &str, auth: &Auth, library_id: &str) -> Result<SectionCollection> {
        self.check(auth)?;
        let cards: Vec<CatalogItem> = self
            .visible_cards(auth)?
            .into_iter()
            .filter(|(lib, _)| *lib == library_id)
            .map(|(_, c)| c)
            .collect();
        Ok(SectionCollection {
            sections: vec![Section {
                id: format!("{library_id}-recent"),
                title: "Recently added".into(),
                section_type: "recently_added".into(),
                total_count: i64::try_from(cards.len()).unwrap_or_default(),
                items: cards,
                ..Section::default()
            }],
        })
    }

    async fn library_collections(&self, _origin: &str, auth: &Auth, library_id: &str) -> Result<LibraryCollectionTab> {
        self.check(auth)?;
        let count = self
            .visible_cards(auth)?
            .into_iter()
            .filter(|(lib, _)| *lib == library_id)
            .count();
        Ok(LibraryCollectionTab {
            collections: vec![CollectionCard {
                id: format!("{library_id}-all"),
                title: "Demo picks".into(),
                item_count: i64::try_from(count).unwrap_or_default(),
                poster_url: demo::art("poster", "collection"),
            }],
            ..LibraryCollectionTab::default()
        })
    }

    async fn similar(&self, _origin: &str, auth: &Auth, id: &str) -> Result<CatalogItemCollection> {
        self.check(auth)?;
        let items = self
            .visible_cards(auth)?
            .into_iter()
            .map(|(_, c)| c)
            .filter(|c| c.content_id != id && c.kind == "movie")
            .collect();
        Ok(CatalogItemCollection { items, page: None })
    }

    async fn collections(&self, _origin: &str, auth: &Auth) -> Result<PersonalCollectionCollection> {
        self.check(auth)?;
        self.check_profile(auth)?;
        let count = self.visible_cards(auth)?.len();
        Ok(PersonalCollectionCollection {
            items: vec![PersonalCollection {
                id: MOCK_COLLECTION.into(),
                name: "Weekend list".into(),
                description: "Everything on the demo server.".into(),
                item_count: i64::try_from(count).unwrap_or_default(),
                poster_url: demo::art("poster", "collection").unwrap_or_default(),
                creator_profile_id: auth.profile.as_ref().map(|p| p.id.clone()).unwrap_or_default(),
            }],
        })
    }

    async fn server_collections(&self, _origin: &str, auth: &Auth) -> Result<ServerCollections> {
        self.check(auth)?;
        Ok(ServerCollections::default())
    }

    async fn collection(&self, origin: &str, auth: &Auth, id: &str) -> Result<PersonalCollection> {
        self.collections(origin, auth)
            .await?
            .items
            .into_iter()
            .find(|c| c.id == id)
            .ok_or_else(|| problem(404, "not_found"))
    }

    async fn box_set(&self, _origin: &str, auth: &Auth, _id: &str, _library_id: &str) -> Result<BoxSet> {
        self.check(auth)?;
        Err(problem(404, "not_found"))
    }

    async fn item_box_set(&self, _origin: &str, auth: &Auth, _item_id: &str) -> Result<CatalogItemBoxSet> {
        self.check(auth)?;
        Ok(CatalogItemBoxSet::default())
    }

    async fn theme_playback(&self, origin: &str, auth: &Auth, owner_id: &str, theme_id: &str) -> Result<ThemeGrant> {
        self.check(auth)?;
        Ok(ThemeGrant {
            url: format!("{origin}/api/v2/catalog/items/{owner_id}/themes/{theme_id}/audio?token=mock"),
            delivery: Some("original".into()),
        })
    }

    /// A 44-byte WAV header with no samples.
    async fn fetch_audio(&self, url: &str) -> Result<Vec<u8>> {
        if !url.contains("/themes/") {
            return Err(problem(404, "not_found"));
        }
        let mut wav = Vec::with_capacity(44);
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&36u32.to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&8000u32.to_le_bytes());
        wav.extend_from_slice(&16000u32.to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&0u32.to_le_bytes());
        Ok(wav)
    }

    async fn home_row_settings(&self, _origin: &str, auth: &Auth) -> Result<HomeRowSettingCollection> {
        self.check(auth)?;
        Ok(HomeRowSettingCollection {
            items: self.home_row_list()?,
        })
    }

    async fn home_row_overrides(&self, _origin: &str, auth: &Auth) -> Result<HomeRowOverrideCollection> {
        self.check(auth)?;
        let saved = self.home_overrides.lock().map_err(|_| problem(500, "internal"))?;
        let items = saved
            .iter()
            .map(|o| HomeRowOverride {
                id: o.id.clone(),
                section_id: o.section_id.clone(),
                position: o.position,
                hidden: o.hidden,
                removed: o.removed,
                ..HomeRowOverride::default()
            })
            .collect();
        Ok(HomeRowOverrideCollection { items })
    }

    async fn home_rows_replace(&self, _origin: &str, auth: &Auth, overrides: &[HomeRowOverrideWrite]) -> Result<()> {
        self.check(auth)?;
        if overrides.len() > 500 || overrides.iter().any(|o| o.id.is_empty()) {
            return Err(problem(422, "validation_failed"));
        }
        *self.home_overrides.lock().map_err(|_| problem(500, "internal"))? = overrides.to_vec();
        Ok(())
    }

    async fn subtitle_provider_status(&self, _origin: &str, auth: &Auth) -> Result<SubtitleFeatureStatus> {
        self.check(auth)?;
        Ok(SubtitleFeatureStatus {
            state: "available".into(),
            allowed: true,
            enabled: true,
            providers: vec!["example".into()],
        })
    }

    async fn subtitle_ai_status(&self, _origin: &str, auth: &Auth) -> Result<SubtitleFeatureStatus> {
        self.check(auth)?;
        Ok(SubtitleFeatureStatus {
            state: "available".into(),
            allowed: true,
            enabled: true,
            providers: Vec::new(),
        })
    }

    async fn subtitle_search(
        &self,
        _origin: &str,
        auth: &Auth,
        _media_file_id: &str,
        languages: &[String],
    ) -> Result<SubtitleSearchResults> {
        self.check(auth)?;
        let results = languages
            .iter()
            .map(|l| SubtitleSearchResult {
                id: format!("res-{l}"),
                provider: "example".into(),
                language: l.clone(),
                release_name: format!("Mock.Release.{l}"),
                format: "srt".into(),
                score: 9.5,
                downloads: 120,
                ..SubtitleSearchResult::default()
            })
            .collect();
        Ok(SubtitleSearchResults {
            results,
            warnings: Vec::new(),
        })
    }

    async fn subtitle_download(
        &self,
        _origin: &str,
        auth: &Auth,
        body: &SubtitleDownload,
    ) -> Result<SubtitleDownloadResult> {
        self.check(auth)?;
        Ok(SubtitleDownloadResult {
            subtitle: StoredSubtitle {
                id: "501".into(),
                media_file_id: body.media_file_id.clone(),
                provider: body.provider.clone(),
                language: body.language.clone(),
                format: "srt".into(),
                release_name: body.release_name.clone(),
                hearing_impaired: body.hearing_impaired,
            },
        })
    }

    async fn subtitle_translate(
        &self,
        _origin: &str,
        auth: &Auth,
        body: &SubtitleTranslate,
    ) -> Result<SubtitleAiJobEnvelope> {
        self.check(auth)?;
        *self.ai_polls.lock().map_err(|_| problem(500, "internal"))? = 0;
        Ok(SubtitleAiJobEnvelope {
            job: SubtitleAiJob {
                id: "job-1".into(),
                kind: "translate".into(),
                status: "pending".into(),
                target_language: body.target_language.clone(),
                ..SubtitleAiJob::default()
            },
        })
    }

    async fn subtitle_ai_job(&self, _origin: &str, auth: &Auth, job_id: &str) -> Result<SubtitleAiJobEnvelope> {
        self.check(auth)?;
        if job_id != "job-1" {
            return Err(problem(404, "not_found"));
        }
        let mut polls = self.ai_polls.lock().map_err(|_| problem(500, "internal"))?;
        *polls += 1;
        let done = *polls >= 2;
        Ok(SubtitleAiJobEnvelope {
            job: SubtitleAiJob {
                id: job_id.into(),
                kind: "translate".into(),
                status: if done { "completed" } else { "processing" }.into(),
                progress: if done { 1.0 } else { 0.5 },
                result_subtitle_id: done.then(|| "502".into()),
                ..SubtitleAiJob::default()
            },
        })
    }

    async fn ebook_progress(&self, _origin: &str, auth: &Auth, content_id: &str) -> Result<EbookProgressBody> {
        self.check(auth)?;
        self.check_profile(auth)?;
        let progress = self
            .ebook_progress
            .lock()
            .map_err(|_| problem(500, "internal"))?
            .get(content_id)
            .cloned();
        Ok(EbookProgressBody { progress })
    }

    async fn ebook_progress_save(
        &self,
        _origin: &str,
        auth: &Auth,
        content_id: &str,
        save: &EbookProgressSave,
    ) -> Result<EbookProgressBody> {
        self.check(auth)?;
        self.check_profile(auth)?;
        let valid = (0.0..=1.0).contains(&save.progress)
            && !save.location.is_empty()
            && save.location.len() <= 8192
            && save.updated_at.len() >= 20;
        if !valid {
            return Err(problem(422, "validation_failed"));
        }
        if !Self::known_file(&save.file_id).is_some_and(|(item, _)| item == content_id) {
            return Err(problem(404, "not_found"));
        }
        let mut all = self.ebook_progress.lock().map_err(|_| problem(500, "internal"))?;
        // Only a strictly newer event replaces the stored one (RFC 3339 UTC with milliseconds sorts as text).
        if all.get(content_id).is_none_or(|p| save.updated_at > p.updated_at) {
            all.insert(
                content_id.to_owned(),
                EbookProgress {
                    content_id: content_id.to_owned(),
                    file_id: save.file_id.clone(),
                    location: save.location.clone(),
                    progress: save.progress,
                    updated_at: save.updated_at.clone(),
                },
            );
        }
        Ok(EbookProgressBody {
            progress: all.get(content_id).cloned(),
        })
    }

    async fn ebook_file(&self, _origin: &str, auth: &Auth, content_id: &str, file_id: &str) -> Result<EbookBytes> {
        self.check(auth)?;
        self.check_profile(auth)?;
        let Some((item, version)) = Self::known_file(file_id).filter(|(item, _)| item == content_id) else {
            return Err(problem(404, "not_found"));
        };
        let (content_type, bytes): (&str, &[u8]) = match (item.as_str(), version.container.as_str()) {
            ("k1", _) => ("application/epub+zip", include_bytes!("../mock-books/orchard.epub")),
            ("k2", _) => ("application/pdf", include_bytes!("../mock-books/field-notes.pdf")),
            ("g1c1", _) => (
                "application/vnd.comicbook+zip",
                include_bytes!("../mock-books/lanterns-1.cbz"),
            ),
            ("g1c2", _) => (
                "application/vnd.comicbook+zip",
                include_bytes!("../mock-books/lanterns-2.cbz"),
            ),
            _ => return Err(problem(404, "not_found")),
        };
        Ok(EbookBytes {
            content_type: content_type.to_owned(),
            bytes: bytes.to_vec(),
        })
    }

    async fn item_markers(&self, _origin: &str, auth: &Auth, item_id: &str) -> Result<FileMarkers> {
        self.check(auth)?;
        let stored = self
            .markers
            .lock()
            .map_err(|_| problem(500, "internal"))?
            .get(item_id)
            .cloned();
        Ok(stored.unwrap_or_else(|| FileMarkers {
            file_id: format!("{item_id}-f1"),
            intro: MarkerSegment {
                start_seconds: Some(0.0),
                end_seconds: Some(12.0),
                source: "chapters".into(),
                provider: String::new(),
            },
            ..FileMarkers::default()
        }))
    }

    async fn item_markers_set(
        &self,
        origin: &str,
        auth: &Auth,
        item_id: &str,
        update: &MarkerUpdate,
    ) -> Result<FileMarkers> {
        let mut current = self.item_markers(origin, auth, item_id).await?;
        let apply = |seg: &mut MarkerSegment, change: &Option<Option<MarkerRange>>| match change {
            None => {}
            Some(None) => *seg = MarkerSegment::default(),
            Some(Some(r)) => {
                *seg = MarkerSegment {
                    start_seconds: Some(r.start_seconds),
                    end_seconds: Some(r.end_seconds),
                    source: "manual".into(),
                    provider: String::new(),
                }
            }
        };
        apply(&mut current.intro, &update.intro);
        apply(&mut current.credits, &update.credits);
        apply(&mut current.recap, &update.recap);
        apply(&mut current.preview, &update.preview);
        self.markers
            .lock()
            .map_err(|_| problem(500, "internal"))?
            .insert(item_id.to_owned(), current.clone());
        Ok(current)
    }

    async fn subtitle_appearance(&self, _origin: &str, auth: &Auth) -> Result<SubtitleAppearanceSetting> {
        self.check(auth)?;
        let global = r#"{"fontSize":"large"}"#.to_owned();
        let device = self
            .subtitle_device
            .lock()
            .map_err(|_| problem(500, "internal"))?
            .clone();
        Ok(SubtitleAppearanceSetting {
            effective_value: device.clone().unwrap_or_else(|| global.clone()),
            global_value: global,
            has_device_override: device.is_some(),
            device_value: device,
        })
    }

    async fn subtitle_appearance_set(
        &self,
        origin: &str,
        auth: &Auth,
        value: &str,
    ) -> Result<SubtitleAppearanceSetting> {
        self.check(auth)?;
        if serde_json::from_str::<serde_json::Value>(value).is_err() {
            return Err(problem(422, "validation_failed"));
        }
        *self.subtitle_device.lock().map_err(|_| problem(500, "internal"))? = Some(value.to_owned());
        self.subtitle_appearance(origin, auth).await
    }

    async fn subtitle_appearance_reset(&self, _origin: &str, auth: &Auth) -> Result<()> {
        self.check(auth)?;
        *self.subtitle_device.lock().map_err(|_| problem(500, "internal"))? = None;
        Ok(())
    }

    async fn settings_effective(
        &self,
        _origin: &str,
        auth: &Auth,
        keys: &[&str],
    ) -> Result<EffectiveSettingCollection> {
        self.check(auth)?;
        self.check_profile(auth)?;
        let stored = self.settings.lock().map_err(|_| problem(500, "internal"))?;
        let items = keys
            .iter()
            .map(|key| {
                let default = mock_setting_default(key).ok_or_else(|| problem(422, "validation_failed"))?;
                Ok(match stored.get(*key) {
                    Some(v) => EffectiveSetting {
                        key: (*key).into(),
                        value: v.clone(),
                        source: "profile_device".into(),
                    },
                    None => EffectiveSetting {
                        key: (*key).into(),
                        value: default,
                        source: "default".into(),
                    },
                })
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(EffectiveSettingCollection { items, revision: 23 })
    }

    async fn setting_set(
        &self,
        _origin: &str,
        auth: &Auth,
        key: &str,
        scope: &str,
        value: &serde_json::Value,
    ) -> Result<()> {
        self.check(auth)?;
        self.check_profile(auth)?;
        if !matches!(scope, "profile" | "profile_device") || !mock_setting_valid(key, value) {
            return Err(problem(422, "validation_failed"));
        }
        self.settings
            .lock()
            .map_err(|_| problem(500, "internal"))?
            .insert(key.into(), value.clone());
        Ok(())
    }

    async fn setting_delete(&self, _origin: &str, auth: &Auth, key: &str, scope: &str) -> Result<()> {
        self.check(auth)?;
        self.check_profile(auth)?;
        if !matches!(scope, "profile" | "profile_device") || mock_setting_default(key).is_none() {
            return Err(problem(422, "validation_failed"));
        }
        self.settings.lock().map_err(|_| problem(500, "internal"))?.remove(key);
        Ok(())
    }

    async fn playback_connection(&self, _origin: &str, auth: &Auth) -> Result<PlaybackConnection> {
        self.check(auth)?;
        self.check_profile(auth)?;
        let limit = self.learned_limit.lock().map_err(|_| problem(500, "internal"))?.clone();
        Ok(PlaybackConnection {
            connection: "local".into(),
            auto_budget_kbps: limit.as_ref().map(|l| l.kbps * 8 / 10),
            learned_limit: limit,
            probe: None,
            playback_sample: None,
        })
    }

    async fn playback_learned_limit_reset(&self, _origin: &str, auth: &Auth) -> Result<()> {
        self.check(auth)?;
        self.check_profile(auth)?;
        *self.learned_limit.lock().map_err(|_| problem(500, "internal"))? = None;
        Ok(())
    }

    async fn notifications(&self, _origin: &str, auth: &Auth) -> Result<NotificationList> {
        self.check(auth)?;
        Ok(NotificationList {
            items: self.inbox.lock().map(|i| i.clone()).unwrap_or_default(),
            read_cutoff: "cutoff-1".into(),
        })
    }

    async fn notification_unread_count(&self, _origin: &str, auth: &Auth) -> Result<NotificationCount> {
        self.check(auth)?;
        let count = self
            .inbox
            .lock()
            .map(|i| i.iter().filter(|n| n.read_at.is_none()).count())
            .unwrap_or(0);
        Ok(NotificationCount {
            count: i64::try_from(count).unwrap_or(i64::MAX),
        })
    }

    async fn notification_read(&self, _origin: &str, auth: &Auth, id: &str) -> Result<()> {
        self.check(auth)?;
        let mut inbox = self.inbox.lock().map_err(|_| problem(500, "internal"))?;
        let item = inbox
            .iter_mut()
            .find(|n| n.id == id)
            .ok_or_else(|| problem(404, "not_found"))?;
        item.read_at = Some("2026-01-03T00:00:00.000Z".into());
        Ok(())
    }

    async fn notifications_read_all(&self, _origin: &str, auth: &Auth, through: &str) -> Result<()> {
        self.check(auth)?;
        if through != "cutoff-1" {
            return Err(problem(422, "validation_failed"));
        }
        let mut inbox = self.inbox.lock().map_err(|_| problem(500, "internal"))?;
        for item in inbox.iter_mut() {
            item.read_at.get_or_insert_with(|| "2026-01-03T00:00:00.000Z".into());
        }
        Ok(())
    }

    async fn request_status(&self, _origin: &str, auth: &Auth) -> Result<RequestFeatureStatus> {
        self.check(auth)?;
        Ok(RequestFeatureStatus {
            state: "available".into(),
            allowed: true,
            requests_enabled: true,
        })
    }

    async fn request_discover(&self, _origin: &str, auth: &Auth) -> Result<RequestDiscoverSectionCollection> {
        self.check(auth)?;
        Ok(RequestDiscoverSectionCollection {
            items: vec![RequestDiscoverSection {
                key: "trending_movies".into(),
                title: "Trending movies".into(),
                results: vec![demo::request_result(
                    self.requests.lock().map(|r| !r.is_empty()).unwrap_or(false),
                )],
            }],
        })
    }

    async fn request_search(
        &self,
        _origin: &str,
        auth: &Auth,
        q: &str,
        _media_type: &str,
        _page: u32,
    ) -> Result<RequestMediaPage> {
        self.check(auth)?;
        let hit = demo::request_result(self.requests.lock().map(|r| !r.is_empty()).unwrap_or(false));
        let results = if hit.title.to_lowercase().contains(&q.to_lowercase()) {
            vec![hit]
        } else {
            Vec::new()
        };
        Ok(RequestMediaPage {
            page: 1,
            total_pages: 1,
            results,
        })
    }

    async fn my_requests(&self, _origin: &str, auth: &Auth) -> Result<TitleRequestCollection> {
        self.check(auth)?;
        Ok(TitleRequestCollection {
            items: self.requests.lock().map(|r| r.clone()).unwrap_or_default(),
        })
    }

    async fn create_request(&self, _origin: &str, auth: &Auth, body: &TitleRequestCreate) -> Result<TitleRequest> {
        self.check(auth)?;
        let request = TitleRequest {
            id: format!("r-{}", body.tmdb_id),
            tmdb_id: body.tmdb_id,
            media_type: body.media_type.clone(),
            title: body.title.clone(),
            year: body.year,
            poster_path: body.poster_path.clone(),
            state: "pending".into(),
            outcome: "active".into(),
            created_at: "2026-01-02T03:04:05.000Z".into(),
            ..TitleRequest::default()
        };
        if let Ok(mut all) = self.requests.lock() {
            if all.iter().any(|r| r.tmdb_id == body.tmdb_id && r.outcome == "active") {
                return Err(problem(409, "conflict"));
            }
            all.insert(0, request.clone());
        }
        Ok(request)
    }

    async fn cancel_request(&self, _origin: &str, auth: &Auth, id: &str) -> Result<TitleRequest> {
        self.check(auth)?;
        let mut all = self.requests.lock().map_err(|_| problem(500, "internal"))?;
        let request = all
            .iter_mut()
            .find(|r| r.id == id)
            .ok_or_else(|| problem(404, "not_found"))?;
        request.state = "cancelled".into();
        request.outcome = "cancelled".into();
        Ok(request.clone())
    }

    /// Two rows: a taste cluster with its own page, and a row without one.
    async fn discover(&self, _origin: &str, auth: &Auth) -> Result<RecommendationRowCollection> {
        self.check(auth)?;
        Ok(RecommendationRowCollection {
            items: vec![
                RecommendationRow {
                    row_type: "cluster".into(),
                    title: "Because you enjoy Drama".into(),
                    kind: Some("cluster".into()),
                    key: Some("0".into()),
                    items: vec![demo::series_card()],
                },
                RecommendationRow {
                    row_type: "popular".into(),
                    title: "Popular on this server".into(),
                    kind: None,
                    key: None,
                    items: vec![demo::series_card()],
                },
            ],
        })
    }

    async fn recommendation_section(
        &self,
        _origin: &str,
        auth: &Auth,
        kind: &str,
        key: Option<&str>,
    ) -> Result<RecommendationRow> {
        self.check(auth)?;
        if matches!(kind, "cluster" | "genre") && key.is_none() {
            return Err(problem(422, "validation_failed"));
        }
        Ok(RecommendationRow {
            row_type: kind.replace('-', "_"),
            title: "Because you enjoy Drama".into(),
            kind: Some(kind.to_owned()),
            key: key.map(str::to_owned),
            items: vec![demo::series_card()],
        })
    }

    async fn taste_profile(&self, _origin: &str, auth: &Auth) -> Result<TasteProfile> {
        self.check(auth)?;
        Ok(TasteProfile {
            top_genres: vec!["Drama".into()],
            favorite_directors: Vec::new(),
        })
    }

    /// One episode of the mock series on the first day of the window, and nothing for `trending`.
    async fn calendar(&self, _origin: &str, auth: &Auth, query: &CalendarQuery) -> Result<Calendar> {
        self.check(auth)?;
        if query.filter.as_deref() == Some("trending") {
            return Ok(Calendar::default());
        }
        let series = demo::series_card();
        Ok(Calendar {
            events: vec![CalendarDay {
                date: query.start.clone(),
                items: vec![CalendarEvent {
                    content_id: "s1-1-3".into(),
                    kind: "episode".into(),
                    title: series.title,
                    episode_title: Some("The Third One".into()),
                    series_id: Some(series.content_id),
                    season_number: Some(1),
                    episode_number: Some(3),
                    air_date: query.start.clone(),
                    air_time: Some("21:00".into()),
                    local_air_date: query.start.clone(),
                    badges: vec!["finale".into()],
                    ..CalendarEvent::default()
                }],
            }],
        })
    }

    async fn catalog_filters(&self, _origin: &str, auth: &Auth, _library_id: &str) -> Result<CatalogFilters> {
        self.check(auth)?;
        let mut genres: Vec<String> = self
            .visible_cards(auth)?
            .into_iter()
            .flat_map(|(_, c)| c.genres)
            .collect();
        genres.sort();
        genres.dedup();
        Ok(CatalogFilters {
            genres,
            content_ratings: vec!["PG".into(), "PG-13".into(), "R".into()],
            studios: vec!["Northlight Pictures".into()],
            original_languages: vec!["en".into(), "de".into()],
            ..CatalogFilters::default()
        })
    }
}

/// Minimal PNG encoder for the mock placeholder artwork (8-bit RGB, stored deflate blocks, no dependencies).
mod png {
    fn crc32(data: &[u8]) -> u32 {
        let mut crc = 0xFFFF_FFFFu32;
        for &b in data {
            crc ^= u32::from(b);
            for _ in 0..8 {
                crc = if crc & 1 == 1 {
                    (crc >> 1) ^ 0xEDB8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }

    fn adler32(data: &[u8]) -> u32 {
        let (mut a, mut b) = (1u32, 0u32);
        for &x in data {
            a = (a + u32::from(x)) % 65521;
            b = (b + a) % 65521;
        }
        (b << 16) | a
    }

    fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
        // Placeholder chunks are a few bytes, far below u32::MAX.
        out.extend_from_slice(&u32::try_from(data.len()).unwrap_or(0).to_be_bytes());
        let start = out.len();
        out.extend_from_slice(kind);
        out.extend_from_slice(data);
        let crc = crc32(&out[start..]);
        out.extend_from_slice(&crc.to_be_bytes());
    }

    /// `raw` holds the scanlines, each prefixed with its filter byte; it must be shorter than 64 KiB.
    pub fn encode_rgb(width: u32, height: u32, raw: &[u8]) -> Vec<u8> {
        let len = u16::try_from(raw.len()).unwrap_or(0);
        let mut zlib = vec![0x78, 0x01, 0x01];
        zlib.extend_from_slice(&len.to_le_bytes());
        zlib.extend_from_slice(&(!len).to_le_bytes());
        zlib.extend_from_slice(&raw[..usize::from(len)]);
        zlib.extend_from_slice(&adler32(&raw[..usize::from(len)]).to_be_bytes());
        let mut ihdr = Vec::with_capacity(13);
        ihdr.extend_from_slice(&width.to_be_bytes());
        ihdr.extend_from_slice(&height.to_be_bytes());
        ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
        let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
        chunk(&mut out, b"IHDR", &ihdr);
        chunk(&mut out, b"IDAT", &zlib);
        chunk(&mut out, b"IEND", &[]);
        out
    }

    #[cfg(test)]
    #[test]
    fn crc_matches_the_png_spec_vector() {
        // CRC of "IEND" with no data is the well-known AE426082.
        assert_eq!(crc32(b"IEND"), 0xAE42_6082);
        assert_eq!(adler32(b"Wikipedia"), 0x11E6_0398);
    }
}

/// A room snapshot as the room operations return it (`WatchTogetherRoomSnapshot`).
fn mock_room(room_id: &str, role: &str, mode: &str, selected: Option<(&str, &str)>) -> RoomGrant {
    let mut room = serde_json::json!({
        "room_id": room_id,
        "phase": if selected.is_some() { "playing" } else { "lobby" },
        "playback_state": if selected.is_some() { "waiting" } else { "idle" },
        "selection_mode": mode,
        "selection_revision": i64::from(selected.is_some()),
        "code": "MOCK42",
        "guest_control_policy": "host_only",
        "is_paused": true,
        "anchor_position_seconds": 0.0,
        "anchor_updated_at": "2026-11-17T12:00:00.000Z",
        "generation": 1,
        "member_count": 1,
        "host_connected": role == "host",
        "self_role": role,
        "self_can_control_transport": role == "host",
        "self_can_manage_room": role == "host",
        "self_ignore_wait": false,
    });
    if let Some((content, file)) = selected {
        room["selected_content_id"] = content.into();
        room["selected_file_id"] = file.into();
    }
    RoomGrant {
        room,
        room_access_token: Secret::new("mock-room-proof"),
    }
}
