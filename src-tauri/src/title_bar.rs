//! Colouring one window's title bar to match its workspace's theme.
//!
//! `Window::set_theme` is not used for this: it also changes the light or dark preference
//! websites see, which other windows using the same session share.

use tauri::{Theme, Window};

/// Must run on the main thread. Does nothing outside Windows.
pub fn apply(window: &Window, theme: Theme) {
    #[cfg(windows)]
    {
        use windows::core::BOOL;
        use windows::Win32::Foundation::{LPARAM, WPARAM};
        use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE};
        use windows::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow;
        use windows::Win32::UI::WindowsAndMessaging::{DefWindowProcW, WM_NCACTIVATE};

        let Ok(hwnd) = window.hwnd() else {
            return;
        };
        let dark = BOOL::from(theme == Theme::Dark);
        unsafe {
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                std::ptr::from_ref(&dark).cast(),
                size_of::<BOOL>() as u32,
            );
            // Redraw the title bar now rather than when focus next changes.
            let active = GetActiveWindow() == hwnd;
            DefWindowProcW(hwnd, WM_NCACTIVATE, WPARAM(usize::from(!active)), LPARAM(0));
            DefWindowProcW(hwnd, WM_NCACTIVATE, WPARAM(usize::from(active)), LPARAM(0));
        }
    }
    #[cfg(not(windows))]
    let _ = (window, theme);
}
