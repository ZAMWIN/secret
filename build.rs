//! Give the Linux executable access to td-core's verified build output.

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo::rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS")? == "linux" {
        // Cargo's native search path is available to `cargo run` only. A
        // dependency's rustc-link-arg does not propagate to the binary.
        let bundle = std::env::var("DEP_TG_RS_TDJSON_BUNDLE")?;
        println!("cargo::rustc-link-arg-bin=tg-rs=-Wl,--enable-new-dtags,-rpath,$ORIGIN/build/{bundle}/out/tdlib/lib");
    }
    Ok(())
}
