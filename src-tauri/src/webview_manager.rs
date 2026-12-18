use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

#[cfg(not(windows))]
use tauri::webview::DownloadEvent;
use tauri::webview::{NewWindowResponse, PageLoadEvent, Webview, WebviewBuilder};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, Rect, WebviewUrl, Window};
use url::Url;
use uuid::Uuid;

use crate::adblock::AdBlocker;
#[cfg(target_os = "macos")]
use crate::adblock_macos;
#[cfg(windows)]
use crate::adblock_windows;
use crate::downloads::{self, DownloadTracker};
#[cfg(windows)]
use crate::downloads_windows;
#[cfg(windows)]
use crate::page_menu_windows;
#[cfg(windows)]
use crate::force_download_windows;
use crate::memory;

mod popout;
mod workspace_window;
pub use popout::is_popout_window;
pub use workspace_window::{is_workspace_window, CLOSE_GRACE};

use crate::state::{load_persisted_state, save_persisted_state};
use crate::state_merge::merge_states;
use crate::tab_theme;
use crate::types::{
    AppStatePayload, CloseDownloadTabEvent, ContentBounds, DownloadNotice, MemoryUsage,
    OpenUrlInNewTabEvent, SessionMemory, TabItem, TabKind, TabNavigatedEvent,
    TabTitleChangedEvent, ThemePreference,
};

const HIBERNATE_CHECK_INTERVAL_SECS: u64 = 15;
/// How long an unfinished page load keeps a background tab from hibernating.
const MAX_LOAD_GRACE: Duration = Duration::from_secs(30 * 60);
const NEW_TAB_SOURCE_TTL: Duration = Duration::from_secs(30);
/// On Windows every session is a separate WebView2 profile inside one shared browser, which uses
/// less memory than a browser per session. Setting this to `0` goes back to a browser per session.
/// The two modes store their data apart, so logins made in one do not appear in the other.
const SHARED_BROWSER_ENV: &str = "SITESANGAM_SHARED_BROWSER";
/// Folder under `sessions/` that holds the shared browser's profiles.
const SHARED_BROWSER_FOLDER: &str = "shared-browser";
pub const MAIN_WINDOW: &str = "main";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PhysicalInsets {
    left: i32,
    top: i32,
    right_inset: u32,
    bottom_inset: u32,
}

struct LiveTabView {
    label: String,
    session_id: String,
    url: String,
    webview: Webview,
    last_active_at: Instant,
    /// The theme override currently applied to the view.
    theme: ThemePreference,
    /// Set while a page load has started but not finished. A link that turns into a download
    /// can leave a load open until the file is done.
    loading_since: Option<Instant>,
    /// Downloads this view has started and not finished.
    active_downloads: u32,
    /// Source tab ID if this view was opened via `target="_blank"` or `window.open`.
    opened_from_tab_id: Option<String>,
    /// True once a non-blank document finishes loading in this view.
    has_committed_document: bool,
    /// The window of its own the page has been moved to, if popped out.
    popout: Option<Window>,
    /// Label of the app window that shows the page when it is not popped out.
    host: String,
}

/// Hidden WebView kept alive after its tab closed or hibernated so an active download finishes.
struct DrainingTabView {
    webview: Webview,
    active_downloads: u32,
    host: String,
}

/// What one of the app's own windows is showing: the main window, a workspace's window, or a
/// tab's own window.
struct Stage {
    /// The workspace this window is dedicated to. `None` for the main window and tab windows.
    workspace_id: Option<String>,
    /// The tab this window exists for, when it is a tab's own window.
    popout_tab_id: Option<String>,
    viewport: ContentBounds,
    physical_insets: Option<PhysicalInsets>,
    overlay_active: bool,
    window_visible: bool,
    shell_zoom: f64,
    active_web_tab_id: Option<String>,
}

impl Stage {
    fn new(workspace_id: Option<String>) -> Self {
        Self {
            workspace_id,
            popout_tab_id: None,
            viewport: ContentBounds {
                x: 224.0,
                y: 82.0,
                width: 900.0,
                height: 640.0,
                viewport_width: 1124.0,
                viewport_height: 722.0,
                device_pixel_ratio: 0.0,
            },
            physical_insets: None,
            overlay_active: false,
            window_visible: true,
            shell_zoom: 1.0,
            active_web_tab_id: None,
        }
    }

    fn new_popout(tab_id: String) -> Self {
        let mut stage = Self::new(None);
        stage.popout_tab_id = Some(tab_id);
        stage
    }

    fn can_show(&self) -> bool {
        self.window_visible && !self.overlay_active
    }
}

struct BrowserRuntimeInner {
    app_state: AppStatePayload,
    /// Keyed by window label.
    stages: HashMap<String, Stage>,
    live_views: HashMap<String, LiveTabView>,
    draining_views: HashMap<String, DrainingTabView>,
    pending_new_tab_sources: Vec<(String, String, Instant)>,
}

impl BrowserRuntimeInner {
    /// The page a window should be displaying: its selected tab, unless that tab is popped out.
    fn shown_view(&self, window: &str) -> Option<&LiveTabView> {
        self.stages
            .get(window)?
            .active_web_tab_id
            .as_ref()
            .and_then(|id| self.live_views.get(id))
            // A page with a window of its own is shown there, not in the window it came from.
            .filter(|lv| match &lv.popout {
                Some(popout) => popout.label() == window,
                None => lv.host == window,
            })
    }

    /// The label of the window a workspace is shown in.
    fn window_of_workspace(&self, workspace_id: &str) -> &str {
        self.stages
            .iter()
            .find(|(_, s)| s.workspace_id.as_deref() == Some(workspace_id))
            .map_or(MAIN_WINDOW, |(label, _)| label)
    }

    /// Whether a window may show a tab. A tab that has not been saved yet belongs to
    /// whichever window asks for it.
    fn may_show(&self, window: &str, tab_id: &str) -> bool {
        let Some(stage) = self.stages.get(window) else {
            return false;
        };
        // A tab's own window exists for exactly that tab.
        if stage.popout_tab_id.as_deref() == Some(tab_id) {
            return true;
        }
        self.app_state
            .tabs
            .iter()
            .find(|t| t.id == tab_id)
            .is_none_or(|t| self.window_of_workspace(&t.workspace_id) == window)
    }

    /// Stops every window treating a tab as selected, because its page is going away.
    fn forget_selected(&mut self, tab_id: &str) {
        for stage in self.stages.values_mut() {
            if stage.active_web_tab_id.as_deref() == Some(tab_id) {
                stage.active_web_tab_id = None;
            }
        }
    }

    /// Whether some window that is open has this tab selected.
    fn is_selected_on_screen(&self, tab_id: &str) -> bool {
        self.stages
            .values()
            .any(|s| s.window_visible && s.active_web_tab_id.as_deref() == Some(tab_id))
    }

    /// Whether this view was replaced or closed and only lives on to finish a download.
    /// Nothing it reports may change its old tab.
    fn is_retired_view(&self, tab_id: &str, label: &str) -> bool {
        self.draining_views.contains_key(label)
            || self.live_views.get(tab_id).is_some_and(|lv| lv.label != label)
    }
}

/// Hides a view that is kept for a download and unloads its page, so nothing keeps playing.
fn quiet_view(webview: &Webview) {
    let _ = webview.hide();
    #[cfg(windows)]
    let _ = webview.with_webview(|platform| downloads_windows::unload_page(&platform));
    #[cfg(not(windows))]
    if let Ok(blank) = Url::parse("about:blank") {
        let _ = webview.navigate(blank);
    }
}

/// Moves a page into another window.
///
/// Always done on the main thread. Called from any other, `Webview::reparent` holds a lock
/// while it waits for the main thread, which takes the same lock when the page gains or loses
/// focus. If that happens during the move, the app freezes.
fn reparent(webview: &Webview, window: &Window) -> Result<(), String> {
    let (sender, receiver) = std::sync::mpsc::channel();
    let (page, target) = (webview.clone(), window.clone());
    webview
        .app_handle()
        .run_on_main_thread(move || {
            let _ = sender.send(page.reparent(&target));
        })
        .map_err(|e| e.to_string())?;
    receiver
        .recv()
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

pub struct BrowserManager {
    inner: Arc<Mutex<BrowserRuntimeInner>>,
    app_data_dir: PathBuf,
    app_handle: Arc<Mutex<Option<AppHandle>>>,
    shutdown: Arc<AtomicBool>,
    ad_blocker: Arc<AdBlocker>,
    downloads: DownloadTracker,
    /// Whether sessions share one browser. See `SHARED_BROWSER_ENV`.
    shared_browser: bool,
    /// Lets one save finish before the next one is combined with it.
    save_lock: Mutex<()>,
}

impl BrowserManager {
    pub fn new(app_data_dir: PathBuf, start_workspace: Option<&str>) -> Arc<Self> {
        let app_state = load_persisted_state(&app_data_dir, start_workspace);
        let ad_blocker = Arc::new(AdBlocker::default());
        ad_blocker.configure(
            app_state.settings.block_ads,
            &app_state.settings.ad_allowed_sites,
        );
        let mgr = Arc::new(Self {
            inner: Arc::new(Mutex::new(BrowserRuntimeInner {
                app_state,
                stages: HashMap::from([(MAIN_WINDOW.to_owned(), Stage::new(None))]),
                live_views: HashMap::new(),
                draining_views: HashMap::new(),
                pending_new_tab_sources: Vec::new(),
            })),
            app_data_dir,
            app_handle: Arc::new(Mutex::new(None)),
            shutdown: Arc::new(AtomicBool::new(false)),
            ad_blocker,
            downloads: DownloadTracker::default(),
            shared_browser: cfg!(windows)
                && std::env::var_os(SHARED_BROWSER_ENV).is_none_or(|v| v != "0"),
            save_lock: Mutex::new(()),
        });

        Self::spawn_hibernation_loop(&mgr);
        mgr
    }

    /// Whether a path is a file this app downloaded. Only those may be revealed or opened.
    pub fn is_known_download(&self, path: &std::path::Path) -> bool {
        self.downloads.is_known(path)
    }

    fn download_dir_setting(&self) -> String {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.app_state.settings.download_dir.clone()
    }

    pub fn reserve_download_destination(
        &self,
        proposed: &Path,
        preferred_name: Option<&str>,
    ) -> (String, PathBuf) {
        let dir = self.download_dir_setting();
        self.downloads
            .reserve_destination(&dir, proposed, preferred_name)
    }

    /// Windows reports a download only once headers/path resolve, so the start of every
    /// navigation counts as activity that keeps the tab from hibernating.
    #[cfg(windows)]
    fn mark_loading(&self, tab_id: &str) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(lv) = guard.live_views.get_mut(tab_id) {
            lv.loading_since = Some(Instant::now());
        }
    }

    fn record_pending_new_tab_source(&self, url: &str, source_tab_id: &str) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        guard
            .pending_new_tab_sources
            .retain(|(_, _, ts)| now.duration_since(*ts) < NEW_TAB_SOURCE_TTL);
        guard
            .pending_new_tab_sources
            .push((url.to_owned(), source_tab_id.to_owned(), now));
    }

    fn take_pending_new_tab_source(&self, url: &str) -> Option<String> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        guard
            .pending_new_tab_sources
            .retain(|(_, _, ts)| now.duration_since(*ts) < NEW_TAB_SOURCE_TTL);
        let pos = guard
            .pending_new_tab_sources
            .iter()
            .position(|(u, _, _)| u == url);
        pos.map(|idx| guard.pending_new_tab_sources.remove(idx).1)
    }

    fn retire_view(
        guard: &mut BrowserRuntimeInner,
        lv: LiveTabView,
    ) -> (Option<Webview>, Option<Webview>) {
        if lv.active_downloads > 0 {
            let hide = lv.webview.clone();
            guard.draining_views.insert(
                lv.label,
                DrainingTabView {
                    webview: lv.webview,
                    active_downloads: lv.active_downloads,
                    host: lv.host,
                },
            );
            (None, Some(hide))
        } else {
            (Some(lv.webview), None)
        }
    }

    pub fn on_download_started(
        &self,
        app: &AppHandle,
        tab_id: &str,
        view_label: &str,
        id: &str,
        target: &Path,
        bytes_received: u64,
        total_bytes: Option<u64>,
    ) {
        let mut hide_wv: Option<Webview> = None;
        let mut close_tab_event: Option<CloseDownloadTabEvent> = None;

        {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(dv) = guard.draining_views.get_mut(view_label) {
                dv.active_downloads += 1;
            } else if let Some(lv) = guard.live_views.get_mut(tab_id) {
                if lv.label == view_label {
                    lv.active_downloads += 1;
                    if lv.opened_from_tab_id.is_some()
                        && !lv.has_committed_document
                        && lv.popout.is_none()
                    {
                        if let Some(lv) = guard.live_views.remove(tab_id) {
                            guard.forget_selected(tab_id);
                            hide_wv = Some(lv.webview.clone());
                            close_tab_event = Some(CloseDownloadTabEvent {
                                tab_id: tab_id.to_owned(),
                                return_to_tab_id: lv.opened_from_tab_id.clone(),
                            });
                            guard.draining_views.insert(
                                lv.label,
                                DrainingTabView {
                                    webview: lv.webview,
                                    active_downloads: lv.active_downloads,
                                    host: lv.host,
                                },
                            );
                        }
                    }
                }
            }
        }

        if let Some(wv) = hide_wv {
            quiet_view(&wv);
        }
        if let Some(ev) = close_tab_event {
            let _ = app.emit("close-download-only-tab", ev);
        }

        let _ = app.emit(
            "download-started",
            DownloadNotice {
                id: id.to_owned(),
                file_name: downloads::file_name_of(target),
                success: None,
                path: None,
                bytes_received: Some(bytes_received),
                total_bytes,
                error: None,
            },
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn on_download_finished(
        &self,
        app: &AppHandle,
        tab_id: &str,
        view_label: &str,
        id: &str,
        reported_path: Option<PathBuf>,
        success: bool,
        bytes_received: u64,
        total_bytes: Option<u64>,
        error: Option<String>,
    ) {
        let saved = self.downloads.ended(id, reported_path, success);
        let mut close_wv: Option<Webview> = None;

        {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(dv) = guard.draining_views.get_mut(view_label) {
                dv.active_downloads = dv.active_downloads.saturating_sub(1);
                if dv.active_downloads == 0 {
                    close_wv = guard.draining_views.remove(view_label).map(|d| d.webview);
                }
            } else if let Some(lv) = guard.live_views.get_mut(tab_id) {
                if lv.label == view_label {
                    lv.active_downloads = lv.active_downloads.saturating_sub(1);
                    lv.loading_since = None;
                }
            }
        }

        if let Some(wv) = close_wv {
            let _ = wv.close();
        }

        let _ = app.emit(
            "download-finished",
            DownloadNotice {
                id: id.to_owned(),
                file_name: saved
                    .as_deref()
                    .map(downloads::file_name_of)
                    .unwrap_or_default(),
                success: Some(success),
                path: if success {
                    saved.map(|p| p.to_string_lossy().into_owned())
                } else {
                    None
                },
                bytes_received: Some(bytes_received),
                total_bytes,
                error,
            },
        );
    }

    #[cfg(not(windows))]
    fn on_download_fallback(
        &self,
        app: &AppHandle,
        tab_id: &str,
        view_label: &str,
        event: DownloadEvent<'_>,
    ) -> bool {
        match event {
            DownloadEvent::Requested { url, destination } => {
                let (id, target) = self.reserve_download_destination(destination, None);
                let url_str = url.to_string();
                self.downloads.record_url_mapping(&url_str, &id, &target);
                #[cfg(target_os = "macos")]
                crate::downloads_macos::note_started(app, &url_str, &id);
                *destination = target.clone();
                self.on_download_started(app, tab_id, view_label, &id, &target, 0, None);
                true
            }
            DownloadEvent::Finished { url, path, success } => {
                let url_str = url.to_string();
                let (id, saved) = self.downloads.ended_by_url(&url_str, path, success);
                #[cfg(target_os = "macos")]
                crate::downloads_macos::forget(&id);
                let mut close_wv: Option<Webview> = None;

                {
                    let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(dv) = guard.draining_views.get_mut(view_label) {
                        dv.active_downloads = dv.active_downloads.saturating_sub(1);
                        if dv.active_downloads == 0 {
                            close_wv = guard.draining_views.remove(view_label).map(|d| d.webview);
                        }
                    } else if let Some(lv) = guard.live_views.get_mut(tab_id) {
                        if lv.label == view_label {
                            lv.active_downloads = lv.active_downloads.saturating_sub(1);
                            lv.loading_since = None;
                        }
                    }
                }

                if let Some(wv) = close_wv {
                    let _ = wv.close();
                }

                let _ = app.emit(
                    "download-finished",
                    DownloadNotice {
                        id,
                        file_name: saved
                            .as_deref()
                            .map(downloads::file_name_of)
                            .unwrap_or_default(),
                        success: Some(success),
                        path: if success {
                            saved.map(|p| p.to_string_lossy().into_owned())
                        } else {
                            None
                        },
                        bytes_received: None,
                        total_bytes: None,
                        error: if success {
                            None
                        } else {
                            Some("Download failed".to_owned())
                        },
                    },
                );
                true
            }
            _ => true,
        }
    }

    pub fn attach_app_handle(self: &Arc<Self>, app: AppHandle) {
        if let Ok(mut guard) = self.app_handle.lock() {
            *guard = Some(app);
        }
        let mgr = Arc::clone(self);
        self.ad_blocker
            .start(self.app_data_dir.join("adblock"), move || {
                mgr.apply_ad_rules(false)
            });
    }

    /// Windows asks the blocker about every request, so new settings already apply there and
    /// only the visible page may need reloading.
    #[cfg(not(target_os = "macos"))]
    fn apply_ad_rules(self: &Arc<Self>, reload: bool) {
        if reload {
            self.reload_active_tab();
        }
    }

    /// macOS needs the rules compiled again and handed to each live view.
    #[cfg(target_os = "macos")]
    fn apply_ad_rules(self: &Arc<Self>, reload: bool) {
        let Some(app) = self.app_handle.lock().ok().and_then(|g| g.clone()) else {
            return;
        };
        let mgr = Arc::clone(self);
        thread::spawn(move || {
            let rules = mgr.ad_blocker.content_rules(&mgr.app_data_dir.join("adblock"));
            let _ = app.run_on_main_thread(move || {
                adblock_macos::set_rules(rules, move || {
                    let views: Vec<Webview> = {
                        let guard = mgr.inner.lock().unwrap_or_else(|e| e.into_inner());
                        guard.live_views.values().map(|lv| lv.webview.clone()).collect()
                    };
                    for view in views {
                        let _ = view.with_webview(|platform| adblock_macos::attach(&platform));
                    }
                    if reload {
                        mgr.reload_active_tab();
                    }
                });
            });
        });
    }

    /// Reloads the selected tab of every window.
    fn reload_active_tab(&self) {
        let selected: Vec<String> = {
            let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            guard
                .stages
                .values()
                .filter_map(|s| s.active_web_tab_id.clone())
                .collect()
        };
        for tab_id in selected {
            self.tab_reload(&tab_id);
        }
    }

    pub fn shutdown(&self) {
        self.shutdown.store(true, Ordering::SeqCst);
        let to_close: Vec<Webview> = {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            guard
                .draining_views
                .drain()
                .map(|(_, dv)| dv.webview)
                .collect()
        };
        for wv in to_close {
            let _ = wv.close();
        }
    }

    pub fn data_dir(&self) -> &PathBuf {
        &self.app_data_dir
    }

    pub fn get_state(&self) -> AppStatePayload {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.app_state.clone()
    }

    pub fn is_close_to_tray(&self) -> bool {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.app_state.settings.close_to_tray
    }

    /// The main window was hidden to the tray or brought back.
    pub fn set_window_visible(&self, visible: bool) {
        let target = {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let Some(stage) = guard.stages.get_mut(MAIN_WINDOW) else {
                return;
            };
            stage.window_visible = visible;
            let (can_show, viewport, insets) =
                (stage.can_show(), stage.viewport, stage.physical_insets);
            if let Some(id) = stage.active_web_tab_id.clone() {
                if let Some(lv) = guard.live_views.get_mut(&id) {
                    lv.last_active_at = Instant::now();
                }
            }
            guard
                .shown_view(MAIN_WINDOW)
                .filter(|_| can_show)
                .map(|lv| (lv.webview.clone(), viewport, insets))
        };

        if let Some((wv, viewport, insets)) = target {
            if let Some((pos, size)) = self.resolve_physical_bounds(MAIN_WINDOW, viewport, insets) {
                apply_webview_bounds(&wv, pos, size);
            }
            let _ = wv.show();
        }
    }

    pub fn on_window_resized(&self, window: &str, width: u32, height: u32, minimized: bool) {
        let resize_target: Option<(Webview, PhysicalPosition<i32>, PhysicalSize<u32>, bool)> = {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let Some(stage) = guard.stages.get_mut(window) else {
                return;
            };
            let was_visible = stage.window_visible;
            stage.window_visible = !minimized && width > 0 && height > 0;

            if stage.can_show() {
                let rect = stage
                    .physical_insets
                    .and_then(|ins| compute_rect_from_insets(width, height, ins))
                    .or_else(|| compute_physical_rect(width, height, stage.viewport));
                if let (Some(wv), Some((pos, size))) = (
                    guard.shown_view(window).map(|lv| lv.webview.clone()),
                    rect,
                ) {
                    Some((wv, pos, size, !was_visible))
                } else {
                    None
                }
            } else {
                None
            }
        };

        if let Some((wv, pos, size, should_show)) = resize_target {
            apply_webview_bounds(&wv, pos, size);
            if should_show {
                let _ = wv.show();
            }
        }
    }

    pub fn invalidate_physical_insets(&self, window: &str) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(stage) = guard.stages.get_mut(window) {
            stage.physical_insets = None;
        }
    }

    pub fn set_shell_zoom(&self, window: &str, factor: f64) {
        let target = {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let Some(stage) = guard.stages.get_mut(window) else {
                return;
            };
            stage.shell_zoom = factor;
            let visible =
                stage.can_show() && stage.viewport.width > 1.0 && stage.viewport.height > 1.0;
            let (viewport, insets) = (stage.viewport, stage.physical_insets);
            guard
                .shown_view(window)
                .filter(|_| visible)
                .map(|lv| (lv.webview.clone(), viewport, insets))
        };
        if let Some((wv, viewport, insets)) = target {
            if let Some((pos, size)) = self.resolve_physical_bounds(window, viewport, insets) {
                apply_webview_bounds(&wv, pos, size);
            }
        }
    }

    fn window_inner_size(&self, window: &str) -> Option<PhysicalSize<u32>> {
        let app = self.app_handle.lock().ok().and_then(|g| g.clone())?;
        app.get_window(window)?.inner_size().ok()
    }

    fn window_scale_factor(&self, window: &str) -> Option<f64> {
        let app = self.app_handle.lock().ok().and_then(|g| g.clone())?;
        app.get_window(window)?.scale_factor().ok()
    }

    fn resolve_physical_bounds(
        &self,
        window: &str,
        bounds: ContentBounds,
        insets: Option<PhysicalInsets>,
    ) -> Option<(PhysicalPosition<i32>, PhysicalSize<u32>)> {
        let inner = self.window_inner_size(window)?;
        insets
            .and_then(|ins| compute_rect_from_insets(inner.width, inner.height, ins))
            .or_else(|| compute_physical_rect(inner.width, inner.height, bounds))
    }

    /// Saves what a window changed since `base`. Without `base`, `next` replaces everything.
    pub fn save_state(
        self: &Arc<Self>,
        base: Option<AppStatePayload>,
        next: AppStatePayload,
    ) -> Result<(), String> {
        let _saving = self.save_lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut next_state = match base {
            Some(base) => merge_states(&self.get_state(), &base, &next)?,
            None => next,
        };

        // A deleted workspace takes its window with it.
        let orphaned: Vec<String> = {
            let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            guard
                .stages
                .values()
                .filter_map(|s| s.workspace_id.clone())
                .filter(|id| !next_state.workspaces.iter().any(|w| &w.id == id))
                .collect()
        };
        for id in orphaned {
            self.close_workspace_window(&id);
        }

        let mut stale_views: Vec<Webview> = Vec::new();
        let mut hide_views: Vec<Webview> = Vec::new();
        let mut theme_changes: Vec<(Webview, ThemePreference)> = Vec::new();
        let mut download_dir_views: Option<(String, Vec<Webview>)> = None;
        let mut popout_titles: Vec<(Window, String)> = Vec::new();

        // A popped-out page has to be back in the main window before its tab can go away.
        let closing_popouts: Vec<String> = {
            let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            guard
                .live_views
                .iter()
                .filter(|(id, lv)| {
                    lv.popout.is_some()
                        && !next_state
                            .tabs
                            .iter()
                            .any(|t| &t.id == *id && t.kind == TabKind::Web)
                })
                .map(|(id, _)| id.clone())
                .collect()
        };
        for id in closing_popouts {
            self.dock_tab(&id);
        }

        {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let download_dir_changed =
                guard.app_state.settings.download_dir != next_state.settings.download_dir;
            let mut valid_ids = HashSet::new();
            for tab in &mut next_state.tabs {
                valid_ids.insert(tab.id.clone());
                if let Some(lv) = guard.live_views.get(&tab.id) {
                    if tab.kind == TabKind::Web && tab.url.trim().is_empty() && !lv.url.is_empty() {
                        tab.url = lv.url.clone();
                    }
                    tab.hibernated = tab.kind == TabKind::Note;
                } else if tab.kind == TabKind::Note || tab.url.trim().is_empty() {
                    tab.hibernated = false;
                } else {
                    tab.hibernated = true;
                }
            }

            // Only close child WebViews if the tab was deleted or converted into a Markdown Note.
            let remove_keys: Vec<String> = guard
                .live_views
                .keys()
                .filter(|id| {
                    !valid_ids.contains(*id)
                        || next_state
                            .tabs
                            .iter()
                            .find(|t| &t.id == *id)
                            .map(|t| t.kind == TabKind::Note)
                            .unwrap_or(true)
                })
                .cloned()
                .collect();

            for id in remove_keys {
                if let Some(lv) = guard.live_views.remove(&id) {
                    let (to_close, to_hide) = Self::retire_view(&mut guard, lv);
                    if let Some(wv) = to_close {
                        stale_views.push(wv);
                    }
                    if let Some(wv) = to_hide {
                        hide_views.push(wv);
                    }
                }
                guard.forget_selected(&id);
            }

            for tab in &next_state.tabs {
                if let Some(lv) = guard.live_views.get_mut(&tab.id) {
                    let theme = page_theme(&next_state, tab);
                    if lv.theme != theme {
                        lv.theme = theme;
                        theme_changes.push((lv.webview.clone(), theme));
                    }
                    if let Some(window) = &lv.popout {
                        popout_titles.push((window.clone(), popout::window_title(&tab.title)));
                    }
                }
            }

            if download_dir_changed {
                let views: Vec<Webview> =
                    guard.live_views.values().map(|lv| lv.webview.clone()).collect();
                download_dir_views = Some((next_state.settings.download_dir.clone(), views));
            }

            guard.app_state = next_state.clone();
        }

        for wv in hide_views {
            quiet_view(&wv);
        }
        for wv in stale_views {
            let _ = wv.close();
        }
        for (wv, theme) in theme_changes {
            tab_theme::apply(&wv, theme);
        }
        for (window, title) in popout_titles {
            let _ = window.set_title(&title);
        }
        #[cfg(windows)]
        if let Some((dir, views)) = download_dir_views {
            for wv in views {
                let dir_clone = dir.clone();
                let _ = wv.with_webview(move |platform| {
                    downloads_windows::apply_default_folder(&platform, &dir_clone);
                });
            }
        }
        #[cfg(not(windows))]
        let _ = download_dir_views;
        if self.ad_blocker.configure(
            next_state.settings.block_ads,
            &next_state.settings.ad_allowed_sites,
        ) {
            self.apply_ad_rules(true);
        }
        self.sync_workspace_windows(&next_state);
        save_persisted_state(&self.app_data_dir, &next_state)
    }

    /// Memory used right now, split by session. `None` where the platform cannot report it.
    pub fn memory_usage(&self) -> Option<MemoryUsage> {
        let sample = memory::sample(std::process::id())?;
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());

        let mut sessions: Vec<SessionMemory> = sample
            .sessions
            .into_iter()
            .map(|(folder, usage)| {
                // The shared browser's processes serve every session, so they stay one entry.
                let shared = folder == SHARED_BROWSER_FOLDER;
                let session_id = guard
                    .app_state
                    .sessions
                    .iter()
                    .find(|s| sanitize_id(&s.id) == folder)
                    .map(|s| s.id.clone())
                    .unwrap_or(folder);
                let awake_tabs = guard
                    .live_views
                    .values()
                    .filter(|lv| shared || lv.session_id == session_id)
                    .count() as u32;
                SessionMemory {
                    session_id,
                    bytes: usage.bytes,
                    process_count: usage.processes,
                    awake_tabs,
                }
            })
            .collect();
        sessions.sort_by(|a, b| b.bytes.cmp(&a.bytes));

        Some(MemoryUsage {
            total_bytes: sample.app.bytes + sessions.iter().map(|s| s.bytes).sum::<u64>(),
            app_bytes: sample.app.bytes,
            process_count: sample.app.processes
                + sessions.iter().map(|s| s.process_count).sum::<u32>(),
            sessions,
        })
    }

    fn spawn_hibernation_loop(mgr: &Arc<Self>) {
        let mgr_weak = Arc::clone(mgr);
        thread::spawn(move || {
            while !mgr_weak.shutdown.load(Ordering::SeqCst) {
                thread::sleep(Duration::from_secs(HIBERNATE_CHECK_INTERVAL_SECS));
                if mgr_weak.shutdown.load(Ordering::SeqCst) {
                    break;
                }
                mgr_weak.check_and_hibernate_idle_tabs();
            }
        });
    }

    fn check_and_hibernate_idle_tabs(&self) {
        let mut to_close: Vec<(String, Webview)> = Vec::new();
        let app_opt: Option<AppHandle>;
        let snapshot_to_save: Option<AppStatePayload>;

        {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let minutes = guard.app_state.settings.hibernate_minutes;
            if minutes == 0 {
                return;
            }
            let threshold = Duration::from_secs(minutes * 60);

            let candidates: Vec<String> = guard
                .live_views
                .iter()
                .filter_map(|(tab_id, lv)| {
                    // Keep the selected tab of each open window awake. A window hidden to
                    // the tray or minimized lets all its tabs sleep after the idle timeout.
                    if guard.is_selected_on_screen(tab_id) {
                        return None;
                    }
                    // A page in its own window may be on screen, or being shared.
                    if lv.popout.is_some() {
                        return None;
                    }
                    if lv.last_active_at.elapsed() < threshold {
                        return None;
                    }
                    // Closing the view would cancel a file that is still arriving.
                    if lv.active_downloads > 0
                        || lv.loading_since.is_some_and(|t| t.elapsed() < MAX_LOAD_GRACE)
                    {
                        return None;
                    }
                    let keep_awake = guard
                        .app_state
                        .tabs
                        .iter()
                        .find(|t| &t.id == tab_id)
                        .map(|t| t.keep_awake)
                        .unwrap_or(false);
                    if keep_awake {
                        None
                    } else {
                        Some(tab_id.clone())
                    }
                })
                .collect();

            if candidates.is_empty() {
                return;
            }

            for tab_id in candidates {
                guard.forget_selected(&tab_id);
                if let Some(lv) = guard.live_views.remove(&tab_id) {
                    to_close.push((tab_id.clone(), lv.webview));
                    if let Some(tab) = guard.app_state.tabs.iter_mut().find(|t| t.id == tab_id) {
                        tab.hibernated = true;
                    }
                }
            }
            snapshot_to_save = Some(guard.app_state.clone());
            app_opt = self.app_handle.lock().ok().and_then(|g| g.clone());
        }

        let hibernated_ids: Vec<String> = to_close.iter().map(|(id, _)| id.clone()).collect();
        for (_, wv) in to_close {
            let _ = wv.close();
        }
        if let Some(ref st) = snapshot_to_save {
            let _ = save_persisted_state(&self.app_data_dir, st);
        }
        if let Some(app) = app_opt {
            let _ = app.emit("tabs-hibernated", hibernated_ids);
        }
    }

    pub fn hibernate_all_inactive(&self) -> Vec<String> {
        let mut to_close: Vec<Webview> = Vec::new();
        let mut to_hide: Vec<Webview> = Vec::new();
        let mut hibernated_ids: Vec<String> = Vec::new();
        let snapshot_to_save: Option<AppStatePayload>;

        {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let candidates: Vec<String> = guard
                .live_views
                .iter()
                .filter_map(|(id, lv)| {
                    if guard.is_selected_on_screen(id) || lv.popout.is_some() {
                        return None;
                    }
                    if lv.active_downloads > 0
                        || lv.loading_since.is_some_and(|t| t.elapsed() < MAX_LOAD_GRACE)
                    {
                        return None;
                    }
                    Some(id.clone())
                })
                .collect();
            for tab_id in candidates {
                guard.forget_selected(&tab_id);
                if let Some(lv) = guard.live_views.remove(&tab_id) {
                    hibernated_ids.push(tab_id.clone());
                    let (close_wv, hide_wv) = Self::retire_view(&mut guard, lv);
                    if let Some(wv) = close_wv {
                        to_close.push(wv);
                    }
                    if let Some(wv) = hide_wv {
                        to_hide.push(wv);
                    }
                    if let Some(tab) = guard.app_state.tabs.iter_mut().find(|t| t.id == tab_id) {
                        tab.hibernated = true;
                    }
                }
            }
            snapshot_to_save = if hibernated_ids.is_empty() {
                None
            } else {
                Some(guard.app_state.clone())
            };
        }

        for wv in to_hide {
            quiet_view(&wv);
        }
        for wv in to_close {
            let _ = wv.close();
        }
        if let Some(ref st) = snapshot_to_save {
            let _ = save_persisted_state(&self.app_data_dir, st);
        }
        if let Ok(guard) = self.app_handle.lock() {
            if let Some(ref app) = *guard {
                if !hibernated_ids.is_empty() {
                    let _ = app.emit("tabs-hibernated", hibernated_ids.clone());
                }
            }
        }
        hibernated_ids
    }

    pub fn hibernate_tab(&self, tab_id: &str) {
        self.dock_tab(tab_id);
        let (close_wv, hide_wv, state_opt) = {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            guard.forget_selected(tab_id);
            let (close_wv, hide_wv) = match guard.live_views.remove(tab_id) {
                Some(lv) => Self::retire_view(&mut guard, lv),
                None => (None, None),
            };
            if let Some(tab) = guard.app_state.tabs.iter_mut().find(|t| t.id == tab_id) {
                if !tab.url.trim().is_empty() && tab.kind == TabKind::Web {
                    tab.hibernated = true;
                }
            }
            (close_wv, hide_wv, Some(guard.app_state.clone()))
        };
        if let Some(wv) = hide_wv {
            quiet_view(&wv);
        }
        if let Some(wv) = close_wv {
            let _ = wv.close();
        }
        if let Some(ref st) = state_opt {
            let _ = save_persisted_state(&self.app_data_dir, st);
        }
    }

    pub fn set_overlay_active(&self, window: &str, active: bool) {
        let view_to_toggle: Option<(bool, Webview, ContentBounds, Option<PhysicalInsets>)> = {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let Some(stage) = guard.stages.get_mut(window) else {
                return;
            };
            stage.overlay_active = active;
            let (can_show, bounds, insets) =
                (stage.can_show(), stage.viewport, stage.physical_insets);
            guard
                .shown_view(window)
                .map(|lv| (can_show, lv.webview.clone(), bounds, insets))
        };

        if let Some((show, wv, bounds, insets)) = view_to_toggle {
            if show {
                if let Some((pos, size)) = self.resolve_physical_bounds(window, bounds, insets) {
                    apply_webview_bounds(&wv, pos, size);
                    self.show_if_still_selected(window, &wv);
                    return;
                }
            }
            let _ = wv.hide();
        }
    }

    /// Shows a page picked a moment ago. Another tab may have been selected since, in which
    /// case it is hidden again so the two do not share the window.
    fn show_if_still_selected(&self, window: &str, webview: &Webview) {
        let _ = webview.show();
        let still_selected = {
            let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            guard
                .shown_view(window)
                .is_some_and(|lv| lv.webview.label() == webview.label())
        };
        if !still_selected {
            let _ = webview.hide();
        }
    }

    pub fn sync_viewport(&self, window: &str, mut bounds: ContentBounds) {
        let inner = self.window_inner_size(window);
        let scale = self.window_scale_factor(window);
        let (active_wv, chosen_bounds) = {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let Some(stage) = guard.stages.get_mut(window) else {
                return;
            };

            // Don't derive the CSS-to-physical factor from the DOM viewport size: it lags behind
            // live resizes. The factor is more than the display scale. App zoom and Windows
            // "Text size" apply too; WebView2's devicePixelRatio includes all three.
            let factor = if cfg!(windows) {
                Some(bounds.device_pixel_ratio)
            } else {
                scale.map(|s| s * stage.shell_zoom)
            };

            // On macOS the window's inner size can include a strip (the title bar) above the page,
            // so the page is shorter than the inner size. Child web views are positioned from the
            // top of the inner size, so shift them down by that strip or they cover the tab row.
            // This must read the DOM-reported viewport height *before* it is overwritten below.
            let top_offset = if cfg!(target_os = "macos") {
                match (inner, factor) {
                    (Some(sz), Some(factor)) => {
                        macos_title_strip(sz.height, bounds.viewport_height, factor)
                    }
                    _ => 0,
                }
            } else {
                0
            };

            if let (Some(sz), Some(factor)) = (inner, factor) {
                bounds = with_viewport_from_factor(bounds, sz.width, sz.height, factor);
            }
            stage.viewport = bounds;

            let computed = inner.and_then(|sz| {
                let (mut pos, size) = compute_physical_rect(sz.width, sz.height, bounds)?;
                pos.y += top_offset;
                let rect = (pos, size);
                stage.physical_insets = Some(PhysicalInsets {
                    left: pos.x,
                    top: pos.y,
                    right_inset: sz
                        .width
                        .saturating_sub(pos.x.max(0) as u32 + size.width),
                    bottom_inset: sz
                        .height
                        .saturating_sub(pos.y.max(0) as u32 + size.height),
                });
                Some(rect)
            });

            let visible = stage.can_show() && bounds.width > 1.0 && bounds.height > 1.0;
            let wv = guard
                .shown_view(window)
                .map(|lv| (visible, lv.webview.clone()));
            (wv, computed)
        };

        if let Some((visible, wv)) = active_wv {
            if visible {
                if let Some((pos, size)) = chosen_bounds {
                    apply_webview_bounds(&wv, pos, size);
                    self.show_if_still_selected(window, &wv);
                    return;
                }
            }
            let _ = wv.hide();
        }
    }

    pub fn activate_web_tab(
        self: &Arc<Self>,
        app: &AppHandle,
        window: &str,
        tab_id: &str,
        url_str: &str,
        session_id: &str,
    ) -> Result<(), String> {
        let normalized_url = normalize_user_url(url_str)?;
        // The tab's workspace has just moved to another window, which will show it.
        if !self.may_show(window, tab_id) {
            return Ok(());
        }
        self.dock_if_session_changed(tab_id, session_id);

        let (
            prev_wv,
            existing_same_session,
            old_diff_close,
            old_diff_hide,
            bounds,
            insets,
            overlay,
            popped_out,
        ) = {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let Some(prev_id) = guard.stages.get(window).map(|s| s.active_web_tab_id.clone())
            else {
                return Ok(());
            };
            let prev_wv = prev_id
                .as_ref()
                .filter(|id| id.as_str() != tab_id)
                .and_then(|id| {
                    if let Some(lv) = guard.live_views.get_mut(id) {
                        lv.last_active_at = Instant::now();
                        lv.popout.is_none().then(|| lv.webview.clone())
                    } else {
                        None
                    }
                });

            let existing = guard.live_views.get(tab_id).and_then(|lv| {
                if lv.session_id == session_id {
                    Some(lv.webview.clone())
                } else {
                    None
                }
            });

            let (old_diff_close, old_diff_hide) = if existing.is_none() {
                match guard.live_views.remove(tab_id) {
                    Some(lv) => Self::retire_view(&mut guard, lv),
                    None => (None, None),
                }
            } else {
                (None, None)
            };

            let Some(stage) = guard.stages.get_mut(window) else {
                return Ok(());
            };
            stage.active_web_tab_id = Some(tab_id.to_owned());
            let (bounds, insets, overlay) =
                (stage.viewport, stage.physical_insets, !stage.can_show());
            if let Some(lv) = guard.live_views.get_mut(tab_id) {
                lv.last_active_at = Instant::now();
            }
            if let Some(tab) = guard.app_state.tabs.iter_mut().find(|t| t.id == tab_id) {
                tab.hibernated = false;
            }
            (
                prev_wv,
                existing,
                old_diff_close,
                old_diff_hide,
                bounds,
                insets,
                overlay,
                guard
                    .live_views
                    .get(tab_id)
                    .is_some_and(|lv| lv.popout.is_some()),
            )
        };

        if let Some(prev) = prev_wv {
            let _ = prev.hide();
        }
        if let Some(old) = old_diff_hide {
            quiet_view(&old);
        }
        if let Some(old) = old_diff_close {
            let _ = old.close();
        }

        // The page is in its own window: leave it there.
        if popped_out {
            return Ok(());
        }

        if let Some(wv) = existing_same_session {
            if !overlay {
                if let Some((pos, size)) = self.resolve_physical_bounds(window, bounds, insets) {
                    apply_webview_bounds(&wv, pos, size);
                    self.show_if_still_selected(window, &wv);
                    return Ok(());
                }
            }
            let _ = wv.hide();
            return Ok(());
        }

        self.create_child_webview(
            app,
            window,
            tab_id,
            &normalized_url,
            session_id,
            bounds,
            insets,
            overlay,
        )
    }

    fn may_show(&self, window: &str, tab_id: &str) -> bool {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.may_show(window, tab_id)
    }

    pub fn navigate_tab(
        self: &Arc<Self>,
        app: &AppHandle,
        window: &str,
        tab_id: &str,
        raw_url: &str,
        session_id: &str,
    ) -> Result<String, String> {
        let normalized_url = normalize_user_url(raw_url)?;
        let parsed = Url::parse(&normalized_url)
            .map_err(|e| format!("Invalid URL '{}': {}", raw_url, e))?;

        if !self.may_show(window, tab_id) {
            return Ok(normalized_url);
        }
        self.dock_if_session_changed(tab_id, session_id);

        let (existing, bounds, insets, can_show, popped_out) = {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let Some(stage) = guard.stages.get_mut(window) else {
                return Ok(normalized_url);
            };
            stage.active_web_tab_id = Some(tab_id.to_owned());
            let (bounds, insets, can_show) =
                (stage.viewport, stage.physical_insets, stage.can_show());
            if let Some(tab) = guard.app_state.tabs.iter_mut().find(|t| t.id == tab_id) {
                tab.url = normalized_url.clone();
                tab.hibernated = false;
            }
            let existing = guard.live_views.get_mut(tab_id).and_then(|lv| {
                if lv.session_id == session_id {
                    lv.url = normalized_url.clone();
                    lv.last_active_at = Instant::now();
                    Some(lv.webview.clone())
                } else {
                    None
                }
            });
            (
                existing,
                bounds,
                insets,
                can_show,
                guard
                    .live_views
                    .get(tab_id)
                    .is_some_and(|lv| lv.popout.is_some()),
            )
        };

        if let Some(wv) = existing {
            if popped_out {
                // Its own window already shows it.
            } else if can_show {
                if let Some((pos, size)) = self.resolve_physical_bounds(window, bounds, insets) {
                    apply_webview_bounds(&wv, pos, size);
                    self.show_if_still_selected(window, &wv);
                }
            } else {
                let _ = wv.hide();
            }
            wv.navigate(parsed)
                .map_err(|e| format!("Navigation failed: {}", e))?;
            Ok(normalized_url)
        } else {
            self.activate_web_tab(app, window, tab_id, &normalized_url, session_id)?;
            Ok(normalized_url)
        }
    }

    pub fn deactivate_web_views(&self, window: &str) {
        let to_hide: Option<Webview> = {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            guard
                .stages
                .get_mut(window)
                .and_then(|s| s.active_web_tab_id.take())
                .and_then(|id| guard.live_views.get_mut(&id))
                .and_then(|lv| {
                    lv.last_active_at = Instant::now();
                    lv.popout.is_none().then(|| lv.webview.clone())
                })
        };
        if let Some(wv) = to_hide {
            let _ = wv.hide();
        }
    }

    /// A new session needs a new page, which starts out in the main window.
    fn dock_if_session_changed(&self, tab_id: &str, session_id: &str) {
        let changed = {
            let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            guard
                .live_views
                .get(tab_id)
                .is_some_and(|lv| lv.popout.is_some() && lv.session_id != session_id)
        };
        if changed {
            self.dock_tab(tab_id);
        }
    }

    pub fn tab_go_back(&self, tab_id: &str) {
        if let Some(wv) = self.get_live_webview(tab_id) {
            let _ = wv.eval("window.history.back()");
        }
    }

    pub fn tab_go_forward(&self, tab_id: &str) {
        if let Some(wv) = self.get_live_webview(tab_id) {
            let _ = wv.eval("window.history.forward()");
        }
    }

    pub fn tab_reload(&self, tab_id: &str) {
        if let Some(wv) = self.get_live_webview(tab_id) {
            let _ = wv.eval("window.location.reload()");
        }
    }

    pub fn tab_set_zoom(&self, tab_id: &str, factor: f64) -> Result<(), String> {
        let clamped = factor.clamp(0.5, 2.5);
        if let Some(wv) = self.get_live_webview(tab_id) {
            wv.set_zoom(clamped)
                .map_err(|e| format!("Failed to set tab zoom: {}", e))?;
        }
        Ok(())
    }

    pub fn fill_credentials_in_active_tab(
        &self,
        window: &str,
        username: &str,
        password: &str,
    ) -> Result<(), String> {
        let wv = {
            let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let active_id = guard
                .stages
                .get(window)
                .and_then(|s| s.active_web_tab_id.as_ref())
                .ok_or_else(|| "No active web tab to fill.".to_owned())?;
            guard
                .live_views
                .get(active_id)
                .map(|lv| lv.webview.clone())
                .ok_or_else(|| "Active tab is not loaded.".to_owned())?
        };

        let user_json = serde_json::to_string(username).unwrap_or_else(|_| "\"\"".to_owned());
        let pass_json = serde_json::to_string(password).unwrap_or_else(|_| "\"\"".to_owned());
        let script = format!(
            r#"(() => {{
  const username = {user_json};
  const password = {pass_json};
  const setVal = (el, val) => {{
    if (!el || val === undefined || val === null) return false;
    const proto = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value');
    if (proto && proto.set) {{
      proto.set.call(el, val);
    }} else {{
      el.value = val;
    }}
    el.dispatchEvent(new Event('input', {{ bubbles: true }}));
    el.dispatchEvent(new Event('change', {{ bubbles: true }}));
    return true;
  }};
  const isVisible = (el) => !!(el && (el.offsetWidth || el.offsetHeight || el.getClientRects().length));
  const passInput = Array.from(document.querySelectorAll('input[type="password"]')).find(isVisible);
  let userInput = null;
  if (passInput && passInput.form) {{
    userInput = Array.from(passInput.form.querySelectorAll('input[type="email"], input[type="text"], input[name*="user" i], input[name*="mail" i], input:not([type])')).find(el => isVisible(el) && el !== passInput);
  }}
  if (!userInput) {{
    userInput = Array.from(document.querySelectorAll('input[type="email"], input[autocomplete="username"], input[name*="user" i], input[name*="email" i], input[name*="login" i], input[type="text"]')).find(isVisible);
  }}
  if (userInput && username) setVal(userInput, username);
  if (passInput && password) {{
    setVal(passInput, password);
    passInput.focus();
  }} else if (userInput) {{
    userInput.focus();
  }}
}})();"#,
            user_json = user_json,
            pass_json = pass_json
        );

        wv.eval(&script)
            .map_err(|e| format!("Failed to fill credentials: {}", e))
    }

    fn get_live_webview(&self, tab_id: &str) -> Option<Webview> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let lv = guard.live_views.get_mut(tab_id)?;
        lv.last_active_at = Instant::now();
        Some(lv.webview.clone())
    }

    fn create_child_webview(
        self: &Arc<Self>,
        app: &AppHandle,
        window: &str,
        tab_id: &str,
        url_str: &str,
        session_id: &str,
        bounds: ContentBounds,
        insets: Option<PhysicalInsets>,
        overlay: bool,
    ) -> Result<(), String> {
        let host_win = app
            .get_window(window)
            .ok_or_else(|| "Window not found.".to_owned())?;

        let parsed =
            Url::parse(url_str).map_err(|e| format!("Invalid URL '{}': {}", url_str, e))?;
        let label = format!("site-{}", Uuid::new_v4().simple());
        let opened_from_tab_id = self.take_pending_new_tab_source(url_str);

        let label_nav = label.clone();
        let label_title = label.clone();
        let label_pop = label.clone();

        let tab_id_nav = tab_id.to_owned();
        let mgr_nav = Arc::clone(self);
        let app_nav = app.clone();

        let tab_id_title = tab_id.to_owned();
        let mgr_title = Arc::clone(self);
        let app_title = app.clone();

        let tab_id_pop = tab_id.to_owned();
        let mgr_pop = Arc::clone(self);
        let app_pop = app.clone();

        #[cfg(windows)]
        let builder_url = {
            let _ = parsed;
            Url::parse("about:blank").map_err(|e| e.to_string())?
        };
        #[cfg(not(windows))]
        let builder_url = parsed;

        let mut builder = WebviewBuilder::new(&label, WebviewUrl::External(builder_url))
            .on_page_load(move |_wv, payload| {
                let raw_url = payload.url().as_str();
                if raw_url == "about:blank" {
                    return;
                }
                if mgr_nav
                    .inner
                    .lock()
                    .is_ok_and(|g| g.is_retired_view(&tab_id_nav, &label_nav))
                {
                    return;
                }
                if payload.event() == PageLoadEvent::Started {
                    if let Ok(mut guard) = mgr_nav.inner.lock() {
                        if let Some(lv) = guard.live_views.get_mut(&tab_id_nav) {
                            lv.loading_since = Some(Instant::now());
                        }
                    }
                }
                if payload.event() == PageLoadEvent::Finished {
                    let url = payload.url().to_string();
                    let favicon_url = derive_favicon_url(payload.url());
                    if let Ok(mut guard) = mgr_nav.inner.lock() {
                        if let Some(lv) = guard.live_views.get_mut(&tab_id_nav) {
                            lv.url = url.clone();
                            lv.loading_since = None;
                            lv.has_committed_document = true;
                        }
                        if let Some(tab) =
                            guard.app_state.tabs.iter_mut().find(|t| t.id == tab_id_nav)
                        {
                            tab.url = url.clone();
                            tab.hibernated = false;
                            if favicon_url.is_some() {
                                tab.favicon_url = favicon_url.clone();
                            }
                            if !tab.custom_title && (tab.title.is_empty() || tab.title == "New Tab") {
                                if let Some(host) = payload.url().host_str() {
                                    tab.title = host.to_owned();
                                }
                            }
                        }
                    }
                    let _ = app_nav.emit(
                        "tab-navigated",
                        TabNavigatedEvent {
                            tab_id: tab_id_nav.clone(),
                            url,
                            favicon_url,
                        },
                    );
                }
            })
            .on_document_title_changed(move |_wv, title| {
                let clean = title.trim();
                if clean.is_empty() || clean == "about:blank" {
                    return;
                }
                let mut popout_title: Option<(Window, String)> = None;
                if let Ok(mut guard) = mgr_title.inner.lock() {
                    if guard.is_retired_view(&tab_id_title, &label_title) {
                        return;
                    }
                    let window = guard
                        .live_views
                        .get(&tab_id_title)
                        .and_then(|lv| lv.popout.clone());
                    if let Some(tab) =
                        guard.app_state.tabs.iter_mut().find(|t| t.id == tab_id_title)
                    {
                        if !tab.custom_title {
                            tab.title = clean.to_owned();
                        }
                        popout_title = window.map(|w| (w, popout::window_title(&tab.title)));
                    }
                }
                if let Some((window, title)) = popout_title {
                    let _ = window.set_title(&title);
                }
                let _ = app_title.emit(
                    "tab-title-changed",
                    TabTitleChangedEvent {
                        tab_id: tab_id_title.clone(),
                        title: clean.to_owned(),
                    },
                );
            })
            .on_new_window(move |url, features| {
                if mgr_pop
                    .inner
                    .lock()
                    .is_ok_and(|g| g.is_retired_view(&tab_id_pop, &label_pop))
                {
                    return NewWindowResponse::Deny;
                }
                let scheme = url.scheme();
                // A popup that asks for a size is a sign-in or payment window. It has to be a
                // real window so it can report back to the page through `window.opener`.
                let is_popup = features.size().is_some();
                if !is_popup && (scheme == "http" || scheme == "https") {
                    let url_str = url.to_string();
                    mgr_pop.record_pending_new_tab_source(&url_str, &tab_id_pop);
                    let _ = app_pop.emit(
                        "open-url-in-new-tab",
                        OpenUrlInNewTabEvent {
                            source_tab_id: tab_id_pop.clone(),
                            url: url_str,
                        },
                    );
                    NewWindowResponse::Deny
                } else {
                    NewWindowResponse::Allow
                }
            });

        #[cfg(not(windows))]
        {
            let tab_id_dl = tab_id.to_owned();
            let view_label_dl = label.clone();
            let mgr_dl = Arc::clone(self);
            let app_dl = app.clone();
            builder = builder.on_download(move |_wv, event| {
                mgr_dl.on_download_fallback(&app_dl, &tab_id_dl, &view_label_dl, event)
            });
        }

        // Tauri's own file-drop handler blocks HTML5 drag-and-drop inside pages on Windows.
        builder = builder.disable_drag_drop_handler();

        #[cfg(not(target_os = "macos"))]
        {
            // Views with the same data folder share one browser. Within it, each profile keeps
            // its own cookies, storage and cache.
            let folder = if self.shared_browser {
                builder = builder.profile_identifier(profile_id(session_id));
                SHARED_BROWSER_FOLDER.to_owned()
            } else {
                sanitize_id(session_id)
            };
            let data_dir = self.app_data_dir.join("sessions").join(folder);
            let _ = std::fs::create_dir_all(&data_dir);
            builder = builder.data_directory(data_dir);
        }

        #[cfg(target_os = "macos")]
        {
            builder = builder.profile_identifier(profile_id(session_id));
        }

        let resolved = host_win.inner_size().ok().and_then(|inner| {
            insets
                .and_then(|ins| compute_rect_from_insets(inner.width, inner.height, ins))
                .or_else(|| compute_physical_rect(inner.width, inner.height, bounds))
        });
        let (pos, size, should_show) = match resolved {
            Some((p, s)) if !overlay => (
                p,
                PhysicalSize::new(s.width.max(1), s.height.max(1)),
                true,
            ),
            Some((p, s)) => (
                p,
                PhysicalSize::new(s.width.max(100), s.height.max(100)),
                false,
            ),
            None => (
                PhysicalPosition::new(bounds.x.round() as i32, bounds.y.round() as i32),
                PhysicalSize::new(100, 100),
                false,
            ),
        };
        let webview = host_win
            .add_child(builder, pos, size)
            .map_err(|e| format!("Failed to create browser view: {}", e))?;
        #[cfg(target_os = "macos")]
        {
            crate::downloads_macos::install();
            crate::page_menu_macos::install();
        }

        let (theme, download_dir, still_selected_and_visible) = {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(tab) = guard.app_state.tabs.iter_mut().find(|t| t.id == tab_id) {
                tab.url = url_str.to_owned();
                tab.hibernated = false;
            }
            let theme = guard
                .app_state
                .tabs
                .iter()
                .find(|t| t.id == tab_id)
                .map(|t| page_theme(&guard.app_state, t))
                .unwrap_or_default();
            guard.live_views.insert(
                tab_id.to_owned(),
                LiveTabView {
                    label: label.clone(),
                    session_id: session_id.to_owned(),
                    url: url_str.to_owned(),
                    webview: webview.clone(),
                    last_active_at: Instant::now(),
                    theme,
                    loading_since: None,
                    active_downloads: 0,
                    opened_from_tab_id,
                    has_committed_document: false,
                    popout: None,
                    host: window.to_owned(),
                },
            );
            // Re-check after add_child: the user may have switched workspaces or tabs while
            // the new WebView2 was initializing.
            let visible_now = should_show
                && guard
                    .stages
                    .get(window)
                    .is_some_and(|s| s.can_show() && s.active_web_tab_id.as_deref() == Some(tab_id))
                && guard
                    .live_views
                    .get(tab_id)
                    .is_some_and(|lv| lv.label == label && lv.popout.is_none() && lv.host == window);
            (
                theme,
                guard.app_state.settings.download_dir.clone(),
                visible_now,
            )
        };

        if !still_selected_and_visible {
            let _ = webview.hide();
        } else {
            self.show_if_still_selected(window, &webview);
        }

        #[cfg(windows)]
        {
            let blocker = Arc::clone(&self.ad_blocker);
            let initial_url = url_str.to_owned();
            let nav_url = url_str.to_owned();
            let mgr_win = Arc::clone(self);
            let app_win = app.clone();
            let tab_id_win = tab_id.to_owned();
            let view_label_win = label;
            let _ = webview.with_webview(move |platform| {
                downloads_windows::apply_default_folder(&platform, &download_dir);
                downloads_windows::attach(
                    &platform,
                    app_win,
                    Arc::clone(&mgr_win),
                    tab_id_win.clone(),
                    view_label_win,
                );
                page_menu_windows::attach(&platform);
                let on_navigate: Box<dyn Fn()> = Box::new(move || {
                    mgr_win.mark_loading(&tab_id_win);
                });
                adblock_windows::attach(&platform, blocker, initial_url, on_navigate);
                if theme != ThemePreference::System {
                    tab_theme::apply_native(&platform, theme);
                }
                // The first page has to wait until its response can be watched.
                match unsafe { platform.controller().CoreWebView2() } {
                    Ok(core) => {
                        let target = core.clone();
                        force_download_windows::attach(&core, move || {
                            if let Err(err) = downloads_windows::navigate(&target, &nav_url) {
                                eprintln!("Warning: {}", err);
                            }
                        });
                    }
                    Err(err) => eprintln!("Warning: Failed to get CoreWebView2: {}", err),
                }
            });
        }
        #[cfg(target_os = "macos")]
        {
            let _ = download_dir;
            let _ = webview.with_webview(|platform| adblock_macos::attach(&platform));
            if theme != ThemePreference::System {
                tab_theme::apply(&webview, theme);
            }
        }
        #[cfg(not(any(windows, target_os = "macos")))]
        {
            let _ = download_dir;
            if theme != ThemePreference::System {
                tab_theme::apply(&webview, theme);
            }
        }

        Ok(())
    }
}

/// The light or dark preference a tab's page gets: the tab's own if set, else its workspace's.
/// `System` leaves the page following the app setting.
fn page_theme(state: &AppStatePayload, tab: &TabItem) -> ThemePreference {
    if tab.theme != ThemePreference::System {
        return tab.theme;
    }
    state
        .workspaces
        .iter()
        .find(|w| w.id == tab.workspace_id)
        .map(|w| w.theme)
        .unwrap_or_default()
}

fn apply_webview_bounds(wv: &Webview, pos: PhysicalPosition<i32>, size: PhysicalSize<u32>) {
    let _ = wv.set_bounds(Rect {
        position: pos.into(),
        size: size.into(),
    });
}

fn compute_rect_from_insets(
    inner_w: u32,
    inner_h: u32,
    insets: PhysicalInsets,
) -> Option<(PhysicalPosition<i32>, PhysicalSize<u32>)> {
    if inner_w == 0 || inner_h == 0 {
        return None;
    }
    let left = insets.left.clamp(0, inner_w as i32);
    let top = insets.top.clamp(0, inner_h as i32);
    let pw = inner_w
        .saturating_sub(left as u32)
        .saturating_sub(insets.right_inset);
    let ph = inner_h
        .saturating_sub(top as u32)
        .saturating_sub(insets.bottom_inset);
    if pw == 0 || ph == 0 {
        return None;
    }
    Some((PhysicalPosition::new(left, top), PhysicalSize::new(pw, ph)))
}

/// Height in physical pixels of a strip (macOS title bar) that sits above the page inside the
/// window's inner size: `inner_h` minus the page's own height (`viewport_height` CSS px).
///
/// Returns 0 unless the strip is plausibly a title bar. A gap under 4 CSS px is rounding noise
/// (`clientHeight` is an integer, and zoom is fractional); a gap over 120 CSS px or a negative
/// one means the DOM measurement is stale or unrelated (e.g. mid-resize), so it is ignored.
fn macos_title_strip(inner_h: u32, viewport_height: f64, factor: f64) -> i32 {
    if viewport_height <= 0.0 || factor <= 0.0 {
        return 0;
    }
    let gap = f64::from(inner_h) - (viewport_height * factor).round();
    if (4.0 * factor..=120.0 * factor).contains(&gap) {
        gap.round() as i32
    } else {
        0
    }
}

/// Sets the CSS viewport size to what the window holds at `factor` physical pixels per CSS pixel.
fn with_viewport_from_factor(
    mut bounds: ContentBounds,
    inner_w: u32,
    inner_h: u32,
    factor: f64,
) -> ContentBounds {
    if factor > 0.0 {
        bounds.viewport_width = f64::from(inner_w) / factor;
        bounds.viewport_height = f64::from(inner_h) / factor;
    }
    bounds
}

fn compute_physical_rect(
    inner_w: u32,
    inner_h: u32,
    bounds: ContentBounds,
) -> Option<(PhysicalPosition<i32>, PhysicalSize<u32>)> {
    if inner_w == 0 || inner_h == 0 || bounds.width <= 0.0 || bounds.height <= 0.0 {
        return None;
    }

    if bounds.viewport_width > 0.0 && bounds.viewport_height > 0.0 {
        let sx = inner_w as f64 / bounds.viewport_width;
        let sy = inner_h as f64 / bounds.viewport_height;
        let px = (bounds.x * sx).round().clamp(0.0, inner_w as f64) as i32;
        let py = (bounds.y * sy).round().clamp(0.0, inner_h as f64) as i32;
        let right = ((bounds.x + bounds.width) * sx)
            .round()
            .clamp(px as f64, inner_w as f64) as i32;
        let bottom = ((bounds.y + bounds.height) * sy)
            .round()
            .clamp(py as f64, inner_h as f64) as i32;
        let pw = (right - px).max(0) as u32;
        let ph = (bottom - py).max(0) as u32;
        if pw == 0 || ph == 0 {
            return None;
        }
        Some((PhysicalPosition::new(px, py), PhysicalSize::new(pw, ph)))
    } else {
        let px = bounds.x.round().clamp(0.0, inner_w as f64) as i32;
        let py = bounds.y.round().clamp(0.0, inner_h as f64) as i32;
        let right = (bounds.x + bounds.width)
            .round()
            .clamp(px as f64, inner_w as f64) as i32;
        let bottom = (bounds.y + bounds.height)
            .round()
            .clamp(py as f64, inner_h as f64) as i32;
        let pw = (right - px).max(0) as u32;
        let ph = (bottom - py).max(0) as u32;
        if pw == 0 || ph == 0 {
            return None;
        }
        Some((PhysicalPosition::new(px, py), PhysicalSize::new(pw, ph)))
    }
}

/// The browser profile that belongs to a session.
fn profile_id(session_id: &str) -> [u8; 16] {
    Uuid::parse_str(session_id)
        .unwrap_or_else(|_| Uuid::new_v5(&Uuid::NAMESPACE_OID, session_id.as_bytes()))
        .into_bytes()
}

fn sanitize_id(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect();
    if cleaned.is_empty() {
        "default".to_owned()
    } else {
        cleaned
    }
}

fn derive_favicon_url(url: &Url) -> Option<String> {
    let scheme = url.scheme();
    if scheme != "http" && scheme != "https" {
        return None;
    }
    let host = url.host_str()?;
    let port_part = url.port().map(|p| format!(":{}", p)).unwrap_or_default();
    Some(format!("{}://{}{}/favicon.ico", scheme, host, port_part))
}

pub fn normalize_user_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Empty URL.".to_owned());
    }
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        Url::parse(trimmed).map_err(|e| format!("Invalid URL: {}", e))?;
        return Ok(trimmed.to_owned());
    }
    if !trimmed.contains(' ') && (trimmed.contains('.') || trimmed.starts_with("localhost")) {
        let candidate = format!("https://{}", trimmed);
        if Url::parse(&candidate).is_ok() {
            return Ok(candidate);
        }
    }
    let encoded: String = url::form_urlencoded::byte_serialize(trimmed.as_bytes()).collect();
    Ok(format!("https://duckduckgo.com/?q={}", encoded))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_urls_and_queries() {
        assert_eq!(normalize_user_url("https://example.com").unwrap(), "https://example.com");
        assert_eq!(normalize_user_url("github.com/openai").unwrap(), "https://github.com/openai");
        assert_eq!(normalize_user_url("tauri v2 docs").unwrap(), "https://duckduckgo.com/?q=tauri+v2+docs");
    }

    #[test]
    fn computes_exact_physical_rect_100_dpi() {
        let bounds = ContentBounds {
            x: 224.0,
            y: 82.0,
            width: 976.0,
            height: 718.0,
            viewport_width: 1200.0,
            viewport_height: 800.0,
            device_pixel_ratio: 0.0,
        };
        let (pos, size) = compute_physical_rect(1200, 800, bounds).unwrap();
        assert_eq!(pos, PhysicalPosition::new(224, 82));
        assert_eq!(size, PhysicalSize::new(976, 718));
    }

    #[test]
    fn stale_dom_viewport_does_not_shrink_the_view_when_text_is_scaled() {
        // 1380x880 window at 100% display scale and 110% text size, with an out-of-date viewport.
        let stale = ContentBounds {
            x: 56.0,
            y: 82.0,
            width: 1380.0 / 1.1 - 56.0,
            height: 880.0 / 1.1 - 82.0,
            viewport_width: 900.0,
            viewport_height: 600.0,
            device_pixel_ratio: 1.1,
        };
        let bounds = with_viewport_from_factor(stale, 1380, 880, stale.device_pixel_ratio);
        let (pos, size) = compute_physical_rect(1380, 880, bounds).unwrap();
        assert_eq!((pos.x, pos.y), (62, 90));
        assert_eq!(pos.x + size.width as i32, 1380);
        assert_eq!(pos.y + size.height as i32, 880);
    }

    #[test]
    fn computes_exact_physical_rect_scaled_dpi_and_text_scale() {
        // Simulates 125% Display DPI + 110% Windows TextScaleFactor:
        // physical inner size = 1500x1000, CSS viewport = 1090.909x727.272
        let vw = 1500.0 / (1.25 * 1.1);
        let vh = 1000.0 / (1.25 * 1.1);
        let bounds = ContentBounds {
            x: 224.0,
            y: 82.0,
            width: vw - 224.0,
            height: vh - 82.0,
            viewport_width: vw,
            viewport_height: vh,
            device_pixel_ratio: 0.0,
        };
        let (pos, size) = compute_physical_rect(1500, 1000, bounds).unwrap();
        assert_eq!(pos.x, (224.0 * 1.375_f64).round() as i32);
        assert_eq!(pos.y, (82.0 * 1.375_f64).round() as i32);
        assert_eq!(pos.x + size.width as i32, 1500);
        assert_eq!(pos.y + size.height as i32, 1000);
    }

    #[test]
    fn macos_title_strip_detects_title_bar_and_ignores_noise() {
        // Retina (2x): 56 physical px strip above an 800 CSS px page in a 1656 px inner height.
        assert_eq!(macos_title_strip(1656, 800.0, 2.0), 56);
        // Fractional zoom: rounding noise of a couple of px is not a title bar.
        assert_eq!(macos_title_strip(1602, 800.0, 2.0), 0);
        assert_eq!(macos_title_strip(1600, 800.0, 2.0), 0);
        // Page taller than the window (stale / mid-resize measurement).
        assert_eq!(macos_title_strip(1500, 800.0, 2.0), 0);
        // Implausibly large gap is ignored.
        assert_eq!(macos_title_strip(2000, 800.0, 2.0), 0);
        // Missing measurements.
        assert_eq!(macos_title_strip(1656, 0.0, 2.0), 0);
        assert_eq!(macos_title_strip(1656, 800.0, 0.0), 0);
        // 1x display.
        assert_eq!(macos_title_strip(828, 800.0, 1.0), 28);
    }

    #[test]
    fn compute_rect_from_insets_preserves_sidebar_and_toolbar_across_resize() {
        let insets = PhysicalInsets {
            left: 308,
            top: 113,
            right_inset: 0,
            bottom_inset: 0,
        };

        // Shrink window
        let (pos_small, size_small) = compute_rect_from_insets(1000, 700, insets).unwrap();
        assert_eq!(pos_small, PhysicalPosition::new(308, 113));
        assert_eq!(size_small, PhysicalSize::new(692, 587));

        // Enlarge / maximize window
        let (pos_max, size_max) = compute_rect_from_insets(2560, 1440, insets).unwrap();
        assert_eq!(pos_max, PhysicalPosition::new(308, 113));
        assert_eq!(size_max, PhysicalSize::new(2252, 1327));

        // Zero-sized (minimized) returns None
        assert!(compute_rect_from_insets(0, 0, insets).is_none());
        assert!(compute_rect_from_insets(250, 700, insets).is_none());
    }
}
