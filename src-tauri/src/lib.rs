mod adblock;
#[cfg(target_os = "macos")]
mod adblock_macos;
#[cfg(windows)]
mod adblock_windows;
#[cfg(windows)]
mod devtools_windows;
mod downloads;
#[cfg(windows)]
mod downloads_windows;
#[cfg(windows)]
mod force_download_windows;
mod memory;
mod state;
mod tab_theme;
mod types;
mod vault;
mod webview_manager;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, RunEvent, State, Theme, Webview, Window, WindowEvent};

use crate::state::{
    delete_note_file, import_custom_icon, read_custom_icon_data_url, read_note_file,
    resolve_app_data_dir, write_note_file,
};
use crate::types::{AppStatePayload, ContentBounds, MemoryUsage};
use crate::vault::VaultManager;
use crate::webview_manager::{is_popout_window, BrowserManager};

struct RuntimeState {
    browser: Arc<BrowserManager>,
    is_quitting: Arc<AtomicBool>,
}

#[tauri::command]
fn get_platform() -> &'static str {
    if cfg!(target_os = "windows") {
        "win32"
    } else if cfg!(target_os = "macos") {
        "darwin"
    } else {
        "linux"
    }
}

#[tauri::command]
fn load_app_state(state: State<'_, RuntimeState>) -> AppStatePayload {
    state.browser.get_state()
}

#[tauri::command]
async fn save_app_state(
    state: State<'_, RuntimeState>,
    payload: AppStatePayload,
) -> Result<(), String> {
    state.browser.save_state(payload)
}

#[tauri::command]
async fn sync_viewport(
    state: State<'_, RuntimeState>,
    bounds: ContentBounds,
) -> Result<(), String> {
    state.browser.sync_viewport(bounds);
    Ok(())
}

#[tauri::command]
async fn set_overlay_active(state: State<'_, RuntimeState>, active: bool) -> Result<(), String> {
    state.browser.set_overlay_active(active);
    Ok(())
}

#[tauri::command]
async fn activate_web_tab(
    app: AppHandle,
    state: State<'_, RuntimeState>,
    tab_id: String,
    url: String,
    session_id: String,
) -> Result<(), String> {
    state
        .browser
        .activate_web_tab(&app, &tab_id, &url, &session_id)
}

#[tauri::command]
async fn navigate_tab(
    app: AppHandle,
    state: State<'_, RuntimeState>,
    tab_id: String,
    url: String,
    session_id: String,
) -> Result<String, String> {
    state.browser.navigate_tab(&app, &tab_id, &url, &session_id)
}

#[tauri::command]
async fn deactivate_web_views(state: State<'_, RuntimeState>) -> Result<(), String> {
    state.browser.deactivate_web_views();
    Ok(())
}

#[tauri::command]
async fn tab_go_back(state: State<'_, RuntimeState>, tab_id: String) -> Result<(), String> {
    state.browser.tab_go_back(&tab_id);
    Ok(())
}

#[tauri::command]
async fn tab_go_forward(state: State<'_, RuntimeState>, tab_id: String) -> Result<(), String> {
    state.browser.tab_go_forward(&tab_id);
    Ok(())
}

#[tauri::command]
async fn tab_reload(state: State<'_, RuntimeState>, tab_id: String) -> Result<(), String> {
    state.browser.tab_reload(&tab_id);
    Ok(())
}

#[tauri::command]
async fn tab_set_zoom(
    state: State<'_, RuntimeState>,
    tab_id: String,
    factor: f64,
) -> Result<(), String> {
    state.browser.tab_set_zoom(&tab_id, factor)
}

#[tauri::command]
async fn pop_out_tab(
    app: AppHandle,
    state: State<'_, RuntimeState>,
    tab_id: String,
    url: String,
    session_id: String,
) -> Result<(), String> {
    state.browser.pop_out_tab(&app, &tab_id, &url, &session_id)
}

#[tauri::command]
async fn dock_tab(state: State<'_, RuntimeState>, tab_id: String) -> Result<(), String> {
    state.browser.dock_tab(&tab_id);
    Ok(())
}

#[tauri::command]
async fn focus_popout(state: State<'_, RuntimeState>, tab_id: String) -> Result<(), String> {
    state.browser.focus_popout(&tab_id);
    Ok(())
}

#[tauri::command]
async fn hibernate_tab(state: State<'_, RuntimeState>, tab_id: String) -> Result<(), String> {
    state.browser.hibernate_tab(&tab_id);
    Ok(())
}

#[tauri::command]
async fn hibernate_all_inactive(state: State<'_, RuntimeState>) -> Result<Vec<String>, String> {
    Ok(state.browser.hibernate_all_inactive())
}

#[tauri::command]
async fn get_memory_usage(state: State<'_, RuntimeState>) -> Result<Option<MemoryUsage>, String> {
    Ok(state.browser.memory_usage())
}

#[tauri::command]
fn read_note(state: State<'_, RuntimeState>, tab_id: String) -> Result<String, String> {
    read_note_file(state.browser.data_dir(), &tab_id)
}

#[tauri::command]
fn write_note(
    state: State<'_, RuntimeState>,
    tab_id: String,
    content: String,
) -> Result<(), String> {
    write_note_file(state.browser.data_dir(), &tab_id, &content)
}

#[tauri::command]
fn delete_note(state: State<'_, RuntimeState>, tab_id: String) {
    delete_note_file(state.browser.data_dir(), &tab_id);
}

#[tauri::command]
async fn pick_and_import_icon(
    window: Window,
    state: State<'_, RuntimeState>,
) -> Result<Option<String>, String> {
    let (sender, mut receiver) = tauri::async_runtime::channel(1);
    let parent = window.clone();
    // macOS requires the dialog to be created on the main thread.
    window
        .run_on_main_thread(move || {
            let dialog = rfd::AsyncFileDialog::new()
                .set_title("Choose Custom Icon Image")
                .add_filter("Images", &["png", "jpg", "jpeg", "webp", "svg", "ico"])
                .set_parent(&parent)
                .pick_file();
            tauri::async_runtime::spawn(async move {
                let _ = sender.send(dialog.await).await;
            });
        })
        .map_err(|e| format!("Failed to open file dialog: {}", e))?;

    match receiver.recv().await.flatten() {
        Some(file) => import_custom_icon(state.browser.data_dir(), file.path()).map(Some),
        None => Ok(None),
    }
}

#[tauri::command]
async fn pick_download_folder(window: Window) -> Result<Option<String>, String> {
    let (sender, mut receiver) = tauri::async_runtime::channel(1);
    let parent = window.clone();
    // macOS requires the dialog to be created on the main thread.
    window
        .run_on_main_thread(move || {
            let dialog = rfd::AsyncFileDialog::new()
                .set_title("Choose Download Folder")
                .set_parent(&parent)
                .pick_folder();
            tauri::async_runtime::spawn(async move {
                let _ = sender.send(dialog.await).await;
            });
        })
        .map_err(|e| format!("Failed to open folder dialog: {}", e))?;

    Ok(receiver
        .recv()
        .await
        .flatten()
        .map(|dir| dir.path().to_string_lossy().into_owned()))
}

#[tauri::command]
fn reveal_download(state: State<'_, RuntimeState>, path: String) -> Result<(), String> {
    let path = std::path::PathBuf::from(path);
    if !state.browser.is_known_download(&path) {
        return Err("That file was not downloaded by SiteSangam.".to_owned());
    }
    downloads::reveal(&path)
}

#[tauri::command]
fn open_download(state: State<'_, RuntimeState>, path: String) -> Result<(), String> {
    let path = std::path::PathBuf::from(path);
    if !state.browser.is_known_download(&path) {
        return Err("That file was not downloaded by SiteSangam.".to_owned());
    }
    downloads::open(&path)
}

#[tauri::command]
async fn cancel_download(app: AppHandle, id: String) -> Result<(), String> {
    #[cfg(windows)]
    {
        let (sender, mut receiver) = tauri::async_runtime::channel(1);
        app.run_on_main_thread(move || {
            let ok = downloads_windows::cancel_on_main_thread(&id);
            let _ = sender.try_send(ok);
        })
        .map_err(|e| format!("Failed to cancel download: {}", e))?;
        let _ = receiver.recv().await;
    }
    #[cfg(not(windows))]
    {
        let _ = (app, id);
    }
    Ok(())
}

#[tauri::command]
fn read_custom_icon(state: State<'_, RuntimeState>, file_name: String) -> Result<String, String> {
    read_custom_icon_data_url(state.browser.data_dir(), &file_name)
}

#[tauri::command]
fn set_theme_source(window: Window, source: String) -> Result<(), String> {
    let theme = match source.as_str() {
        "light" => Some(Theme::Light),
        "dark" => Some(Theme::Dark),
        _ => None,
    };
    window
        .set_theme(theme)
        .map_err(|e| format!("Failed to set theme: {}", e))
}

#[tauri::command]
fn set_shell_zoom(
    webview: Webview,
    state: State<'_, RuntimeState>,
    factor: f64,
) -> Result<(), String> {
    let clamped = factor.clamp(0.5, 2.5);
    webview
        .set_zoom(clamped)
        .map_err(|e| format!("Failed to set zoom factor: {}", e))?;
    state.browser.set_shell_zoom(clamped);
    Ok(())
}

#[tauri::command]
async fn vault_fill_login(
    runtime: State<'_, RuntimeState>,
    vault: State<'_, VaultManager>,
    entry_id: String,
) -> Result<(), String> {
    let (username, password) = vault.get_entry_credentials(&entry_id)?;
    runtime
        .browser
        .fill_credentials_in_active_tab(&username, &password)
}

fn show_main_window(app: &AppHandle) {
    // Not `get_webview_window`: it returns None once site child WebViews are attached.
    if let Some(win) = app.get_window("main") {
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_always_on_top(true);
        let _ = win.set_always_on_top(false);
        let _ = win.set_focus();
    }
    if let Some(st) = app.try_state::<RuntimeState>() {
        st.browser.set_window_visible(true);
    }
    let _ = app.emit("window-restored", ());
}

fn setup_tray(app: &AppHandle) -> Result<(), String> {
    let show_item = MenuItem::with_id(app, "tray-show", "Open SiteSangam", true, None::<&str>)
        .map_err(|e| e.to_string())?;
    let hibernate_item = MenuItem::with_id(
        app,
        "tray-hibernate",
        "Hibernate Inactive Tabs",
        true,
        None::<&str>,
    )
    .map_err(|e| e.to_string())?;
    let lock_vault_item = MenuItem::with_id(app, "tray-lock", "Lock Vault", true, None::<&str>)
        .map_err(|e| e.to_string())?;
    let sep = PredefinedMenuItem::separator(app).map_err(|e| e.to_string())?;
    let quit_item = MenuItem::with_id(app, "tray-quit", "Quit SiteSangam", true, None::<&str>)
        .map_err(|e| e.to_string())?;

    let menu = Menu::with_items(
        app,
        &[&show_item, &hibernate_item, &lock_vault_item, &sep, &quit_item],
    )
    .map_err(|e| e.to_string())?;

    let mut builder = TrayIconBuilder::with_id("main-tray")
        .menu(&menu)
        .tooltip("SiteSangam")
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "tray-show" => show_main_window(app),
            "tray-hibernate" => {
                if let Some(st) = app.try_state::<RuntimeState>() {
                    st.browser.hibernate_all_inactive();
                }
            }
            "tray-lock" => {
                if let Some(vm) = app.try_state::<VaultManager>() {
                    vm.lock_with_reason(app, "user");
                }
            }
            "tray-quit" => {
                if let Some(st) = app.try_state::<RuntimeState>() {
                    st.is_quitting.store(true, Ordering::SeqCst);
                    st.browser.shutdown();
                }
                if let Some(vm) = app.try_state::<VaultManager>() {
                    vm.lock_with_reason(app, "system");
                }
                app.exit(0);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| match event {
            TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            }
            | TrayIconEvent::DoubleClick {
                button: MouseButton::Left,
                ..
            } => {
                show_main_window(tray.app_handle());
            }
            _ => {}
        });

    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }

    builder.build(app).map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let vault_manager = VaultManager::new();
    let is_quitting = Arc::new(AtomicBool::new(false));
    let is_quitting_setup = Arc::clone(&is_quitting);

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_main_window(app);
        }))
        .manage(vault_manager)
        .setup(move |app| {
            let handle = app.handle().clone();
            let app_data_dir = resolve_app_data_dir(&handle);
            let browser = BrowserManager::new(app_data_dir);
            browser.attach_app_handle(handle.clone());

            app.manage(RuntimeState {
                browser,
                is_quitting: Arc::clone(&is_quitting_setup),
            });

            if let Err(err) = setup_tray(&handle) {
                eprintln!("Warning: tray icon initialization failed: {}", err);
            }
            Ok(())
        })
        .on_window_event(|window, event| match event {
            WindowEvent::CloseRequested { api, .. } if is_popout_window(window.label()) => {
                api.prevent_close();
                let app = window.app_handle().clone();
                let label = window.label().to_owned();
                // Moving the page waits on the event loop, so it cannot run inside this handler.
                tauri::async_runtime::spawn_blocking(move || {
                    if let Some(st) = app.try_state::<RuntimeState>() {
                        st.browser.dock_window(&label);
                    }
                });
            }
            WindowEvent::Resized(size) if is_popout_window(window.label()) => {
                if let Some(st) = window.app_handle().try_state::<RuntimeState>() {
                    st.browser.on_popout_resized(window.label(), *size);
                }
            }
            WindowEvent::CloseRequested { api, .. } => {
                if window.label() == "main" {
                    let app = window.app_handle();
                    if let Some(st) = app.try_state::<RuntimeState>() {
                        if !st.is_quitting.load(Ordering::SeqCst) && st.browser.is_close_to_tray() {
                            api.prevent_close();
                            st.browser.set_window_visible(false);
                            let _ = window.hide();
                            return;
                        }
                        st.browser.shutdown();
                    }
                    // Popped-out tabs must not keep the app running without its main window.
                    for other in app.windows().values() {
                        if is_popout_window(other.label()) {
                            let _ = other.destroy();
                        }
                    }
                }
            }
            WindowEvent::Resized(size) => {
                if window.label() == "main" {
                    let app = window.app_handle();
                    let minimized = window.is_minimized().unwrap_or(false);
                    if let Some(st) = app.try_state::<RuntimeState>() {
                        st.browser
                            .on_window_resized(size.width, size.height, minimized);
                    }
                    if minimized {
                        if let Some(vm) = app.try_state::<VaultManager>() {
                            vm.lock_with_reason(app, "minimized");
                        }
                    }
                }
            }
            WindowEvent::ScaleFactorChanged { .. } => {
                if window.label() == "main" {
                    let app = window.app_handle();
                    if let Some(st) = app.try_state::<RuntimeState>() {
                        st.browser.invalidate_physical_insets();
                    }
                    let _ = app.emit("window-restored", ());
                }
            }
            _ => {}
        })
        .invoke_handler(tauri::generate_handler![
            get_platform,
            load_app_state,
            save_app_state,
            sync_viewport,
            set_overlay_active,
            activate_web_tab,
            navigate_tab,
            deactivate_web_views,
            tab_go_back,
            tab_go_forward,
            tab_reload,
            tab_set_zoom,
            pop_out_tab,
            dock_tab,
            focus_popout,
            hibernate_tab,
            hibernate_all_inactive,
            get_memory_usage,
            read_note,
            write_note,
            delete_note,
            pick_and_import_icon,
            pick_download_folder,
            reveal_download,
            open_download,
            cancel_download,
            read_custom_icon,
            set_theme_source,
            set_shell_zoom,
            vault_fill_login,
            vault::vault_status,
            vault::vault_create,
            vault::vault_unlock,
            vault::vault_lock,
            vault::vault_list,
            vault::vault_add,
            vault::vault_update,
            vault::vault_remove,
            vault::vault_change_master,
            vault::vault_copy_secret,
            vault::vault_touch,
        ])
        .build(tauri::generate_context!())
        .expect("error while building SiteSangam Tauri application");

    app.run(|app_handle, event| {
        if let RunEvent::Exit = event {
            if let Some(vm) = app_handle.try_state::<VaultManager>() {
                vm.lock_with_reason(app_handle, "system");
            }
            if let Some(st) = app_handle.try_state::<RuntimeState>() {
                st.browser.shutdown();
            }
        }
    });
}
