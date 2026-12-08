import React from 'react';
import { Layers, Plus, Settings, Shield } from 'lucide-react';
import type { SessionProfile, TabItem, Workspace } from '../../shared/types';
import { IconRenderer } from './IconRenderer';

interface WorkspaceSidebarProps {
  workspaces: Workspace[];
  sessions: SessionProfile[];
  tabs: TabItem[];
  activeWorkspaceId: string;
  vaultUnlocked: boolean;
  onSelectWorkspace: (id: string) => void;
  onCreateWorkspace: () => void;
  onWorkspaceContextMenu: (e: React.MouseEvent, ws: Workspace) => void;
  onOpenVault: () => void;
  onOpenSettings: () => void;
}

export const WorkspaceSidebar: React.FC<WorkspaceSidebarProps> = ({
  workspaces,
  sessions,
  tabs,
  activeWorkspaceId,
  vaultUnlocked,
  onSelectWorkspace,
  onCreateWorkspace,
  onWorkspaceContextMenu,
  onOpenVault,
  onOpenSettings,
}) => {
  const sessionMap = new Map(sessions.map((s) => [s.id, s]));

  return (
    <aside className="workspace-rail">
      <div className="workspace-rail-header">
        <span className="brand-title">
          <Layers size={16} strokeWidth={2} style={{ color: 'var(--accent)' }} />
          SiteSangam
        </span>
        <button
          type="button"
          className="icon-btn"
          title="New Workspace"
          onClick={onCreateWorkspace}
        >
          <Plus size={16} strokeWidth={2} />
        </button>
      </div>

      <div className="workspace-list">
        {workspaces.map((ws) => {
          const isActive = ws.id === activeWorkspaceId;
          const sess = sessionMap.get(ws.defaultSessionId);
          const count = tabs.filter((t) => t.workspaceId === ws.id).length;
          return (
            <button
              key={ws.id}
              type="button"
              className={`workspace-item ${isActive ? 'active' : ''}`}
              onClick={() => onSelectWorkspace(ws.id)}
              onContextMenu={(e) => {
                e.preventDefault();
                onWorkspaceContextMenu(e, ws);
              }}
              title={`${ws.name}${sess ? ` (${sess.name} session)` : ''} — Right-click for options`}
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
            </button>
          );
        })}
      </div>

      <div className="workspace-rail-footer">
        <button
          type="button"
          className="rail-btn"
          onClick={onOpenVault}
          title="Password Vault (Ctrl/Cmd+Shift+Y)"
        >
          <Shield
            size={14}
            strokeWidth={2}
            style={{ color: vaultUnlocked ? 'var(--success)' : 'var(--text-secondary)' }}
          />
          Vault
        </button>
        <button
          type="button"
          className="rail-btn"
          onClick={onOpenSettings}
          title="Settings & Sessions"
        >
          <Settings size={14} strokeWidth={2} />
          Settings
        </button>
      </div>
    </aside>
  );
};
