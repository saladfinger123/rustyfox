<div align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/brand/rustyfox-lockup-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="assets/brand/rustyfox-lockup-light.svg" />
    <img alt="RustyFox" src="assets/brand/rustyfox-lockup-light.svg" width="280" height="60" />
  </picture>

  <p><strong>面向 Windows 10/11（x64 与 ARM64）的原生桌面邮件客户端，基于 Rust 2024 + Tauri 2 + React 19 构建。</strong><br/>开放 <code>.eml</code> 本地存储、中英文双路检索、持久化发件箱、原生动效系统与策略受控的本机 MCP 服务。</p>

  <p>
    <a href="README.md">English</a> · <strong>简体中文</strong> ·
    <a href="https://github.com/saladfinger123/rustyfox/releases/latest">版本下载</a> ·
    <a href="CHANGELOG.md">更新日志</a> ·
    <a href="docs/DESIGN.md">设计规范</a> ·
    <a href="skills/rustyfox/SKILL.md">Agent Skill</a>
  </p>

  <p>
    <img alt="平台: Windows x64 & ARM64" src="https://img.shields.io/badge/Windows%2010%2F11-x64%20%7C%20ARM64-0B68B2?style=flat-square" />
    <img alt="技术栈: Rust 2024 + Tauri 2 + React 19" src="https://img.shields.io/badge/Stack-Rust%20%2B%20Tauri%202%20%2B%20React%2019-161616?style=flat-square" />
    <img alt="MCP: 2025-11-25" src="https://img.shields.io/badge/MCP-2025--11--25%20(19%20tools)-C2410C?style=flat-square" />
    <img alt="许可: MIT" src="https://img.shields.io/badge/License-MIT-4B5563?style=flat-square" />
  </p>
</div>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/screenshots/workbench-zh-dark.png" />
    <source media="(prefers-color-scheme: light)" srcset="assets/screenshots/workbench-light.png" />
    <img alt="RustyFox 桌面邮件工作台" src="assets/screenshots/workbench-zh-dark.png" width="100%" />
  </picture>
</p>

---

## 为什么做 RustyFox

多数桌面邮件客户端要么背负沉重的 Electron 运行时，要么把历史邮件锁进专有二进制归档格式。RustyFox 专为 **Windows 10/11（`x86_64-pc-windows-msvc` 与 `aarch64-pc-windows-msvc`）** 原生构建：零 OpenSSL 依赖、以磁盘标准 `.eml` 目录树作为单一事实来源、支持离线容错的可靠收发，并内建默认只读的本机 MCP 协议接口供 AI Agent 协同。

## 核心能力

### 可靠的 IMAP + SMTP 与持久化发件箱
- **纯 Rust TLS（`rustls` + Windows 系统证书库）** — 支持隐式 TLS 与 STARTTLS、RFC 2971 IMAP `ID` 握手（163 / 126 / yeah.net）、`IMAP IDLE` 实时推送与首次连接立即补收，以及按账户错峰的独立定时完整对账。
- **统一持久化发件箱（桌面端 / MCP / CLI 共用）** — 完整状态机（`scheduled → sending → sent → sent_copy_saved`，异常态 `failed` / `unknown` / `cancelled`），后端 `not_before` 撤销发送与单封“立即发送”，严格区分 SMTP 接受 / 拒收 / 结果不明（`unknown` 绝不自动重发；SMTP 接受后绝不因本地故障报失败），并通过 `Message-ID` 去重上传“已发送”副本。
- **离线写回队列与状态栏管理面板** — 断网类瞬时错误自动退避而不消耗 5 次服务端拒收上限；状态栏“未同步”面板统一展示离线 IMAP 队列与异常发件箱记录，支持查看、重试与放弃。

### 开放 `.eml` 存储与中英文双路检索
- **零锁定 `.eml` 单一事实来源（SSOT）** — 每封邮件以原子写入方式存为标准 RFC 5322 `.eml`（`Mail/<account>/<folder>/<YYYY-MM>/`，严格兼容 Windows NTFS）。SQLite WAL + FTS5 仅为可随时重建的索引（`rustyfox-cli rebuild-index`）；服务端删信与 UIDVALIDITY 重置时自动转入 30 天本地隔离区（`Quarantine/<YYYY-MM-DD>/`）。
- **流式 Thunderbird `mbox` 迁移** — 基于 `BufReader` 逐行流式导入 20 GB+ 归档，完整保留 `.sbd` 子目录层级并跳过 `X-Mozilla-Status: 0x0008` 已清除幽灵邮件。
- **中英文双路全文检索** — ≥3 字符走 SQLite `FTS5 trigram`，1–2 字符中文走规范化 `search_norm LIKE` 兜底；支持“当前文件夹 / 当前账户 / 全部”范围切换、列表主题与摘要高亮及 DSL 语法（`from:`、`to:`、`subject:`、`label:`、`has:attachment`、`is:unread`、`is:starred`、`after:`、`before:`）。

### 桌面工作台与零依赖原生动效
- **Windows 11 Mica 多标签工作台** — 统一收件箱、会话模式、全局附件中心（5 MB 安全应用内预览 + MOTW `:Zone.Identifier` + 高危附件拦截）、验证码 / 魔法链接置顶条、RFC 8058 一键退订、通讯录与 vCard（`.vcf`）、多签名 TipTap 富文本写信、“移动到…”弹窗（快捷键 `V` + 最近文件夹）以及 30 步 `Ctrl+Z` 撤销栈。
- **零第三方库的原生动效系统** — 纯基于 Web Animations API 与 `document.startViewTransition`，内置 4 档设置（跟随系统 / 华丽 / 精简 / 关闭）：虚拟列表不透明副本滑出与弹性补位、星标散射、未读数滚动、标题展开标签页过渡、主题按钮圆形揭幕（与正文 `iframe` 同步就绪）、SMTP 接受后的铜色折角信封飞入“已发送”、主动清空收件箱的狐耳描线与拖拽叠放卡片吸附。
- **中英双语运行时与安装器（`zh-CN` / `en-US`）** — 一键切换中英文（同步刷新托盘、系统通知与文件弹窗），配套 minisign 签名在线更新（`tauri-plugin-updater`）。

### 本机策略受控 MCP 服务（`2025-11-25`）与 CLI
- **桌面优先双模传输** — 桌面端内嵌仅监听回环地址的 Streamable HTTP（`127.0.0.1:47291/mcp`，Windows 凭据管理器存储 Bearer Token 并做恒定时间校验）；独立 `rustyfox-mcp.exe`（`stdio`）优先代理至运行中的桌面端，未启动时自动回退至直连 SQLite WAL 模式。
- **默认只读安全边界** — 暴露 19 个带 `ToolAnnotations` 与 `outputSchema` 的工具和 3 个 `rustyfox://` 实时资源；`mcp_policy.toml` 所有写入开关默认关闭、禁止任何 MCP 工具修改策略文件，并通过 SQLite 滚动 1 小时窗口强制执行发信限流。

---

## 界面一览

<table>
  <tr>
    <td width="50%">
      <img alt="中文深色邮件工作台" src="assets/screenshots/workbench-zh-dark.png" width="100%" />
      <br /><sub><strong>中文深色工作台</strong> — 统一收件箱、会话阅读、1px 细线层级与深色适配正文</sub>
    </td>
    <td width="50%">
      <img alt="浅色邮件工作台" src="assets/screenshots/workbench-light.png" width="100%" />
      <br /><sub><strong>浅色工作台（英文）</strong> — 三栏布局、会话堆叠与附件条</sub>
    </td>
  </tr>
  <tr>
    <td width="50%">
      <img alt="英文深色邮件工作台" src="assets/screenshots/workbench-dark.png" width="100%" />
      <br /><sub><strong>深色 HTML 表格与附件阅读</strong> — 沙箱 iframe 与深色对比度适配</sub>
    </td>
    <td width="50%">
      <img alt="统一命令面板" src="assets/screenshots/command-palette-dark.png" width="100%" />
      <br /><sub><strong>统一命令面板（<code>Ctrl+K</code>）</strong> — 跨邮件 / 联系人 / 附件检索与斜杠指令</sub>
    </td>
  </tr>
  <tr>
    <td width="50%">
      <img alt="多标签写信编辑器" src="assets/screenshots/compose-light.png" width="100%" />
      <br /><sub><strong>多标签富文本写信</strong> — TipTap 编辑器、收件人胶囊、签名与后端撤销发送</sub>
    </td>
    <td width="50%">
      <img alt="MCP 安全与策略面板" src="assets/screenshots/mcp-security-light.png" width="100%" />
      <br /><sub><strong>本机 MCP 策略与审计面板</strong> — 回环端点、默认只读权限开关与实时审计日志</sub>
    </td>
  </tr>
</table>

---

## 快速开始

### 在 Windows 10/11（x64 / ARM64）上安装
前往 [GitHub Releases](https://github.com/saladfinger123/rustyfox/releases/latest) 下载对应架构的签名安装包：
- **x64（Intel / AMD 常见 PC）**：`RustyFox_<version>_x64-setup.exe`
- **ARM64（Snapdragon / Windows on ARM）**：`RustyFox_<version>_arm64-setup.exe`

单安装包一次即可同时配置桌面端（`rustyfox.exe`）并将 `rustyfox-cli.exe` 与 `rustyfox-mcp.exe` 加入用户 `PATH`，同时支持基于双架构 `latest.json` 的签名在线更新。

### 本地演示模式体验
使用内置隔离演示数据启动（含多封会话、GB18030 中文发票与附件、`LocalArchive`、审计日志及本机 MCP）：

```powershell
$env:RUSTYFOX_DEMO_DATA = "1"
.\apps\rustyfox-desktop\src-tauri\target\aarch64-pc-windows-msvc\release\rustyfox.exe
```

## 架构概览

| 模块 | 路径 | 说明 |
| --- | --- | --- |
| 核心解析与引擎 | `crates/rustyfox-core` | 纯 Rust 解析（GB18030/GBK/RFC 2047/2231/MUTF-7）、`ammonia` HTML 消毒、搜索 DSL、OTP/魔法链接与 RFC 8058 提取、过滤规则、vCard 2.1–4.0 |
| 存储与 `.eml` SSOT | `crates/rustyfox-storage` | SQLite WAL + FTS5 trigram、原子 `EmlStore` + 30 天隔离区、持久化发件箱状态机、流式 `mbox` 导入导出、Windows 凭据管理器 |
| 协议引擎 | `crates/rustyfox-proto` | 基于 `rustls` 的 `async-imap` + `lettre`、两阶段 UID 增量同步、`IMAP IDLE` 补收、发件箱投递与 `Message-ID` 去重上传、SSRF 防护远程图与退订客户端 |
| MCP 核心与命令行工具 | `crates/rustyfox-mcp-core`, `rustyfox-mcp`, `rustyfox-cli` | `rmcp` 19 个 MCP 工具（`ToolAnnotations` + `outputSchema`）、Streamable HTTP/SSE 订阅、stdio 代理、无头 CLI（`--json`） |
| 桌面客户端 | `apps/rustyfox-desktop` | Tauri 2 宿主（`108` 个类型化 IPC 命令与事件）+ React 19 + TypeScript + Vite + 原生动效模块（`src/motion/`） |

完整的前后端链路映射与 Agent 集成说明请见 [`docs/FEATURE_MAPPING.md`](docs/FEATURE_MAPPING.md) 与 [`skills/rustyfox/SKILL.md`](skills/rustyfox/SKILL.md)。

## 构建与发版（Windows x64 & ARM64）

```powershell
# 1. 全量本地验证门禁（clippy、cargo-deny、cargo-machete、nextest、前端构建单测与 UI 规范检查）
powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts/check-all.ps1

# 2. 标准化双架构发版流程（整合桌面端 + CLI + MCP 的 x64/ARM64 单安装包 NSIS）、PE 架构校验、行为门禁回放与双架构更新清单生成
powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts/release-windows.ps1 -Version 0.2.0 -Arch all -DryRun
```

## 开源许可

[MIT](LICENSE)
