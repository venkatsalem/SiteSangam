//! Moving a tab into a window of its own, for example to share just that page on a call.
//! The page itself moves, so it keeps its login, scroll position and anything typed.

use std::sync::Arc;
use std::time::Instant;

use tauri::webview::Webview;
use tauri::window::WindowBuilder;
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, Window};
use uuid::Uuid;

use super::{
    apply_webview_bounds, normalize_user_url, reparent, BrowserManager, BrowserRuntimeInner,
};
use crate::state::save_persisted_state;

const LABEL_PREFIX: &str = "popout-";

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

/// Makes the page cover the whole of its own window.
fn fill_window(webview: &Webview, size: PhysicalSize<u32>) {
    if size.width > 0 && size.height > 0 {
        apply_webview_bounds(webview, PhysicalPosition::new(0, 0), size);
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
            .find(|(_, lv)| lv.popout.as_ref().is_some_and(|w| w.label() == window_label))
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
        let (loaded, stale, bounds, insets) = {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let (bounds, insets) = guard
                .stages
                .get(source)
                .map(|s| (s.viewport, s.physical_insets))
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
            (loaded, stale, bounds, insets)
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
        let window = WindowBuilder::new(app, label)
            .title(window_title(&title))
            .inner_size(1200.0, 800.0)
            .theme(source_win.theme().ok())
            .center()
            .build()
            .map_err(|e| format!("Failed to open window: {}", e))?;
        // Start at the size the page already has, so its layout does not jump.
        if let Some((_, size)) = self.resolve_physical_bounds(source, bounds, insets) {
            let _ = window.set_size(size);
        }

        if let Err(err) = reparent(&webview, &window) {
            let _ = window.destroy();
            return Err(format!("Failed to move the tab into a window: {}", err));
        }
        {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            match guard.live_views.get_mut(tab_id) {
                Some(lv) => lv.popout = Some(window.clone()),
                None => {
                    drop(guard);
                    let _ = window.destroy();
                    return Err("The tab was closed.".to_owned());
                }
            }
        }

        if let Ok(size) = window.inner_size() {
            fill_window(&webview, size);
        }
        let _ = webview.show();
        let _ = window.set_focus();
        let _ = webview.set_focus();
        self.emit_popouts(app);
        Ok(())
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

    /// Moves a popped-out page back into the window it belongs to and closes its own.
    /// Does nothing for a tab that is not popped out.
    pub fn dock_tab(&self, tab_id: &str) {
        let Some(app) = self.app_handle.lock().ok().and_then(|g| g.clone()) else {
            return;
        };
        let target: Option<(Webview, Window, String)> = {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            guard.live_views.get_mut(tab_id).and_then(|lv| {
                let window = lv.popout.take()?;
                lv.last_active_at = Instant::now();
                Some((lv.webview.clone(), window, lv.host.clone()))
            })
        };
        let Some((webview, window, host)) = target else {
            return;
        };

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
                let app = self.app_handle.lock().ok().and_then(|g| g.clone());
                if let Some(window) = app.and_then(|a| a.get_window(window_label)) {
                    let _ = window.destroy();
                }
            }
        }
    }

    pub fn on_popout_resized(&self, window_label: &str, size: PhysicalSize<u32>) {
        let webview = {
            let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            guard
                .tab_in_window(window_label)
                .and_then(|id| guard.live_views.get(&id))
                .map(|lv| lv.webview.clone())
        };
        if let Some(webview) = webview {
            fill_window(&webview, size);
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
