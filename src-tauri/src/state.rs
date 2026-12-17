use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine as _;
use tauri::{AppHandle, Manager};
use uuid::Uuid;

use crate::types::{
    AppSettings, AppStatePayload, IconSpec, SessionProfile, TabItem, TabKind, Workspace,
};

const STATE_FILE_NAME: &str = "sitesangam-state.json";

pub fn resolve_app_data_dir(app: &AppHandle) -> PathBuf {
    if let Some(dir) = std::env::var_os("SITESANGAM_DATA_DIR").filter(|d| !d.is_empty()) {
        return PathBuf::from(dir);
    }
    app.path().app_data_dir().unwrap_or_else(|_| {
        dirs::data_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("com.venkatsalem.sitesangam")
    })
}

pub fn write_file_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)
        .map_err(|e| format!("Failed to create directory {}: {}", parent.display(), e))?;

    let tmp_name = format!(
        ".{}.tmp.{}",
        path.file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("state"),
        Uuid::new_v4()
    );
    let tmp_path = parent.join(tmp_name);

    {
        let mut f = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp_path)
            .map_err(|e| format!("Failed to create temp file {}: {}", tmp_path.display(), e))?;
        if let Err(e) = f.write_all(bytes).and_then(|_| f.sync_all()) {
            let _ = fs::remove_file(&tmp_path);
            return Err(format!("Failed to write {}: {}", tmp_path.display(), e));
        }
    }

    if let Err(e) = fs::rename(&tmp_path, path) {
        let fallback = fs::write(path, bytes)
            .map_err(|e2| format!("Failed to save {}: {} ({})", path.display(), e, e2));
        let _ = fs::remove_file(&tmp_path);
        return fallback;
    }
    Ok(())
}

pub fn default_app_state() -> AppStatePayload {
    let personal_session_id = Uuid::new_v4().to_string();
    let work_session_id = Uuid::new_v4().to_string();
    let ws_id = Uuid::new_v4().to_string();
    let tab_id = Uuid::new_v4().to_string();

    AppStatePayload {
        active_workspace_id: ws_id.clone(),
        sessions: vec![
            SessionProfile {
                id: personal_session_id.clone(),
                name: "Personal".to_owned(),
                color: "#38bdf8".to_owned(),
            },
            SessionProfile {
                id: work_session_id,
                name: "Work".to_owned(),
                color: "#818cf8".to_owned(),
            },
        ],
        workspaces: vec![Workspace {
            id: ws_id.clone(),
            name: "Personal".to_owned(),
            default_session_id: personal_session_id,
            icon: IconSpec {
                kind: "lucide".to_owned(),
                value: "Layers".to_owned(),
                color: None,
            },
            active_tab_id: Some(tab_id.clone()),
            theme: Default::default(),
            show_location_bar: false,
        }],
        tabs: vec![TabItem {
            id: tab_id,
            workspace_id: ws_id,
            kind: TabKind::Web,
            url: String::new(),
            title: "New Tab".to_owned(),
            pinned: false,
            pinned_url: None,
            session_id_override: None,
            icon: None,
            keep_awake: false,
            custom_title: false,
            hibernated: false,
            favicon_url: None,
            theme: Default::default(),
        }],
        settings: AppSettings::default(),
        closed_notes: Vec::new(),
    }
}

/// Pinned tabs start on the page they were pinned at, wherever they were left.
fn restore_pinned_tabs(tabs: &mut [TabItem]) {
    for tab in tabs.iter_mut() {
        if !tab.pinned || tab.kind != TabKind::Web {
            continue;
        }
        match &tab.pinned_url {
            Some(home) => tab.url = home.clone(),
            // Pinned before the page was remembered: keep the one it is on now.
            None if !tab.url.trim().is_empty() => tab.pinned_url = Some(tab.url.clone()),
            None => {}
        }
    }
}

/// `start_workspace` is the workspace to show first, if the app was started for one.
pub fn load_persisted_state(app_data_dir: &Path, start_workspace: Option<&str>) -> AppStatePayload {
    let path = app_data_dir.join(STATE_FILE_NAME);
    if !path.is_file() {
        let initial = default_app_state();
        let _ = save_persisted_state(app_data_dir, &initial);
        return initial;
    }

    let Ok(raw) = fs::read_to_string(&path) else {
        return default_app_state();
    };
    let Ok(mut state) = serde_json::from_str::<AppStatePayload>(&raw) else {
        return default_app_state();
    };

    if state.workspaces.is_empty() || state.sessions.is_empty() {
        return default_app_state();
    }

    if let Some(id) = start_workspace {
        if state.workspaces.iter().any(|w| w.id == id) {
            state.active_workspace_id = id.to_owned();
        }
    }
    restore_pinned_tabs(&mut state.tabs);

    // On cold launch, keep the initially active tab awake and mark background web tabs
    // hibernated so they wake lazily on selection, avoiding a startup hibernation flash.
    let active_tab_id = state
        .workspaces
        .iter()
        .find(|w| w.id == state.active_workspace_id)
        .and_then(|w| w.active_tab_id.clone());

    for tab in &mut state.tabs {
        let is_initial_active = active_tab_id.as_deref() == Some(tab.id.as_str());
        tab.hibernated =
            !is_initial_active && tab.kind == TabKind::Web && !tab.url.trim().is_empty();
    }
    state
}

pub fn save_persisted_state(app_data_dir: &Path, state: &AppStatePayload) -> Result<(), String> {
    let path = app_data_dir.join(STATE_FILE_NAME);
    let json = serde_json::to_vec_pretty(state)
        .map_err(|e| format!("Failed to serialize state: {}", e))?;
    write_file_atomic(&path, &json)
}

fn sanitize_note_id(tab_id: &str) -> String {
    tab_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect()
}

pub fn read_note_file(app_data_dir: &Path, tab_id: &str) -> Result<String, String> {
    let safe_id = sanitize_note_id(tab_id);
    if safe_id.is_empty() {
        return Err("Invalid note id.".to_owned());
    }
    let path = app_data_dir.join("notes").join(format!("{}.md", safe_id));
    if !path.is_file() {
        return Ok(String::new());
    }
    fs::read_to_string(&path).map_err(|e| format!("Failed to read note {}: {}", path.display(), e))
}

pub fn write_note_file(app_data_dir: &Path, tab_id: &str, content: &str) -> Result<(), String> {
    let safe_id = sanitize_note_id(tab_id);
    if safe_id.is_empty() {
        return Err("Invalid note id.".to_owned());
    }
    let path = app_data_dir.join("notes").join(format!("{}.md", safe_id));
    write_file_atomic(&path, content.as_bytes())
}

pub fn delete_note_file(app_data_dir: &Path, tab_id: &str) {
    let safe_id = sanitize_note_id(tab_id);
    if safe_id.is_empty() {
        return;
    }
    let path = app_data_dir.join("notes").join(format!("{}.md", safe_id));
    let _ = fs::remove_file(path);
}

pub fn import_custom_icon(app_data_dir: &Path, source_path: &Path) -> Result<String, String> {
    let ext = source_path
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_lowercase())
        .filter(|s| matches!(s.as_str(), "png" | "jpg" | "jpeg" | "webp" | "svg" | "ico"))
        .ok_or_else(|| "Unsupported image format (use png, jpg, webp, svg, or ico).".to_owned())?;

    let bytes =
        fs::read(source_path).map_err(|e| format!("Failed to read icon {}: {}", source_path.display(), e))?;
    if bytes.len() > 2 * 1024 * 1024 {
        return Err("Icon file must be under 2 MB.".to_owned());
    }

    let icons_dir = app_data_dir.join("icons");
    fs::create_dir_all(&icons_dir)
        .map_err(|e| format!("Failed to create icons directory: {}", e))?;

    let file_name = format!("{}.{}", Uuid::new_v4(), ext);
    let dest = icons_dir.join(&file_name);
    fs::write(&dest, &bytes)
        .map_err(|e| format!("Failed to save custom icon: {}", e))?;
    Ok(file_name)
}

pub fn read_custom_icon_data_url(app_data_dir: &Path, file_name: &str) -> Result<String, String> {
    let base = Path::new(file_name)
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| "Invalid icon filename.".to_owned())?;
    let path = app_data_dir.join("icons").join(base);
    let bytes = fs::read(&path).map_err(|_| "Icon file not found.".to_owned())?;
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_lowercase())
        .unwrap_or_default();
    let mime = match ext.as_str() {
        "svg" => "image/svg+xml",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        _ => "image/png",
    };
    Ok(format!("data:{};base64,{}", mime, BASE64.encode(bytes)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab(pinned: bool, url: &str, pinned_url: Option<&str>) -> TabItem {
        let mut tab = default_app_state().tabs.remove(0);
        tab.pinned = pinned;
        tab.url = url.to_owned();
        tab.pinned_url = pinned_url.map(str::to_owned);
        tab
    }

    #[test]
    fn pinned_tabs_return_to_their_page() {
        let mut tabs = vec![
            tab(true, "https://a.test/elsewhere", Some("https://a.test/")),
            tab(true, "https://b.test/", None),
            tab(false, "https://c.test/page", None),
        ];
        restore_pinned_tabs(&mut tabs);
        assert_eq!(tabs[0].url, "https://a.test/");
        assert_eq!(tabs[1].pinned_url.as_deref(), Some("https://b.test/"));
        assert_eq!(tabs[2].url, "https://c.test/page");
        assert_eq!(tabs[2].pinned_url, None);
    }

    #[test]
    fn workspace_location_bar_defaults_off_for_existing_state() {
        let mut state = default_app_state();
        assert!(!state.workspaces[0].show_location_bar);

        let mut value = serde_json::to_value(&state).unwrap();
        value["workspaces"][0]
            .as_object_mut()
            .unwrap()
            .remove("showLocationBar");
        state = serde_json::from_value(value).unwrap();
        assert!(!state.workspaces[0].show_location_bar);
    }
}
