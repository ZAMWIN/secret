//! Windows taskbar unread overlay.
//!
//! Builds a 16×16 red badge with a white digit (capped at `9+`) and installs it
//! through `ITaskbarList3::SetOverlayIcon`. Zero unread clears the overlay.
//! The pixel builder is platform-independent and unit-tested; only the final
//! GDI/COM handoff is `cfg(windows)`.

/// Badge edge in pixels.
pub const EDGE: usize = 16;

/// 3×5 bitmask font for digits and `+`, from left column to right.
const GLYPHS: [[u8; 3]; 11] = [
    [7, 5, 7], // 0
    [4, 2, 4], // 1 (narrow, centred by the renderer)
    [7, 3, 6], // 2
    [7, 3, 7], // 3
    [5, 3, 7], // 4
    [6, 3, 7], // 5
    [6, 5, 7], // 6
    [7, 1, 2], // 7
    [7, 5, 7], // 8
    [7, 3, 7], // 9
    [0, 7, 4], // +
];

/// Draw a badge into BGRA pixels; `count > 9` renders `9+`.
#[must_use]
pub fn icon_pixels(count: u32) -> Vec<u8> {
    let label: Vec<usize> = if count > 9 {
        vec![9, 10]
    } else {
        vec![count as usize]
    };
    let glyph_width = label.len() * 4 - 1;
    let left = (EDGE - glyph_width) / 2;
    let top = (EDGE - 5) / 2;
    let mut pixels = vec![0u8; EDGE * EDGE * 4];
    for y in 0..EDGE {
        for x in 0..EDGE {
            let dx = x.abs_diff(7);
            let dy = y.abs_diff(7);
            let inside_circle = dx * dx + dy * dy <= 56;
            let index = (y * EDGE + x) * 4;
            if inside_circle {
                pixels[index] = 0x35; // B
                pixels[index + 1] = 0x39; // G
                pixels[index + 2] = 0xe5; // R (danger #e53935)
                pixels[index + 3] = 0xff; // A
            }
        }
    }
    for (slot, glyph) in label.iter().enumerate() {
        let bits = GLYPHS[*glyph];
        for (column, &byte) in bits.iter().enumerate() {
            for row in 0..5 {
                if byte & (1 << (4 - row)) == 0 {
                    continue;
                }
                let x = left + slot * 4 + column;
                let y = top + row;
                if x >= EDGE || y >= EDGE {
                    continue;
                }
                let index = (y * EDGE + x) * 4;
                pixels[index] = 0xff;
                pixels[index + 1] = 0xff;
                pixels[index + 2] = 0xff;
                pixels[index + 3] = 0xff;
            }
        }
    }
    pixels
}

/// Install or clear the overlay for our main window.
pub fn set_overlay(count: u32) {
    #[cfg(windows)]
    install(count);
    #[cfg(not(windows))]
    let _ = count;
}

#[cfg(windows)]
fn install(count: u32) {
    use windows::core::GUID;
    use windows::Win32::Graphics::Gdi::CreateBitmap;
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::UI::Shell::ITaskbarList3;
    use windows::Win32::UI::WindowsAndMessaging::{CreateIconIndirect, ICONINFO};
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

    // SAFETY: COM initialization is idempotent per thread; failure simply
    // leaves the overlay unset for this tick.
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    // SAFETY: GetForegroundWindow has no preconditions; a null handle is
    // tolerated by the next call, leaving pid 0 and returning early below.
    let hwnd = unsafe { GetForegroundWindow() };
    let mut pid = 0u32;
    // SAFETY: pid outlives the call and &mut pid is valid for its duration;
    // an invalid hwnd simply leaves pid untouched at 0.
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&raw mut pid));
    }
    if pid != std::process::id() {
        return;
    }
    // CLSID_TaskbarList.
    let clsid = GUID::from_values(
        0x56FD_F344,
        0xFD6D,
        0x11D0,
        [0x95, 0x8A, 0x00, 0x60, 0x97, 0xC9, 0xA0, 0x90],
    );
    // SAFETY: standard in-process COM activation of the shell taskbar object.
    let taskbar: ITaskbarList3 =
        match unsafe { CoCreateInstance(&raw const clsid, None, CLSCTX_INPROC_SERVER) } {
            Ok(taskbar) => taskbar,
            Err(_) => return,
        };
    if count == 0 {
        // SAFETY: a null icon clears the overlay.
        let _ = unsafe {
            taskbar.SetOverlayIcon(
                hwnd,
                windows::Win32::UI::WindowsAndMessaging::HICON::default(),
                None,
            )
        };
        return;
    }
    let pixels = icon_pixels(count);
    let Ok(edge) = i32::try_from(EDGE) else {
        return;
    };
    let mask = [0u8; EDGE * EDGE / 8];
    // SAFETY: the buffers live for the duration of the DIB calls.
    let (color, mask_bitmap) = unsafe {
        let color = CreateBitmap(edge, edge, 1, 32, Some(pixels.as_ptr().cast()));
        let mask_bitmap = CreateBitmap(edge, edge, 1, 1, Some(mask.as_ptr().cast()));
        (color, mask_bitmap)
    };
    if color.is_invalid() || mask_bitmap.is_invalid() {
        return;
    }
    let info = ICONINFO {
        fIcon: true.into(),
        xHotspot: 0,
        yHotspot: 0,
        hbmMask: mask_bitmap,
        hbmColor: color,
    };
    // SAFETY: both bitmaps are valid DIB sections created above.
    let Ok(icon) = (unsafe { CreateIconIndirect(&raw const info) }) else {
        return;
    };
    // SAFETY: the icon handle is owned by the taskbar after the call.
    let _ = unsafe { taskbar.SetOverlayIcon(hwnd, icon, None) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn badge_has_transparent_corners_and_a_red_center() {
        let pixels = icon_pixels(3);
        assert_eq!(pixels.len(), EDGE * EDGE * 4);
        assert_eq!(pixels[3], 0);
        let center = ((7 * EDGE + 7) * 4) + 3;
        assert_eq!(pixels[center], 0xff);
    }

    #[test]
    fn counts_over_nine_render_plus_suffix() {
        let nine = icon_pixels(9);
        let over = icon_pixels(12);
        assert_ne!(nine, over);
    }
}
