//! Adds a "Copy current URL" command to the page's right-click menu on Windows.

use tauri::webview::PlatformWebview;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{take_pwstr, ContextMenuRequestedEventHandler, CustomItemSelectedEventHandler};
use windows::Win32::System::Com::IStream;
use windows_core::{Interface, HSTRING, PWSTR};

pub fn attach(platform: &PlatformWebview) {
    if let Err(err) = unsafe { install(platform) } {
        eprintln!("Warning: page context menu unavailable: {}", err);
    }
}

unsafe fn install(platform: &PlatformWebview) -> windows_core::Result<()> {
    let webview = platform.controller().CoreWebView2()?;
    let webview11: ICoreWebView2_11 = webview.cast()?;
    let environment9: ICoreWebView2Environment9 = platform.environment().cast()?;

    let copy = environment9.CreateContextMenuItem(
        &HSTRING::from("Copy current URL"),
        None::<&IStream>,
        COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_COMMAND,
    )?;
    let separator = environment9.CreateContextMenuItem(
        &HSTRING::from(""),
        None::<&IStream>,
        COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_SEPARATOR,
    )?;

    let source_webview = webview.clone();
    copy.add_CustomItemSelected(
        &CustomItemSelectedEventHandler::create(Box::new(move |_, _| {
            let mut raw = PWSTR::null();
            if source_webview.Source(&mut raw).is_ok() {
                let url = take_pwstr(raw);
                if !url.is_empty() {
                    if let Ok(mut clipboard) = arboard::Clipboard::new() {
                        let _ = clipboard.set_text(url);
                    }
                }
            }
            Ok(())
        })),
        &mut 0,
    )?;

    webview11.add_ContextMenuRequested(
        &ContextMenuRequestedEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else {
                return Ok(());
            };
            let items = args.MenuItems()?;
            items.InsertValueAtIndex(0, &copy)?;
            items.InsertValueAtIndex(1, &separator)?;
            Ok(())
        })),
        &mut 0,
    )?;
    Ok(())
}
