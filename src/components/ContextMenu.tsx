import React, { useEffect, useLayoutEffect, useRef, useState } from 'react';

export interface ContextMenuItem {
  id: string;
  label: string;
  checked?: boolean;
  danger?: boolean;
  separatorBefore?: boolean;
  sectionTitle?: string;
  onSelect: () => void;
}

interface ContextMenuProps {
  x: number;
  y: number;
  items: ContextMenuItem[];
  onClose: () => void;
}

export const ContextMenu: React.FC<ContextMenuProps> = ({ x, y, items, onClose }) => {
  const menuRef = useRef<HTMLDivElement | null>(null);
  const [pos, setPos] = useState<{ left: number; top: number }>({ left: x, top: y });

  useLayoutEffect(() => {
    const el = menuRef.current;
    if (!el) return;
    const rect = el.getBoundingClientRect();
    const pad = 8;
    let nextLeft = x;
    let nextTop = y;

    if (nextLeft + rect.width + pad > window.innerWidth) {
      nextLeft = Math.max(pad, x - rect.width);
    }
    if (nextTop + rect.height + pad > window.innerHeight) {
      nextTop = Math.max(pad, window.innerHeight - rect.height - pad);
    }
    nextLeft = Math.max(pad, Math.min(nextLeft, window.innerWidth - rect.width - pad));
    nextTop = Math.max(pad, Math.min(nextTop, window.innerHeight - rect.height - pad));

    setPos({ left: nextLeft, top: nextTop });
  }, [x, y, items]);

  useEffect(() => {
    const onPointerDown = (e: MouseEvent) => {
      if (menuRef.current && !menuRef.current.contains(e.target as Node)) {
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

  return (
    <div
      ref={menuRef}
      className="ctx-menu"
      style={{ left: pos.left, top: pos.top }}
      onContextMenu={(e) => e.preventDefault()}
    >
      {items.map((item) => (
        <React.Fragment key={item.id}>
          {item.separatorBefore && <div className="ctx-sep" />}
          {item.sectionTitle && <div className="ctx-label">{item.sectionTitle}</div>}
          <button
            type="button"
            className={`ctx-item ${item.danger ? 'danger' : ''}`}
            onClick={() => {
              onClose();
              item.onSelect();
            }}
          >
            <span>{item.label}</span>
            {item.checked && <span style={{ color: 'var(--accent)' }}>✓</span>}
          </button>
        </React.Fragment>
      ))}
    </div>
  );
};
