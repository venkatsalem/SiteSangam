# SiteSangam

Lightweight cross-platform **multi-workspace, multi-session browser manager** powered by the OS native browser engine (**Edge WebView2** on Windows, **WKWebView / Safari** on macOS 14+), built with **Tauri v2 + Rust + React + TypeScript**.

## Features

- **Native OS Browser Engine:** Uses the system WebView directly (no bundled Chromium), so Edge/Safari OS updates apply automatically with a tiny app footprint.
- **Workspaces & Isolated Sessions:** Organize tabs into Workspaces on the left rail. Each workspace has a default session (cookies, storage, logins), and any tab can inherit it or switch to an isolated session profile on demand.
- **Tab Pinning & Custom Icons:** Pin tabs per workspace (`pinned` tabs appear first) and customize any workspace or tab icon (Lucide icons, Emoji, uploaded PNG/SVG/JPG/WEBP, or site favicon).
- **2-Minute Auto-Hibernation:** Inactive background tabs (including pinned tabs unless marked **Awake**) automatically hibernate after **2 minutes** (configurable in Settings), closing their native WebView to reclaim RAM and CPU while keeping session state intact.
- **Markdown Notes Tabs:** Convert any new tab into a persistent Markdown note (`notes/<tab-id>.md`). Re-opening or switching back to a note always opens in **Read-Only** rendered Markdown until you click **Edit**.
- **Ad & Tracker Blocking:** Site views block requests listed in EasyList and EasyPrivacy, downloaded on first run and refreshed every few days. Turn it off for one site with the **Ads** button in the toolbar, or everywhere in Settings.
- **Per-Tab Website Theme:** Right-click a tab to tell its website to use a light or dark theme, independently of other tabs. Only sites that follow the system theme respond.
- **Memory Readout (Windows):** The sidebar shows the app's private memory, including its WebView2 processes; click it for a per-session breakdown.
- **System Tray:** Closing the window hides it to the system tray (configurable in Settings); click the tray icon or menu to restore, hibernate inactive tabs, lock the vault, or quit.
- **Built-In Encrypted Vault:** Set a master password (minimum 6 characters) to store domain-matched logins encrypted locally with `scrypt` (`N=131072, r=8, p=1`) + `AES-256-GCM`, 1-click **Fill Page** / copy with 30-second clipboard clear, and 5-minute idle lock.

## Prerequisites & Local Build

- [Node.js](https://nodejs.org/) 20+
- [Rust](https://rustup.rs/) (`rustup` / `cargo` stable)
  - **Windows:** Microsoft Visual Studio C++ Build Tools & WebView2 Runtime
  - **macOS:** **macOS 14+ (Sonoma)** for multi-session `WKWebsiteDataStore` isolation & Xcode Command Line Tools (`xcode-select --install`)

```bash
npm install
npm run tauri dev      # Run in development
npm run tauri build    # Build native release binary / installer bundle
```

## Desktop Shortcuts & Clean Build

```bash
npm run shortcut                   # Desktop + Start Menu (Windows) or /Applications + Desktop alias (macOS)
npm run shortcut -- --build        # Force rebuild before creating/updating shortcuts
npm run shortcut -- --desktop      # Desktop shortcut/alias only
npm run shortcut -- --startmenu    # Start Menu shortcut only (Windows)
npm run shortcut -- --applications # Install into /Applications only (macOS)
```

Clean build artifacts:

```bash
npm run clean                      # Remove dist and Rust build artifacts (src-tauri/target)
npm run clean -- --keep-rust       # Remove dist/ bundles while keeping Rust target cache
```
