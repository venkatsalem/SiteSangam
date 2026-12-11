//! Giving a workspace window its own icon so it can be told apart from the main window.
//! On Windows it also gets its own taskbar button, which would otherwise be grouped with the
//! main window's under the app icon.

use tauri::image::Image;
use tauri::Window;

const MAX_SIZE: u32 = 256;

/// `rgba` is a square image, `size` pixels on each side.
pub fn set(window: &Window, rgba: Vec<u8>, size: u32) -> Result<(), String> {
    if size == 0 || size > MAX_SIZE || rgba.len() != (size * size * 4) as usize {
        return Err("Invalid icon image.".to_owned());
    }
    window
        .set_icon(Image::new_owned(rgba.clone(), size, size))
        .map_err(|e| format!("Failed to set window icon: {}", e))?;

    #[cfg(windows)]
    {
        use tauri::Manager;

        let target = window.clone();
        let app_id = format!(
            "{}.{}",
            window.app_handle().config().identifier,
            window.label()
        );
        window
            .run_on_main_thread(move || set_taskbar_icon(&target, &app_id, rgba, size))
            .map_err(|e| format!("Failed to set taskbar icon: {}", e))?;
    }
    Ok(())
}

#[cfg(windows)]
fn set_taskbar_icon(window: &Window, app_id: &str, mut pixels: Vec<u8>, size: u32) {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
    use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
    use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
    use windows::Win32::UI::WindowsAndMessaging::{CreateIcon, SendMessageW, ICON_BIG, WM_SETICON};

    let Ok(hwnd) = window.hwnd() else {
        return;
    };
    // Windows wants blue first.
    for pixel in pixels.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    // One bit per pixel, rows padded to 16 bits. All zero: transparency comes from the image.
    let mask = vec![0u8; (size.div_ceil(16) * 2 * size) as usize];

    unsafe {
        // A button of its own, which then takes the window's icon.
        if let Ok(store) = SHGetPropertyStoreForWindow::<IPropertyStore>(hwnd) {
            let _ = store.SetValue(&PKEY_AppUserModel_ID, &PROPVARIANT::from(app_id));
            let _ = store.Commit();
        }
        // Tauri only sets the small title bar icon. The taskbar and Alt+Tab use the big one.
        if let Ok(icon) = CreateIcon(
            None,
            size as i32,
            size as i32,
            1,
            32,
            mask.as_ptr(),
            pixels.as_ptr(),
        ) {
            SendMessageW(
                hwnd,
                WM_SETICON,
                Some(WPARAM(ICON_BIG as usize)),
                Some(LPARAM(icon.0 as isize)),
            );
        }
    }
}
