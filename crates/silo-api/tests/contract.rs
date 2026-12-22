//! Contract tests (Phase 4): sanitized fixtures are checked against the upstream OpenAPI subset, then served from a
//! local mock server to the real `HttpSiloApi`, whose requests (method, path, headers, body) are checked against the
//! same subset.
#![allow(clippy::unwrap_used, clippy::expect_used)] // test code: a panic is the failure report

use granary_silo_api::api::{PageQuery, UserFlag};
use granary_silo_api::credentials::{CredentialStore, MemoryStore};
use granary_silo_api::device::{CLIENT_FAMILY, CLIENT_NAME, DEVICE_PLATFORM, DeviceIdentity};
use granary_silo_api::{ApiError, Auth, HttpSiloApi, ProfileAuth, Secret, Session, SiloApi, probe};
use serde_json::Value;
use std::sync::Arc;
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");

fn load(name: &str) -> Value {
    let text = std::fs::read_to_string(format!("{FIXTURES}/{name}")).expect("fixture");
    serde_json::from_str(&text).expect("fixture json")
}

fn subset() -> Value {
    load("openapi-subset.json")
}

/// Minimal JSON Schema check for the subset's vocabulary: `$ref`, `type` (incl. `["x","null"]`), `required`,
/// `properties`, `additionalProperties: false`, `items`, `enum`, `minLength`.
fn validate(value: &Value, schema: &Value, schemas: &Value, at: &str, errors: &mut Vec<String>) {
    if let Some(r) = schema.get("$ref").and_then(Value::as_str) {
        let name = r.trim_start_matches("#/components/schemas/");
        let target = &schemas[name];
        assert!(!target.is_null(), "unknown schema {name}");
        return validate(value, target, schemas, at, errors);
    }
    if let Some(t) = schema.get("type") {
        let types: Vec<&str> = match t {
            Value::String(s) => vec![s.as_str()],
            Value::Array(a) => a.iter().filter_map(Value::as_str).collect(),
            _ => vec![],
        };
        let ok = types.iter().any(|t| match *t {
            "string" => value.is_string(),
            "integer" => value.is_i64() || value.is_u64(),
            "number" => value.is_number(),
            "boolean" => value.is_boolean(),
            "array" => value.is_array(),
            "object" => value.is_object(),
            "null" => value.is_null(),
            _ => false,
        });
        if !ok {
            errors.push(format!("{at}: expected {types:?}, got {value}"));
            return;
        }
    }
    if let (Some(e), false) = (schema.get("enum").and_then(Value::as_array), value.is_null())
        && !e.contains(value)
    {
        errors.push(format!("{at}: {value} not in enum {e:?}"));
    }
    if let (Some(min), Some(s)) = (schema.get("minLength").and_then(Value::as_u64), value.as_str())
        && (s.chars().count() as u64) < min
    {
        errors.push(format!("{at}: shorter than {min}"));
    }
    if let Some(obj) = value.as_object() {
        let props = schema.get("properties").and_then(Value::as_object);
        for req in schema.get("required").and_then(Value::as_array).into_iter().flatten() {
            let req = req.as_str().unwrap_or_default();
            if !obj.contains_key(req) {
                errors.push(format!("{at}: missing required `{req}`"));
            }
        }
        for (k, v) in obj {
            match props.and_then(|p| p.get(k)) {
                Some(s) => validate(v, s, schemas, &format!("{at}.{k}"), errors),
                None if schema.get("additionalProperties") == Some(&Value::Bool(false)) => {
                    errors.push(format!("{at}: unknown property `{k}`"))
                }
                None => {}
            }
        }
    }
    if let (Some(items), Some(arr)) = (schema.get("items"), value.as_array()) {
        for (i, v) in arr.iter().enumerate() {
            validate(v, items, schemas, &format!("{at}[{i}]"), errors);
        }
    }
}

fn assert_valid(value: &Value, schema: &Value, what: &str) {
    let s = subset();
    let mut errors = Vec::new();
    validate(value, schema, &s["schemas"], what, &mut errors);
    assert!(
        errors.is_empty(),
        "{what} violates the contract:\n{}",
        errors.join("\n")
    );
}

fn op(id: &str) -> Value {
    subset()["operations"][id].clone()
}

/// (operationId, status, fixture)
const RESPONSES: &[(&str, &str, &str)] = &[
    ("getSystemInfo", "200", "system_info.json"),
    ("getServerIdentity", "200", "server_identity.json"),
    ("login", "200", "token_pair.json"),
    ("refreshSession", "200", "refreshed_tokens.json"),
    ("getCurrentUser", "200", "account.json"),
    ("listProfiles", "200", "profiles.json"),
    ("verifyProfilePIN", "200", "profile_verification.json"),
    ("listUserLibraries", "200", "user_libraries.json"),
    ("login", "401", "problem_invalid_token.json"),
    ("listUserLibraries", "403", "problem_profile_verification_required.json"),
    ("refreshSession", "503", "problem_dependency_unavailable.json"),
    // Phase 5 (generated by scripts/gen-catalog-fixtures.mjs)
    ("listHomeSections", "200", "home_sections.json"),
    ("listCatalogItems", "200", "catalog_browse.json"),
    ("getCatalogItem", "200", "catalog_item.json"),
    ("listSeriesSeasons", "200", "series_seasons.json"),
    ("listSeasonEpisodes", "200", "season_episodes.json"),
    ("getWatchState", "200", "watch_detail.json"),
    // Phase 6: upstream's own playback fixtures (contracts/api/v2/fixtures@6791aac)
    (
        "getPlaybackCapabilities",
        "200",
        "upstream_playback_capability_available.json",
    ),
    ("startPlayback", "201", "upstream_playback_start_opaque_ids.json"),
    ("startPlayback", "409", "upstream_playback_installation_changed.json"),
    (
        "updatePlaybackProgress",
        "200",
        "upstream_playback_progress_applied.json",
    ),
    ("updatePlaybackProgress", "200", "upstream_playback_progress_stale.json"),
    (
        "updatePlaybackProgress",
        "409",
        "upstream_playback_progress_conflict.json",
    ),
    ("stopPlayback", "200", "upstream_playback_stop_completed.json"),
    ("stopPlayback", "200", "upstream_playback_stop_replayed.json"),
    ("replanPlayback", "200", "upstream_playback_replan_reanchored.json"),
    ("getWatchTrickplay", "200", "upstream_get_watch_trickplay_ok.json"),
    ("createEventsSocketTicket", "200", "upstream_events_socket_ticket.json"),
    // 0.2: people, library tabs, similar titles, filters
    ("getPerson", "200", "person.json"),
    ("listLibrarySections", "200", "home_sections.json"),
    ("getLibraryCollections", "200", "library_collections.json"),
    ("getLibraryCollectionItems", "200", "catalog_item_collection.json"),
    ("listSimilar", "200", "catalog_item_collection.json"),
    ("getCatalogFilters", "200", "catalog_filters.json"),
];

/// 0.2 profile flags: (operationId, flag, on). Each answers `204` with no body.
const FLAG_OPS: &[(&str, UserFlag, bool)] = &[
    ("addFavorite", UserFlag::Favorite, true),
    ("deleteFavorite", UserFlag::Favorite, false),
    ("addToWatchlist", UserFlag::Watchlist, true),
    ("deleteWatchlistEntry", UserFlag::Watchlist, false),
    ("markWatched", UserFlag::Watched, true),
    ("unmarkWatched", UserFlag::Watched, false),
    ("markNotInterested", UserFlag::NotInterested, true),
    ("unmarkNotInterested", UserFlag::NotInterested, false),
];

/// Phase 6 operations, served by `http_client_speaks_the_playback_contract`.
const PLAYBACK_OPS: &[&str] = &[
    "getPlaybackCapabilities",
    "startPlayback",
    "updatePlaybackProgress",
    "stopPlayback",
    "replanPlayback",
    "getWatchTrickplay",
    "createEventsSocketTicket",
];

/// Phase 5 operations served to the catalog contract test.
const CATALOG_OPS: &[&str] = &[
    "listHomeSections",
    "listCatalogItems",
    "getCatalogItem",
    "listSeriesSeasons",
    "listSeasonEpisodes",
    "getWatchState",
];

#[test]
fn fixtures_match_the_upstream_schemas() {
    for (id, status, fixture) in RESPONSES {
        let schema = op(id)["responses"][status]["schema"].clone();
        assert!(!schema.is_null(), "{id} has no {status} response in the subset");
        assert_valid(&load(fixture), &schema, &format!("{fixture} ({id} {status})"));
    }
}

#[test]
fn validator_rejects_contract_violations() {
    let schema = op("getServerIdentity")["responses"]["200"]["schema"].clone();
    let s = subset();
    let mut errors = Vec::new();
    validate(
        &serde_json::json!({"server_id": 5, "extra": true}),
        &schema,
        &s["schemas"],
        "x",
        &mut errors,
    );
    assert_eq!(errors.len(), 2, "{errors:?}");
}

fn device() -> DeviceIdentity {
    DeviceIdentity::fixed("8a1e5c2b-0d3f-4e7a-9b6c-1f2e3d4c5b6a")
}

fn json(fixture: &str, status: u16) -> ResponseTemplate {
    let ct = if status >= 400 {
        "application/problem+json"
    } else {
        "application/json"
    };
    ResponseTemplate::new(status).set_body_raw(serde_json::to_vec(&load(fixture)).unwrap(), ct)
}

/// Mount the fixture for `id` at the subset's method + path (path parameters filled from `params`).
async fn mount(server: &MockServer, id: &str, status: u16, fixture: &str, params: &[(&str, &str)]) {
    let o = op(id);
    let mut p = o["path"].as_str().unwrap().to_owned();
    for (k, v) in params {
        p = p.replace(&format!("{{{k}}}"), v);
    }
    Mock::given(method(o["method"].as_str().unwrap()))
        .and(path(p))
        .and(header("X-Silo-Device-Id", device().id.as_str()))
        .and(header("X-Silo-Client", CLIENT_NAME))
        .and(header("X-Silo-Client-Family", CLIENT_FAMILY))
        .and(header("X-Silo-Device-Platform", DEVICE_PLATFORM))
        .respond_with(json(fixture, status))
        .mount(server)
        .await;
}

fn auth(profile: Option<(&str, Option<&str>)>) -> Auth {
    Auth {
        access: Secret::new("fixture-access-1"),
        profile: profile.map(|(id, t)| ProfileAuth {
            id: id.into(),
            token: t.map(Secret::new),
        }),
    }
}

#[tokio::test]
async fn http_client_speaks_the_contract() {
    let server = MockServer::start().await;
    for (id, status, fixture) in RESPONSES
        .iter()
        .filter(|r| r.1 == "200" && !CATALOG_OPS.contains(&r.0) && !PLAYBACK_OPS.contains(&r.0))
    {
        mount(&server, id, status.parse().unwrap(), fixture, &[("id", "2")]).await;
    }
    Mock::given(method("POST"))
        .and(path("/api/v2/auth/logout"))
        .respond_with(ResponseTemplate::new(204))
        .mount(&server)
        .await;
    let api = HttpSiloApi::new(device()).unwrap();
    let o = server.uri();

    let info = api.system_info(&o).await.unwrap();
    assert_eq!(info.api_major, 2);
    assert_eq!(
        api.server_identity(&o).await.unwrap().server_id,
        "3f2a9d5e-6b1c-4c7e-9a0d-2f4b8c1e7a35"
    );
    let pair = api.login(&o, "alice", &Secret::new("pw")).await.unwrap();
    assert_eq!((pair.user.username.as_str(), pair.expires_in), ("alice", 28800));
    let r = api.refresh(&o, &pair.refresh_token).await.unwrap();
    assert_eq!(r.refresh_token.expose(), "fixture-refresh-2");
    assert_eq!(api.current_user(&o, &auth(None)).await.unwrap().id, "1");
    let profiles = api.list_profiles(&o, &auth(None)).await.unwrap();
    assert_eq!(profiles.items.len(), 2);
    assert!(profiles.items[1].has_pin && profiles.items[1].is_child);
    let v = api
        .verify_profile_pin(&o, &auth(None), "2", &Secret::new("1234"))
        .await
        .unwrap();
    assert!(v.valid && v.profile_token.is_some());
    let libs = api
        .list_user_libraries(&o, &auth(Some(("2", Some("pvt_fixture")))))
        .await
        .unwrap();
    assert_eq!(
        libs.iter().map(|l| l.kind.as_str()).collect::<Vec<_>>(),
        ["movies", "series"]
    );
    api.logout(&o, &auth(None)).await.unwrap();

    // Every request: known operation, bearer only where the contract has security, bodies match request schemas.
    let s = subset();
    for req in server.received_requests().await.unwrap() {
        let (m, p) = (req.method.as_str().to_owned(), req.url.path().to_owned());
        let (id, o) = s["operations"]
            .as_object()
            .unwrap()
            .iter()
            .find(|(_, o)| {
                let tpl = o["path"].as_str().unwrap().replace("{id}", "2");
                o["method"] == m && tpl == p
            })
            .unwrap_or_else(|| panic!("request {m} {p} is not a documented operation"));
        let bearer = req
            .headers
            .get("authorization")
            .map(|v| v.to_str().unwrap_or_default().to_owned());
        assert_eq!(
            bearer.is_some(),
            !o["security"].is_null(),
            "{id}: bearer only on secured operations"
        );
        if let Some(b) = bearer {
            assert_eq!(b, "Bearer fixture-access-1");
        }
        if !o["requestBody"].is_null() {
            let body: Value = serde_json::from_slice(&req.body).unwrap();
            assert_valid(&body, &o["requestBody"], &format!("{id} request body"));
        }
        if p.ends_with("/user/libraries") {
            assert_eq!(req.headers.get("x-profile-id").unwrap(), "2");
            assert_eq!(req.headers.get("x-profile-token").unwrap(), "pvt_fixture");
        }
    }
}

#[tokio::test]
async fn http_client_speaks_the_catalog_contract() {
    use granary_silo_api::catalog::CatalogQuery;
    let server = MockServer::start().await;
    for (id, status, fixture) in RESPONSES.iter().filter(|r| CATALOG_OPS.contains(&r.0)) {
        mount(
            &server,
            id,
            status.parse().unwrap(),
            fixture,
            &[("id", "m1"), ("num", "1")],
        )
        .await;
    }
    Mock::given(method("GET"))
        .and(path("/api/v2/artwork/poster-m1"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(b"\x89PNG".to_vec(), "image/png"))
        .mount(&server)
        .await;
    let api = HttpSiloApi::new(device()).unwrap();
    let o = server.uri();
    let a = auth(Some(("2", Some("pvt_fixture"))));

    let sections = api.home_sections(&o, &a).await.unwrap();
    assert_eq!(sections.sections[0].items[0].content_id, "m1");
    let query = CatalogQuery {
        library_id: Some("lib-1".into()),
        q: Some("north".into()),
        kind: Some("video_with_episodes".into()),
        sort: Some("title".into()),
        cursor: Some("cursor-1".into()),
        limit: Some(60),
        ..CatalogQuery::default()
    };
    let page = api.catalog_browse(&o, &a, &query).await.unwrap();
    assert_eq!(page.page.and_then(|p| p.next_cursor).as_deref(), Some("cursor-2"));
    let detail = api.catalog_item(&o, &a, "m1").await.unwrap();
    assert_eq!(detail.versions[0].duration_seconds, 7080);
    assert_eq!(detail.versions[0].subtitle_tracks[1].index, Some(3));
    assert_eq!(api.series_seasons(&o, &a, "m1").await.unwrap().items.len(), 1);
    assert_eq!(api.season_episodes(&o, &a, "m1", 1).await.unwrap().items.len(), 3);
    let watch = api.watch_state(&o, &a, "m1").await.unwrap();
    assert_eq!(watch.versions[0].duration_seconds, 7080);
    assert_eq!(watch.effective_subtitle_mode.as_deref(), Some("forced_only"));
    let img = api
        .fetch_image(&format!("{o}/api/v2/artwork/poster-m1?exp=1&sig=a"))
        .await
        .unwrap();
    assert_eq!(img.content_type, "image/png");

    let s = subset();
    for req in server.received_requests().await.unwrap() {
        let (m, p) = (req.method.as_str().to_owned(), req.url.path().to_owned());
        let (id, o) = s["operations"]
            .as_object()
            .unwrap()
            .iter()
            .find(|(_, o)| {
                let tpl = o["path"]
                    .as_str()
                    .unwrap()
                    .replace("{id}", "m1")
                    .replace("{num}", "1")
                    .replace("{key}", "poster-m1");
                o["method"] == m && tpl == p
            })
            .unwrap_or_else(|| panic!("request {m} {p} is not a documented operation"));
        let has = |h: &str| req.headers.get(h).is_some();
        if id == "getArtwork" {
            // Presigned: no credential and no device identity may travel with an image request.
            for h in ["authorization", "x-profile-id", "x-profile-token", "x-silo-device-id"] {
                assert!(!has(h), "artwork request carries {h}");
            }
            continue;
        }
        assert_eq!(req.headers.get("authorization").unwrap(), "Bearer fixture-access-1");
        assert_eq!(req.headers.get("x-profile-id").unwrap(), "2", "{id}: profile-scoped");
        assert_eq!(req.headers.get("x-profile-token").unwrap(), "pvt_fixture");
        // Every query parameter sent is documented for the operation.
        let documented: Vec<&str> = o["params"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|p| p["in"] == "query")
            .filter_map(|p| p["name"].as_str())
            .collect();
        for (k, _) in req.url.query_pairs() {
            assert!(
                documented.contains(&k.as_ref()),
                "{id}: undocumented query parameter {k}"
            );
        }
        if id == "listCatalogItems" {
            let q: Vec<(String, String)> = req.url.query_pairs().map(|(k, v)| (k.into(), v.into())).collect();
            assert!(q.contains(&("type".into(), "video_with_episodes".into())));
            assert!(q.contains(&("library_id".into(), "lib-1".into())));
        }
    }
}

/// One-shot HTTP/1.1 server on a plain thread that answers with a chunked body (no Content-Length).
fn chunked_server(content_type: &'static str, total: usize) -> String {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        let Ok((mut sock, _)) = listener.accept() else { return };
        let mut buf = [0u8; 4096];
        let _ = sock.read(&mut buf);
        let head = format!("HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nTransfer-Encoding: chunked\r\n\r\n");
        if sock.write_all(head.as_bytes()).is_err() {
            return;
        }
        let chunk = vec![0u8; 1024 * 1024];
        let mut sent = 0;
        while sent < total {
            let n = chunk.len().min(total - sent);
            let frame = [format!("{n:x}\r\n").as_bytes(), &chunk[..n], b"\r\n"].concat();
            // The client hangs up once it has seen enough: that is the behaviour under test.
            if sock.write_all(&frame).is_err() {
                return;
            }
            sent += n;
        }
        let _ = sock.write_all(b"0\r\n\r\n");
    });
    format!("http://{addr}/api/v2/artwork/big")
}

#[tokio::test]
async fn artwork_is_capped_without_content_length_and_must_be_raster() {
    use granary_silo_api::api::MAX_IMAGE_BYTES;
    let api = HttpSiloApi::new(device()).unwrap();
    // 64 MiB streamed without Content-Length: refused once the 16 MiB cap is crossed, not buffered whole.
    let err = api
        .fetch_image(&chunked_server("image/jpeg", 4 * MAX_IMAGE_BYTES))
        .await
        .unwrap_err();
    assert!(
        matches!(err, ApiError::BadArtworkUrl(ref m) if m.contains("too large")),
        "{err:?}"
    );
    // A small chunked body is read completely.
    let ok = api.fetch_image(&chunked_server("image/png", 3000)).await.unwrap();
    assert_eq!((ok.content_type.as_str(), ok.bytes.len()), ("image/png", 3000));
    // SVG can carry script: never accepted, whatever the transfer encoding.
    let svg = api.fetch_image(&chunked_server("image/svg+xml", 10)).await.unwrap_err();
    assert!(matches!(svg, ApiError::BadArtworkUrl(_)), "{svg:?}");
}

#[tokio::test]
async fn http_errors_are_mapped() {
    let server = MockServer::start().await;
    mount(&server, "login", 401, "problem_invalid_token.json", &[]).await;
    mount(
        &server,
        "listUserLibraries",
        403,
        "problem_profile_verification_required.json",
        &[],
    )
    .await;
    Mock::given(method("POST"))
        .and(path("/api/v2/auth/refresh"))
        .respond_with(json("problem_dependency_unavailable.json", 503).insert_header("Retry-After", "5"))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v2/account/me"))
        .respond_with(
            ResponseTemplate::new(307).insert_header("Location", "https://elsewhere.example/api/v2/account/me"),
        )
        .mount(&server)
        .await;
    let api = HttpSiloApi::new(device()).unwrap();
    let o = server.uri();

    assert!(matches!(
        api.login(&o, "alice", &Secret::new("bad")).await,
        Err(ApiError::InvalidCredentials)
    ));
    let e = api.list_user_libraries(&o, &auth(Some(("2", None)))).await.unwrap_err();
    assert_eq!(e.problem_id(), Some("profile_verification_required"));
    let e = api.refresh(&o, &Secret::new("r")).await.unwrap_err();
    assert!(
        matches!(
            e,
            ApiError::Http {
                status: 503,
                retry_after: Some(5),
                ..
            }
        ),
        "{e:?}"
    );
    assert_eq!(e.code(), "unavailable");
    // Redirects are never followed, so credentials cannot reach another origin.
    let e = api.current_user(&o, &auth(None)).await.unwrap_err();
    assert!(
        matches!(&e, ApiError::Redirected { location } if location.starts_with("https://elsewhere")),
        "{e:?}"
    );
    assert_eq!(
        server
            .received_requests()
            .await
            .unwrap()
            .iter()
            .filter(|r| r.url.path() == "/api/v2/account/me")
            .count(),
        1
    );
}

#[tokio::test]
async fn probe_rejects_non_silo_servers() {
    let server = MockServer::start().await;
    let api = HttpSiloApi::new(device()).unwrap();
    // Nothing mounted: 404 for /api/v2/system/info.
    assert!(matches!(
        probe(&api, &server.uri()).await,
        Err(ApiError::NotSilo { status: 404 })
    ));
    Mock::given(method("GET"))
        .and(path("/api/v2/system/info"))
        .respond_with(ResponseTemplate::new(200).set_body_raw("<html>router login</html>", "text/html"))
        .mount(&server)
        .await;
    assert!(matches!(
        probe(&api, &server.uri()).await,
        Err(ApiError::NotSilo { status: 200 })
    ));
    // Nothing listening.
    let e = probe(&api, "http://127.0.0.1:9").await.unwrap_err();
    assert!(matches!(e, ApiError::Unreachable(_) | ApiError::Timeout), "{e:?}");
}

#[tokio::test]
async fn probe_reports_a_real_v2_server() {
    let server = MockServer::start().await;
    mount(&server, "getSystemInfo", 200, "system_info.json", &[]).await;
    mount(&server, "getServerIdentity", 200, "server_identity.json", &[]).await;
    let api = HttpSiloApi::new(device()).unwrap();
    let p = probe(&api, &server.uri()).await.unwrap();
    assert!(p.insecure && !p.untested);
    assert_eq!(p.info.server_version, "1.0.0-dev");
}

#[tokio::test]
async fn session_refreshes_on_401_and_retries_once() {
    let server = MockServer::start().await;
    mount(&server, "login", 200, "token_pair.json", &[]).await;
    mount(&server, "refreshSession", 200, "refreshed_tokens.json", &[]).await;
    // The first access token is rejected, the refreshed one accepted.
    Mock::given(method("GET"))
        .and(path("/api/v2/account/me"))
        .and(header("Authorization", "Bearer fixture-access-1"))
        .respond_with(json("problem_invalid_token.json", 401))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v2/account/me"))
        .and(header("Authorization", "Bearer fixture-access-2"))
        .respond_with(json("account.json", 200))
        .mount(&server)
        .await;
    let api: Arc<dyn SiloApi> = Arc::new(HttpSiloApi::new(device()).unwrap());
    let store = Arc::new(MemoryStore::default());
    let (session, _) = Session::login(api, store.clone(), &server.uri(), "srv", "alice", &Secret::new("pw"))
        .await
        .unwrap();
    assert_eq!(session.current_user().await.unwrap().username, "alice");
    assert_eq!(
        store.get("srv/1").unwrap().unwrap().expose(),
        "fixture-refresh-2",
        "rotated token persisted"
    );
    let refreshes = server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.url.path() == "/api/v2/auth/refresh")
        .count();
    assert_eq!(refreshes, 1);
}

// ---------------------------------------------------------------------------------------------------------------
// Phase 6: playback protocol v3 and the media relay

use granary_silo_api::caps::{HardwareDecoders, OutputFacts, client_capabilities, client_features, playback_context};
use granary_silo_api::media::MediaRequest;
use granary_silo_api::playback::*;

const SESSION: &str = "11111111-1111-4111-8111-111111111111";

fn schema_of(name: &str) -> Value {
    serde_json::json!({ "$ref": format!("#/components/schemas/{name}") })
}

fn granary_start_body(caps: &PlaybackCapabilities) -> PlaybackStartBody {
    PlaybackStartBody {
        installation_id: caps.installation_id.clone().unwrap(),
        protocol_version: PROTOCOL_VERSION,
        client_features: client_features(caps),
        file_id: "42".into(),
        profile_id: "p-primary".into(),
        playback_attempt_id: mint_id(),
        quality_preference: "auto".into(),
        subtitle_fidelity_preference: "preserve".into(),
        client_capabilities: client_capabilities(&HardwareDecoders {
            codecs: vec!["h264".into(), "hevc".into()],
            ten_bit: vec!["hevc".into()],
        }),
        client_playback_context: playback_context(
            "0.1.0",
            "10.0.26200",
            &OutputFacts {
                display_id: Some(r"\\.\DISPLAY1".into()),
                hdr_active: Some(true),
                hdr_switchable: false,
            },
        ),
        start_position: Some(12.5),
        audio_track_index: Some(0),
        subtitle_track_index: None,
        allow_alternate_versions: Some(false),
        progress_persistence: None,
        bandwidth: BandwidthFields::default(),
    }
}

#[test]
fn upstream_playback_fixtures_decode_with_granary_types() {
    let caps: PlaybackCapabilities =
        serde_json::from_value(load("upstream_playback_capability_available.json")).unwrap();
    assert!(caps.allowed && caps.protocol_versions.contains(&PROTOCOL_VERSION));
    assert!(caps.installation_id.is_some());
    for fixture in [
        "upstream_playback_start_opaque_ids.json",
        "upstream_playback_replan_reanchored.json",
    ] {
        let d: PlaybackDecision = serde_json::from_value(load(fixture)).unwrap();
        let (sid, plan) = d.playable().unwrap_or_else(|| panic!("{fixture} not playable"));
        assert_eq!(sid, SESSION);
        assert!(plan.plan_attempt_key.starts_with("v3:"));
        assert!(!plan.stream.url.is_empty());
        assert!(plan.timeline.player_start_seconds >= 0.0);
    }
    for (fixture, outcome) in [
        ("upstream_playback_progress_applied.json", "applied"),
        ("upstream_playback_progress_stale.json", "stale_sample"),
        ("upstream_playback_stop_completed.json", "stopped"),
        ("upstream_playback_stop_replayed.json", "replayed"),
    ] {
        let m: PlaybackMutation = serde_json::from_value(load(fixture)).unwrap();
        assert_eq!(m.outcome, outcome);
        assert_eq!(m.accepted.map(|a| a.sequence), Some(42));
    }
    let t: WatchTrickplay = serde_json::from_value(load("upstream_get_watch_trickplay_ok.json")).unwrap();
    assert!(t.tile_columns > 0 && !t.sheets.is_empty());
    let e: EventsSocketTicket = serde_json::from_value(load("upstream_events_socket_ticket.json")).unwrap();
    assert_eq!(e.protocol, "silo.events.v2");
}

#[test]
fn granary_playback_request_bodies_match_the_upstream_schemas() {
    let caps: PlaybackCapabilities =
        serde_json::from_value(load("upstream_playback_capability_available.json")).unwrap();
    let start = granary_start_body(&caps);
    assert_valid(
        &serde_json::to_value(&start).unwrap(),
        &schema_of("PlaybackStartBody"),
        "start body",
    );
    // Unknown output HDR state is valid too.
    let unknown = PlaybackStartBody {
        client_playback_context: playback_context("0.1.0", "10", &OutputFacts::default()),
        ..start.clone()
    };
    assert_valid(
        &serde_json::to_value(&unknown).unwrap(),
        &schema_of("PlaybackStartBody"),
        "start body (unknown HDR)",
    );
    let progress = PlaybackProgressBody {
        installation_id: start.installation_id.clone(),
        sequence: 1,
        position: 12.5,
        is_paused: false,
    };
    assert_valid(
        &serde_json::to_value(&progress).unwrap(),
        &schema_of("PlaybackProgressBody"),
        "progress body",
    );
    for stop in [
        PlaybackStopBody {
            installation_id: start.installation_id.clone(),
            stop_id: mint_id(),
            sequence: Some(2),
            position: Some(20.0),
            is_paused: Some(true),
        },
        PlaybackStopBody {
            installation_id: start.installation_id.clone(),
            stop_id: mint_id(),
            sequence: None,
            position: None,
            is_paused: None,
        },
    ] {
        assert_valid(
            &serde_json::to_value(&stop).unwrap(),
            &schema_of("PlaybackStopBody"),
            "stop body",
        );
    }
    let replan = PlaybackReplanBody {
        installation_id: start.installation_id.clone(),
        protocol_version: PROTOCOL_VERSION,
        operation: "track_change".into(),
        playback_attempt_id: start.playback_attempt_id.clone(),
        replan_request_id: mint_id(),
        failed_plan_id: "plan:478677870860e5e5108c18bff749b34b".into(),
        plan_attempt_id: mint_id(),
        plan_attempt_key: "v3:f0144c47fa349e3e".into(),
        attempted_plan_keys: vec!["v3:f0144c47fa349e3e".into()],
        attempt_count: 1,
        quality_preference: "auto".into(),
        position_seconds: 30.0,
        selected_tracks: SelectedTracks {
            audio: Some(TrackIdentity {
                id: "file:42:audio:1".into(),
                index: Some(1),
            }),
            subtitle: None,
        },
        client_capabilities: start.client_capabilities.clone(),
        client_playback_context: start.client_playback_context.clone(),
        client_features: start.client_features.clone(),
        failure: None,
        bandwidth: BandwidthFields::default(),
    };
    assert_valid(
        &serde_json::to_value(&replan).unwrap(),
        &schema_of("PlaybackReplanBody"),
        "replan body",
    );
    // The buffering-quality members (`buffering_quality_v1`): a lowering after buffering, a Restore quality, and a
    // capped start that ignores the learned limit (`never` mode).
    let features = vec!["playback_plan_v3".to_owned(), BUFFERING_QUALITY_FEATURE.to_owned()];
    let lowering = BandwidthFields {
        cap_kbps: None,
        estimate_kbps: Some(44_100),
        estimate_source: Some("observed_rebuffer".into()),
        observed_kbps: Some(30_000),
        learned_limit: None,
    };
    let quality = PlaybackReplanBody {
        operation: "quality_change".into(),
        client_features: features.clone(),
        bandwidth: lowering.for_features(&features),
        ..replan.clone()
    };
    let v = serde_json::to_value(&quality).unwrap();
    assert_eq!(v["bandwidth_estimate_kbps"], 44_100);
    assert_eq!(v["bandwidth_estimate_source"], "observed_rebuffer");
    assert_eq!(v["observed_throughput_kbps"], 30_000);
    assert_valid(&v, &schema_of("PlaybackReplanBody"), "quality-change replan body");
    let restore = PlaybackReplanBody {
        bandwidth: BandwidthFields {
            learned_limit: Some("clear".into()),
            ..BandwidthFields::default()
        }
        .for_features(&features),
        ..quality.clone()
    };
    assert_valid(
        &serde_json::to_value(&restore).unwrap(),
        &schema_of("PlaybackReplanBody"),
        "restore replan body",
    );
    let capped = PlaybackStartBody {
        client_features: features.clone(),
        quality_preference: "720p-medium".into(),
        bandwidth: BandwidthFields {
            cap_kbps: Some(8_000),
            learned_limit: Some("ignore".into()),
            ..BandwidthFields::default()
        }
        .for_features(&features),
        ..start.clone()
    };
    let v = serde_json::to_value(&capped).unwrap();
    assert_eq!(
        (v["bandwidth_cap_kbps"].as_i64(), v["learned_limit"].as_str()),
        (Some(8_000), Some("ignore"))
    );
    assert_valid(&v, &schema_of("PlaybackStartBody"), "capped start body");
    // Without the feature the server refuses these members, so they are not sent; the estimate itself still is.
    let plain = lowering.for_features(&["playback_plan_v3".to_owned()]);
    assert_eq!(
        (plain.estimate_kbps, plain.estimate_source, plain.observed_kbps),
        (Some(44_100), None, None)
    );
}

#[test]
fn quality_fields_of_upstream_plans_decode() {
    // `playback-protocol-v3.md` §10 @749db96a: the menu, the active rung, the recipe's delivered size and bitrate.
    let plan: PlaybackPlan = serde_json::from_value(serde_json::json!({
        "plan_id": "plan:1",
        "plan_attempt_key": "v3:1",
        "delivery": "server_transcode_hls",
        "decision_reason": "quality_bandwidth_limit",
        "available_qualities": [
            {"label": "1080p-high", "display_name": "1080p High", "height": 1080, "bitrate_kbps": 10000, "preserves_source": false},
            {"label": "720p-medium", "display_name": "720p Medium", "height": 720, "bitrate_kbps": 2000, "preserves_source": false}
        ],
        "active_quality": "720p-medium",
        "effective_recipe": {"video_codec": "h264", "audio_codec": "aac", "dynamic_range": "sdr", "bitrate_kbps": 2000, "width": 1280, "height": 720},
        "bandwidth_limit": {"kbps": 3000, "source": "observed_rebuffer", "expires_at": "2026-11-19T12:00:00.000Z"},
        "transformations": [{"name": "video_to_h264", "executor": "server", "recipe_version": "2", "validated_claims": []}],
        "source": {"media_file_id": "42", "width": 3840, "height": 2160, "bitrate_kbps": 25200, "dynamic_range": "hdr10"}
    }))
    .unwrap();
    assert_eq!(plan.delivered_kbps(), Some(2000));
    assert_eq!(plan.active_quality.as_deref(), Some("720p-medium"));
    assert_eq!(plan.bandwidth_limit.as_ref().map(|l| l.kbps), Some(3000));
    let d = plan.delivered();
    assert_eq!((d.width, d.height, d.bitrate_kbps), (Some(1280), Some(720), Some(2000)));
    assert_eq!(plan.transformations[0].name, "video_to_h264");
}

#[tokio::test]
async fn settings_and_connection_requests_follow_the_contract() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v2/settings/values/effective"))
        .and(wiremock::matchers::query_param("keys", "playback.preferred_quality"))
        .and(header("X-Profile-Id", "7"))
        .respond_with(json("list_effective_settings_ok.json", 200))
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path("/api/v2/settings/values/playback.max_bitrate_kbps"))
        .and(wiremock::matchers::query_param("scope", "profile_device"))
        .and(wiremock::matchers::body_json(serde_json::json!({ "value": 8000 })))
        .respond_with(json("update_setting_value_ok.json", 200))
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path("/api/v2/settings/values/playback.preferred_quality"))
        .and(wiremock::matchers::query_param("scope", "profile_device"))
        .respond_with(ResponseTemplate::new(204))
        .mount(&server)
        .await;
    // `getPlaybackConnection` has no upstream fixture: the body is the design document's example.
    Mock::given(method("GET"))
        .and(path("/api/v2/playback/connection"))
        .and(header("X-Silo-Device-Id", device().id.as_str()))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "connection": "remote",
            "probe": { "kbps": 48000, "lower_bound": false, "measured_at": "2026-10-17T19:02:11Z", "transport": "wifi" },
            "playback_sample": { "kbps": 51200, "measured_at": "2026-10-18T20:14:03Z" },
            "learned_limit": { "kbps": 44100, "observed_at": "2026-10-18T16:21:40Z", "expires_at": "2026-10-19T16:21:40Z" },
            "auto_budget_kbps": 35280
        })))
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path("/api/v2/playback/connection/learned-limit"))
        .and(header("X-Silo-Device-Id", device().id.as_str()))
        .respond_with(ResponseTemplate::new(204))
        .mount(&server)
        .await;
    let api = HttpSiloApi::new(device()).unwrap();
    let a = auth(Some(("7", None)));
    let o = server.uri();
    let set = api
        .settings_effective(&o, &a, &["ui.theme", "playback.preferred_quality"])
        .await
        .unwrap();
    assert_eq!(set.items[1].key, "playback.preferred_quality");
    assert_eq!(
        (set.items[1].value.as_str(), set.items[1].source.as_str()),
        (Some("auto"), "default")
    );
    api.setting_set(
        &o,
        &a,
        "playback.max_bitrate_kbps",
        "profile_device",
        &serde_json::json!(8000),
    )
    .await
    .unwrap();
    api.setting_delete(&o, &a, "playback.preferred_quality", "profile_device")
        .await
        .unwrap();
    let c = api.playback_connection(&o, &a).await.unwrap();
    assert_eq!(c.learned_limit.map(|l| l.kbps), Some(44_100));
    assert_eq!(
        (c.auto_budget_kbps, c.probe.map(|p| p.kbps)),
        (Some(35_280), Some(48_000))
    );
    api.playback_learned_limit_reset(&o, &a).await.unwrap();
    // A key this server does not define is a validation failure, not an omission.
    let unknown = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v2/settings/values/effective"))
        .respond_with(json("list_effective_settings_unknown_key.json", 422))
        .mount(&unknown)
        .await;
    let e = api
        .settings_effective(&unknown.uri(), &a, &["playback.buffering_quality_mode"])
        .await
        .unwrap_err();
    assert_eq!(e.status(), Some(422));
}

#[tokio::test]
async fn http_client_speaks_the_playback_contract() {
    let server = MockServer::start().await;
    for (id, status, fixture) in RESPONSES.iter().filter(|r| {
        PLAYBACK_OPS.contains(&r.0)
            && (r.1 == "200" || r.1 == "201")
            && !r.2.contains("stale")
            && !r.2.contains("replayed")
    }) {
        mount(
            &server,
            id,
            status.parse().unwrap(),
            fixture,
            &[("session_id", SESSION), ("id", "42")],
        )
        .await;
    }
    let api = HttpSiloApi::new(device()).unwrap();
    let o = server.uri();
    let a = auth(Some(("p-primary", None)));
    let caps = api.playback_capabilities(&o, &a).await.unwrap();
    let start = granary_start_body(&caps);
    let d = api.start_playback(&o, &a, &start).await.unwrap();
    assert_eq!(d.session_id.as_deref(), Some(SESSION));
    let p = PlaybackProgressBody {
        installation_id: start.installation_id.clone(),
        sequence: 42,
        position: 120.0,
        is_paused: false,
    };
    assert_eq!(
        api.playback_progress(&o, &a, SESSION, &p).await.unwrap().outcome,
        "applied"
    );
    let stop = PlaybackStopBody {
        installation_id: start.installation_id.clone(),
        stop_id: mint_id(),
        sequence: None,
        position: None,
        is_paused: None,
    };
    assert_eq!(
        api.stop_playback(&o, &a, SESSION, &stop).await.unwrap().outcome,
        "stopped"
    );
    let replan = PlaybackReplanBody {
        installation_id: start.installation_id.clone(),
        protocol_version: PROTOCOL_VERSION,
        operation: "seek_reanchor".into(),
        playback_attempt_id: start.playback_attempt_id.clone(),
        replan_request_id: mint_id(),
        failed_plan_id: "plan:478677870860e5e5108c18bff749b34b".into(),
        plan_attempt_id: mint_id(),
        plan_attempt_key: "v3:f0144c47fa349e3e".into(),
        attempted_plan_keys: vec![],
        attempt_count: 1,
        quality_preference: "auto".into(),
        position_seconds: 30.0,
        client_capabilities: start.client_capabilities.clone(),
        client_playback_context: start.client_playback_context.clone(),
        client_features: start.client_features.clone(),
        ..PlaybackReplanBody::default()
    };
    assert!(
        api.replan_playback(&o, &a, SESSION, &replan)
            .await
            .unwrap()
            .playable()
            .is_some()
    );
    let t = api.watch_trickplay(&o, &a, "42", "42").await.unwrap();
    assert_eq!(t.file_id, "42");
    assert_eq!(api.events_ticket(&o, &a).await.unwrap().protocol, "silo.events.v2");

    // Every request carried the profile header and a body that matches the upstream request schema.
    let reqs = server.received_requests().await.unwrap();
    assert_eq!(reqs.len(), 7);
    for req in &reqs {
        assert_eq!(req.headers.get("x-profile-id").unwrap(), "p-primary");
        assert_eq!(req.headers.get("authorization").unwrap(), "Bearer fixture-access-1");
        let id = PLAYBACK_OPS
            .iter()
            .find(|id| {
                let o = op(id);
                let re = o["path"]
                    .as_str()
                    .unwrap()
                    .replace("{session_id}", SESSION)
                    .replace("{id}", "42");
                o["method"].as_str().unwrap() == req.method.as_str() && re == req.url.path()
            })
            .unwrap_or_else(|| panic!("unexpected request {} {}", req.method, req.url));
        let o = op(id);
        if !o["requestBody"].is_null() {
            let body: Value = serde_json::from_slice(&req.body).unwrap();
            assert_valid(&body, &o["requestBody"], &format!("{id} request body"));
        } else {
            assert!(req.body.is_empty(), "{id} sends no body");
        }
        if *id == "getWatchTrickplay" {
            assert_eq!(req.url.query(), Some("file_id=42"));
        }
    }
}

#[tokio::test]
async fn media_requests_forward_ranges_and_never_follow_redirects() {
    use futures_util::TryStreamExt;
    let server = MockServer::start().await;
    let media_path = format!("/api/v2/stream/{SESSION}");
    Mock::given(method("GET"))
        .and(path(media_path.clone()))
        .and(header("range", "bytes=10-19"))
        .and(header("authorization", "Bearer fixture-access-1"))
        .and(header("x-profile-id", "p-primary"))
        .and(header("X-Silo-Device-Id", device().id.as_str()))
        .respond_with(
            ResponseTemplate::new(206)
                .insert_header("content-range", "bytes 10-19/100")
                .insert_header("accept-ranges", "bytes")
                .insert_header("set-cookie", "leak=1")
                .insert_header("x-internal", "nope")
                .set_body_raw(vec![7u8; 10], "video/x-matroska"),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/redirect"))
        .respond_with(ResponseTemplate::new(302).insert_header("location", "https://evil.test/x"))
        .mount(&server)
        .await;
    Mock::given(method("HEAD"))
        .and(path(media_path.clone()))
        .respond_with(ResponseTemplate::new(410))
        .mount(&server)
        .await;
    let api = HttpSiloApi::new(device()).unwrap();
    let a = auth(Some(("p-primary", None)));
    let req = |url: String, head: bool, headers: Vec<(String, String)>, auth: Option<Auth>| MediaRequest {
        url,
        auth,
        head,
        headers,
    };
    let r = api
        .fetch_media(req(
            format!("{}{media_path}", server.uri()),
            false,
            vec![("range".into(), "bytes=10-19".into()), ("cookie".into(), "no=1".into())],
            Some(a.clone()),
        ))
        .await
        .unwrap();
    assert_eq!(r.status, 206);
    assert_eq!(r.header("content-range"), Some("bytes 10-19/100"));
    assert_eq!(r.header("set-cookie"), None);
    assert_eq!(r.header("x-internal"), None);
    let body: Vec<bytes::Bytes> = r.body.try_collect().await.unwrap();
    assert_eq!(body.concat(), vec![7u8; 10]);
    // The cookie header was not forwarded.
    let reqs = server.received_requests().await.unwrap();
    assert!(reqs[0].headers.get("cookie").is_none());

    let redirect = api
        .fetch_media(req(
            format!("{}/redirect", server.uri()),
            false,
            vec![],
            Some(a.clone()),
        ))
        .await;
    assert!(matches!(redirect, Err(ApiError::Redirected { .. })), "{redirect:?}");
    let gone = api
        .fetch_media(req(format!("{}{media_path}", server.uri()), true, vec![], Some(a)))
        .await;
    assert!(matches!(gone, Err(ApiError::Http { status: 410, .. })), "{gone:?}");
    // Without auth no credential or device header is sent (foreign origins).
    let _ = api
        .fetch_media(req(format!("{}/redirect", server.uri()), false, vec![], None))
        .await;
    let last = server.received_requests().await.unwrap().pop().unwrap();
    assert!(last.headers.get("authorization").is_none() && last.headers.get("x-silo-device-id").is_none());
}

/// 0.2 operations: flags, rating, person, library tabs, similar titles and filters, with the method, path, profile
/// headers and (for `setRating`) a body that validates against `RatingSet`.
#[tokio::test]
async fn http_client_speaks_the_detail_and_library_contract() {
    use wiremock::matchers::body_json;
    let server = MockServer::start().await;
    let params = [("id", "m1"), ("item_id", "m1"), ("collection_id", "c1")];
    for (id, _, _) in FLAG_OPS {
        let o = op(id);
        assert!(
            o["responses"]["204"].is_null() && o["responses"].get("204").is_some(),
            "{id} answers 204"
        );
        let p = o["path"]
            .as_str()
            .unwrap()
            .replace("{item_id}", "m1")
            .replace("{id}", "m1");
        Mock::given(method(o["method"].as_str().unwrap()))
            .and(path(p))
            .and(header("X-Profile-Id", "2"))
            .respond_with(ResponseTemplate::new(204))
            .expect(1)
            .mount(&server)
            .await;
    }
    let rating = serde_json::json!({ "rating": 4 });
    assert_valid(&rating, &op("setRating")["requestBody"], "setRating body");
    Mock::given(method("PUT"))
        .and(path("/api/v2/ratings/m1"))
        .and(body_json(&rating))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path("/api/v2/ratings/m1"))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&server)
        .await;
    for (id, status, fixture) in RESPONSES.iter().filter(|r| {
        [
            "getPerson",
            "listLibrarySections",
            "getLibraryCollections",
            "getLibraryCollectionItems",
            "listSimilar",
            "getCatalogFilters",
        ]
        .contains(&r.0)
    }) {
        let id_param = if *id == "getPerson" {
            "p1"
        } else if id.starts_with("listSimilar") {
            "m1"
        } else {
            "lib-1"
        };
        let mut ps = params.to_vec();
        ps.retain(|(k, _)| *k != "id");
        ps.push(("id", id_param));
        mount(&server, id, status.parse().unwrap(), fixture, &ps).await;
    }
    let api = HttpSiloApi::new(device()).unwrap();
    let o = server.uri();
    let a = auth(Some(("2", None)));
    for (_, flag, on) in FLAG_OPS {
        api.set_flag(&o, &a, *flag, "m1", *on).await.unwrap();
    }
    api.set_rating(&o, &a, "m1", Some(4)).await.unwrap();
    api.set_rating(&o, &a, "m1", None).await.unwrap();
    assert_eq!(api.person(&o, &a, "p1").await.unwrap().name, "Ada Brook");
    assert!(!api.library_sections(&o, &a, "lib-1").await.unwrap().sections.is_empty());
    let tab = api.library_collections(&o, &a, "lib-1").await.unwrap();
    assert_eq!(
        tab.cards().iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
        ["c1", "c2"]
    );
    let page = PageQuery {
        limit: Some(60),
        cursor: None,
    };
    let items = api
        .library_collection_items(&o, &a, "lib-1", "c1", &page)
        .await
        .unwrap();
    assert_eq!(items.page.and_then(|p| p.next_cursor).as_deref(), Some("cursor-2"));
    let similar = api.similar(&o, &a, "m1").await.unwrap();
    assert_eq!(
        similar.items[0].overlay_summary.as_ref().and_then(|b| b.hdr.as_deref()),
        Some("DV HDR10")
    );
    assert_eq!(
        api.catalog_filters(&o, &a, "lib-1").await.unwrap().genres,
        ["Comedy", "Drama"]
    );
    for req in server.received_requests().await.unwrap() {
        let url = req.url.path().to_owned();
        let has = |h: &str| req.headers.contains_key(h);
        assert!(
            has("authorization") && has("x-profile-id"),
            "{url} carries bearer and profile headers"
        );
    }
}

/// The recommendation reads are not in the OAS subset yet: this serves the upstream fixtures
/// (`silo-server/contracts/api/v2/fixtures/get_{discover,recommendation_section,taste_profile}_ok.json@749db96a`).
#[tokio::test]
async fn http_client_reads_the_recommendations() {
    use wiremock::matchers::query_param;

    let server = MockServer::start().await;
    for (at, fixture) in [
        ("/api/v2/recommendations/discover", "discover.json"),
        ("/api/v2/recommendations/taste-profile", "taste_profile.json"),
    ] {
        Mock::given(method("GET"))
            .and(path(at))
            .and(header("X-Profile-Id", "7"))
            .respond_with(json(fixture, 200))
            .mount(&server)
            .await;
    }
    Mock::given(method("GET"))
        .and(path("/api/v2/recommendations/section/cluster"))
        .and(query_param("key", "0"))
        .and(header("X-Profile-Id", "7"))
        .respond_with(json("recommendation_section.json", 200))
        .mount(&server)
        .await;
    let api = HttpSiloApi::new(device()).unwrap();
    let auth = auth(Some(("7", None)));

    let rows = api.discover(&server.uri(), &auth).await.unwrap().items;
    let row = rows.first().expect("the fixture has a row");
    assert_eq!(row.row_type, "cluster");
    assert_eq!((row.kind.as_deref(), row.key.as_deref()), (Some("cluster"), Some("0")));
    assert!(!row.title.is_empty() && !row.items.is_empty());

    let section = api
        .recommendation_section(&server.uri(), &auth, "cluster", Some("0"))
        .await
        .unwrap();
    assert!(!section.title.is_empty() && !section.items.is_empty());

    let taste = api.taste_profile(&server.uri(), &auth).await.unwrap();
    assert_eq!(taste.top_genres, ["Crime", "Thriller"]);
    assert_eq!(taste.favorite_directors, ["Michael Mann"]);
}

/// `getCalendar` is not in the OAS subset yet, so this serves the upstream fixture
/// (`silo-server/contracts/api/v2/fixtures/get_calendar_ok.json@749db96a`) and checks the request Granary sends.
#[tokio::test]
async fn http_client_reads_the_calendar() {
    use granary_silo_api::catalog::CalendarQuery;
    use wiremock::matchers::query_param;

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v2/calendar"))
        .and(query_param("start", "2026-01-05"))
        .and(query_param("end", "2026-01-11"))
        .and(query_param("filter", "following"))
        .and(query_param("timezone", "America/New_York"))
        .and(header("X-Profile-Id", "7"))
        .respond_with(json("calendar.json", 200))
        .mount(&server)
        .await;
    let api = HttpSiloApi::new(device()).unwrap();
    let query = CalendarQuery {
        start: "2026-01-05".into(),
        end: "2026-01-11".into(),
        filter: Some("following".into()),
        timezone: Some("America/New_York".into()),
        library_id: None,
    };
    let calendar = api
        .calendar(&server.uri(), &auth(Some(("7", None))), &query)
        .await
        .unwrap();
    let day = calendar.events.first().expect("the fixture has a day");
    let event = day.items.first().expect("the day has an event");
    assert_eq!(day.date, event.local_air_date);
    assert!(!event.content_id.is_empty() && !event.title.is_empty() && !event.kind.is_empty());
}

/// The inbox operations are not in the OAS subset yet: this serves the upstream fixtures
/// (`silo-server/contracts/api/v2/fixtures/notification_{list_notifications,get_notification_unread_count}.json@749db96a`)
/// and checks the two writes Granary sends.
#[tokio::test]
async fn http_client_speaks_the_notifications_contract() {
    use wiremock::matchers::body_json;

    let server = MockServer::start().await;
    for (at, fixture) in [
        ("/api/v2/notifications", "notifications.json"),
        ("/api/v2/notifications/unread-count", "notifications_unread_count.json"),
    ] {
        Mock::given(method("GET"))
            .and(path(at))
            .and(header("X-Profile-Id", "7"))
            .respond_with(json(fixture, 200))
            .mount(&server)
            .await;
    }
    let api = HttpSiloApi::new(device()).unwrap();
    let auth = auth(Some(("7", None)));

    let list = api.notifications(&server.uri(), &auth).await.unwrap();
    let first = list.items.first().expect("the fixture has a notification");
    assert_eq!(first.kind, "request.approved");
    assert!(first.read_at.is_none() && !list.read_cutoff.is_empty());
    assert_eq!(first.reason_flags["request_id"], "request-1");
    let count = api.notification_unread_count(&server.uri(), &auth).await.unwrap();
    assert_eq!(count.count, 1);

    Mock::given(method("POST"))
        .and(path(format!("/api/v2/notifications/{}/read", first.id)))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/v2/notifications/read-all"))
        .and(body_json(serde_json::json!({ "through": list.read_cutoff })))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&server)
        .await;
    api.notification_read(&server.uri(), &auth, &first.id).await.unwrap();
    api.notifications_read_all(&server.uri(), &auth, &list.read_cutoff)
        .await
        .unwrap();
}

/// The request operations are not in the OAS subset yet: this serves the upstream fixtures
/// (`silo-server/contracts/api/v2/fixtures/{request_status,list_my_requests,create_request,cancel_request}_ok.json@749db96a`)
/// and checks the body Granary sends for a new request.
#[tokio::test]
async fn http_client_speaks_the_requests_contract() {
    use granary_silo_api::catalog::TitleRequestCreate;
    use wiremock::matchers::body_json;

    let server = MockServer::start().await;
    for (verb, at, fixture, status) in [
        ("GET", "/api/v2/requests/status", "request_status.json", 200),
        ("GET", "/api/v2/requests/mine", "list_my_requests.json", 200),
        ("POST", "/api/v2/requests/r-2/cancel", "cancel_request.json", 200),
    ] {
        Mock::given(method(verb))
            .and(path(at))
            .and(header("X-Profile-Id", "7"))
            .respond_with(json(fixture, status))
            .mount(&server)
            .await;
    }
    // Members that are not set are left out: the server refuses unknown and null members.
    Mock::given(method("POST"))
        .and(path("/api/v2/requests"))
        .and(body_json(
            serde_json::json!({"media_type": "movie", "tmdb_id": 12345, "title": "Example", "year": 1995}),
        ))
        .respond_with(json("create_request.json", 201))
        .mount(&server)
        .await;
    let api = HttpSiloApi::new(device()).unwrap();
    let auth = auth(Some(("7", None)));

    let status = api.request_status(&server.uri(), &auth).await.unwrap();
    assert!(status.state == "available" && status.allowed && status.requests_enabled);

    let mine = api.my_requests(&server.uri(), &auth).await.unwrap().items;
    let first = mine.first().expect("the fixture has a request");
    assert_eq!(
        (first.id.as_str(), first.title.as_str(), first.state.as_str()),
        ("r-2", "Heat", "pending")
    );

    let body = TitleRequestCreate {
        media_type: "movie".into(),
        tmdb_id: 12345,
        title: "Example".into(),
        year: Some(1995),
        ..TitleRequestCreate::default()
    };
    let created = api.create_request(&server.uri(), &auth, &body).await.unwrap();
    assert!(!created.id.is_empty() && created.outcome == "active");

    let cancelled = api.cancel_request(&server.uri(), &auth, "r-2").await.unwrap();
    // The answer is the request as it stands; the sample is still active, so the list is read again afterwards.
    assert_eq!(cancelled.id, "r-1");
}

/// The home page customisation operations, against the upstream fixtures
/// (`silo-server/contracts/api/v2/fixtures/{get_profile_section_settings,list_profile_section_overrides}_ok.json@749db96a`):
/// reads for `scope=home`, and a replace whose body leaves out every member that is not set (the server refuses
/// `null`, `replace_profile_section_overrides_null_not_clearable.json`).
#[tokio::test]
async fn http_client_speaks_the_home_rows_contract() {
    use granary_silo_api::catalog::HomeRowOverrideWrite;
    use wiremock::matchers::{body_json, query_param};

    let server = MockServer::start().await;
    for (at, fixture) in [
        ("/api/v2/profile/sections/settings", "profile_section_settings.json"),
        ("/api/v2/profile/sections", "profile_section_overrides.json"),
    ] {
        Mock::given(method("GET"))
            .and(path(at))
            .and(query_param("scope", "home"))
            .and(header("X-Profile-Id", "7"))
            .respond_with(json(fixture, 200))
            .mount(&server)
            .await;
    }
    let api = HttpSiloApi::new(device()).unwrap();
    let auth = auth(Some(("7", None)));

    let rows = api.home_row_settings(&server.uri(), &auth).await.unwrap();
    assert_eq!(rows.items.len(), 2);
    assert!(rows.items[0].hidden && rows.items[0].customized && !rows.items[0].is_custom);
    assert!(rows.items[1].is_custom && rows.items[1].config.is_some());
    let overrides = api.home_row_overrides(&server.uri(), &auth).await.unwrap();
    assert_eq!(overrides.items[0].section_id, "s-continue");
    assert_eq!(
        (overrides.items[0].position, overrides.items[1].position),
        (Some(2), None)
    );
    assert_eq!(overrides.items[1].user_section_type, "hidden_gems");

    Mock::given(method("PUT"))
        .and(path("/api/v2/profile/sections"))
        .and(query_param("scope", "home"))
        .and(body_json(serde_json::json!({"overrides": [
            {"id": "o-1", "section_id": "s-continue", "position": 1, "hidden": true},
            {"id": "o-2", "is_user_added": true, "user_section_type": "hidden_gems", "user_title": "Hidden gems",
             "user_config": {"library_ids": [3]}, "position": 0}
        ]})))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path("/api/v2/profile/sections"))
        .and(query_param("scope", "home"))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&server)
        .await;
    let write = [
        HomeRowOverrideWrite {
            id: "o-1".into(),
            section_id: "s-continue".into(),
            position: Some(1),
            hidden: true,
            ..HomeRowOverrideWrite::default()
        },
        HomeRowOverrideWrite {
            id: "o-2".into(),
            is_user_added: true,
            user_section_type: "hidden_gems".into(),
            user_title: "Hidden gems".into(),
            user_config: Some(serde_json::json!({"library_ids": [3]})),
            position: Some(0),
            ..HomeRowOverrideWrite::default()
        },
    ];
    api.home_rows_replace(&server.uri(), &auth, &write).await.unwrap();
    api.home_rows_reset(&server.uri(), &auth).await.unwrap();
}

/// The subtitle appearance operations, against the upstream fixtures
/// (`silo-server/contracts/api/v2/fixtures/{get_effective_subtitle_appearance,update_subtitle_appearance_device_override}_ok.json@749db96a`).
#[tokio::test]
async fn http_client_speaks_the_subtitle_appearance_contract() {
    use wiremock::matchers::body_json;

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v2/settings/subtitle-appearance/effective"))
        .and(header("X-Profile-Id", "7"))
        .respond_with(json("subtitle_appearance.json", 200))
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path("/api/v2/settings/device/subtitle-appearance"))
        .and(body_json(serde_json::json!({"value": "{\"fontSize\":\"xxlarge\"}"})))
        .respond_with(json("subtitle_appearance_update.json", 200))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path("/api/v2/settings/device/subtitle-appearance"))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&server)
        .await;
    let api = HttpSiloApi::new(device()).unwrap();
    let auth = auth(Some(("7", None)));

    let now = api.subtitle_appearance(&server.uri(), &auth).await.unwrap();
    assert!(now.has_device_override);
    assert_eq!(now.effective_value, r#"{"fontSize":"xxlarge"}"#);
    assert_eq!(now.global_value, r#"{"fontSize":"large"}"#);
    let saved = api
        .subtitle_appearance_set(&server.uri(), &auth, r#"{"fontSize":"xxlarge"}"#)
        .await
        .unwrap();
    assert_eq!(saved.device_value.as_deref(), Some(r#"{"fontSize":"xxlarge"}"#));
    api.subtitle_appearance_reset(&server.uri(), &auth).await.unwrap();
}

/// Subtitle search, download and AI translation, against the upstream fixtures
/// (`silo-server/contracts/api/v2/fixtures/{subtitles_search_partial,subtitle_download,subtitle_ai_create,subtitle_ai_job_opaque_id,subtitle_providers_disabled,subtitle_ai_disabled}.json@749db96a`).
#[tokio::test]
async fn http_client_speaks_the_subtitle_search_contract() {
    use granary_silo_api::catalog::{SubtitleDownload, SubtitleTranslate};
    use wiremock::matchers::body_json;

    let server = MockServer::start().await;
    for (verb, at, fixture, status) in [
        (
            "GET",
            "/api/v2/subtitles/providers/status",
            "subtitle_providers_disabled.json",
            200,
        ),
        ("GET", "/api/v2/subtitles/ai/status", "subtitle_ai_disabled.json", 200),
        (
            "GET",
            "/api/v2/subtitles/ai/jobs/9007199254740993",
            "subtitle_ai_job_opaque_id.json",
            200,
        ),
    ] {
        Mock::given(method(verb))
            .and(path(at))
            .and(header("X-Profile-Id", "7"))
            .respond_with(json(fixture, status))
            .mount(&server)
            .await;
    }
    Mock::given(method("POST"))
        .and(path("/api/v2/subtitles/search"))
        .and(body_json(
            serde_json::json!({"media_file_id": "42", "languages": ["en"]}),
        ))
        .respond_with(json("subtitles_search_partial.json", 200))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/v2/subtitles/download"))
        .and(body_json(
            serde_json::json!({"media_file_id": "42", "provider": "example",
            "subtitle_id": "opaque-result", "language": "en", "release_name": "", "score": 0.0,
            "hearing_impaired": false}),
        ))
        .respond_with(json("subtitle_download.json", 200))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/v2/subtitles/ai/translate"))
        .and(body_json(
            serde_json::json!({"media_file_id": "42", "kind": "translate", "source_index": 3,
            "source_language": "en", "target_language": "fr", "start_position": 0.0}),
        ))
        .respond_with(json("subtitle_ai_create.json", 202))
        .expect(1)
        .mount(&server)
        .await;
    let api = HttpSiloApi::new(device()).unwrap();
    let auth = auth(Some(("7", None)));

    let providers = api.subtitle_provider_status(&server.uri(), &auth).await.unwrap();
    assert_eq!((providers.state.as_str(), providers.allowed), ("not_configured", false));
    let ai = api.subtitle_ai_status(&server.uri(), &auth).await.unwrap();
    assert!(!ai.enabled);
    let found = api
        .subtitle_search(&server.uri(), &auth, "42", &["en".to_owned()])
        .await
        .unwrap();
    let hit = found.results.first().expect("one result");
    assert_eq!((hit.id.as_str(), found.warnings.len()), ("opaque-result", 1));
    let stored = api
        .subtitle_download(
            &server.uri(),
            &auth,
            &SubtitleDownload {
                media_file_id: "42".into(),
                provider: hit.provider.clone(),
                subtitle_id: hit.id.clone(),
                language: hit.language.clone(),
                release_name: hit.release_name.clone(),
                score: hit.score,
                hearing_impaired: hit.hearing_impaired,
            },
        )
        .await
        .unwrap();
    assert_eq!(stored.subtitle.id, "9007199254740993");
    let job = api
        .subtitle_translate(
            &server.uri(),
            &auth,
            &SubtitleTranslate {
                media_file_id: "42".into(),
                source_index: 3,
                source_language: "en".into(),
                target_language: "fr".into(),
                start_position: 0.0,
            },
        )
        .await
        .unwrap();
    assert_eq!(
        (job.job.status.as_str(), job.job.result_subtitle_id.as_deref()),
        ("pending", None)
    );
    let polled = api.subtitle_ai_job(&server.uri(), &auth, &job.job.id).await.unwrap();
    assert_eq!(polled.job.id, job.job.id);
}

/// The marker editor's operations, against the upstream fixtures
/// (`silo-server/contracts/api/v2/fixtures/{get_item_markers_ok,set_item_markers_ok,set_file_markers_permission_denied}.json@749db96a`).
#[tokio::test]
async fn http_client_speaks_the_marker_contract() {
    use granary_silo_api::catalog::{MarkerRange, MarkerUpdate};
    use wiremock::matchers::body_json;

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v2/markers/items/42"))
        .and(header("X-Profile-Id", "7"))
        .respond_with(json("get_item_markers_ok.json", 200))
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path("/api/v2/markers/items/42"))
        .and(body_json(serde_json::json!({
            "intro": {"start_seconds": 0.0, "end_seconds": 12.0},
            "credits": null
        })))
        .respond_with(json("set_item_markers_ok.json", 200))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path("/api/v2/markers/items/43"))
        .respond_with(json("set_file_markers_permission_denied.json", 403))
        .mount(&server)
        .await;
    let api = HttpSiloApi::new(device()).unwrap();
    let auth = auth(Some(("7", None)));

    let now = api.item_markers(&server.uri(), &auth, "42").await.unwrap();
    assert_eq!(now.file_id, "5");
    assert_eq!(now.intro.start_seconds, Some(0.0));
    assert_eq!(now.intro.end_seconds, Some(12.0));
    assert_eq!(now.credits.start_seconds, None);
    assert!(now.marker_segments.is_empty());
    let update = MarkerUpdate {
        intro: Some(Some(MarkerRange {
            start_seconds: 0.0,
            end_seconds: 12.0,
        })),
        credits: Some(None),
        ..MarkerUpdate::default()
    };
    let saved = api.item_markers_set(&server.uri(), &auth, "42", &update).await.unwrap();
    assert_eq!(saved.intro.end_seconds, Some(12.0));
    let denied = api
        .item_markers_set(&server.uri(), &auth, "43", &update)
        .await
        .unwrap_err();
    assert!(matches!(denied, ApiError::Http { status: 403, .. }), "{denied:?}");
}

/// Watch Together room operations. Capabilities against the upstream fixture
/// (`silo-server/contracts/api/v2/fixtures/watch_together_capabilities.json@749db96a`); the room bodies follow
/// `WatchTogetherRoomReadOutputBody` and `EventsSocketTicket` in `contracts/api/v2/openapi.json@749db96a` (no upstream
/// fixtures exist for them).
#[tokio::test]
async fn http_client_speaks_the_watch_together_contract() {
    use granary_silo_api::together::RoomSelection;
    use wiremock::matchers::body_json;

    let room = |role: &str, phase: &str| {
        serde_json::json!({
            "room": {
                "room_id": "4f1c2d3e-0000-4000-8000-000000000001", "phase": phase, "playback_state": "waiting",
                "selection_mode": "host_pick", "selection_revision": 1, "selected_content_id": "42",
                "selected_file_id": "7", "code": "K7Q2PX", "guest_control_policy": "host_only", "is_paused": true,
                "anchor_position_seconds": 0, "anchor_updated_at": "2026-11-17T12:00:00.000Z", "generation": 3,
                "member_count": 1, "host_connected": true, "self_role": role, "self_can_control_transport": true,
                "self_can_manage_room": true, "self_ignore_wait": false
            },
            "room_access_token": "proof-1"
        })
    };
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v2/watch-together/capabilities"))
        .respond_with(json("watch_together_capabilities.json", 200))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/v2/watch-together/rooms"))
        .and(header("X-Profile-Id", "7"))
        .and(body_json(
            serde_json::json!({"room_id": "4f1c2d3e-0000-4000-8000-000000000001", "selection_mode": "host_pick"}),
        ))
        .respond_with(ResponseTemplate::new(201).set_body_json(room("host", "lobby")))
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path(
            "/api/v2/watch-together/rooms/4f1c2d3e-0000-4000-8000-000000000001/selection",
        ))
        .and(body_json(serde_json::json!({"content_id": "42"})))
        .respond_with(ResponseTemplate::new(200).set_body_json(room("host", "playing")))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/v2/watch-together/join"))
        .and(body_json(serde_json::json!({"code": "K7Q2PX"})))
        .respond_with(ResponseTemplate::new(200).set_body_json(room("guest", "playing")))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(
            "/api/v2/watch-together/rooms/4f1c2d3e-0000-4000-8000-000000000001/ws-ticket",
        ))
        .and(header("X-Room-Token", "proof-1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "ticket": "tk-1", "expires_in": 30, "max_connection_seconds": 300, "protocol": "silo.room.v2"
        })))
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path(
            "/api/v2/watch-together/rooms/4f1c2d3e-0000-4000-8000-000000000001",
        ))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&server)
        .await;
    let api = HttpSiloApi::new(device()).unwrap();
    let auth = auth(Some(("7", None)));
    let rid = "4f1c2d3e-0000-4000-8000-000000000001";

    let caps = api.together_capabilities(&server.uri(), &auth).await.unwrap();
    assert_eq!((caps.state.as_str(), caps.allowed), ("available", false));
    assert_eq!(caps.socket_protocol, "silo.room.v2");
    let created = api
        .together_create(&server.uri(), &auth, rid, "host_pick")
        .await
        .unwrap();
    assert_eq!(created.room_id(), rid);
    assert!(created.is_host());
    let selection = RoomSelection {
        content_id: "42".into(),
        file_id: None,
    };
    let selected = api
        .together_select(&server.uri(), &auth, rid, &selection)
        .await
        .unwrap();
    assert_eq!(selected.room["phase"], "playing");
    let joined = api.together_join(&server.uri(), &auth, "K7Q2PX").await.unwrap();
    assert!(!joined.is_host());
    assert_eq!(joined.room_access_token.expose(), "proof-1");
    let ticket = api
        .together_ticket(&server.uri(), &auth, rid, &joined.room_access_token)
        .await
        .unwrap();
    assert_eq!(ticket.protocol, "silo.room.v2");
    api.together_close(&server.uri(), &auth, rid).await.unwrap();
}

/// Saving an audiobook's position across its parts, against the upstream fixture
/// (`silo-server/contracts/api/v2/fixtures/sync_progress_ok.json@749db96a`).
#[tokio::test]
async fn http_client_speaks_the_progress_sync_contract() {
    use granary_silo_api::catalog::ProgressSyncItem;
    use wiremock::matchers::body_json;

    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/v2/sync/progress"))
        .and(header("X-Profile-Id", "7"))
        .and(body_json(serde_json::json!({"items": [
            {"media_item_id": "148998972336245882", "position_ms": 3_725_000, "duration_ms": 36_000_000, "force_overwrite": true}
        ]})))
        .respond_with(json("sync_progress_ok.json", 200))
        .expect(1)
        .mount(&server)
        .await;
    let api = HttpSiloApi::new(device()).unwrap();
    let items = [ProgressSyncItem {
        media_item_id: "148998972336245882".into(),
        position_ms: 3_725_000,
        duration_ms: 36_000_000,
        force_overwrite: true,
    }];
    let r = api
        .sync_progress(&server.uri(), &auth(Some(("7", None))), &items)
        .await
        .unwrap();
    assert_eq!(r.items[0].status, "success");
    assert_eq!(r.items.len(), 2);
}

#[tokio::test]
async fn http_client_speaks_the_ebook_reader_contract() {
    use granary_silo_api::catalog::EbookProgressSave;
    use wiremock::matchers::body_json;

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v2/ebooks/book-one/progress"))
        .and(header("X-Profile-Id", "7"))
        .respond_with(json("ebook_progress_absent.json", 200))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path("/api/v2/ebooks/book-one/progress"))
        .and(header("X-Profile-Id", "7"))
        .and(body_json(serde_json::json!({
            "file_id": "12", "location": "epubcfi(/6/2)", "progress": 0.25, "updated_at": "2026-01-02T03:04:05.000Z"
        })))
        .respond_with(json("ebook_progress_saved.json", 200))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path("/api/v2/ebooks/book-two/progress"))
        .respond_with(json("ebook_progress_missing_event_time.json", 422))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v2/ebooks/book-one/files/12/read"))
        .and(header("X-Profile-Id", "7"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("Content-Type", "application/epub+zip")
                .set_body_bytes(b"PK\x03\x04mock".to_vec()),
        )
        .expect(1)
        .mount(&server)
        .await;

    let api = HttpSiloApi::new(device()).unwrap();
    let a = auth(Some(("7", None)));
    let none = api.ebook_progress(&server.uri(), &a, "book-one").await.unwrap();
    assert!(none.progress.is_none());
    let save = EbookProgressSave {
        file_id: "12".into(),
        location: "epubcfi(/6/2)".into(),
        progress: 0.25,
        updated_at: "2026-01-02T03:04:05.000Z".into(),
    };
    let saved = api
        .ebook_progress_save(&server.uri(), &a, "book-one", &save)
        .await
        .unwrap()
        .progress
        .unwrap();
    assert_eq!((saved.file_id.as_str(), saved.progress), ("12", 0.25));
    let err = api
        .ebook_progress_save(&server.uri(), &a, "book-two", &save)
        .await
        .unwrap_err();
    assert_eq!(err.status(), Some(422));
    let file = api.ebook_file(&server.uri(), &a, "book-one", "12").await.unwrap();
    assert_eq!(file.content_type, "application/epub+zip");
    assert!(file.bytes.starts_with(b"PK"));
}

/// Run with `--ignored`: a book whose download takes longer than the API client's 20 s total limit still opens.
#[tokio::test]
#[ignore = "takes 22 s"]
async fn a_slow_book_download_is_not_cut_off() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v2/ebooks/book-one/files/12/read"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_bytes(b"PK".to_vec())
                .set_delay(std::time::Duration::from_secs(22)),
        )
        .mount(&server)
        .await;
    let api = HttpSiloApi::new(device()).unwrap();
    let file = api.ebook_file(&server.uri(), &auth(None), "book-one", "12").await;
    assert!(file.is_ok());
}

#[tokio::test]
async fn library_shuffle_creates_and_advances_the_server_queue() {
    use serde_json::json;
    use wiremock::matchers::body_json;
    let server = MockServer::start().await;
    for (route, body, current, next) in [
        (
            "/api/v2/shuffles",
            json!({"scope":{"kind":"library","id":"7"}}),
            "a",
            "b",
        ),
        ("/api/v2/shuffles/q1/advance", json!({"from_content_id":"a"}), "b", "c"),
    ] {
        Mock::given(method("POST"))
            .and(path(route))
            .and(body_json(body))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "id":"q1", "current":{"content_id":current,"title":current},
                "next":{"content_id":next,"title":next}
            })))
            .expect(1)
            .mount(&server)
            .await;
    }
    let api = HttpSiloApi::new(device()).unwrap();
    let a = auth(Some(("2", Some("pvt_fixture"))));
    let first = api.shuffle(&server.uri(), &a, "7", None).await.unwrap();
    let second = api
        .shuffle(&server.uri(), &a, &first.id, Some(&first.current.content_id))
        .await
        .unwrap();
    assert_eq!(first.next.content_id, second.current.content_id);
    assert_eq!(second.next.content_id, "c");
}
