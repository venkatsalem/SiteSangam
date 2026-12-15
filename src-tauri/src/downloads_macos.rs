//! Live progress and cancellation for downloads on macOS.
//!
//! `wry` creates each `WKDownload` and keeps it to itself, reporting only a start and an end. So
//! the download delegate's "decide destination" method is wrapped to keep a reference to every
//! download, which lets a timer read its `NSProgress` and lets the UI cancel it.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Once;
use std::time::Duration;

use objc2::ffi::{class_getInstanceMethod, class_replaceMethod, method_getImplementation};
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
use objc2::sel;
use objc2_foundation::{NSProgress, NSProgressReporting};
use objc2_web_kit::WKDownload;
use tauri::{AppHandle, Emitter};

use crate::types::DownloadProgressEvent;

type PolicyImp = unsafe extern "C" fn(
    *mut AnyObject,
    Sel,
    *mut AnyObject,
    *mut AnyObject,
    *mut AnyObject,
    *mut c_void,
);

thread_local! {
    /// Downloads whose destination is being decided, by URL, oldest first. Main thread only.
    static PENDING: RefCell<HashMap<String, VecDeque<Retained<WKDownload>>>> =
        RefCell::new(HashMap::new());
    /// Running downloads by download ID. Main thread only.
    static ACTIVE: RefCell<HashMap<String, Active>> = RefCell::new(HashMap::new());
}

struct Active {
    download: Retained<WKDownload>,
    last_received: i64,
}

static mut ORIGINAL: Option<PolicyImp> = None;
static INSTALLED: AtomicBool = AtomicBool::new(false);
static WATCH: Once = Once::new();

/// Finds one of `wry`'s classes. It registers them under their module path and its own version
/// (`wry::wkwebview::class::wry_web_view::WryWebView0.58.2`), so a plain name never matches.
pub fn find_wry_class(name: &str) -> Option<&'static AnyClass> {
    AnyClass::classes().iter().copied().find(|class| {
        let full = class.name().to_string_lossy();
        !full.contains("NSKVO")
            && full.starts_with("wry::")
            && full.split("::").last().is_some_and(|last| {
                last.starts_with(name)
                    && last[name.len()..].starts_with(|c: char| c.is_ascii_digit())
            })
    })
}

/// Wraps `WryDownloadDelegate`'s destination callback. Safe to call more than once; the class
/// only exists once `wry` has built its first web view, so a call before then does nothing.
pub fn install() {
    if INSTALLED.load(Ordering::SeqCst) {
        return;
    }
    unsafe {
        let Some(class) = find_wry_class("WryDownloadDelegate") else {
            return;
        };
        let selector =
            sel!(download:decideDestinationUsingResponse:suggestedFilename:completionHandler:);
        let method = class_getInstanceMethod(class as *const AnyClass, selector);
        if method.is_null() {
            eprintln!("Warning: download progress unavailable (method not found).");
            return;
        }
        let Some(original) = method_getImplementation(method) else {
            return;
        };
        ORIGINAL = Some(std::mem::transmute::<Imp, PolicyImp>(original));
        let replacement: PolicyImp = decide_destination;
        class_replaceMethod(
            class as *const AnyClass as *mut AnyClass,
            selector,
            std::mem::transmute::<PolicyImp, Imp>(replacement),
            c"v@:@@@@?".as_ptr(),
        );
        INSTALLED.store(true, Ordering::SeqCst);
    }
}

unsafe extern "C" fn decide_destination(
    this: *mut AnyObject,
    cmd: Sel,
    download: *mut AnyObject,
    response: *mut AnyObject,
    name: *mut AnyObject,
    handler: *mut c_void,
) {
    if let Some(retained) = Retained::retain(download as *mut WKDownload) {
        let url = retained
            .originalRequest()
            .and_then(|r| r.URL())
            .and_then(|u| u.absoluteString())
            .map(|s| s.to_string());
        if let Some(url) = url {
            PENDING.with(|p| p.borrow_mut().entry(url).or_default().push_back(retained));
        }
    }
    #[allow(static_mut_refs)]
    if let Some(original) = ORIGINAL {
        original(this, cmd, download, response, name, handler);
    }
}

/// Pairs the download `wry` just announced for `url` with its ID, and starts reporting progress.
/// Runs inside `wry`'s callback, so on the main thread.
pub fn note_started(app: &AppHandle, url: &str, id: &str) {
    let download = PENDING.with(|p| {
        let mut map = p.borrow_mut();
        let found = map.get_mut(url).and_then(|q| q.pop_front());
        if map.get(url).is_some_and(|q| q.is_empty()) {
            map.remove(url);
        }
        found
    });
    if let Some(download) = download {
        ACTIVE.with(|a| {
            a.borrow_mut().insert(
                id.to_owned(),
                Active {
                    download,
                    last_received: -1,
                },
            )
        });
        start_watching(app.clone());
    }
}

/// Stops tracking a download that finished or failed.
pub fn forget(id: &str) {
    ACTIVE.with(|a| a.borrow_mut().remove(id));
}

/// Cancels a running download. Must run on the main thread.
pub fn cancel_on_main_thread(id: &str) -> bool {
    let download = ACTIVE.with(|a| a.borrow().get(id).map(|d| d.download.clone()));
    match download {
        Some(download) => {
            unsafe { download.cancel(None) };
            true
        }
        None => false,
    }
}

fn start_watching(app: AppHandle) {
    WATCH.call_once(move || {
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_millis(250));
            let emitter = app.clone();
            let _ = app.run_on_main_thread(move || emit_progress(&emitter));
        });
    });
}

fn emit_progress(app: &AppHandle) {
    let events: Vec<DownloadProgressEvent> = ACTIVE.with(|a| {
        let mut map = a.borrow_mut();
        map.iter_mut()
            .filter_map(|(id, active)| {
                let progress: Retained<NSProgress> = active.download.progress();
                let received = progress.completedUnitCount();
                if received == active.last_received {
                    return None;
                }
                active.last_received = received;
                let total = progress.totalUnitCount();
                Some(DownloadProgressEvent {
                    id: id.clone(),
                    bytes_received: received.max(0) as u64,
                    total_bytes: (total > 0).then_some(total as u64),
                })
            })
            .collect()
    });
    for event in events {
        let _ = app.emit("download-progress", event);
    }
}
