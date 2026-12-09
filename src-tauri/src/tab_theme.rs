//! Per-tab light or dark preference, as websites see it through `prefers-color-scheme`.
//! `System` removes the override, so the tab follows the app and operating system again.

use tauri::webview::Webview;

use crate::types::ThemePreference;

pub fn apply(webview: &Webview, theme: ThemePreference) {
    let _ = webview.with_webview(move |platform| apply_native(&platform, theme));
}

/// WebView2 only offers a preference for a whole profile, which every tab of a session shares.
/// The DevTools media emulation is per view.
#[cfg(windows)]
pub(crate) fn apply_native(platform: &tauri::webview::PlatformWebview, theme: ThemePreference) {
    use webview2_com::CallDevToolsProtocolMethodCompletedHandler;
    use windows_core::w;

    let params = match theme {
        ThemePreference::System => w!(r#"{"features":[]}"#),
        ThemePreference::Light => {
            w!(r#"{"features":[{"name":"prefers-color-scheme","value":"light"}]}"#)
        }
        ThemePreference::Dark => {
            w!(r#"{"features":[{"name":"prefers-color-scheme","value":"dark"}]}"#)
        }
    };
    let result = unsafe {
        platform.controller().CoreWebView2().and_then(|webview| {
            webview.CallDevToolsProtocolMethod(
                w!("Emulation.setEmulatedMedia"),
                params,
                &CallDevToolsProtocolMethodCompletedHandler::create(Box::new(|_, _| Ok(()))),
            )
        })
    };
    if let Err(err) = result {
        eprintln!("Warning: could not set the tab theme: {}", err);
    }
}

#[cfg(target_os = "macos")]
fn apply_native(platform: &tauri::webview::PlatformWebview, theme: ThemePreference) {
    use objc2_app_kit::{
        NSAppearance, NSAppearanceCustomization, NSAppearanceNameAqua, NSAppearanceNameDarkAqua,
        NSView,
    };

    // A WKWebView is an NSView, and its pages follow the view's appearance.
    let Some(view) = (unsafe { platform.inner().cast::<NSView>().as_ref() }) else {
        return;
    };
    let name = match theme {
        ThemePreference::System => None,
        ThemePreference::Light => Some(unsafe { NSAppearanceNameAqua }),
        ThemePreference::Dark => Some(unsafe { NSAppearanceNameDarkAqua }),
    };
    let appearance = name.and_then(NSAppearance::appearanceNamed);
    view.setAppearance(appearance.as_deref());
}

#[cfg(not(any(windows, target_os = "macos")))]
fn apply_native(_platform: &tauri::webview::PlatformWebview, _theme: ThemePreference) {}
