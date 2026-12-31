<div align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/brand/rustyfox-lockup-dark.svg" />
    <img alt="RustyFox" src="assets/brand/rustyfox-lockup-light.svg" width="280" height="60" />
  </picture>

  <p>Windows 10/11 上的桌面邮件客户端，支持 x64 和 ARM64。<br/>邮件以普通的 <code>.eml</code> 文件存在你自己的硬盘上。</p>

  <p>
    <a href="https://github.com/saladfinger123/rustyfox/releases/latest"><strong>下载</strong></a> ·
    <a href="CHANGELOG.md">更新日志</a> ·
    <a href="README.md">English</a>
  </p>
</div>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/screenshots/workbench-zh-dark.png" />
  <img alt="RustyFox 主界面" src="assets/screenshots/workbench-light.png" width="100%" />
</picture>

## 能做什么

- **收发邮件**：IMAP + SMTP，新邮件实时推送，文件夹与服务器对齐并支持手动指定特殊文件夹，支持大量消失同步保护、持久化发件箱和发送后撤销。
- **本地存储**：一封邮件一个 `.eml` 文件。数据库只是索引，随时可以重建。
- **搜索**：支持中文，一两个字的词也能搜到。支持 `from:`、`has:attachment`、`after:` 等筛选语法。
- **迁移**：可以导入 Thunderbird 的 `mbox` 归档，大文件也行。
- **日常功能**：多标签页、会话视图、附件中心、通讯录、一键退订、`Ctrl+K` 命令面板。
- **给 AI 助手用**：内置本机 MCP 服务（24 个工具，支持自动重连、SEP-2640 Skills 扩展与内置多 Agent Skill 一键安装，覆盖 Claude Code、Antigravity、Windsurf 及 `~/.agents/skills/` 通用目录对应的 Codex、Gemini CLI、Cursor、GitHub Copilot / VS Code、OpenCode、Goose、Pi）。默认只读，草稿、整理、删信和发信均需手动开启。

界面有简体中文和英文两种。

> 暂不支持个人版 Outlook / Hotmail 账户，它们要求 OAuth 登录。

## 截图

<table>
  <tr>
    <td width="50%"><img alt="写信" src="assets/screenshots/compose-light.png" /><br/><sub>写信</sub></td>
    <td width="50%"><img alt="命令面板" src="assets/screenshots/command-palette-dark.png" /><br/><sub>命令面板</sub></td>
  </tr>
  <tr>
    <td width="50%"><img alt="深色模式" src="assets/screenshots/workbench-dark.png" /><br/><sub>深色模式（英文界面）</sub></td>
    <td width="50%"><img alt="MCP 权限" src="assets/screenshots/mcp-security-light.png" /><br/><sub>MCP 权限设置</sub></td>
  </tr>
</table>

## 安装

到 [Releases](https://github.com/saladfinger123/rustyfox/releases/latest) 下载安装包：

| 你的电脑 | 文件 |
| --- | --- |
| Intel / AMD | `RustyFox_<版本号>_x64-setup.exe` |
| 骁龙 / Windows on ARM | `RustyFox_<版本号>_arm64-setup.exe` |

安装包会同时装好 `rustyfox-cli` 和 `rustyfox-mcp`。之后在软件内即可更新。

## 开发

使用 Rust、Tauri 2 和 React 19。

```powershell
# 运行全部检查
powershell -ExecutionPolicy Bypass -File scripts/check-all.ps1

# 试跑 x64 和 ARM64 的发版构建
powershell -ExecutionPolicy Bypass -File scripts/release-windows.ps1 -Version 0.3.0 -Arch all -DryRun
```

更多资料：[设计说明](docs/DESIGN.md) · [功能对照](docs/FEATURE_MAPPING.md) · [Agent Skill](skills/rustyfox/SKILL.md)

## 许可

[MIT](LICENSE)
