import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  Coffee,
  Lock,
  Moon,
  PictureInPicture2,
  Shield,
  ShieldCheck,
  ShieldOff,
  TextCursorInput,
  X,
  Zap,
} from 'lucide-react';
import type {
  AppSettings,
  AppStatePayload,
  ClosedNote,
  IconSpec,
  SessionProfile,
  TabItem,
  VaultStatus,
  Workspace,
} from '../shared/types';
import { ClosedNotesModal } from './components/ClosedNotesModal';
import { ContextMenu, type ContextMenuItem } from './components/ContextMenu';
import { IconPickerModal } from './components/IconPickerModal';
import { MemoryModal } from './components/MemoryUsage';
import { NewTabView } from './components/NewTabView';
import { NoteView } from './components/NoteView';
import { SessionsModal } from './components/SessionsModal';
import { SettingsModal } from './components/SettingsModal';
import { isAwayFromPinned, TabBar } from './components/TabBar';
import { TitleBar } from './components/TitleBar';
import { DownloadShelf, DownloadsModal, type DownloadItem } from './components/DownloadShelf';
import { VaultModal } from './components/VaultModal';
import { WorkspaceSidebar } from './components/WorkspaceSidebar';
import { installShellZoomShortcuts, siteSangamApi, windowWorkspaceId } from './lib/siteSangamApi';
import { createWorkspaceShortcut, setWorkspaceWindowIcon } from './lib/workspaceIcon';

// Windows draws no title bar for this app; macOS keeps its own.
const isWindows = navigator.userAgent.includes('Windows');
const isMac = navigator.userAgent.includes('Mac');

const THEME_CHOICES = ['system', 'light', 'dark'] as const;

function makeId(): string {
  return crypto.randomUUID();
}

function defaultTitleFromUrl(url: string): string {
  try {
    return new URL(url).hostname || url;
  } catch {
    return url;
  }
}

/** The site name an ad-blocking exception is stored under; empty for non-web addresses. */
function siteHost(url: string): string {
  try {
    const parsed = new URL(url);
    return parsed.protocol.startsWith('http') ? parsed.hostname.replace(/^www\./, '') : '';
  } catch {
    return '';
  }
}

function hostCovers(site: string, host: string): boolean {
  return host === site || host.endsWith(`.${site}`);
}

function normalizeClientUrl(raw: string): string {
  const trimmed = raw.trim();
  if (trimmed.startsWith('http://') || trimmed.startsWith('https://')) {
    return trimmed;
  }
  if (!trimmed.includes(' ') && (trimmed.includes('.') || trimmed.startsWith('localhost'))) {
    return `https://${trimmed}`;
  }
  return `https://duckduckgo.com/?q=${encodeURIComponent(trimmed)}`;
}

type PromptModalState =
  | { kind: 'new-workspace'; initialValue: string }
  | { kind: 'rename-workspace'; workspaceId: string; initialValue: string }
  | { kind: 'rename-tab'; tabId: string; initialValue: string }
  | { kind: 'edit-tab-url'; tabId: string; initialValue: string }
  | { kind: 'new-session-for-tab'; tabId: string; initialValue: string }
  | null;

type IconTarget =
  | { kind: 'workspace'; workspaceId: string; title: string; current: IconSpec }
  | { kind: 'tab'; tabId: string; title: string; current: IconSpec | null }
  | null;

const SESSION_COLORS = [
  '#38bdf8',
  '#818cf8',
  '#4ade80',
  '#fbbf24',
  '#f87171',
  '#c084fc',
  '#22d3ee',
];

const RAIL_WIDTH_KEY = 'sitesangam.railWidth.v1';
const DEFAULT_RAIL_WIDTH = 224;
const MIN_RAIL_WIDTH = 56;
const MAX_RAIL_WIDTH = 340;

function clampRailWidth(value: number): number {
  return Math.min(MAX_RAIL_WIDTH, Math.max(MIN_RAIL_WIDTH, Math.round(value)));
}

function loadSavedRailWidth(): number {
  try {
    const raw = window.localStorage.getItem(RAIL_WIDTH_KEY);
    if (!raw) return DEFAULT_RAIL_WIDTH;
    const parsed = Number(raw);
    return Number.isFinite(parsed) ? clampRailWidth(parsed) : DEFAULT_RAIL_WIDTH;
  } catch {
    return DEFAULT_RAIL_WIDTH;
  }
}

function nextDefaultWorkspaceName(workspaces: Workspace[]): string {
  const existing = new Set(workspaces.map((w) => w.name.trim().toLowerCase()));
  if (!existing.has('work')) return 'Work';
  let idx = 2;
  while (existing.has(`workspace ${idx}`)) idx += 1;
  return `Workspace ${idx}`;
}

export const App: React.FC = () => {
  const [appState, setAppState] = useState<AppStatePayload | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const latestStateRef = useRef<AppStatePayload | null>(null);
  const [urlInput, setUrlInput] = useState('');
  const [wakeCounter, setWakeCounter] = useState(0);
  const [systemDark, setSystemDark] = useState(() =>
    window.matchMedia('(prefers-color-scheme: dark)').matches
  );
  const [vaultStatus, setVaultStatus] = useState<VaultStatus>({
    exists: false,
    unlocked: false,
  });

  const [vaultOpen, setVaultOpen] = useState(false);
  const [sessionsOpen, setSessionsOpen] = useState(false);
  const [closedNotesOpen, setClosedNotesOpen] = useState(false);
  const [memoryOpen, setMemoryOpen] = useState(false);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [downloadsOpen, setDownloadsOpen] = useState(false);
  const [iconTarget, setIconTarget] = useState<IconTarget>(null);
  const [promptModal, setPromptModal] = useState<PromptModalState>(null);
  const [promptValue, setPromptValue] = useState('');
  const [promptError, setPromptError] = useState<string | null>(null);
  const [ctxMenu, setCtxMenu] = useState<{
    x: number;
    y: number;
    items: ContextMenuItem[];
  } | null>(null);
  const [noteHeaderSlot, setNoteHeaderSlot] = useState<HTMLDivElement | null>(null);
  const [errorToast, setErrorToast] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [railWidth, setRailWidth] = useState<number>(() => loadSavedRailWidth());
  const [isResizingRail, setIsResizingRail] = useState(false);

  const stageRef = useRef<HTMLDivElement | null>(null);
  const urlInputRef = useRef<HTMLInputElement | null>(null);
  const urlFocusedRef = useRef(false);
  const [urlFocused, setUrlFocused] = useState(false);
  const pendingFocusUrlRef = useRef(false);
  const saveTimerRef = useRef<number | null>(null);
  const saveInFlightRef = useRef(0);
  /** The state last exchanged with the backend. Saves send only what changed since. */
  const syncedStateRef = useRef<AppStatePayload | null>(null);
  const errorTimerRef = useRef<number | null>(null);
  const railDragCleanupRef = useRef<(() => void) | null>(null);

  useEffect(() => {
    latestStateRef.current = appState;
  }, [appState]);

  const showError = useCallback((err: unknown) => {
    const msg = err instanceof Error ? err.message : String(err);
    setErrorToast(msg);
    if (errorTimerRef.current !== null) {
      window.clearTimeout(errorTimerRef.current);
    }
    errorTimerRef.current = window.setTimeout(() => {
      errorTimerRef.current = null;
      setErrorToast(null);
    }, 5000);
  }, []);

  useEffect(() => {
    if (!notice) return;
    const timer = window.setTimeout(() => setNotice(null), 5000);
    return () => window.clearTimeout(timer);
  }, [notice]);

  useEffect(() => {
    return () => {
      if (errorTimerRef.current !== null) {
        window.clearTimeout(errorTimerRef.current);
      }
      railDragCleanupRef.current?.();
    };
  }, []);

  const flushSave = useCallback((): Promise<void> => {
    if (saveTimerRef.current !== null) {
      window.clearTimeout(saveTimerRef.current);
      saveTimerRef.current = null;
    }
    const next = latestStateRef.current;
    const base = syncedStateRef.current;
    if (!next || !base || next === base) return Promise.resolve();
    syncedStateRef.current = next;
    saveInFlightRef.current += 1;
    return siteSangamApi
      .saveAppState(next, base)
      .catch(() => {
        // Send these changes again with the next save.
        if (syncedStateRef.current === next) syncedStateRef.current = base;
      })
      .finally(() => {
        saveInFlightRef.current = Math.max(0, saveInFlightRef.current - 1);
      });
  }, []);

  const scheduleSave = useCallback(
    (next: AppStatePayload) => {
      latestStateRef.current = next;
      setAppState(next);
      if (saveTimerRef.current !== null) {
        window.clearTimeout(saveTimerRef.current);
      }
      saveTimerRef.current = window.setTimeout(() => void flushSave(), 100);
    },
    [flushSave]
  );

  // Take in what other windows saved. An open menu acts on the state it was opened with, so
  // that has to stay the base for saving until the menu closes.
  const menuOpenRef = useRef(false);
  const heldStateRef = useRef<AppStatePayload | null>(null);
  const adoptState = useCallback((incoming: AppStatePayload) => {
    // This window has changes still to send or finish saving.
    if (saveTimerRef.current !== null || saveInFlightRef.current > 0) return;
    if (menuOpenRef.current) {
      heldStateRef.current = incoming;
      return;
    }
    syncedStateRef.current = incoming;
    latestStateRef.current = incoming;
    setAppState(incoming);
  }, []);

  useEffect(() => siteSangamApi.onStateChanged(adoptState), [adoptState]);

  useEffect(() => {
    menuOpenRef.current = ctxMenu !== null;
    const held = heldStateRef.current;
    if (ctxMenu === null && held) {
      heldStateRef.current = null;
      adoptState(held);
    }
  }, [ctxMenu, adoptState]);

  // Workspaces currently in windows of their own.
  const [windowedIds, setWindowedIds] = useState<ReadonlySet<string>>(() => new Set());
  const windowedIdsRef = useRef(windowedIds);
  useEffect(() => {
    const apply = (ids: string[]) => {
      windowedIdsRef.current = new Set(ids);
      setWindowedIds(windowedIdsRef.current);
    };
    const unsubscribe = siteSangamApi.onWorkspaceWindowsChanged(apply);
    void siteSangamApi.listWorkspaceWindows().then(apply).catch(() => {});
    return unsubscribe;
  }, []);

  /** Events about a tab are handled only by the window that shows its workspace. */
  const ownsTab = useCallback((tabId: string) => {
    const tab = latestStateRef.current?.tabs.find((t) => t.id === tabId);
    if (!tab) return false;
    return windowWorkspaceId
      ? tab.workspaceId === windowWorkspaceId
      : !windowedIdsRef.current.has(tab.workspaceId);
  }, []);

  const persistFunctional = useCallback(
    (updater: (prev: AppStatePayload) => AppStatePayload | null) => {
      const base = latestStateRef.current;
      if (!base) return;
      const next = updater(base);
      if (next) scheduleSave(next);
    },
    [scheduleSave]
  );

  // Sync stage bounds helper
  const pushStageBounds = useCallback(() => {
    const el = stageRef.current;
    if (!el) return;
    const r = el.getBoundingClientRect();
    const viewportWidth = document.documentElement.clientWidth || window.innerWidth;
    const viewportHeight = document.documentElement.clientHeight || window.innerHeight;
    void siteSangamApi
      .syncViewport({
        x: r.left,
        y: r.top,
        width: r.width,
        height: r.height,
        viewportWidth,
        viewportHeight,
        devicePixelRatio: window.devicePixelRatio,
      })
      .catch(() => {});
  }, []);

  const loadInitialState = useCallback(() => {
    setLoadError(null);
    void siteSangamApi
      .loadAppState()
      .then((loaded) => {
        setLoadError(null);
        syncedStateRef.current = loaded;
        latestStateRef.current = loaded;
        setAppState(loaded);
      })
      .catch((err) => {
        const msg = err instanceof Error ? err.message : String(err);
        setLoadError(msg);
      });
  }, []);

  // Load initial state, vault status, and zoom shortcuts
  useEffect(() => {
    installShellZoomShortcuts(() => {
      window.requestAnimationFrame(pushStageBounds);
      window.setTimeout(pushStageBounds, 60);
    });
    loadInitialState();
    void siteSangamApi.vault.status().then(setVaultStatus).catch(() => {});
  }, [loadInitialState, pushStageBounds]);

  // System dark-mode watcher
  useEffect(() => {
    const mq = window.matchMedia('(prefers-color-scheme: dark)');
    const onChange = (e: MediaQueryListEvent) => setSystemDark(e.matches);
    mq.addEventListener('change', onChange);
    return () => mq.removeEventListener('change', onChange);
  }, []);

  const handleOpenUrlInNewTab = useCallback(
    (url: string, sourceTabId?: string) => {
      persistFunctional((prev) => {
        const sourceTab = sourceTabId ? prev.tabs.find((t) => t.id === sourceTabId) : undefined;
        const targetWsId =
          sourceTab?.workspaceId ?? windowWorkspaceId ?? prev.activeWorkspaceId;
        const newId = makeId();
        const created: TabItem = {
          id: newId,
          workspaceId: targetWsId,
          kind: 'web',
          url,
          title: defaultTitleFromUrl(url),
          pinned: false,
          sessionIdOverride: sourceTab?.sessionIdOverride ?? null,
          theme: sourceTab?.theme,
          icon: null,
          keepAwake: false,
          customTitle: false,
          hibernated: false,
          faviconUrl: null,
        };
        return {
          ...prev,
          // Which workspace is selected is the main window's business.
          activeWorkspaceId: windowWorkspaceId ? prev.activeWorkspaceId : targetWsId,
          tabs: [...prev.tabs, created],
          workspaces: prev.workspaces.map((w) =>
            w.id === targetWsId ? { ...w, activeTabId: newId } : w
          ),
        };
      });
      setWakeCounter((c) => c + 1);
    },
    [persistFunctional]
  );

  // Subscribe to backend events (navigation, title, hibernation, popups, window restore, vault lock)
  useEffect(() => {
    const unsubNav = siteSangamApi.onTabNavigated((ev) => {
      if (!ownsTab(ev.tabId)) return;
      persistFunctional((prev) => ({
        ...prev,
        tabs: prev.tabs.map((t) => {
          if (t.id !== ev.tabId) return t;
          const nextTitle = t.customTitle
            ? t.title
            : !t.title || t.title === 'New Tab'
              ? defaultTitleFromUrl(ev.url)
              : t.title;
          return {
            ...t,
            url: ev.url,
            hibernated: false,
            faviconUrl: ev.faviconUrl ?? t.faviconUrl,
            title: nextTitle,
          };
        }),
      }));
    });

    const unsubTitle = siteSangamApi.onTabTitleChanged((ev) => {
      if (!ownsTab(ev.tabId)) return;
      persistFunctional((prev) => ({
        ...prev,
        tabs: prev.tabs.map((t) =>
          t.id === ev.tabId && !t.customTitle ? { ...t, title: ev.title } : t
        ),
      }));
    });

    const unsubHib = siteSangamApi.onTabsHibernated((tabIds) => {
      if (tabIds.length === 0) return;
      const set = new Set(tabIds);
      setAppState((prev) => {
        if (!prev) return prev;
        return {
          ...prev,
          tabs: prev.tabs.map((t) => (set.has(t.id) ? { ...t, hibernated: true } : t)),
        };
      });
    });

    const unsubNewTab = siteSangamApi.onOpenUrlInNewTab((ev) => {
      if (ownsTab(ev.sourceTabId)) handleOpenUrlInNewTab(ev.url, ev.sourceTabId);
    });

    const unsubCloseDlTab = siteSangamApi.onCloseDownloadOnlyTab((ev) => {
      if (!ownsTab(ev.tabId)) return;
      let switchedActive = false;
      persistFunctional((prev) => {
        const target = prev.tabs.find((t) => t.id === ev.tabId);
        if (!target || target.pinned) return null;
        const wsTabs = prev.tabs.filter((t) => t.workspaceId === target.workspaceId);
        if (wsTabs.length <= 1) return null;
        const remaining = prev.tabs.filter((t) => t.id !== ev.tabId);
        const remainingWs = remaining.filter((t) => t.workspaceId === target.workspaceId);
        const preferredReturn =
          ev.returnToTabId && remainingWs.some((t) => t.id === ev.returnToTabId)
            ? ev.returnToTabId
            : remainingWs[remainingWs.length - 1].id;
        return {
          ...prev,
          tabs: remaining,
          workspaces: prev.workspaces.map((w) => {
            if (w.id !== target.workspaceId || w.activeTabId !== ev.tabId) return w;
            switchedActive = true;
            return { ...w, activeTabId: preferredReturn };
          }),
        };
      });
      if (switchedActive) {
        setWakeCounter((c) => c + 1);
      }
    });

    let restoreRafId: number | null = null;
    let restoreTimerId: number | null = null;
    const unsubRestored = siteSangamApi.onWindowRestored(() => {
      pushStageBounds();
      if (restoreRafId !== null) window.cancelAnimationFrame(restoreRafId);
      if (restoreTimerId !== null) window.clearTimeout(restoreTimerId);
      restoreRafId = window.requestAnimationFrame(() => {
        restoreRafId = null;
        pushStageBounds();
      });
      restoreTimerId = window.setTimeout(() => {
        restoreTimerId = null;
        pushStageBounds();
      }, 120);
      setWakeCounter((c) => c + 1);
    });

    const unsubLock = siteSangamApi.vault.onLocked(() => {
      void siteSangamApi.vault.status().then(setVaultStatus).catch(() => {});
    });
    const unsubUnlock = siteSangamApi.vault.onUnlocked(() => {
      void siteSangamApi.vault.status().then(setVaultStatus).catch(() => {});
    });

    return () => {
      if (restoreRafId !== null) window.cancelAnimationFrame(restoreRafId);
      if (restoreTimerId !== null) window.clearTimeout(restoreTimerId);
      unsubNav();
      unsubTitle();
      unsubHib();
      unsubNewTab();
      unsubCloseDlTab();
      unsubRestored();
      unsubLock();
      unsubUnlock();
    };
  }, [handleOpenUrlInNewTab, ownsTab, persistFunctional, pushStageBounds]);

  useEffect(() => {
    if (windowWorkspaceId) return;
    return siteSangamApi.onShowWorkspace((id) => {
      persistFunctional((prev) =>
        prev.workspaces.some((w) => w.id === id) ? { ...prev, activeWorkspaceId: id } : null
      );
      setWakeCounter((c) => c + 1);
    });
  }, [persistFunctional]);

  const [downloads, setDownloads] = useState<DownloadItem[]>([]);

  const dismissDownload = useCallback((id: string) => {
    setDownloads((prev) =>
      prev.map((d) => (d.id === id ? { ...d, toastVisible: false } : d))
    );
  }, []);

  const removeDownload = useCallback((id: string) => {
    setDownloads((prev) => prev.filter((d) => d.id !== id));
  }, []);

  const clearFinishedDownloads = useCallback(() => {
    setDownloads((prev) => prev.filter((d) => d.status === 'active'));
  }, []);

  useEffect(() => {
    const timers = new Set<number>();
    const unsubStart = siteSangamApi.onDownloadStarted((ev) => {
      setDownloads((prev) =>
        [
          ...prev.filter((d) => d.id !== ev.id),
          {
            id: ev.id,
            fileName: ev.fileName,
            status: 'active' as const,
            bytesReceived: ev.bytesReceived,
            totalBytes: ev.totalBytes,
            toastVisible: true,
            startedAt: Date.now(),
          },
        ].slice(-20)
      );
    });
    const unsubProgress = siteSangamApi.onDownloadProgress((ev) => {
      setDownloads((prev) =>
        prev.map((d) =>
          d.id === ev.id && d.status === 'active'
            ? {
                ...d,
                bytesReceived: ev.bytesReceived,
                totalBytes: ev.totalBytes ?? d.totalBytes,
              }
            : d
        )
      );
    });
    const unsubEnd = siteSangamApi.onDownloadFinished((ev) => {
      const status = ev.success ? ('done' as const) : ('failed' as const);
      setDownloads((prev) => {
        const known = prev.find((d) => d.id === ev.id);
        const next: DownloadItem = {
          id: ev.id,
          fileName: ev.fileName || known?.fileName || '',
          status,
          path: ev.path,
          bytesReceived: ev.bytesReceived ?? known?.bytesReceived,
          totalBytes: ev.totalBytes ?? known?.totalBytes,
          error: ev.error,
          toastVisible: true,
          startedAt: known?.startedAt ?? Date.now(),
        };
        return (known ? prev.map((d) => (d.id === ev.id ? next : d)) : [...prev, next]).slice(
          -20
        );
      });
      // Hide the top-right toast after 12s while retaining the item in Recent Downloads.
      if (ev.success) {
        const timer = window.setTimeout(() => {
          timers.delete(timer);
          setDownloads((prev) =>
            prev.map((d) =>
              d.id === ev.id && d.status === 'done' ? { ...d, toastVisible: false } : d
            )
          );
        }, 12000);
        timers.add(timer);
      }
    });
    return () => {
      unsubStart();
      unsubProgress();
      unsubEnd();
      timers.forEach((t) => window.clearTimeout(t));
    };
  }, []);

  // Tabs currently shown in windows of their own.
  const [poppedTabIds, setPoppedTabIds] = useState<ReadonlySet<string>>(() => new Set());
  useEffect(() => {
    const apply = (ids: string[]) => setPoppedTabIds(new Set(ids));
    const unsubscribe = siteSangamApi.onPopoutsChanged(apply);
    void siteSangamApi.listPopouts().then(apply).catch(() => {});
    return unsubscribe;
  }, []);

  const activeWorkspace = useMemo(() => {
    if (!appState) return null;
    if (windowWorkspaceId) {
      return appState.workspaces.find((w) => w.id === windowWorkspaceId) ?? null;
    }
    const here = appState.workspaces.filter((w) => !windowedIds.has(w.id));
    return (
      here.find((w) => w.id === appState.activeWorkspaceId) ??
      here[0] ??
      appState.workspaces[0] ??
      null
    );
  }, [appState, windowedIds]);

  const showLocationBar = Boolean(activeWorkspace?.showLocationBar);

  // A workspace can have a theme of its own; otherwise it follows the app setting.
  const appTheme = appState?.settings.theme ?? 'system';
  const workspaceTheme = activeWorkspace?.theme ?? 'system';
  const themePreference = workspaceTheme !== 'system' ? workspaceTheme : appTheme;
  const resolvedTheme =
    themePreference === 'system' ? (systemDark ? 'dark' : 'light') : themePreference;

  useEffect(() => {
    document.documentElement.setAttribute('data-theme', resolvedTheme);
    void siteSangamApi.setThemeSource(appTheme, workspaceTheme).catch(() => {});
  }, [resolvedTheme, appTheme, workspaceTheme, systemDark]);

  // A workspace window wears its workspace's icon, to tell it apart in the taskbar.
  const windowIcon = windowWorkspaceId ? activeWorkspace?.icon : undefined;
  const windowIconColor =
    windowIcon?.color ||
    appState?.sessions.find((s) => s.id === activeWorkspace?.defaultSessionId)?.color ||
    '#3b82f6';
  useEffect(() => {
    if (!windowIcon) return;
    void setWorkspaceWindowIcon(windowIcon, windowIconColor).catch(() => {});
  }, [windowIcon?.kind, windowIcon?.value, windowIconColor]);

  const workspaceTabs = useMemo(() => {
    if (!appState || !activeWorkspace) return [];
    return appState.tabs.filter((t) => t.workspaceId === activeWorkspace.id);
  }, [appState, activeWorkspace]);

  const activeTab = useMemo(() => {
    if (!activeWorkspace) return null;
    return (
      workspaceTabs.find((t) => t.id === activeWorkspace.activeTabId) ??
      workspaceTabs[0] ??
      null
    );
  }, [activeWorkspace, workspaceTabs]);

  const activeEffectiveSessionId = useMemo(() => {
    if (!activeWorkspace) return '';
    return activeTab?.sessionIdOverride ?? activeWorkspace.defaultSessionId;
  }, [activeWorkspace, activeTab]);

  const activeSession = useMemo(() => {
    if (!appState) return undefined;
    return appState.sessions.find((s) => s.id === activeEffectiveSessionId);
  }, [appState, activeEffectiveSessionId]);

  useEffect(() => {
    if (urlFocusedRef.current) return;
    if (activeTab?.kind === 'web') {
      setUrlInput(activeTab.url);
    } else {
      setUrlInput('');
    }
  }, [activeTab?.id, activeTab?.url, activeTab?.kind]);

  // Track content viewport bounds -> Rust
  useEffect(() => {
    const el = stageRef.current;
    if (!el) return;

    let rafId: number | null = null;
    let settleTimerId: number | null = null;
    const scheduleStageBoundsSync = () => {
      if (rafId !== null) window.cancelAnimationFrame(rafId);
      if (settleTimerId !== null) window.clearTimeout(settleTimerId);
      rafId = window.requestAnimationFrame(() => {
        rafId = null;
        pushStageBounds();
      });
      settleTimerId = window.setTimeout(() => {
        settleTimerId = null;
        pushStageBounds();
      }, 120);
    };

    pushStageBounds();
    const ro = new ResizeObserver(scheduleStageBoundsSync);
    ro.observe(el);
    window.addEventListener('resize', scheduleStageBoundsSync);
    return () => {
      if (rafId !== null) window.cancelAnimationFrame(rafId);
      if (settleTimerId !== null) window.clearTimeout(settleTimerId);
      ro.disconnect();
      window.removeEventListener('resize', scheduleStageBoundsSync);
    };
  }, [appState !== null, activeTab?.kind, showLocationBar, pushStageBounds]);

  useEffect(() => {
    if (!showLocationBar || !pendingFocusUrlRef.current) return;
    pendingFocusUrlRef.current = false;
    urlInputRef.current?.focus();
    urlInputRef.current?.select();
  }, [showLocationBar, activeTab?.id]);

  const handleRailResizeStart = useCallback(
    (e: React.MouseEvent) => {
      e.preventDefault();
      railDragCleanupRef.current?.();
      setIsResizingRail(true);
      let latest = railWidth;

      const onMouseMove = (ev: MouseEvent) => {
        latest = clampRailWidth(ev.clientX);
        setRailWidth(latest);
      };

      const finish = () => {
        window.removeEventListener('mousemove', onMouseMove);
        window.removeEventListener('mouseup', finish);
        railDragCleanupRef.current = null;
        setIsResizingRail(false);
        try {
          window.localStorage.setItem(RAIL_WIDTH_KEY, String(latest));
        } catch {
          // ignore storage errors
        }
        window.requestAnimationFrame(pushStageBounds);
        window.setTimeout(pushStageBounds, 60);
      };

      railDragCleanupRef.current = () => {
        window.removeEventListener('mousemove', onMouseMove);
        window.removeEventListener('mouseup', finish);
      };
      window.addEventListener('mousemove', onMouseMove);
      window.addEventListener('mouseup', finish);
    },
    [pushStageBounds, railWidth]
  );

  const handleRailResizeReset = useCallback(() => {
    setRailWidth(DEFAULT_RAIL_WIDTH);
    try {
      window.localStorage.removeItem(RAIL_WIDTH_KEY);
    } catch {
      // ignore storage errors
    }
    window.requestAnimationFrame(pushStageBounds);
    window.setTimeout(pushStageBounds, 60);
  }, [pushStageBounds]);

  // Hide child WebViews whenever UI overlays (modals, menus, notes, blank tabs) occupy the stage
  const isWebContentActive =
    Boolean(activeTab) &&
    activeTab!.kind === 'web' &&
    activeTab!.url.trim().length > 0 &&
    !activeTab!.hibernated;
  const hasOverlay =
    isResizingRail ||
    vaultOpen ||
    sessionsOpen ||
    closedNotesOpen ||
    memoryOpen ||
    settingsOpen ||
    downloadsOpen ||
    iconTarget !== null ||
    promptModal !== null ||
    ctxMenu !== null;

  useEffect(() => {
    void siteSangamApi.setOverlayActive(hasOverlay || !isWebContentActive).catch(() => {});
  }, [hasOverlay, isWebContentActive]);

  // Activate or deactivate child WebView when activeTab, its session, or wakeCounter changes
  useEffect(() => {
    if (!appState || !activeWorkspace || !activeTab) return;
    if (activeTab.kind === 'web' && activeTab.url.trim().length > 0) {
      const sessId = activeTab.sessionIdOverride ?? activeWorkspace.defaultSessionId;
      pushStageBounds();
      void siteSangamApi
        .activateWebTab(activeTab.id, activeTab.url, sessId)
        .then(() => {
          setAppState((prev) => {
            if (!prev) return prev;
            const changed = prev.tabs.some((t) => t.id === activeTab.id && t.hibernated);
            if (!changed) return prev;
            return {
              ...prev,
              tabs: prev.tabs.map((t) =>
                t.id === activeTab.id ? { ...t, hibernated: false } : t
              ),
            };
          });
        })
        .catch(showError);
    } else {
      void siteSangamApi.deactivateWebViews().catch(() => {});
    }
  }, [
    activeTab?.id,
    activeTab?.kind,
    activeTab?.sessionIdOverride,
    activeWorkspace?.defaultSessionId,
    wakeCounter,
    pushStageBounds,
    showError,
  ]);

  const setWorkspaceLocationBar = useCallback(
    (wsId: string, show: boolean) => {
      persistFunctional((prev) => ({
        ...prev,
        workspaces: prev.workspaces.map((w) =>
          w.id === wsId ? { ...w, showLocationBar: show } : w
        ),
      }));
    },
    [persistFunctional]
  );

  const handleSelectWorkspace = (wsId: string) => {
    if (!appState) return;
    if (windowedIds.has(wsId)) {
      void siteSangamApi.focusWorkspaceWindow(wsId).catch(showError);
      return;
    }
    scheduleSave({ ...appState, activeWorkspaceId: wsId });
    setWakeCounter((c) => c + 1);
  };

  const handleOpenWorkspaceWindow = async (wsId: string) => {
    if (!appState || !activeWorkspace) return;
    // This window needs another workspace to show.
    if (activeWorkspace.id === wsId) {
      const other = appState.workspaces.find((w) => w.id !== wsId && !windowedIds.has(w.id));
      if (!other) return;
      scheduleSave({ ...appState, activeWorkspaceId: other.id });
      setWakeCounter((c) => c + 1);
    }
    try {
      // The new window loads what has been saved, so save first.
      await flushSave();
      await siteSangamApi.openWorkspaceWindow(wsId);
    } catch (err) {
      showError(err);
    }
  };

  const handleReturnWorkspace = async (wsId: string) => {
    try {
      await siteSangamApi.closeWorkspaceWindow(wsId);
      persistFunctional((prev) => ({ ...prev, activeWorkspaceId: wsId }));
      setWakeCounter((c) => c + 1);
    } catch (err) {
      showError(err);
    }
  };

  const handleSelectTab = (tabId: string) => {
    if (!appState || !activeWorkspace) return;
    const target = appState.tabs.find((t) => t.id === tabId);
    const shouldWake = Boolean(target?.hibernated);
    if (shouldWake) {
      setWakeCounter((c) => c + 1);
    }
    scheduleSave({
      ...appState,
      workspaces: appState.workspaces.map((w) =>
        w.id === activeWorkspace.id ? { ...w, activeTabId: tabId } : w
      ),
      tabs: shouldWake
        ? appState.tabs.map((t) => (t.id === tabId ? { ...t, hibernated: false } : t))
        : appState.tabs,
    });
  };

  const handleNewTab = useCallback(() => {
    if (!appState || !activeWorkspace) return;
    const id = makeId();
    const newTab: TabItem = {
      id,
      workspaceId: activeWorkspace.id,
      kind: 'web',
      url: '',
      title: 'New Tab',
      pinned: false,
      sessionIdOverride: null,
      icon: null,
      keepAwake: false,
      hibernated: false,
      faviconUrl: null,
    };
    scheduleSave({
      ...appState,
      tabs: [...appState.tabs, newTab],
      workspaces: appState.workspaces.map((w) =>
        w.id === activeWorkspace.id ? { ...w, activeTabId: id } : w
      ),
    });
  }, [appState, activeWorkspace, scheduleSave]);

  const archiveNoteTabs = useCallback(
    (tabsToArchive: TabItem[], workspaces: Workspace[], existing: ClosedNote[] = []): ClosedNote[] => {
      if (tabsToArchive.length === 0) return existing;
      const wsMap = new Map(workspaces.map((w) => [w.id, w.name]));
      const now = Date.now();
      const archived: ClosedNote[] = tabsToArchive.map((tab) => ({
        id: tab.id,
        title: tab.title || 'Notes',
        workspaceId: tab.workspaceId,
        workspaceName: wsMap.get(tab.workspaceId) ?? 'Workspace',
        icon: tab.icon,
        closedAtMs: now,
        preview: '',
      }));

      for (const tab of tabsToArchive) {
        void siteSangamApi
          .readNote(tab.id)
          .then((text) => {
            const snippet = text.replace(/\s+/g, ' ').trim().slice(0, 140);
            if (!snippet) return;
            persistFunctional((prev) => ({
              ...prev,
              closedNotes: (prev.closedNotes ?? []).map((cn) =>
                cn.id === tab.id ? { ...cn, preview: snippet } : cn
              ),
            }));
          })
          .catch(() => {});
      }

      const archivedIds = new Set(archived.map((n) => n.id));
      return [...archived, ...existing.filter((cn) => !archivedIds.has(cn.id))].slice(0, 50);
    },
    [persistFunctional]
  );

  const handleRestoreClosedNote = useCallback(
    (noteId: string) => {
      if (!appState) return;
      const entry = (appState.closedNotes ?? []).find((cn) => cn.id === noteId);
      if (!entry) return;
      const targetWsId = appState.workspaces.some((w) => w.id === entry.workspaceId)
        ? entry.workspaceId
        : appState.activeWorkspaceId;

      const restoredTab: TabItem = {
        id: entry.id,
        workspaceId: targetWsId,
        kind: 'note',
        url: '',
        title: entry.title || 'Notes',
        pinned: false,
        sessionIdOverride: null,
        icon: entry.icon ?? { kind: 'lucide', value: 'FileText' },
        keepAwake: false,
        hibernated: false,
        faviconUrl: null,
      };

      const inOwnWindow = windowedIds.has(targetWsId);

      scheduleSave({
        ...appState,
        activeWorkspaceId: inOwnWindow ? appState.activeWorkspaceId : targetWsId,
        tabs: [...appState.tabs.filter((t) => t.id !== entry.id), restoredTab],
        workspaces: appState.workspaces.map((w) =>
          w.id === targetWsId ? { ...w, activeTabId: entry.id } : w
        ),
        closedNotes: (appState.closedNotes ?? []).filter((cn) => cn.id !== noteId),
      });
      if (inOwnWindow) {
        void siteSangamApi.focusWorkspaceWindow(targetWsId).catch(showError);
      }
      setClosedNotesOpen(false);
    },
    [appState, scheduleSave, showError, windowedIds]
  );

  const handleDeleteClosedNote = useCallback(
    (noteId: string) => {
      if (!appState) return;
      void siteSangamApi.deleteNote(noteId).catch(() => {});
      scheduleSave({
        ...appState,
        closedNotes: (appState.closedNotes ?? []).filter((cn) => cn.id !== noteId),
      });
    },
    [appState, scheduleSave]
  );

  const handleClearClosedNotes = useCallback(() => {
    if (!appState) return;
    for (const cn of appState.closedNotes ?? []) {
      void siteSangamApi.deleteNote(cn.id).catch(() => {});
    }
    scheduleSave({
      ...appState,
      closedNotes: [],
    });
  }, [appState, scheduleSave]);

  const handleReorderTab = useCallback(
    (sourceTabId: string, targetTabId: string, placeAfter: boolean) => {
      if (!appState || sourceTabId === targetTabId) return;
      const source = appState.tabs.find((t) => t.id === sourceTabId);
      const target = appState.tabs.find((t) => t.id === targetTabId);
      if (!source || !target) return;
      if (source.workspaceId !== target.workspaceId || source.pinned !== target.pinned) return;

      const remaining = appState.tabs.filter((t) => t.id !== sourceTabId);
      const targetIdx = remaining.findIndex((t) => t.id === targetTabId);
      if (targetIdx === -1) return;
      remaining.splice(placeAfter ? targetIdx + 1 : targetIdx, 0, source);

      scheduleSave({
        ...appState,
        tabs: remaining,
      });
    },
    [appState, scheduleSave]
  );

  const handleCloseTab = useCallback(
    (tabId: string, forcePinned = false) => {
      if (!appState || !activeWorkspace) return;
      const target = appState.tabs.find((t) => t.id === tabId);
      if (!target) return;
      if (target.pinned && !forcePinned) return;

      const nextClosedNotes =
        target.kind === 'note'
          ? archiveNoteTabs([target], appState.workspaces, appState.closedNotes ?? [])
          : appState.closedNotes ?? [];

      const remaining = appState.tabs.filter((t) => t.id !== tabId);
      let wsTabs = remaining.filter((t) => t.workspaceId === activeWorkspace.id);
      let nextActiveTabId = activeWorkspace.activeTabId;

      if (wsTabs.length === 0) {
        const blankId = makeId();
        const blankTab: TabItem = {
          id: blankId,
          workspaceId: activeWorkspace.id,
          kind: 'web',
          url: '',
          title: 'New Tab',
          pinned: false,
          sessionIdOverride: null,
          icon: null,
          keepAwake: false,
          hibernated: false,
          faviconUrl: null,
        };
        remaining.push(blankTab);
        wsTabs = [blankTab];
        nextActiveTabId = blankId;
      } else if (nextActiveTabId === tabId || !wsTabs.some((t) => t.id === nextActiveTabId)) {
        nextActiveTabId = wsTabs[wsTabs.length - 1].id;
      }

      scheduleSave({
        ...appState,
        tabs: remaining,
        workspaces: appState.workspaces.map((w) =>
          w.id === activeWorkspace.id ? { ...w, activeTabId: nextActiveTabId } : w
        ),
        closedNotes: nextClosedNotes,
      });
    },
    [appState, activeWorkspace, archiveNoteTabs, scheduleSave]
  );

  const handlePopOutTab = (tab: TabItem) => {
    if (!appState) return;
    const workspace = appState.workspaces.find((w) => w.id === tab.workspaceId);
    const sessId = tab.sessionIdOverride ?? workspace?.defaultSessionId;
    if (!sessId) return;
    void siteSangamApi
      .popOutTab(tab.id, tab.url, sessId)
      .then(() => {
        setAppState((prev) =>
          prev
            ? {
                ...prev,
                tabs: prev.tabs.map((t) => (t.id === tab.id ? { ...t, hibernated: false } : t)),
              }
            : prev
        );
      })
      .catch(showError);
  };

  /** `repin` makes the new address the one a pinned tab goes back to. */
  const handleNavigateTab = async (tabId: string, rawUrl: string, repin = false) => {
    if (!appState || !activeWorkspace) return;
    const tab = appState.tabs.find((t) => t.id === tabId);
    if (!tab) return;
    const sessId = tab.sessionIdOverride ?? activeWorkspace.defaultSessionId;

    pushStageBounds();
    try {
      const normalized = await siteSangamApi.navigateTab(tabId, rawUrl, sessId);
      setUrlInput(normalized);
      persistFunctional((prev) => ({
        ...prev,
        tabs: prev.tabs.map((t) =>
          t.id === tabId
            ? {
                ...t,
                kind: 'web',
                url: normalized,
                pinnedUrl: t.pinned && (repin || !t.pinnedUrl) ? normalized : t.pinnedUrl,
                hibernated: false,
                title:
                  t.title === 'New Tab' || !t.title ? defaultTitleFromUrl(normalized) : t.title,
              }
            : t
        ),
      }));
    } catch (err) {
      showError(err);
    }
  };

  const handleReturnToPinned = async (tab: TabItem) => {
    const home = tab.pinnedUrl;
    if (!home) return;
    if (tab.id === activeTab?.id || poppedTabIds.has(tab.id)) {
      await handleNavigateTab(tab.id, home);
      return;
    }
    // A background tab is unloaded first, so that selecting it opens the pinned page.
    await siteSangamApi.hibernateTab(tab.id).catch(() => {});
    persistFunctional((prev) => ({
      ...prev,
      tabs: prev.tabs.map((t) => (t.id === tab.id ? { ...t, url: home, hibernated: false } : t)),
      workspaces: prev.workspaces.map((w) =>
        w.id === tab.workspaceId ? { ...w, activeTabId: tab.id } : w
      ),
    }));
    setWakeCounter((c) => c + 1);
  };

  const handleConvertToNote = (tabId: string) => {
    if (!appState) return;
    const target = appState.tabs.find((t) => t.id === tabId);
    if (!target) return;
    scheduleSave({
      ...appState,
      tabs: appState.tabs.map((t) =>
        t.id === tabId
          ? {
              ...t,
              kind: 'note',
              url: '',
              pinnedUrl: null,
              title: t.title === 'New Tab' || !t.title ? 'Notes' : t.title,
              hibernated: false,
              icon: t.icon ?? { kind: 'lucide', value: 'FileText' },
            }
          : t
      ),
    });
  };

  const handleChangeTabSession = (tabId: string, sessionIdOverride: string | null) => {
    if (!appState) return;
    scheduleSave({
      ...appState,
      tabs: appState.tabs.map((t) =>
        t.id === tabId ? { ...t, sessionIdOverride, hibernated: false } : t
      ),
    });
    setWakeCounter((c) => c + 1);
  };

  const openPrompt = (modal: Exclude<PromptModalState, null>) => {
    setPromptModal(modal);
    setPromptValue(modal.initialValue);
    setPromptError(null);
  };

  const submitPrompt = (e: React.FormEvent) => {
    e.preventDefault();
    if (!appState || !promptModal) return;
    const val = promptValue.trim();
    if (!val) {
      setPromptError(
        promptModal.kind === 'edit-tab-url'
          ? 'Please enter a URL or search query.'
          : 'Please enter a non-empty name.'
      );
      return;
    }

    if (promptModal.kind === 'new-workspace') {
      const wsId = makeId();
      const tabId = makeId();
      const defaultSess = appState.sessions[0].id;
      const newWs: Workspace = {
        id: wsId,
        name: val,
        defaultSessionId: defaultSess,
        icon: { kind: 'lucide', value: 'Layers' },
        activeTabId: tabId,
        showLocationBar: false,
      };
      const starterTab: TabItem = {
        id: tabId,
        workspaceId: wsId,
        kind: 'web',
        url: '',
        title: 'New Tab',
        pinned: false,
        sessionIdOverride: null,
        icon: null,
        keepAwake: false,
        hibernated: false,
        faviconUrl: null,
      };
      scheduleSave({
        ...appState,
        activeWorkspaceId: wsId,
        workspaces: [...appState.workspaces, newWs],
        tabs: [...appState.tabs, starterTab],
      });
    } else if (promptModal.kind === 'rename-workspace') {
      scheduleSave({
        ...appState,
        workspaces: appState.workspaces.map((w) =>
          w.id === promptModal.workspaceId ? { ...w, name: val } : w
        ),
      });
    } else if (promptModal.kind === 'rename-tab') {
      scheduleSave({
        ...appState,
        tabs: appState.tabs.map((t) =>
          t.id === promptModal.tabId ? { ...t, title: val, customTitle: true } : t
        ),
      });
    } else if (promptModal.kind === 'edit-tab-url') {
      const normalized = normalizeClientUrl(val);
      if (activeTab?.id === promptModal.tabId) {
        void handleNavigateTab(promptModal.tabId, val, true);
      } else {
        void siteSangamApi.hibernateTab(promptModal.tabId).catch(() => {});
        scheduleSave({
          ...appState,
          tabs: appState.tabs.map((t) =>
            t.id === promptModal.tabId
              ? {
                  ...t,
                  url: normalized,
                  pinnedUrl: t.pinned ? normalized : null,
                  hibernated: true,
                  title: t.customTitle ? t.title : defaultTitleFromUrl(normalized),
                }
              : t
          ),
        });
      }
    } else if (promptModal.kind === 'new-session-for-tab') {
      const newSessId = makeId();
      const color = SESSION_COLORS[appState.sessions.length % SESSION_COLORS.length];
      const newSess: SessionProfile = { id: newSessId, name: val, color };
      scheduleSave({
        ...appState,
        sessions: [...appState.sessions, newSess],
        tabs: appState.tabs.map((t) =>
          t.id === promptModal.tabId
            ? { ...t, sessionIdOverride: newSessId, hibernated: false }
            : t
        ),
      });
      setWakeCounter((c) => c + 1);
    }

    setPromptModal(null);
  };

  const handleCreateShortcut = async (ws: Workspace) => {
    const color =
      ws.icon.color ||
      appState?.sessions.find((s) => s.id === ws.defaultSessionId)?.color ||
      '#3b82f6';
    try {
      const name = await createWorkspaceShortcut(ws.id, ws.icon, color);
      setNotice(`Added "${name}" to your desktop`);
    } catch (err) {
      showError(err);
    }
  };

  const handleWorkspaceContextMenu = (e: React.MouseEvent, ws: Workspace) => {
    if (!appState) return;
    const inOwnWindow = windowedIds.has(ws.id);
    // The main window always keeps at least one workspace.
    const canLeaveMain =
      !inOwnWindow && appState.workspaces.filter((w) => !windowedIds.has(w.id)).length > 1;
    const windowItem: ContextMenuItem | null = inOwnWindow
      ? {
          id: 'ws-return',
          label: 'Move Back to This Window',
          onSelect: () => void handleReturnWorkspace(ws.id),
        }
      : canLeaveMain
        ? {
            id: 'ws-open-window',
            label: 'Open in New Window',
            onSelect: () => void handleOpenWorkspaceWindow(ws.id),
          }
        : null;

    const defaultSession = appState.sessions.find((sess) => sess.id === ws.defaultSessionId);
    const theme = ws.theme ?? 'system';
    const themeNames = { system: 'Same as App', light: 'Light', dark: 'Dark' };

    const items: ContextMenuItem[] = [
      ...(windowItem ? [windowItem] : []),
      ...(isWindows || isMac
        ? [
            {
              id: 'ws-shortcut',
              label: 'Create Desktop Shortcut',
              onSelect: () => void handleCreateShortcut(ws),
            },
          ]
        : []),
      {
        id: 'ws-rename',
        label: 'Rename...',
        separatorBefore: windowItem !== null || isWindows || isMac,
        onSelect: () =>
          openPrompt({ kind: 'rename-workspace', workspaceId: ws.id, initialValue: ws.name }),
      },
      {
        id: 'ws-icon',
        label: 'Change Icon...',
        onSelect: () =>
          setIconTarget({
            kind: 'workspace',
            workspaceId: ws.id,
            title: `Workspace Icon — ${ws.name}`,
            current: ws.icon,
          }),
      },
      {
        id: 'ws-theme',
        label: 'Theme',
        hint: theme === 'system' ? undefined : themeNames[theme],
        submenu: THEME_CHOICES.map((choice) => ({
          id: `ws-theme-${choice}`,
          label: themeNames[choice],
          checked: theme === choice,
          onSelect: () =>
            scheduleSave({
              ...appState,
              workspaces: appState.workspaces.map((w) =>
                w.id === ws.id ? { ...w, theme: choice } : w
              ),
            }),
        })),
      },
      {
        id: 'ws-session',
        label: 'Default Session',
        hint: defaultSession?.name,
        submenu: appState.sessions.map((sess) => ({
          id: `ws-sess-${sess.id}`,
          label: sess.name,
          checked: ws.defaultSessionId === sess.id,
          onSelect: () => {
            scheduleSave({
              ...appState,
              workspaces: appState.workspaces.map((w) =>
                w.id === ws.id ? { ...w, defaultSessionId: sess.id } : w
              ),
            });
            setWakeCounter((c) => c + 1);
          },
        })),
      },
      {
        id: 'ws-location-bar',
        label: 'Show Location Bar',
        checked: Boolean(ws.showLocationBar),
        onSelect: () => setWorkspaceLocationBar(ws.id, !ws.showLocationBar),
      },
    ];

    if (inOwnWindow || canLeaveMain) {
      items.push({
        id: 'ws-delete',
        label: 'Delete Workspace',
        danger: true,
        separatorBefore: true,
        onSelect: () => {
          const remainingWs = appState.workspaces.filter((w) => w.id !== ws.id);
          const removedNoteTabs = appState.tabs.filter(
            (t) => t.workspaceId === ws.id && t.kind === 'note'
          );
          const nextClosedNotes = archiveNoteTabs(
            removedNoteTabs,
            appState.workspaces,
            appState.closedNotes ?? []
          );
          const remainingTabs = appState.tabs.filter((t) => t.workspaceId !== ws.id);
          const nextActiveWs =
            appState.activeWorkspaceId === ws.id
              ? (remainingWs.find((w) => !windowedIds.has(w.id)) ?? remainingWs[0]).id
              : appState.activeWorkspaceId;
          scheduleSave({
            ...appState,
            activeWorkspaceId: nextActiveWs,
            workspaces: remainingWs,
            tabs: remainingTabs,
            closedNotes: nextClosedNotes,
          });
        },
      });
    }

    setCtxMenu({ x: e.clientX, y: e.clientY, items });
  };

  const handleTabContextMenu = (e: React.MouseEvent, tab: TabItem) => {
    if (!appState || !activeWorkspace) return;
    const effectiveSessionId = tab.sessionIdOverride ?? activeWorkspace.defaultSessionId;
    const isWeb = tab.kind === 'web';
    const hasPage = isWeb && tab.url.trim().length > 0;
    const isLoaded = hasPage && !tab.hibernated;
    const awayFromPinned = isAwayFromPinned(tab);
    const updateTab = (changes: Partial<TabItem>) =>
      scheduleSave({
        ...appState,
        tabs: appState.tabs.map((t) => (t.id === tab.id ? { ...t, ...changes } : t)),
      });

    const themeNames = { system: 'Same as Workspace', light: 'Light', dark: 'Dark' };
    const theme = tab.theme ?? 'system';
    const ownSession =
      tab.sessionIdOverride !== null
        ? appState.sessions.find((s) => s.id === tab.sessionIdOverride)?.name
        : undefined;

    const changeIcon: ContextMenuItem = {
      id: 'tab-icon',
      label: 'Change Icon...',
      onSelect: () =>
        setIconTarget({
          kind: 'tab',
          tabId: tab.id,
          title: `Tab Icon — ${tab.title || 'Tab'}`,
          current: tab.icon,
        }),
    };

    const sessionItems: ContextMenuItem[] = [
      {
        id: 'tab-sess-default',
        label: 'Use Workspace Default',
        checked: tab.sessionIdOverride === null,
        onSelect: () => handleChangeTabSession(tab.id, null),
      },
      ...appState.sessions.map((sess) => ({
        id: `tab-sess-${sess.id}`,
        label: sess.name,
        checked: tab.sessionIdOverride !== null && effectiveSessionId === sess.id,
        onSelect: () => handleChangeTabSession(tab.id, sess.id),
      })),
      {
        id: 'tab-sess-new',
        label: 'New Isolated Session...',
        separatorBefore: true,
        onSelect: () =>
          openPrompt({
            kind: 'new-session-for-tab',
            tabId: tab.id,
            initialValue: `${tab.title || 'Isolated'} Session`,
          }),
      },
    ];

    const sleepItems: ContextMenuItem[] = [
      {
        id: 'tab-hibernate',
        label: tab.hibernated ? 'Wake Tab' : 'Hibernate Now',
        onSelect: () => {
          if (tab.hibernated) {
            handleSelectTab(tab.id);
          } else {
            void siteSangamApi.hibernateTab(tab.id).then(() => {
              setAppState((prev) =>
                prev
                  ? {
                      ...prev,
                      tabs: prev.tabs.map((t) =>
                        t.id === tab.id ? { ...t, hibernated: true } : t
                      ),
                    }
                  : prev
              );
            });
          }
        },
      },
      {
        id: 'tab-keep-awake',
        label: 'Never Auto-Hibernate',
        checked: tab.keepAwake,
        onSelect: () => updateTab({ keepAwake: !tab.keepAwake }),
      },
    ];

    const items: ContextMenuItem[] = [
      ...(isLoaded
        ? [
            {
              id: 'tab-back',
              label: 'Back',
              onSelect: () => void siteSangamApi.tabGoBack(tab.id).catch(showError),
            },
            {
              id: 'tab-forward',
              label: 'Forward',
              onSelect: () => void siteSangamApi.tabGoForward(tab.id).catch(showError),
            },
            {
              id: 'tab-reload',
              label: 'Reload',
              onSelect: () => void siteSangamApi.tabReload(tab.id).catch(showError),
            },
          ]
        : []),
      ...(awayFromPinned
        ? [
            {
              id: 'tab-pinned-return',
              label: 'Back to Pinned Page',
              separatorBefore: isLoaded,
              onSelect: () => void handleReturnToPinned(tab),
            },
            {
              id: 'tab-pinned-replace',
              label: 'Pin Current Page Instead',
              onSelect: () => updateTab({ pinnedUrl: tab.url }),
            },
          ]
        : []),
      {
        id: 'tab-pin',
        label: tab.pinned ? 'Unpin Tab' : 'Pin Tab',
        separatorBefore: isLoaded || awayFromPinned,
        onSelect: () =>
          updateTab({
            pinned: !tab.pinned,
            pinnedUrl: !tab.pinned && hasPage ? tab.url : null,
          }),
      },
      {
        id: 'tab-rename',
        label: 'Rename...',
        onSelect: () =>
          openPrompt({ kind: 'rename-tab', tabId: tab.id, initialValue: tab.title }),
      },
      ...(isWeb
        ? [
            {
              id: 'tab-duplicate',
              label: 'Duplicate',
              onSelect: () => {
                const dupId = makeId();
                const copy: TabItem = {
                  ...tab,
                  id: dupId,
                  pinned: false,
                  pinnedUrl: null,
                  hibernated: false,
                };
                scheduleSave({
                  ...appState,
                  tabs: [...appState.tabs, copy],
                  workspaces: appState.workspaces.map((w) =>
                    w.id === tab.workspaceId ? { ...w, activeTabId: dupId } : w
                  ),
                });
              },
            },
          ]
        : []),
      ...(hasPage
        ? [
            {
              id: 'tab-pop-out',
              label: poppedTabIds.has(tab.id) ? 'Bring Tab Back' : 'Pop Out to Window',
              onSelect: () => {
                if (poppedTabIds.has(tab.id)) {
                  void siteSangamApi.dockTab(tab.id).catch(showError);
                } else {
                  handlePopOutTab(tab);
                }
              },
            },
          ]
        : []),
      ...(isWeb
        ? [
            {
              id: 'tab-edit',
              label: 'Edit',
              separatorBefore: true,
              submenu: [
                {
                  id: 'tab-edit-url',
                  label: 'Edit URL...',
                  onSelect: () =>
                    openPrompt({ kind: 'edit-tab-url', tabId: tab.id, initialValue: tab.url }),
                },
                changeIcon,
                {
                  id: 'tab-convert-note',
                  label: 'Convert to Markdown Note',
                  onSelect: () => handleConvertToNote(tab.id),
                },
              ],
            },
            {
              id: 'tab-session',
              label: 'Session',
              hint: ownSession,
              submenu: sessionItems,
            },
            {
              id: 'tab-theme',
              label: 'Website Theme',
              hint: theme === 'system' ? undefined : themeNames[theme],
              submenu: THEME_CHOICES.map((choice) => ({
                id: `tab-theme-${choice}`,
                label: themeNames[choice],
                checked: theme === choice,
                onSelect: () => updateTab({ theme: choice }),
              })),
            },
            ...(hasPage
              ? [
                  {
                    id: 'tab-sleep',
                    label: 'Hibernation',
                    hint: tab.keepAwake ? 'Never' : undefined,
                    submenu: sleepItems,
                  },
                ]
              : []),
          ]
        : [changeIcon]),
      {
        id: 'tab-close',
        label: tab.pinned ? 'Unpin & Close Tab' : 'Close Tab',
        danger: true,
        separatorBefore: true,
        onSelect: () => handleCloseTab(tab.id, true),
      },
      {
        id: 'tab-close-others',
        label: 'Close Other Unpinned Tabs',
        danger: true,
        onSelect: () => {
          const toRemove = appState.tabs.filter(
            (t) => t.workspaceId === tab.workspaceId && t.id !== tab.id && !t.pinned
          );
          const removedNoteTabs = toRemove.filter((t) => t.kind === 'note');
          const nextClosedNotes = archiveNoteTabs(
            removedNoteTabs,
            appState.workspaces,
            appState.closedNotes ?? []
          );
          const removeIds = new Set(toRemove.map((t) => t.id));
          scheduleSave({
            ...appState,
            tabs: appState.tabs.filter((t) => !removeIds.has(t.id)),
            workspaces: appState.workspaces.map((w) =>
              w.id === tab.workspaceId ? { ...w, activeTabId: tab.id } : w
            ),
            closedNotes: nextClosedNotes,
          });
        },
      },
    ];

    setCtxMenu({ x: e.clientX, y: e.clientY, items });
  };

  const handleSessionChipMenu = (e: React.MouseEvent, tab: TabItem) => {
    if (!appState || !activeWorkspace) return;
    const effectiveSessionId = tab.sessionIdOverride ?? activeWorkspace.defaultSessionId;
    const items: ContextMenuItem[] = [
      {
        id: 'chip-sess-default',
        label: 'Use Workspace Default Session',
        checked: tab.sessionIdOverride === null,
        sectionTitle: 'Tab Session Profile',
        onSelect: () => handleChangeTabSession(tab.id, null),
      },
      ...appState.sessions.map((sess) => ({
        id: `chip-sess-${sess.id}`,
        label: sess.name,
        checked: tab.sessionIdOverride !== null && effectiveSessionId === sess.id,
        onSelect: () => handleChangeTabSession(tab.id, sess.id),
      })),
      {
        id: 'chip-sess-new',
        label: '+ New Isolated Session for Tab...',
        separatorBefore: true,
        onSelect: () =>
          openPrompt({
            kind: 'new-session-for-tab',
            tabId: tab.id,
            initialValue: `${tab.title || 'Isolated'} Session`,
          }),
      },
    ];
    const rect = e.currentTarget.getBoundingClientRect();
    setCtxMenu({ x: rect.left, y: rect.bottom + 4, items });
  };

  // Global keyboard shortcuts & Escape to close topmost modal
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        if (document.activeElement === urlInputRef.current) {
          setUrlInput(activeTab?.kind === 'web' ? activeTab.url : '');
          urlInputRef.current?.blur();
          return;
        }
        if (promptModal) {
          setPromptModal(null);
          return;
        }
        if (iconTarget) {
          setIconTarget(null);
          return;
        }
        if (memoryOpen) {
          setMemoryOpen(false);
          return;
        }
        if (closedNotesOpen) {
          setClosedNotesOpen(false);
          return;
        }
        if (sessionsOpen) {
          setSessionsOpen(false);
          return;
        }
        if (vaultOpen) {
          setVaultOpen(false);
          return;
        }
        if (settingsOpen) {
          setSettingsOpen(false);
          return;
        }
        if (downloadsOpen) {
          setDownloadsOpen(false);
          return;
        }
      }
      if (!(e.ctrlKey || e.metaKey)) return;
      const key = e.key.toLowerCase();
      if (key === 't') {
        e.preventDefault();
        handleNewTab();
      } else if (key === 'w') {
        e.preventDefault();
        if (activeTab && !activeTab.pinned) {
          handleCloseTab(activeTab.id);
        }
      } else if (key === 'l') {
        e.preventDefault();
        if (activeTab?.kind !== 'web' || !activeWorkspace) return;
        if (!showLocationBar) {
          pendingFocusUrlRef.current = true;
          setWorkspaceLocationBar(activeWorkspace.id, true);
        } else {
          urlInputRef.current?.focus();
          urlInputRef.current?.select();
        }
      } else if (key === 'y' && e.shiftKey) {
        e.preventDefault();
        setVaultOpen((v) => !v);
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [
    activeTab,
    activeWorkspace,
    closedNotesOpen,
    downloadsOpen,
    handleCloseTab,
    handleNewTab,
    iconTarget,
    memoryOpen,
    promptModal,
    sessionsOpen,
    setWorkspaceLocationBar,
    settingsOpen,
    showLocationBar,
    vaultOpen,
  ]);

  if (!appState || !activeWorkspace) {
    return (
      <div className="app-frame">
      {isWindows && <TitleBar workspace={null} />}
      <div
        style={{
          flex: 1,
          display: 'flex',
          flexDirection: 'column',
          alignItems: 'center',
          justifyContent: 'center',
          gap: 12,
          padding: 24,
          color: 'var(--text-secondary)',
        }}
      >
        {loadError ? (
          <>
            <div className="error-banner" style={{ maxWidth: 460 }}>
              Failed to load SiteSangam state: {loadError}
            </div>
            <button type="button" className="primary-btn" onClick={loadInitialState}>
              Retry
            </button>
          </>
        ) : (
          'Loading SiteSangam...'
        )}
      </div>
      </div>
    );
  }

  const activeHost = siteHost(activeTab?.url ?? '');
  const adsAllowedHere = appState.settings.adAllowedSites.some((s) => hostCovers(s, activeHost));
  const toggleAdsForSite = () => {
    const sites = appState.settings.adAllowedSites;
    scheduleSave({
      ...appState,
      settings: {
        ...appState.settings,
        adAllowedSites: adsAllowedHere
          ? sites.filter((s) => !hostCovers(s, activeHost))
          : [...sites, activeHost],
      },
    });
  };

  return (
    <div className="app-frame">
    {isWindows && (
      <TitleBar
        workspace={activeWorkspace}
        workspaces={windowWorkspaceId ? undefined : appState.workspaces}
        railWidth={windowWorkspaceId ? undefined : railWidth}
        activeWorkspaceId={activeWorkspace.id}
        windowedIds={windowedIds}
        onSelectWorkspace={windowWorkspaceId ? undefined : handleSelectWorkspace}
        onCreateWorkspace={
          windowWorkspaceId
            ? undefined
            : () =>
                openPrompt({
                  kind: 'new-workspace',
                  initialValue: nextDefaultWorkspaceName(appState.workspaces),
                })
        }
        onWorkspaceContextMenu={windowWorkspaceId ? undefined : handleWorkspaceContextMenu}
        notice={notice}
      />
    )}
    {!isWindows && notice && (
      <div className="floating-notice" role="status">
        {notice}
      </div>
    )}
    <div className="app-layout">
      {!windowWorkspaceId && (
        <WorkspaceSidebar
          width={railWidth}
          isResizing={isResizingRail}
          onResizeStart={handleRailResizeStart}
          onResizeReset={handleRailResizeReset}
          workspaces={appState.workspaces}
          sessions={appState.sessions}
          tabs={appState.tabs}
          activeWorkspaceId={activeWorkspace.id}
          windowedIds={windowedIds}
          vaultUnlocked={vaultStatus.unlocked}
          closedNotesCount={(appState.closedNotes ?? []).length}
          errorToast={errorToast}
          onDismissError={() => setErrorToast(null)}
          onSelectWorkspace={handleSelectWorkspace}
          onCreateWorkspace={
            isWindows
              ? undefined
              : () =>
                  openPrompt({
                    kind: 'new-workspace',
                    initialValue: nextDefaultWorkspaceName(appState.workspaces),
                  })
          }
          onWorkspaceContextMenu={handleWorkspaceContextMenu}
          onOpenSessions={() => setSessionsOpen(true)}
          onOpenMemory={() => setMemoryOpen(true)}
          onOpenVault={() => {
            void siteSangamApi.vault.status().then(setVaultStatus);
            setVaultOpen(true);
          }}
          onOpenClosedNotes={() => setClosedNotesOpen(true)}
          onOpenSettings={() => setSettingsOpen(true)}
        />
      )}

      <main className="main-column">
        <TabBar
          tabs={workspaceTabs}
          activeTabId={activeTab?.id ?? null}
          workspaceDefaultSessionId={activeWorkspace.defaultSessionId}
          sessions={appState.sessions}
          onSelectTab={handleSelectTab}
          onReturnToPinned={(tab) => void handleReturnToPinned(tab)}
          onRenameTab={(tab) =>
            openPrompt({ kind: 'rename-tab', tabId: tab.id, initialValue: tab.title })
          }
          onCloseTab={(id) => handleCloseTab(id)}
          onNewTab={handleNewTab}
          onReorderTab={handleReorderTab}
          onTabContextMenu={handleTabContextMenu}
          onShowTabList={(x, y, items) => setCtxMenu({ x, y, items })}
          poppedTabIds={poppedTabIds}
        >
        {activeTab && activeTab.kind === 'web' && (
          <div className="tab-actions">
            <button
              type="button"
              className={`toolbar-pill-btn icon-only ${showLocationBar ? 'active' : ''}`}
              aria-label={showLocationBar ? 'Hide Location Bar' : 'Show Location Bar'}
              aria-pressed={showLocationBar}
              onClick={() => setWorkspaceLocationBar(activeWorkspace.id, !showLocationBar)}
              title={
                showLocationBar
                  ? 'Hide location bar for this workspace (Ctrl/Cmd+L)'
                  : 'Show location bar below tabs for this workspace (Ctrl/Cmd+L)'
              }
            >
              <TextCursorInput size={13} strokeWidth={2} />
            </button>

            <button
              type="button"
              className="icon-btn"
              title={
                poppedTabIds.has(activeTab.id)
                  ? 'Bring this tab back'
                  : 'Pop out into its own window, to share just this page'
              }
              aria-label="Pop out tab"
              aria-pressed={poppedTabIds.has(activeTab.id)}
              disabled={!activeTab.url.trim()}
              onClick={() => {
                if (poppedTabIds.has(activeTab.id)) {
                  void siteSangamApi.dockTab(activeTab.id).catch(showError);
                } else {
                  handlePopOutTab(activeTab);
                }
              }}
            >
              <PictureInPicture2 size={15} strokeWidth={2} />
            </button>

            <button
              type="button"
              className="session-chip"
              onClick={(e) => handleSessionChipMenu(e, activeTab)}
              title="Tab Session Profile — click to change or isolate"
            >
              <span
                className="session-dot"
                style={{ background: activeSession?.color ?? 'var(--accent)' }}
              />
              <span className="session-chip-label">{activeSession?.name ?? 'Session'}</span>
            </button>

            <button
              type="button"
              className={`toolbar-pill-btn icon-only ${activeTab.keepAwake ? 'active' : ''}`}
              aria-label="Keep tab awake"
              aria-pressed={activeTab.keepAwake}
              onClick={() => {
                scheduleSave({
                  ...appState,
                  tabs: appState.tabs.map((t) =>
                    t.id === activeTab.id ? { ...t, keepAwake: !t.keepAwake } : t
                  ),
                });
              }}
              title={
                activeTab.keepAwake
                  ? 'Keep Awake enabled (click to allow auto-hibernation)'
                  : appState.settings.hibernateMinutes > 0
                    ? `Auto-hibernates after ${appState.settings.hibernateMinutes}m in background`
                    : 'Auto-hibernation is off (change in Settings)'
              }
            >
              {activeTab.keepAwake ? (
                <Coffee size={13} strokeWidth={2} />
              ) : (
                <Moon size={13} strokeWidth={2} />
              )}
            </button>

            {appState.settings.blockAds && activeHost && (
              <button
                type="button"
                className={`toolbar-pill-btn icon-only ${adsAllowedHere ? '' : 'active'}`}
                aria-label="Block ads on this site"
                aria-pressed={!adsAllowedHere}
                onClick={toggleAdsForSite}
                title={
                  adsAllowedHere
                    ? `Ads are allowed on ${activeHost} (click to block them)`
                    : `Blocking ads on ${activeHost} (click if the site misbehaves)`
                }
              >
                {adsAllowedHere ? (
                  <ShieldOff size={13} strokeWidth={2} />
                ) : (
                  <ShieldCheck size={13} strokeWidth={2} />
                )}
              </button>
            )}

            <button
              type="button"
              className={`toolbar-pill-btn icon-only ${vaultStatus.unlocked ? 'active' : ''}`}
              aria-label="Password vault"
              onClick={() => {
                void siteSangamApi.vault.status().then(setVaultStatus);
                setVaultOpen(true);
              }}
              title="Vault: fill or manage passwords (Ctrl/Cmd+Shift+Y)"
            >
              <Shield size={13} strokeWidth={2} />
            </button>
          </div>
        )}
        {activeTab?.kind === 'note' && <div className="nav-toolbar" ref={setNoteHeaderSlot} />}
        <DownloadShelf
          items={downloads}
          onDismiss={dismissDownload}
          onReveal={(path) => void siteSangamApi.revealDownload(path).catch(showError)}
          onOpen={(path) => void siteSangamApi.openDownload(path).catch(showError)}
          onCancel={(id) => void siteSangamApi.cancelDownload(id).catch(showError)}
          onOpenHistory={() => setDownloadsOpen(true)}
        />
        </TabBar>

        {showLocationBar && activeTab && activeTab.kind === 'web' && (
          <div className="location-bar">
            <form
              className="url-form"
              onClick={() => {
                if (!urlFocused) {
                  urlInputRef.current?.focus();
                }
              }}
              onSubmit={(e) => {
                e.preventDefault();
                if (urlInput.trim()) {
                  urlInputRef.current?.blur();
                  void handleNavigateTab(activeTab.id, urlInput);
                }
              }}
            >
              {activeTab.url.startsWith('https://') && (
                <Lock size={12} style={{ color: 'var(--success)', flexShrink: 0 }} />
              )}
              <input
                ref={urlInputRef}
                type="text"
                className="url-input"
                value={urlInput}
                readOnly={!urlFocused}
                onFocus={(e) => {
                  urlFocusedRef.current = true;
                  setUrlFocused(true);
                  const input = e.currentTarget;
                  window.requestAnimationFrame(() => input.select());
                }}
                onBlur={() => {
                  urlFocusedRef.current = false;
                  setUrlFocused(false);
                }}
                onChange={(e) => setUrlInput(e.target.value)}
                placeholder="Click to enter URL or search..."
                title={urlFocused ? undefined : 'Click to edit URL (Ctrl/Cmd+L)'}
              />
            </form>
          </div>
        )}

        {/* The main window shows errors in its sidebar. */}
        {windowWorkspaceId && errorToast && (
          <button
            type="button"
            className="error-banner"
            style={{ margin: 8, textAlign: 'left' }}
            title="Dismiss"
            onClick={() => setErrorToast(null)}
          >
            {errorToast}
          </button>
        )}

        <div className="content-stage" ref={stageRef}>
          {activeTab?.kind === 'note' ? (
            <NoteView
              key={activeTab.id}
              tabId={activeTab.id}
              title={activeTab.title}
              onRenameTitle={(nextTitle) => {
                scheduleSave({
                  ...appState,
                  tabs: appState.tabs.map((t) =>
                    t.id === activeTab.id
                      ? { ...t, title: nextTitle, customTitle: true }
                      : t
                  ),
                });
              }}
              onOpenLink={(href) => handleOpenUrlInNewTab(href, activeTab.id)}
              headerSlot={noteHeaderSlot}
            />
          ) : activeTab && !activeTab.url.trim() ? (
            <NewTabView
              key={activeTab.id}
              workspaceName={activeWorkspace.name}
              session={activeSession}
              onNavigate={(query) => void handleNavigateTab(activeTab.id, query)}
              onConvertToNote={() => handleConvertToNote(activeTab.id)}
            />
          ) : activeTab && poppedTabIds.has(activeTab.id) ? (
            <div className="new-tab-stage">
              <div className="new-tab-card" style={{ maxWidth: 440, alignItems: 'center', textAlign: 'center' }}>
                <PictureInPicture2 size={28} style={{ color: 'var(--accent)' }} />
                <div>
                  <strong style={{ fontSize: 15 }}>Open in its own window</strong>
                  <p style={{ margin: '6px 0 0', color: 'var(--text-secondary)', fontSize: 12.5 }}>
                    To share only this page, pick the window named "{activeTab.title} — SiteSangam".
                    Closing that window brings the tab back here.
                  </p>
                </div>
                <div style={{ display: 'flex', gap: 8 }}>
                  <button
                    type="button"
                    className="primary-btn"
                    onClick={() => void siteSangamApi.focusPopout(activeTab.id).catch(showError)}
                  >
                    Show Window
                  </button>
                  <button
                    type="button"
                    className="secondary-btn"
                    onClick={() => void siteSangamApi.dockTab(activeTab.id).catch(showError)}
                  >
                    Bring It Back
                  </button>
                </div>
              </div>
            </div>
          ) : activeTab && activeTab.hibernated ? (
            <div className="new-tab-stage">
              <div className="new-tab-card" style={{ maxWidth: 440, alignItems: 'center', textAlign: 'center' }}>
                <Moon size={28} style={{ color: 'var(--warning)' }} />
                <div>
                  <strong style={{ fontSize: 15 }}>Tab Hibernated</strong>
                  <p style={{ margin: '6px 0 0', color: 'var(--text-secondary)', fontSize: 12.5 }}>
                    {activeTab.title} was suspended to preserve memory and CPU. Your session cookies remain intact.
                  </p>
                </div>
                <button
                  type="button"
                  className="primary-btn"
                  onClick={() => handleSelectTab(activeTab.id)}
                >
                  <Zap size={14} />
                  Wake Tab
                </button>
              </div>
            </div>
          ) : (
            <div
              style={{
                height: '100%',
                display: 'flex',
                alignItems: 'center',
                justifyContent: 'center',
                color: 'var(--text-muted)',
              }}
            >
              {hasOverlay ? 'Browser view paused while overlay is open...' : ''}
            </div>
          )}
        </div>
      </main>

      {ctxMenu && (
        <ContextMenu
          x={ctxMenu.x}
          y={ctxMenu.y}
          items={ctxMenu.items}
          onClose={() => setCtxMenu(null)}
        />
      )}

      {iconTarget && (
        <IconPickerModal
          title={iconTarget.title}
          currentIcon={iconTarget.current}
          allowResetToFavicon={iconTarget.kind === 'tab'}
          onSelect={(icon) => {
            if (iconTarget.kind === 'workspace' && icon) {
              scheduleSave({
                ...appState,
                workspaces: appState.workspaces.map((w) =>
                  w.id === iconTarget.workspaceId ? { ...w, icon } : w
                ),
              });
            } else if (iconTarget.kind === 'tab') {
              scheduleSave({
                ...appState,
                tabs: appState.tabs.map((t) =>
                  t.id === iconTarget.tabId ? { ...t, icon } : t
                ),
              });
            }
          }}
          onClose={() => setIconTarget(null)}
        />
      )}

      {settingsOpen && (
        <SettingsModal
          settings={appState.settings}
          onUpdateSettings={(settings: AppSettings) => scheduleSave({ ...appState, settings })}
          onClose={() => setSettingsOpen(false)}
        />
      )}

      {downloadsOpen && (
        <DownloadsModal
          items={downloads}
          downloadDir={appState.settings.downloadDir}
          onCancel={(id) => void siteSangamApi.cancelDownload(id).catch(showError)}
          onReveal={(path) => void siteSangamApi.revealDownload(path).catch(showError)}
          onOpen={(path) => void siteSangamApi.openDownload(path).catch(showError)}
          onRemove={removeDownload}
          onClearFinished={clearFinishedDownloads}
          onOpenSettings={() => setSettingsOpen(true)}
          onClose={() => setDownloadsOpen(false)}
        />
      )}

      {memoryOpen && (
        <MemoryModal sessions={appState.sessions} onClose={() => setMemoryOpen(false)} />
      )}

      {sessionsOpen && (
        <SessionsModal
          sessions={appState.sessions}
          workspaces={appState.workspaces}
          tabs={appState.tabs}
          onCreateSession={(name, color) => {
            const id = makeId();
            scheduleSave({
              ...appState,
              sessions: [...appState.sessions, { id, name, color }],
            });
          }}
          onRenameSession={(id, name, color) => {
            scheduleSave({
              ...appState,
              sessions: appState.sessions.map((s) =>
                s.id === id ? { ...s, name, color } : s
              ),
            });
          }}
          onDeleteSession={(id) => {
            const fallbackId = appState.sessions.find((s) => s.id !== id)?.id;
            if (!fallbackId) return;
            scheduleSave({
              ...appState,
              sessions: appState.sessions.filter((s) => s.id !== id),
              tabs: appState.tabs.map((t) =>
                t.sessionIdOverride === id ? { ...t, sessionIdOverride: null } : t
              ),
            });
          }}
          onClose={() => setSessionsOpen(false)}
        />
      )}

      {closedNotesOpen && (
        <ClosedNotesModal
          closedNotes={appState.closedNotes ?? []}
          onRestore={handleRestoreClosedNote}
          onDeletePermanent={handleDeleteClosedNote}
          onClearAll={handleClearClosedNotes}
          onClose={() => setClosedNotesOpen(false)}
        />
      )}

      {vaultOpen && (
        <VaultModal
          activeUrl={activeTab?.url ?? ''}
          hasLiveWebTab={isWebContentActive}
          status={vaultStatus}
          onStatusChange={setVaultStatus}
          onFillAndClose={() => setVaultOpen(false)}
          onClose={() => setVaultOpen(false)}
        />
      )}

      {promptModal && (
        <div
          className="modal-backdrop"
          onMouseDown={(e) => {
            if (e.target === e.currentTarget) setPromptModal(null);
          }}
        >
          <div className="modal-card" style={{ maxWidth: 420 }}>
            <div className="modal-header">
              <span>
                {promptModal.kind === 'new-workspace'
                  ? 'New Workspace'
                  : promptModal.kind === 'rename-workspace'
                    ? 'Rename Workspace'
                    : promptModal.kind === 'rename-tab'
                      ? 'Rename Tab'
                      : promptModal.kind === 'edit-tab-url'
                        ? 'Edit Tab URL'
                        : 'New Isolated Session'}
              </span>
              <button
                type="button"
                className="icon-btn"
                aria-label="Close"
                onClick={() => setPromptModal(null)}
              >
                <X size={16} />
              </button>
            </div>
            <form className="modal-body" onSubmit={submitPrompt}>
              <input
                type="text"
                className="text-input"
                value={promptValue}
                placeholder={
                  promptModal.kind === 'edit-tab-url' ? 'https://example.com' : undefined
                }
                onChange={(e) => {
                  setPromptValue(e.target.value);
                  if (promptError) setPromptError(null);
                }}
                autoFocus
              />
              {promptError && <div className="error-banner">{promptError}</div>}
              <div style={{ display: 'flex', justifyContent: 'flex-end', gap: 8 }}>
                <button
                  type="button"
                  className="secondary-btn"
                  onClick={() => setPromptModal(null)}
                >
                  Cancel
                </button>
                <button type="submit" className="primary-btn">
                  Save
                </button>
              </div>
            </form>
          </div>
        </div>
      )}
    </div>
    </div>
  );
};
