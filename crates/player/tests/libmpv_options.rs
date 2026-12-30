//! The real libmpv must accept every option Granary sets: `Mpv::new` fails on the first rejected option, which would
//! disable playback entirely. Runs against the pinned DLL from `scripts/fetch-libmpv.ps1`; skipped (with a message)
//! when it has not been fetched.
#![cfg(windows)]
#![allow(clippy::unwrap_used, clippy::expect_used)] // test code

use granary_player::mpv::Mpv;
use granary_player::options::{BUNDLED_CONF, layered, parse_conf};
use granary_player::probe::probe_libmpv;
use std::path::PathBuf;
use std::sync::OnceLock;

/// The probe only searches the exe folder and system folders (not PATH), like the installed app; put the pinned DLL
/// next to the test binary. Done once per process: the tests run in parallel, and once one of them has loaded the DLL
/// it cannot be overwritten (sharing violation).
fn libmpv_available() -> bool {
    static AVAILABLE: OnceLock<bool> = OnceLock::new();
    *AVAILABLE.get_or_init(|| {
        let src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../vendor-bin/libmpv/libmpv-2.dll");
        let exe = std::env::current_exe().unwrap();
        let dst = exe.parent().unwrap().join("libmpv-2.dll");
        if !src.is_file() {
            eprintln!("skipped: {} missing; run scripts/fetch-libmpv.ps1", src.display());
            return false;
        }
        let stale = std::fs::metadata(&dst).map(|d| d.len()).ok() != std::fs::metadata(&src).map(|s| s.len()).ok();
        if stale {
            std::fs::copy(&src, &dst).unwrap();
        }
        probe_libmpv().is_ok()
    })
}

#[test]
fn real_libmpv_accepts_every_option() {
    if !libmpv_available() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("granary-mpv-options-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let bundled = dir.join("mpv.conf");
    std::fs::write(&bundled, BUNDLED_CONF).unwrap();
    // Settings-driven options the host can produce (display, audio, subtitles, cache).
    let settings: Vec<(String, String)> = [
        ("hwdec", "auto-safe"),
        ("target-peak", "1000"),
        ("tone-mapping", "bt.2446a"),
        ("video-sync", "display-resample"),
        ("audio-spdif", "ac3,eac3,dts"),
        ("audio-channels", "7.1,5.1,stereo"),
        ("audio-exclusive", "yes"),
        ("sub-scale", "1.2"),
        ("deband", "yes"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v.to_owned()))
    .collect();
    let opts = layered(0, settings, Some(&bundled), None);
    assert!(opts.iter().any(|(k, v)| k == "ytdl" && v == "no"));
    assert!(opts.iter().any(|(k, v)| k == "load-scripts" && v == "no"));
    assert!(parse_conf(BUNDLED_CONF).len() >= 10);
    let mpv = Mpv::new(&opts);
    let _ = std::fs::remove_dir_all(&dir);
    if let Err(e) = mpv {
        panic!("libmpv rejected an option: {e}");
    }
}

/// libmpv only warns about errors inside an included config file, so a broken user `mpv.conf` never stops playback
/// (phase-9 review L2); the host's retry without the user file covers only a failing `mpv_initialize`.
#[test]
fn broken_user_conf_does_not_stop_mpv() {
    if !libmpv_available() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("granary-mpv-user-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for (name, text) in [
        ("unknown", "no-such-option=1\n"),
        ("badvalue", "hwdec=banana\nvolume=abc\n"),
        ("garbage", "[[[\n=\n"),
    ] {
        let user = dir.join(format!("{name}.conf"));
        std::fs::write(&user, text).unwrap();
        let r = Mpv::new(&layered(0, Vec::new(), None, Some(&user)));
        assert!(r.is_ok(), "{name}: {:?}", r.err().map(|e| e.to_string()));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Seek previews (ADR-0009): the headless handle accepts its options and returns JPEGs for SDR and HDR sources.
#[test]
fn preview_frames_from_real_files() {
    use granary_player::thumbs::Thumbnailer;
    use std::time::Duration;
    if !libmpv_available() {
        return;
    }
    let media = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../test-media");
    for name in ["sdr_h264_1080p.mkv", "hdr10_hevc_main10_2160p.mkv"] {
        let file = media.join(name);
        if !file.is_file() {
            eprintln!("skipped {name}: run scripts/gen-test-media.ps1");
            continue;
        }
        let mut t = Thumbnailer::open(file.to_str().unwrap(), Duration::from_secs(15)).unwrap();
        assert!(t.indexed(), "{name}: test media has a keyframe index");
        assert!(t.fetcher().and_then(|f| f.snap(5.0)).is_some_and(|k| k <= 5.0));
        for at in [1.0, 5.0] {
            let jpg = t.frame(at, Duration::from_secs(10)).unwrap();
            assert!(jpg.starts_with(&[0xFF, 0xD8]), "{name} @ {at}: not a JPEG");
            assert!(jpg.len() > 1000, "{name} @ {at}: {} bytes", jpg.len());
        }
        assert!(t.frame(-1.0, Duration::from_secs(1)).is_err());
        // Fetched elsewhere, decoded here: the path the app takes.
        let (key, file) = t.fetcher().unwrap().fetch(5.0).unwrap();
        assert!(key <= 5.0);
        assert!(
            t.decode(file, Duration::from_secs(10))
                .unwrap()
                .starts_with(&[0xFF, 0xD8])
        );
    }
}

/// An HEVC keyframe of several slices decodes slice by slice to the picture it gives decoded whole (ADR-0009,
/// revision 7). The fixture is a 320x180 clip whose keyframes have three slices and a cropped bottom edge.
#[test]
fn hevc_slices_decode_on_their_own_to_the_same_picture() {
    use granary_player::thumbs::Thumbnailer;
    use std::time::Duration;
    if !libmpv_available() {
        return;
    }
    let file = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/hevc_slices.mkv");
    let mut t = Thumbnailer::open(file.to_str().unwrap(), Duration::from_secs(15)).unwrap();
    let fetcher = t.fetcher().unwrap();
    assert_eq!(fetcher.split(), None, "nothing decoded yet");
    let (_, block) = fetcher.fetch(0.0).unwrap();
    // The first keyframe is decoded both ways and compared.
    let whole = t.decode(block.clone(), Duration::from_secs(10)).unwrap();
    assert!(whole.starts_with(&[0xFF, 0xD8]));
    assert_eq!(fetcher.split(), Some(true), "the strips match the whole picture");
    // From then on only the strips are decoded.
    let stacked = t.decode(block, Duration::from_secs(10)).unwrap();
    assert!(stacked.starts_with(&[0xFF, 0xD8]) && stacked.len() > 1000);
}

#[test]
fn most_keyframes_take_one_range_request() {
    use granary_player::mkv::MkvIndex;
    use granary_player::range::FileRange;
    use granary_player::thumbs::SizeGuess;
    let file = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../test-media/hdr10_hevc_main10_2160p.mkv");
    if !file.is_file() {
        eprintln!("skipped: run scripts/gen-test-media.ps1");
        return;
    }
    let mut src = FileRange::open(&file).unwrap();
    let index = MkvIndex::load(&mut src).unwrap();
    let mut guess = SizeGuess::default();
    let mut reads = Vec::new();
    for cue in index.cues() {
        let f = index.frame_file_sized(&mut src, cue, guess.next()).unwrap();
        guess.learn(f.needed);
        reads.push(f.reads);
    }
    assert!(reads.iter().all(|&r| r <= 2), "{reads:?}");
    assert!(
        reads.iter().skip(1).all(|&r| r == 1),
        "after the first, one request each: {reads:?}"
    );
}

#[test]
#[ignore = "manual: prints mpv's built-in rendering profiles"]
fn print_builtin_profiles() {
    use granary_player::PlayerBackend;
    use granary_player::mpv::Mpv;
    if !libmpv_available() {
        return;
    }
    let mpv = Mpv::new(&[("vo".into(), "null".into())]).unwrap();
    let list = mpv.get_property("profile-list").unwrap_or_default();
    for name in ["\"fast\"", "\"high-quality\"", "\"gpu-hq\""] {
        if let Some(i) = list.find(name) {
            println!("{}", &list[i.saturating_sub(10)..(i + 700).min(list.len())]);
        }
    }
    for k in [
        "scale",
        "dscale",
        "cscale",
        "deband",
        "dither-depth",
        "correct-downscaling",
        "linear-downscaling",
        "sigmoid-upscaling",
        "hdr-compute-peak",
        "allow-delayed-peak-detect",
        "hdr-peak-percentile",
        "hdr-contrast-recovery",
        "scaler-lut-size",
        "interpolation",
        "video-sync",
    ] {
        println!("default {k} = {:?}", mpv.get_property(k));
    }
    mpv.quit();
}

/// The video filters the host can set per title run on this GPU: `d3d11vpp` upscaling (Intel/NVIDIA modes; the
/// output size shows the filter ran) and the Dolby Vision strip. Opens a window, so manual.
#[test]
#[ignore = "manual: needs a GPU and opens a window"]
fn gpu_video_filters_run() {
    use granary_player::PlayerBackend;
    use std::time::{Duration, Instant};
    if !libmpv_available() {
        return;
    }
    let file = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../test-media/sdr_h264_1080p.mkv");
    for vf in [
        "d3d11vpp=scaling-mode=intel:scale=2.00",
        "d3d11vpp=scaling-mode=nvidia:scale=1.33",
        "d3d11vpp=scaling-mode=nvidia:scale=2.00:format=x2bgr10:nvidia-true-hdr",
        "format=dolbyvision=no",
    ] {
        let opts: Vec<(String, String)> = [
            ("vo", "gpu-next"),
            ("gpu-api", "d3d11"),
            ("hwdec", "d3d11va"),
            ("ao", "null"),
            ("pause", "no"),
            ("vf", vf),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
        let mpv = Mpv::new(&opts).unwrap();
        mpv.command(&["loadfile", file.to_str().unwrap()]).unwrap();
        let start = Instant::now();
        let mut out = None;
        while start.elapsed() < Duration::from_secs(10) {
            if mpv
                .get_property("time-pos")
                .and_then(|t| t.parse::<f64>().ok())
                .unwrap_or(0.0)
                > 0.5
            {
                out = mpv.get_property("video-out-params/w");
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        println!(
            "{vf}: out w={out:?} hwdec={:?} vf={:?} fmt={:?}",
            mpv.get_property("hwdec-current"),
            mpv.get_property("vf"),
            mpv.get_property("video-out-params/hw-pixelformat"),
        );
        mpv.quit();
    }
}

/// `force-window=yes` keeps the video output (black) while idle, after `stop` and while the next file loads, so the
/// transparent main window never shows the desktop between titles. Opens a window, so manual.
#[test]
#[ignore = "manual: needs a GPU and opens a window"]
fn video_output_stays_between_titles() {
    use granary_player::PlayerBackend;
    use std::time::{Duration, Instant};
    if !libmpv_available() {
        return;
    }
    let file = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../test-media/sdr_h264_1080p.mkv");
    let configured = |mpv: &Mpv| mpv.get_property("vo-configured").unwrap_or_default();
    let wait = |mpv: &Mpv, want: &str| {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(10) && configured(mpv) != want {
            std::thread::sleep(Duration::from_millis(50));
        }
        configured(mpv)
    };
    for force in ["yes", "no"] {
        let opts: Vec<(String, String)> = [
            ("vo", "gpu-next"),
            ("gpu-api", "d3d11"),
            ("ao", "null"),
            ("idle", "yes"),
            ("keep-open", "yes"),
            ("force-window", force),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
        let mpv = Mpv::new(&opts).unwrap();
        let idle = wait(&mpv, "yes");
        mpv.command(&["loadfile", file.to_str().unwrap()]).unwrap();
        let playing = wait(&mpv, "yes");
        mpv.command(&["stop"]).unwrap();
        std::thread::sleep(Duration::from_millis(500));
        let stopped = configured(&mpv);
        println!("force-window={force}: idle={idle} playing={playing} after stop={stopped}");
        if force == "yes" {
            assert_eq!((idle.as_str(), stopped.as_str()), ("yes", "yes"));
        }
    }
}

fn read_conf(name: &str, text: &str) -> granary_player::user_conf::UserConf {
    let file = std::env::temp_dir().join(format!("granary-user-conf-{}-{name}.conf", std::process::id()));
    std::fs::write(&file, text).unwrap();
    let conf = granary_player::user_conf::UserConf::read(&file, &granary_player::options::presets(Vec::new(), None));
    let _ = std::fs::remove_file(&file);
    conf
}

/// Every probe value has to be accepted and to differ from Granary's own, or an option of the file goes unnoticed.
#[test]
fn an_empty_user_conf_owns_nothing_and_a_full_one_everything() {
    use granary_player::user_conf::MANAGED;
    if !libmpv_available() {
        return;
    }
    let empty = read_conf("empty", "# nothing\n");
    assert!(empty.owned.is_empty(), "{:?}", empty.owned);
    assert_eq!(
        (empty.changes.len(), empty.kept.len(), &empty.problems),
        (0, 0, &Vec::new())
    );
    let all: String = MANAGED.iter().map(|(k, v)| format!("{k}=\"{v}\"\n")).collect();
    let full = read_conf("full", &all);
    let missing: Vec<_> = MANAGED.iter().filter(|(k, _)| !full.owned.contains_key(*k)).collect();
    assert!(
        missing.is_empty() && full.problems.is_empty(),
        "{missing:?} {:?}",
        full.problems
    );
}

#[test]
fn the_user_conf_is_read_as_mpv_reads_it() {
    if !libmpv_available() {
        return;
    }
    let conf = read_conf(
        "forms",
        "profile=high-quality\n# a value equal to the preset still counts\ntarget-peak=auto\nsub-border-size=2\n\
         no-audio-exclusive\nhwdec-append=d3d11va-copy\nsub-scale=\"1.4\" # larger\nsub-color=#112233\nnosuch=1\nosc=yes\nloop-file=inf\n\
         glsl-shaders-append=C:/x.glsl\nscript=\"C:/no #ne.lua\" # mine\nscript-typo=1\nvolume=100\npause=yes\ndump-stats=granary-test\ninput-ipc-server=granary-test\n[later]\nsub-pos=50\n",
    );
    let owned = |k: &str| conf.owned.get(k).map(String::as_str);
    assert_eq!(owned("target-peak"), Some("auto"));
    assert_eq!(
        owned("sub-outline-size"),
        Some("2.000000"),
        "another name of the option"
    );
    assert_eq!(owned("audio-exclusive"), Some("no"));
    assert_eq!(owned("sub-scale"), Some("1.400000"));
    assert_eq!(owned("scale"), Some("ewa_lanczossharp"), "from the profile");
    assert_eq!(owned("sub-pos"), None, "a profile nobody uses");
    assert_eq!(owned("video-sync"), None);
    assert_eq!(owned("volume"), Some("100.000000"), "mpv's own default, but asked for");
    assert_eq!(owned("hwdec"), Some("d3d11va,d3d11va-copy"), "added to, not replaced");
    assert!(conf.changes.contains_key("target-peak") && conf.changes.contains_key("glsl-shaders"));
    assert_eq!(conf.changes.get("script").map(String::as_str), Some("C:/no #ne.lua"));
    assert!(!conf.changes.contains_key("script-typo"), "mpv refused it");
    assert_eq!(conf.kept, ["osc", "loop-file", "pause"]);
    assert!(!conf.changes.contains_key("osc") && !conf.changes.contains_key("loop-file"));
    assert_eq!(conf.problems.len(), 3, "{:?}", conf.problems);
    assert!(
        conf.problems[0].ends_with("forms.conf:8  sub-color (option requires parameter)"),
        "a bare # is a comment"
    );
    assert!(conf.problems[1].ends_with("forms.conf:9  nosuch (option not found)"));
    let over = conf.over(vec![
        ("target-peak".into(), "800".into()),
        ("video-sync".into(), "audio".into()),
    ]);
    assert_eq!(
        over,
        [
            ("target-peak".into(), "auto".into()),
            ("video-sync".into(), "audio".into())
        ]
    );
}

#[test]
fn a_retired_player_has_said_everything() {
    if !libmpv_available() {
        return;
    }
    use granary_player::{MpvEvent, PlayerBackend};
    let mpv = Mpv::new(&[("idle".into(), "yes".into()), ("vo".into(), "null".into())]).unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    mpv.spawn_events(move |e| {
        let _ = tx.send(e);
    })
    .unwrap();
    mpv.retire();
    // The sender went with the thread, so this ends.
    assert!(matches!(rx.try_iter().last(), Some(MpvEvent::Shutdown)));
    assert_eq!(rx.try_recv().err(), Some(std::sync::mpsc::TryRecvError::Disconnected));
}

#[test]
fn the_new_user_conf_changes_nothing_and_its_examples_work() {
    if !libmpv_available() {
        return;
    }
    let text = granary_player::options::USER_CONF;
    let new = read_conf("template", text);
    assert_eq!((new.changes.len(), &new.problems), (0, &Vec::new()));
    let examples: Vec<&str> = text
        .lines()
        .filter_map(|l| l.strip_prefix('#'))
        .filter(|l| !l.is_empty() && !l.starts_with(' '))
        .collect();
    let used = read_conf("examples", &examples.join("\n"));
    assert!(used.problems.is_empty() && examples.len() > 8, "{:?}", used.problems);
    assert_eq!(used.owned.get("sub-color").map(String::as_str), Some("#FFFFE680"));
}
