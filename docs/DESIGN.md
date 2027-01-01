# RustyFox Design System (`DESIGN.md`)

> Desktop-native, operate-mode email client for Windows 11 ARM64.
> Visual direction: Architectural Calm Studio Craft (v4, 2026-12) — unified outer shell (`--surface-0`) carrying floating rounded content surfaces (`12px` radius, `8px` breathing gutters, zero full-height vertical grid lines), decisive 6-level Windows 11 native typographic hierarchy, inset rounded list selections without horizontal row dividers, flat Mimestream-style conversation stream, file-type attachment cards, collapsible quick-reply, auto-quiet status bar, surgical Rust-Fox Copper / Macro Blue accents, and strict anti-AI-slop hygiene.

## 1. Visual Identity & Anti-AI-Slop Rules

1. **No gradients**: Zero `linear-gradient`, `radial-gradient`, or `conic-gradient` on buttons, cards, badges, or backgrounds.
2. **No purple/indigo AI palettes**: Never use violet/indigo accent hues or neon dark templates.
3. **No fake glass inside content**: Windows 11 native Mica (`window-vibrancy`) applies strictly to the outer window frame/sidebar rail. Message list, reading pane, compose, and management tabs use solid opaque surfaces (`backdrop-filter: none`).
4. **No AI cliché iconography or copy**: Never use `Sparkles`, `Wand2`, `Bot`, or `Brain` icons; never display promotional AI slogans. The MCP control uses quiet factual monospace status (`MCP · RO` / `RW` / `OFF` / `ERR`, with local endpoint `:47291` in tooltip), always 1-click accessible at the bottom of the Sidebar even while the bottom StatusBar auto-hides in idle state.
5. **Unified shell & zero grid clutter**: TitleBar (`44px`) and Sidebar share `--surface-0` with zero dividing border lines; MailList (`--surface-1`) and ReadingPane / singleton tabs (`--surface-2`) float as `12px`-rounded content surfaces separated by an `8px` shell gutter (with a whisper centered drag pill on hover) instead of full-height hairlines. List rows have zero horizontal dividers and use inset rounded pill selection (`9px` radius). Never nest cards inside cards (conversations render as a flat stream directly on `--surface-2`).
6. **Refined desktop geometry**: Floating content panes `12px` (`--radius-canvas`), inset list rows & file cards `9px–10px`, controls `6px–8px`, capsule pills `9999px` (strictly forbidding oversized `rounded-2xl`/`3xl` and heavy `shadow-xl`/`2xl`).

## 2. Architectural Neutral 5-Tier Color System (Light / Dark / System)

Supports **Light**, **Dark**, and **System** (`prefers-color-scheme`) persisted in `localStorage` and synced to Windows native titlebar / Mica via Tauri `set_window_theme`.

> **v4 Rationale**: Removing full-height vertical grid lines and redundant chrome bars shifts structural clarity onto surface elevation steps, 12px rounded content planes, and a wide 6-level type scale. Each viewport keeps at most one primary accent CTA (`写邮件` on Mail, `发送` on Compose, `添加邮箱账户` on Welcome), with WCAG AA (`>= 4.5:1`) verified contrast across all five surface tiers.

### Crisp Alabaster Light (`data-theme="light"`)
- `--surface-0`: `#ECECE9` (unified outer shell: frameless titlebar, left sidebar rail, `8px` pane gutters)
- `--surface-1`: `#F5F5F3` (floating message list surface)
- `--surface-2`: `#FFFFFF` (primary reading canvas, compose editor, settings/workspace sheets, active light pills)
- `--surface-3`: `#E5E5E1` (tonal borderless controls, capsule search bar, `<kbd>`)
- `--surface-4`: `#DCDCD7` (tonal hover fills, recessed wells)
- `--content-0`..`--content-4`: `#171719` / `#2C2C30` / `#4B4B52` / `#595962` / `#62626B` (all `>= 4.65:1` across `--surface-0..4`)
- `--edge`: `#E2E2DE` | `--edge-muted`: `#ECECE8` | `--edge-canvas`: `rgba(23, 23, 25, 0.065)` | `--border-strong`: `#CACAC5`

### Carbon Graphite Dark (`data-theme="dark"`)
- `--surface-0`: `#0D0D0F` (unified outer shell: frameless titlebar, left sidebar rail, `8px` pane gutters)
- `--surface-1`: `#151517` (floating message list surface)
- `--surface-2`: `#1D1D20` (primary reading canvas, compose editor, settings/workspace sheets, menus, modals)
- `--surface-3`: `#26262B` (tonal borderless controls, capsule search bar, `<kbd>`)
- `--surface-4`: `#303036` (tonal hover fills, recessed wells)
- `--edge`: `#27272B` | `--edge-muted`: `#202024` | `--edge-canvas`: `rgba(255, 255, 255, 0.055)` | `--border-strong`: `#3E3E44`
- `--content-0`..`--content-4`: `#ECECEE` (~92% off-white, zero halation) / `#D0D0D5` / `#ACABB3` / `#9E9DA6` / `#9897A0` (all `>= 4.55:1` across `--surface-0..4`)

### Restrained Surgical Accent Options (User-Selectable, Persisted)
- **Rust-Fox Copper (Default for new installs)**: Light `#B43A0A` (`#FFFFFF` ink, `5.92:1`) / Dark `#F0723A` (`#111113` ink, `6.44:1`). Strictly limited to a single primary CTA per screen, unread indicator dots, BrandMark ear fold, and active sidebar icon. Existing users' persisted `rf.accent` (and legacy pre-accent profiles with `rf.themePref` set) remain preserved as Blue unless changed.
- **Macro Blue (Selectable)**: Light `#0B63A8` (`#FFFFFF` ink, `6.24:1`) / Dark `#74A8FA` (`#111113` ink, `7.84:1`)

### Colored Label Badges (Macro `color-mix` Formula)
- Borderless pill (`border-radius: 9999px`):
  - Background: `color-mix(in oklch, var(--label-color) 14%, transparent)`
  - Text: `color-mix(in oklch, var(--label-color) 72%, var(--content-0))` (guarantees legible contrast on both light and dark surfaces)

## 3. Six-Level Type Scale, 4px Spacing System & Pane Geometry

- **Fonts (Windows 11 Native — zero bundled font files)**:
  - Display: `"Segoe UI Variable Display", "Segoe UI Variable Text", "Microsoft YaHei UI", system-ui, sans-serif`
  - UI & Prose: `"Segoe UI Variable Text", "Microsoft YaHei UI", system-ui, sans-serif`
  - Monospace (strictly for shortcuts, Message-IDs, email addresses, MCP status): `"Cascadia Mono", Consolas, monospace`
- **6-Level Type Scale**:
  1. **Display (`26px / 600 / -0.025em / lh 1.25`)**: First-run Welcome hero title.
  2. **Subject & Page Title (`20px–22px / 600 / -0.025em / lh 1.28`)**: Reading pane email subject (`22px`), Workspace/Settings page title (`20px`), List view heading (`19px`), Compose subject (`18px`).
  3. **Prose (`14px–14.5px / 400 / lh 1.7`)**: Email reading body & Compose editor text.
  4. **Primary UI (`13px–13.5px / 500–600 / lh 1.35`)**: Unread sender (`13.5px / 600`), read sender (`13px / 500`), sidebar navigation (`13px`), compose header fields.
  5. **Secondary UI (`12px–12.5px / 400–500 / lh 1.4`)**: Read subject (`12.5px`), list snippet (`12px`), attachment card title (`12.5px`), filter controls.
  6. **Meta & Micro (`10.5px–11.5px / 400–600 / lh 1.3`)**: Relative human dates (`今天 14:20` / `昨天` / `周三` / `12月20日`, UI sans `tabular-nums`, full timestamp on hover), section labels, shortcut keycaps & MCP status (`10.5px`).
- **Spacing Scale**: `4px` base grid (`4 / 8 / 12 / 16 / 20 / 24 / 36px`); shell outer inset `10px`, inter-pane gutter `8px`, editorial column measure `max-width: 788px`.
- **Sidebar Geometry**:
  - Row height `30px`, row gap `2px`, icon slot `16px`, `14px` icons.
  - **Single-Row Quiet Utility Footer**: Collapsed by default (`footerExpanded = false`) into a single horizontal icon row (Attachments / Contacts / Filters / Accounts / Import / Settings + expand chevron) paired with a quiet clickable `MCP · RO` status trigger; expanding reveals the full labeled rows.
  - **Auto-Quiet StatusBar**: Hidden when idle and healthy to eliminate bottom chrome clutter; automatically appears during live sync, import, update, offline/error states, unsynced outbox/IMAP ops, or MCP `RW`/`ERR`.
- **Message List Density & Local Avatars** (unlocked in v4 for vertical breathing room):
  - **Compact (`52px` row)**: High-density 2-line scan with `22px` local sender monogram avatar (`SenderAvatar.tsx`, 8 deterministic muted AA tones via DJB2 hash, zero network calls).
  - **Comfortable (`84px` row)**: Airy 3-line scan with `30px` local avatar, inset `9px`-rounded selection pill (`left: 8px; width: calc(100% - 16px)`), zero horizontal row dividers, quiet `全部 / 未读` toggle + single View & Sort popover in the list header (condition chip subbar appears only during active search/filtering).
- **Reading, Thread & Compose Editorial Measure**:
  - Reading pane: borderless ghost toolbar, centered `max-width: 788px` three-band header (Subject -> Avatar + Sender + Human Date -> File-Type Attachment Cards with hover/focus-revealed actions), prose iframe, and lightweight single-line quick-reply bar that expands on focus/input. Byte size and normal `"已同步"` status tuck into expanded header details (incomplete sync badges remain visible).
  - Conversation stream: flat Mimestream-style email flow on `--surface-2` with zero card-in-card borders; search-matched messages highlight via a subtle header tint + compact badge without tinting behind the opaque iframe.
  - Compose & Settings panes: float inside the same `12px`-rounded `--surface-2` canvas with matching centered measure (`788px` compose / `720px` settings) and borderless tonal controls.

## 4. Multi-Tab Workspace & Titlebar Rules

- **Frameless Titlebar (`44px`)**: Never place `data-tauri-drag-region` on an ancestor of interactive buttons, tabs, or inputs; place `data-tauri-drag-region` strictly on dedicated empty spacer elements. Do not use `decorum`'s injected overlay titlebar; invoke `plugin:decorum|show_snap_overlay` directly on Maximize hover for native Windows 11 Snap Layouts.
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
  - `--brand-sheet-top` (`#171719` light / `#ECECEE` dark)
  - `--brand-sheet-base` (`#2C2C30` light / `#C8C8CF` dark)
  - `--brand-ear` (`#B43A0A` light / `#F0723A` dark)
- **Rules（用户确认，方向 B v2 扩展首启欢迎态）**: Strictly flat solid polygons with zero gradients or shadows; use `assets/brand/rustyfox-icon.svg` and `apps/rustyfox-desktop/src-tauri/icons/icon.ico` for OS taskbar/window/tray icons, the theme-adaptive `BrandMark` (`18px`) in the `38px` frameless titlebar, and unboxed (`44px` / `28px`) in the zero-account First-Run Welcome workspace and idle reading canvas. When no email accounts are configured, demote the titlebar Compose button to `.rf-btn-secondary` so `Add Email Account` in the Welcome workspace is the single primary CTA.
- **Email Provider Logos (`ProviderLogo.tsx` & `docs/PROVIDER_LOGOS.md`)**: Bundled locally with zero runtime network requests and mapped strictly by `imap_host`: static flat script-free open-source SVGs for QQ, Gmail, iCloud, Yahoo, Fastmail, Zoho/Zoho CN, Aliyun, and Outlook; tightly cropped official website PNGs (non-open-source, owner trademarks) under `src/assets/provider-logos/` for NetEase 163/126/VIP163/Yeah, 139, 189, Sina, and Sohu (transparent-background marks sit in a uniform `#FFFFFF` rounded tile with a `1px` Light-theme hairline border for dark-mode legibility without altering official artwork; solid-background 139/189 remain unboxed); neutral `Globe` for unknown/MX-discovered hosts; neutral `Archive` for `LocalArchive`. Used consistently across Add Account quick-picks (`18px`), provider identity rows (`22px`), account list rows (`24px`), and expanded sidebar account headers (`16px`, `flex-shrink: 0` with `aria-hidden="true"` alongside visible labels).
- **Accounts Tab Single-Column Flow (`AccountFormPanel.tsx`)**: Adding or editing an account replaces the account list in a left-aligned single column (`max-width: 560px`) with a top back link, progressive email-first disclosure (auto-focused email input + keyboard-navigable quick-pick providers -> provider identity row + above-input auth-code/app-password guidance with verified official help links -> password input), immediate blocking for `requires_oauth` presets, a single collapsible "More options" disclosure (display name, manual IMAP/SMTP servers, sync policy with single-line collapsed summary), verify-first primary CTA (`添加账户` / `Add account`) with secondary `仍然保存` / `Save anyway` only after verification fails, inline stage progress beside the primary CTA, and contextual error placement (auth errors under password, server errors in server section or above submit when More options is collapsed, general errors above submit, all with expandable raw details). Plaintext signature editing and server details live inside Edit view rather than cluttering account list rows.

## 6. Tactile Feedback & Motion System

- **Motion Tokens (`apps/rustyfox-desktop/src/styles/tokens.css` & `src/motion/tokens.ts`)**:
  - Durations: `--motion-micro` (`100ms`), `--motion-fast` (`210ms`), `--motion-move` (`380ms`), `--motion-hero` (`640ms`), legacy `--dur-enter` (`170ms`) / `--dur-exit` (`110ms`).
  - Easings: `--ease-out`, `--ease-in`, `--ease-press`, and CSS `linear(...)` `--ease-spring` (peak overshoot `≤ 5%`), with `--motion-stagger-step: 14ms` (capped at 6 rows).
- **4-Level User Motion Preference (`data-motion`)**:
  - Persisted `motionPref` (`system` | `full` | `reduced` | `off`, default `system`).
  - `system` maps OS `prefers-reduced-motion: reduce` to `data-motion="reduced"` (short `90–120ms` opacity fades only) and standard OS motion to `data-motion="full"`. Explicit user selections always override OS preference. `data-motion="off"` disables animations and transitions completely.
- **Virtualized List Positioning & Compositor Rules**:
  - Virtualized `.rf-mail-row` items remain positioned exclusively via `@tanstack/react-virtual`'s `transform: translateY(...)` — never mutate or animate `transform` on virtual rows.
  - Explicit intent-driven list motion (`src/motion/useListMotion.ts`) animates only the independent CSS `translate` and `opacity` properties via WAAPI, spawns opaque `inert` + `aria-hidden="true"` ghost clones underneath live rows (`z-index: 0`), and automatically skips motion on `event.repeat`, view/filter switches, load-more pagination, or deltas `> 30` rows.
- **Static Hygiene Constraints (`scripts/check_ui_hygiene.py`)**:
  - Disallows `transition: all` / `transition-all`, container `width`/`height` layout transitions on `.rf-rail`, and decorative `infinite` animations (functional loading spinners and indeterminate progress bars require an explicit `ui-hygiene-allow` annotation).
- **Interruptible Modals**: `apps/rustyfox-desktop/src/hooks/useAnimatedPresence.ts` drives `data-state` enter/exit transitions with `Escape` and focus return.
- **High-Frequency Restraint**: Starring a message uses only the spring icon scale bounce (no particle burst DOM injection).
