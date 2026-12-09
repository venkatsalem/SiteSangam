import React, { useEffect, useState } from 'react';
import { Settings, X } from 'lucide-react';
import type { AppSettings, ThemePreference } from '../../shared/types';
import { siteSangamApi } from '../lib/siteSangamApi';

interface SettingsModalProps {
  settings: AppSettings;
  onUpdateSettings: (next: AppSettings) => void;
  onClose: () => void;
}

export const SettingsModal: React.FC<SettingsModalProps> = ({
  settings,
  onUpdateSettings,
  onClose,
}) => {
  const [hibernateInput, setHibernateInput] = useState(String(settings.hibernateMinutes));

  useEffect(() => {
    setHibernateInput(String(settings.hibernateMinutes));
  }, [settings.hibernateMinutes]);

  const commitHibernate = (raw: string) => {
    const trimmed = raw.trim();
    if (!trimmed) {
      setHibernateInput(String(settings.hibernateMinutes));
      return;
    }
    const parsed = Number(trimmed);
    if (!Number.isFinite(parsed)) {
      setHibernateInput(String(settings.hibernateMinutes));
      return;
    }
    const clamped = Math.max(0, Math.min(120, Math.round(parsed)));
    setHibernateInput(String(clamped));
    if (clamped !== settings.hibernateMinutes) {
      onUpdateSettings({ ...settings, hibernateMinutes: clamped });
    }
  };

  return (
    <div
      className="modal-backdrop"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <div className="modal-card" style={{ maxWidth: 520 }}>
        <div className="modal-header">
          <span style={{ display: 'inline-flex', alignItems: 'center', gap: 8 }}>
            <Settings size={16} />
            Settings
          </span>
          <button type="button" className="icon-btn" aria-label="Close" onClick={onClose}>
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
                value={hibernateInput}
                onChange={(e) => {
                  const valStr = e.target.value;
                  setHibernateInput(valStr);
                  if (valStr.trim() !== '') {
                    const parsed = Number(valStr);
                    if (Number.isFinite(parsed)) {
                      const clamped = Math.max(0, Math.min(120, Math.round(parsed)));
                      onUpdateSettings({ ...settings, hibernateMinutes: clamped });
                    }
                  }
                }}
                onBlur={() => commitHibernate(hibernateInput)}
              />
              <span style={{ fontSize: 12, color: 'var(--text-muted)' }}>
                Default is 2 minutes to save memory and CPU.
              </span>
            </div>
          </div>

          <div className="field-group">
            <span className="field-label">Download folder</span>
            <div style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
              <input
                type="text"
                readOnly
                className="text-input"
                style={{ flex: 1, minWidth: 0, userSelect: 'text' }}
                value={settings.downloadDir}
                placeholder="System Downloads folder (default)"
                title={settings.downloadDir || 'System Downloads folder'}
              />
              <button
                type="button"
                className="secondary-btn"
                onClick={() => {
                  void siteSangamApi
                    .pickDownloadFolder()
                    .then((dir) => {
                      if (dir) onUpdateSettings({ ...settings, downloadDir: dir });
                    })
                    .catch(() => {});
                }}
              >
                Browse…
              </button>
              {settings.downloadDir && (
                <button
                  type="button"
                  className="secondary-btn"
                  onClick={() => onUpdateSettings({ ...settings, downloadDir: '' })}
                >
                  Reset
                </button>
              )}
            </div>
            <span style={{ fontSize: 12, color: 'var(--text-muted)' }}>
              Applies to every tab and workspace, starting with the next download.
            </span>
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

          <label style={{ display: 'flex', alignItems: 'center', gap: 8, cursor: 'pointer' }}>
            <input
              type="checkbox"
              checked={settings.blockAds}
              onChange={(e) => onUpdateSettings({ ...settings, blockAds: e.target.checked })}
            />
            <span>Block ads and trackers (EasyList and EasyPrivacy)</span>
          </label>
        </div>
      </div>
    </div>
  );
};
