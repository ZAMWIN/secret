//! Access to the vendored Runeicons interface glyphs.
//!
//! Icons are compiled into the repository under `assets/icons/`; outline
//! variants are used when inactive and `-fill` variants when active. The
//! absolute path is derived from `CARGO_MANIFEST_DIR` so the binary works from
//! any current directory.

use std::path::PathBuf;

use iced::widget::svg;

/// Resolve an icon name to its vendored SVG path.
pub fn path(name: &str) -> PathBuf {
    PathBuf::from(format!(
        "{}/../../assets/icons/{name}.svg",
        env!("CARGO_MANIFEST_DIR")
    ))
}

/// Iced SVG handle for an icon name.
pub fn handle(name: &str) -> svg::Handle {
    svg::Handle::from_path(path(name))
}

/// Sized SVG element from a semantic icon name.
pub fn icon(name: &str, size: u16) -> iced::widget::Svg<'_> {
    svg(handle(name))
        .width(u32::from(size))
        .height(u32::from(size))
}

/// Outline when inactive, filled when active.
pub fn stateful(name: &str, active: bool) -> svg::Handle {
    if active {
        handle(&format!("{name}-fill"))
    } else {
        handle(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_vendored_icons() {
        assert!(path("search")
            .to_string_lossy()
            .ends_with("assets/icons/search.svg"));
        assert!(path("archive-fill")
            .to_string_lossy()
            .ends_with("archive-fill.svg"));
    }
}
