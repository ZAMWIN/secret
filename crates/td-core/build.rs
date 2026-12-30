//! Download the verified TDLib bundle and identify its Cargo directory on Linux.

fn main() -> Result<(), Box<dyn std::error::Error>> {
    tdlib_rs::build::build(None);
    if std::env::var("CARGO_CFG_TARGET_OS")? == "linux" {
        let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").ok_or("missing OUT_DIR")?);
        let bundle = out
            .parent()
            .and_then(std::path::Path::file_name)
            .and_then(std::ffi::OsStr::to_str)
            .ok_or("missing td-core build directory name")?;
        println!("cargo::metadata=bundle={bundle}");
    }
    Ok(())
}
