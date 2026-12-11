import { flushSync } from 'react-dom';
import { createRoot } from 'react-dom/client';
import { Layers } from 'lucide-react';
import type { IconSpec } from '../../shared/types';
import { LUCIDE_ICON_MAP } from '../components/IconRenderer';
import { siteSangamApi } from './siteSangamApi';

const WINDOW_ICON_SIZE = 64;
const SHORTCUT_ICON_SIZE = 256;

function loadImage(src: string): Promise<HTMLImageElement> {
  return new Promise((resolve, reject) => {
    const image = new Image();
    image.onload = () => resolve(image);
    image.onerror = () => reject(new Error('Could not draw the workspace icon.'));
    image.src = src;
  });
}

/** One of the built-in line icons, in white. */
async function glyphImage(name: string, size: number): Promise<HTMLImageElement> {
  // flushSync cannot be used while React is still rendering, so wait for it to finish.
  await new Promise((resolve) => window.setTimeout(resolve, 0));
  const Glyph = LUCIDE_ICON_MAP[name] ?? Layers;
  const host = document.createElement('div');
  const root = createRoot(host);
  flushSync(() => root.render(<Glyph size={size} strokeWidth={2.4} />));
  const svg = host.querySelector('svg');
  const markup = svg
    ? new XMLSerializer().serializeToString(svg).replace(/currentColor/g, '#ffffff')
    : '';
  root.unmount();
  return loadImage(`data:image/svg+xml;charset=utf-8,${encodeURIComponent(markup)}`);
}

/**
 * The workspace's icon as a square image. `color` is behind built-in icons; emoji and custom
 * images are used as they are.
 */
async function drawWorkspaceIcon(
  icon: IconSpec,
  color: string,
  size: number
): Promise<CanvasRenderingContext2D> {
  const canvas = document.createElement('canvas');
  canvas.width = size;
  canvas.height = size;
  const ctx = canvas.getContext('2d');
  if (!ctx) throw new Error('Could not draw the workspace icon.');

  if (icon.kind === 'emoji' && icon.value) {
    ctx.font = `${size * 0.8}px "Segoe UI Emoji", "Apple Color Emoji", sans-serif`;
    ctx.textAlign = 'center';
    ctx.textBaseline = 'middle';
    ctx.fillText(icon.value, size / 2, size * 0.56);
  } else if (icon.kind === 'image' && icon.value) {
    const image = await loadImage(await siteSangamApi.readCustomIcon(icon.value));
    ctx.drawImage(image, 0, 0, size, size);
  } else {
    // A filled tile stands out on light and dark backgrounds alike.
    ctx.fillStyle = color;
    ctx.beginPath();
    ctx.roundRect(0, 0, size, size, size * 0.22);
    ctx.fill();
    const inset = size * 0.16;
    ctx.drawImage(
      await glyphImage(icon.value, size),
      inset,
      inset,
      size - inset * 2,
      size - inset * 2
    );
  }
  return ctx;
}

/** Shows the workspace's icon on this window and its taskbar button. */
export async function setWorkspaceWindowIcon(icon: IconSpec, color: string): Promise<void> {
  const ctx = await drawWorkspaceIcon(icon, color, WINDOW_ICON_SIZE);
  const { data } = ctx.getImageData(0, 0, WINDOW_ICON_SIZE, WINDOW_ICON_SIZE);
  await siteSangamApi.setWindowIcon(Array.from(data), WINDOW_ICON_SIZE);
}

/** Puts a shortcut with the workspace's icon on the desktop. Returns the shortcut's name. */
export async function createWorkspaceShortcut(
  workspaceId: string,
  icon: IconSpec,
  color: string
): Promise<string> {
  const ctx = await drawWorkspaceIcon(icon, color, SHORTCUT_ICON_SIZE);
  const blob = await new Promise<Blob | null>((resolve) => ctx.canvas.toBlob(resolve));
  if (!blob) throw new Error('Could not draw the workspace icon.');
  const png = Array.from(new Uint8Array(await blob.arrayBuffer()));
  return siteSangamApi.createWorkspaceShortcut(workspaceId, png);
}
