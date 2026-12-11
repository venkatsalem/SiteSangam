import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { ChevronDown, Moon, PictureInPicture2, Plus, X } from 'lucide-react';
import type { SessionProfile, TabItem } from '../../shared/types';
import type { ContextMenuItem } from './ContextMenu';
import { IconRenderer } from './IconRenderer';

interface TabBarProps {
  tabs: TabItem[];
  activeTabId: string | null;
  workspaceDefaultSessionId: string;
  sessions: SessionProfile[];
  onSelectTab: (tabId: string) => void;
  /** A pinned tab that is already showing was clicked again. */
  onReturnToPinned: (tab: TabItem) => void;
  onRenameTab: (tab: TabItem) => void;
  onCloseTab: (tabId: string) => void;
  onNewTab: () => void;
  onReorderTab: (sourceTabId: string, targetTabId: string, placeAfter: boolean) => void;
  onTabContextMenu: (e: React.MouseEvent, tab: TabItem) => void;
  /** Opens the "All tabs" menu. The app owns it so the web page is hidden while it is open;
   * the page is a native view that would otherwise cover the menu. */
  onShowTabList: (x: number, y: number, items: ContextMenuItem[]) => void;
  /** Tabs currently shown in windows of their own. */
  poppedTabIds: ReadonlySet<string>;
  /** Rendered inline after the tab strip (the address bar), so tabs and navigation share one row. */
  children?: React.ReactNode;
}

/** Writes an address the standard way, so `https://a.com` and `https://a.com/` match. */
function canonicalUrl(url: string): string {
  try {
    return new URL(url).href;
  } catch {
    return url;
  }
}

/** Whether a pinned tab has been navigated away from the page it was pinned at. */
export function isAwayFromPinned(tab: TabItem): boolean {
  if (!tab.pinned || !tab.pinnedUrl) return false;
  return canonicalUrl(tab.url) !== canonicalUrl(tab.pinnedUrl);
}

export const TabBar: React.FC<TabBarProps> = ({
  tabs,
  activeTabId,
  workspaceDefaultSessionId,
  sessions,
  onSelectTab,
  onReturnToPinned,
  onRenameTab,
  onCloseTab,
  onNewTab,
  onReorderTab,
  onTabContextMenu,
  onShowTabList,
  poppedTabIds,
  children,
}) => {
  const sessionMap = new Map(sessions.map((s) => [s.id, s]));
  const pinnedTabs = tabs.filter((t) => t.pinned);
  const regularTabs = tabs.filter((t) => !t.pinned);
  const activeTabRef = useRef<HTMLDivElement | null>(null);
  const stripRef = useRef<HTMLDivElement | null>(null);
  const [draggingTabId, setDraggingTabId] = useState<string | null>(null);
  const [dropIndicator, setDropIndicator] = useState<{
    tabId: string;
    position: 'before' | 'after';
  } | null>(null);
  const [overflow, setOverflow] = useState({ left: false, right: false, hidden: 0 });

  const measureOverflow = useCallback(() => {
    const el = stripRef.current;
    if (!el) return;
    const scrollable = el.scrollWidth - el.clientWidth;
    const overflowing = scrollable > 1;
    let hidden = 0;
    if (overflowing) {
      const stripRect = el.getBoundingClientRect();
      el.querySelectorAll<HTMLElement>('.tab-pill').forEach((pill) => {
        const rect = pill.getBoundingClientRect();
        if (rect.right <= stripRect.left + 1 || rect.left >= stripRect.right - 1) hidden += 1;
      });
    }
    const next = {
      left: overflowing && el.scrollLeft > 1,
      right: overflowing && el.scrollLeft < scrollable - 1,
      hidden,
    };
    setOverflow((prev) =>
      prev.left === next.left && prev.right === next.right && prev.hidden === next.hidden
        ? prev
        : next
    );
  }, []);

  const revealActiveTab = useCallback(() => {
    const strip = stripRef.current;
    const active = activeTabRef.current;
    if (!strip || !active) return;
    const stripRect = strip.getBoundingClientRect();
    const rect = active.getBoundingClientRect();
    if (rect.left < stripRect.left + 1 || rect.right > stripRect.right - 1) {
      active.scrollIntoView({ block: 'nearest', inline: 'nearest' });
    }
  }, []);

  useEffect(() => {
    const el = stripRef.current;
    if (!el) return;
    let frame = 0;
    const onScroll = () => {
      if (frame !== 0) return;
      frame = requestAnimationFrame(() => {
        frame = 0;
        measureOverflow();
      });
    };
    el.addEventListener('scroll', onScroll, { passive: true });
    const observer = new ResizeObserver(() => {
      measureOverflow();
      revealActiveTab();
    });
    observer.observe(el);
    // Tab titles/favicons change without resizing the strip, so re-measure on content changes too.
    const mutations = new MutationObserver(() => measureOverflow());
    mutations.observe(el, { childList: true, subtree: true, characterData: true });
    return () => {
      el.removeEventListener('scroll', onScroll);
      if (frame !== 0) cancelAnimationFrame(frame);
      observer.disconnect();
      mutations.disconnect();
    };
  }, [measureOverflow, revealActiveTab]);

  // Translate vertical wheel movement into horizontal tab scrolling (trackpads keep native deltaX).
  useEffect(() => {
    const el = stripRef.current;
    if (!el) return;
    const onWheel = (e: WheelEvent) => {
      if (el.scrollWidth <= el.clientWidth + 1) return;
      if (Math.abs(e.deltaY) <= Math.abs(e.deltaX)) return;
      e.preventDefault();
      el.scrollLeft += e.deltaY;
    };
    el.addEventListener('wheel', onWheel, { passive: false });
    return () => el.removeEventListener('wheel', onWheel);
  }, []);

  useEffect(() => {
    measureOverflow();
  }, [measureOverflow, tabs.length]);

  useEffect(() => {
    revealActiveTab();
  }, [activeTabId, revealActiveTab]);

  const tabMenuItems = useMemo<ContextMenuItem[]>(() => {
    const build = (tab: TabItem, sectionTitle?: string): ContextMenuItem => ({
      id: tab.id,
      label: `${tab.title || (tab.kind === 'note' ? 'Untitled Note' : 'New Tab')}${
        tab.hibernated ? ' · sleeping' : ''
      }`,
      checked: tab.id === activeTabId,
      sectionTitle,
      onSelect: () => onSelectTab(tab.id),
    });
    const pinned = tabs.filter((tab) => tab.pinned);
    const regular = tabs.filter((tab) => !tab.pinned);
    return [
      ...pinned.map((tab, i) => build(tab, i === 0 ? 'Pinned' : undefined)),
      ...regular.map((tab, i) =>
        build(tab, i === 0 ? (pinned.length > 0 ? 'Tabs' : undefined) : undefined)
      ),
    ];
  }, [activeTabId, onSelectTab, tabs]);

  const clearDrag = () => {
    setDraggingTabId(null);
    setDropIndicator(null);
  };

  const renderTab = (tab: TabItem) => {
    const isActive = tab.id === activeTabId;
    const isDragging = tab.id === draggingTabId;
    const isDropBefore = dropIndicator?.tabId === tab.id && dropIndicator.position === 'before';
    const isDropAfter = dropIndicator?.tabId === tab.id && dropIndicator.position === 'after';
    const effectiveSession = sessionMap.get(tab.sessionIdOverride ?? workspaceDefaultSessionId);
    const awayFromPinned = isAwayFromPinned(tab);

    return (
      <div
        key={tab.id}
        ref={isActive ? activeTabRef : undefined}
        role="tab"
        aria-selected={isActive}
        draggable
        className={`tab-pill ${tab.pinned ? 'pinned' : ''} ${isActive ? 'active' : ''} ${
          tab.hibernated ? 'hibernated' : ''
        } ${isDragging ? 'dragging' : ''} ${isDropBefore ? 'drop-before' : ''} ${
          isDropAfter ? 'drop-after' : ''
        }`}
        onDragStart={(e) => {
          setDraggingTabId(tab.id);
          e.dataTransfer.effectAllowed = 'move';
          e.dataTransfer.setData('text/plain', tab.id);
        }}
        onDragOver={(e) => {
          const sourceId = draggingTabId;
          if (!sourceId || sourceId === tab.id) return;
          const draggedTab = tabs.find((t) => t.id === sourceId);
          if (!draggedTab || draggedTab.pinned !== tab.pinned) return;
          e.preventDefault();
          e.dataTransfer.dropEffect = 'move';
          const rect = e.currentTarget.getBoundingClientRect();
          const position = e.clientX >= rect.left + rect.width / 2 ? 'after' : 'before';
          setDropIndicator((prev) =>
            prev?.tabId === tab.id && prev.position === position ? prev : { tabId: tab.id, position }
          );
        }}
        onDragLeave={(e) => {
          if (e.currentTarget.contains(e.relatedTarget as Node | null)) return;
          setDropIndicator((prev) => (prev?.tabId === tab.id ? null : prev));
        }}
        onDrop={(e) => {
          e.preventDefault();
          const sourceId = draggingTabId || e.dataTransfer.getData('text/plain');
          const rect = e.currentTarget.getBoundingClientRect();
          const placeAfter = e.clientX >= rect.left + rect.width / 2;
          clearDrag();
          if (sourceId && sourceId !== tab.id) {
            onReorderTab(sourceId, tab.id, placeAfter);
          }
        }}
        onDragEnd={clearDrag}
        onClick={() => (isActive && awayFromPinned ? onReturnToPinned(tab) : onSelectTab(tab.id))}
        onDoubleClick={() => onRenameTab(tab)}
        onMouseDown={(e) => {
          if (e.button === 1 && !tab.pinned) {
            e.preventDefault();
            onCloseTab(tab.id);
          }
        }}
        onContextMenu={(e) => {
          e.preventDefault();
          onTabContextMenu(e, tab);
        }}
        title={`${tab.title}${
          effectiveSession ? ` • Session: ${effectiveSession.name}` : ''
        }${tab.hibernated ? ' (Hibernated — click to wake)' : ''}${
          isActive && awayFromPinned ? ' — click to go back to the pinned page' : ''
        }`}
      >
        <IconRenderer
          icon={tab.icon}
          faviconUrl={tab.faviconUrl}
          tabUrl={tab.url}
          fallbackKind={tab.kind === 'note' ? 'note' : 'web'}
          size={15}
        />
        <span className="tab-title">
          {tab.title || (tab.kind === 'note' ? 'Untitled Note' : 'New Tab')}
        </span>
        {poppedTabIds.has(tab.id) && (
          <PictureInPicture2 size={11} style={{ color: 'var(--accent)', flexShrink: 0 }} />
        )}
        {tab.hibernated && (
          <Moon
            size={11}
            className="tab-hibernated-icon"
            style={{ color: 'var(--warning)', flexShrink: 0 }}
          />
        )}
        {!tab.pinned && (
          <button
            type="button"
            className="tab-close-btn"
            title="Close Tab"
            onClick={(e) => {
              e.stopPropagation();
              onCloseTab(tab.id);
            }}
          >
            <X size={13} strokeWidth={2.2} />
          </button>
        )}
      </div>
    );
  };

  return (
    <div className="tab-bar" role="tablist">
      <div
        ref={stripRef}
        className={`tab-strip ${overflow.left ? 'overflow-left' : ''} ${
          overflow.right ? 'overflow-right' : ''
        }`}
        onDragOver={(e) => {
          const el = stripRef.current;
          if (!el || draggingTabId === null) return;
          const rect = el.getBoundingClientRect();
          const edge = 36;
          if (e.clientX < rect.left + edge) el.scrollLeft -= 14;
          else if (e.clientX > rect.right - edge) el.scrollLeft += 14;
        }}
      >
        {pinnedTabs.map(renderTab)}
        {pinnedTabs.length > 0 && regularTabs.length > 0 && <div className="tab-divider" />}
        {regularTabs.map(renderTab)}
      </div>
      <button
        type="button"
        className="icon-btn"
        title="New Tab (Ctrl/Cmd+T)"
        aria-label="New Tab"
        onClick={onNewTab}
      >
        <Plus size={16} strokeWidth={2} />
      </button>
      <button
        type="button"
        className="icon-btn tab-overflow-btn"
        title={`All tabs${overflow.hidden > 0 ? ` — ${overflow.hidden} hidden` : ''}`}
        aria-label="All tabs"
        aria-haspopup="menu"
        onClick={(e) => {
          const rect = e.currentTarget.getBoundingClientRect();
          onShowTabList(Math.round(rect.left), Math.round(rect.bottom + 4), tabMenuItems);
        }}
      >
        <ChevronDown size={15} strokeWidth={2.2} />
      </button>
      {children}
    </div>
  );
};
