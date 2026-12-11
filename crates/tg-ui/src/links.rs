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
    if !is_web_link(url) {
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
    imp::open(&path.to_string_lossy())
}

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

#[cfg(not(windows))]
mod imp {
    use anyhow::{bail, Result};

    pub fn open(_url: &str) -> Result<()> {
        bail!("opening links is only implemented on Windows")
    }
}

#[cfg(test)]
mod tests {
    use super::is_web_link;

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
