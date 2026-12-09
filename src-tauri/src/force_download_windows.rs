//! Makes a navigation that returns a file save it instead of showing it.
//!
//! The server's response decides, not the URL: web pages open, and anything else is marked as an
//! attachment, which WebView2 turns into an ordinary download.

use std::cell::RefCell;
use std::rc::Rc;

use serde_json::{json, Value};
use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2;

use crate::devtools_windows;

/// Response types that are shown in the tab. A `multipart/x-mixed-replace` stream never ends,
/// so saving it would never finish.
const PAGE_TYPES: [&str; 3] = [
    "text/html",
    "application/xhtml+xml",
    "multipart/x-mixed-replace",
];

/// Starts watching page responses, then calls `ready`. `ready` runs even if watching fails.
pub fn attach(webview: &ICoreWebView2, ready: impl FnOnce() + 'static) {
    let ready = Rc::new(RefCell::new(Some(ready)));
    let ready_when_enabled = Rc::clone(&ready);
    let params = json!({
        "patterns": [{ "urlPattern": "*", "resourceType": "Document", "requestStage": "Response" }]
    });

    let result =
        devtools_windows::on_event(webview, "Fetch.requestPaused", on_response).and_then(|()| {
            devtools_windows::call(webview, "Fetch.enable", &params, move |result| {
                if result.is_none() {
                    eprintln!("Warning: files may open in this tab instead of downloading.");
                }
                let ready = ready_when_enabled.borrow_mut().take();
                if let Some(ready) = ready {
                    ready();
                }
            })
        });

    if let Err(err) = result {
        eprintln!(
            "Warning: files may open in this tab instead of downloading: {}",
            err
        );
        let ready = ready.borrow_mut().take();
        if let Some(ready) = ready {
            ready();
        }
    }
}

/// A response is waiting. It stays paused until one of the `Fetch.continue*` calls is made.
fn on_response(webview: &ICoreWebView2, event: Value) {
    let Some(request_id) = event["requestId"].as_str().map(str::to_owned) else {
        return;
    };
    let status = event["responseStatusCode"].as_u64().unwrap_or(0);
    let headers = event["responseHeaders"]
        .as_array()
        .and_then(|headers| attachment_headers(status, headers));
    let Some(headers) = headers else {
        resume(webview, &request_id);
        return;
    };

    // Frames load documents too, and a PDF embedded in a page has to keep showing there. The
    // main frame shares the view's target ID. The browser process answers this one; the page
    // itself (`Page.getFrameTree`) cannot answer while its navigation is paused.
    let frame_id = event["frameId"].as_str().unwrap_or_default().to_owned();
    let view = webview.clone();
    let id = request_id.clone();
    let asked = devtools_windows::call(webview, "Target.getTargetInfo", &json!({}), move |info| {
        let is_main_frame =
            info.is_some_and(|i| i["targetInfo"]["targetId"].as_str() == Some(&frame_id));
        if !is_main_frame {
            resume(&view, &id);
            return;
        }
        let params = json!({ "requestId": id, "responseCode": status, "responseHeaders": headers });
        let fallback_view = view.clone();
        let fallback_id = id.clone();
        let sent = devtools_windows::call(&view, "Fetch.continueResponse", &params, move |r| {
            if r.is_none() {
                resume(&fallback_view, &fallback_id);
            }
        });
        if sent.is_err() {
            resume(&view, &id);
        }
    });
    if asked.is_err() {
        resume(webview, &request_id);
    }
}

/// Lets a paused response through unchanged.
fn resume(webview: &ICoreWebView2, request_id: &str) {
    let params = json!({ "requestId": request_id });
    if let Err(err) = devtools_windows::call(webview, "Fetch.continueRequest", &params, |_| {}) {
        eprintln!("Warning: could not continue a page load: {}", err);
    }
}

/// The headers that turn this response into a download, or `None` to leave it as it is.
fn attachment_headers(status: u64, headers: &[Value]) -> Option<Vec<Value>> {
    // Redirects, error replies and empty replies are not files.
    if status != 200 {
        return None;
    }
    let is_named = |header: &Value, name: &str| {
        header["name"]
            .as_str()
            .is_some_and(|n| n.eq_ignore_ascii_case(name))
    };
    let value_of = |name: &str| {
        headers
            .iter()
            .find(|h| is_named(h, name))
            .and_then(|h| h["value"].as_str())
    };

    // Without a type the browser works it out from the content, and it may well be a page.
    let mime = value_of("content-type")?
        .split(';')
        .next()?
        .trim()
        .to_ascii_lowercase();
    if mime.is_empty() || PAGE_TYPES.contains(&mime.as_str()) {
        return None;
    }

    let disposition = value_of("content-disposition").unwrap_or_default().trim();
    let (kind, params) = disposition.split_once(';').unwrap_or((disposition, ""));
    if kind.trim().eq_ignore_ascii_case("attachment") {
        return None;
    }
    // Keep the file name the server suggested.
    let value = if kind.contains('=') {
        format!("attachment; {}", disposition)
    } else if params.trim().is_empty() {
        "attachment".to_owned()
    } else {
        format!("attachment; {}", params.trim())
    };

    let mut changed: Vec<Value> = headers
        .iter()
        .filter(|h| !is_named(h, "content-disposition"))
        .cloned()
        .collect();
    changed.push(json!({ "name": "Content-Disposition", "value": value }));
    Some(changed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(pairs: &[(&str, &str)]) -> Vec<Value> {
        pairs
            .iter()
            .map(|(name, value)| json!({ "name": name, "value": value }))
            .collect()
    }

    fn disposition_after(pairs: &[(&str, &str)]) -> Option<String> {
        attachment_headers(200, &headers(pairs)).map(|changed| {
            changed
                .iter()
                .find(|h| h["name"] == "Content-Disposition")
                .and_then(|h| h["value"].as_str())
                .unwrap()
                .to_owned()
        })
    }

    #[test]
    fn web_pages_open_whatever_their_url_looks_like() {
        for mime in [
            "text/html",
            "TEXT/HTML; charset=utf-8",
            "application/xhtml+xml",
        ] {
            assert_eq!(disposition_after(&[("Content-Type", mime)]), None);
        }
    }

    #[test]
    fn files_become_downloads() {
        for mime in [
            "application/pdf",
            "text/xml",
            "text/plain; charset=utf-8",
            "application/json",
            "image/png",
            "video/mp4",
        ] {
            assert_eq!(
                disposition_after(&[("content-type", mime)]).as_deref(),
                Some("attachment")
            );
        }
    }

    #[test]
    fn keeps_the_suggested_file_name() {
        let pdf = ("Content-Type", "application/pdf");
        for sent in ["inline; filename=\"a b.pdf\"", "filename=\"a b.pdf\""] {
            assert_eq!(
                disposition_after(&[pdf, ("Content-Disposition", sent)]).as_deref(),
                Some("attachment; filename=\"a b.pdf\"")
            );
        }
    }

    #[test]
    fn keeps_other_headers() {
        let changed = attachment_headers(
            200,
            &headers(&[
                ("Content-Type", "text/csv"),
                ("Set-Cookie", "a=1"),
                ("Set-Cookie", "b=2"),
                ("content-disposition", "inline"),
            ]),
        )
        .unwrap();
        assert_eq!(changed.len(), 4);
        assert_eq!(
            changed.iter().filter(|h| h["name"] == "Set-Cookie").count(),
            2
        );
    }

    #[test]
    fn leaves_everything_else_alone() {
        let pdf = headers(&[("Content-Type", "application/pdf")]);
        for status in [204, 302, 401, 404, 500] {
            assert!(attachment_headers(status, &pdf).is_none());
        }
        assert_eq!(disposition_after(&[]), None);
        assert_eq!(
            disposition_after(&[
                ("Content-Type", "application/zip"),
                ("Content-Disposition", "Attachment; filename=a.zip"),
            ]),
            None
        );
    }
}
