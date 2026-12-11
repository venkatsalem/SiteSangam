//! Window frames. On Windows the app draws its own title bar, taller than the system one and
//! showing the workspace name.

use tauri::{Theme, Window};

/// Lets a window without a system title bar be resized from its top edge. Tauri only sets
/// this up by itself for windows that hold a single web view.
pub fn enable_resizing(window: &Window) {
    if cfg!(windows) {
        let _ = window.set_resizable(true);
    }
}

/// Colours one window's frame to match its workspace's theme.
///
/// `Window::set_theme` is not used for this: it also changes the light or dark preference
/// websites see, which other windows using the same session share.
///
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
            // Redraw a system title bar now rather than when focus next changes.
            if window.is_decorated().unwrap_or(true) {
                let active = GetActiveWindow() == hwnd;
                DefWindowProcW(hwnd, WM_NCACTIVATE, WPARAM(usize::from(!active)), LPARAM(0));
                DefWindowProcW(hwnd, WM_NCACTIVATE, WPARAM(usize::from(active)), LPARAM(0));
            }
        }
    }
    #[cfg(not(windows))]
    let _ = (window, theme);
}
