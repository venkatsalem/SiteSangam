import React from 'react';
import { AppWindow, ArchiveRestore, Fingerprint, Plus, Settings, Shield, X } from 'lucide-react';
import type { SessionProfile, TabItem, Workspace } from '../../shared/types';
import { IconRenderer } from './IconRenderer';
import { MemoryReadout } from './MemoryUsage';

interface WorkspaceSidebarProps {
  width: number;
  isResizing: boolean;
  onResizeStart: (e: React.MouseEvent) => void;
  onResizeReset: () => void;
  workspaces: Workspace[];
  sessions: SessionProfile[];
  tabs: TabItem[];
  activeWorkspaceId: string;
  /** Workspaces currently open in windows of their own. */
  windowedIds: ReadonlySet<string>;
  vaultUnlocked: boolean;
  closedNotesCount: number;
  errorToast?: string | null;
  onDismissError?: () => void;
  onSelectWorkspace: (id: string) => void;
  onCreateWorkspace?: () => void;
  onWorkspaceContextMenu: (e: React.MouseEvent, ws: Workspace) => void;
  onOpenSessions: () => void;
  onOpenVault: () => void;
  onOpenClosedNotes: () => void;
  onOpenSettings: () => void;
  onOpenMemory: () => void;
}

export const WorkspaceSidebar: React.FC<WorkspaceSidebarProps> = ({
  width,
  isResizing,
  onResizeStart,
  onResizeReset,
  workspaces,
  sessions,
  tabs,
  activeWorkspaceId,
  windowedIds,
  vaultUnlocked,
  closedNotesCount,
  errorToast,
  onDismissError,
  onSelectWorkspace,
  onCreateWorkspace,
  onWorkspaceContextMenu,
  onOpenSessions,
  onOpenVault,
  onOpenClosedNotes,
  onOpenSettings,
  onOpenMemory,
}) => {
  const sessionMap = new Map(sessions.map((s) => [s.id, s]));
  const isIconOnly = width <= 92;
  const isCompact = width <= 148;

  return (
    <aside
      className={`workspace-rail ${isCompact ? 'compact' : ''} ${isIconOnly ? 'icon-only' : ''} ${
        isResizing ? 'resizing' : ''
      } ${onCreateWorkspace ? '' : 'no-create-btn'}`}
      style={{ width }}
    >
      <div className="workspace-rail-header">
        <span className="brand-title">SiteSangam</span>
        {onCreateWorkspace && (
          <button
            type="button"
            className="icon-btn"
            title="New Workspace"
            onClick={onCreateWorkspace}
          >
            <Plus size={16} strokeWidth={2} />
          </button>
        )}
      </div>

      <div className="workspace-list">
        {workspaces.map((ws) => {
          const isActive = ws.id === activeWorkspaceId;
          const sess = sessionMap.get(ws.defaultSessionId);
          const count = tabs.filter((t) => t.workspaceId === ws.id).length;
          const windowed = windowedIds.has(ws.id);
          return (
            <button
              key={ws.id}
              type="button"
              className={`workspace-item ${isActive ? 'active' : ''} ${windowed ? 'windowed' : ''}`}
              onClick={() => onSelectWorkspace(ws.id)}
              onContextMenu={(e) => {
                e.preventDefault();
                onWorkspaceContextMenu(e, ws);
              }}
              title={`${ws.name}${sess ? ` (${sess.name} session)` : ''}${
                windowed ? ' — open in its own window, click to show it' : ''
              } — Right-click for options`}
            >
              <IconRenderer icon={ws.icon} fallbackKind="workspace" size={17} />
              <div className="workspace-meta">
                <span className="workspace-name">{ws.name}</span>
                <span className="workspace-sub">
                  <span
                    className="session-dot"
                    style={{ background: sess?.color ?? 'var(--accent)' }}
                  />
                  <span>{sess?.name ?? 'Default'}</span>
                </span>
              </div>
              <span className="workspace-count">{count}</span>
              {windowed && <AppWindow size={11} className="workspace-windowed-mark" />}
            </button>
          );
        })}
      </div>

      {errorToast && (
        <div
          className="error-banner"
          role="alert"
          style={{
            margin: '0 8px 8px',
            display: 'flex',
            alignItems: 'flex-start',
            gap: 8,
            fontSize: 12,
            wordBreak: 'break-word',
          }}
        >
          <span style={{ flex: 1 }}>{errorToast}</span>
          {onDismissError && (
            <button
              type="button"
              className="icon-btn"
              aria-label="Dismiss error"
              onClick={onDismissError}
              style={{ width: 18, height: 18, color: 'inherit' }}
            >
              <X size={13} />
            </button>
          )}
        </div>
      )}

      <MemoryReadout onOpen={onOpenMemory} />

      <div className="workspace-rail-footer">
        <button
          type="button"
          className="rail-icon-btn"
          onClick={onOpenSessions}
          title="Session Profiles"
          aria-label="Session Profiles"
        >
          <Fingerprint size={15} strokeWidth={2} />
        </button>
        <button
          type="button"
          className="rail-icon-btn"
          onClick={onOpenVault}
          title="Password Vault (Ctrl/Cmd+Shift+Y)"
          aria-label="Password Vault"
        >
          <Shield
            size={15}
            strokeWidth={2}
            style={{ color: vaultUnlocked ? 'var(--success)' : 'var(--text-secondary)' }}
          />
        </button>
        <button
          type="button"
          className="rail-icon-btn"
          onClick={onOpenClosedNotes}
          title={
            closedNotesCount > 0
              ? `Closed Notes (${closedNotesCount})`
              : 'Closed Notes Recovery'
          }
          aria-label="Closed Notes Recovery"
        >
          <ArchiveRestore size={15} strokeWidth={2} />
          {closedNotesCount > 0 && (
            <span className="rail-icon-badge">
              {closedNotesCount > 99 ? '99+' : closedNotesCount}
            </span>
          )}
        </button>
        <button
          type="button"
          className="rail-icon-btn"
          onClick={onOpenSettings}
          title="Settings"
          aria-label="Settings"
        >
          <Settings size={15} strokeWidth={2} />
        </button>
      </div>
      <div
        className="rail-resizer"
        role="separator"
        aria-orientation="vertical"
        aria-label="Resize workspace sidebar"
        title="Drag to resize sidebar (double-click to reset)"
        onMouseDown={onResizeStart}
        onDoubleClick={onResizeReset}
      />
    </aside>
  );
};
