import React, { useState } from 'react';
import { FileText, Globe, Search } from 'lucide-react';
import type { SessionProfile } from '../../shared/types';

interface NewTabViewProps {
  workspaceName: string;
  session: SessionProfile | undefined;
  onNavigate: (urlOrQuery: string) => void;
  onConvertToNote: () => void;
}

const QUICK_SITES = [
  { label: 'GitHub', url: 'https://github.com' },
  { label: 'DuckDuckGo', url: 'https://duckduckgo.com' },
  { label: 'Wikipedia', url: 'https://en.wikipedia.org' },
];

export const NewTabView: React.FC<NewTabViewProps> = ({
  workspaceName,
  session,
  onNavigate,
  onConvertToNote,
}) => {
  const [input, setInput] = useState('');

  const submit = (e: React.FormEvent) => {
    e.preventDefault();
    if (!input.trim()) return;
    onNavigate(input.trim());
  };

  return (
    <div className="new-tab-stage">
      <div className="new-tab-card">
        <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between' }}>
          <div style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
            <Globe size={18} style={{ color: 'var(--accent)' }} />
            <strong style={{ fontSize: 15 }}>{workspaceName}</strong>
          </div>
          {session && (
            <span className="note-badge" style={{ display: 'inline-flex', alignItems: 'center', gap: 6 }}>
              <span className="session-dot" style={{ background: session.color }} />
              {session.name} Session
            </span>
          )}
        </div>

        <form className="new-tab-search" onSubmit={submit}>
          <input
            type="text"
            className="text-input"
            placeholder="Enter website URL (e.g. github.com) or search query..."
            value={input}
            onChange={(e) => setInput(e.target.value)}
            autoFocus
          />
          <button type="submit" className="primary-btn">
            <Search size={14} />
            Go
          </button>
        </form>

        <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', flexWrap: 'wrap', gap: 10 }}>
          <div style={{ display: 'flex', gap: 6, flexWrap: 'wrap' }}>
            {QUICK_SITES.map((s) => (
              <button
                key={s.url}
                type="button"
                className="secondary-btn"
                onClick={() => onNavigate(s.url)}
              >
                {s.label}
              </button>
            ))}
          </div>

          <button
            type="button"
            className="secondary-btn"
            onClick={onConvertToNote}
            title="Turn this tab into a persistent Markdown note (always re-opens in read-only mode)"
          >
            <FileText size={14} style={{ color: 'var(--accent)' }} />
            Convert to Markdown Note
          </button>
        </div>
      </div>
    </div>
  );
};
