import React, { useEffect, useRef, useState } from 'react';
import { Moon, Plus, X } from 'lucide-react';
import type { SessionProfile, TabItem } from '../../shared/types';
import { IconRenderer } from './IconRenderer';

interface TabBarProps {
  tabs: TabItem[];
  activeTabId: string | null;
  workspaceDefaultSessionId: string;
  sessions: SessionProfile[];
  onSelectTab: (tabId: string) => void;
  onRenameTab: (tab: TabItem) => void;
  onCloseTab: (tabId: string) => void;
  onNewTab: () => void;
  onReorderTab: (sourceTabId: string, targetTabId: string, placeAfter: boolean) => void;
  onTabContextMenu: (e: React.MouseEvent, tab: TabItem) => void;
  /** Rendered inline after the tab strip (the address bar), so tabs and navigation share one row. */
  children?: React.ReactNode;
}

export const TabBar: React.FC<TabBarProps> = ({
  tabs,
  activeTabId,
  workspaceDefaultSessionId,
  sessions,
  onSelectTab,
  onRenameTab,
  onCloseTab,
  onNewTab,
  onReorderTab,
  onTabContextMenu,
  children,
}) => {
  const sessionMap = new Map(sessions.map((s) => [s.id, s]));
  const pinnedTabs = tabs.filter((t) => t.pinned);
  const regularTabs = tabs.filter((t) => !t.pinned);
  const activeTabRef = useRef<HTMLDivElement | null>(null);
  const [draggingTabId, setDraggingTabId] = useState<string | null>(null);
  const [dropIndicator, setDropIndicator] = useState<{
    tabId: string;
    position: 'before' | 'after';
  } | null>(null);

  useEffect(() => {
    activeTabRef.current?.scrollIntoView({ block: 'nearest', inline: 'nearest' });
  }, [activeTabId]);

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
        onClick={() => onSelectTab(tab.id)}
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
        }${tab.hibernated ? ' (Hibernated — click to wake)' : ''}`}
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
        {tab.hibernated && (
          <Moon size={11} style={{ color: 'var(--warning)', flexShrink: 0 }} />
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
      <div className="tab-strip">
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
      {children}
    </div>
  );
};
