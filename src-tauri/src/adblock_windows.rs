//! Checks every request a WebView2 site view makes against the ad blocker.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use tauri::webview::PlatformWebview;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{take_pwstr, NavigationStartingEventHandler, WebResourceRequestedEventHandler};
use windows_core::{w, Interface, PWSTR};

use crate::adblock::AdBlocker;

/// `on_navigate` runs each time the page starts a top-level navigation, including ones that
/// turn into a download.
pub fn attach(
    platform: &PlatformWebview,
    blocker: Arc<AdBlocker>,
    initial_url: String,
    on_navigate: Box<dyn Fn()>,
) {
    if let Err(err) = unsafe { register(platform, blocker, initial_url, on_navigate) } {
        eprintln!("Warning: ad blocking is unavailable for this tab: {}", err);
    }
}

unsafe fn register(
    platform: &PlatformWebview,
    blocker: Arc<AdBlocker>,
    initial_url: String,
    on_navigate: Box<dyn Fn()>,
) -> windows_core::Result<()> {
    let webview = platform.controller().CoreWebView2()?;
    let environment = platform.environment();
    let mut token = 0;

    // Tracks the latest pending top-level navigation without overwriting the committed page URL.
    let pending_nav: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
    let pending_on_nav = Rc::clone(&pending_nav);
    webview.add_NavigationStarting(
        &NavigationStartingEventHandler::create(Box::new(move |_, args| {
            if let Some(args) = args {
                let mut uri = PWSTR::null();
                args.Uri(&mut uri)?;
                let uri = take_pwstr(uri);
                if uri != "about:blank" {
                    *pending_on_nav.borrow_mut() = Some(uri);
                    on_navigate();
                }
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

    let webview_for_req = webview.clone();
    webview.add_WebResourceRequested(
        &WebResourceRequestedEventHandler::create(Box::new(move |sender, args| {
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

            let source_url = {
                let wv = sender.as_ref().unwrap_or(&webview_for_req);
                let mut src = PWSTR::null();
                if wv.Source(&mut src).is_ok() {
                    let s = take_pwstr(src);
                    if !s.is_empty() && s != "about:blank" {
                        Some(s)
                    } else {
                        None
                    }
                } else {
                    None
                }
            };
            let page_url = source_url
                .or_else(|| {
                    pending_nav
                        .borrow()
                        .as_ref()
                        .filter(|s| *s != "about:blank")
                        .cloned()
                })
                .unwrap_or_else(|| initial_url.clone());

            let sec_fetch_dest = request.Headers().ok().and_then(|headers| {
                let mut val = PWSTR::null();
                headers
                    .GetHeader(w!("Sec-Fetch-Dest"), &mut val)
                    .ok()
                    .map(|()| take_pwstr(val))
            });

            let mut context = COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL;
            args.ResourceContext(&mut context)?;
            let kind = match context {
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT => {
                    // Never block top-level document navigations or HTTP download redirects.
                    if sec_fetch_dest
                        .as_deref()
                        .is_some_and(|d| d.eq_ignore_ascii_case("document"))
                    {
                        return Ok(());
                    }
                    let is_top_pending = !sec_fetch_dest
                        .as_deref()
                        .is_some_and(|d| d.eq_ignore_ascii_case("iframe"))
                        && pending_nav
                            .borrow()
                            .as_deref()
                            .is_some_and(|p| without_fragment(&uri) == without_fragment(p));
                    if without_fragment(&uri) == without_fragment(&page_url) || is_top_pending {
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
