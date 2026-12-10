import React, { useEffect, useState } from 'react';
import { MemoryStick, X } from 'lucide-react';
import type { MemoryUsage, SessionProfile } from '../../shared/types';
import { siteSangamApi } from '../lib/siteSangamApi';

/** Polls while mounted. Stays null on platforms that cannot report memory. */
function useMemoryUsage(intervalMs: number): MemoryUsage | null {
  const [usage, setUsage] = useState<MemoryUsage | null>(null);

  useEffect(() => {
    let cancelled = false;
    let timer: number | undefined;
    const poll = async () => {
      const next = await siteSangamApi.getMemoryUsage().catch(() => null);
      if (cancelled) return;
      setUsage(next);
      timer = window.setTimeout(poll, intervalMs);
    };
    void poll();
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [intervalMs]);

  return usage;
}

function formatBytes(bytes: number): string {
  const mb = bytes / (1024 * 1024);
  return mb < 1024 ? `${Math.round(mb)} MB` : `${(mb / 1024).toFixed(2)} GB`;
}

export const MemoryReadout: React.FC<{ onOpen: () => void }> = ({ onOpen }) => {
  const usage = useMemoryUsage(5000);
  if (!usage) return null;
  const total = formatBytes(usage.totalBytes);

  return (
    <button
      type="button"
      className="rail-memory"
      onClick={onOpen}
      title={`Memory in use: ${total}. Click for a breakdown by session.`}
      aria-label={`Memory in use: ${total}`}
    >
      <MemoryStick size={13} strokeWidth={2} />
      <span className="rail-memory-label">Memory</span>
      <span className="rail-memory-value">{total}</span>
    </button>
  );
};

/** Reported instead of per-session entries when all sessions share one browser. */
const SHARED_BROWSER_ID = 'shared-browser';

interface MemoryModalProps {
  sessions: SessionProfile[];
  onClose: () => void;
}

export const MemoryModal: React.FC<MemoryModalProps> = ({ sessions, onClose }) => {
  const usage = useMemoryUsage(2000);

  const rows = usage
    ? [
        ...usage.sessions.map((entry) => {
          const profile = sessions.find((s) => s.id === entry.sessionId);
          const shared = entry.sessionId === SHARED_BROWSER_ID;
          const tabs = `${entry.awakeTabs} awake ${entry.awakeTabs === 1 ? 'tab' : 'tabs'}`;
          return {
            key: entry.sessionId,
            name: shared ? 'Websites (all sessions)' : profile?.name ?? 'Deleted session',
            color: profile?.color ?? 'var(--text-muted)',
            detail: `${tabs} · ${entry.processCount} processes`,
            bytes: entry.bytes,
          };
        }),
        {
          key: 'app',
          name: 'SiteSangam interface',
          color: 'var(--text-muted)',
          detail: 'Window, sidebar, tabs and notes',
          bytes: usage.appBytes,
        },
      ]
    : [];
  const largest = Math.max(1, ...rows.map((row) => row.bytes));

  return (
    <div
      className="modal-backdrop"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <div className="modal-card" style={{ maxWidth: 480 }}>
        <div className="modal-header">
          <span style={{ display: 'inline-flex', alignItems: 'center', gap: 8 }}>
            <MemoryStick size={16} />
            Memory Usage
          </span>
          <button type="button" className="icon-btn" aria-label="Close" onClick={onClose}>
            <X size={16} />
          </button>
        </div>

        <div className="modal-body">
          {!usage ? (
            <div style={{ color: 'var(--text-muted)' }}>Measuring...</div>
          ) : (
            <>
              <div className="memory-total">
                <strong>{formatBytes(usage.totalBytes)}</strong>
                <span>{usage.processCount} processes</span>
              </div>

              {rows.map((row) => (
                <div key={row.key} className="memory-row">
                  <div className="memory-row-head">
                    <span className="session-dot" style={{ background: row.color }} />
                    <span className="memory-row-name">{row.name}</span>
                    <span className="memory-row-value">{formatBytes(row.bytes)}</span>
                  </div>
                  <div className="memory-bar">
                    <div style={{ width: `${(row.bytes / largest) * 100}%` }} />
                  </div>
                  <span className="memory-row-detail">{row.detail}</span>
                </div>
              ))}

              <p className="memory-note">
                Private memory, as in Task Manager. Updates every 2 seconds.
                {usage.sessions.some((s) => s.sessionId === SHARED_BROWSER_ID)
                  ? ' Sessions share one browser, so memory cannot be split between them.'
                  : ' A session that is not listed has no running processes.'}
              </p>
            </>
          )}
        </div>
      </div>
    </div>
  );
};
