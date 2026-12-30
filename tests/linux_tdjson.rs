//! Linux debug binaries must find the pinned TDLib without Cargo's loader environment.

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn direct_launch_resolves_the_bundled_tdjson() {
    let binary = std::path::Path::new(env!("CARGO_BIN_EXE_tg-rs"));
    let output = std::process::Command::new("ldd")
        .env_remove("LD_LIBRARY_PATH")
        .env_remove("LD_PRELOAD")
        .env("LC_ALL", "C")
        .arg(binary)
        .output()
        .expect("inspect the Linux executable");
    assert!(output.status.success(), "Linux loader check failed");
    let libraries = String::from_utf8_lossy(&output.stdout);
    assert!(!libraries.contains("not found"), "missing runtime library");
    let soname = "libtdjson.so.1.8.61";
    let resolved = libraries
        .lines()
        .find_map(|line| line.trim().strip_prefix(soname)?.strip_prefix(" => "))
        .and_then(|path| path.rsplit_once(" (0x"))
        .map(|(path, _)| std::path::Path::new(path))
        .expect("versioned tdjson dependency");
    let build = binary.parent().expect("profile").join("build");
    assert!(resolved.starts_with(build));
    assert!(resolved.ends_with(format!("out/tdlib/lib/{soname}")));
}
