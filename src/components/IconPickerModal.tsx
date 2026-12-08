import React, { useMemo, useState } from 'react';
import { ImagePlus, RotateCcw, Search, X } from 'lucide-react';
import type { IconSpec } from '../../shared/types';
import { siteSangamApi } from '../lib/siteSangamApi';
import { LUCIDE_ICON_MAP } from './IconRenderer';

interface IconPickerModalProps {
  title: string;
  currentIcon: IconSpec | null | undefined;
  allowResetToFavicon: boolean;
  onSelect: (icon: IconSpec | null) => void;
  onClose: () => void;
}

const EMOJI_PRESETS = [
  '🌐', '💼', '🚀', '⚡', '🔒', '🛠️', '📦', '🧪',
  '📝', '📚', '🧠', '💬', '📊', '🖥️', '☁️', '🔥',
  '🤖', '🎵', '🛒', '💳', '📌', '🌟', '🏠', '🧩',
  '💵', '💰', '🏦', '📈', '🏢', '📋', '🧾', '🎯',
];

const ICON_COLOR_SWATCHES = [
  { label: 'Default', value: '' },
  { label: 'Sky', value: '#38bdf8' },
  { label: 'Indigo', value: '#818cf8' },
  { label: 'Green', value: '#4ade80' },
  { label: 'Amber', value: '#fbbf24' },
  { label: 'Rose', value: '#fb7185' },
  { label: 'Violet', value: '#c084fc' },
];

export const IconPickerModal: React.FC<IconPickerModalProps> = ({
  title,
  currentIcon,
  allowResetToFavicon,
  onSelect,
  onClose,
}) => {
  const [search, setSearch] = useState('');
  const [selectedColor, setSelectedColor] = useState(currentIcon?.color ?? '');
  const [error, setError] = useState<string | null>(null);

  const filteredLucideNames = useMemo(() => {
    const q = search.trim().toLowerCase();
    const names = Object.keys(LUCIDE_ICON_MAP);
    if (!q) return names;
    return names.filter((n) => n.toLowerCase().includes(q));
  }, [search]);

  const handleUploadImage = async () => {
    setError(null);
    try {
      const fileName = await siteSangamApi.pickAndImportIcon();
      if (fileName) {
        onSelect({ kind: 'image', value: fileName });
        onClose();
      }
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  return (
    <div
      className="modal-backdrop"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <div className="modal-card" style={{ maxWidth: 540 }}>
        <div className="modal-header">
          <span>{title}</span>
          <button type="button" className="icon-btn" aria-label="Close" onClick={onClose}>
            <X size={16} />
          </button>
        </div>
        <div className="modal-body">
          {error && <div className="error-banner">{error}</div>}

          <div style={{ display: 'flex', alignItems: 'center', gap: 10 }}>
            <div className="url-form" style={{ flex: 1 }}>
              <Search size={13} style={{ color: 'var(--text-muted)' }} />
              <input
                type="text"
                className="url-input"
                placeholder="Filter icons (e.g. mail, code, cloud, shield)..."
                value={search}
                onChange={(e) => setSearch(e.target.value)}
                autoFocus
              />
            </div>

            <div style={{ display: 'flex', alignItems: 'center', gap: 5 }} title="Icon Accent Color">
              {ICON_COLOR_SWATCHES.map((sw) => {
                const active = selectedColor === sw.value;
                return (
                  <button
                    key={sw.label}
                    type="button"
                    title={sw.label}
                    onClick={() => {
                      setSelectedColor(sw.value);
                      if (currentIcon?.kind === 'lucide') {
                        onSelect({
                          ...currentIcon,
                          color: sw.value || undefined,
                        });
                      }
                    }}
                    style={{
                      width: 18,
                      height: 18,
                      borderRadius: '50%',
                      background: sw.value || 'var(--text-secondary)',
                      border: active ? '2px solid var(--text-primary)' : '1px solid var(--border-strong)',
                    }}
                  />
                );
              })}
            </div>
          </div>

          <div className="field-group">
            <span className="field-label">Crisp Vector Icons</span>
            {filteredLucideNames.length === 0 ? (
              <div style={{ fontSize: 12.5, color: 'var(--text-muted)', padding: '10px 4px' }}>
                No matching icons.
              </div>
            ) : (
              <div className="icon-grid">
                {filteredLucideNames.map((name) => {
                  const Comp = LUCIDE_ICON_MAP[name];
                  const selected = currentIcon?.kind === 'lucide' && currentIcon.value === name;
                  return (
                    <button
                      key={name}
                      type="button"
                      className={`icon-choice ${selected ? 'selected' : ''}`}
                      title={name}
                      aria-label={name}
                      onClick={() => {
                        onSelect({
                          kind: 'lucide',
                          value: name,
                          color: selectedColor || undefined,
                        });
                        onClose();
                      }}
                    >
                      <Comp
                        size={18}
                        strokeWidth={1.9}
                        style={{ color: selectedColor || undefined }}
                      />
                    </button>
                  );
                })}
              </div>
            )}
          </div>

          <div className="field-group">
            <span className="field-label">Emoji Icons</span>
            <div className="icon-grid">
              {EMOJI_PRESETS.map((emoji) => {
                const selected = currentIcon?.kind === 'emoji' && currentIcon.value === emoji;
                return (
                  <button
                    key={emoji}
                    type="button"
                    className={`icon-choice ${selected ? 'selected' : ''}`}
                    aria-label={`Select emoji ${emoji}`}
                    onClick={() => {
                      onSelect({ kind: 'emoji', value: emoji });
                      onClose();
                    }}
                  >
                    {emoji}
                  </button>
                );
              })}
            </div>
          </div>

          <div style={{ display: 'flex', justifyContent: 'space-between', gap: 10, paddingTop: 4 }}>
            <button type="button" className="secondary-btn" onClick={() => void handleUploadImage()}>
              <ImagePlus size={14} />
              Upload Custom Image...
            </button>

            {allowResetToFavicon ? (
              <button
                type="button"
                className="secondary-btn"
                onClick={() => {
                  onSelect(null);
                  onClose();
                }}
              >
                <RotateCcw size={14} />
                Use Site Favicon
              </button>
            ) : (
              <button
                type="button"
                className="secondary-btn"
                onClick={() => {
                  onSelect({ kind: 'lucide', value: 'Layers' });
                  onClose();
                }}
              >
                <RotateCcw size={14} />
                Default Icon
              </button>
            )}
          </div>
        </div>
      </div>
    </div>
  );
};
