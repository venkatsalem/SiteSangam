import React, { useState } from 'react';
import { Plus, Trash2, X } from 'lucide-react';
import type { AppSettings, SessionProfile, ThemePreference, Workspace } from '../../shared/types';

interface SettingsModalProps {
  settings: AppSettings;
  sessions: SessionProfile[];
  workspaces: Workspace[];
  onUpdateSettings: (next: AppSettings) => void;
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

export const SettingsModal: React.FC<SettingsModalProps> = ({
  settings,
  sessions,
  workspaces,
  onUpdateSettings,
  onCreateSession,
  onRenameSession,
  onDeleteSession,
  onClose,
}) => {
  const [newName, setNewName] = useState('');
  const [newColor, setNewColor] = useState(SESSION_COLORS[0]);

  const handleAddSession = (e: React.FormEvent) => {
    e.preventDefault();
    if (!newName.trim()) return;
    onCreateSession(newName.trim(), newColor);
    setNewName('');
  };

  return (
    <div className="modal-backdrop" onClick={onClose}>
      <div className="modal-card" style={{ maxWidth: 620 }} onClick={(e) => e.stopPropagation()}>
        <div className="modal-header">
          <span>Settings & Browser Sessions</span>
          <button type="button" className="icon-btn" onClick={onClose}>
            <X size={16} />
          </button>
        </div>

        <div className="modal-body">
          <div className="field-group">
            <span className="field-label">Theme</span>
            <div style={{ display: 'flex', gap: 8 }}>
              {(['system', 'light', 'dark'] as ThemePreference[]).map((opt) => (
                <button
                  key={opt}
                  type="button"
                  className={settings.theme === opt ? 'primary-btn' : 'secondary-btn'}
                  onClick={() => onUpdateSettings({ ...settings, theme: opt })}
                  style={{ textTransform: 'capitalize' }}
                >
                  {opt}
                </button>
              ))}
            </div>
          </div>

          <div className="field-group">
            <span className="field-label">
              Auto-Hibernate Background Tabs (minutes; 0 disables)
            </span>
            <div style={{ display: 'flex', alignItems: 'center', gap: 10 }}>
              <input
                type="number"
                min={0}
                max={120}
                className="text-input"
                style={{ width: 100 }}
                value={settings.hibernateMinutes}
                onChange={(e) => {
                  const val = Math.max(0, Math.min(120, Number(e.target.value) || 0));
                  onUpdateSettings({ ...settings, hibernateMinutes: val });
                }}
              />
              <span style={{ fontSize: 12, color: 'var(--text-muted)' }}>
                Default is 2 minutes to save memory and CPU.
              </span>
            </div>
          </div>

          <label style={{ display: 'flex', alignItems: 'center', gap: 8, cursor: 'pointer' }}>
            <input
              type="checkbox"
              checked={settings.closeToTray}
              onChange={(e) =>
                onUpdateSettings({ ...settings, closeToTray: e.target.checked })
              }
            />
            <span>Hide window to system tray when closed (re-open from tray icon)</span>
          </label>

          <div className="ctx-sep" />

          <div className="field-group">
            <span className="field-label">Browser Session Profiles (Cookie & Storage Isolation)</span>
            <div style={{ display: 'flex', flexDirection: 'column', gap: 8 }}>
              {sessions.map((s) => {
                const inUseByWorkspace = workspaces.some((w) => w.defaultSessionId === s.id);
                const canDelete = sessions.length > 1 && !inUseByWorkspace;
                return (
                  <div key={s.id} className="vault-entry-row">
                    <div style={{ display: 'flex', alignItems: 'center', gap: 8, flex: 1 }}>
                      <input
                        type="color"
                        value={s.color}
                        onChange={(e) => onRenameSession(s.id, s.name, e.target.value)}
                        style={{ width: 26, height: 26, border: 'none', background: 'transparent', cursor: 'pointer' }}
                      />
                      <input
                        type="text"
                        className="text-input"
                        value={s.name}
                        onChange={(e) => onRenameSession(s.id, e.target.value, s.color)}
                      />
                    </div>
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

            <form onSubmit={handleAddSession} style={{ display: 'flex', gap: 8, marginTop: 6 }}>
              <input
                type="color"
                value={newColor}
                onChange={(e) => setNewColor(e.target.value)}
                style={{ width: 34, height: 34, border: 'none', background: 'transparent', cursor: 'pointer' }}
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
    </div>
  );
};
