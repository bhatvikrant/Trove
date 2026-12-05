use std::path::PathBuf;
use std::process::Command;

fn main() {
    compile_vision_helper();
    tauri_build::build()
}

// Compile the macOS Vision helper (Swift) into bin/vision-helper. If swiftc
// isn't available, warn and continue — scene/OCR just stays disabled.
fn compile_vision_helper() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let src = manifest.join("vision/vision-helper.swift");
    // clip.swift holds the optional Core ML embedding path; both files compile
    // into the one binary.
    let clip = manifest.join("vision/clip.swift");
    let bin_dir = manifest.join("bin");
    let out = bin_dir.join("vision-helper");
    println!("cargo:rerun-if-changed={}", src.display());
    println!("cargo:rerun-if-changed={}", clip.display());

    if !src.exists() {
        return;
    }
    let _ = std::fs::create_dir_all(&bin_dir);
    // Pin the deployment target: by default swiftc targets the build machine's
    // macOS, and the helper would then refuse to launch on older systems.
    let arch = match std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("aarch64") => "arm64",
        _ => "x86_64",
    };
    let target = format!("{arch}-apple-macos11.0");
    match Command::new("swiftc")
        .args(["-O", "-parse-as-library", "-target", &target])
        .arg(&src)
        .arg(&clip)
        .arg("-o")
        .arg(&out)
        .status()
    {
        Ok(s) if s.success() => {}
        _ => println!(
            "cargo:warning=vision-helper not compiled (swiftc unavailable); scene/OCR disabled"
        ),
    }
}
