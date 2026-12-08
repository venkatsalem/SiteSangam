import React, { useEffect, useMemo, useRef, useState } from 'react';
import DOMPurify from 'dompurify';
import { marked } from 'marked';
import {
  Bold,
  CheckSquare,
  Code,
  Eye,
  Heading2,
  Italic,
  Link2,
  List,
  Lock,
  Pencil,
  Save,
} from 'lucide-react';
import { siteSangamApi } from '../lib/siteSangamApi';

interface NoteViewProps {
  tabId: string;
  title: string;
  onRenameTitle: (nextTitle: string) => void;
}

export const NoteView: React.FC<NoteViewProps> = ({ tabId, title, onRenameTitle }) => {
  const [content, setContent] = useState('');
  const [loading, setLoading] = useState(true);
  // Always open / re-open in read-only mode until the user explicitly clicks Edit.
  const [isEditing, setIsEditing] = useState(false);
  const [titleDraft, setTitleDraft] = useState(title);
  const [savedNotice, setSavedNotice] = useState(false);
  const saveTimerRef = useRef<number | null>(null);
  const textareaRef = useRef<HTMLTextAreaElement | null>(null);

  useEffect(() => {
    setIsEditing(false);
    setTitleDraft(title);
    setLoading(true);
    let cancelled = false;

    void siteSangamApi
      .readNote(tabId)
      .then((text) => {
        if (!cancelled) {
          setContent(text);
          setLoading(false);
        }
      })
      .catch(() => {
        if (!cancelled) {
          setContent('');
          setLoading(false);
        }
      });

    return () => {
      cancelled = true;
      if (saveTimerRef.current !== null) {
        window.clearTimeout(saveTimerRef.current);
        saveTimerRef.current = null;
      }
    };
  }, [tabId]);

  const flushSave = async (nextContent: string) => {
    if (saveTimerRef.current !== null) {
      window.clearTimeout(saveTimerRef.current);
      saveTimerRef.current = null;
    }
    await siteSangamApi.writeNote(tabId, nextContent);
    setSavedNotice(true);
    window.setTimeout(() => setSavedNotice(false), 1200);
  };

  const handleContentChange = (next: string) => {
    setContent(next);
    if (saveTimerRef.current !== null) {
      window.clearTimeout(saveTimerRef.current);
    }
    saveTimerRef.current = window.setTimeout(() => {
      void siteSangamApi.writeNote(tabId, next);
    }, 300);
  };

  const wrapSelection = (before: string, after = '', placeholder = '') => {
    const el = textareaRef.current;
    if (!el) return;
    const start = el.selectionStart;
    const end = el.selectionEnd;
    const selected = content.slice(start, end) || placeholder;
    const next = content.slice(0, start) + before + selected + after + content.slice(end);
    handleContentChange(next);
    window.requestAnimationFrame(() => {
      el.focus();
      const cursorPos = start + before.length + selected.length;
      el.setSelectionRange(cursorPos, cursorPos);
    });
  };

  const renderedHtml = useMemo(() => {
    const source = content.trim()
      ? content
      : '*Empty Markdown note. Click **Edit** above to start writing.*';
    const rawHtml = marked.parse(source, { async: false, breaks: true }) as string;
    return DOMPurify.sanitize(rawHtml);
  }, [content]);

  return (
    <div className="note-view">
      <div className="note-header">
        <div style={{ display: 'flex', alignItems: 'center', gap: 10, minWidth: 0, flex: 1 }}>
          {isEditing ? (
            <input
              type="text"
              className="text-input"
              style={{ maxWidth: 320, padding: '5px 9px' }}
              value={titleDraft}
              onChange={(e) => setTitleDraft(e.target.value)}
              onBlur={() => {
                const clean = titleDraft.trim() || 'Note';
                setTitleDraft(clean);
                onRenameTitle(clean);
              }}
              placeholder="Note title..."
            />
          ) : (
            <strong
              style={{
                fontSize: 15,
                whiteSpace: 'nowrap',
                overflow: 'hidden',
                textOverflow: 'ellipsis',
              }}
            >
              {title}
            </strong>
          )}
          <span className="note-badge" style={{ display: 'inline-flex', alignItems: 'center', gap: 4 }}>
            {isEditing ? (
              <>
                <Pencil size={11} /> Editing Markdown
              </>
            ) : (
              <>
                <Lock size={11} /> Read-Only
              </>
            )}
          </span>
          {savedNotice && <span style={{ fontSize: 11.5, color: 'var(--success)' }}>Saved</span>}
        </div>

        <div style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
          {isEditing ? (
            <>
              <button
                type="button"
                className="secondary-btn"
                onClick={() => void flushSave(content)}
              >
                <Save size={13} />
                Save
              </button>
              <button
                type="button"
                className="primary-btn"
                onClick={() => {
                  const clean = titleDraft.trim() || 'Note';
                  onRenameTitle(clean);
                  void flushSave(content);
                  setIsEditing(false);
                }}
              >
                <Eye size={13} />
                Done (Read-Only)
              </button>
            </>
          ) : (
            <button type="button" className="primary-btn" onClick={() => setIsEditing(true)}>
              <Pencil size={13} />
              Edit
            </button>
          )}
        </div>
      </div>

      {isEditing && !loading && (
        <div
          style={{
            display: 'flex',
            alignItems: 'center',
            gap: 4,
            padding: '6px 18px',
            borderBottom: '1px solid var(--border-subtle)',
            background: 'var(--bg-surface)',
          }}
        >
          <button
            type="button"
            className="icon-btn"
            title="Heading"
            onClick={() => wrapSelection('## ', '', 'Heading')}
          >
            <Heading2 size={14} />
          </button>
          <button
            type="button"
            className="icon-btn"
            title="Bold"
            onClick={() => wrapSelection('**', '**', 'bold text')}
          >
            <Bold size={14} />
          </button>
          <button
            type="button"
            className="icon-btn"
            title="Italic"
            onClick={() => wrapSelection('*', '*', 'italic text')}
          >
            <Italic size={14} />
          </button>
          <button
            type="button"
            className="icon-btn"
            title="Bullet List"
            onClick={() => wrapSelection('\n- ', '', 'List item')}
          >
            <List size={14} />
          </button>
          <button
            type="button"
            className="icon-btn"
            title="Checklist"
            onClick={() => wrapSelection('\n- [ ] ', '', 'Task')}
          >
            <CheckSquare size={14} />
          </button>
          <button
            type="button"
            className="icon-btn"
            title="Code Block"
            onClick={() => wrapSelection('\n```\n', '\n```\n', 'code')}
          >
            <Code size={14} />
          </button>
          <button
            type="button"
            className="icon-btn"
            title="Link"
            onClick={() => wrapSelection('[', '](https://)', 'link text')}
          >
            <Link2 size={14} />
          </button>
        </div>
      )}

      <div className="note-body">
        {loading ? (
          <div style={{ color: 'var(--text-muted)' }}>Loading note...</div>
        ) : isEditing ? (
          <div className="note-editor-wrap">
            <textarea
              ref={textareaRef}
              className="note-textarea"
              value={content}
              onChange={(e) => handleContentChange(e.target.value)}
              onKeyDown={(e) => {
                if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 's') {
                  e.preventDefault();
                  void flushSave(content);
                }
              }}
              placeholder="# Note heading&#10;&#10;Write Markdown notes here..."
              autoFocus
            />
          </div>
        ) : (
          <article
            className="note-readonly-prose"
            dangerouslySetInnerHTML={{ __html: renderedHtml }}
          />
        )}
      </div>
    </div>
  );
};
