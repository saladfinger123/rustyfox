<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/brand/rustyfox-lockup-dark.svg" />
  <source media="(prefers-color-scheme: light)" srcset="assets/brand/rustyfox-lockup-light.svg" />
  <img alt="RustyFox" src="assets/brand/rustyfox-lockup-light.svg" width="264" height="56" />
</picture>

[English](README.md) | 简体中文

面向 **Windows 11 ARM64** 的原生桌面邮件客户端，基于 **Rust 2024 + Tauri 2 + React 19** 构建，提供零锁定开放 `.eml` 本地存储、中英文双路全文检索、会话聚合模式、全局附件管理中心以及内置安全策略受控的 MCP `2025-11-25` 服务端。

## 核心特性

- **IMAP + SMTP + LocalArchive** — 纯 Rust TLS（`rustls` + `rustls-native-certs`，无 OpenSSL），支持隐式 TLS 与 STARTTLS、RFC 2971 IMAP ID 握手（163/126/yeah.net）、`IMAP IDLE` 实时推送与双向标志/目录写回及离线重试队列。
- **开放 `.eml` 单一事实来源（SSOT）** — 每封邮件按 `Mail/<account>/<folder>/<YYYY-MM>/` 标准 RFC 5322 `.eml` 明文存储且路径兼容 NTFS；SQLite WAL + FTS5 trigram 作为可重建索引缓存，附件按需提取并写入 Windows 安全区标记（`:Zone.Identifier`）。
- **中英文双路全文检索** — ≥3 字符查询走 SQLite `FTS5 trigram`，1–2 字符中文查询走规范化 `search_norm LIKE` 兜底，并支持搜索 DSL（`from:`、`to:`、`subject:`、`label:`、`has:attachment`、`is:unread`、`is:starred`、`after:`、`before:`）。
- **完整桌面邮件工作台** — Windows 11 Mica 多标签布局、会话聚合模式与堆叠阅读、全局附件中心与 5 MB 安全应用内预览（图片 / PDF / 文本，SVG 源码隔离）、多签名 TipTap 编辑器、通讯录与 vCard（`.vcf`）导入导出、正文内嵌 `cid:` 贴图、持久化草稿附件、撤销发送（Undo Send）、自动过滤规则、彩色标签与 minisign 签名在线更新（`tauri-plugin-updater`）。
- **系统托盘与原生通知** — 支持关闭最小化到托盘保持后台 `IMAP IDLE`、动态未读数提示与合并防刷屏 Windows 原生通知。
- **中英双语界面与安装器（`zh-CN` / `en-US`）** — 支持简体中文与英文运行时一键切换（随系统语言自动识别，同步刷新托盘菜单、原生通知、文件选择弹窗与默认写信主题/引用语），并提供中英双语 NSIS 安装包（`English` / `SimpChinese`）。
- **双模 MCP 服务（`rmcp` `2025-11-25`）与 CLI** — 桌面端内嵌本机 Streamable HTTP（`127.0.0.1:47291/mcp`）与独立 `rustyfox-mcp` stdio 代理，暴露 19 个带 `ToolAnnotations` 与 `schemars` `outputSchema` 的工具、默认拒绝写入的 `mcp_policy.toml`、基于 SQLite 的每小时发信限流，以及实时 `IMAP IDLE` 资源订阅（`rustyfox://mailbox/inbox`、`rustyfox://account/{account_id}/inbox`），配套 `rustyfox-cli --json` 与 [`skills/rustyfox/SKILL.md`](skills/rustyfox/SKILL.md)。

## 架构概览

| 模块 | 路径 | 说明 |
| --- | --- | --- |
| 核心解析与引擎 | `crates/rustyfox-core` | 纯 Rust 解析（GB18030/GBK/RFC 2047/2231/MUTF-7）、`ammonia` HTML 消毒、搜索 DSL、会话、过滤规则、vCard 2.1–4.0 |
| 存储与 `.eml` SSOT | `crates/rustyfox-storage` | SQLite WAL + FTS5 trigram、`EmlStore`、流式 `mbox` 导入导出、Windows 凭据管理器 |
| 协议引擎 | `crates/rustyfox-proto` | 基于 `rustls` 的 `async-imap` + `lettre`、两阶段 UID 增量同步、`IMAP IDLE`、SSRF 防护远程图片代理 |
| MCP 核心与命令行工具 | `crates/rustyfox-mcp-core`, `rustyfox-mcp`, `rustyfox-cli` | `rmcp` 19 个 MCP 工具（`ToolAnnotations` + `outputSchema`）、Streamable HTTP/SSE 订阅、stdio 代理、无头 CLI（`--json`） |
| 桌面客户端 | `apps/rustyfox-desktop` | Tauri 2 宿主（`84` 个 IPC 命令 + `7` 个事件）+ React 19 + TypeScript + Vite |

完整的前后端链路映射与 Agent 集成说明请见 [`docs/FEATURE_MAPPING.md`](docs/FEATURE_MAPPING.md) 与 [`skills/rustyfox/SKILL.md`](skills/rustyfox/SKILL.md)。

## 构建与发版（Windows 11 ARM64）

```powershell
# 1. 全量本地验证门禁（clippy、cargo-deny、cargo-machete、nextest、前端构建单测与 UI 规范检查）
powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts/check-all.ps1

# 2. 标准化 ARM64 发版流程（整合桌面端 + CLI + MCP 的单安装包 NSIS）、PE 0xAA64 校验、行为门禁回放与更新清单生成
powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts/release-arm64.ps1 -Version 0.1.0 -DryRun
```

## 开源许可

[MIT](LICENSE)
