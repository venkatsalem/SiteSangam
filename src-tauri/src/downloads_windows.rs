//! Native WebView2 download handling on Windows.
//!
//! Bypasses `wry`/`tauri`'s `on_download` wrapper so:
//! - non-URL / unescaped / `blob:` / `data:` URIs are never canceled by strict `Url::parse`,
//! - `Content-Disposition` filenames and in-flight path reservations resolve cleanly,
//! - a watchdog polls each live operation so completion/progress never depends on WebView2
//!   delivering `StateChanged`/`BytesReceivedChanged`,
//! - live byte progress, interrupt reasons, and active-download cancellation work natively, and
//! - `ICoreWebView2Profile::SetDefaultDownloadFolderPath` stays synced with Settings.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::json;
use tauri::webview::PlatformWebview;
use tauri::{AppHandle, Emitter};
use url::Url;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    take_pwstr, BytesReceivedChangedEventHandler, DownloadStartingEventHandler,
    StateChangedEventHandler,
};
use windows_core::{w, Interface, HSTRING, PWSTR};

use crate::devtools_windows;
use crate::downloads;
use crate::types::DownloadProgressEvent;
use crate::webview_manager::BrowserManager;

const PROGRESS_THROTTLE: Duration = Duration::from_millis(200);
/// How often the watchdog re-reads each live download's state.
const WATCH_INTERVAL: Duration = Duration::from_millis(250);
/// How long the whole file must have been on disk, with WebView2 still reporting "in progress",
/// before the watchdog declares success itself. WebView2 can still be checking the file after the
/// last byte arrives, and may yet block it, so its own answer gets time to come first.
const FALLBACK_GRACE: Duration = Duration::from_secs(5);

/// Appends to `%TEMP%\sitesangam-dl.log` in debug builds only.
fn dlog(msg: &str) {
    use std::io::Write;
    if !cfg!(debug_assertions) {
        return;
    }
    let path = std::env::temp_dir().join("sitesangam-dl.log");
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
    {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let _ = writeln!(f, "[{}] {}", stamp, msg);
    }
}

/// A URL without the parts that can hold secrets: credentials, query strings and fragments,
/// and the content of a `data:` URL.
fn loggable_url(url: &str) -> String {
    let Ok(mut parsed) = Url::parse(url) else {
        return "<unreadable url>".to_owned();
    };
    if parsed.scheme() == "data" {
        return "data:<content>".to_owned();
    }
    let _ = parsed.set_username("");
    let _ = parsed.set_password(None);
    parsed.set_query(None);
    parsed.set_fragment(None);
    parsed.to_string()
}

/// A download that WebView2 has started and has not yet reported finished.
struct ActiveDownload {
    op: ICoreWebView2DownloadOperation,
    app: AppHandle,
    mgr: Arc<BrowserManager>,
    tab_id: String,
    view_label: String,
    id: String,
    target: PathBuf,
    finished: Arc<AtomicBool>,
    last_received: u64,
    last_progress_emit: Instant,
    /// When the whole file was first seen on disk.
    all_on_disk_since: Option<Instant>,
}

thread_local! {
    /// Active WebView2 download operations on the STA UI thread, keyed by download ID.
    static ACTIVE_OPERATIONS: RefCell<HashMap<String, ActiveDownload>> =
        RefCell::new(HashMap::new());
}

/// Cancels an active WebView2 download by ID. Must be called on the main/UI thread.
pub fn cancel_on_main_thread(id: &str) -> bool {
    let op = ACTIVE_OPERATIONS.with(|ops| ops.borrow().get(id).map(|a| a.op.clone()));
    match op {
        Some(op) => unsafe { op.Cancel().is_ok() },
        None => false,
    }
}

/// Applies the app's configured download folder (or OS Downloads folder) to the WebView2 profile
/// so pre-allocated download paths and popup windows respect Settings.
pub fn apply_default_folder(platform: &PlatformWebview, configured_dir: &str) {
    let target = resolve_profile_download_dir(configured_dir);
    let Some(dir) = target else {
        return;
    };
    let normalized = downloads::normalize_path(&dir);
    let result = unsafe {
        platform
            .controller()
            .CoreWebView2()
            .and_then(|wv| wv.cast::<ICoreWebView2_13>())
            .and_then(|wv13| wv13.Profile())
            .and_then(|profile| {
                profile.SetDefaultDownloadFolderPath(&HSTRING::from(normalized.as_os_str()))
            })
    };
    if let Err(err) = result {
        eprintln!(
            "Warning: could not set WebView2 default download folder: {}",
            err
        );
    }
}

fn resolve_profile_download_dir(configured_dir: &str) -> Option<PathBuf> {
    let trimmed = configured_dir.trim();
    if !trimmed.is_empty() {
        let dir = downloads::normalize_path(&PathBuf::from(trimmed));
        if dir.is_absolute() && std::fs::create_dir_all(&dir).is_ok() {
            return Some(dir);
        }
    }
    dirs::download_dir().map(|d| downloads::normalize_path(&d))
}

/// Starts a page navigation. Used for a view's first page, once its handlers are attached.
pub fn navigate(webview: &ICoreWebView2, url: &str) -> Result<(), String> {
    unsafe {
        webview
            .Navigate(&HSTRING::from(url))
            .map_err(|e| format!("Failed to navigate browser view: {}", e))
    }
}

/// Silences a view that is only being kept for its download. The download belongs to the
/// browser rather than the page, so it carries on after the page is gone.
pub fn unload_page(platform: &PlatformWebview) {
    if let Err(err) = unsafe { unload(platform) } {
        eprintln!("Warning: could not unload a closed tab's page: {}", err);
    }
}

unsafe fn unload(platform: &PlatformWebview) -> windows_core::Result<()> {
    let webview = platform.controller().CoreWebView2()?;
    webview.cast::<ICoreWebView2_8>()?.SetIsMuted(true)?;
    // The page may ask "leave this page?", and nobody can see that prompt to answer it.
    devtools_windows::on_event(&webview, "Page.javascriptDialogOpening", |view, _| {
        let accept = json!({ "accept": true });
        let _ = devtools_windows::call(view, "Page.handleJavaScriptDialog", &accept, |_| {});
    })?;
    let view = webview.clone();
    devtools_windows::call(&webview, "Page.enable", &json!({}), move |_| {
        if let Err(err) = view.Navigate(w!("about:blank")) {
            eprintln!("Warning: could not unload a closed tab's page: {}", err);
        }
    })
}

/// Attaches the native `ICoreWebView2_4::add_DownloadStarting` handler to a child WebView.
pub fn attach(
    platform: &PlatformWebview,
    app: AppHandle,
    mgr: Arc<BrowserManager>,
    tab_id: String,
    view_label: String,
) {
    if let Err(err) = unsafe { register(platform, app, mgr, tab_id, view_label) } {
        eprintln!(
            "Warning: native download handler unavailable for this tab: {}",
            err
        );
    }
}

unsafe fn register(
    platform: &PlatformWebview,
    app: AppHandle,
    mgr: Arc<BrowserManager>,
    tab_id: String,
    view_label: String,
) -> windows_core::Result<()> {
    let webview = platform.controller().CoreWebView2()?;
    let webview4: ICoreWebView2_4 = webview.cast()?;
    let mut token = 0i64;

    webview4.add_DownloadStarting(
        &DownloadStartingEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else {
                return Ok(());
            };

            let op = args.DownloadOperation()?;
            let mut uri_raw = PWSTR::null();
            let uri_dbg = if op.Uri(&mut uri_raw).is_ok() {
                take_pwstr(uri_raw)
            } else {
                String::new()
            };
            let proposed = {
                let mut raw = PWSTR::null();
                args.ResultFilePath(&mut raw)?;
                PathBuf::from(take_pwstr(raw))
            };
            let cd_name = {
                let mut raw = PWSTR::null();
                if op.ContentDisposition(&mut raw).is_ok() {
                    let cd = take_pwstr(raw);
                    downloads::parse_content_disposition_filename(&cd)
                } else {
                    None
                }
            };

            let (bytes_received, total_bytes) = read_byte_counts(&op);
            let (id, target) = mgr.reserve_download_destination(&proposed, cd_name.as_deref());
            let target = downloads::normalize_path(&target);
            dlog(&format!(
                "START id={} url={} target={:?} recv={} total={:?}",
                id,
                loggable_url(&uri_dbg),
                target,
                bytes_received,
                total_bytes
            ));

            args.SetResultFilePath(&HSTRING::from(target.as_os_str()))?;
            args.SetHandled(true)?;
            args.SetCancel(false)?;

            let finished = Arc::new(AtomicBool::new(false));
            ACTIVE_OPERATIONS.with(|ops| {
                ops.borrow_mut().insert(
                    id.clone(),
                    ActiveDownload {
                        op: op.clone(),
                        app: app.clone(),
                        mgr: Arc::clone(&mgr),
                        tab_id: tab_id.clone(),
                        view_label: view_label.clone(),
                        id: id.clone(),
                        target: target.clone(),
                        finished: Arc::clone(&finished),
                        last_received: bytes_received,
                        last_progress_emit: Instant::now() - PROGRESS_THROTTLE,
                        all_on_disk_since: None,
                    },
                );
            });

            mgr.on_download_started(
                &app,
                &tab_id,
                &view_label,
                &id,
                &target,
                bytes_received,
                total_bytes,
            );

            {
                let id_bytes = id.clone();
                let res = op.add_BytesReceivedChanged(
                    &BytesReceivedChangedEventHandler::create(Box::new(move |_, _| {
                        check_download(&id_bytes);
                        Ok(())
                    })),
                    &mut 0,
                );
                if let Err(e) = res {
                    dlog(&format!("ERR add_BytesReceivedChanged id={} {:?}", id, e));
                }
            }

            {
                let id_state = id.clone();
                let res = op.add_StateChanged(
                    &StateChangedEventHandler::create(Box::new(move |_, _| {
                        dlog(&format!("EVENT StateChanged id={}", id_state));
                        check_download(&id_state);
                        Ok(())
                    })),
                    &mut 0,
                );
                if let Err(e) = res {
                    dlog(&format!("ERR add_StateChanged id={} {:?}", id, e));
                }
            }

            // WebView2 does not always raise `StateChanged`. A watchdog polls the operation on
            // the UI thread so the UI always reaches its final state instead of hanging at 100%.
            spawn_watchdog(app.clone(), id.clone(), Arc::clone(&finished));
            check_download(&id);

            Ok(())
        })),
        &mut token,
    )?;

    Ok(())
}

/// Reads one live download and emits progress / finishes it if WebView2's state says it is done.
/// Called from the native events and from the watchdog, on the UI thread.
fn check_download(id: &str) {
    let mut progress: Option<(AppHandle, DownloadProgressEvent)> = None;
    let mut outcome: Option<bool> = None;

    ACTIVE_OPERATIONS.with(|ops| {
        let mut map = ops.borrow_mut();
        let Some(active) = map.get_mut(id) else {
            return;
        };
        if active.finished.load(Ordering::SeqCst) {
            return;
        }

        let (bytes_received, total_bytes) = unsafe { read_byte_counts(&active.op) };
        let mut state = COREWEBVIEW2_DOWNLOAD_STATE::default();
        let state_ok = unsafe { active.op.State(&mut state) }.is_ok();
        let mut reason = COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NONE;
        let _ = unsafe { active.op.InterruptReason(&mut reason) };

        let now = Instant::now();
        if bytes_received != active.last_received {
            active.all_on_disk_since = None;
            let all_bytes_in = total_bytes.is_some_and(|t| t > 0 && bytes_received >= t);
            if all_bytes_in || now.duration_since(active.last_progress_emit) >= PROGRESS_THROTTLE {
                active.last_progress_emit = now;
                progress = Some((
                    active.app.clone(),
                    DownloadProgressEvent {
                        id: id.to_owned(),
                        bytes_received,
                        total_bytes,
                    },
                ));
            }
            active.last_received = bytes_received;
        }

        if reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_PAUSED {
            active.all_on_disk_since = None;
            return;
        }

        if state_ok && state != COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS {
            dlog(&format!(
                "DONE id={} state={:?} reason={:?} recv={} total={:?}",
                id, state.0, reason.0, bytes_received, total_bytes
            ));
            outcome = Some(state == COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED);
        } else {
            // Fallback for when WebView2 never reports completion: the whole file is on disk,
            // and there is still no answer after the grace period.
            let on_disk = std::fs::metadata(&active.target).ok().map(|m| m.len());
            let whole = match (total_bytes, on_disk) {
                (Some(total), Some(len)) => bytes_received >= total && len >= total,
                // A server need not say how big a file is. The file only gets its final name
                // once it is complete, so finding it there with every received byte will do.
                (None, Some(len)) => bytes_received > 0 && len == bytes_received,
                (_, None) => false,
            };
            if whole {
                let since = *active.all_on_disk_since.get_or_insert(now);
                if now.duration_since(since) >= FALLBACK_GRACE {
                    dlog(&format!(
                        "DONE-FALLBACK id={} recv={} total={:?} disk={:?}",
                        id, bytes_received, total_bytes, on_disk
                    ));
                    outcome = Some(true);
                }
            } else {
                active.all_on_disk_since = None;
            }
        }
    });

    if let Some((app, event)) = progress {
        let _ = app.emit("download-progress", event);
    }
    if let Some(success) = outcome {
        finish_download(id, success);
    }
}

/// Removes a download from the active set exactly once and tells the manager it ended.
fn finish_download(id: &str, success: bool) {
    let active = ACTIVE_OPERATIONS.with(|ops| ops.borrow_mut().remove(id));
    let Some(active) = active else {
        return;
    };
    if active.finished.swap(true, Ordering::SeqCst) {
        return;
    }

    let (bytes_received, total_bytes) = unsafe { read_byte_counts(&active.op) };
    let mut reason = COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NONE;
    let _ = unsafe { active.op.InterruptReason(&mut reason) };
    let error = if success {
        None
    } else if reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_CANCELED {
        Some("Canceled".to_owned())
    } else {
        Some(describe_interrupt_reason(reason).to_owned())
    };

    active.mgr.on_download_finished(
        &active.app,
        &active.tab_id,
        &active.view_label,
        &active.id,
        if success {
            Some(active.target.clone())
        } else {
            None
        },
        success,
        bytes_received,
        total_bytes,
        error,
    );
}

/// Polls a download on the UI thread until it finishes, independent of WebView2's event delivery.
fn spawn_watchdog(app: AppHandle, id: String, finished: Arc<AtomicBool>) {
    std::thread::spawn(move || loop {
        std::thread::sleep(WATCH_INTERVAL);
        if finished.load(Ordering::SeqCst) {
            break;
        }
        let task_app = app.clone();
        let task_id = id.clone();
        if task_app
            .run_on_main_thread(move || check_download(&task_id))
            .is_err()
        {
            break;
        }
    });
}

unsafe fn read_byte_counts(op: &ICoreWebView2DownloadOperation) -> (u64, Option<u64>) {
    let mut received = 0i64;
    let _ = op.BytesReceived(&mut received);
    let mut total = -1i64;
    let _ = op.TotalBytesToReceive(&mut total);
    let total_opt = if total > 0 { Some(total as u64) } else { None };
    (received.max(0) as u64, total_opt)
}

fn describe_interrupt_reason(reason: COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON) -> &'static str {
    match reason {
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_CANCELED => "Canceled",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_SHUTDOWN => "App closed during download",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_ACCESS_DENIED => "File access denied",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_NO_SPACE => "Not enough disk space",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_NAME_TOO_LONG => "File name too long",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_TOO_LARGE => "File too large",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_MALICIOUS => "Blocked as potentially unsafe",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_TRANSIENT_ERROR => "Temporary file error",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_BLOCKED_BY_POLICY => "Blocked by policy",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_SECURITY_CHECK_FAILED => {
            "Security check failed"
        }
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_TOO_SHORT => "File shorter than expected",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_HASH_MISMATCH => "File verification failed",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_FAILED => "Could not write file",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NETWORK_FAILED => "Network error",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NETWORK_TIMEOUT => "Network timed out",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NETWORK_DISCONNECTED => "Network disconnected",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NETWORK_SERVER_DOWN => "Server unreachable",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NETWORK_INVALID_REQUEST => "Invalid request",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_FAILED => "Server error",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_NO_RANGE => "Resume not supported",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_BAD_CONTENT => "Invalid server response",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_UNAUTHORIZED => "Authentication required",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_CERTIFICATE_PROBLEM => "Certificate error",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_FORBIDDEN => "Access forbidden (403)",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_UNEXPECTED_RESPONSE => {
            "Unexpected server response"
        }
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_CONTENT_LENGTH_MISMATCH => {
            "Incomplete transfer"
        }
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_CROSS_ORIGIN_REDIRECT => {
            "Cross-origin redirect error"
        }
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_DOWNLOAD_PROCESS_CRASHED => {
            "Browser process crashed"
        }
        _ => "Download failed",
    }
}

#[cfg(test)]
mod tests {
    use super::loggable_url;

    #[test]
    fn logged_urls_carry_no_secrets() {
        assert_eq!(
            loggable_url("https://user:pw@example.com/a/file.zip?token=secret#frag"),
            "https://example.com/a/file.zip"
        );
        assert_eq!(loggable_url("data:text/plain,secret"), "data:<content>");
        assert_eq!(loggable_url("not a url?token=secret"), "<unreadable url>");
    }
}
