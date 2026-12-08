import React, { useEffect, useState } from 'react';
import { Fingerprint, Plus, Trash2, X } from 'lucide-react';
import type { SessionProfile, TabItem, Workspace } from '../../shared/types';

interface SessionsModalProps {
  sessions: SessionProfile[];
  workspaces: Workspace[];
  tabs: TabItem[];
  onCreateSession: (name: string, color: string) => void;
  onRenameSession: (id: string, name: string, color: string) => void;
  onDeleteSession: (id: string) => void;
  onClose: () => void;
}

const SESSION_COLORS = [
  '#38bdf8',
  '#818cf8',
  '#4ade80',
  '#fbbf24',
  '#f87171',
  '#c084fc',
  '#22d3ee',
  '#fb923c',
];

export const SessionsModal: React.FC<SessionsModalProps> = ({
  sessions,
  workspaces,
  tabs,
  onCreateSession,
  onRenameSession,
  onDeleteSession,
  onClose,
}) => {
  const [newName, setNewName] = useState('');
  const [newColor, setNewColor] = useState(SESSION_COLORS[0]);
  const [draftNames, setDraftNames] = useState<Record<string, string>>(() =>
    Object.fromEntries(sessions.map((s) => [s.id, s.name]))
  );

  useEffect(() => {
    setDraftNames(Object.fromEntries(sessions.map((s) => [s.id, s.name])));
  }, [sessions]);

  const handleAddSession = (e: React.FormEvent) => {
    e.preventDefault();
    if (!newName.trim()) return;
    onCreateSession(newName.trim(), newColor);
    setNewName('');
  };

  return (
    <div
      className="modal-backdrop"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <div className="modal-card" style={{ maxWidth: 560 }}>
        <div className="modal-header">
          <span style={{ display: 'inline-flex', alignItems: 'center', gap: 8 }}>
            <Fingerprint size={16} />
            Browser Session Profiles
          </span>
          <button type="button" className="icon-btn" aria-label="Close" onClick={onClose}>
            <X size={16} />
          </button>
        </div>

        <div className="modal-body">
          <p style={{ margin: 0, fontSize: 12.5, color: 'var(--text-secondary)' }}>
            Each session profile isolates cookies, local storage, and logins across Edge WebView2 / Safari WKWebView tabs.
          </p>

          <div style={{ display: 'flex', flexDirection: 'column', gap: 8 }}>
            {sessions.map((s) => {
              const wsCount = workspaces.filter((w) => w.defaultSessionId === s.id).length;
              const tabOverrideCount = tabs.filter((t) => t.sessionIdOverride === s.id).length;
              const inUseByWorkspace = wsCount > 0;
              const canDelete = sessions.length > 1 && !inUseByWorkspace;

              return (
                <div key={s.id} className="vault-entry-row" style={{ gap: 10 }}>
                  <div style={{ display: 'flex', alignItems: 'center', gap: 8, flex: 1, minWidth: 0 }}>
                    <input
                      type="color"
                      value={s.color}
                      onChange={(e) => onRenameSession(s.id, s.name, e.target.value)}
                      style={{
                        width: 26,
                        height: 26,
                        border: 'none',
                        background: 'transparent',
                        cursor: 'pointer',
                        flexShrink: 0,
                      }}
                    />
                    <input
                      type="text"
                      className="text-input"
                      value={draftNames[s.id] ?? s.name}
                      onChange={(e) => {
                        const raw = e.target.value;
                        setDraftNames((prev) => ({ ...prev, [s.id]: raw }));
                        const trimmed = raw.trim();
                        if (trimmed) {
                          onRenameSession(s.id, trimmed, s.color);
                        }
                      }}
                      onBlur={() => {
                        const trimmed = (draftNames[s.id] ?? '').trim();
                        if (!trimmed) {
                          setDraftNames((prev) => ({ ...prev, [s.id]: s.name }));
                        } else if (trimmed !== draftNames[s.id]) {
                          setDraftNames((prev) => ({ ...prev, [s.id]: trimmed }));
                        }
                      }}
                    />
                  </div>
                  <span
                    style={{
                      fontSize: 11,
                      color: 'var(--text-muted)',
                      whiteSpace: 'nowrap',
                      flexShrink: 0,
                    }}
                  >
                    {wsCount} ws · {tabOverrideCount} tabs
                  </span>
                  <button
                    type="button"
                    className="icon-btn"
                    disabled={!canDelete}
                    title={
                      inUseByWorkspace
                        ? 'Assigned as default session for a workspace'
                        : sessions.length <= 1
                          ? 'Keep at least one session'
                          : 'Delete session'
                    }
                    onClick={() => onDeleteSession(s.id)}
                  >
                    <Trash2 size={14} />
                  </button>
                </div>
              );
            })}
          </div>

          <form onSubmit={handleAddSession} style={{ display: 'flex', gap: 8, marginTop: 4 }}>
            <input
              type="color"
              value={newColor}
              onChange={(e) => setNewColor(e.target.value)}
              style={{
                width: 34,
                height: 34,
                border: 'none',
                background: 'transparent',
                cursor: 'pointer',
                flexShrink: 0,
              }}
            />
            <input
              type="text"
              className="text-input"
              placeholder="New isolated session name (e.g. Client B)..."
              value={newName}
              onChange={(e) => setNewName(e.target.value)}
            />
            <button type="submit" className="primary-btn">
              <Plus size={14} />
              Add Session
            </button>
          </form>
        </div>
      </div>
    </div>
  );
};
