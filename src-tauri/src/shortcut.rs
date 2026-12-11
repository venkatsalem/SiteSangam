//! Desktop shortcuts that start the app showing one workspace. Windows only.

use std::path::Path;

/// Puts a shortcut for a workspace on the desktop and returns its name. `icon_png` is a square
/// image 256 pixels on each side. Creating it again replaces it.
#[cfg(windows)]
pub fn create(
    app_data_dir: &Path,
    workspace_id: &str,
    workspace_name: &str,
    arguments: &str,
    icon_png: &[u8],
) -> Result<String, String> {
    let icon = ico_from_png(icon_png)?;
    let safe_id: String = workspace_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect();
    // Explorer caches icons by path, so a changed icon needs a new file name.
    let icon_path = app_data_dir
        .join("shortcut-icons")
        .join(format!("{}-{:08x}.ico", safe_id, checksum(&icon)));
    crate::state::write_file_atomic(&icon_path, &icon)?;

    let exe = std::env::current_exe().map_err(|e| format!("Cannot find the app: {}", e))?;
    let name = format!("{} (SiteSangam)", file_name(workspace_name));
    let link = dirs::desktop_dir()
        .ok_or_else(|| "Cannot find the desktop folder.".to_owned())?
        .join(format!("{}.lnk", name));
    let arguments = arguments.to_owned();
    // A thread of its own, where COM can be set up the way the shell needs.
    std::thread::spawn(move || save_link(&link, &exe, &arguments, &icon_path))
        .join()
        .map_err(|_| "Could not create the shortcut.".to_owned())?
        .map_err(|e| format!("Could not create the shortcut: {}", e))?;
    Ok(name)
}

#[cfg(not(windows))]
pub fn create(
    _app_data_dir: &Path,
    _workspace_id: &str,
    _workspace_name: &str,
    _arguments: &str,
    _icon_png: &[u8],
) -> Result<String, String> {
    Err("Shortcuts are only supported on Windows.".to_owned())
}

#[cfg(windows)]
fn save_link(link: &Path, exe: &Path, arguments: &str, icon: &Path) -> windows::core::Result<()> {
    use windows::core::{Interface, HSTRING};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, IPersistFile, CLSCTX_INPROC_SERVER,
        COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};

    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let saved = (|| {
            let shortcut: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            shortcut.SetPath(&HSTRING::from(exe.as_os_str()))?;
            shortcut.SetArguments(&HSTRING::from(arguments))?;
            if let Some(folder) = exe.parent() {
                shortcut.SetWorkingDirectory(&HSTRING::from(folder.as_os_str()))?;
            }
            shortcut.SetIconLocation(&HSTRING::from(icon.as_os_str()), 0)?;
            shortcut
                .cast::<IPersistFile>()?
                .Save(&HSTRING::from(link.as_os_str()), true)
        })();
        CoUninitialize();
        saved
    }
}

/// A workspace name with the characters Windows does not allow in file names taken out.
#[cfg(any(windows, test))]
fn file_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_control() || r#"\/:*?"<>|"#.contains(c) {
                ' '
            } else {
                c
            }
        })
        .take(80)
        .collect();
    match cleaned.trim() {
        "" => "Workspace".to_owned(),
        trimmed => trimmed.to_owned(),
    }
}

/// Wraps a 256 pixel PNG in the icon file format, which can hold one as it is.
#[cfg(any(windows, test))]
fn ico_from_png(png: &[u8]) -> Result<Vec<u8>, String> {
    if !png.starts_with(b"\x89PNG\r\n\x1a\n") || png.len() > 1024 * 1024 {
        return Err("Invalid icon image.".to_owned());
    }
    let mut ico = Vec::with_capacity(22 + png.len());
    // Header: reserved, type 1 (icon), one image.
    ico.extend_from_slice(&[0, 0, 1, 0, 1, 0]);
    // Width and height (0 means 256), no palette, reserved, one plane, 32 bits per pixel.
    ico.extend_from_slice(&[0, 0, 0, 0, 1, 0, 32, 0]);
    ico.extend_from_slice(&(png.len() as u32).to_le_bytes());
    ico.extend_from_slice(&22u32.to_le_bytes());
    ico.extend_from_slice(png);
    Ok(ico)
}

#[cfg(windows)]
fn checksum(bytes: &[u8]) -> u32 {
    bytes.iter().fold(0x811c_9dc5, |hash, byte| {
        (hash ^ u32::from(*byte)).wrapping_mul(0x0100_0193)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_names_drop_characters_windows_rejects() {
        assert_eq!(file_name("Work: A/B?"), "Work  A B");
        assert_eq!(file_name("  "), "Workspace");
        assert_eq!(file_name("***"), "Workspace");
    }

    #[test]
    fn icon_file_points_at_the_image() {
        let png = b"\x89PNG\r\n\x1a\nrest";
        let ico = ico_from_png(png).unwrap();
        assert_eq!(&ico[22..], png);
        assert_eq!(u32::from_le_bytes(ico[14..18].try_into().unwrap()), 12);
        assert!(ico_from_png(b"not a png").is_err());
    }
}
