import React, { useEffect, useMemo, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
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
  X,
} from 'lucide-react';
import { siteSangamApi } from '../lib/siteSangamApi';

interface NoteViewProps {
  tabId: string;
  title: string;
  onRenameTitle: (nextTitle: string) => void;
  onOpenLink: (url: string) => void;
  /** Element in the tab bar row that holds the note's title and edit buttons. */
  headerSlot: HTMLElement | null;
}

export const NoteView: React.FC<NoteViewProps> = ({
  tabId,
  title,
  onRenameTitle,
  onOpenLink,
  headerSlot,
}) => {
  const [savedContent, setSavedContent] = useState('');
  const [draftContent, setDraftContent] = useState('');
  const [loading, setLoading] = useState(true);
  // Always open / re-open in read-only mode until the user explicitly clicks Edit.
  const [isEditing, setIsEditing] = useState(false);
  const [titleDraft, setTitleDraft] = useState(title);
  const [savedNotice, setSavedNotice] = useState(false);
  const [saveError, setSaveError] = useState<string | null>(null);
  const textareaRef = useRef<HTMLTextAreaElement | null>(null);

  useEffect(() => {
    setIsEditing(false);
    setSavedContent('');
    setDraftContent('');
    setTitleDraft(title);
    setSavedNotice(false);
    setSaveError(null);
    setLoading(true);
    let cancelled = false;

    void siteSangamApi
      .readNote(tabId)
      .then((text) => {
        if (!cancelled) {
          setSavedContent(text);
          setDraftContent(text);
          setLoading(false);
        }
      })
      .catch(() => {
        if (!cancelled) {
          setSavedContent('');
          setDraftContent('');
          setLoading(false);
        }
      });

    return () => {
      cancelled = true;
    };
  }, [tabId]);

  useEffect(() => {
    if (!isEditing) {
      setTitleDraft(title);
    }
  }, [isEditing, title]);

  const normalizedTitleDraft = titleDraft.trim() || 'Note';
  const hasUnsavedChanges =
    isEditing && (draftContent !== savedContent || normalizedTitleDraft !== title);

  const handleSave = async (exitAfterSave: boolean) => {
    setSaveError(null);
    try {
      await siteSangamApi.writeNote(tabId, draftContent);
      setSavedContent(draftContent);
      if (normalizedTitleDraft !== title) {
        onRenameTitle(normalizedTitleDraft);
      }
      setTitleDraft(normalizedTitleDraft);
      setSavedNotice(true);
      window.setTimeout(() => setSavedNotice(false), 1200);
      if (exitAfterSave) {
        setIsEditing(false);
      }
    } catch (err) {
      setSaveError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleCancel = () => {
    setDraftContent(savedContent);
    setTitleDraft(title);
    setSavedNotice(false);
    setSaveError(null);
    setIsEditing(false);
  };

  const wrapSelection = (before: string, after = '', placeholder = '') => {
    const el = textareaRef.current;
    if (!el) return;
    const start = el.selectionStart;
    const end = el.selectionEnd;
    const selected = draftContent.slice(start, end) || placeholder;
    const next = draftContent.slice(0, start) + before + selected + after + draftContent.slice(end);
    setDraftContent(next);
    window.requestAnimationFrame(() => {
      el.focus();
      const cursorPos = start + before.length + selected.length;
      el.setSelectionRange(cursorPos, cursorPos);
    });
  };

  const prefixSelectedLines = (prefix: string, placeholder: string) => {
    const el = textareaRef.current;
    if (!el) return;
    const start = el.selectionStart;
    const end = el.selectionEnd;
    const lineStart = draftContent.lastIndexOf('\n', Math.max(0, start - 1)) + 1;
    const nextNewline = draftContent.indexOf('\n', end);
    const lineEnd = nextNewline === -1 ? draftContent.length : nextNewline;
    const block = draftContent.slice(lineStart, lineEnd);
    const lines = block ? block.split('\n') : [placeholder];
    const prefixed = lines.map((line) => `${prefix}${line}`).join('\n');
    const next = draftContent.slice(0, lineStart) + prefixed + draftContent.slice(lineEnd);
    setDraftContent(next);
    window.requestAnimationFrame(() => {
      el.focus();
      const cursorPos = lineStart + prefixed.length;
      el.setSelectionRange(cursorPos, cursorPos);
    });
  };

  const renderedHtml = useMemo(() => {
    const source = savedContent.trim()
      ? savedContent
      : '*Empty Markdown note. Click **Edit** above to start writing.*';
    const rawHtml = marked.parse(source, { async: false, breaks: true }) as string;
    return DOMPurify.sanitize(rawHtml);
  }, [savedContent]);

  // Shown in the tab bar row, where web tabs have their address bar.
  const header = (
    <>
      <div className="url-form note-title-field">
        {isEditing ? (
          <>
            <Pencil size={12} style={{ flexShrink: 0 }} />
            <input
              type="text"
              className="url-input"
              value={titleDraft}
              onChange={(e) => setTitleDraft(e.target.value)}
              placeholder="Note title..."
              aria-label="Note title"
            />
          </>
        ) : (
          <>
            <strong className="note-title-text" title={title}>
              {title}
            </strong>
            <span className="note-badge">
              <Lock size={11} /> Read-Only
            </span>
          </>
        )}
        {hasUnsavedChanges && (
          <span className="note-save-state" style={{ color: 'var(--warning)' }}>
            Unsaved
          </span>
        )}
        {savedNotice && (
          <span className="note-save-state" style={{ color: 'var(--success)' }}>
            Saved
          </span>
        )}
      </div>

      {isEditing ? (
        <>
          <button
            type="button"
            className="toolbar-pill-btn"
            title="Discard unsaved changes and return to Read-Only"
            onClick={handleCancel}
          >
            <X size={13} />
            Cancel
          </button>
          <button
            type="button"
            className="toolbar-pill-btn"
            title="Save (Ctrl/Cmd+S)"
            onClick={() => void handleSave(false)}
          >
            <Save size={13} />
            Save
          </button>
          <button
            type="button"
            className="toolbar-pill-btn active"
            title="Save and return to Read-Only"
            onClick={() => void handleSave(true)}
          >
            <Eye size={13} />
            Done
          </button>
        </>
      ) : (
        <button
          type="button"
          className="toolbar-pill-btn"
          title="Edit Note"
          aria-label="Edit Note"
          onClick={() => {
            setDraftContent(savedContent);
            setTitleDraft(title);
            setIsEditing(true);
          }}
        >
          <Pencil size={13} />
          Edit
        </button>
      )}
    </>
  );

  return (
    <div className="note-view">
      {headerSlot && createPortal(header, headerSlot)}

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
            onClick={() => prefixSelectedLines('- ', 'List item')}
          >
            <List size={14} />
          </button>
          <button
            type="button"
            className="icon-btn"
            title="Checklist"
            onClick={() => prefixSelectedLines('- [ ] ', 'Task')}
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

      {saveError && (
        <div className="error-banner" style={{ margin: '10px 18px 0' }}>
          Failed to save note: {saveError}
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
              value={draftContent}
              onChange={(e) => setDraftContent(e.target.value)}
              onKeyDown={(e) => {
                if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 's') {
                  e.preventDefault();
                  void handleSave(false);
                }
              }}
              placeholder="# Note heading&#10;&#10;Write Markdown notes here..."
              autoFocus
            />
          </div>
        ) : (
          <article
            className="note-readonly-prose"
            onClick={(e) => {
              const anchor = (e.target as HTMLElement | null)?.closest('a');
              if (!anchor) return;
              e.preventDefault();
              const href = anchor.getAttribute('href')?.trim() || '';
              if (href.startsWith('http://') || href.startsWith('https://')) {
                onOpenLink(href);
              }
            }}
            dangerouslySetInnerHTML={{ __html: renderedHtml }}
          />
        )}
      </div>
    </div>
  );
};
