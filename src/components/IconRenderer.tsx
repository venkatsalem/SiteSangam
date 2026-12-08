import React, { useEffect, useMemo, useState } from 'react';
import {
  Activity,
  BarChart3,
  Bell,
  Bookmark,
  BookOpen,
  Bot,
  Box,
  Briefcase,
  Bug,
  Calendar,
  Cloud,
  Code2,
  Compass,
  Cpu,
  CreditCard,
  Database,
  FileCode2,
  FileText,
  Flame,
  FolderGit2,
  Gamepad2,
  Globe,
  GraduationCap,
  Heart,
  Home,
  Inbox,
  KeyRound,
  Layers,
  LayoutDashboard,
  Lock,
  Mail,
  MessageSquare,
  Music,
  Rocket,
  Server,
  Settings,
  Shield,
  ShoppingBag,
  Sparkles,
  Star,
  Terminal,
  Video,
  Wrench,
  type LucideIcon,
} from 'lucide-react';
import type { IconSpec } from '../../shared/types';
import { siteSangamApi } from '../lib/siteSangamApi';

export const LUCIDE_ICON_MAP: Record<string, LucideIcon> = {
  Globe,
  Layers,
  Briefcase,
  Code2,
  Terminal,
  Database,
  Server,
  Cloud,
  Shield,
  KeyRound,
  Lock,
  FolderGit2,
  FileCode2,
  FileText,
  BookOpen,
  Mail,
  Inbox,
  MessageSquare,
  Calendar,
  Bot,
  Sparkles,
  Cpu,
  Activity,
  BarChart3,
  LayoutDashboard,
  Compass,
  Rocket,
  Flame,
  Star,
  Heart,
  Home,
  Bookmark,
  Bell,
  Bug,
  Box,
  CreditCard,
  ShoppingBag,
  Music,
  Video,
  Gamepad2,
  GraduationCap,
  Wrench,
  Settings,
};

const customImageCache = new Map<string, string>();

interface IconRendererProps {
  icon: IconSpec | null | undefined;
  faviconUrl?: string | null;
  tabUrl?: string;
  fallbackKind?: 'web' | 'note' | 'workspace';
  size?: number;
}

function getHighResFaviconFallback(tabUrl?: string): string | null {
  if (!tabUrl) return null;
  try {
    const parsed = new URL(tabUrl);
    if (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') return null;
    if (!parsed.hostname || parsed.hostname === 'localhost') return null;
    return `https://www.google.com/s2/favicons?domain=${encodeURIComponent(parsed.hostname)}&sz=64`;
  } catch {
    return null;
  }
}

export const IconRenderer: React.FC<IconRendererProps> = ({
  icon,
  faviconUrl,
  tabUrl,
  fallbackKind = 'web',
  size = 16,
}) => {
  const [imgDataUrl, setImgDataUrl] = useState<string | null>(null);
  const [faviconStage, setFaviconStage] = useState<'primary' | 's2' | 'failed'>('primary');

  const s2Fallback = useMemo(() => getHighResFaviconFallback(tabUrl), [tabUrl]);

  useEffect(() => {
    setFaviconStage(faviconUrl ? 'primary' : s2Fallback ? 's2' : 'failed');
  }, [faviconUrl, s2Fallback]);

  useEffect(() => {
    if (!icon || icon.kind !== 'image' || !icon.value) {
      setImgDataUrl(null);
      return;
    }
    const cached = customImageCache.get(icon.value);
    if (cached) {
      setImgDataUrl(cached);
      return;
    }
    let cancelled = false;
    void siteSangamApi
      .readCustomIcon(icon.value)
      .then((url) => {
        customImageCache.set(icon.value, url);
        if (!cancelled) setImgDataUrl(url);
      })
      .catch(() => {
        if (!cancelled) setImgDataUrl(null);
      });
    return () => {
      cancelled = true;
    };
  }, [icon]);

  if (icon?.kind === 'emoji' && icon.value) {
    return (
      <span
        style={{
          fontSize: size,
          lineHeight: 1,
          width: size + 2,
          textAlign: 'center',
          display: 'inline-block',
          flexShrink: 0,
        }}
      >
        {icon.value}
      </span>
    );
  }

  if (icon?.kind === 'image' && imgDataUrl) {
    return (
      <img
        src={imgDataUrl}
        alt=""
        width={size}
        height={size}
        style={{ borderRadius: 4, objectFit: 'cover', flexShrink: 0 }}
      />
    );
  }

  if (icon?.kind === 'lucide') {
    const Comp = LUCIDE_ICON_MAP[icon.value] ?? Globe;
    return (
      <Comp
        size={size}
        strokeWidth={1.9}
        style={{ flexShrink: 0, color: icon.color || undefined }}
      />
    );
  }

  if (fallbackKind === 'web') {
    const activeSrc =
      faviconStage === 'primary'
        ? faviconUrl
        : faviconStage === 's2'
          ? s2Fallback
          : null;
    if (activeSrc) {
      return (
        <img
          src={activeSrc}
          alt=""
          width={size}
          height={size}
          onError={() => {
            setFaviconStage((prev) =>
              prev === 'primary' && s2Fallback ? 's2' : 'failed'
            );
          }}
          style={{ borderRadius: 3, objectFit: 'contain', flexShrink: 0 }}
        />
      );
    }
  }

  if (fallbackKind === 'note') {
    return (
      <FileText
        size={size}
        strokeWidth={1.9}
        style={{ flexShrink: 0, color: 'var(--accent)' }}
      />
    );
  }
  if (fallbackKind === 'workspace') {
    return <Layers size={size} strokeWidth={1.9} style={{ flexShrink: 0 }} />;
  }
  return <Globe size={size} strokeWidth={1.9} style={{ flexShrink: 0 }} />;
};
