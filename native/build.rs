use std::collections::BTreeSet;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

fn main() {
    link_vendored_libmpv();
    tauri_build::build()
}

/// On macOS, links the prebuilt libmpv fetched by `scripts/fetch-libmpv.sh`
/// (`libmpv2-sys` asks for `-lmpv`). Other platforms use the system libmpv.
fn link_vendored_libmpv() {
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let version_file = manifest_dir.join("libmpv.version");
    let libmpv_dir = manifest_dir.join("vendor").join("libmpv");
    let stamp_file = libmpv_dir.join(".version");
    println!("cargo:rerun-if-changed={}", version_file.display());
    println!("cargo:rerun-if-changed={}", stamp_file.display());

    let version = fs::read_to_string(&version_file).expect("read native/libmpv.version");
    let target_arch = env::var("CARGO_CFG_TARGET_ARCH").expect("CARGO_CFG_TARGET_ARCH");
    let flavor_arch = match target_arch.as_str() {
        "aarch64" => "arm64",
        "x86_64" => "amd64",
        other => panic!("No prebuilt libmpv for macOS on {other}"),
    };
    // Same name scripts/fetch-libmpv.sh writes once a build is installed.
    let expected = format!(
        "libmpv-libs_{}_macos-{flavor_arch}-video-full",
        version.trim()
    );
    let installed = fs::read_to_string(&stamp_file).unwrap_or_default();
    let installed = installed.trim();
    if installed.is_empty() {
        panic!(
            "libmpv not found in {}. Run `npm run fetch:libmpv`.",
            libmpv_dir.display()
        );
    }
    if !installed.contains(&format!("_macos-{flavor_arch}-")) {
        panic!(
            "{installed} does not match the {flavor_arch} target. Build on a {flavor_arch} Mac; \
             cross-compiling is not supported yet."
        );
    }
    if installed != expected {
        panic!("Found {installed} but Vela needs {expected}. Run `npm run fetch:libmpv`.");
    }
    assert_every_library_is_bundled(&manifest_dir, &libmpv_dir);

    println!("cargo:rustc-link-search=native={}", libmpv_dir.display());
    // Bundled apps load libmpv from Contents/Frameworks (bundle.macOS.frameworks).
    println!("cargo:rustc-link-arg=-Wl,-rpath,@executable_path/../Frameworks");
    // Debug builds and tests load it from the vendor directory, so release
    // builds never carry this machine-specific path. Consequently an unbundled
    // release binary and `cargo test --release` cannot find libmpv, and
    // `tauri build --debug` would embed the path.
    if env::var("PROFILE").as_deref() == Ok("debug") {
        println!("cargo:rustc-link-arg=-Wl,-rpath,{}", libmpv_dir.display());
    }
}

/// A library missing from the bundle only shows up as a crash at launch, so the
/// vendored set must match `bundle.macOS.frameworks` exactly.
fn assert_every_library_is_bundled(manifest_dir: &Path, libmpv_dir: &Path) {
    let config_file = manifest_dir.join("tauri.conf.json");
    println!("cargo:rerun-if-changed={}", config_file.display());
    let config = fs::read_to_string(config_file).expect("read tauri.conf.json");
    let config: serde_json::Value = serde_json::from_str(&config).expect("parse tauri.conf.json");
    let bundled = config["bundle"]["macOS"]["frameworks"]
        .as_array()
        .expect("bundle.macOS.frameworks")
        .iter()
        .filter_map(|path| path.as_str()?.strip_prefix("vendor/libmpv/"))
        .map(str::to_string)
        .collect::<BTreeSet<_>>();
    let vendored = fs::read_dir(libmpv_dir)
        .expect("list vendored libmpv")
        .map(|entry| entry.expect("vendored file").file_name())
        .filter_map(|name| name.into_string().ok())
        .filter(|name| name.ends_with(".dylib"))
        .collect::<BTreeSet<_>>();
    if bundled != vendored {
        panic!(
            "bundle.macOS.frameworks in tauri.conf.json does not match {}: {:?}",
            libmpv_dir.display(),
            bundled.symmetric_difference(&vendored).collect::<Vec<_>>()
        );
    }
}
