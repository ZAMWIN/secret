//! Windows taskbar overlay for the main inbox's unread count.

use slint::winit_030::{
    winit::raw_window_handle::{HasWindowHandle as _, RawWindowHandle},
    WinitWindowAccessor as _,
};
use windows::core::HSTRING;
use windows::Win32::Foundation::{HWND, RPC_E_CHANGED_MODE};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED,
};
use windows::Win32::UI::Shell::{ITaskbarList3, TaskbarList};
use windows::Win32::UI::WindowsAndMessaging::{CreateIcon, DestroyIcon, HICON};

const SIZE: usize = 16;
const DIGITS: [[u8; 5]; 10] = [
    [7, 5, 5, 5, 7],
    [2, 6, 2, 2, 7],
    [7, 1, 7, 4, 7],
    [7, 1, 7, 1, 7],
    [5, 5, 7, 1, 1],
    [7, 4, 7, 1, 7],
    [7, 4, 7, 5, 7],
    [7, 1, 1, 1, 1],
    [7, 5, 7, 5, 7],
    [7, 5, 7, 1, 7],
];

fn pixels(unread: i32) -> ([u8; SIZE * 2], [u8; SIZE * SIZE * 4]) {
    let mut mask = [u8::MAX; SIZE * 2];
    let mut color = [0; SIZE * SIZE * 4];
    let mut set = |x: usize, y: usize, color_value: [u8; 4]| {
        mask[y * 2 + x / 8] &= !(0x80 >> (x % 8));
        let offset = (y * SIZE + x) * 4;
        color[offset..offset + 4].copy_from_slice(&color_value);
    };
    for y in 0..SIZE {
        for x in 0..SIZE {
            let dx = x as i32 * 2 - 15;
            let dy = y as i32 * 2 - 15;
            if dx * dx + dy * dy <= 225 {
                set(x, y, [53, 58, 205, 255]);
            }
        }
    }
    let label = unread.clamp(0, 99).to_string();
    let start = (SIZE + 1 - 4 * label.len()) / 2;
    for (index, digit) in label.bytes().enumerate() {
        for (y, bits) in DIGITS[usize::from(digit - b'0')].iter().enumerate() {
            for x in 0..3 {
                if bits & (4 >> x) != 0 {
                    set(start + index * 4 + x, 5 + y, [255; 4]);
                }
            }
        }
    }
    (mask, color)
}

pub(super) fn update(window: &slint::Window, unread: i32) {
    window.with_winit_window(|window| {
        if let Ok(handle) = window.window_handle() {
            if let RawWindowHandle::Win32(handle) = handle.as_raw() {
                let hwnd = HWND(handle.hwnd.get() as *mut _);
                if let Err(error) = overlay(hwnd, unread) {
                    tracing::debug!(%error, "could not update taskbar overlay");
                }
            }
        }
    });
}

fn overlay(hwnd: HWND, unread: i32) -> windows::core::Result<()> {
    // SAFETY: The winit HWND remains live on this GUI thread throughout the call.
    // The apartment and icon are released after the taskbar copies the icon.
    unsafe {
        let apartment = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        if apartment != RPC_E_CHANGED_MODE {
            apartment.ok()?;
        }
        let result = (|| {
            let bar: ITaskbarList3 = CoCreateInstance(&TaskbarList, None, CLSCTX_INPROC_SERVER)?;
            bar.HrInit()?;
            if unread <= 0 {
                return bar.SetOverlayIcon(hwnd, HICON::default(), &HSTRING::new());
            }
            let (mask, color) = pixels(unread);
            let icon = CreateIcon(
                None,
                SIZE as i32,
                SIZE as i32,
                1,
                32,
                mask.as_ptr(),
                color.as_ptr(),
            )?;
            let result = bar.SetOverlayIcon(
                hwnd,
                icon,
                &HSTRING::from(format!("{unread} unread messages")),
            );
            let _ = DestroyIcon(icon);
            result
        })();
        if apartment.is_ok() {
            CoUninitialize();
        }
        result
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn overlay_has_transparent_corners_and_distinct_digits() {
        let (mask, one) = super::pixels(1);
        let (_, two) = super::pixels(2);
        assert_eq!(mask[0] & 0x80, 0x80);
        assert_ne!(one, two);
        assert_eq!(super::pixels(i32::MAX), super::pixels(99));
    }
}
