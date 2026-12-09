import React from 'react';
import {
  AlertCircle,
  CheckCircle2,
  Download,
  FolderOpen,
  Settings,
  Trash2,
  X,
} from 'lucide-react';

export interface DownloadItem {
  id: string;
  fileName: string;
  status: 'active' | 'done' | 'failed';
  path?: string;
  bytesReceived?: number;
  totalBytes?: number;
  error?: string;
  toastVisible: boolean;
  startedAt: number;
}

function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes < 0) return '0 B';
  if (bytes < 1024) return `${Math.round(bytes)} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(0)} KB`;
  if (bytes < 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`;
}

function formatProgressLabel(item: DownloadItem): string {
  if (item.status === 'active') {
    const received = item.bytesReceived ?? 0;
    const total = item.totalBytes;
    if (total && total > 0) {
      const pct = Math.min(100, Math.round((received / total) * 100));
      return `${pct}%`;
    }
    if (received > 0) {
      return formatBytes(received);
    }
    return 'Downloading…';
  }
  if (item.status === 'done') return 'Saved';
  return item.error === 'Canceled' ? 'Canceled' : 'Failed';
}

interface DownloadShelfProps {
  items: DownloadItem[];
  onDismiss: (id: string) => void;
  onReveal: (path: string) => void;
  onOpen: (path: string) => void;
  onCancel: (id: string) => void;
  onOpenHistory: () => void;
}

/** Top-right download confirmation chip and history button in the tab bar row. The page is a
 * native view that covers anything drawn over it, so the notice lives in the tab bar row. */
export const DownloadShelf: React.FC<DownloadShelfProps> = ({
  items,
  onDismiss,
  onReveal,
  onOpen,
  onCancel,
  onOpenHistory,
}) => {
  if (items.length === 0) return null;

  const visibleToasts = items.filter((d) => d.toastVisible);
  const activeToast = [...visibleToasts].reverse().find((d) => d.status === 'active');
  const item = activeToast ?? visibleToasts[visibleToasts.length - 1];
  const others = Math.max(0, visibleToasts.length - 1);
  const activeCount = items.filter((d) => d.status === 'active').length;

  const hasPct = Boolean(item?.status === 'active' && item.totalBytes && item.totalBytes > 0);
  const pct =
    hasPct && item?.totalBytes
      ? Math.min(100, Math.round(((item.bytesReceived ?? 0) / item.totalBytes) * 100))
      : 0;

  return (
    <div className="download-tray">
      {item && (
        <div className={`download-chip ${item.status}`} role="status" aria-live="polite">
          {item.status === 'active' && <Download size={14} className="download-chip-icon" />}
          {item.status === 'done' && (
            <CheckCircle2 size={14} style={{ color: 'var(--success)', flexShrink: 0 }} />
          )}
          {item.status === 'failed' && (
            <AlertCircle size={14} style={{ color: 'var(--danger)', flexShrink: 0 }} />
          )}
          <span
            className="download-chip-name"
            title={item.path ?? item.error ?? item.fileName}
          >
            {item.fileName || 'File'}
          </span>
          <span className="download-chip-state" title={item.error}>
            {formatProgressLabel(item)}
            {others > 0 ? ` (+${others})` : ''}
          </span>
          {item.status === 'done' && item.path && (
            <>
              <button
                type="button"
                className="download-chip-btn"
                title="Open file"
                onClick={() => onOpen(item.path as string)}
              >
                Open
              </button>
              <button
                type="button"
                className="icon-btn download-chip-close"
                title="Show in folder"
                aria-label="Show in folder"
                onClick={() => onReveal(item.path as string)}
              >
                <FolderOpen size={13} />
              </button>
            </>
          )}
          {item.status === 'active' ? (
            <button
              type="button"
              className="icon-btn download-chip-close"
              title="Cancel download"
              aria-label="Cancel download"
              onClick={() => onCancel(item.id)}
            >
              <X size={12} />
            </button>
          ) : (
            <button
              type="button"
              className="icon-btn download-chip-close"
              title="Dismiss"
              aria-label="Dismiss"
              onClick={() => onDismiss(item.id)}
            >
              <X size={12} />
            </button>
          )}
          {item.status === 'active' && (
            <div className="download-chip-progress" aria-hidden="true">
              <div
                className={`download-chip-progress-fill ${hasPct ? '' : 'indeterminate'}`}
                style={hasPct ? { width: `${pct}%` } : undefined}
              />
            </div>
          )}
        </div>
      )}

      <button
        type="button"
        className={`icon-btn download-history-btn ${activeCount > 0 ? 'active' : ''}`}
        title={`Recent Downloads (${items.length})`}
        aria-label="Recent Downloads"
        onClick={onOpenHistory}
      >
        <Download size={14} strokeWidth={2} />
        {activeCount > 0 && <span className="download-history-badge">{activeCount}</span>}
      </button>
    </div>
  );
};

interface DownloadsModalProps {
  items: DownloadItem[];
  downloadDir: string;
  onCancel: (id: string) => void;
  onReveal: (path: string) => void;
  onOpen: (path: string) => void;
  onRemove: (id: string) => void;
  onClearFinished: () => void;
  onOpenSettings: () => void;
  onClose: () => void;
}

export const DownloadsModal: React.FC<DownloadsModalProps> = ({
  items,
  downloadDir,
  onCancel,
  onReveal,
  onOpen,
  onRemove,
  onClearFinished,
  onOpenSettings,
  onClose,
}) => {
  const ordered = [...items].reverse();
  const hasFinished = items.some((d) => d.status !== 'active');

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
            <Download size={16} />
            Downloads
          </span>
          <div style={{ display: 'inline-flex', alignItems: 'center', gap: 6 }}>
            {hasFinished && (
              <button
                type="button"
                className="secondary-btn"
                style={{ padding: '4px 9px', fontSize: 12 }}
                onClick={onClearFinished}
              >
                <Trash2 size={12} />
                Clear finished
              </button>
            )}
            <button type="button" className="icon-btn" aria-label="Close" onClick={onClose}>
              <X size={16} />
            </button>
          </div>
        </div>

        <div className="modal-body">
          <div className="downloads-folder-bar">
            <span
              className="downloads-folder-path"
              title={downloadDir || 'System Downloads folder (default)'}
            >
              Saving to: {downloadDir || 'System Downloads folder (default)'}
            </span>
            <button
              type="button"
              className="secondary-btn"
              style={{ padding: '4px 9px', fontSize: 12 }}
              onClick={() => {
                onClose();
                onOpenSettings();
              }}
            >
              <Settings size={12} />
              Change…
            </button>
          </div>

          {ordered.length === 0 ? (
            <div className="downloads-empty">No recent downloads in this session.</div>
          ) : (
            <div className="downloads-list">
              {ordered.map((item) => {
                const received = item.bytesReceived ?? 0;
                const total = item.totalBytes;
                const hasPct = item.status === 'active' && Boolean(total && total > 0);
                const pct =
                  hasPct && total ? Math.min(100, Math.round((received / total) * 100)) : 0;

                let subtitle = '';
                if (item.status === 'active') {
                  subtitle =
                    total && total > 0
                      ? `${formatBytes(received)} of ${formatBytes(total)} (${pct}%)`
                      : received > 0
                        ? `${formatBytes(received)} downloaded`
                        : 'Starting download…';
                } else if (item.status === 'done') {
                  subtitle =
                    total && total > 0
                      ? `Saved • ${formatBytes(total)}`
                      : received > 0
                        ? `Saved • ${formatBytes(received)}`
                        : 'Saved';
                } else {
                  subtitle = item.error || 'Download failed';
                }

                return (
                  <div key={item.id} className="downloads-row">
                    <div className="downloads-row-icon">
                      {item.status === 'active' && (
                        <Download size={15} style={{ color: 'var(--accent)' }} />
                      )}
                      {item.status === 'done' && (
                        <CheckCircle2 size={15} style={{ color: 'var(--success)' }} />
                      )}
                      {item.status === 'failed' && (
                        <AlertCircle size={15} style={{ color: 'var(--danger)' }} />
                      )}
                    </div>
                    <div className="downloads-row-meta">
                      <div
                        className="downloads-row-name"
                        title={item.path ?? item.fileName}
                      >
                        {item.fileName || 'File'}
                      </div>
                      <div
                        className={`downloads-row-sub ${item.status === 'failed' ? 'error' : ''}`}
                        title={item.path ?? subtitle}
                      >
                        {subtitle}
                      </div>
                      {item.status === 'active' && (
                        <div className="downloads-row-progress">
                          <div
                            className={`download-chip-progress-fill ${hasPct ? '' : 'indeterminate'}`}
                            style={hasPct ? { width: `${pct}%` } : undefined}
                          />
                        </div>
                      )}
                    </div>
                    <div className="downloads-row-actions">
                      {item.status === 'active' && (
                        <button
                          type="button"
                          className="secondary-btn"
                          style={{ padding: '4px 9px', fontSize: 12 }}
                          onClick={() => onCancel(item.id)}
                        >
                          Cancel
                        </button>
                      )}
                      {item.status === 'done' && item.path && (
                        <>
                          <button
                            type="button"
                            className="secondary-btn"
                            style={{ padding: '4px 9px', fontSize: 12 }}
                            onClick={() => onOpen(item.path as string)}
                          >
                            Open
                          </button>
                          <button
                            type="button"
                            className="icon-btn"
                            title="Show in folder"
                            aria-label="Show in folder"
                            onClick={() => onReveal(item.path as string)}
                          >
                            <FolderOpen size={14} />
                          </button>
                        </>
                      )}
                      {item.status !== 'active' && (
                        <button
                          type="button"
                          className="icon-btn"
                          title="Remove from list"
                          aria-label="Remove from list"
                          onClick={() => onRemove(item.id)}
                        >
                          <X size={13} />
                        </button>
                      )}
                    </div>
                  </div>
                );
              })}
            </div>
          )}
        </div>
      </div>
    </div>
  );
};
