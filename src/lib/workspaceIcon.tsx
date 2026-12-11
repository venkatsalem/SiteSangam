import { flushSync } from 'react-dom';
import { createRoot } from 'react-dom/client';
import { Layers } from 'lucide-react';
import type { IconSpec } from '../../shared/types';
import { LUCIDE_ICON_MAP } from '../components/IconRenderer';
import { siteSangamApi } from './siteSangamApi';

const SIZE = 64;

function loadImage(src: string): Promise<HTMLImageElement> {
  return new Promise((resolve, reject) => {
    const image = new Image();
    image.onload = () => resolve(image);
    image.onerror = () => reject(new Error('Could not draw the workspace icon.'));
    image.src = src;
  });
}

/** One of the built-in line icons, in white. */
async function glyphImage(name: string): Promise<HTMLImageElement> {
  // flushSync cannot be used while React is still rendering, so wait for it to finish.
  await new Promise((resolve) => window.setTimeout(resolve, 0));
  const Glyph = LUCIDE_ICON_MAP[name] ?? Layers;
  const host = document.createElement('div');
  const root = createRoot(host);
  flushSync(() => root.render(<Glyph size={SIZE} strokeWidth={2.4} />));
  const svg = host.querySelector('svg');
  const markup = svg
    ? new XMLSerializer().serializeToString(svg).replace(/currentColor/g, '#ffffff')
    : '';
  root.unmount();
  return loadImage(`data:image/svg+xml;charset=utf-8,${encodeURIComponent(markup)}`);
}

/**
 * Shows the workspace's icon on this window and its taskbar button. `color` is behind
 * built-in icons; emoji and custom images are used as they are.
 */
export async function setWorkspaceWindowIcon(icon: IconSpec, color: string): Promise<void> {
  const canvas = document.createElement('canvas');
  canvas.width = SIZE;
  canvas.height = SIZE;
  const ctx = canvas.getContext('2d');
  if (!ctx) return;

  if (icon.kind === 'emoji' && icon.value) {
    ctx.font = `52px "Segoe UI Emoji", "Apple Color Emoji", sans-serif`;
    ctx.textAlign = 'center';
    ctx.textBaseline = 'middle';
    ctx.fillText(icon.value, SIZE / 2, SIZE / 2 + 4);
  } else if (icon.kind === 'image' && icon.value) {
    const image = await loadImage(await siteSangamApi.readCustomIcon(icon.value));
    ctx.drawImage(image, 0, 0, SIZE, SIZE);
  } else {
    // A filled tile stands out on light and dark taskbars alike.
    ctx.fillStyle = color;
    ctx.beginPath();
    ctx.roundRect(0, 0, SIZE, SIZE, 14);
    ctx.fill();
    ctx.drawImage(await glyphImage(icon.value), 10, 10, SIZE - 20, SIZE - 20);
  }

  const { data } = ctx.getImageData(0, 0, SIZE, SIZE);
  await siteSangamApi.setWindowIcon(Array.from(data), SIZE);
}
