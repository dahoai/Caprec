use std::path::PathBuf;
use std::process::Command;

/// Compile the ScreenCaptureKit bridge for Live control on macOS. Linux builds skip it.
fn compile_live_capture() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let source = manifest.join("native/live-capture.m");
    println!("cargo:rerun-if-changed={}", source.display());
    let arch = match std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("aarch64") => "arm64",
        Ok("x86_64") => "x86_64",
        other => panic!("unsupported macOS target arch for live capture: {other:?}"),
    };
    let sdk = Command::new("xcrun")
        .args(["--sdk", "macosx", "--show-sdk-path"])
        .output()
        .expect("xcrun is needed to build on macOS");
    if !sdk.status.success() {
        panic!("xcrun --show-sdk-path failed: {}", String::from_utf8_lossy(&sdk.stderr));
    }
    let sdk_path = String::from_utf8_lossy(&sdk.stdout).trim().to_string();
    let obj = out.join("caprec-live-capture.o");
    let lib = out.join("libcaprec_live_capture.a");
    let compile = Command::new("xcrun")
        .args([
            "clang", "-fobjc-arc", "-fblocks", "-O2", "-arch", arch,
            "-mmacosx-version-min=13.0", "-isysroot", &sdk_path, "-c",
        ])
        .arg(&source)
        .arg("-o")
        .arg(&obj)
        .output()
        .expect("clang is needed to build on macOS");
    if !compile.status.success() {
        panic!("compiling native/live-capture.m failed:\n{}", String::from_utf8_lossy(&compile.stderr));
    }
    let archive = Command::new("xcrun")
        .args(["ar", "crs"])
        .arg(&lib)
        .arg(&obj)
        .output()
        .expect("ar is needed to build on macOS");
    if !archive.status.success() {
        panic!("archiving native/live-capture.m failed:\n{}", String::from_utf8_lossy(&archive.stderr));
    }
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=static=caprec_live_capture");
    for framework in ["Foundation", "ScreenCaptureKit", "ImageIO", "CoreGraphics"] {
        println!("cargo:rustc-link-lib=framework={framework}");
    }
}

fn main() {
    compile_live_capture();
    // The pages are embedded into the binary at compile time; without this, ui-only edits
    // rebuild nothing and the app keeps serving the old HTML.
    println!("cargo:rerun-if-changed=ui");
    tauri_build::build()
}
