import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  ArrowLeft,
  ArrowRight,
  Coffee,
  FileText,
  Lock,
  Moon,
  RotateCw,
  Shield,
  Zap,
} from 'lucide-react';
import type {
  AppSettings,
  AppStatePayload,
  IconSpec,
  SessionProfile,
  TabItem,
  VaultStatus,
  Workspace,
} from '../shared/types';
import { ContextMenu, type ContextMenuItem } from './components/ContextMenu';
import { IconPickerModal } from './components/IconPickerModal';
import { NewTabView } from './components/NewTabView';
import { NoteView } from './components/NoteView';
import { SettingsModal } from './components/SettingsModal';
import { TabBar } from './components/TabBar';
import { VaultModal } from './components/VaultModal';
import { WorkspaceSidebar } from './components/WorkspaceSidebar';
import { installShellZoomShortcuts, siteSangamApi } from './lib/siteSangamApi';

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

type PromptModalState =
  | { kind: 'new-workspace'; initialValue: string }
  | { kind: 'rename-workspace'; workspaceId: string; initialValue: string }
  | { kind: 'rename-tab'; tabId: string; initialValue: string }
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

export const App: React.FC = () => {
  const [appState, setAppState] = useState<AppStatePayload | null>(null);
  const latestStateRef = useRef<AppStatePayload | null>(null);
  const [urlInput, setUrlInput] = useState('');
  const [wakeCounter, setWakeCounter] = useState(0);
  const [systemDark, setSystemDark] = useState(() =>
    window.matchMedia('(prefers-color-scheme: dark)').matches
  );
  const [vaultStatus, setVaultStatus] = useState<VaultStatus>({
    exists: false,
    unlocked: false,
    autoLockMinutes: 5,
  });

  const [vaultOpen, setVaultOpen] = useState(false);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [iconTarget, setIconTarget] = useState<IconTarget>(null);
  const [promptModal, setPromptModal] = useState<PromptModalState>(null);
  const [promptValue, setPromptValue] = useState('');
  const [ctxMenu, setCtxMenu] = useState<{
    x: number;
    y: number;
    items: ContextMenuItem[];
  } | null>(null);
  const [errorToast, setErrorToast] = useState<string | null>(null);

  const stageRef = useRef<HTMLDivElement | null>(null);
  const urlInputRef = useRef<HTMLInputElement | null>(null);
  const saveTimerRef = useRef<number | null>(null);

  useEffect(() => {
    latestStateRef.current = appState;
  }, [appState]);

  const showError = useCallback((err: unknown) => {
    const msg = err instanceof Error ? err.message : String(err);
    setErrorToast(msg);
    window.setTimeout(() => setErrorToast(null), 4000);
  }, []);

  const scheduleSave = useCallback((next: AppStatePayload) => {
    latestStateRef.current = next;
    setAppState(next);
    if (saveTimerRef.current !== null) {
      window.clearTimeout(saveTimerRef.current);
    }
    saveTimerRef.current = window.setTimeout(() => {
      const snapshot = latestStateRef.current;
      if (snapshot) {
        void siteSangamApi.saveAppState(snapshot).catch(() => {});
      }
    }, 100);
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
      })
      .catch(() => {});
  }, []);

  // Load initial state, vault status, and zoom shortcuts
  useEffect(() => {
    installShellZoomShortcuts(() => {
      window.requestAnimationFrame(pushStageBounds);
      window.setTimeout(pushStageBounds, 60);
    });
    void siteSangamApi.loadAppState().then(setAppState).catch(showError);
    void siteSangamApi.vault.status().then(setVaultStatus).catch(() => {});
  }, [pushStageBounds, showError]);

  // System dark-mode watcher
  useEffect(() => {
    const mq = window.matchMedia('(prefers-color-scheme: dark)');
    const onChange = (e: MediaQueryListEvent) => setSystemDark(e.matches);
    mq.addEventListener('change', onChange);
    return () => mq.removeEventListener('change', onChange);
  }, []);

  const themePreference = appState?.settings.theme ?? 'system';
  const resolvedTheme =
    themePreference === 'system' ? (systemDark ? 'dark' : 'light') : themePreference;

  useEffect(() => {
    document.documentElement.setAttribute('data-theme', resolvedTheme);
    void siteSangamApi.setThemeSource(themePreference).catch(() => {});
  }, [resolvedTheme, themePreference]);

  // Subscribe to backend events (navigation, title, hibernation, popups, window restore, vault lock)
  useEffect(() => {
    const unsubNav = siteSangamApi.onTabNavigated((ev) => {
      persistFunctional((prev) => ({
        ...prev,
        tabs: prev.tabs.map((t) => {
          if (t.id !== ev.tabId) return t;
          const nextTitle =
            !t.title || t.title === 'New Tab' || t.title.includes('.')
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
      persistFunctional((prev) => ({
        ...prev,
        tabs: prev.tabs.map((t) => (t.id === ev.tabId ? { ...t, title: ev.title } : t)),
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
      persistFunctional((prev) => {
        const sourceTab = prev.tabs.find((t) => t.id === ev.sourceTabId);
        const targetWsId = sourceTab?.workspaceId ?? prev.activeWorkspaceId;
        const newId = makeId();
        const created: TabItem = {
          id: newId,
          workspaceId: targetWsId,
          kind: 'web',
          url: ev.url,
          title: defaultTitleFromUrl(ev.url),
          pinned: false,
          sessionIdOverride: sourceTab?.sessionIdOverride ?? null,
          icon: null,
          keepAwake: false,
          hibernated: false,
          faviconUrl: null,
        };
        return {
          ...prev,
          activeWorkspaceId: targetWsId,
          tabs: [...prev.tabs, created],
          workspaces: prev.workspaces.map((w) =>
            w.id === targetWsId ? { ...w, activeTabId: newId } : w
          ),
        };
      });
      setWakeCounter((c) => c + 1);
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

    return () => {
      if (restoreRafId !== null) window.cancelAnimationFrame(restoreRafId);
      if (restoreTimerId !== null) window.clearTimeout(restoreTimerId);
      unsubNav();
      unsubTitle();
      unsubHib();
      unsubNewTab();
      unsubRestored();
      unsubLock();
    };
  }, [persistFunctional, pushStageBounds]);

  const activeWorkspace = useMemo(() => {
    if (!appState) return null;
    return (
      appState.workspaces.find((w) => w.id === appState.activeWorkspaceId) ??
      appState.workspaces[0] ??
      null
    );
  }, [appState]);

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
  }, [appState !== null, activeTab?.kind, pushStageBounds]);

  // Hide child WebViews whenever UI overlays (modals, menus, notes, blank tabs) occupy the stage
  const isWebContentActive =
    Boolean(activeTab) &&
    activeTab!.kind === 'web' &&
    activeTab!.url.trim().length > 0 &&
    !activeTab!.hibernated;
  const hasOverlay =
    vaultOpen || settingsOpen || iconTarget !== null || promptModal !== null || ctxMenu !== null;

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

  const handleSelectWorkspace = (wsId: string) => {
    if (!appState) return;
    scheduleSave({ ...appState, activeWorkspaceId: wsId });
    setWakeCounter((c) => c + 1);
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

  const handleCloseTab = useCallback(
    (tabId: string, forcePinned = false) => {
      if (!appState || !activeWorkspace) return;
      const target = appState.tabs.find((t) => t.id === tabId);
      if (!target) return;
      if (target.pinned && !forcePinned) return;

      if (target.kind === 'note') {
        void siteSangamApi.deleteNote(tabId).catch(() => {});
      }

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
      });
    },
    [appState, activeWorkspace, scheduleSave]
  );

  const handleNavigateTab = async (tabId: string, rawUrl: string) => {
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
  };

  const submitPrompt = (e: React.FormEvent) => {
    e.preventDefault();
    if (!appState || !promptModal) return;
    const val = promptValue.trim();
    if (!val) return;

    if (promptModal.kind === 'new-workspace') {
      const wsId = makeId();
      const tabId = makeId();
      const defaultSess = appState.sessions[0].id;
      const newWs: Workspace = {
        id: wsId,
        name: val,
        defaultSessionId: defaultSess,
        icon: { kind: 'lucide', value: 'Briefcase' },
        activeTabId: tabId,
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
          t.id === promptModal.tabId ? { ...t, title: val } : t
        ),
      });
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

  const handleWorkspaceContextMenu = (e: React.MouseEvent, ws: Workspace) => {
    if (!appState) return;
    const items: ContextMenuItem[] = [
      {
        id: 'ws-rename',
        label: 'Rename Workspace...',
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
      ...appState.sessions.map((sess, idx) => ({
        id: `ws-sess-${sess.id}`,
        label: sess.name,
        checked: ws.defaultSessionId === sess.id,
        separatorBefore: idx === 0,
        sectionTitle: idx === 0 ? 'Default Session' : undefined,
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
    ];

    if (appState.workspaces.length > 1) {
      items.push({
        id: 'ws-delete',
        label: 'Delete Workspace',
        danger: true,
        separatorBefore: true,
        onSelect: () => {
          const remainingWs = appState.workspaces.filter((w) => w.id !== ws.id);
          const removedTabs = appState.tabs.filter((t) => t.workspaceId === ws.id);
          for (const rt of removedTabs) {
            if (rt.kind === 'note') void siteSangamApi.deleteNote(rt.id).catch(() => {});
          }
          const remainingTabs = appState.tabs.filter((t) => t.workspaceId !== ws.id);
          const nextActiveWs =
            appState.activeWorkspaceId === ws.id ? remainingWs[0].id : appState.activeWorkspaceId;
          scheduleSave({
            ...appState,
            activeWorkspaceId: nextActiveWs,
            workspaces: remainingWs,
            tabs: remainingTabs,
          });
        },
      });
    }

    setCtxMenu({ x: e.clientX, y: e.clientY, items });
  };

  const handleTabContextMenu = (e: React.MouseEvent, tab: TabItem) => {
    if (!appState || !activeWorkspace) return;
    const effectiveSessionId = tab.sessionIdOverride ?? activeWorkspace.defaultSessionId;

    const items: ContextMenuItem[] = [
      {
        id: 'tab-pin',
        label: tab.pinned ? 'Unpin Tab' : 'Pin Tab',
        checked: tab.pinned,
        onSelect: () => {
          scheduleSave({
            ...appState,
            tabs: appState.tabs.map((t) =>
              t.id === tab.id ? { ...t, pinned: !t.pinned } : t
            ),
          });
        },
      },
      {
        id: 'tab-rename',
        label: 'Rename Tab...',
        onSelect: () =>
          openPrompt({ kind: 'rename-tab', tabId: tab.id, initialValue: tab.title }),
      },
      {
        id: 'tab-icon',
        label: 'Change Icon...',
        onSelect: () =>
          setIconTarget({
            kind: 'tab',
            tabId: tab.id,
            title: `Tab Icon — ${tab.title || 'Tab'}`,
            current: tab.icon,
          }),
      },
      ...(tab.kind === 'web'
        ? [
            {
              id: 'tab-duplicate',
              label: 'Duplicate Tab',
              onSelect: () => {
                const dupId = makeId();
                const copy: TabItem = {
                  ...tab,
                  id: dupId,
                  pinned: false,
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
            {
              id: 'tab-convert-note',
              label: 'Convert to Markdown Note',
              onSelect: () => handleConvertToNote(tab.id),
            },
            ...(tab.url.trim().length > 0
              ? [
                  {
                    id: 'tab-hibernate',
                    label: tab.hibernated ? 'Wake Tab' : 'Hibernate Tab Now',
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
                    label: 'Never Auto-Hibernate This Tab',
                    checked: tab.keepAwake,
                    onSelect: () => {
                      scheduleSave({
                        ...appState,
                        tabs: appState.tabs.map((t) =>
                          t.id === tab.id ? { ...t, keepAwake: !t.keepAwake } : t
                        ),
                      });
                    },
                  },
                ]
              : []),
          ]
        : []),
      {
        id: 'tab-sess-default',
        label: 'Use Workspace Default Session',
        checked: tab.sessionIdOverride === null,
        separatorBefore: true,
        sectionTitle: 'Tab Session',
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
        label: '+ New Isolated Session for Tab...',
        onSelect: () =>
          openPrompt({
            kind: 'new-session-for-tab',
            tabId: tab.id,
            initialValue: `${tab.title || 'Isolated'} Session`,
          }),
      },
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
          for (const rem of toRemove) {
            if (rem.kind === 'note') void siteSangamApi.deleteNote(rem.id).catch(() => {});
          }
          const removeIds = new Set(toRemove.map((t) => t.id));
          scheduleSave({
            ...appState,
            tabs: appState.tabs.filter((t) => !removeIds.has(t.id)),
            workspaces: appState.workspaces.map((w) =>
              w.id === tab.workspaceId ? { ...w, activeTabId: tab.id } : w
            ),
          });
        },
      },
    ];

    setCtxMenu({ x: e.clientX, y: e.clientY, items });
  };

  // Global keyboard shortcuts
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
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
        urlInputRef.current?.focus();
        urlInputRef.current?.select();
      } else if (key === 'y' && e.shiftKey) {
        e.preventDefault();
        setVaultOpen((v) => !v);
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [activeTab, handleCloseTab, handleNewTab]);

  if (!appState || !activeWorkspace) {
    return (
      <div
        style={{
          height: '100%',
          display: 'flex',
          alignItems: 'center',
          justifyContent: 'center',
          color: 'var(--text-secondary)',
        }}
      >
        Loading SiteSangam...
      </div>
    );
  }

  return (
    <div className="app-layout">
      <WorkspaceSidebar
        workspaces={appState.workspaces}
        sessions={appState.sessions}
        tabs={appState.tabs}
        activeWorkspaceId={activeWorkspace.id}
        vaultUnlocked={vaultStatus.unlocked}
        onSelectWorkspace={handleSelectWorkspace}
        onCreateWorkspace={() => openPrompt({ kind: 'new-workspace', initialValue: 'Work' })}
        onWorkspaceContextMenu={handleWorkspaceContextMenu}
        onOpenVault={() => {
          void siteSangamApi.vault.status().then(setVaultStatus);
          setVaultOpen(true);
        }}
        onOpenSettings={() => setSettingsOpen(true)}
      />

      <main className="main-column">
        <TabBar
          tabs={workspaceTabs}
          activeTabId={activeTab?.id ?? null}
          workspaceDefaultSessionId={activeWorkspace.defaultSessionId}
          sessions={appState.sessions}
          onSelectTab={handleSelectTab}
          onRenameTab={(tab) =>
            openPrompt({ kind: 'rename-tab', tabId: tab.id, initialValue: tab.title })
          }
          onCloseTab={(id) => handleCloseTab(id)}
          onNewTab={handleNewTab}
          onTabContextMenu={handleTabContextMenu}
        />

        {activeTab && (
          <div className="nav-toolbar">
            {activeTab.kind === 'web' ? (
              <>
                <button
                  type="button"
                  className="icon-btn"
                  title="Back"
                  disabled={!isWebContentActive}
                  onClick={() => void siteSangamApi.tabGoBack(activeTab.id)}
                >
                  <ArrowLeft size={15} strokeWidth={2} />
                </button>
                <button
                  type="button"
                  className="icon-btn"
                  title="Forward"
                  disabled={!isWebContentActive}
                  onClick={() => void siteSangamApi.tabGoForward(activeTab.id)}
                >
                  <ArrowRight size={15} strokeWidth={2} />
                </button>
                <button
                  type="button"
                  className="icon-btn"
                  title="Reload"
                  disabled={!isWebContentActive}
                  onClick={() => void siteSangamApi.tabReload(activeTab.id)}
                >
                  <RotateCw size={14} strokeWidth={2} />
                </button>

                <form
                  className="url-form"
                  onSubmit={(e) => {
                    e.preventDefault();
                    if (urlInput.trim()) {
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
                    onChange={(e) => setUrlInput(e.target.value)}
                    placeholder="Enter URL or search DuckDuckGo..."
                  />
                </form>

                {!activeTab.url && (
                  <button
                    type="button"
                    className="toolbar-pill-btn"
                    onClick={() => handleConvertToNote(activeTab.id)}
                    title="Convert this tab to a Markdown Note"
                  >
                    <FileText size={13} strokeWidth={2} />
                    To Note
                  </button>
                )}

                <button
                  type="button"
                  className="session-chip"
                  onClick={(e) => {
                    const rect = e.currentTarget.getBoundingClientRect();
                    const fakeEvent = {
                      clientX: rect.left,
                      clientY: rect.bottom + 4,
                    } as React.MouseEvent;
                    handleTabContextMenu(fakeEvent, activeTab);
                  }}
                  title="Tab Session Profile — click to change or isolate"
                >
                  <span
                    className="session-dot"
                    style={{ background: activeSession?.color ?? 'var(--accent)' }}
                  />
                  <span>{activeSession?.name ?? 'Session'}</span>
                  {activeTab.sessionIdOverride &&
                    activeTab.sessionIdOverride !== activeWorkspace.defaultSessionId && (
                      <span style={{ color: 'var(--accent)', fontSize: 11 }}>(Custom)</span>
                    )}
                </button>

                <button
                  type="button"
                  className={`toolbar-pill-btn ${activeTab.keepAwake ? 'active' : ''}`}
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
                      : `Auto-hibernates after ${appState.settings.hibernateMinutes}m in background`
                  }
                >
                  {activeTab.keepAwake ? <Coffee size={13} strokeWidth={2} /> : <Moon size={13} strokeWidth={2} />}
                  {activeTab.keepAwake ? 'Awake' : `${appState.settings.hibernateMinutes}m`}
                </button>

                <button
                  type="button"
                  className={`toolbar-pill-btn ${vaultStatus.unlocked ? 'active' : ''}`}
                  onClick={() => {
                    void siteSangamApi.vault.status().then(setVaultStatus);
                    setVaultOpen(true);
                  }}
                  title="Fill or manage passwords (Ctrl/Cmd+Shift+Y)"
                >
                  <Shield size={13} strokeWidth={2} />
                  Vault
                </button>
              </>
            ) : (
              <div
                style={{
                  display: 'flex',
                  alignItems: 'center',
                  justifyContent: 'space-between',
                  width: '100%',
                }}
              >
                <span style={{ fontSize: 12, color: 'var(--text-secondary)' }}>
                  Markdown Note Tab — opens in read-only mode by default
                </span>
                <button
                  type="button"
                  className="toolbar-pill-btn"
                  onClick={() => {
                    void siteSangamApi.vault.status().then(setVaultStatus);
                    setVaultOpen(true);
                  }}
                >
                  <Shield size={13} strokeWidth={2} />
                  Vault
                </button>
              </div>
            )}
          </div>
        )}

        <div className="content-stage" ref={stageRef}>
          {activeTab?.kind === 'note' ? (
            <NoteView
              tabId={activeTab.id}
              title={activeTab.title}
              onRenameTitle={(nextTitle) => {
                scheduleSave({
                  ...appState,
                  tabs: appState.tabs.map((t) =>
                    t.id === activeTab.id ? { ...t, title: nextTitle } : t
                  ),
                });
              }}
            />
          ) : activeTab && !activeTab.url.trim() ? (
            <NewTabView
              workspaceName={activeWorkspace.name}
              session={activeSession}
              onNavigate={(query) => void handleNavigateTab(activeTab.id, query)}
              onConvertToNote={() => handleConvertToNote(activeTab.id)}
            />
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

      {errorToast && (
        <div
          className="error-banner"
          style={{ position: 'fixed', bottom: 16, right: 16, zIndex: 3000, maxWidth: 420 }}
        >
          {errorToast}
        </div>
      )}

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
          sessions={appState.sessions}
          workspaces={appState.workspaces}
          onUpdateSettings={(settings: AppSettings) => scheduleSave({ ...appState, settings })}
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
          onClose={() => setSettingsOpen(false)}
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
        <div className="modal-backdrop" onClick={() => setPromptModal(null)}>
          <div className="modal-card" style={{ maxWidth: 420 }} onClick={(e) => e.stopPropagation()}>
            <div className="modal-header">
              <span>
                {promptModal.kind === 'new-workspace'
                  ? 'New Workspace'
                  : promptModal.kind === 'rename-workspace'
                    ? 'Rename Workspace'
                    : promptModal.kind === 'rename-tab'
                      ? 'Rename Tab'
                      : 'New Isolated Session'}
              </span>
            </div>
            <form className="modal-body" onSubmit={submitPrompt}>
              <input
                type="text"
                className="text-input"
                value={promptValue}
                onChange={(e) => setPromptValue(e.target.value)}
                autoFocus
              />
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
  );
};
