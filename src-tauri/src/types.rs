use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemePreference {
    System,
    Light,
    Dark,
}

impl Default for ThemePreference {
    fn default() -> Self {
        Self::System
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TabKind {
    Web,
    Note,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct IconSpec {
    pub kind: String,
    pub value: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionProfile {
    pub id: String,
    pub name: String,
    pub color: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Workspace {
    pub id: String,
    pub name: String,
    pub default_session_id: String,
    pub icon: IconSpec,
    pub active_tab_id: Option<String>,
    /// Light or dark for this workspace. `System` follows the app setting.
    #[serde(default)]
    pub theme: ThemePreference,
    /// Whether the location bar is shown below the tab row. Off by default.
    #[serde(default)]
    pub show_location_bar: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TabItem {
    pub id: String,
    pub workspace_id: String,
    pub kind: TabKind,
    pub url: String,
    pub title: String,
    pub pinned: bool,
    /// The page a pinned tab goes back to. `url` is wherever it has been navigated since.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned_url: Option<String>,
    pub session_id_override: Option<String>,
    pub icon: Option<IconSpec>,
    pub keep_awake: bool,
    #[serde(default)]
    pub custom_title: bool,
    #[serde(default)]
    pub hibernated: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub favicon_url: Option<String>,
    /// Light or dark preference reported to the website in this tab.
    #[serde(default)]
    pub theme: ThemePreference,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    #[serde(default)]
    pub theme: ThemePreference,
    #[serde(default = "default_hibernate_minutes")]
    pub hibernate_minutes: u64,
    #[serde(default = "default_close_to_tray")]
    pub close_to_tray: bool,
    #[serde(default = "default_block_ads")]
    pub block_ads: bool,
    /// Host names where ads are not blocked.
    #[serde(default)]
    pub ad_allowed_sites: Vec<String>,
    /// Folder for downloaded files. Empty means the system Downloads folder.
    #[serde(default)]
    pub download_dir: String,
}

fn default_hibernate_minutes() -> u64 {
    2
}

fn default_close_to_tray() -> bool {
    true
}

fn default_block_ads() -> bool {
    true
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            theme: ThemePreference::System,
            hibernate_minutes: 2,
            close_to_tray: true,
            block_ads: true,
            ad_allowed_sites: Vec::new(),
            download_dir: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClosedNote {
    pub id: String,
    pub title: String,
    pub workspace_id: String,
    pub workspace_name: String,
    pub icon: Option<IconSpec>,
    pub closed_at_ms: u64,
    #[serde(default)]
    pub preview: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppStatePayload {
    pub active_workspace_id: String,
    pub workspaces: Vec<Workspace>,
    pub sessions: Vec<SessionProfile>,
    pub tabs: Vec<TabItem>,
    #[serde(default)]
    pub settings: AppSettings,
    #[serde(default)]
    pub closed_notes: Vec<ClosedNote>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionMemory {
    pub session_id: String,
    pub bytes: u64,
    pub process_count: u32,
    pub awake_tabs: u32,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryUsage {
    pub total_bytes: u64,
    pub app_bytes: u64,
    pub process_count: u32,
    pub sessions: Vec<SessionMemory>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContentBounds {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    #[serde(default)]
    pub viewport_width: f64,
    #[serde(default)]
    pub viewport_height: f64,
    #[serde(default)]
    pub device_pixel_ratio: f64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TabNavigatedEvent {
    pub tab_id: String,
    pub url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub favicon_url: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TabTitleChangedEvent {
    pub tab_id: String,
    pub title: String,
}

/// What a tab's own window needs to draw its title bar.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PopoutWindowInfo {
    pub tab_id: String,
    pub title: String,
    pub app_theme: ThemePreference,
    pub workspace_theme: ThemePreference,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadNotice {
    /// Unique download ID. Pairs a start with its finish.
    pub id: String,
    pub file_name: String,
    /// Set when the download has ended.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub success: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bytes_received: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadProgressEvent {
    pub id: String,
    pub bytes_received: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_bytes: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CloseDownloadTabEvent {
    pub tab_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub return_to_tab_id: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenUrlInNewTabEvent {
    pub source_tab_id: String,
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultEntry {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub username: String,
    pub password: String,
    #[serde(default)]
    pub domains: Vec<String>,
    #[serde(default)]
    pub notes: String,
    pub created_ms: u64,
    pub updated_ms: u64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultEntryInput {
    pub title: String,
    #[serde(default)]
    pub username: String,
    pub password: String,
    #[serde(default)]
    pub domains: Vec<String>,
    #[serde(default)]
    pub notes: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultStatus {
    pub exists: bool,
    pub unlocked: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultResult {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub entries: Option<Vec<VaultEntry>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl VaultResult {
    pub fn ok(entries: Vec<VaultEntry>) -> Self {
        Self {
            ok: true,
            entries: Some(entries),
            error: None,
        }
    }

    pub fn err(error: impl Into<String>) -> Self {
        Self {
            ok: false,
            entries: None,
            error: Some(error.into()),
        }
    }
}
