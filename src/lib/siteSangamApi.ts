import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { getCurrentWindow } from '@tauri-apps/api/window';

import type {
  AppStatePayload,
  CloseDownloadTabEvent,
  ContentBounds,
  DownloadNotice,
  DownloadProgressEvent,
  MemoryUsage,
  OpenUrlInNewTabEvent,
  PopoutWindowInfo,
  TabNavigatedEvent,
  TabTitleChangedEvent,
  ThemePreference,
  VaultEntryInput,
  VaultResult,
  VaultStatus,
} from '../../shared/types';

const WORKSPACE_WINDOW_PREFIX = 'ws-';
const POPOUT_WINDOW_PREFIX = 'popout-';

/** The workspace this window is dedicated to, or `null` in the main window. */
export const windowWorkspaceId: string | null = (() => {
  const { label } = getCurrentWindow();
  return label.startsWith(WORKSPACE_WINDOW_PREFIX)
    ? label.slice(WORKSPACE_WINDOW_PREFIX.length)
    : null;
})();

/** Whether this window holds one popped-out tab rather than the app's tabs and sidebar. */
export const isPopoutWindow = getCurrentWindow().label.startsWith(POPOUT_WINDOW_PREFIX);

const ZOOM_STORAGE_KEY = 'sitesangam.zoom.v1';
const MIN_ZOOM = 0.5;
const MAX_ZOOM = 2.5;
const ZOOM_STEP = 0.1;

function clampZoom(value: number): number {
  return Math.min(MAX_ZOOM, Math.max(MIN_ZOOM, Math.round(value * 100) / 100));
}

function loadSavedZoom(): number {
  try {
    const raw = window.localStorage.getItem(ZOOM_STORAGE_KEY);
    if (!raw) return 1.0;
    const parsed = Number(raw);
    return Number.isFinite(parsed) ? clampZoom(parsed) : 1.0;
  } catch {
    return 1.0;
  }
}

function safeListen<T>(eventName: string, handler: (payload: T) => void): () => void {
  let cancelled = false;
  let unlisten: UnlistenFn | null = null;
  void listen<T>(eventName, (event) => {
    if (!cancelled) handler(event.payload);
  }).then((fn) => {
    if (cancelled) fn();
    else unlisten = fn;
  });
  return () => {
    cancelled = true;
    if (unlisten) {
      unlisten();
      unlisten = null;
    }
  };
}

let zoomInstalled = false;

export function installShellZoomShortcuts(onZoomChanged?: (zoom: number) => void): void {
  if (zoomInstalled) return;
  zoomInstalled = true;

  let current = loadSavedZoom();
  if (Math.abs(current - 1.0) > 0.001) {
    void invoke('set_shell_zoom', { factor: current }).catch(() => {});
  }

  const apply = (next: number) => {
    current = clampZoom(next);
    try {
      window.localStorage.setItem(ZOOM_STORAGE_KEY, String(current));
    } catch {
      // ignore storage errors
    }
    void invoke('set_shell_zoom', { factor: current }).catch(() => {});
    onZoomChanged?.(current);
  };

  window.addEventListener(
    'keydown',
    (e: KeyboardEvent) => {
      if (!(e.ctrlKey || e.metaKey) || e.altKey) return;
      if (e.key === '=' || e.key === '+' || e.code === 'NumpadAdd') {
        e.preventDefault();
        apply(current + ZOOM_STEP);
      } else if (e.key === '-' || e.key === '_' || e.code === 'NumpadSubtract') {
        e.preventDefault();
        apply(current - ZOOM_STEP);
      } else if (e.key === '0' || e.code === 'Numpad0') {
        e.preventDefault();
        apply(1.0);
      }
    },
    { capture: true }
  );
}

export const siteSangamApi = {
  getPlatform: () => invoke<string>('get_platform'),
  loadAppState: () => invoke<AppStatePayload>('load_app_state'),
  /** Saves what changed between `base` and `payload`, so other windows' changes are kept. */
  saveAppState: (payload: AppStatePayload, base: AppStatePayload) =>
    invoke<void>('save_app_state', { payload, base }),
  syncViewport: (bounds: ContentBounds) => invoke<void>('sync_viewport', { bounds }),
  setOverlayActive: (active: boolean) => invoke<void>('set_overlay_active', { active }),
  activateWebTab: (tabId: string, url: string, sessionId: string) =>
    invoke<void>('activate_web_tab', { tabId, url, sessionId }),
  navigateTab: (tabId: string, url: string, sessionId: string) =>
    invoke<string>('navigate_tab', { tabId, url, sessionId }),
  deactivateWebViews: () => invoke<void>('deactivate_web_views'),
  tabGoBack: (tabId: string) => invoke<void>('tab_go_back', { tabId }),
  tabGoForward: (tabId: string) => invoke<void>('tab_go_forward', { tabId }),
  tabReload: (tabId: string) => invoke<void>('tab_reload', { tabId }),
  tabSetZoom: (tabId: string, factor: number) =>
    invoke<void>('tab_set_zoom', { tabId, factor }),
  popOutTab: (tabId: string, url: string, sessionId: string) =>
    invoke<void>('pop_out_tab', { tabId, url, sessionId }),
  dockTab: (tabId: string) => invoke<void>('dock_tab', { tabId }),
  focusPopout: (tabId: string) => invoke<void>('focus_popout', { tabId }),
  listPopouts: () => invoke<string[]>('list_popouts'),
  popoutWindowInfo: () => invoke<PopoutWindowInfo>('popout_window_info'),
  openWorkspaceWindow: (workspaceId: string) =>
    invoke<void>('open_workspace_window', { workspaceId }),
  closeWorkspaceWindow: (workspaceId: string) =>
    invoke<void>('close_workspace_window', { workspaceId }),
  focusWorkspaceWindow: (workspaceId: string) =>
    invoke<void>('focus_workspace_window', { workspaceId }),
  listWorkspaceWindows: () => invoke<string[]>('list_workspace_windows'),
  /** Returns the name of the shortcut put on the desktop. */
  createWorkspaceShortcut: (workspaceId: string, iconPng: number[]) =>
    invoke<string>('create_workspace_shortcut', { workspaceId, iconPng }),
  minimizeWindow: () => getCurrentWindow().minimize(),
  toggleMaximizeWindow: () => getCurrentWindow().toggleMaximize(),
  closeWindow: () => getCurrentWindow().close(),
  isWindowMaximized: () => getCurrentWindow().isMaximized(),
  setWindowIcon: (rgba: number[], size: number) =>
    invoke<void>('set_window_icon', { rgba, size }),
  hibernateTab: (tabId: string) => invoke<void>('hibernate_tab', { tabId }),
  hibernateAllInactive: () => invoke<string[]>('hibernate_all_inactive'),

  getMemoryUsage: () => invoke<MemoryUsage | null>('get_memory_usage'),

  readNote: (tabId: string) => invoke<string>('read_note', { tabId }),
  writeNote: (tabId: string, content: string) => invoke<void>('write_note', { tabId, content }),
  deleteNote: (tabId: string) => invoke<void>('delete_note', { tabId }),

  pickAndImportIcon: () => invoke<string | null>('pick_and_import_icon'),
  pickDownloadFolder: () => invoke<string | null>('pick_download_folder'),
  revealDownload: (path: string) => invoke<void>('reveal_download', { path }),
  openDownload: (path: string) => invoke<void>('open_download', { path }),
  cancelDownload: (id: string) => invoke<void>('cancel_download', { id }),
  readCustomIcon: (fileName: string) => invoke<string>('read_custom_icon', { fileName }),
  setThemeSource: (source: ThemePreference, workspaceTheme: ThemePreference) =>
    invoke<void>('set_theme_source', { source, workspaceTheme }),

  onTabNavigated: (cb: (ev: TabNavigatedEvent) => void) =>
    safeListen<TabNavigatedEvent>('tab-navigated', cb),
  onTabTitleChanged: (cb: (ev: TabTitleChangedEvent) => void) =>
    safeListen<TabTitleChangedEvent>('tab-title-changed', cb),
  onTabsHibernated: (cb: (tabIds: string[]) => void) =>
    safeListen<string[]>('tabs-hibernated', cb),
  onOpenUrlInNewTab: (cb: (ev: OpenUrlInNewTabEvent) => void) =>
    safeListen<OpenUrlInNewTabEvent>('open-url-in-new-tab', cb),
  onDownloadStarted: (cb: (ev: DownloadNotice) => void) =>
    safeListen<DownloadNotice>('download-started', cb),
  onDownloadProgress: (cb: (ev: DownloadProgressEvent) => void) =>
    safeListen<DownloadProgressEvent>('download-progress', cb),
  onDownloadFinished: (cb: (ev: DownloadNotice) => void) =>
    safeListen<DownloadNotice>('download-finished', cb),
  onCloseDownloadOnlyTab: (cb: (ev: CloseDownloadTabEvent) => void) =>
    safeListen<CloseDownloadTabEvent>('close-download-only-tab', cb),
  onPopoutsChanged: (cb: (tabIds: string[]) => void) =>
    safeListen<string[]>('popouts-changed', cb),
  onWorkspaceWindowsChanged: (cb: (workspaceIds: string[]) => void) =>
    safeListen<string[]>('workspace-windows-changed', cb),
  /** Sent after any window saves, while more than one window is open. */
  onStateChanged: (cb: (state: AppStatePayload) => void) =>
    safeListen<AppStatePayload>('state-changed', cb),
  /** The tray or a desktop shortcut asked the main window to show a workspace. */
  onShowWorkspace: (cb: (workspaceId: string) => void) =>
    safeListen<string>('show-workspace', cb),
  onWindowRestored: (cb: () => void) => safeListen<void>('window-restored', () => cb()),

  vault: {
    status: () => invoke<VaultStatus>('vault_status'),
    create: (masterPassword: string) => invoke<VaultResult>('vault_create', { masterPassword }),
    unlock: (masterPassword: string) => invoke<VaultResult>('vault_unlock', { masterPassword }),
    lock: () => invoke<void>('vault_lock'),
    list: () => invoke<VaultResult>('vault_list'),
    add: (entry: VaultEntryInput) => invoke<VaultResult>('vault_add', { entry }),
    update: (id: string, entry: VaultEntryInput) =>
      invoke<VaultResult>('vault_update', { id, entry }),
    remove: (id: string) => invoke<VaultResult>('vault_remove', { id }),
    changeMaster: (current: string, next: string) =>
      invoke<VaultResult>('vault_change_master', { current, next }),
    copySecret: (text: string) => invoke<void>('vault_copy_secret', { text }),
    fillLogin: (entryId: string) => invoke<void>('vault_fill_login', { entryId }),
    onLocked: (cb: (reason: string) => void) => safeListen<string>('vault-locked', cb),
    onUnlocked: (cb: () => void) => safeListen<void>('vault-unlocked', () => cb()),
  },
};
