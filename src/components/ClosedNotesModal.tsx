import React from 'react';
import { ArchiveRestore, FileText, RotateCcw, Trash2, X } from 'lucide-react';
import type { ClosedNote } from '../../shared/types';

interface ClosedNotesModalProps {
  closedNotes: ClosedNote[];
  onRestore: (noteId: string) => void;
  onDeletePermanent: (noteId: string) => void;
  onClearAll: () => void;
  onClose: () => void;
}

function formatClosedTime(ms: number): string {
  try {
    return new Date(ms).toLocaleString();
  } catch {
    return '';
  }
}

export const ClosedNotesModal: React.FC<ClosedNotesModalProps> = ({
  closedNotes,
  onRestore,
  onDeletePermanent,
  onClearAll,
  onClose,
}) => {
  return (
    <div
      className="modal-backdrop"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <div className="modal-card" style={{ maxWidth: 620 }}>
        <div className="modal-header">
          <span style={{ display: 'inline-flex', alignItems: 'center', gap: 8 }}>
            <ArchiveRestore size={16} />
            Closed Notes Recovery
          </span>
          <div style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
            {closedNotes.length > 0 && (
              <button
                type="button"
                className="secondary-btn"
                style={{ padding: '4px 9px', fontSize: 12, color: 'var(--danger)' }}
                onClick={onClearAll}
              >
                <Trash2 size={13} />
                Clear All
              </button>
            )}
            <button type="button" className="icon-btn" aria-label="Close" onClick={onClose}>
              <X size={16} />
            </button>
          </div>
        </div>

        <div className="modal-body">
          {closedNotes.length === 0 ? (
            <div
              style={{
                padding: '28px 16px',
                textAlign: 'center',
                color: 'var(--text-secondary)',
                fontSize: 13,
              }}
            >
              No closed notes to recover. When you close a Markdown note tab, it is kept here until restored or deleted permanently.
            </div>
          ) : (
            <div style={{ display: 'flex', flexDirection: 'column', gap: 8 }}>
              {closedNotes.map((note) => (
                <div
                  key={note.id}
                  className="vault-entry-row"
                  style={{ alignItems: 'flex-start', gap: 12 }}
                >
                  <FileText
                    size={16}
                    style={{ color: 'var(--accent)', marginTop: 2, flexShrink: 0 }}
                  />
                  <div style={{ flex: 1, minWidth: 0 }}>
                    <div
                      style={{
                        display: 'flex',
                        alignItems: 'center',
                        gap: 8,
                        flexWrap: 'wrap',
                      }}
                    >
                      <strong style={{ fontSize: 13.5 }}>{note.title || 'Untitled Note'}</strong>
                      <span style={{ fontSize: 11, color: 'var(--text-muted)' }}>
                        from {note.workspaceName} · Closed {formatClosedTime(note.closedAtMs)}
                      </span>
                    </div>
                    {note.preview ? (
                      <p
                        style={{
                          margin: '4px 0 0',
                          fontSize: 12,
                          color: 'var(--text-secondary)',
                          whiteSpace: 'nowrap',
                          overflow: 'hidden',
                          textOverflow: 'ellipsis',
                        }}
                      >
                        {note.preview}
                      </p>
                    ) : (
                      <p
                        style={{
                          margin: '4px 0 0',
                          fontSize: 12,
                          color: 'var(--text-muted)',
                          fontStyle: 'italic',
                        }}
                      >
                        Empty note
                      </p>
                    )}
                  </div>
                  <div style={{ display: 'flex', alignItems: 'center', gap: 6, flexShrink: 0 }}>
                    <button
                      type="button"
                      className="primary-btn"
                      style={{ padding: '5px 10px', fontSize: 12 }}
                      onClick={() => onRestore(note.id)}
                    >
                      <RotateCcw size={13} />
                      Restore
                    </button>
                    <button
                      type="button"
                      className="icon-btn"
                      title="Delete note permanently"
                      style={{ color: 'var(--danger)' }}
                      onClick={() => onDeletePermanent(note.id)}
                    >
                      <Trash2 size={14} />
                    </button>
                  </div>
                </div>
              ))}
            </div>
          )}
        </div>
      </div>
    </div>
  );
};
