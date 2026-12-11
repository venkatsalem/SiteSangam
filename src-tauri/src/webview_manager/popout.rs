//! Moving a tab into a window of its own, for example to share just that page on a call.
//! The page itself moves, so it keeps its login, scroll position and anything typed.

use std::sync::Arc;
use std::time::Instant;

use tauri::webview::Webview;
use tauri::{AppHandle, Emitter, Manager, PhysicalSize, WebviewUrl, WebviewWindowBuilder, Window};
use uuid::Uuid;

use super::{
    apply_webview_bounds, normalize_user_url, reparent, BrowserManager, BrowserRuntimeInner,
    ContentBounds, PhysicalInsets, Stage,
};
use crate::state::save_persisted_state;
use crate::types::PopoutWindowInfo;

const LABEL_PREFIX: &str = "popout-";
/// Mirrors `.title-bar { height: 44px }`. Only used to size and place the page before the
/// window's shell reports the real content area.
const TITLE_BAR_CSS_HEIGHT: f64 = 44.0;

pub fn is_popout_window(label: &str) -> bool {
    label.starts_with(LABEL_PREFIX)
}

/// The title is what screen sharing lists the window as.
pub(super) fn window_title(tab_title: &str) -> String {
    match tab_title.trim() {
        "" => "SiteSangam".to_owned(),
        title => format!("{} — SiteSangam", title),
    }
}

impl BrowserRuntimeInner {
    fn popped_tab_ids(&self) -> Vec<String> {
        self.live_views
            .iter()
            .filter(|(_, lv)| lv.popout.is_some())
            .map(|(id, _)| id.clone())
            .collect()
    }

    fn tab_in_window(&self, window_label: &str) -> Option<String> {
        self.live_views
            .iter()
            .find(|(_, lv)| {
                lv.popout
                    .as_ref()
                    .is_some_and(|w| w.label() == window_label)
            })
            .map(|(id, _)| id.clone())
    }
}

impl BrowserManager {
    pub fn pop_out_tab(
        self: &Arc<Self>,
        app: &AppHandle,
        source: &str,
        tab_id: &str,
        url: &str,
        session_id: &str,
    ) -> Result<(), String> {
        if self.focus_popout(tab_id) {
            return Ok(());
        }

        // A sleeping tab has no page to move yet, so load one first, out of sight.
        let (loaded, stale, bounds, insets, shell_zoom) = {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let (bounds, insets, shell_zoom) = guard
                .stages
                .get(source)
                .map(|s| (s.viewport, s.physical_insets, s.shell_zoom))
                .ok_or_else(|| "Window not found.".to_owned())?;
            let loaded = guard
                .live_views
                .get(tab_id)
                .is_some_and(|lv| lv.session_id == session_id);
            let stale = match loaded {
                true => None,
                false => guard.live_views.remove(tab_id),
            };
            let stale = stale.map(|lv| Self::retire_view(&mut guard, lv));
            (loaded, stale, bounds, insets, shell_zoom)
        };
        if let Some((close, hide)) = stale {
            if let Some(wv) = hide {
                super::quiet_view(&wv);
            }
            if let Some(wv) = close {
                let _ = wv.close();
            }
        }
        if !loaded {
            let url = normalize_user_url(url)?;
            self.create_child_webview(app, source, tab_id, &url, session_id, bounds, insets, true)?;
        }

        let (webview, title) = {
            let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let webview = guard
                .live_views
                .get(tab_id)
                .map(|lv| lv.webview.clone())
                .ok_or_else(|| "Tab is not loaded.".to_owned())?;
            let title = guard
                .app_state
                .tabs
                .iter()
                .find(|t| t.id == tab_id)
                .map(|t| t.title.clone())
                .unwrap_or_default();
            (webview, title)
        };

        let source_win = app
            .get_window(source)
            .ok_or_else(|| "Window not found.".to_owned())?;
        let label = format!("{}{}", LABEL_PREFIX, Uuid::new_v4().simple());

        // The page size it already has, so its layout does not jump.
        let page_size = self.resolve_physical_bounds(source, bounds, insets);
        // The source shell knows the real physical-per-CSS factor, including zoom and text size.
        let scale = source_win.scale_factor().unwrap_or(1.0);
        let factor = if bounds.device_pixel_ratio > 0.0 {
            bounds.device_pixel_ratio
        } else {
            (scale * shell_zoom).max(0.1)
        };
        let title_px = if cfg!(windows) {
            (TITLE_BAR_CSS_HEIGHT * factor).round() as u32
        } else {
            0
        };

        {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let mut stage = Stage::new_popout(tab_id.to_owned());
            stage.shell_zoom = shell_zoom;
            guard.stages.insert(label.clone(), stage);
        }

        // The window draws the same title bar as the main and workspace windows, so the page
        // becomes a child view below it instead of covering the whole window.
        let built = WebviewWindowBuilder::new(app, &label, WebviewUrl::App("index.html".into()))
            .title(window_title(&title))
            .inner_size(1200.0, 800.0)
            .min_inner_size(480.0, 320.0)
            .theme(source_win.theme().ok())
            .center()
            .decorations(!cfg!(windows))
            .disable_drag_drop_handler()
            .build();
        let built = match built {
            Ok(built) => built,
            Err(err) => {
                self.inner
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .stages
                    .remove(&label);
                return Err(format!("Failed to open window: {}", err));
            }
        };
        let window = built.as_ref().window();
        crate::title_bar::enable_resizing(&window);

        if let Some((_, size)) = page_size {
            let _ = window.set_size(PhysicalSize::new(size.width, size.height + title_px));
        }

        // Give the page a sensible place until the shell reports its measured content area.
        if let Ok(inner) = window.inner_size() {
            let css_w = inner.width as f64 / factor;
            let css_h = inner.height as f64 / factor;
            let page_top = if cfg!(windows) {
                TITLE_BAR_CSS_HEIGHT
            } else {
                0.0
            };
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(stage) = guard.stages.get_mut(&label) {
                stage.viewport = ContentBounds {
                    x: 0.0,
                    y: page_top,
                    width: css_w.max(1.0),
                    height: (css_h - page_top).max(1.0),
                    viewport_width: css_w.max(1.0),
                    viewport_height: css_h.max(1.0),
                    device_pixel_ratio: factor,
                };
                stage.physical_insets = Some(PhysicalInsets {
                    left: 0,
                    top: title_px as i32,
                    right_inset: 0,
                    bottom_inset: 0,
                });
            }
        }

        let _ = webview.hide();
        if let Err(err) = reparent(&webview, &window) {
            self.inner
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .stages
                .remove(&label);
            let _ = window.destroy();
            return Err(format!("Failed to move the tab into a window: {}", err));
        }
        {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            match guard.live_views.get_mut(tab_id) {
                Some(lv) => lv.popout = Some(window.clone()),
                None => {
                    guard.stages.remove(&label);
                    drop(guard);
                    let _ = window.destroy();
                    return Err("The tab was closed.".to_owned());
                }
            }
            if let Some(stage) = guard.stages.get_mut(&label) {
                stage.active_web_tab_id = Some(tab_id.to_owned());
            }
        }

        self.show_stage_view(&label);
        let _ = window.set_focus();
        let _ = webview.set_focus();
        self.emit_popouts(app);
        Ok(())
    }

    /// Shows a stage's page with the bounds it currently has.
    fn show_stage_view(&self, window: &str) {
        let target = {
            let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let Some(stage) = guard.stages.get(window) else {
                return;
            };
            if !stage.can_show() {
                return;
            }
            let (bounds, insets) = (stage.viewport, stage.physical_insets);
            guard
                .shown_view(window)
                .map(|lv| (lv.webview.clone(), bounds, insets))
        };
        if let Some((webview, bounds, insets)) = target {
            if let Some((pos, size)) = self.resolve_physical_bounds(window, bounds, insets) {
                apply_webview_bounds(&webview, pos, size);
                let _ = webview.show();
            }
        }
    }

    /// Brings a tab's own window to the front. `false` if the tab has none.
    pub fn focus_popout(&self, tab_id: &str) -> bool {
        let target = {
            let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            guard
                .live_views
                .get(tab_id)
                .and_then(|lv| Some((lv.popout.clone()?, lv.webview.clone())))
        };
        let Some((window, webview)) = target else {
            return false;
        };
        let _ = window.unminimize();
        let _ = window.set_focus();
        let _ = webview.set_focus();
        true
    }

    /// What the window needs to draw its own title bar.
    pub fn popout_window_info(&self, window_label: &str) -> Result<PopoutWindowInfo, String> {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let tab_id = guard
            .tab_in_window(window_label)
            .ok_or_else(|| "This window is not showing a tab.".to_owned())?;
        let tab = guard
            .app_state
            .tabs
            .iter()
            .find(|t| t.id == tab_id)
            .ok_or_else(|| "The tab was closed.".to_owned())?;
        let workspace_theme = guard
            .app_state
            .workspaces
            .iter()
            .find(|w| w.id == tab.workspace_id)
            .map(|w| w.theme)
            .unwrap_or_default();
        Ok(PopoutWindowInfo {
            tab_id,
            title: tab.title.clone(),
            app_theme: guard.app_state.settings.theme,
            workspace_theme,
        })
    }

    /// Moves a popped-out page back into the window it belongs to and closes its own.
    /// Does nothing for a tab that is not popped out.
    pub fn dock_tab(&self, tab_id: &str) {
        let Some(app) = self.app_handle.lock().ok().and_then(|g| g.clone()) else {
            return;
        };
        let target: Option<(Webview, Window, String)> = {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let Some(lv) = guard.live_views.get_mut(tab_id) else {
                return;
            };
            let Some(window) = lv.popout.take() else {
                return;
            };
            lv.last_active_at = Instant::now();
            Some((lv.webview.clone(), window, lv.host.clone()))
        };
        let Some((webview, window, host)) = target else {
            return;
        };
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .stages
            .remove(window.label());

        let _ = webview.hide();
        let moved = app
            .get_window(&host)
            .is_some_and(|home| reparent(&webview, &home).is_ok());
        if !moved {
            // Closing the window takes the page with it, so let the tab sleep instead.
            let snapshot = {
                let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                guard.live_views.remove(tab_id);
                if let Some(tab) = guard.app_state.tabs.iter_mut().find(|t| t.id == tab_id) {
                    tab.hibernated = true;
                }
                guard.app_state.clone()
            };
            let _ = webview.close();
            let _ = save_persisted_state(&self.app_data_dir, &snapshot);
            let _ = app.emit("tabs-hibernated", vec![tab_id.to_owned()]);
        }
        let _ = window.destroy();

        // Show the page again if its tab is the one selected.
        let overlay = {
            let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            guard.stages.get(&host).map(|s| s.overlay_active)
        };
        if let Some(overlay) = overlay {
            self.set_overlay_active(&host, overlay);
        }
        self.emit_popouts(&app);
    }

    /// The user closed a tab's own window: the tab goes back to the main window.
    pub fn dock_window(&self, window_label: &str) {
        let tab_id = {
            let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            guard.tab_in_window(window_label)
        };
        match tab_id {
            Some(id) => self.dock_tab(&id),
            None => {
                self.inner
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .stages
                    .remove(window_label);
                let app = self.app_handle.lock().ok().and_then(|g| g.clone());
                if let Some(window) = app.and_then(|a| a.get_window(window_label)) {
                    let _ = window.destroy();
                }
            }
        }
    }

    /// The tabs currently in windows of their own.
    pub fn popped_tab_ids(&self) -> Vec<String> {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.popped_tab_ids()
    }

    fn emit_popouts(&self, app: &AppHandle) {
        let _ = app.emit("popouts-changed", self.popped_tab_ids());
    }
}
