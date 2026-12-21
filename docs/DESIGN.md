# RustyFox Design System (`DESIGN.md`)

> Desktop-native, operate-mode email client for Windows 11 ARM64.
> Visual direction: Inspired by macro-inc/macro's crisp 5-tier neutral surface/content ladder, ultra-clean structural chrome, optical icon weight compensation, and keyboard-first speed — adapted for a Thunderbird-style multi-tab email workbench with strict anti-AI-slop hygiene.

## 1. Visual Identity & Anti-AI-Slop Rules

1. **No gradients**: Zero `linear-gradient`, `radial-gradient`, or `conic-gradient` on buttons, cards, badges, or backgrounds.
2. **No purple/indigo AI palettes**: Never use violet/indigo accent hues or neon dark templates.
3. **No fake glass inside content**: Windows 11 native Mica (`window-vibrancy`) applies strictly to the outer window frame/sidebar rail. Message list, reading pane, compose, and management tabs use solid opaque surfaces (`backdrop-filter: none`).
4. **No AI cliché iconography or copy**: Never use `Sparkles`, `Wand2`, `Bot`, or `Brain` icons; never display promotional AI slogans. The MCP control uses quiet factual monospace status (`MCP :47291 · RO` / `RW` / `OFF`).
5. **1px crisp edge-to-edge splitters**: Flat structural hairlines (`1px solid var(--edge)`) separate panes — no nested card-in-card containers or heavy drop shadows (`shadow-xl`/`2xl`).
6. **Clean desktop geometry**: Controls `4px`, sidebar & list rows `6px`, dialogs/menus/tabs `6–8px`, pill counters `9999px`.

## 2. Macro-Inspired 5-Tier Color System (Light / Dark / System)

Supports **Light**, **Dark**, and **System** (`prefers-color-scheme`) persisted in `localStorage` and synced to Windows native titlebar / Mica via Tauri `set_window_theme`.

### Macro Light (`data-theme="light"`)
- `--surface-0`: `#F5F5F5` (outer chrome, tabbar, left sidebar rail)
- `--surface-1`: `#FCFCFC` (message list & secondary workspace panels)
- `--surface-2`: `#FFFFFF` (reading paper, compose editor, controls, menus, command palette)
- `--content-0`..`--content-4`: `#161616` / `#2E2E2E` / `#666666` / `#848484` / `#A8A8A8`
- `--edge`: `#E4E4E4` | `--edge-muted`: `#EDEDED`
- Interactive tints: hover `3%`, active `6%`, selected `8%` accent tint (`color-mix(in oklch, ...)`)

### Macro Dark (`data-theme="dark"`)
- `--surface-0`: `#0E0E0E` (outer chrome, tabbar, left sidebar rail)
- `--surface-1`: `#121212` (message list & secondary workspace panels)
- `--surface-2`: `color-mix(in oklch, #0E0E0E 95%, white)` (~`#191919`, reading paper, controls, menus)
- `--surface-3`: `color-mix(in oklch, #0E0E0E 93%, white)` (~`#1D1D1D`)
- `--surface-4` (`--edge`): `color-mix(in oklch, #0E0E0E 91%, white)` (~`#222222`)
- `--content-0`..`--content-4`: `#FFFFFF` / `#CACACA` / `#ADADAD` / `#888888` / `#707070`
- Interactive tints: hover `3%`, active `6%`, selected `8%` accent tint

### Restrained Accent Options (User-Selectable, Persisted)
- **Macro Blue (Default)**: Light `oklch(0.56 0.13 250deg)` (`#3B6EC8`) / Dark `oklch(0.70 0.12 250deg)` (`#6C9BE8`)
- **Rust-Fox Copper (Optional)**: Light `#C2410C` / Dark `#EA580C`

### Colored Label Badges (Macro `color-mix` Formula)
- Background: `color-mix(in oklch, var(--label-color) 15%, transparent)`
- Border: `color-mix(in oklch, var(--label-color) 32%, transparent)`
- Text: `color-mix(in oklch, var(--label-color) 72%, var(--content-0))` (guarantees legible contrast on both light and dark surfaces)

## 3. Typography, Sidebar Geometry & Density

- **UI Font**: `"Segoe UI Variable Text", "Microsoft YaHei UI", system-ui, sans-serif`
- **Monospace Font**: `"Cascadia Mono", Consolas, monospace`
- **Sidebar Geometry** (from Macro): row height `32px`, row gap `2px`, icon slot `20px`, icon size `15–16px` (strokeWidth 1.65 light / 1.8 dark).
- **Message List Density**:
  - **Compact (`46px` row)**: High-density 2-line scan (sender + time + subject + colored label dots).
  - **Comfortable (`74px` row)**: Spacious 3-line scan (sender + subject + snippet + colored label pills).

## 4. Multi-Tab Workspace & Titlebar Rules

- **Frameless Titlebar (`38px`)**: Never place `data-tauri-drag-region` on an ancestor of interactive buttons, tabs, or inputs; place `data-tauri-drag-region` strictly on dedicated empty spacer elements. Do not use `decorum`'s injected overlay titlebar; invoke `plugin:decorum|show_snap_overlay` directly on Maximize hover for native Windows 11 Snap Layouts.
- **Thunderbird-Style Multi-Tab Workspace**:
  - Pinned unclosable `邮件` tab + dynamic closable tabs: single-message reader (`message`), composer/draft editor (`compose` with dirty-close confirmation), Labels & Filters manager (`filters_labels`), Accounts & Archive settings (`accounts_archive`), and MCP Control & Audit (`mcp`).
  - Supports middle-click close, right-click tab context menu (close current / others / right), overflow dropdown, and keyboard shortcuts (`Ctrl+W`, `Ctrl+Tab`, `Ctrl+Shift+Tab`, Ctrl+1–9).

## 5. Brand Assets（用户确认）

- **Selected Direction (2026-12-21, 用户确认)**: **方向 B · .eml 折角狐耳 (.eml Fold Mark)** — flat-base plain `.eml` document silhouette with architectural fox-ear top profile and a single Rust-Fox Copper right-ear fold (`#C2410C` light / `#EA580C` dark).
- **Master Vector & Desktop Assets**:
  - `assets/brand/rustyfox-icon.svg` — `64×64` Obsidian Tile app icon (`#161616` container, `#FFFFFF`/`#D4D4D4` sheet, `#EA580C` ear)
  - `assets/brand/rustyfox-mark-light.svg` / `assets/brand/rustyfox-mark-dark.svg` — transparent bare marks for light and dark surfaces
  - `assets/brand/rustyfox-tray-mono.svg` — `16×16` monochrome tray SVG (`currentColor`)
  - `assets/brand/rustyfox-lockup-light.svg` / `assets/brand/rustyfox-lockup-dark.svg` — `264×56` horizontal lockups for `README.md` and `README.zh-CN.md`
  - `apps/rustyfox-desktop/src-tauri/icons/icon.ico` — multi-resolution Windows icon (16–256px), plus `apps/rustyfox-desktop/src-tauri/icons/32x32.png`, `apps/rustyfox-desktop/src-tauri/icons/128x128.png`, `apps/rustyfox-desktop/src-tauri/icons/128x128@2x.png`, and `apps/rustyfox-desktop/src-tauri/icons/icon.png`
  - `apps/rustyfox-desktop/src/components/BrandMark.tsx` & `apps/rustyfox-desktop/public/favicon.svg`
- **Brand Tokens (`apps/rustyfox-desktop/src/styles/tokens.css`)**:
  - `--brand-sheet-top` (`#161616` light / `#FFFFFF` dark)
  - `--brand-sheet-base` (`#161616` light / `#D4D4D4` dark)
  - `--brand-ear` (`#C2410C` light / `#EA580C` dark)
- **Rules（用户确认）**: Strictly flat solid polygons with zero gradients or shadows; use `assets/brand/rustyfox-icon.svg` and `apps/rustyfox-desktop/src-tauri/icons/icon.ico` for OS taskbar/window/tray icons and the theme-adaptive `BrandMark` (`18px`) in the `38px` frameless titlebar.

## 6. Tactile Feedback & Motion Tokens（Agent 推断）

- **Motion Tokens (`apps/rustyfox-desktop/src/styles/tokens.css`)**:
  - `--ease-out` / `--ease-in` / `--ease-press` / `--dur-enter` (`170ms`) / `--dur-exit` (`110ms`) / `--ease-fast`
- **Interactive Tactile Detent**: Buttons, tabs, sidebar items, chips, popover items, and switches apply `80ms` press feedback without `transition: all`, without container `width`/`height` layout transitions on `.rf-rail`, and without `transform` on virtualized `.rf-mail-row` items.
- **Interruptible Modals & Reduced Motion**: `apps/rustyfox-desktop/src/hooks/useAnimatedPresence.ts` drives `data-state` enter/exit transitions with `Escape` and focus return; `@media (prefers-reduced-motion: reduce)` strips transforms/scales and retains `90–120ms` opacity fades.
