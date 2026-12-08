import React, { useEffect, useMemo, useRef, useState } from 'react';
import {
  Copy,
  Eye,
  EyeOff,
  KeyRound,
  Lock,
  Pencil,
  Plus,
  Shield,
  Trash2,
  UserCheck,
  X,
} from 'lucide-react';
import type { VaultEntry, VaultStatus } from '../../shared/types';
import { siteSangamApi } from '../lib/siteSangamApi';

interface VaultModalProps {
  activeUrl: string;
  hasLiveWebTab: boolean;
  status: VaultStatus;
  onStatusChange: (status: VaultStatus) => void;
  onFillAndClose: () => void;
  onClose: () => void;
}

function extractHost(rawUrl: string): string {
  try {
    return new URL(rawUrl).hostname.toLowerCase().replace(/^www\./, '');
  } catch {
    return '';
  }
}

function domainMatches(pattern: string, host: string): boolean {
  const p = pattern.trim().toLowerCase().replace(/^www\./, '');
  if (!p || !host) return false;
  return host === p || host.endsWith(`.${p}`);
}

export const VaultModal: React.FC<VaultModalProps> = ({
  activeUrl,
  hasLiveWebTab,
  status,
  onStatusChange,
  onFillAndClose,
  onClose,
}) => {
  const [masterPw, setMasterPw] = useState('');
  const [confirmPw, setConfirmPw] = useState('');
  const [entries, setEntries] = useState<VaultEntry[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [info, setInfo] = useState<string | null>(null);
  const infoTimerRef = useRef<number | null>(null);
  const [confirmDeleteId, setConfirmDeleteId] = useState<string | null>(null);

  const [editingEntry, setEditingEntry] = useState<VaultEntry | 'new' | null>(null);
  const [formTitle, setFormTitle] = useState('');
  const [formUser, setFormUser] = useState('');
  const [formPass, setFormPass] = useState('');
  const [formDomains, setFormDomains] = useState('');
  const [formNotes, setFormNotes] = useState('');
  const [showPassIds, setShowPassIds] = useState<Set<string>>(new Set());

  const [changeMasterMode, setChangeMasterMode] = useState(false);
  const [currentMaster, setCurrentMaster] = useState('');
  const [nextMaster, setNextMaster] = useState('');

  const currentHost = useMemo(() => extractHost(activeUrl), [activeUrl]);

  useEffect(() => {
    if (status.unlocked) {
      void siteSangamApi.vault.list().then((res) => {
        if (res.ok) setEntries(res.entries);
      });
    } else {
      setEntries([]);
    }
  }, [status.unlocked]);

  const matchingEntries = useMemo(() => {
    if (!currentHost) return [];
    return entries.filter((e) => e.domains.some((d) => domainMatches(d, currentHost)));
  }, [entries, currentHost]);

  const handleCreateOrUnlock = async (e: React.FormEvent) => {
    e.preventDefault();
    setError(null);
    if (!status.exists) {
      if (masterPw.length < 6) {
        setError('Master password must be at least 6 characters.');
        return;
      }
      if (masterPw !== confirmPw) {
        setError('Master passwords do not match.');
        return;
      }
      const res = await siteSangamApi.vault.create(masterPw);
      if (!res.ok) {
        setError(res.error);
        return;
      }
      setEntries(res.entries);
      setMasterPw('');
      setConfirmPw('');
      onStatusChange(await siteSangamApi.vault.status());
    } else {
      const res = await siteSangamApi.vault.unlock(masterPw);
      if (!res.ok) {
        setError(res.error);
        return;
      }
      setEntries(res.entries);
      setMasterPw('');
      onStatusChange(await siteSangamApi.vault.status());
    }
  };

  const openNewForm = () => {
    setEditingEntry('new');
    setFormTitle(currentHost || '');
    setFormUser('');
    setFormPass('');
    setFormDomains(currentHost || '');
    setFormNotes('');
    setError(null);
  };

  const openEditForm = (entry: VaultEntry) => {
    setEditingEntry(entry);
    setFormTitle(entry.title);
    setFormUser(entry.username);
    setFormPass(entry.password);
    setFormDomains(entry.domains.join(', '));
    setFormNotes(entry.notes);
    setError(null);
  };

  const handleSaveEntry = async (e: React.FormEvent) => {
    e.preventDefault();
    setError(null);
    const payload = {
      title: formTitle,
      username: formUser,
      password: formPass,
      domains: formDomains
        .split(',')
        .map((d) => d.trim())
        .filter(Boolean),
      notes: formNotes,
    };
    const res =
      editingEntry === 'new'
        ? await siteSangamApi.vault.add(payload)
        : editingEntry
          ? await siteSangamApi.vault.update(editingEntry.id, payload)
          : null;
    if (!res) return;
    if (!res.ok) {
      setError(res.error);
      return;
    }
    setEntries(res.entries);
    setEditingEntry(null);
  };

  const showInfo = (msg: string) => {
    if (infoTimerRef.current !== null) {
      window.clearTimeout(infoTimerRef.current);
    }
    setInfo(msg);
    infoTimerRef.current = window.setTimeout(() => {
      infoTimerRef.current = null;
      setInfo(null);
    }, 2500);
  };

  useEffect(() => {
    return () => {
      if (infoTimerRef.current !== null) {
        window.clearTimeout(infoTimerRef.current);
      }
    };
  }, []);

  const handleDelete = async (id: string) => {
    const res = await siteSangamApi.vault.remove(id);
    setConfirmDeleteId(null);
    if (res.ok) setEntries(res.entries);
    else setError(res.error);
  };

  const handleCopy = async (label: string, val: string) => {
    await siteSangamApi.vault.copySecret(val);
    showInfo(`${label} copied (auto-clears in 30s).`);
  };

  const handleFill = async (entryId: string) => {
    setError(null);
    try {
      await siteSangamApi.vault.fillLogin(entryId);
      onFillAndClose();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleChangeMaster = async (e: React.FormEvent) => {
    e.preventDefault();
    setError(null);
    const res = await siteSangamApi.vault.changeMaster(currentMaster, nextMaster);
    if (!res.ok) {
      setError(res.error);
      return;
    }
    setCurrentMaster('');
    setNextMaster('');
    setChangeMasterMode(false);
    showInfo('Master password updated.');
  };

  const toggleReveal = (id: string) => {
    setShowPassIds((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
    siteSangamApi.vault.touch();
  };

  return (
    <div
      className="modal-backdrop"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <div
        className="modal-card"
        style={{ maxWidth: 640 }}
        onClick={() => {
          siteSangamApi.vault.touch();
        }}
      >
        <div className="modal-header">
          <div style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
            <Shield size={16} style={{ color: 'var(--accent)' }} />
            <span>Built-In Password Vault</span>
          </div>
          <div style={{ display: 'flex', alignItems: 'center', gap: 6 }}>
            {status.unlocked && (
              <>
                <button
                  type="button"
                  className="secondary-btn"
                  onClick={() => setChangeMasterMode((v) => !v)}
                  title="Change Master Password"
                >
                  <KeyRound size={13} />
                </button>
                <button
                  type="button"
                  className="secondary-btn"
                  onClick={async () => {
                    await siteSangamApi.vault.lock();
                    onStatusChange(await siteSangamApi.vault.status());
                  }}
                >
                  <Lock size={13} />
                  Lock
                </button>
              </>
            )}
            <button type="button" className="icon-btn" aria-label="Close" onClick={onClose}>
              <X size={16} />
            </button>
          </div>
        </div>

        <div className="modal-body">
          {error && <div className="error-banner">{error}</div>}
          {info && (
            <div style={{ padding: '7px 11px', borderRadius: 7, background: 'rgba(74, 222, 128, 0.14)', color: 'var(--success)', fontSize: 12.5 }}>
              {info}
            </div>
          )}

          {!status.unlocked ? (
            <form onSubmit={handleCreateOrUnlock} style={{ display: 'flex', flexDirection: 'column', gap: 12 }}>
              <p style={{ margin: 0, color: 'var(--text-secondary)', fontSize: 12.5 }}>
                {!status.exists
                  ? 'Set your master password (minimum 6 characters) to encrypt credentials locally with AES-256-GCM + scrypt.'
                  : 'Enter your master password to unlock saved credentials.'}
              </p>
              <div className="field-group">
                <label className="field-label">Master Password</label>
                <input
                  type="password"
                  className="text-input"
                  value={masterPw}
                  onChange={(e) => setMasterPw(e.target.value)}
                  autoFocus
                  placeholder={!status.exists ? 'Minimum 6 characters...' : 'Enter master password...'}
                />
              </div>
              {!status.exists && (
                <div className="field-group">
                  <label className="field-label">Confirm Master Password</label>
                  <input
                    type="password"
                    className="text-input"
                    value={confirmPw}
                    onChange={(e) => setConfirmPw(e.target.value)}
                  />
                </div>
              )}
              <div style={{ display: 'flex', justifyContent: 'flex-end' }}>
                <button type="submit" className="primary-btn">
                  {!status.exists ? 'Create Vault' : 'Unlock Vault'}
                </button>
              </div>
            </form>
          ) : changeMasterMode ? (
            <form onSubmit={handleChangeMaster} style={{ display: 'flex', flexDirection: 'column', gap: 12 }}>
              <div className="field-group">
                <label className="field-label">Current Master Password</label>
                <input
                  type="password"
                  className="text-input"
                  value={currentMaster}
                  onChange={(e) => setCurrentMaster(e.target.value)}
                />
              </div>
              <div className="field-group">
                <label className="field-label">New Master Password (min 6 chars)</label>
                <input
                  type="password"
                  className="text-input"
                  value={nextMaster}
                  onChange={(e) => setNextMaster(e.target.value)}
                />
              </div>
              <div style={{ display: 'flex', gap: 8, justifyContent: 'flex-end' }}>
                <button type="button" className="secondary-btn" onClick={() => setChangeMasterMode(false)}>
                  Cancel
                </button>
                <button type="submit" className="primary-btn">
                  Update Master Password
                </button>
              </div>
            </form>
          ) : editingEntry !== null ? (
            <form onSubmit={handleSaveEntry} style={{ display: 'flex', flexDirection: 'column', gap: 10 }}>
              <div className="field-group">
                <label className="field-label">Title</label>
                <input
                  type="text"
                  className="text-input"
                  value={formTitle}
                  onChange={(e) => setFormTitle(e.target.value)}
                  required
                />
              </div>
              <div className="field-group">
                <label className="field-label">Username / Email</label>
                <input
                  type="text"
                  className="text-input"
                  value={formUser}
                  onChange={(e) => setFormUser(e.target.value)}
                />
              </div>
              <div className="field-group">
                <label className="field-label">Password</label>
                <input
                  type="password"
                  className="text-input"
                  value={formPass}
                  onChange={(e) => setFormPass(e.target.value)}
                />
              </div>
              <div className="field-group">
                <label className="field-label">Domains (comma-separated, e.g. github.com, portal.azure.com)</label>
                <input
                  type="text"
                  className="text-input"
                  value={formDomains}
                  onChange={(e) => setFormDomains(e.target.value)}
                />
              </div>
              <div className="field-group">
                <label className="field-label">Notes</label>
                <textarea
                  rows={3}
                  className="text-input"
                  style={{ resize: 'vertical' }}
                  value={formNotes}
                  onChange={(e) => setFormNotes(e.target.value)}
                />
              </div>
              <div style={{ display: 'flex', gap: 8, justifyContent: 'flex-end' }}>
                <button type="button" className="secondary-btn" onClick={() => setEditingEntry(null)}>
                  Cancel
                </button>
                <button type="submit" className="primary-btn">
                  Save Entry
                </button>
              </div>
            </form>
          ) : (
            <>
              <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center' }}>
                <span style={{ fontSize: 12, color: 'var(--text-secondary)' }}>
                  Auto-locks after {status.autoLockMinutes} minutes idle or on minimize.
                </span>
                <button type="button" className="primary-btn" onClick={openNewForm}>
                  <Plus size={14} />
                  {currentHost ? `Save Login for ${currentHost}` : 'Add Login'}
                </button>
              </div>

              {currentHost && matchingEntries.length > 0 && (
                <div className="field-group">
                  <span className="field-label">Matching Current Site ({currentHost})</span>
                  {matchingEntries.map((e) => (
                    <div key={`match-${e.id}`} className="vault-entry-row" style={{ borderColor: 'var(--bg-selected-border)' }}>
                      <div style={{ minWidth: 0 }}>
                        <div style={{ fontWeight: 600 }}>{e.title}</div>
                        <div style={{ fontSize: 12, color: 'var(--text-secondary)' }}>{e.username || '(no username)'}</div>
                      </div>
                      <div style={{ display: 'flex', gap: 6 }}>
                        {hasLiveWebTab && (
                          <button type="button" className="primary-btn" onClick={() => void handleFill(e.id)}>
                            <UserCheck size={13} />
                            Fill Page
                          </button>
                        )}
                        <button type="button" className="secondary-btn" onClick={() => void handleCopy('Username', e.username)}>
                          Copy User
                        </button>
                        <button type="button" className="secondary-btn" onClick={() => void handleCopy('Password', e.password)}>
                          Copy Pass
                        </button>
                      </div>
                    </div>
                  ))}
                </div>
              )}

              <div className="field-group">
                <span className="field-label">All Vault Entries ({entries.length})</span>
                {entries.length === 0 && (
                  <div style={{ color: 'var(--text-muted)', fontSize: 12.5 }}>No entries saved yet.</div>
                )}
                {entries.map((e) => {
                  const revealed = showPassIds.has(e.id);
                  return (
                    <div key={e.id} className="vault-entry-row">
                      <div style={{ minWidth: 0, flex: 1 }}>
                        <div style={{ fontWeight: 600 }}>{e.title}</div>
                        <div style={{ fontSize: 12, color: 'var(--text-secondary)' }}>
                          {e.username || '(no username)'}
                          {e.domains.length > 0 ? ` • ${e.domains.join(', ')}` : ''}
                        </div>
                        <div style={{ fontSize: 12, fontFamily: 'var(--font-mono)', marginTop: 2 }}>
                          {revealed ? e.password : '••••••••••••'}
                        </div>
                      </div>
                      <div style={{ display: 'flex', gap: 4 }}>
                        <button type="button" className="icon-btn" title={revealed ? 'Hide' : 'Show'} onClick={() => toggleReveal(e.id)}>
                          {revealed ? <EyeOff size={14} /> : <Eye size={14} />}
                        </button>
                        <button type="button" className="icon-btn" title="Copy Password" onClick={() => void handleCopy('Password', e.password)}>
                          <Copy size={14} />
                        </button>
                        <button type="button" className="icon-btn" title="Edit" aria-label="Edit entry" onClick={() => openEditForm(e)}>
                          <Pencil size={14} />
                        </button>
                        {confirmDeleteId === e.id ? (
                          <>
                            <button
                              type="button"
                              className="danger-btn"
                              style={{ padding: '4px 8px', fontSize: 11.5 }}
                              onClick={() => void handleDelete(e.id)}
                            >
                              Delete
                            </button>
                            <button
                              type="button"
                              className="secondary-btn"
                              style={{ padding: '4px 8px', fontSize: 11.5 }}
                              onClick={() => setConfirmDeleteId(null)}
                            >
                              Cancel
                            </button>
                          </>
                        ) : (
                          <button
                            type="button"
                            className="icon-btn"
                            title="Delete"
                            aria-label="Delete entry"
                            onClick={() => setConfirmDeleteId(e.id)}
                          >
                            <Trash2 size={14} style={{ color: 'var(--danger)' }} />
                          </button>
                        )}
                      </div>
                    </div>
                  );
                })}
              </div>
            </>
          )}
        </div>
      </div>
    </div>
  );
};
