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
}

export interface TabItem {
  id: string;
  workspaceId: string;
  kind: TabKind;
  url: string;
  title: string;
  pinned: boolean;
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
  autoLockMinutes: number;
}

export type VaultResult =
  | { ok: true; entries: VaultEntry[] }
  | { ok: false; error: string };
