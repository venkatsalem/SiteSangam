import React, { useCallback, useEffect, useRef, useState } from 'react';
import type { PopoutWindowInfo } from '../../shared/types';
import { installShellZoomShortcuts, siteSangamApi } from '../lib/siteSangamApi';
import { TitleBar } from './TitleBar';

// Windows draws no title bar for this app; the tab's own window draws the same one as
// the main and workspace windows, with the page below it.
const isWindows = navigator.userAgent.includes('Windows');

/** The shell of a window that holds one popped-out tab: a title bar and the page's area. */
export const PopoutShell: React.FC = () => {
  const [info, setInfo] = useState<PopoutWindowInfo | null>(null);
  const [title, setTitle] = useState('');
  const [systemDark, setSystemDark] = useState(
    () => window.matchMedia('(prefers-color-scheme: dark)').matches
  );
  const stageRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    let cancelled = false;
    let timer = 0;
    const load = () => {
      void siteSangamApi
        .popoutWindowInfo()
        .then((next) => {
          if (cancelled) return;
          setInfo(next);
          setTitle(next.title);
        })
        .catch(() => {
          // The page is still being moved into this window; ask again shortly.
          if (!cancelled) timer = window.setTimeout(load, 120);
        });
    };
    load();
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, []);

  useEffect(() => {
    const mq = window.matchMedia('(prefers-color-scheme: dark)');
    const onChange = (e: MediaQueryListEvent) => setSystemDark(e.matches);
    mq.addEventListener('change', onChange);
    return () => mq.removeEventListener('change', onChange);
  }, []);

  const themePreference = info
    ? info.workspaceTheme !== 'system'
      ? info.workspaceTheme
      : info.appTheme
    : 'system';
  const resolvedTheme =
    themePreference === 'system' ? (systemDark ? 'dark' : 'light') : themePreference;

  useEffect(() => {
    document.documentElement.setAttribute('data-theme', resolvedTheme);
    if (info) void siteSangamApi.setThemeSource(info.appTheme, info.workspaceTheme).catch(() => {});
  }, [resolvedTheme, info]);

  useEffect(() => {
    if (!info) return;
    return siteSangamApi.onTabTitleChanged((ev) => {
      if (ev.tabId === info.tabId) setTitle(ev.title);
    });
  }, [info]);

  const pushBounds = useCallback(() => {
    const el = stageRef.current;
    if (!el) return;
    const r = el.getBoundingClientRect();
    void siteSangamApi
      .syncViewport({
        x: r.left,
        y: r.top,
        width: r.width,
        height: r.height,
        viewportWidth: document.documentElement.clientWidth || window.innerWidth,
        viewportHeight: document.documentElement.clientHeight || window.innerHeight,
        devicePixelRatio: window.devicePixelRatio,
      })
      .catch(() => {});
  }, []);

  useEffect(() => {
    installShellZoomShortcuts(() => {
      window.requestAnimationFrame(pushBounds);
      window.setTimeout(pushBounds, 60);
    });
    pushBounds();
    const onResize = () => pushBounds();
    window.addEventListener('resize', onResize);
    const unsub = siteSangamApi.onWindowRestored(() => {
      window.requestAnimationFrame(pushBounds);
      window.setTimeout(pushBounds, 60);
    });
    const timers = [window.setTimeout(pushBounds, 60), window.setTimeout(pushBounds, 250)];
    return () => {
      window.removeEventListener('resize', onResize);
      unsub();
      timers.forEach((timer) => window.clearTimeout(timer));
    };
  }, [pushBounds]);

  // On macOS the title/Bring Back bar only appears once the tab info arrives, which moves
  // the content area down; report the new bounds so the page does not cover the bar.
  useEffect(() => {
    if (!info) return;
    const raf = window.requestAnimationFrame(pushBounds);
    const timer = window.setTimeout(pushBounds, 60);
    return () => {
      window.cancelAnimationFrame(raf);
      window.clearTimeout(timer);
    };
  }, [info, pushBounds]);

  return (
    <div className="app-frame popout-frame">
      {isWindows && (
        <TitleBar
          title={title || info?.title}
          onBringBack={
            info ? () => void siteSangamApi.dockTab(info.tabId).catch(() => {}) : undefined
          }
        />
      )}
      {!isWindows && info && (
        <div className="popout-mac-bar">
          <span className="popout-mac-title">{title || info.title}</span>
          <button
            type="button"
            title="Bring tab back to its window"
            onClick={() => void siteSangamApi.dockTab(info.tabId).catch(() => {})}
          >
            Bring Tab Back
          </button>
        </div>
      )}
      <div className="content-stage" ref={stageRef} />
    </div>
  );
};
