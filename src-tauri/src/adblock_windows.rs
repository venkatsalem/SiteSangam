//! Checks every request a WebView2 site view makes against the ad blocker.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use tauri::webview::PlatformWebview;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{take_pwstr, NavigationStartingEventHandler, WebResourceRequestedEventHandler};
use windows_core::{w, Interface, PWSTR};

use crate::adblock::AdBlocker;

pub fn attach(platform: &PlatformWebview, blocker: Arc<AdBlocker>, initial_url: String) {
    if let Err(err) = unsafe { register(platform, blocker, initial_url) } {
        eprintln!("Warning: ad blocking is unavailable for this tab: {}", err);
    }
}

unsafe fn register(
    platform: &PlatformWebview,
    blocker: Arc<AdBlocker>,
    initial_url: String,
) -> windows_core::Result<()> {
    let webview = platform.controller().CoreWebView2()?;
    let environment = platform.environment();
    let mut token = 0;

    // The address of the page being shown. Raised for the top-level page only, not for frames.
    let page = Rc::new(RefCell::new(initial_url));
    let page_on_navigate = Rc::clone(&page);
    webview.add_NavigationStarting(
        &NavigationStartingEventHandler::create(Box::new(move |_, args| {
            if let Some(args) = args {
                let mut uri = PWSTR::null();
                args.Uri(&mut uri)?;
                *page_on_navigate.borrow_mut() = take_pwstr(uri);
            }
            Ok(())
        })),
        &mut token,
    )?;

    // The newer filter also sees requests from cross-origin frames, where most ads live.
    match webview.cast::<ICoreWebView2_22>() {
        Ok(webview) => webview.AddWebResourceRequestedFilterWithRequestSourceKinds(
            w!("*"),
            COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
            COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_DOCUMENT,
        )?,
        Err(_) => webview
            .AddWebResourceRequestedFilter(w!("*"), COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL)?,
    }

    webview.add_WebResourceRequested(
        &WebResourceRequestedEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else {
                return Ok(());
            };
            let request = args.Request()?;
            let mut uri = PWSTR::null();
            request.Uri(&mut uri)?;
            let uri = take_pwstr(uri);
            if !uri.starts_with("http") && !uri.starts_with("ws") {
                return Ok(());
            }

            let mut context = COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL;
            args.ResourceContext(&mut context)?;
            let page_url = page.borrow().clone();
            let kind = match context {
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT => {
                    // Never block the page the user is opening, only frames inside it.
                    if without_fragment(&uri) == without_fragment(&page_url) {
                        return Ok(());
                    }
                    "subdocument"
                }
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_STYLESHEET => "stylesheet",
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_IMAGE => "image",
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_MEDIA => "media",
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FONT => "font",
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_SCRIPT => "script",
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_XML_HTTP_REQUEST
                | COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FETCH => "xmlhttprequest",
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_WEBSOCKET => "websocket",
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_PING => "ping",
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_CSP_VIOLATION_REPORT => "csp_report",
                _ => "other",
            };

            let mut method = PWSTR::null();
            request.Method(&mut method)?;
            let method = take_pwstr(method).to_ascii_lowercase();

            if blocker.should_block(&uri, &page_url, kind, &method) {
                let response = environment.CreateWebResourceResponse(
                    None,
                    403,
                    w!("Blocked"),
                    w!(""),
                )?;
                args.SetResponse(&response)?;
            }
            Ok(())
        })),
        &mut token,
    )?;
    Ok(())
}

fn without_fragment(url: &str) -> &str {
    url.split('#').next().unwrap_or(url)
}
