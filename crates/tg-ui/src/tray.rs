//! System tray icon + balloon notifications (ADR 0012 phase 2).
//!
//! Windows-gated like `taskbar.rs`: a hidden message-only window on
//! its own thread owns the `Shell_NotifyIconW` registration; tray
//! clicks bridge back into the iced loop through a tokio mpsc
//! consumed by the shell subscription. Mock mode skips registration.

/// Subscribe once, including when the icon starts disabled.
pub fn events_stream(
) -> std::pin::Pin<Box<dyn iced::futures::Stream<Item = crate::message::Message> + Send>> {
    match take_receiver() {
        Some(rx) => Box::pin(iced::futures::stream::unfold(rx, |mut rx| async move {
            rx.recv()
                .await
                .map(|_| (crate::message::Message::TrayClicked, rx))
        })),
        None => Box::pin(iced::futures::stream::pending()),
    }
}

/// Click reported from the tray thread (left button up / double-click).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayEvent {
    Clicked,
}

/// Shared handle to the installed tray icon.
#[cfg(windows)]
pub struct TrayShared {
    hwnd: isize,
    uid: u32,
}

#[cfg(not(windows))]
pub struct TrayShared;

#[cfg(all(test, windows))]
pub(crate) fn test_handle() -> std::sync::Arc<TrayShared> {
    std::sync::Arc::new(TrayShared { hwnd: 0, uid: 0 })
}

pub type TrayReceiver = tokio::sync::mpsc::UnboundedReceiver<TrayEvent>;

#[cfg(windows)]
static EVENTS: std::sync::OnceLock<tokio::sync::mpsc::UnboundedSender<TrayEvent>> =
    std::sync::OnceLock::new();

/// Take the event receiver once (shell subscription start).
#[cfg(windows)]
pub fn take_receiver() -> Option<TrayReceiver> {
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    EVENTS.set(tx).ok()?;
    Some(rx)
}

#[cfg(not(windows))]
pub fn take_receiver() -> Option<TrayReceiver> {
    None
}

/// Install the tray icon on its own message thread. Returns `None`
/// on any Win32 failure (the app runs fine without a tray).
#[cfg(windows)]
pub fn install() -> Option<std::sync::Arc<TrayShared>> {
    use std::sync::mpsc as std_mpsc;

    let (ready_tx, ready_rx) = std_mpsc::sync_channel(1);
    std::thread::Builder::new()
        .name("tg-tray".into())
        .spawn(move || tray_thread(ready_tx))
        .ok()?;
    let hwnd = ready_rx.recv().ok()??;
    Some(std::sync::Arc::new(TrayShared { hwnd, uid: 1 }))
}

#[cfg(not(windows))]
pub fn install() -> Option<std::sync::Arc<TrayShared>> {
    None
}

#[cfg(windows)]
impl TrayShared {
    /// Show a balloon tip (best-effort; failures are silent).
    pub fn show_balloon(&self, title: &str, body: &str) {
        use windows::Win32::UI::Shell::{
            Shell_NotifyIconW, NIF_INFO, NIIF_INFO, NIM_MODIFY, NOTIFYICONDATAW,
        };
        let mut data = NOTIFYICONDATAW {
            cbSize: u32::try_from(size_of::<NOTIFYICONDATAW>()).unwrap_or_default(),
            hWnd: windows::Win32::Foundation::HWND(self.hwnd as *mut _),
            uID: self.uid,
            uFlags: NIF_INFO,
            dwInfoFlags: NIIF_INFO,
            ..Default::default()
        };
        copy_wide(&mut data.szInfoTitle, title);
        copy_wide(&mut data.szInfo, body);
        // SAFETY: data is a valid NOTIFYICONDATAW for a registered icon.
        unsafe {
            data.Anonymous.uTimeout = 5000;
            let _ = Shell_NotifyIconW(NIM_MODIFY, &raw const data);
        }
    }
}

#[cfg(windows)]
impl Drop for TrayShared {
    fn drop(&mut self) {
        use windows::Win32::UI::Shell::{Shell_NotifyIconW, NIM_DELETE, NOTIFYICONDATAW};
        use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};

        if self.hwnd == 0 {
            return;
        }
        let data = NOTIFYICONDATAW {
            cbSize: u32::try_from(size_of::<NOTIFYICONDATAW>()).unwrap_or_default(),
            hWnd: windows::Win32::Foundation::HWND(self.hwnd as *mut _),
            uID: self.uid,
            ..Default::default()
        };
        // SAFETY: the registered window owns this icon. WM_CLOSE carries no
        // pointers and must target the window for DefWindowProcW to destroy it.
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &raw const data);
            let _ = PostMessageW(
                Some(data.hWnd),
                WM_CLOSE,
                windows::Win32::Foundation::WPARAM(0),
                windows::Win32::Foundation::LPARAM(0),
            );
        }
    }
}

#[cfg(not(windows))]
impl TrayShared {
    pub fn show_balloon(&self, _title: &str, _body: &str) {}
}

#[cfg(windows)]
fn copy_wide(dst: &mut [u16], value: &str) {
    let units: Vec<u16> = value.encode_utf16().collect();
    let n = units.len().min(dst.len() - 1);
    dst[..n].copy_from_slice(&units[..n]);
    dst[n] = 0;
}

#[cfg(windows)]
const TRAY_CALLBACK: u32 = 0x8001; // WM_APP + 1

#[cfg(windows)]
fn tray_thread(ready: std::sync::mpsc::SyncSender<Option<isize>>) {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::HINSTANCE;
    use windows::Win32::Graphics::Gdi::{DeleteObject, HGDIOBJ};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::Shell::{
        Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NOTIFYICONDATAW,
    };
    use windows::Win32::UI::WindowsAndMessaging::HWND_MESSAGE;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, RegisterClassW,
        TranslateMessage, MSG, WINDOW_EX_STYLE, WINDOW_STYLE, WNDCLASSW,
    };

    // SAFETY: wnd_proc is a plain extern fn with no captured state; it
    // only reads the message parameters and forwards clicks to the
    // process-wide EVENTS sender initialized by the Iced subscription.
    unsafe extern "system" fn wnd_proc(
        hwnd: windows::Win32::Foundation::HWND,
        msg: u32,
        wparam: windows::Win32::Foundation::WPARAM,
        lparam: windows::Win32::Foundation::LPARAM,
    ) -> windows::Win32::Foundation::LRESULT {
        // WM_APP (0x8000) + 1 callback; mouse messages in loword.
        if msg == TRAY_CALLBACK {
            let mouse = u32::try_from(lparam.0 & 0xffff).unwrap_or_default();
            if mouse == 0x0202 || mouse == 0x0203 {
                if let Some(sender) = EVENTS.get() {
                    let _ = sender.send(TrayEvent::Clicked);
                }
            }
            return windows::Win32::Foundation::LRESULT(0);
        }
        if msg == 0x0002 {
            // WM_DESTROY
            windows::Win32::UI::WindowsAndMessaging::PostQuitMessage(0);
            return windows::Win32::Foundation::LRESULT(0);
        }
        // SAFETY: standard DefWindowProcW forwarding for all other msgs.
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }

    let class_name: Vec<u16> = "tg_rs_tray\0".encode_utf16().collect();
    // SAFETY: GetModuleHandleW(null) returns this process's instance.
    let instance = unsafe { GetModuleHandleW(PCWSTR::null()) }.unwrap_or_default();
    let wc = WNDCLASSW {
        style: windows::Win32::UI::WindowsAndMessaging::WNDCLASS_STYLES(0),
        lpfnWndProc: Some(wnd_proc),
        hInstance: HINSTANCE(instance.0),
        lpszClassName: PCWSTR(class_name.as_ptr()),
        ..Default::default()
    };
    // SAFETY: wc is fully initialized; class registration failure other
    // than "already exists" is treated as fatal for the tray only.
    let _ = unsafe { RegisterClassW(&raw const wc) };

    let hwnd = match unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(class_name.as_ptr()),
            PCWSTR::null(),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(HINSTANCE(instance.0)),
            None,
        )
    } {
        Ok(hwnd) if !hwnd.is_invalid() => hwnd,
        _ => {
            let _ = ready.send(None);
            return;
        }
    };

    let Some((hicon, color_bmp, mask_bmp)) = make_tray_icon() else {
        let _ = ready.send(None);
        return;
    };

    let mut data = NOTIFYICONDATAW {
        cbSize: u32::try_from(size_of::<NOTIFYICONDATAW>()).unwrap_or_default(),
        hWnd: hwnd,
        uID: 1,
        uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
        uCallbackMessage: TRAY_CALLBACK,
        hIcon: hicon,
        ..Default::default()
    };
    copy_wide(&mut data.szTip, "tg-rs");
    // SAFETY: data fully initialized for NIM_ADD on a live window.
    let added = unsafe { Shell_NotifyIconW(NIM_ADD, &raw const data).as_bool() };
    if added {
        if ready.send(Some(hwnd.0 as isize)).is_ok() {
            // SAFETY: dispatch only messages received for this thread.
            unsafe {
                let mut msg = MSG::default();
                while GetMessageW(&raw mut msg, None, 0, 0).0 > 0 {
                    let _ = TranslateMessage(&raw const msg);
                    DispatchMessageW(&raw const msg);
                }
            }
        } else {
            // SAFETY: registration succeeded but no handle took ownership.
            unsafe {
                let _ = Shell_NotifyIconW(windows::Win32::UI::Shell::NIM_DELETE, &raw const data);
            }
        }
    } else {
        let _ = ready.send(None);
    }
    // SAFETY: bitmaps were created by make_tray_icon on this thread
    // and are no longer referenced after the pump exits.
    unsafe {
        let _ = DeleteObject(HGDIOBJ(color_bmp.0.cast()));
        let _ = DeleteObject(HGDIOBJ(mask_bmp.0.cast()));
        let _ = windows::Win32::UI::WindowsAndMessaging::DestroyIcon(hicon);
    }
}

/// 32x32 tray icon pixels (BGRA, top-down): rounded-square blue tile
/// with a white paper-plane wedge. Pure and unit-tested.
fn tray_icon_pixels() -> Vec<u8> {
    const S: i32 = 32;
    let mut px = vec![0u8; (S * S * 4) as usize];
    let inside = |x: i32, y: i32| {
        let r = 7;
        if x < 0 || y < 0 || x >= S || y >= S {
            return false;
        }
        let cx = x.min(S - 1 - x);
        let cy = y.min(S - 1 - y);
        if cx >= r || cy >= r {
            return true;
        }
        let dx = r - cx;
        let dy = r - cy;
        dx * dx + dy * dy <= r * r
    };
    let in_tri = |x: i32, y: i32, a: (i32, i32), b: (i32, i32), c: (i32, i32)| {
        let sign = |p1: (i32, i32), p2: (i32, i32), p3: (i32, i32)| {
            (p1.0 - p3.0) * (p2.1 - p3.1) - (p2.0 - p3.0) * (p1.1 - p3.1)
        };
        let d1 = sign((x, y), a, b);
        let d2 = sign((x, y), b, c);
        let d3 = sign((x, y), c, a);
        !(d1 < 0 || d2 < 0 || d3 < 0) && !(d1 > 0 || d2 > 0 || d3 > 0)
    };
    for y in 0..S {
        for x in 0..S {
            if !inside(x, y) {
                continue;
            }
            // BGRA order for a top-down DIB.
            let (b, g, r) = if in_tri(x, y, (8, 16), (27, 5), (19, 27)) {
                (0xf5, 0xf5, 0xf5)
            } else if in_tri(x, y, (8, 16), (19, 27), (16, 19)) {
                (0x9f, 0xb6, 0xcc)
            } else {
                (0x78, 0x52, 0x2b)
            };
            let i = ((y * S + x) * 4) as usize;
            px[i] = b;
            px[i + 1] = g;
            px[i + 2] = r;
            px[i + 3] = 0xff;
        }
    }
    px
}

/// 1bpp AND mask for the tray icon: 1 = transparent (outside the tile).
fn tray_icon_mask() -> Vec<u8> {
    const S: i32 = 32;
    let px = tray_icon_pixels();
    let mut mask = vec![0u8; (S * S / 8) as usize];
    // Bitmap rows are stored bottom-up for a positive-height bitmap.
    for row in 0..S {
        let y = S - 1 - row;
        for x in 0..S {
            let alpha = px[((y * S + x) * 4 + 3) as usize];
            if alpha == 0 {
                let byte = (row * (S / 8) + x / 8) as usize;
                mask[byte] |= 0x80 >> (x % 8);
            }
        }
    }
    mask
}

#[cfg(windows)]
fn make_tray_icon() -> Option<(
    windows::Win32::UI::WindowsAndMessaging::HICON,
    windows::Win32::Graphics::Gdi::HBITMAP,
    windows::Win32::Graphics::Gdi::HBITMAP,
)> {
    use std::ffi::c_void;
    use windows::Win32::Graphics::Gdi::{
        CreateBitmap, CreateDIBSection, SetBitmapBits, DIB_RGB_COLORS, RGBQUAD,
    };
    use windows::Win32::Graphics::Gdi::{BITMAPINFO, BITMAPINFOHEADER, BI_RGB};
    use windows::Win32::UI::WindowsAndMessaging::{CreateIconIndirect, ICONINFO};

    let pixels = tray_icon_pixels();
    let mask = tray_icon_mask();
    // SAFETY: BITMAPINFO fields are plain values; biHeight negative
    // selects a top-down DIB matching tray_icon_pixels row order.
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: u32::try_from(size_of::<BITMAPINFOHEADER>()).unwrap_or_default(),
            biWidth: 32,
            biHeight: -32,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        bmiColors: [RGBQUAD::default()],
    };
    let mut bits: *mut c_void = std::ptr::null_mut();
    // SAFETY: info outlives the call; bits receives the DIB buffer.
    let color = unsafe {
        CreateDIBSection(
            None,
            &raw const info,
            DIB_RGB_COLORS,
            &raw mut bits,
            None,
            0,
        )
        .ok()?
    };
    if bits.is_null() {
        return None;
    }
    // SAFETY: bits points to a 32*32*4 writable DIB buffer we own.
    unsafe {
        std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits.cast::<u8>(), pixels.len());
    }
    // SAFETY: monochrome mask bitmap, bits set from tray_icon_mask.
    let mask_bmp = unsafe { CreateBitmap(32, 32, 1, 1, None) };
    if mask_bmp.is_invalid() {
        return None;
    }
    // SAFETY: mask buffer length matches 32 rows * 4 bytes.
    unsafe {
        SetBitmapBits(
            mask_bmp,
            u32::try_from(mask.len()).unwrap_or_default(),
            mask.as_ptr().cast::<c_void>(),
        );
    }
    let icon_info = ICONINFO {
        fIcon: windows::core::BOOL(1),
        xHotspot: 0,
        yHotspot: 0,
        hbmMask: mask_bmp,
        hbmColor: color,
    };
    // SAFETY: ICONINFO references live bitmaps created above.
    let hicon = unsafe { CreateIconIndirect(&raw const icon_info).ok()? };
    Some((hicon, color, mask_bmp))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn tray_subscription_can_start_before_the_icon_is_enabled() {
        // Simulate two callbacks without registering a shell icon.
        let mut clicks = take_receiver().expect("subscription before first install");
        for _ in 0..2 {
            EVENTS
                .get()
                .expect("click sender")
                .send(TrayEvent::Clicked)
                .expect("subscriber");
            assert_eq!(clicks.try_recv(), Ok(TrayEvent::Clicked));
        }
    }

    #[cfg(windows)]
    #[test]
    fn last_handle_owns_tray_cleanup() {
        assert!(std::mem::needs_drop::<TrayShared>());
    }

    #[test]
    fn tray_icon_pixels_have_tile_plane_and_transparent_corners() {
        let px = tray_icon_pixels();
        assert_eq!(px.len(), 32 * 32 * 4);
        let at = |x: usize, y: usize| px[(y * 32 + x) * 4 + 3];
        assert_eq!(at(0, 0), 0, "corner transparent");
        assert_eq!(at(31, 31), 0, "corner transparent");
        assert_eq!(at(16, 16), 0xff, "centre opaque");
        let mask = tray_icon_mask();
        assert_eq!(mask.len(), 32 * 32 / 8);
    }
}
