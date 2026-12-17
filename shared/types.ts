export type ThemePreference = 'system' | 'light' | 'dark';
export type TabKind = 'web' | 'note';

export interface IconSpec {
  kind: 'favicon' | 'lucide' | 'emoji' | 'image';
  value: string;
  color?: string;
}

export interface SessionProfile {
  id: string;
  name: string;
  color: string;
}

export interface Workspace {
  id: string;
  name: string;
  defaultSessionId: string;
  icon: IconSpec;
  activeTabId: string | null;
  /** Light or dark for this workspace. `system` follows the app setting. */
  theme?: ThemePreference;
  /** Whether the location bar is shown below the tab row for this workspace. */
  showLocationBar?: boolean;
}

export interface TabItem {
  id: string;
  workspaceId: string;
  kind: TabKind;
  url: string;
  title: string;
  pinned: boolean;
  /** The page a pinned tab goes back to. `url` is wherever it has been navigated since. */
  pinnedUrl?: string | null;
  sessionIdOverride: string | null;
  icon: IconSpec | null;
  keepAwake: boolean;
  customTitle?: boolean;
  hibernated: boolean;
  faviconUrl?: string | null;
  /** Light or dark preference reported to the website in this tab. */
  theme?: ThemePreference;
}

export interface ClosedNote {
  id: string;
  title: string;
  workspaceId: string;
  workspaceName: string;
  icon: IconSpec | null;
  closedAtMs: number;
  preview: string;
}

export interface AppSettings {
  theme: ThemePreference;
  hibernateMinutes: number;
  closeToTray: boolean;
  blockAds: boolean;
  /** Host names where ads are not blocked. */
  adAllowedSites: string[];
  /** Folder for downloaded files. Empty means the system Downloads folder. */
  downloadDir: string;
}

export interface AppStatePayload {
  activeWorkspaceId: string;
  workspaces: Workspace[];
  sessions: SessionProfile[];
  tabs: TabItem[];
  settings: AppSettings;
  closedNotes?: ClosedNote[];
}

export interface SessionMemory {
  sessionId: string;
  bytes: number;
  processCount: number;
  awakeTabs: number;
}

export interface MemoryUsage {
  totalBytes: number;
  appBytes: number;
  processCount: number;
  sessions: SessionMemory[];
}

export interface ContentBounds {
  x: number;
  y: number;
  width: number;
  height: number;
  viewportWidth: number;
  viewportHeight: number;
  devicePixelRatio: number;
}

export interface TabNavigatedEvent {
  tabId: string;
  url: string;
  faviconUrl?: string | null;
}

export interface TabTitleChangedEvent {
  tabId: string;
  title: string;
}

/** What a tab's own window needs to draw its title bar. */
export interface PopoutWindowInfo {
  tabId: string;
  title: string;
  appTheme: ThemePreference;
  workspaceTheme: ThemePreference;
}

/** Sent when a download starts (no `success`) and again when it ends. */
export interface DownloadNotice {
  /** Unique download ID. Pairs a start with its finish. */
  id: string;
  fileName: string;
  success?: boolean;
  path?: string;
  bytesReceived?: number;
  totalBytes?: number;
  error?: string;
}

export interface DownloadProgressEvent {
  id: string;
  bytesReceived: number;
  totalBytes?: number;
}

export interface CloseDownloadTabEvent {
  tabId: string;
  returnToTabId?: string;
}

export interface OpenUrlInNewTabEvent {
  sourceTabId: string;
  url: string;
}

export interface VaultEntry {
  id: string;
  title: string;
  username: string;
  password: string;
  domains: string[];
  notes: string;
  createdMs: number;
  updatedMs: number;
}

export interface VaultEntryInput {
  title: string;
  username: string;
  password: string;
  domains: string[];
  notes: string;
}

export interface VaultStatus {
  exists: boolean;
  unlocked: boolean;
}

export type VaultResult =
  | { ok: true; entries: VaultEntry[] }
  | { ok: false; error: string };
