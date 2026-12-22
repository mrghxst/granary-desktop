//! Build script: compile the Slint UI, embed the icon and manifest, delay-load libmpv, place the pinned DLL next to the
//! built exe, and record the commit for About.
use std::path::{Path, PathBuf};

fn main() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default());

    // German strings: translations/de/LC_MESSAGES/granary-native.po, keyed by the English text alone (no context).
    let config = slint_build::CompilerConfiguration::new()
        .with_style("fluent-dark".into())
        .with_bundled_translations("translations")
        .with_default_translation_context(slint_build::DefaultTranslationContext::None);
    if let Err(e) = slint_build::compile_with_config("ui/app.slint", config) {
        println!("cargo:warning=slint compile failed: {e}");
        std::process::exit(1);
    }

    println!("cargo:rerun-if-changed=granary.rc");
    println!("cargo:rerun-if-changed=granary.manifest");
    println!("cargo:rerun-if-changed=granary.ico");
    let var = |name: &str| std::env::var(name).unwrap_or_default();
    let version = [
        format!("VERSION={}", var("CARGO_PKG_VERSION")),
        format!("VER_MAJOR={}", var("CARGO_PKG_VERSION_MAJOR")),
        format!("VER_MINOR={}", var("CARGO_PKG_VERSION_MINOR")),
        format!("VER_PATCH={}", var("CARGO_PKG_VERSION_PATCH")),
    ];
    if let Err(e) = embed_resource::compile("granary.rc", &version).manifest_required() {
        println!("cargo:warning=embed_resource failed: {e}");
        std::process::exit(1);
    }

    let dll = manifest.join("../../vendor-bin/libmpv/libmpv-2.dll");
    println!("cargo:rerun-if-changed={}", dll.display());
    // A missing or broken DLL must surface as a handled error, not a loader dialog (ADR-0005); see
    // granary_player::probe. The player crate's build script provides the link search path.
    println!("cargo:rustc-link-arg-bin=granary-native=/DELAYLOAD:libmpv-2.dll");
    println!("cargo:rustc-link-arg-bin=granary-native=delayimp.lib");

    let git = manifest.join("../../.git");
    for f in ["HEAD", "refs/heads", "packed-refs", "index"] {
        if git.join(f).exists() {
            println!("cargo:rerun-if-changed={}", git.join(f).display());
        }
    }
    println!("cargo:rustc-env=GRANARY_COMMIT={}", build_commit(&manifest));

    if let Some(profile_dir) = profile_dir() {
        copy_if_newer(&dll, &profile_dir.join("libmpv-2.dll"));
        let conf = manifest.join("../../crates/player/mpv.conf");
        println!("cargo:rerun-if-changed={}", conf.display());
        if conf.is_file() {
            copy_if_newer(&conf, &profile_dir.join("mpv.conf"));
        }
    }
}

/// Full SHA of HEAD, `<sha>-dirty` when tracked files differ from it, or `unknown` outside a git checkout.
fn build_commit(dir: &Path) -> String {
    let sha = git(dir, &["rev-parse", "HEAD"]).filter(|s| s.len() == 40 && s.bytes().all(|b| b.is_ascii_hexdigit()));
    match sha {
        Some(sha) => match git(dir, &["status", "--porcelain", "--untracked-files=no"]) {
            Some(changes) if changes.is_empty() => sha,
            _ => format!("{sha}-dirty"),
        },
        None => "unknown".to_owned(),
    }
}

fn git(dir: &Path, args: &[&str]) -> Option<String> {
    std::process::Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_owned())
}

/// `target/<profile>` (OUT_DIR is `target/<profile>/build/<pkg>-<hash>/out`).
fn profile_dir() -> Option<PathBuf> {
    let out = PathBuf::from(std::env::var_os("OUT_DIR")?);
    out.ancestors().nth(3).map(Path::to_path_buf)
}

fn copy_if_newer(src: &Path, dst: &Path) {
    let Ok(src_meta) = std::fs::metadata(src) else {
        println!("cargo:warning={} not found", src.display());
        return;
    };
    let stale = match std::fs::metadata(dst) {
        Ok(d) => d.len() != src_meta.len() || d.modified().ok() < src_meta.modified().ok(),
        Err(_) => true,
    };
    if stale && let Err(e) = std::fs::copy(src, dst) {
        println!(
            "cargo:warning=could not copy {} to {}: {e}",
            src.display(),
            dst.display()
        );
    }
}
