import React from 'react';
import { Moon, Pin, Plus, X } from 'lucide-react';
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
  onTabContextMenu: (e: React.MouseEvent, tab: TabItem) => void;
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
  onTabContextMenu,
}) => {
  const sessionMap = new Map(sessions.map((s) => [s.id, s]));
  const pinnedTabs = tabs.filter((t) => t.pinned);
  const regularTabs = tabs.filter((t) => !t.pinned);

  const renderTab = (tab: TabItem) => {
    const isActive = tab.id === activeTabId;
    const isCustomSession =
      Boolean(tab.sessionIdOverride) && tab.sessionIdOverride !== workspaceDefaultSessionId;
    const effectiveSession = sessionMap.get(tab.sessionIdOverride ?? workspaceDefaultSessionId);

    return (
      <div
        key={tab.id}
        role="tab"
        aria-selected={isActive}
        className={`tab-pill ${tab.pinned ? 'pinned' : ''} ${isActive ? 'active' : ''} ${
          tab.hibernated ? 'hibernated' : ''
        }`}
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
        {tab.pinned && <Pin size={12} strokeWidth={2} style={{ color: 'var(--accent)', flexShrink: 0 }} />}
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
        {isCustomSession && effectiveSession && (
          <span
            className="session-dot"
            style={{ background: effectiveSession.color }}
            title={`Isolated session: ${effectiveSession.name}`}
          />
        )}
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
      {pinnedTabs.map(renderTab)}
      {pinnedTabs.length > 0 && regularTabs.length > 0 && <div className="tab-divider" />}
      {regularTabs.map(renderTab)}
      <button
        type="button"
        className="icon-btn"
        title="New Tab (Ctrl/Cmd+T)"
        onClick={onNewTab}
      >
        <Plus size={16} strokeWidth={2} />
      </button>
    </div>
  );
};
