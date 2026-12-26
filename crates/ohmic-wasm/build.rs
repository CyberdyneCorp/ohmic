//! Linker settings for WebAssembly. They are here and not in `RUSTFLAGS`, where
//! a setting of the user would replace them.

/// Deeply nested netlists need more than the 1 MiB that is usual.
const STACK: u32 = 8 << 20;
/// Growing beyond this fails, which ends the worker instead of the browser tab.
const MEMORY: u32 = 1 << 30;

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_FAMILY").is_ok_and(|family| family == "wasm") {
        println!("cargo::rustc-link-arg-cdylib=-zstack-size={STACK}");
        println!("cargo::rustc-link-arg-cdylib=--max-memory={MEMORY}");
    }
}
