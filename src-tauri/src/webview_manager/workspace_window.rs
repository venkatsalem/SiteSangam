//! Giving a workspace a window of its own, so two workspaces can be used side by side.
//! Pages that are already loaded move across without reloading. A workspace is shown in one
//! window at a time.

use std::time::{Duration, Instant};

use tauri::webview::Webview;
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder};

use super::{reparent, sanitize_id, BrowserManager, Stage, MAIN_WINDOW};
use crate::types::AppStatePayload;

const LABEL_PREFIX: &str = "ws-";
/// Time a closing window gets to send changes it has not saved yet.
pub const CLOSE_GRACE: Duration = Duration::from_millis(300);

pub fn is_workspace_window(label: &str) -> bool {
    label.starts_with(LABEL_PREFIX)
}

fn window_label(workspace_id: &str) -> String {
    format!("{}{}", LABEL_PREFIX, sanitize_id(workspace_id))
}

fn window_title(workspace_name: &str) -> String {
    format!("{} — SiteSangam", workspace_name)
}

impl BrowserManager {
    /// Opens a workspace in its own window, or brings that window to the front.
    pub fn open_workspace_window(&self, app: &AppHandle, workspace_id: &str) -> Result<(), String> {
        if self.focus_workspace_window(app, workspace_id) {
            return Ok(());
        }
        let label = window_label(workspace_id);
        let name = {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let name = guard
                .app_state
                .workspaces
                .iter()
                .find(|w| w.id == workspace_id)
                .map(|w| w.name.clone())
                .ok_or_else(|| "Workspace not found.".to_owned())?;
            // Registered before the window loads, so its first requests are recognised.
            let mut stage = Stage::new(Some(workspace_id.to_owned()));
            if let Some(main) = guard.stages.get(MAIN_WINDOW) {
                stage.shell_zoom = main.shell_zoom;
                stage.viewport = main.viewport;
            }
            guard.stages.insert(label.clone(), stage);
            name
        };

        let theme = app.get_window(MAIN_WINDOW).and_then(|w| w.theme().ok());
        let built = WebviewWindowBuilder::new(app, &label, WebviewUrl::App("index.html".into()))
            .title(window_title(&name))
            .inner_size(1200.0, 800.0)
            .min_inner_size(720.0, 480.0)
            .theme(theme)
            .center()
            // The app draws its own title bar on Windows.
            .decorations(!cfg!(windows))
            .disable_drag_drop_handler()
            .build();
        match built {
            Ok(window) => crate::title_bar::enable_resizing(&window.as_ref().window()),
            Err(err) => {
                let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                guard.stages.remove(&label);
                return Err(format!("Failed to open window: {}", err));
            }
        }

        let tab_ids: Vec<String> = {
            let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            guard
                .app_state
                .tabs
                .iter()
                .filter(|t| t.workspace_id == workspace_id && guard.live_views.contains_key(&t.id))
                .map(|t| t.id.clone())
                .collect()
        };
        self.move_views(app, tab_ids, &label);
        self.emit_workspace_windows(app);
        Ok(())
    }

    /// Brings a workspace's window to the front. `false` if it has none.
    pub fn focus_workspace_window(&self, app: &AppHandle, workspace_id: &str) -> bool {
        let label = window_label(workspace_id);
        let open = {
            let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            guard.stages.contains_key(&label)
        };
        let Some(window) = app.get_window(&label).filter(|_| open) else {
            return false;
        };
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        true
    }

    /// Moves a workspace back to the main window and closes its window.
    /// Does nothing for a workspace that has no window.
    pub fn close_workspace_window(&self, workspace_id: &str) {
        let Some(app) = self.app_handle.lock().ok().and_then(|g| g.clone()) else {
            return;
        };
        let label = window_label(workspace_id);
        let (tab_ids, draining) = {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if guard.stages.remove(&label).is_none() {
                return;
            }
            let tab_ids: Vec<String> = guard
                .live_views
                .iter()
                .filter(|(_, lv)| lv.host == label)
                .map(|(id, _)| id.clone())
                .collect();
            let draining: Vec<Webview> = guard
                .draining_views
                .values_mut()
                .filter(|view| view.host == label)
                .map(|view| {
                    view.host = MAIN_WINDOW.to_owned();
                    view.webview.clone()
                })
                .collect();
            (tab_ids, draining)
        };

        self.move_views(&app, tab_ids, MAIN_WINDOW);
        // Closing the window would cancel the files these are still downloading.
        if let Some(main) = app.get_window(MAIN_WINDOW) {
            for webview in draining {
                let _ = reparent(&webview, &main);
            }
        }
        if let Some(window) = app.get_window(&label) {
            let _ = window.destroy();
        }
        self.emit_workspace_windows(&app);
    }

    /// The user closed a workspace's window.
    pub fn on_workspace_window_closed(&self, label: &str) {
        let workspace_id = {
            let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            guard.stages.get(label).and_then(|s| s.workspace_id.clone())
        };
        match workspace_id {
            Some(id) => self.close_workspace_window(&id),
            None => {
                let app = self.app_handle.lock().ok().and_then(|g| g.clone());
                if let Some(window) = app.and_then(|a| a.get_window(label)) {
                    let _ = window.destroy();
                }
            }
        }
    }

    /// The workspaces currently in windows of their own.
    pub fn workspace_window_ids(&self) -> Vec<String> {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .stages
            .values()
            .filter_map(|s| s.workspace_id.clone())
            .collect()
    }

    /// After a save, tells every window what changed and keeps window titles current.
    pub(super) fn sync_workspace_windows(&self, state: &AppStatePayload) {
        let windows: Vec<(String, String)> = {
            let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            guard
                .stages
                .iter()
                .filter_map(|(label, stage)| {
                    let id = stage.workspace_id.as_ref()?;
                    let workspace = state.workspaces.iter().find(|w| &w.id == id)?;
                    Some((label.clone(), window_title(&workspace.name)))
                })
                .collect()
        };
        // With only the main window, whoever saved is already up to date.
        if windows.is_empty() {
            return;
        }
        let Some(app) = self.app_handle.lock().ok().and_then(|g| g.clone()) else {
            return;
        };
        for (label, title) in windows {
            if let Some(window) = app.get_window(&label) {
                let _ = window.set_title(&title);
            }
        }
        let _ = app.emit("state-changed", state);
    }

    /// Moves the pages of some tabs into another window, hidden until that window selects one.
    fn move_views(&self, app: &AppHandle, tab_ids: Vec<String>, to: &str) {
        let moves: Vec<(String, Webview)> = {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            for (label, stage) in guard.stages.iter_mut() {
                if label != to
                    && stage
                        .active_web_tab_id
                        .as_ref()
                        .is_some_and(|id| tab_ids.contains(id))
                {
                    stage.active_web_tab_id = None;
                }
            }
            tab_ids
                .into_iter()
                .filter_map(|id| {
                    let lv = guard.live_views.get_mut(&id)?;
                    lv.host = to.to_owned();
                    lv.last_active_at = Instant::now();
                    // A popped-out page stays where it is and returns to the new window later.
                    let webview = lv.popout.is_none().then(|| lv.webview.clone())?;
                    Some((id, webview))
                })
                .collect()
        };

        let target = app.get_window(to);
        for (tab_id, webview) in moves {
            let _ = webview.hide();
            let moved = target
                .as_ref()
                .is_some_and(|window| reparent(&webview, window).is_ok());
            if !moved {
                // Left behind, the page could be destroyed with its old window.
                self.hibernate_tab(&tab_id);
                let _ = app.emit("tabs-hibernated", vec![tab_id]);
            }
        }
    }

    fn emit_workspace_windows(&self, app: &AppHandle) {
        let _ = app.emit("workspace-windows-changed", self.workspace_window_ids());
    }
}
