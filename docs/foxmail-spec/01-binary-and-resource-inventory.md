# 01 — Foxmail 7.2.25.600 Binary & Resource Inventory (REA Evidence)

## Provenance & Stop-Loss Record
- **Official Sample**: `FoxmailSetup_7.2.25.600.exe` (`149,821,384` bytes, PE32 Intel 80386 GUI)
- **Installer SHA-256**: `1a37014196f69f3a08b9b053a4c17d4b3f9a01521173082d314d679c05ffd923`
- **Host Execution**: Unpacked via `7z` on **WSL2 `Ubuntu-24.04` native ext4** (`~/work/foxmail-sample`) to avoid 9P cross-filesystem I/O.
- **REA Command**: `rea inspect-desktop-application ~/work/foxmail-sample --detail summary --evidence_output ~/work/foxmail.evidence.json --json`
- **REA Evidence IDs**:
  - Parent scan: `ev_527d0477e5c690aea5ef794eeca7b7b4cf545cbf4e1c41325d5c898282b6217a`
  - Summary view: `ev_71b498b54965142df59144ea4f19466c588384e8f3928c76d2cf0c327f778ae3`
  - Directory snapshot SHA-256: `e2eecf10b4a13b181475e7a0286295c99c357e3c934e7a2fbc8555d16e4bd337`
- **Coverage**: `2,664` entries examined (`complete-within-scan`), `89` files probed (`4,068,820` bytes read), `0` probe issues.
- **Hard Stop-Loss Honored**: All required specifications (layout structure, shortcut actions, provider presets, conversation/quick-reply templates, MIME/quote conventions, and filter rules) were extracted cleanly from REA directory evidence plus plaintext configuration, language, and HTML/JS/CSS template assets. **Ghidra 12.2 / JDK 25 was not installed or needed.**

## Observed Architecture of Foxmail 7.2.25.600
| Layer | Evidence Observed in Unpacked Directory | RustyFox Clean-Room Replacement |
| :--- | :--- | :--- |
| Main Native Shell | `Foxmail.exe` (22.4 MB, Win32 x86 Delphi) + legacy `msvcr80/100/120` + `libeay32`/`ssleay32` + `libssl-3`/`libcrypto-3` | Native `aarch64-pc-windows-msvc` Rust (`rustyfox.exe`) + `rustls` (zero OpenSSL) |
| Mail & Compose Renderer | `7.2.25.600/cef4delphi/` (`libcef.dll`, `icudtl.dat`, `v8_context_snapshot.bin`, 50+ `ceflocales/*.pak`) | Native Windows 11 ARM64 Edge WebView2 via Tauri 2 (zero bundled Chromium bloat) |
| Auxiliary UI / Preview | `7.2.25.600/Qt/` (`Qt5Core.dll`, `Qt5Widgets.dll`, `FoxmailExt.exe`), `pdfium.dll`, `Rtf2Html.dll` (.NET CLI header detected by REA) | Unified Tauri 2 + Rust stack (no Qt5 / .NET sidecars) |
| Mail Reading & Threading Templates | `7.2.25.600/Template/Conversation/` (`mail_frame.html`, `mail_fastreply.html`, `mail_entry_head.html`, `mail_entry_content_blockquote.html`, `Main.js`) | React 19 + TipTap v3 + sandboxed CSP `<iframe>` |
| Compose & Macro Templates | `7.2.25.600/Template/HtmlEditor/Compose/`, `Template/SysTemplate/` (`HTML邮件.mht`, `英文邮件.mht`, `纯文本邮件.txt`), `Template/MACRO/` | `rustyfox-core::html` + TipTap v3 |
| Provider Presets | `7.2.25.600/Info/ServerConf.txt` (153 lines) & `MXServerConf.txt` | `rustyfox-core::presets` (updated for modern TLS, Tencent Exmail excluded) |
| Localization & Action Tables | `7.2.25.600/Languages/Chinese.lgb` (7,013 lines) & `English.lgb` (UTF-8 with binary form delimiters) | Structured JSON/TS locale & `TShortCutManagerFrame`-aligned shortcut registry |
| Excluded Legacy Modules | `exchange.dll`, `caldav.dll`, `FoxNote.dll`, `RSS/`, `FtnClient.dll`, `ImportPST/OL/OE.dll`, `qqexmail.css` / `EditExmailPanel.html` | Explicitly excluded from RustyFox v1 per project scope |
