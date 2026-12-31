<div align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/brand/rustyfox-lockup-dark.svg" />
    <img alt="RustyFox" src="assets/brand/rustyfox-lockup-light.svg" width="280" height="60" />
  </picture>

  <p>A desktop email client for Windows 10/11, x64 and ARM64.<br/>Your mail stays on your disk as ordinary <code>.eml</code> files.</p>

  <p>
    <a href="https://github.com/saladfinger123/rustyfox/releases/latest"><strong>Download</strong></a> ·
    <a href="CHANGELOG.md">Changelog</a> ·
    <a href="README.zh-CN.md">简体中文</a>
  </p>
</div>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/screenshots/workbench-dark.png" />
  <img alt="RustyFox main window" src="assets/screenshots/workbench-light.png" width="100%" />
</picture>

## What it does

- **Mail.** IMAP and SMTP with push updates, server-aligned folders with manual special-folder mapping, mass-disappearance sync protection, a persistent outbox, and undo send.
- **Storage.** One `.eml` file per message. The database is only an index and can be rebuilt at any time.
- **Search.** Works with Chinese, including one and two character words. Supports filters such as `from:`, `has:attachment` and `after:`.
- **Migration.** Imports Thunderbird `mbox` archives, including very large ones.
- **Everyday tools.** Tabs, conversation view, attachment center, contacts, one-click unsubscribe, `Ctrl+K` command palette.
- **For AI assistants.** A local MCP server (24 tools) with SEP-2640 skill discovery, auto-reconnect, and a built-in multi-agent skill installer (Claude Code, Antigravity, Windsurf, and the shared `~/.agents/skills/` standard for Codex, Gemini CLI, Cursor, GitHub Copilot / VS Code, OpenCode, Goose, and Pi). It is read-only until you allow drafts, organizing, deleting, or sending.

The interface is available in English and Simplified Chinese.

> Personal Outlook / Hotmail accounts are not supported yet, because they require OAuth sign-in.

## Screenshots

<table>
  <tr>
    <td width="50%"><img alt="Compose" src="assets/screenshots/compose-light.png" /><br/><sub>Compose</sub></td>
    <td width="50%"><img alt="Command palette" src="assets/screenshots/command-palette-dark.png" /><br/><sub>Command palette</sub></td>
  </tr>
  <tr>
    <td width="50%"><img alt="Chinese interface" src="assets/screenshots/workbench-zh-dark.png" /><br/><sub>Chinese interface</sub></td>
    <td width="50%"><img alt="MCP permissions" src="assets/screenshots/mcp-security-light.png" /><br/><sub>MCP permissions</sub></td>
  </tr>
</table>

## Install

Get the installer from [Releases](https://github.com/saladfinger123/rustyfox/releases/latest):

| Your PC | File |
| --- | --- |
| Intel / AMD | `RustyFox_<version>_x64-setup.exe` |
| Snapdragon / Windows on ARM | `RustyFox_<version>_arm64-setup.exe` |

It also installs `rustyfox-cli` and `rustyfox-mcp`. Updates arrive inside the app.

## Development

Built with Rust, Tauri 2 and React 19.

```powershell
# Run all checks
powershell -ExecutionPolicy Bypass -File scripts/check-all.ps1

# Dry-run a release build for x64 and ARM64
powershell -ExecutionPolicy Bypass -File scripts/release-windows.ps1 -Version 0.3.0 -Arch all -DryRun
```

More detail: [design notes](docs/DESIGN.md) · [feature map](docs/FEATURE_MAPPING.md) · [agent skill](skills/rustyfox/SKILL.md)

## License

[MIT](LICENSE)
