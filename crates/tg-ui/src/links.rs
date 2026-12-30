//! Launch web links in the system browser.
//!
//! Only `http` and `https` URLs are accepted, so message text cannot ask the
//! shell to run an arbitrary protocol handler.

/// Whether `url` is a web link this client is willing to open.
pub fn is_web_link(url: &str) -> bool {
    let lowered = url.trim().to_ascii_lowercase();
    (lowered.starts_with("http://") || lowered.starts_with("https://"))
        && !lowered.contains(char::is_whitespace)
}

/// Open a web link through the platform shell.
pub fn open(url: &str) -> anyhow::Result<()> {
    if !is_web_link(url) || crate::proxy_link::parse(url).is_some() {
        anyhow::bail!("refusing to open a non-web link");
    }
    imp::open(url.trim())
}

/// Whether a downloaded file may be handed to the system player/viewer:
/// media and plain documents only, never executables or scripts.
pub fn is_openable_media_path(path: &std::path::Path) -> bool {
    matches!(
        path.extension()
            .and_then(|extension| extension.to_str())
            .map(str::to_ascii_lowercase)
            .as_deref(),
        Some(
            "mp3"
                | "wav"
                | "ogg"
                | "opus"
                | "m4a"
                | "flac"
                | "mp4"
                | "mov"
                | "webm"
                | "gif"
                | "pdf"
                | "txt"
                | "md"
                | "jpg"
                | "jpeg"
                | "png"
                | "webp"
        )
    )
}

/// Open a downloaded media file in the platform's default application.
pub fn open_path(path: &std::path::Path) -> anyhow::Result<()> {
    if !is_openable_media_path(path) {
        anyhow::bail!("refusing to open this file type");
    }
    #[cfg(target_os = "linux")]
    {
        let absolute = std::path::absolute(path)?;
        imp::launch(absolute.as_os_str())
    }
    #[cfg(not(target_os = "linux"))]
    imp::open(&path.to_string_lossy())
}

/// Open targets validated by the web-link and media allowlists via `ShellExecuteW`.
/// Automated tests must stop at validation to avoid launching external applications.
#[cfg(windows)]
mod imp {
    use anyhow::{bail, Result};
    use windows::core::HSTRING;
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    pub fn open(url: &str) -> Result<()> {
        let operation = HSTRING::from("open");
        let file = HSTRING::from(url);
        // SAFETY: both strings outlive the call and the shell copies them.
        let result = unsafe { ShellExecuteW(None, &operation, &file, None, None, SW_SHOWNORMAL) };
        // ShellExecuteW reports success with a value greater than 32.
        if result.0 as usize <= 32 {
            bail!("the shell could not open the link");
        }
        Ok(())
    }
}

#[cfg(any(target_os = "linux", test))]
fn desktop_opener(target: &std::ffi::OsStr) -> std::process::Command {
    use std::process::{Command, Stdio};
    let mut command = Command::new("xdg-open");
    command
        .arg(target)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command
}

#[cfg(target_os = "linux")]
mod imp {
    pub fn open(url: &str) -> anyhow::Result<()> {
        launch(std::ffi::OsStr::new(url))
    }

    pub(super) fn launch(target: &std::ffi::OsStr) -> anyhow::Result<()> {
        let status = super::desktop_opener(target).status()?;
        anyhow::ensure!(status.success(), "the desktop could not open the item");
        Ok(())
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
mod imp {
    use anyhow::{bail, Result};

    pub fn open(_url: &str) -> Result<()> {
        bail!("opening links is unavailable on this platform")
    }
}

#[cfg(test)]
mod tests {
    use super::is_web_link;

    #[test]
    fn linux_opener_receives_a_single_absolute_argument() {
        use std::path::Path;
        let path = Path::new("/tmp/sample file;name.pdf");
        let command = super::desktop_opener(path.as_os_str());
        assert_eq!(command.get_program(), "xdg-open");
        assert_eq!(command.get_args().collect::<Vec<_>>(), [path.as_os_str()]);
    }

    #[test]
    fn only_media_and_document_paths_open_externally() {
        use std::path::Path;

        assert!(super::is_openable_media_path(Path::new("voice.ogg")));
        assert!(super::is_openable_media_path(Path::new("clip.MP4")));
        assert!(super::is_openable_media_path(Path::new("doc.pdf")));
        assert!(super::is_openable_media_path(Path::new("song.mp3")));
        assert!(!super::is_openable_media_path(Path::new("setup.exe")));
        assert!(!super::is_openable_media_path(Path::new("script.bat")));
        assert!(!super::is_openable_media_path(Path::new("archive.zip")));
        assert!(!super::is_openable_media_path(Path::new("noext")));
    }

    #[test]
    fn double_trailing_and_ads_extensions_do_not_open() {
        use std::path::Path;

        // Final extension wins: a media-looking stem must not smuggle
        // an executable/script final extension through.
        assert!(!super::is_openable_media_path(Path::new("a.mp3.exe")));
        assert!(!super::is_openable_media_path(Path::new("a.mp3.")));
        assert!(!super::is_openable_media_path(Path::new("a.mp3 ")));
        assert!(!super::is_openable_media_path(Path::new("a.mp3:stream")));
    }

    #[test]
    fn executable_and_script_extensions_do_not_open() {
        use std::path::Path;

        for name in [
            "x.lnk", "x.scr", "x.js", "x.hta", "x.bat", "x.cmd", "x.ps1", "x.msi", "x.jar",
        ] {
            assert!(
                !super::is_openable_media_path(Path::new(name)),
                "{name} must not open"
            );
        }
    }

    #[test]
    fn executable_extensions_with_path_separators_do_not_open() {
        use std::path::Path;

        assert!(!super::is_openable_media_path(Path::new("dir/x.exe")));
        assert!(!super::is_openable_media_path(Path::new("dir\\x.lnk")));
        assert!(!super::is_openable_media_path(Path::new(
            "C:\\tmp\\a.mp3.exe"
        )));
        assert!(!super::is_openable_media_path(Path::new(
            "C:/tmp/deep/x.ps1"
        )));
        // A media extension at the end of a path still opens.
        assert!(super::is_openable_media_path(Path::new("dir/song.mp3")));
        assert!(super::is_openable_media_path(Path::new("dir\\clip.mp4")));
    }

    #[test]
    fn only_web_links_are_accepted() {
        assert!(is_web_link("https://example.com/a?b=c"));
        assert!(is_web_link("HTTP://example.com"));
        assert!(!is_web_link("file:///C:/Windows/System32/calc.exe"));
        assert!(!is_web_link("javascript:alert(1)"));
        assert!(!is_web_link("tg://resolve?domain=telegram"));
        assert!(!is_web_link("https://example.com/ space"));
        assert!(!is_web_link(""));
    }
}
