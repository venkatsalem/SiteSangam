import React, { useEffect, useState } from 'react';
import { Copy, Minus, Square, X } from 'lucide-react';
import type { Workspace } from '../../shared/types';
import { siteSangamApi } from '../lib/siteSangamApi';
import { IconRenderer } from './IconRenderer';

interface TitleBarProps {
  /** The workspace this window is showing. */
  workspace: Workspace | null;
  /** A short confirmation shown for a moment. */
  notice?: string | null;
}

/** Replaces the system title bar, which cannot be made taller. */
export const TitleBar: React.FC<TitleBarProps> = ({ workspace, notice }) => {
  const [maximized, setMaximized] = useState(false);

  useEffect(() => {
    const sync = () => {
      void siteSangamApi.isWindowMaximized().then(setMaximized).catch(() => {});
    };
    sync();
    window.addEventListener('resize', sync);
    return () => window.removeEventListener('resize', sync);
  }, []);

  return (
    <header className="title-bar" data-tauri-drag-region>
      {notice && (
        <div className="title-bar-notice" role="status">
          {notice}
        </div>
      )}
      {workspace && (
        <div className="title-bar-workspace">
          <IconRenderer icon={workspace.icon} fallbackKind="workspace" size={18} />
          <span>{workspace.name}</span>
        </div>
      )}
      <div className="title-bar-controls">
        <button
          type="button"
          aria-label="Minimize"
          title="Minimize"
          onClick={() => void siteSangamApi.minimizeWindow()}
        >
          <Minus size={16} strokeWidth={1.6} />
        </button>
        <button
          type="button"
          aria-label={maximized ? 'Restore' : 'Maximize'}
          title={maximized ? 'Restore' : 'Maximize'}
          onClick={() => void siteSangamApi.toggleMaximizeWindow()}
        >
          {maximized ? <Copy size={13} strokeWidth={1.6} /> : <Square size={13} strokeWidth={1.6} />}
        </button>
        <button
          type="button"
          className="close"
          aria-label="Close"
          title="Close"
          onClick={() => void siteSangamApi.closeWindow()}
        >
          <X size={17} strokeWidth={1.6} />
        </button>
      </div>
    </header>
  );
};
