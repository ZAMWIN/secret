// Copyright 2020 - developers of the `grammers` project.
// Copyright 2021 - developers of the `tdlib-rs` project.
// Copyright 2024 - developers of the `tgt` and `tdlib-rs` projects.
//
// Licensed under the Apache License, Version 2.0 <LICENSE-APACHE or
// https://www.apache.org/licenses/LICENSE-2.0> or the MIT license
// <LICENSE-MIT or https://opensource.org/licenses/MIT>, at your
// option. This file may not be copied, modified, or distributed
// except according to those terms.
use std::env;
use std::fs::File;
use std::io::{BufWriter, Read, Write};
use std::path::Path;
use tdlib_rs_gen::generate_rust_code;
use tdlib_rs_parser::parse_tl_file;
use tdlib_rs_parser::tl::Definition;

// local_tdlib.rs and external_libs.rs are shared with src/build.rs
// (vitlav 30969b5 / 36681b6). Attribution: see ../README.md.
#[cfg(any(feature = "local-tdlib", feature = "pkg-config"))]
#[path = "src/local_tdlib.rs"]
mod local_tdlib;

#[cfg(all(
    feature = "static",
    any(feature = "download-tdlib", feature = "local-tdlib")
))]
#[path = "src/external_libs.rs"]
mod external_libs;

/// The default base URL of the releases with the prebuilt TDLib,
/// overridden by `TDLIB_RS_DOWNLOAD_URL` (vitlav c827e28). The SHA-256
/// pin in `tdjson.sha256` still applies to whatever is downloaded.
#[cfg(feature = "download-tdlib")]
const DEFAULT_DOWNLOAD_URL: &str = "https://github.com/FedericoBruzzone/tdlib-rs/releases/download";

/// The release tag segment of the download URL. Deliberately not
/// `CARGO_PKG_VERSION`: the crate version may carry build metadata
/// (`1.4.0+td1.8.61.tg.1`) that must not leak into the URL (L002).
#[cfg(feature = "download-tdlib")]
const DOWNLOAD_RELEASE_TAG: &str = "1.4.0";

#[allow(dead_code)]
#[cfg(not(any(feature = "docs", feature = "pkg-config")))]
/// The version of the TDLib library.
const TDLIB_VERSION: &str = "1.8.61";

/// Guard (lib-session-1, L2): the vendored generator now emits
/// fallible decode handling directly, so the old line-based
/// post-process is gone. This guard fails the build loudly if the
/// generated shape regresses: any `from_value(response).unwrap()`
/// site, or no decode-error sites at all. Schema drift between the
/// generated types and the tdjson binary (e.g. the 2026-12
/// `gift.background` incident) must surface as one request's `Err`,
/// not a panic in the caller.
fn assert_generated_fallible(source: &str) {
    assert!(
        !source.contains("from_value(response).unwrap()"),
        "generated code regressed: from_value unwrap sites are back (generator changed shape)"
    );
    assert!(
        source.contains("decode failure in "),
        "generated code changed shape: no decode-error sites found"
    );
}

/// Regen pin (lib-session-1, L3): generation from the pinned schema
/// must be deterministic and byte-identical to the committed pin in
/// `tl/generated.sha256` (bots-only-api off, the client
/// configuration). An intentional generator/schema change updates
/// the pin in the same commit after the diff is reviewed. Only
/// enforced for the pinned schema without `TDLIB_RS_TL_FILE`
/// override and without bots-only-api (a different configuration
/// legitimately generates different code).
#[cfg(not(feature = "build-script"))]
fn assert_generated_pinned(source: &str, tl_file: &str) {
    if cfg!(feature = "bots-only-api")
        || env::var("TDLIB_RS_TL_FILE").is_ok()
        || !matches!(tl_file, "tl/api.tl" | "tl/api_1.8.61.tl")
    {
        return;
    }
    let pin_path = Path::new(&env::var("CARGO_MANIFEST_DIR").unwrap()).join("tl/generated.sha256");
    let contents = std::fs::read_to_string(&pin_path).unwrap_or_else(|error| {
        panic!(
            "generated-output pin not readable at {}: {error}",
            pin_path.display()
        )
    });
    let expected = parse_sha256_file(&contents, "generated.rs")
        .unwrap_or_else(|| panic!("no generated.rs entry in {}", pin_path.display()));
    let actual = sha256_hex(source.as_bytes());
    assert!(
        actual == expected,
        "generated output drifted from the committed pin in tl/generated.sha256 \
         (got {actual}, pinned {expected}); if this change is intentional, \
         review the generated diff and update the pin in the same commit"
    );
}

/// Load the type language definitions from a certain file.
/// Parse errors will be printed to `stderr`, and only the
/// valid results will be returned.
fn load_tl(file: &str) -> std::io::Result<Vec<Definition>> {
    let mut file = File::open(file)?;
    let mut contents = String::new();
    file.read_to_string(&mut contents)?;
    Ok(parse_tl_file(contents)
        .filter_map(|d| match d {
            Ok(d) => Some(d),
            Err(e) => {
                eprintln!("TL: parse error: {e:?}");
                None
            }
        })
        .collect())
}

/// Select the TL schema matching the TDLib the crate is linked with
/// (vitlav 0272eff + 30969b5). The JSON interface is not stable
/// between versions, so the generated API has to match exactly:
///
/// - the file in `TDLIB_RS_TL_FILE`;
/// - for a system/local TDLib: its `tdjson.pc` `tl_schema` variable,
///   else the bundled `tl/api_<version>.tl`;
/// - otherwise the bundled `tl/api.tl` of the pinned TDLib version.
fn tl_file(tdjson_version: Option<&str>, tl_schema: Option<String>) -> String {
    if let Ok(file) = env::var("TDLIB_RS_TL_FILE") {
        return file;
    }
    let Some(version) = tdjson_version else {
        #[cfg(feature = "local-tdlib")]
        println!(
            "cargo:warning=tdlib-rs: cannot find the version of the TDLib in LOCAL_TDLIB_PATH \
             (no lib/pkgconfig/tdjson.pc and no lib/cmake/Td/TdConfigVersion.cmake), \
             assuming TDLib {TDLIB_VERSION}; set TDLIB_RS_TL_FILE to the schema of that TDLib \
             if it is another version"
        );
        return "tl/api.tl".to_string();
    };
    #[cfg(feature = "pkg-config")]
    let tl_schema = tl_schema.or_else(|| {
        pkg_config::get_variable("tdjson", "tl_schema")
            .ok()
            .filter(|file| !file.is_empty())
    });
    if let Some(file) = tl_schema {
        if !Path::new(&file).exists() {
            panic!(
                "The TL schema {file} of TDLib {version} from the tl_schema \
                 variable of the tdjson pkg-config package does not exist"
            );
        }
        return file;
    }
    let file = format!("tl/api_{version}.tl");
    if !Path::new(&file).exists() {
        panic!(
            "No TL schema for TDLib {version}: the tdjson pkg-config package \
             has no tl_schema variable and {file} is not bundled; set \
             TDLIB_RS_TL_FILE to td/generate/scheme/td_api.tl of that TDLib version"
        );
    }
    file
}

#[cfg(feature = "local-tdlib")]
/// Copy all files from a directory to another.
fn copy_dir_all(src: impl AsRef<Path>, dst: impl AsRef<Path>) -> std::io::Result<()> {
    std::fs::create_dir_all(&dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        if ty.is_dir() {
            copy_dir_all(entry.path(), dst.as_ref().join(entry.file_name()))?;
        } else {
            std::fs::copy(entry.path(), dst.as_ref().join(entry.file_name()))?;
        }
    }
    Ok(())
}

#[cfg(feature = "local-tdlib")]
/// Copy all the tdlib folder find in the LOCAL_TDLIB_PATH environment variable to the OUT_DIR/tdlib folder
fn copy_local_tdlib() {
    match env::var("LOCAL_TDLIB_PATH") {
        Ok(tdlib_path) => {
            let out_dir = env::var("OUT_DIR").unwrap();
            let prefix = format!("{out_dir}/tdlib");
            copy_dir_all(Path::new(&tdlib_path), Path::new(&prefix)).unwrap();
        }
        Err(_) => {
            panic!("The LOCAL_TDLIB_PATH env variable must be set to the path of the tdlib folder");
        }
    };
}

#[cfg(any(feature = "download-tdlib", feature = "local-tdlib"))]
/// Build the project using the generic build configuration.
/// The current supported platforms are:
/// - Android x86_64
/// - Android aarch64
/// - Linux x86_64
/// - Linux aarch64
/// - Windows x86_64
/// - Windows aarch64
/// - MacOS x86_64
/// - MacOS aarch64
#[allow(unused_variables)]
fn generic_build(lib_version: &str) {
    let out_dir = env::var("OUT_DIR").unwrap();
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap();
    let prefix = format!("{out_dir}/tdlib");
    let include_dir = format!("{prefix}/include");
    let lib_dir = format!("{prefix}/lib");
    #[cfg(not(feature = "static"))]
    let dynamic_lib_path = match target_os.as_str() {
        "android" => format!("{lib_dir}/libtdjson.so"),
        "linux" => format!("{lib_dir}/libtdjson.so.{lib_version}"),
        "macos" => format!("{lib_dir}/libtdjson.{lib_version}.dylib"),
        "windows" => format!(r"{lib_dir}\tdjson.lib"),
        _ => panic!("Unsupported target OS: {target_os}"),
    };

    #[cfg(feature = "static")]
    let static_libs = [
        "tdactor",
        "tdapi",
        "tdclient",
        "tdcore",
        "tddb",
        "tde2e",
        "tdjson_private",
        "tdjson_static",
        "tdmtproto",
        "tdnet",
        "tdsqlite",
        "tdutils",
    ];

    // OpenSSL/zlib are linked by external_libs (vitlav 36681b6):
    // statically from the prefix when present, else from the system.
    #[cfg(feature = "static")]
    let all_static_libs: Vec<String> = static_libs.iter().map(|name| name.to_string()).collect();

    #[cfg(feature = "static")]
    let missing_static_libs: Vec<String> = all_static_libs
        .iter()
        .filter_map(|name| {
            let path = if target_os == "windows" {
                format!(r"{lib_dir}\{name}.lib")
            } else {
                format!("{lib_dir}/lib{name}.a")
            };

            if std::path::PathBuf::from(path.clone()).exists() {
                None
            } else {
                Some(path)
            }
        })
        .collect();

    #[cfg(feature = "static")]
    if !missing_static_libs.is_empty() {
        panic!(
            "required TDLib static libraries not found: {}",
            missing_static_libs.join(", ")
        );
    }

    #[cfg(not(feature = "static"))]
    if !std::path::PathBuf::from(dynamic_lib_path.clone()).exists() {
        panic!("tdjson shared library not found at {dynamic_lib_path}");
    }

    #[cfg(not(feature = "static"))]
    if target_os == "windows" {
        let bin_dir = format!(r"{prefix}\bin");
        println!("cargo:rustc-link-search=native={bin_dir}");
    }

    println!("cargo:rustc-link-search=native={lib_dir}");
    println!("cargo:include={include_dir}");
    #[cfg(feature = "static")]
    for link_name in &all_static_libs {
        println!("cargo:rustc-link-lib=static={link_name}");
    }
    #[cfg(feature = "static")]
    external_libs::link(&target_os, &lib_dir);
    #[cfg(feature = "static")]
    {
        // Link C++ standard library for static tdlib (vitlav 70f7810)
        if target_os == "linux" || target_os == "macos" {
            for name in external_libs::cxx_stdlib(&target_os, &lib_dir) {
                println!("cargo:rustc-link-lib={name}");
            }
        } else if target_os == "android" {
            println!("cargo:rustc-link-lib=static=c++_static");
        } else if target_os == "windows" {
            // Windows system libraries required by TDLib
            println!("cargo:rustc-link-lib=psapi");
            println!("cargo:rustc-link-lib=Normaliz");
            println!("cargo:rustc-link-lib=Crypt32");
            // AcceptEx of td::ServerSocketFd (vitlav c9a7433)
            println!("cargo:rustc-link-lib=Mswsock");
            println!("cargo:rustc-link-lib=advapi32");
            println!("cargo:rustc-link-lib=user32");
        } else {
            panic!("Unsupported target OS: {target_os}");
        }
    }
    #[cfg(not(feature = "static"))]
    println!("cargo:rustc-link-lib=dylib=tdjson");
    #[cfg(not(feature = "static"))]
    println!("cargo:rustc-link-arg=-Wl,-rpath,{lib_dir}");
}

#[cfg(not(feature = "build-script"))]
fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = data.to_vec();
    padded.push(0x80);
    while padded.len() % 64 != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in padded.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[4 * i],
                chunk[4 * i + 1],
                chunk[4 * i + 2],
                chunk[4 * i + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh) =
            (h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]);
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        for (slot, value) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *slot = slot.wrapping_add(value);
        }
    }
    h.iter().map(|word| format!("{word:08x}")).collect()
}

#[cfg(not(feature = "build-script"))]
fn parse_sha256_file(contents: &str, zip_name: &str) -> Option<String> {
    contents.lines().find_map(|line| {
        let mut fields = line.split_whitespace();
        let hash = fields.next()?;
        (fields.next() == Some(zip_name)).then(|| hash.to_ascii_lowercase())
    })
}

#[cfg(feature = "download-tdlib")]
fn expected_zip_sha256(zip_name: &str) -> String {
    let manifest_dir = env::var("CARGO_MANIFEST_DIR").unwrap();
    let path = Path::new(&manifest_dir).join("tdjson.sha256");
    let contents = std::fs::read_to_string(&path).unwrap_or_else(|error| {
        panic!(
            "tdjson archive hash pin not readable at {}: {error}\n\
             Pin the SHA-256 of tdlib-{TDLIB_VERSION}-<os>-<arch>.zip (computed from two\n\
             independent downloads) as '<hash>  <zip file name>' in vendor/tdjson.sha256.",
            path.display()
        )
    });
    parse_sha256_file(&contents, zip_name).unwrap_or_else(|| {
        panic!(
            "no SHA-256 entry for {zip_name} in {}\n\
             Add '<hash>  {zip_name}' computed from two independent downloads of the release archive.",
            path.display()
        )
    })
}

#[cfg(feature = "download-tdlib")]
fn td_cache_dir() -> std::path::PathBuf {
    if let Ok(custom) = env::var("TG_RS_TD_CACHE") {
        return std::path::PathBuf::from(custom);
    }
    if let Ok(local) = env::var("LOCALAPPDATA") {
        return std::path::PathBuf::from(local)
            .join("tg-rs")
            .join("td-cache");
    }
    if let Ok(xdg) = env::var("XDG_CACHE_HOME") {
        return std::path::PathBuf::from(xdg).join("tg-rs").join("td-cache");
    }
    let home = env::var("HOME").unwrap_or_else(|_| ".".to_owned());
    std::path::PathBuf::from(home)
        .join(".cache")
        .join("tg-rs")
        .join("td-cache")
}

#[cfg(feature = "download-tdlib")]
fn download_tdlib() {
    let base_url =
        env::var("TDLIB_RS_DOWNLOAD_URL").unwrap_or_else(|_| DEFAULT_DOWNLOAD_URL.to_string());
    let base_url = base_url.trim_end_matches('/');
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap();
    let target_arch = std::env::var("CARGO_CFG_TARGET_ARCH").unwrap();
    let zip_name = format!("tdlib-{TDLIB_VERSION}-{target_os}-{target_arch}.zip");
    let url = format!("{base_url}/v{DOWNLOAD_RELEASE_TAG}/{zip_name}");

    let out_dir = env::var("OUT_DIR").unwrap();
    let tdlib_dir = format!("{}/tdlib", out_dir);
    let zip_path = format!("{}.zip", tdlib_dir);

    // Verify against the pinned hash, reusing the per-user cache when it
    // matches so offline rebuilds work. Verification failure is fatal:
    // a substituted archive must never reach the linker silently.
    let expected = expected_zip_sha256(&zip_name);
    let cache_zip = td_cache_dir().join(&zip_name);
    let cache_ok = cache_zip.exists()
        && std::fs::read(&cache_zip)
            .map(|data| sha256_hex(&data) == expected)
            .unwrap_or(false);
    if !cache_ok {
        if cache_zip.exists() {
            eprintln!("warning: cached tdjson archive failed SHA-256 verification; re-downloading");
            let _ = std::fs::remove_file(&cache_zip);
        }
        if let Some(parent) = cache_zip.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        let mut response = match ureq::get(&url).call() {
            Ok(response) => response,
            Err(err) => {
                panic!(
                    "[{}] Failed to download file: {}\n{}\n{}",
                    "Your OS or architecture may be unsupported.",
                    "Please try using the `pkg-config` or `local-tdlib` features.",
                    err,
                    url
                )
            }
        };
        let mut dest = File::create(&cache_zip).unwrap();
        let mut response_reader = response.body_mut().as_reader();
        std::io::copy(&mut response_reader, &mut dest).unwrap();
        drop(dest);
        let actual = sha256_hex(&std::fs::read(&cache_zip).unwrap());
        assert!(
            actual == expected,
            "downloaded tdjson archive SHA-256 mismatch for {zip_name}: got {actual}, expected {expected}"
        );
    }
    std::fs::copy(&cache_zip, &zip_path).unwrap();

    let mut archive = zip::ZipArchive::new(File::open(&zip_path).unwrap()).unwrap();

    for i in 0..archive.len() {
        let mut file = archive.by_index(i).unwrap();
        // zip 9: ZipFile::name returns a Result (vitlav 6b06864).
        let name = match file.name() {
            Ok(name) => name.into_owned(),
            Err(error) => panic!("tdjson archive entry {i} has no readable name: {error}"),
        };
        let outpath = Path::new(&out_dir).join(&name);

        if name.ends_with('/') {
            std::fs::create_dir_all(&outpath).unwrap();
        } else {
            if let Some(p) = outpath.parent()
                && !p.exists()
            {
                std::fs::create_dir_all(p).unwrap();
            }
            let mut outfile = File::create(&outpath).unwrap();
            std::io::copy(&mut file, &mut outfile).unwrap();
        }

        // Get and set permissions
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if let Some(mode) = file.unix_mode() {
                std::fs::set_permissions(&outpath, std::fs::Permissions::from_mode(mode)).unwrap();
            }
        }
    }

    let _ = std::fs::remove_file(&zip_path);
}

fn main() -> std::io::Result<()> {
    // The build script of a crate uses only the `build` module: no API
    // to generate and no tdjson to link (vitlav ebbae74).
    if cfg!(feature = "build-script") {
        return Ok(());
    }

    #[cfg(all(feature = "docs", feature = "pkg-config"))]
    compile_error!(
        "feature \"docs\" and feature \"pkg-config\" cannot be enabled at the same time"
    );
    #[cfg(all(feature = "docs", feature = "download-tdlib"))]
    compile_error!(
        "feature \"docs\" and feature \"download-tdlib\" cannot be enabled at the same time"
    );
    #[cfg(all(feature = "pkg-config", feature = "download-tdlib"))]
    compile_error!(
        "feature \"pkg-config\" and feature \"download-tdlib\" cannot be enabled at the same time"
    );
    #[cfg(all(feature = "static", feature = "pkg-config"))]
    compile_error!(
        "feature \"static\" and feature \"pkg-config\" cannot be enabled at the same time"
    );

    println!("cargo:rerun-if-changed=build.rs");
    // Single source for `tdlib_rs::TDLIB_VERSION` (lib-session-2, S7): the
    // crate must not repeat the pinned version literal.
    println!("cargo:rustc-env=TDLIB_RS_TDLIB_VERSION={TDLIB_VERSION}");
    // Local patch: regenerated types must track schema edits (see ../README.md).
    println!("cargo:rerun-if-changed=tl/api.tl");
    // Pin files are build inputs too: editing a hash must re-run the
    // verification, otherwise a stale success is cached (lib-session-2, S7).
    println!("cargo:rerun-if-changed=tl/generated.sha256");
    println!("cargo:rerun-if-changed=tdjson.sha256");
    #[cfg(feature = "download-tdlib")]
    println!("cargo:rerun-if-env-changed=TDLIB_RS_DOWNLOAD_URL");

    #[cfg(feature = "local-tdlib")]
    println!("cargo:rerun-if-env-changed=LOCAL_TDLIB_PATH");

    // It requires the following variables to be set:
    // - export PKG_CONFIG_PATH=$HOME/lib/tdlib/lib/pkgconfig/:$PKG_CONFIG_PATH
    // - export LD_LIBRARY_PATH=$HOME/lib/tdlib/lib/:$LD_LIBRARY_PATH
    #[cfg(feature = "pkg-config")]
    let tdjson_version = system_deps::Config::new()
        .probe()
        .unwrap()
        .get_by_name("tdjson")
        .map(|lib| lib.version.clone());
    #[cfg(feature = "pkg-config")]
    let tl_schema = local_tdlib::detect_pkgconfig().tl_schema.or_else(|| {
        pkg_config::get_variable("tdjson", "tl_schema")
            .ok()
            .filter(|file| !file.is_empty())
    });
    // The version and the schema of the TDLib in LOCAL_TDLIB_PATH
    #[cfg(feature = "local-tdlib")]
    let local_info =
        local_tdlib::detect(Path::new(&env::var("LOCAL_TDLIB_PATH").expect(
            "The LOCAL_TDLIB_PATH env variable must be set to the path of the tdlib folder",
        )));
    #[cfg(feature = "local-tdlib")]
    let (tdjson_version, tl_schema) = (local_info.version, local_info.tl_schema);
    #[cfg(not(any(feature = "pkg-config", feature = "local-tdlib")))]
    let (tdjson_version, tl_schema): (Option<String>, Option<String>) = (None, None);

    // Prevent linking libraries to avoid documentation failure
    #[cfg(not(feature = "docs"))]
    {
        #[cfg(feature = "download-tdlib")]
        {
            // Vitlav f3bc555: the prebuilt is pinned 1.8.61; an override
            // schema would no longer match the downloaded library.
            if env::var("TDLIB_RS_TL_FILE").is_ok() {
                println!(
                    "cargo:warning=tdlib-rs: download-tdlib provides the prebuilt TDLib \
                     {TDLIB_VERSION}, but TDLIB_RS_TL_FILE overrides the schema; the API will \
                     not match the downloaded library unless it is the schema of \
                     TDLib {TDLIB_VERSION}. For a newer TDLib use the local-tdlib or \
                     pkg-config feature"
                );
            }
            download_tdlib();
        }

        // It requires the following variable to be set:
        // - export LOCAL_TDLIB_PATH=$HOME/lib/tdlib
        #[cfg(feature = "local-tdlib")]
        copy_local_tdlib();

        #[cfg(feature = "download-tdlib")]
        generic_build(TDLIB_VERSION);
        #[cfg(feature = "local-tdlib")]
        generic_build(tdjson_version.as_deref().unwrap_or(TDLIB_VERSION));
    }

    let out_dir = env::var("OUT_DIR").unwrap();

    println!("cargo:rerun-if-env-changed=TDLIB_RS_TL_FILE");
    let tl_file = tl_file(tdjson_version.as_deref(), tl_schema);
    println!("cargo:rerun-if-changed={tl_file}");
    println!("cargo:warning=tdlib-rs: generating the API from {tl_file}");
    let definitions = load_tl(&tl_file)?;

    let mut file = BufWriter::new(File::create(Path::new(&out_dir).join("generated.rs"))?);

    generate_rust_code(&mut file, &definitions, cfg!(feature = "bots-only-api"))?;

    file.flush()?;
    drop(file);

    // Local patch (TDRS-2, lib-session-1 L2): the generator emits
    // typed decode errors itself; verify the shape held.
    let generated_path = Path::new(&out_dir).join("generated.rs");
    let source = std::fs::read_to_string(&generated_path)?;
    assert_generated_fallible(&source);
    assert_generated_pinned(&source, &tl_file);

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{assert_generated_fallible, parse_sha256_file, sha256_hex};

    #[test]
    fn sha256_matches_known_vectors() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn sha256_file_parsing_finds_the_zip_entry() {
        let contents = "\
            AAAA  tdlib-1.8.61-linux-x86_64.zip\n\
            BBBB  tdlib-1.8.61-windows-x86_64.zip\n";
        assert_eq!(
            parse_sha256_file(contents, "tdlib-1.8.61-windows-x86_64.zip"),
            Some("bbbb".to_owned())
        );
        assert_eq!(parse_sha256_file(contents, "tdlib-1.8.61-macos.zip"), None);
    }

    const SAMPLE: &str = "\
    pub async fn get_chat(chat_id: i64, client_id: i32) -> Result<crate::enums::Chat, crate::types::Error> {
        let request = json!({\"@type\": \"getChat\", \"chat_id\": chat_id});
        let response = send_request(client_id, request).await;
        if response[\"@type\"] == \"error\" {
            return Err(serde_json::from_value(response).unwrap())
        }
        Ok(serde_json::from_value(response).unwrap())
    }
";

    /// The sample after the vendored generator's fallible epilogue:
    /// decode failures carry the function name and the serde
    /// position only (never the error Display, which can quote the
    /// offending payload value).
    const FALLIBLE_SAMPLE: &str = "\
    pub async fn get_chat(chat_id: i64, client_id: i32) -> Result<crate::enums::Chat, crate::types::Error> {
        let response = send_request(client_id, request).await;
        if response[\"@type\"] == \"error\" {
            return Err(serde_json::from_value(response).unwrap_or_else(|error| crate::types::Error { code: -1, message: format!(\"decode failure in get_chat at line {} column {}\", error.line(), error.column()) }))
        }
        serde_json::from_value(response).map_err(|error| crate::types::Error { code: -1, message: format!(\"decode failure in get_chat at line {} column {}\", error.line(), error.column()) })
    }
";

    #[test]
    fn fallible_shape_passes_the_guard() {
        assert!(FALLIBLE_SAMPLE.contains("decode failure in get_chat"));
        assert!(FALLIBLE_SAMPLE.contains("error.line()"));
        assert!(FALLIBLE_SAMPLE.contains("error.column()"));
        assert!(!FALLIBLE_SAMPLE.contains("{error}"));
        assert_generated_fallible(FALLIBLE_SAMPLE);
    }

    #[test]
    #[should_panic(expected = "generated code regressed")]
    fn unwrap_sites_fail_the_build() {
        assert_generated_fallible(SAMPLE);
    }

    #[test]
    #[should_panic(expected = "generated code changed shape")]
    fn missing_decode_sites_fail_the_build() {
        assert_generated_fallible("pub async fn f() {}\n");
    }

    /// L3: generation from the pinned schema is deterministic and
    /// matches the committed pin in tl/generated.sha256.
    #[test]
    fn regen_from_pinned_schema_is_deterministic_and_pinned() {
        use super::{generate_rust_code, load_tl, sha256_hex};
        use std::path::Path;
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let tl = root.join("tl/api_1.8.61.tl");
        let definitions = load_tl(tl.to_str().expect("utf8 path")).expect("pinned schema parses");
        let mut first = Vec::new();
        let mut second = Vec::new();
        generate_rust_code(&mut first, &definitions, false).expect("generation succeeds");
        generate_rust_code(&mut second, &definitions, false).expect("generation succeeds");
        assert_eq!(first, second, "generation is not deterministic");
        let source = String::from_utf8(first).expect("generated code is utf8");
        super::assert_generated_fallible(&source);
        let pin =
            std::fs::read_to_string(root.join("tl/generated.sha256")).expect("pin file readable");
        let expected = super::parse_sha256_file(&pin, "generated.rs")
            .expect("pin file has a generated.rs entry");
        assert_eq!(
            sha256_hex(source.as_bytes()),
            expected,
            "generated output drifted from tl/generated.sha256"
        );
    }
}
