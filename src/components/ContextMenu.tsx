import React, { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { ChevronRight } from 'lucide-react';

export interface ContextMenuItem {
  id: string;
  label: string;
  checked?: boolean;
  danger?: boolean;
  separatorBefore?: boolean;
  sectionTitle?: string;
  /** The current choice, shown beside the name of a submenu. */
  hint?: string;
  /** Items that open to the side instead of doing something. */
  submenu?: ContextMenuItem[];
  onSelect?: () => void;
}

interface ContextMenuProps {
  x: number;
  y: number;
  items: ContextMenuItem[];
  onClose: () => void;
}

/** Long enough to move the pointer diagonally into a submenu without it closing. */
const SUBMENU_DELAY_MS = 180;

interface PanelProps {
  x: number;
  y: number;
  /** Where the right edge goes if the menu does not fit to the right of `x`. */
  flipX: number;
  children: React.ReactNode;
  onMouseEnter?: () => void;
}

/** A floating list that stays inside the window. */
const MenuPanel: React.FC<PanelProps> = ({ x, y, flipX, children, onMouseEnter }) => {
  const ref = useRef<HTMLDivElement | null>(null);
  const [pos, setPos] = useState<{ left: number; top: number }>({ left: x, top: y });

  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const width = el.offsetWidth;
    const height = el.offsetHeight;
    const pad = 8;
    const left = x + width + pad > window.innerWidth ? flipX - width : x;
    setPos({
      left: Math.max(pad, Math.min(left, window.innerWidth - width - pad)),
      top: Math.max(pad, Math.min(y, window.innerHeight - height - pad)),
    });
  }, [x, y, flipX, children]);

  return (
    <div ref={ref} className="ctx-menu" style={pos} onMouseEnter={onMouseEnter}>
      {children}
    </div>
  );
};

export const ContextMenu: React.FC<ContextMenuProps> = ({ x, y, items, onClose }) => {
  const rootRef = useRef<HTMLDivElement | null>(null);
  const timerRef = useRef<number | null>(null);
  const [open, setOpen] = useState<{ id: string; anchor: DOMRect } | null>(null);
  const submenu = open ? items.find((item) => item.id === open.id)?.submenu : undefined;

  const cancelPending = () => {
    if (timerRef.current !== null) {
      window.clearTimeout(timerRef.current);
      timerRef.current = null;
    }
  };

  useEffect(() => {
    setOpen(null);
    return cancelPending;
  }, [items]);

  useEffect(() => {
    const onPointerDown = (e: MouseEvent) => {
      if (rootRef.current && !rootRef.current.contains(e.target as Node)) {
        onClose();
      }
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') onClose();
    };
    window.addEventListener('mousedown', onPointerDown);
    window.addEventListener('keydown', onKeyDown);
    return () => {
      window.removeEventListener('mousedown', onPointerDown);
      window.removeEventListener('keydown', onKeyDown);
    };
  }, [onClose]);

  const renderItem = (item: ContextMenuItem, inSubmenu: boolean) => (
    <React.Fragment key={item.id}>
      {item.separatorBefore && <div className="ctx-sep" />}
      {item.sectionTitle && <div className="ctx-label">{item.sectionTitle}</div>}
      <button
        type="button"
        className={`ctx-item ${item.danger ? 'danger' : ''} ${
          open?.id === item.id ? 'open' : ''
        }`}
        aria-haspopup={item.submenu ? 'menu' : undefined}
        aria-expanded={item.submenu ? open?.id === item.id : undefined}
        onMouseEnter={(e) => {
          if (inSubmenu) return;
          cancelPending();
          const anchor = e.currentTarget.getBoundingClientRect();
          timerRef.current = window.setTimeout(
            () => setOpen(item.submenu ? { id: item.id, anchor } : null),
            SUBMENU_DELAY_MS
          );
        }}
        onClick={(e) => {
          if (item.submenu) {
            cancelPending();
            setOpen({ id: item.id, anchor: e.currentTarget.getBoundingClientRect() });
            return;
          }
          onClose();
          item.onSelect?.();
        }}
      >
        <span className="ctx-item-label">{item.label}</span>
        {item.hint && <span className="ctx-hint">{item.hint}</span>}
        {item.checked && <span style={{ color: 'var(--accent)' }}>✓</span>}
        {item.submenu && <ChevronRight size={13} className="ctx-arrow" />}
      </button>
    </React.Fragment>
  );

  return (
    <div ref={rootRef} onContextMenu={(e) => e.preventDefault()}>
      <MenuPanel x={x} y={y} flipX={x}>
        {items.map((item) => renderItem(item, false))}
      </MenuPanel>
      {open && submenu && (
        <MenuPanel
          key={open.id}
          x={open.anchor.right + 2}
          y={open.anchor.top - 6}
          flipX={open.anchor.left - 2}
          onMouseEnter={cancelPending}
        >
          {submenu.map((item) => renderItem(item, true))}
        </MenuPanel>
      )}
    </div>
  );
};
