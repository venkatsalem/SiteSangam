import React, { useEffect, useRef, useState } from 'react';
import { AppWindow, ArrowDownToLine, Copy, Minus, Plus, Square, X } from 'lucide-react';
import type { Workspace } from '../../shared/types';
import { siteSangamApi } from '../lib/siteSangamApi';
import { IconRenderer } from './IconRenderer';

interface TitleBarProps {
  /** The workspace this window is showing. */
  workspace?: Workspace | null;
  /** When provided (main window), shows all workspaces as tabs in the title bar. */
  workspaces?: Workspace[];
  /** Matches the left workspace sidebar width so tabs align with the main column. */
  railWidth?: number;
  activeWorkspaceId?: string;
  windowedIds?: ReadonlySet<string>;
  onSelectWorkspace?: (id: string) => void;
  onCreateWorkspace?: () => void;
  onWorkspaceContextMenu?: (e: React.MouseEvent, ws: Workspace) => void;
  /** Used instead of a workspace name in a tab's own window. */
  title?: string | null;
  /** A short confirmation shown for a moment. */
  notice?: string | null;
  /** Puts a popped-out tab back in the window it came from. */
  onBringBack?: () => void;
}

/** Replaces the system title bar, which cannot be made taller. */
export const TitleBar: React.FC<TitleBarProps> = ({
  workspace,
  workspaces,
  railWidth,
  activeWorkspaceId,
  windowedIds,
  onSelectWorkspace,
  onCreateWorkspace,
  onWorkspaceContextMenu,
  title,
  notice,
  onBringBack,
}) => {
  const [maximized, setMaximized] = useState(false);
  const stripRef = useRef<HTMLDivElement | null>(null);
  const activeTabRef = useRef<HTMLButtonElement | null>(null);

  useEffect(() => {
    const sync = () => {
      void siteSangamApi.isWindowMaximized().then(setMaximized).catch(() => {});
    };
    sync();
    window.addEventListener('resize', sync);
    return () => window.removeEventListener('resize', sync);
  }, []);

  useEffect(() => {
    const strip = stripRef.current;
    const active = activeTabRef.current;
    if (!strip || !active) return;
    const stripRect = strip.getBoundingClientRect();
    const rect = active.getBoundingClientRect();
    if (rect.left < stripRect.left + 1 || rect.right > stripRect.right - 1) {
      active.scrollIntoView({ block: 'nearest', inline: 'nearest' });
    }
  }, [activeWorkspaceId, workspaces?.length]);

  useEffect(() => {
    const el = stripRef.current;
    if (!el) return;
    const onWheel = (e: WheelEvent) => {
      if (el.scrollWidth <= el.clientWidth + 1) return;
      if (Math.abs(e.deltaY) <= Math.abs(e.deltaX)) return;
      e.preventDefault();
      el.scrollLeft += e.deltaY;
    };
    el.addEventListener('wheel', onWheel, { passive: false });
    return () => el.removeEventListener('wheel', onWheel);
  }, [Boolean(workspaces)]);

  const showWorkspaceTabs = Boolean(workspaces && workspaces.length > 0 && onSelectWorkspace);
  const isRailIconOnly = railWidth !== undefined && railWidth <= 92;

  return (
    <header className="title-bar" data-tauri-drag-region>
      {showWorkspaceTabs ? (
        <div className="title-bar-tabs-wrap">
          <div
            className={`title-bar-rail-slot ${isRailIconOnly ? 'icon-only' : ''}`}
            style={railWidth !== undefined ? { width: railWidth } : undefined}
            data-tauri-drag-region
          >
            {onCreateWorkspace && (
              <button
                type="button"
                className="title-bar-ws-add"
                title="New Workspace"
                aria-label="New Workspace"
                onClick={onCreateWorkspace}
              >
                <Plus size={15} strokeWidth={2.2} />
              </button>
            )}
          </div>
          <div ref={stripRef} className="title-bar-workspaces" role="tablist" aria-label="Workspaces">
            {workspaces!.map((ws) => {
              const isActive = ws.id === activeWorkspaceId;
              const isWindowed = Boolean(windowedIds?.has(ws.id));
              return (
                <button
                  key={ws.id}
                  ref={isActive ? activeTabRef : undefined}
                  type="button"
                  role="tab"
                  aria-selected={isActive}
                  className={`title-bar-ws-tab ${isActive ? 'active' : ''} ${
                    isWindowed ? 'windowed' : ''
                  }`}
                  onClick={() => onSelectWorkspace!(ws.id)}
                  onContextMenu={(e) => {
                    if (!onWorkspaceContextMenu) return;
                    e.preventDefault();
                    onWorkspaceContextMenu(e, ws);
                  }}
                  title={`${ws.name}${
                    isWindowed ? ' — open in its own window, click to show it' : ''
                  } — Right-click for options`}
                >
                  <IconRenderer icon={ws.icon} fallbackKind="workspace" size={15} />
                  <span className="title-bar-ws-name">{ws.name}</span>
                  {isWindowed && <AppWindow size={11} className="title-bar-ws-windowed" />}
                </button>
              );
            })}
          </div>
        </div>
      ) : (
        (workspace || title) && (
          <div className="title-bar-workspace">
            {workspace && (
              <IconRenderer icon={workspace.icon} fallbackKind="workspace" size={18} />
            )}
            <span>{workspace ? workspace.name : title}</span>
          </div>
        )
      )}

      <div className="title-bar-drag-spacer" data-tauri-drag-region>
        {notice && (
          <div className="title-bar-notice" role="status">
            {notice}
          </div>
        )}
      </div>

      <div className="title-bar-controls">
        {onBringBack && (
          <button
            type="button"
            aria-label="Bring tab back"
            title="Bring tab back to its window"
            onClick={onBringBack}
          >
            <ArrowDownToLine size={15} strokeWidth={1.6} />
          </button>
        )}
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
