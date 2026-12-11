import React from 'react';
import ReactDOM from 'react-dom/client';
import { App } from './App';
import { PopoutShell } from './components/PopoutShell';
import { isPopoutWindow } from './lib/siteSangamApi';
import './styles/app.css';

const initialTheme = window.matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light';
document.documentElement.setAttribute('data-theme', initialTheme);

// Tauri's drag handler is off so tabs can be dragged. Without this guard, a file or link
// dropped on the shell would replace the app. In-app drop targets call preventDefault first.
for (const type of ['dragover', 'drop'] as const) {
  window.addEventListener(type, (e) => {
    const types = e.dataTransfer?.types ?? [];
    const editable = e.target instanceof Element && e.target.closest('input, textarea');
    const external = types.includes('Files') || (types.includes('text/uri-list') && !editable);
    if (e.defaultPrevented || !external) return;
    e.preventDefault();
    if (e.dataTransfer) e.dataTransfer.dropEffect = 'none';
  });
}

ReactDOM.createRoot(document.getElementById('root')!).render(
  <React.StrictMode>
    {isPopoutWindow ? <PopoutShell /> : <App />}
  </React.StrictMode>
);
