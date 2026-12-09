use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use tauri::webview::{NewWindowResponse, PageLoadEvent, Webview, WebviewBuilder};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, Rect, WebviewUrl};
use url::Url;
use uuid::Uuid;

use crate::adblock::AdBlocker;
#[cfg(target_os = "macos")]
use crate::adblock_macos;
#[cfg(windows)]
use crate::adblock_windows;
use crate::memory;

use crate::state::{load_persisted_state, save_persisted_state};
use crate::tab_theme;
use crate::types::{
    AppStatePayload, ContentBounds, MemoryUsage, OpenUrlInNewTabEvent, SessionMemory, TabKind,
    TabNavigatedEvent, TabTitleChangedEvent, ThemePreference,
};

const HIBERNATE_CHECK_INTERVAL_SECS: u64 = 15;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PhysicalInsets {
    left: i32,
    top: i32,
    right_inset: u32,
    bottom_inset: u32,
}

struct LiveTabView {
    session_id: String,
    url: String,
    webview: Webview,
    last_active_at: Instant,
    /// The theme override currently applied to the view.
    theme: ThemePreference,
}

struct BrowserRuntimeInner {
    app_state: AppStatePayload,
    viewport: ContentBounds,
    physical_insets: Option<PhysicalInsets>,
    overlay_active: bool,
    window_visible: bool,
    shell_zoom: f64,
    active_web_tab_id: Option<String>,
    live_views: HashMap<String, LiveTabView>,
}

pub struct BrowserManager {
    inner: Arc<Mutex<BrowserRuntimeInner>>,
    app_data_dir: PathBuf,
    app_handle: Arc<Mutex<Option<AppHandle>>>,
    shutdown: Arc<AtomicBool>,
    ad_blocker: Arc<AdBlocker>,
}

impl BrowserManager {
    pub fn new(app_data_dir: PathBuf) -> Arc<Self> {
        let app_state = load_persisted_state(&app_data_dir);
        let ad_blocker = Arc::new(AdBlocker::default());
        ad_blocker.configure(
            app_state.settings.block_ads,
            &app_state.settings.ad_allowed_sites,
        );
        let mgr = Arc::new(Self {
            inner: Arc::new(Mutex::new(BrowserRuntimeInner {
                app_state,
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
                shell_zoom: 1.0,
                window_visible: true,
                active_web_tab_id: None,
                live_views: HashMap::new(),
            })),
            app_data_dir,
            app_handle: Arc::new(Mutex::new(None)),
            shutdown: Arc::new(AtomicBool::new(false)),
            ad_blocker,
        });

        Self::spawn_hibernation_loop(&mgr);
        mgr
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

    fn reload_active_tab(&self) {
        let active = {
            let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            guard.active_web_tab_id.clone()
        };
        if let Some(tab_id) = active {
            self.tab_reload(&tab_id);
        }
    }

    pub fn shutdown(&self) {
        self.shutdown.store(true, Ordering::SeqCst);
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

    pub fn set_window_visible(&self, visible: bool) {
        let (wv_opt, viewport, insets) = {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            guard.window_visible = visible;
            let active_id = guard.active_web_tab_id.clone();
            let can_show = visible && !guard.overlay_active;
            let wv = if let Some(ref id) = active_id {
                if let Some(lv) = guard.live_views.get_mut(id) {
                    lv.last_active_at = Instant::now();
                    if can_show {
                        Some(lv.webview.clone())
                    } else {
                        None
                    }
                } else {
                    None
                }
            } else {
                None
            };
            (wv, guard.viewport, guard.physical_insets)
        };

        if let Some(wv) = wv_opt {
            if let Some((pos, size)) = self.resolve_physical_bounds(viewport, insets) {
                apply_webview_bounds(&wv, pos, size);
            }
            let _ = wv.show();
        }
    }

    pub fn on_window_resized(&self, width: u32, height: u32, minimized: bool) {
        let resize_target: Option<(Webview, PhysicalPosition<i32>, PhysicalSize<u32>, bool)> = {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let was_visible = guard.window_visible;
            let now_visible = !minimized && width > 0 && height > 0;
            guard.window_visible = now_visible;

            if now_visible && !guard.overlay_active {
                let rect = guard
                    .physical_insets
                    .and_then(|ins| compute_rect_from_insets(width, height, ins))
                    .or_else(|| compute_physical_rect(width, height, guard.viewport));
                if let (Some(wv), Some((pos, size))) = (
                    guard
                        .active_web_tab_id
                        .as_ref()
                        .and_then(|id| guard.live_views.get(id))
                        .map(|lv| lv.webview.clone()),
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

    pub fn invalidate_physical_insets(&self) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.physical_insets = None;
    }

    pub fn set_shell_zoom(&self, factor: f64) {
        let (wv_opt, viewport, insets) = {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            guard.shell_zoom = factor;
            let visible =
                guard.window_visible && !guard.overlay_active && guard.viewport.width > 1.0 && guard.viewport.height > 1.0;
            let wv = if visible {
                guard
                    .active_web_tab_id
                    .as_ref()
                    .and_then(|id| guard.live_views.get(id))
                    .map(|lv| lv.webview.clone())
            } else {
                None
            };
            (wv, guard.viewport, guard.physical_insets)
        };
        if let Some(wv) = wv_opt {
            if let Some((pos, size)) = self.resolve_physical_bounds(viewport, insets) {
                apply_webview_bounds(&wv, pos, size);
            }
        }
    }

    fn main_window_inner_size(&self) -> Option<PhysicalSize<u32>> {
        let app = self.app_handle.lock().ok().and_then(|g| g.clone())?;
        let main_win = app.get_window("main")?;
        main_win.inner_size().ok()
    }

    fn main_window_scale_factor(&self) -> Option<f64> {
        let app = self.app_handle.lock().ok().and_then(|g| g.clone())?;
        app.get_window("main")?.scale_factor().ok()
    }

    fn resolve_physical_bounds(
        &self,
        bounds: ContentBounds,
        insets: Option<PhysicalInsets>,
    ) -> Option<(PhysicalPosition<i32>, PhysicalSize<u32>)> {
        let inner = self.main_window_inner_size()?;
        insets
            .and_then(|ins| compute_rect_from_insets(inner.width, inner.height, ins))
            .or_else(|| compute_physical_rect(inner.width, inner.height, bounds))
    }

    pub fn save_state(self: &Arc<Self>, mut next_state: AppStatePayload) -> Result<(), String> {
        let mut stale_views: Vec<Webview> = Vec::new();
        let mut theme_changes: Vec<(Webview, ThemePreference)> = Vec::new();
        {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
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
                    stale_views.push(lv.webview);
                }
                if guard.active_web_tab_id.as_deref() == Some(id.as_str()) {
                    guard.active_web_tab_id = None;
                }
            }

            for tab in &next_state.tabs {
                if let Some(lv) = guard.live_views.get_mut(&tab.id) {
                    if lv.theme != tab.theme {
                        lv.theme = tab.theme;
                        theme_changes.push((lv.webview.clone(), tab.theme));
                    }
                }
            }

            guard.app_state = next_state.clone();
        }

        for wv in stale_views {
            let _ = wv.close();
        }
        for (wv, theme) in theme_changes {
            tab_theme::apply(&wv, theme);
        }
        if self.ad_blocker.configure(
            next_state.settings.block_ads,
            &next_state.settings.ad_allowed_sites,
        ) {
            self.apply_ad_rules(true);
        }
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
                    .filter(|lv| lv.session_id == session_id)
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
            let active_id = guard.active_web_tab_id.clone();
            let window_visible = guard.window_visible;

            let candidates: Vec<String> = guard
                .live_views
                .iter()
                .filter_map(|(tab_id, lv)| {
                    // When the window is open, keep the currently focused tab awake.
                    // When hidden to tray, allow hibernating all tabs after the idle timeout.
                    if window_visible && active_id.as_deref() == Some(tab_id.as_str()) {
                        return None;
                    }
                    if lv.last_active_at.elapsed() < threshold {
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
                if guard.active_web_tab_id.as_deref() == Some(tab_id.as_str()) {
                    guard.active_web_tab_id = None;
                }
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
        let mut to_close: Vec<(String, Webview)> = Vec::new();
        let snapshot_to_save: Option<AppStatePayload>;

        {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let active_id = if guard.window_visible {
                guard.active_web_tab_id.clone()
            } else {
                None
            };
            let candidates: Vec<String> = guard
                .live_views
                .keys()
                .filter(|id| active_id.as_deref() != Some(id.as_str()))
                .cloned()
                .collect();
            for tab_id in candidates {
                if guard.active_web_tab_id.as_deref() == Some(tab_id.as_str()) {
                    guard.active_web_tab_id = None;
                }
                if let Some(lv) = guard.live_views.remove(&tab_id) {
                    to_close.push((tab_id.clone(), lv.webview));
                    if let Some(tab) = guard.app_state.tabs.iter_mut().find(|t| t.id == tab_id) {
                        tab.hibernated = true;
                    }
                }
            }
            snapshot_to_save = if to_close.is_empty() {
                None
            } else {
                Some(guard.app_state.clone())
            };
        }

        let ids: Vec<String> = to_close.iter().map(|(id, _)| id.clone()).collect();
        for (_, wv) in to_close {
            let _ = wv.close();
        }
        if let Some(ref st) = snapshot_to_save {
            let _ = save_persisted_state(&self.app_data_dir, st);
        }
        if let Ok(guard) = self.app_handle.lock() {
            if let Some(ref app) = *guard {
                if !ids.is_empty() {
                    let _ = app.emit("tabs-hibernated", ids.clone());
                }
            }
        }
        ids
    }

    pub fn hibernate_tab(&self, tab_id: &str) {
        let (wv_opt, state_opt) = {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if guard.active_web_tab_id.as_deref() == Some(tab_id) {
                guard.active_web_tab_id = None;
            }
            let removed = guard.live_views.remove(tab_id);
            if let Some(tab) = guard.app_state.tabs.iter_mut().find(|t| t.id == tab_id) {
                if !tab.url.trim().is_empty() && tab.kind == TabKind::Web {
                    tab.hibernated = true;
                }
            }
            (removed.map(|l| l.webview), Some(guard.app_state.clone()))
        };
        if let Some(wv) = wv_opt {
            let _ = wv.close();
        }
        if let Some(ref st) = state_opt {
            let _ = save_persisted_state(&self.app_data_dir, st);
        }
    }

    pub fn set_overlay_active(&self, active: bool) {
        let view_to_toggle: Option<(bool, Webview, ContentBounds, Option<PhysicalInsets>)> = {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            guard.overlay_active = active;
            let bounds = guard.viewport;
            let insets = guard.physical_insets;
            let can_show = !active && guard.window_visible;
            guard
                .active_web_tab_id
                .as_ref()
                .and_then(|id| guard.live_views.get(id))
                .map(|lv| (can_show, lv.webview.clone(), bounds, insets))
        };

        if let Some((show, wv, bounds, insets)) = view_to_toggle {
            if show {
                if let Some((pos, size)) = self.resolve_physical_bounds(bounds, insets) {
                    apply_webview_bounds(&wv, pos, size);
                    let _ = wv.show();
                    return;
                }
            }
            let _ = wv.hide();
        }
    }

    pub fn sync_viewport(&self, mut bounds: ContentBounds) {
        let inner = self.main_window_inner_size();
        let scale = self.main_window_scale_factor();
        let (active_wv, chosen_bounds) = {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());

            // Don't derive the CSS-to-physical factor from the DOM viewport size: it lags behind
            // live resizes. The factor is more than the display scale. App zoom and Windows
            // "Text size" apply too; WebView2's devicePixelRatio includes all three.
            let factor = if cfg!(windows) {
                Some(bounds.device_pixel_ratio)
            } else {
                scale.map(|s| s * guard.shell_zoom)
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
            guard.viewport = bounds;

            let computed = inner.and_then(|sz| {
                let (mut pos, size) = compute_physical_rect(sz.width, sz.height, bounds)?;
                pos.y += top_offset;
                let rect = (pos, size);
                guard.physical_insets = Some(PhysicalInsets {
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

            let visible =
                guard.window_visible && !guard.overlay_active && bounds.width > 1.0 && bounds.height > 1.0;
            let wv = guard
                .active_web_tab_id
                .as_ref()
                .and_then(|id| guard.live_views.get(id))
                .map(|lv| (visible, lv.webview.clone()));
            (wv, computed)
        };

        if let Some((visible, wv)) = active_wv {
            if visible {
                if let Some((pos, size)) = chosen_bounds {
                    apply_webview_bounds(&wv, pos, size);
                    let _ = wv.show();
                    return;
                }
            }
            let _ = wv.hide();
        }
    }

    pub fn activate_web_tab(
        self: &Arc<Self>,
        app: &AppHandle,
        tab_id: &str,
        url_str: &str,
        session_id: &str,
    ) -> Result<(), String> {
        let normalized_url = normalize_user_url(url_str)?;

        let (prev_wv, existing_same_session, old_diff_session, bounds, insets, overlay) = {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let prev_id = guard.active_web_tab_id.clone();
            let prev_wv = prev_id
                .as_ref()
                .filter(|id| id.as_str() != tab_id)
                .and_then(|id| {
                    if let Some(lv) = guard.live_views.get_mut(id) {
                        lv.last_active_at = Instant::now();
                        Some(lv.webview.clone())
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

            let old_diff_session = if existing.is_none() {
                guard.live_views.remove(tab_id).map(|l| l.webview)
            } else {
                None
            };

            guard.active_web_tab_id = Some(tab_id.to_owned());
            if let Some(lv) = guard.live_views.get_mut(tab_id) {
                lv.last_active_at = Instant::now();
            }
            if let Some(tab) = guard.app_state.tabs.iter_mut().find(|t| t.id == tab_id) {
                tab.hibernated = false;
            }
            (
                prev_wv,
                existing,
                old_diff_session,
                guard.viewport,
                guard.physical_insets,
                guard.overlay_active || !guard.window_visible,
            )
        };

        if let Some(prev) = prev_wv {
            let _ = prev.hide();
        }
        if let Some(old) = old_diff_session {
            let _ = old.close();
        }

        if let Some(wv) = existing_same_session {
            if !overlay {
                if let Some((pos, size)) = self.resolve_physical_bounds(bounds, insets) {
                    apply_webview_bounds(&wv, pos, size);
                    let _ = wv.show();
                    return Ok(());
                }
            }
            let _ = wv.hide();
            return Ok(());
        }

        self.create_child_webview(app, tab_id, &normalized_url, session_id, bounds, insets, overlay)
    }

    pub fn navigate_tab(
        self: &Arc<Self>,
        app: &AppHandle,
        tab_id: &str,
        raw_url: &str,
        session_id: &str,
    ) -> Result<String, String> {
        let normalized_url = normalize_user_url(raw_url)?;
        let parsed = Url::parse(&normalized_url)
            .map_err(|e| format!("Invalid URL '{}': {}", raw_url, e))?;

        let (existing, bounds, insets, can_show) = {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            guard.active_web_tab_id = Some(tab_id.to_owned());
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
                guard.viewport,
                guard.physical_insets,
                guard.window_visible && !guard.overlay_active,
            )
        };

        if let Some(wv) = existing {
            if can_show {
                if let Some((pos, size)) = self.resolve_physical_bounds(bounds, insets) {
                    apply_webview_bounds(&wv, pos, size);
                    let _ = wv.show();
                }
            } else {
                let _ = wv.hide();
            }
            wv.navigate(parsed)
                .map_err(|e| format!("Navigation failed: {}", e))?;
            Ok(normalized_url)
        } else {
            self.activate_web_tab(app, tab_id, &normalized_url, session_id)?;
            Ok(normalized_url)
        }
    }

    pub fn deactivate_web_views(&self) {
        let to_hide: Option<Webview> = {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            guard
                .active_web_tab_id
                .take()
                .and_then(|id| guard.live_views.get_mut(&id))
                .map(|lv| {
                    lv.last_active_at = Instant::now();
                    lv.webview.clone()
                })
        };
        if let Some(wv) = to_hide {
            let _ = wv.hide();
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
        username: &str,
        password: &str,
    ) -> Result<(), String> {
        let wv = {
            let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let active_id = guard
                .active_web_tab_id
                .as_ref()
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
        tab_id: &str,
        url_str: &str,
        session_id: &str,
        bounds: ContentBounds,
        insets: Option<PhysicalInsets>,
        overlay: bool,
    ) -> Result<(), String> {
        let main_win = app
            .get_window("main")
            .ok_or_else(|| "Main window not found.".to_owned())?;

        let parsed =
            Url::parse(url_str).map_err(|e| format!("Invalid URL '{}': {}", url_str, e))?;
        let label = format!("site-{}", Uuid::new_v4().simple());

        let tab_id_nav = tab_id.to_owned();
        let mgr_nav = Arc::clone(self);
        let app_nav = app.clone();

        let tab_id_title = tab_id.to_owned();
        let mgr_title = Arc::clone(self);
        let app_title = app.clone();

        let tab_id_pop = tab_id.to_owned();
        let app_pop = app.clone();

        let mut builder = WebviewBuilder::new(&label, WebviewUrl::External(parsed))
            .on_page_load(move |_wv, payload| {
                if payload.event() == PageLoadEvent::Finished {
                    let url = payload.url().to_string();
                    let favicon_url = derive_favicon_url(payload.url());
                    if let Ok(mut guard) = mgr_nav.inner.lock() {
                        if let Some(lv) = guard.live_views.get_mut(&tab_id_nav) {
                            lv.url = url.clone();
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
                if clean.is_empty() {
                    return;
                }
                if let Ok(mut guard) = mgr_title.inner.lock() {
                    if let Some(tab) =
                        guard.app_state.tabs.iter_mut().find(|t| t.id == tab_id_title)
                    {
                        if !tab.custom_title {
                            tab.title = clean.to_owned();
                        }
                    }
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
                let scheme = url.scheme();
                // A popup that asks for a size is a sign-in or payment window. It has to be a
                // real window so it can report back to the page through `window.opener`.
                let is_popup = features.size().is_some();
                if !is_popup && (scheme == "http" || scheme == "https") {
                    let _ = app_pop.emit(
                        "open-url-in-new-tab",
                        OpenUrlInNewTabEvent {
                            source_tab_id: tab_id_pop.clone(),
                            url: url.to_string(),
                        },
                    );
                    NewWindowResponse::Deny
                } else {
                    NewWindowResponse::Allow
                }
            });

        // Tauri's own file-drop handler blocks HTML5 drag-and-drop inside pages on Windows.
        builder = builder.disable_drag_drop_handler();

        #[cfg(not(target_os = "macos"))]
        {
            let session_dir = self.app_data_dir.join("sessions").join(sanitize_id(session_id));
            let _ = std::fs::create_dir_all(&session_dir);
            builder = builder.data_directory(session_dir);
        }

        #[cfg(target_os = "macos")]
        {
            let uuid = Uuid::parse_str(session_id)
                .unwrap_or_else(|_| Uuid::new_v5(&Uuid::NAMESPACE_OID, session_id.as_bytes()));
            builder = builder.profile_identifier(*uuid.as_bytes());
        }

        let resolved = main_win.inner_size().ok().and_then(|inner| {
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
        let webview = main_win
            .add_child(builder, pos, size)
            .map_err(|e| format!("Failed to create browser view: {}", e))?;

        #[cfg(windows)]
        {
            let blocker = Arc::clone(&self.ad_blocker);
            let initial_url = url_str.to_owned();
            let _ = webview.with_webview(move |platform| {
                adblock_windows::attach(&platform, blocker, initial_url)
            });
        }
        #[cfg(target_os = "macos")]
        {
            let _ = webview.with_webview(|platform| adblock_macos::attach(&platform));
        }

        if !should_show {
            let _ = webview.hide();
        } else {
            let _ = webview.show();
        }

        let theme = {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let mut theme = ThemePreference::System;
            if let Some(tab) = guard.app_state.tabs.iter_mut().find(|t| t.id == tab_id) {
                tab.url = url_str.to_owned();
                tab.hibernated = false;
                theme = tab.theme;
            }
            guard.live_views.insert(
                tab_id.to_owned(),
                LiveTabView {
                    session_id: session_id.to_owned(),
                    url: url_str.to_owned(),
                    webview: webview.clone(),
                    last_active_at: Instant::now(),
                    theme,
                },
            );
            theme
        };
        if theme != ThemePreference::System {
            tab_theme::apply(&webview, theme);
        }
        Ok(())
    }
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
