fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    // Reserve an 8 MB main-thread stack on Windows MSVC for the desktop binary only
    // as defense-in-depth alongside bounded (< 16 KB) async IPC command futures.
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if target_os == "windows" && target_env == "msvc" {
        println!("cargo:rustc-link-arg-bin=rustyfox=/STACK:8388608");
    }
    tauri_build::build()
}
