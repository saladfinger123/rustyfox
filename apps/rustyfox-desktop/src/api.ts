import { invoke } from "@tauri-apps/api/core";
import { open as openDialog, save as saveDialog } from "@tauri-apps/plugin-dialog";
import type {
  Account,
  AttachmentCenterPage,
  AttachmentKindFilter,
  AttachmentPreviewPayload,
  AttachmentSortBy,
  AuditLogEntry,
  Contact,
  ContactSuggestion,
  Draft,
  DraftAttachmentView,
  FilterAction,
  FilterCondition,
  FilterMatchMode,
  FilterRule,
  FilterRunReport,
  Folder,
  ImapConnectionTestResult,
  ImportStats,
  Label,
  LabelWithCounts,
  MailSortBy,
  McpPolicy,
  McpSettingsSnapshot,
  MessageHeader,
  MessageListPage,
  ProviderPreset,
  RenderedMessage,
  ShellStatus,
  Signature,
  SyncSummary,
  ThreadSummary,
} from "./types";

declare global {
  interface Window {
    __TAURI_INTERNALS__?: unknown;
  }
}

export function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && Boolean(window.__TAURI_INTERNALS__);
}

// Browser-preview demo store used strictly when previewing Vite outside Tauri (for headless Edge QA).
// Inside rustyfox.exe, every call routes directly to Tauri IPC.
const PREVIEW_PRESETS: ProviderPreset[] = [
  {
    label: "QQ 邮箱",
    domains: ["qq.com", "vip.qq.com"],
    imap_host: "imap.qq.com",
    imap_port: 993,
    imap_tls: "implicit_tls",
    smtp_host: "smtp.qq.com",
    smtp_port: 465,
    smtp_tls: "implicit_tls",
    send_imap_id: false,
    auto_append_sent: true,
    auth_hint: "请在 QQ 邮箱设置 -> 账户中开启 IMAP 并使用 16 位授权码登录。",
  },
  {
    label: "NetEase 163",
    domains: ["163.com"],
    imap_host: "imap.163.com",
    imap_port: 993,
    imap_tls: "implicit_tls",
    smtp_host: "smtp.163.com",
    smtp_port: 465,
    smtp_tls: "implicit_tls",
    send_imap_id: true,
    auto_append_sent: true,
    auth_hint: "163 邮箱需开启 IMAP 服务并使用客户端授权密码（自动发送 RFC 2971 ID 握手）。",
  },
  {
    label: "Gmail",
    domains: ["gmail.com", "googlemail.com"],
    imap_host: "imap.gmail.com",
    imap_port: 993,
    imap_tls: "implicit_tls",
    smtp_host: "smtp.gmail.com",
    smtp_port: 465,
    smtp_tls: "implicit_tls",
    send_imap_id: false,
    auto_append_sent: false,
    auth_hint: "请使用 Google 应用专用密码；Gmail 自动写入已发送，无需客户端重复追加。",
  },
];

let previewPolicy: McpPolicy = {
  server: {
    http_enabled: true,
    http_bind: "127.0.0.1:47291",
    require_bearer_token: true,
  },
  permissions: {
    allow_read: true,
    allow_draft: false,
    allow_attachment_write: false,
    allow_mark_read_flag: false,
    allow_move_archive_label: false,
    allow_delete: false,
    allow_permanent_delete: false,
    allow_send: false,
  },
  limits: {
    max_sends_per_hour: 20,
    max_attachment_read_mb: 10,
    max_recipients_per_send: 20,
    allowed_accounts: [],
    allowed_recipient_domains: [],
  },
};

let previewAccounts: Account[] = [
  {
    id: "demo_acc_1",
    kind: "imap",
    email: "demo@rustyfox.local",
    display_name: "Yulin",
    imap_host: "imap.qq.com",
    imap_port: 993,
    imap_tls: "implicit_tls",
    smtp_host: "smtp.qq.com",
    smtp_port: 465,
    smtp_tls: "implicit_tls",
    username: "demo@rustyfox.local",
    send_imap_id: false,
    auto_append_sent: true,
  },
  {
    id: "demo_archive_tb",
    kind: "local_archive",
    email: "archive@local",
    display_name: "Thunderbird 历史归档",
    imap_host: "",
    imap_port: 0,
    imap_tls: "plain_local",
    smtp_host: "",
    smtp_port: 0,
    smtp_tls: "plain_local",
    username: "",
    send_imap_id: false,
    auto_append_sent: false,
  },
];

let previewFolders: Folder[] = [
  { id: "demo_inbox", account_id: "demo_acc_1", imap_name: "INBOX", display_name: "收件箱", role: "inbox", uid_validity: 100, last_uid: 104, unread_count: 2 },
  { id: "demo_sent", account_id: "demo_acc_1", imap_name: "Sent", display_name: "已发送", role: "sent", uid_validity: 100, last_uid: 10, unread_count: 0 },
  { id: "demo_drafts", account_id: "demo_acc_1", imap_name: "Drafts", display_name: "草稿箱", role: "drafts", uid_validity: 100, last_uid: 1, unread_count: 0 },
  { id: "demo_archive", account_id: "demo_acc_1", imap_name: "Archive", display_name: "归档", role: "archive", uid_validity: 100, last_uid: 0, unread_count: 0 },
  { id: "demo_trash", account_id: "demo_acc_1", imap_name: "Trash", display_name: "已删除", role: "trash", uid_validity: 100, last_uid: 0, unread_count: 0 },
  { id: "arch_2025", account_id: "demo_archive_tb", imap_name: "2025/项目合同", display_name: "2025/项目合同", role: "custom", uid_validity: null, last_uid: 0, unread_count: 0 },
];

let previewLabels: Label[] = [
  { id: "lbl_finance", name: "财务发票", color: "#d97706" },
  { id: "lbl_arch", name: "架构评审", color: "#2563eb" },
  { id: "lbl_contract", name: "合同归档", color: "#16a34a" },
];

const previewMessageLabels: Record<string, string[]> = {
  demo_m1: ["lbl_finance"],
  demo_m2: ["lbl_arch"],
  demo_m3: ["lbl_arch"],
  demo_m5: ["lbl_contract"],
};

let previewFilters: FilterRule[] = [
  {
    id: "flt_demo_invoice",
    name: "财务发票自动贴标并星标",
    enabled: true,
    priority: 10,
    match_mode: "all",
    account_id: null,
    conditions: [
      { field: "subject", op: "contains", value: "发票" },
      { field: "has_attachment", op: "is_true", value: "" },
    ],
    actions: [{ type: "add_label", label_name: "财务发票" }, { type: "star" }],
    stop_processing: true,
    created_at: 1797700000,
    updated_at: 1797700000,
  },
  {
    id: "flt_demo_ci",
    name: "GitHub 构建通知自动标为已读",
    enabled: true,
    priority: 20,
    match_mode: "any",
    account_id: "demo_acc_1",
    conditions: [{ field: "from", op: "contains", value: "noreply@github.com" }],
    actions: [{ type: "mark_read" }],
    stop_processing: false,
    created_at: 1797700100,
    updated_at: 1797700100,
  },
];

let previewDrafts: Draft[] = [
  {
    id: "demo_draft_1",
    account_id: "demo_acc_1",
    to_addrs: "finance@partner.cn",
    cc_addrs: "ops@partner.cn",
    bcc_addrs: "",
    subject: "回复：2026年Q3增值税专用发票确认",
    html_body: "<p>周明你好，两笔金额已核对无误，可安排开票。</p>",
    text_body: "周明你好，两笔金额已核对无误，可安排开票。",
    in_reply_to: "<demo1@partner.cn>",
    updated_at: 1797759000,
  },
];

const previewDraftAttachments: Record<string, DraftAttachmentView[]> = {};

let previewNamedSignatures: Signature[] = [
  {
    id: "sig_demo_formal",
    name: "正式商务",
    account_id: "demo_acc_1",
    html_body: "<p><strong>Yulin</strong> · RustyFox</p><p>demo@rustyfox.local</p>",
    text_body: "Yulin · RustyFox\ndemo@rustyfox.local",
    is_default_new: true,
    is_default_reply: false,
    updated_at: 1797759000,
  },
  {
    id: "sig_demo_short",
    name: "回复简洁",
    account_id: null,
    html_body: "<p>祝好，<br/>Yulin</p>",
    text_body: "祝好，\nYulin",
    is_default_new: false,
    is_default_reply: true,
    updated_at: 1797759000,
  },
];

let previewContacts: Contact[] = [
  {
    id: "cnt_demo_1",
    display_name: "周明 · 财务部",
    email: "finance@partner.cn",
    group_name: "合作伙伴",
    notes: "Q3 发票对接人",
    frequency: 6,
    last_used_at: 1797758000,
    created_at: 1797700000,
  },
  {
    id: "cnt_demo_2",
    display_name: "林清 · 运营",
    email: "ops@partner.cn",
    group_name: "合作伙伴",
    notes: "",
    frequency: 3,
    last_used_at: 1797750000,
    created_at: 1797700000,
  },
];

const previewDetails: Record<string, RenderedMessage> = {
  demo_m1: {
    header: {
      id: "demo_m1",
      account_id: "demo_acc_1",
      folder_id: "demo_inbox",
      imap_uid: 101,
      rfc_message_id: "<demo1@partner.cn>",
      in_reply_to: null,
      references: [],
      thread_id: "thr_demo_1",
      subject: "2026年Q3增值税专用发票确认与预算清单",
      from_name: "周明 · 财务部",
      from_addr: "finance@partner.cn",
      to_addrs: "demo@rustyfox.local",
      cc_addrs: "ops@partner.cn",
      date_ts: 1797758000,
      snippet: "请核对附件中的 2026年Q3增值税专用发票 与 2026预算清单.csv，周五前确认。",
      is_read: false,
      is_starred: true,
      has_attachment: true,
      size_bytes: 184320,
      eml_rel_path: "Mail/demo_acc_1/INBOX/2026-12/1797758000_demo_m1.eml",
      content_sha256: "sha_demo_1",
    },
    text_body: "你好，请核对 2026 年 Q3 增值税专用发票及预算表，确认无误后请在周五前回复。",
    sanitized_html:
      `<div><p>你好，</p><p>请核对附件中的 <strong>2026年Q3增值税专用发票</strong> 与 <strong>2026预算清单.csv</strong>，如有税号或金额出入请直接回复此邮件，或联系 <a href="mailto:finance@partner.cn">finance@partner.cn</a>。</p>` +
      `<table cellpadding="7" cellspacing="0" border="1" style="border-collapse:collapse;border-color:#d4d1c9;font-size:13px;margin:12px 0;width:100%;max-width:540px;">` +
      `<tr bgcolor="#f3f2ef"><th align="left">费用明细</th><th align="right">不含税金额</th><th align="right">税额 (6%)</th></tr>` +
      `<tr><td>华东区技术服务费</td><td align="right">¥128,000.00</td><td align="right">¥7,680.00</td></tr>` +
      `<tr><td>ARM64 适配与验收支持</td><td align="right">¥42,000.00</td><td align="right">¥2,520.00</td></tr></table>` +
      `<p>参考对账入口：<a href="https://example.com/invoice-check">打开对账页面</a>（外链由系统默认浏览器打开，远程追踪像素已被严格 CSP 拦截）。</p></div>`,
    attachments: [
      { id: "att_1", message_id: "demo_m1", filename: "2026预算清单.csv", content_type: "text/csv", size_bytes: 94, content_id: null, part_index: 0 },
      { id: "att_2", message_id: "demo_m1", filename: "增值税发票_2026Q3.pdf", content_type: "application/pdf", size_bytes: 45, content_id: null, part_index: 1 },
    ],
    labels: [],
    thread: [],
  },
  demo_m2: {
    header: {
      id: "demo_m2",
      account_id: "demo_acc_1",
      folder_id: "demo_inbox",
      imap_uid: 102,
      rfc_message_id: "<demo2@163.com>",
      in_reply_to: null,
      references: [],
      thread_id: "thr_demo_2",
      subject: "RustyFox Windows ARM64 架构评审纪要",
      from_name: "陈工",
      from_addr: "chen@163.com",
      to_addrs: "demo@rustyfox.local",
      cc_addrs: "linhua@qq.com",
      date_ts: 1797742000,
      snippet: "本次架构评审确认 IMAP+SMTP 单轨、开放 .eml 存储、中文双路径检索与 MCP 审计日志。",
      is_read: true,
      is_starred: false,
      has_attachment: false,
      size_bytes: 6400,
      eml_rel_path: "Mail/demo_acc_1/INBOX/2026-12/1797742000_demo_m2.eml",
      content_sha256: "sha_demo_2",
    },
    text_body: "团队好，本次架构评审确认 IMAP+SMTP 单轨、标准 .eml 目录树存储与 MCP 审计日志。",
    sanitized_html:
      `<div><p>团队好，</p><p>本次架构评审确认三项基线：</p><ol>` +
      `<li>协议聚焦 <strong>IMAP + SMTP</strong>，彻底移除 POP3 与腾讯企业邮箱分支；</li>` +
      `<li>主存储采用标准 RFC 5322 <code>.eml</code> 目录树，SQLite FTS5 随时可 <code>rebuild-index</code>；</li>` +
      `<li>MCP 写操作默认关闭，全部写入 SQLite 审计日志。</li></ol>` +
      `<blockquote>原始会议纪要：建议优先覆盖 63.7 GB Thunderbird 离线归档的流式 import-mbox 场景。</blockquote></div>`,
    attachments: [],
    labels: [],
    thread: [],
  },
  demo_m3: {
    header: {
      id: "demo_m3",
      account_id: "demo_acc_1",
      folder_id: "demo_inbox",
      imap_uid: 103,
      rfc_message_id: "<demo3@qq.com>",
      in_reply_to: "<demo2@163.com>",
      references: ["<demo2@163.com>"],
      thread_id: "thr_demo_2",
      subject: "回复：RustyFox Windows ARM64 架构评审纪要",
      from_name: "林华",
      from_addr: "linhua@qq.com",
      to_addrs: "demo@rustyfox.local",
      cc_addrs: "chen@163.com",
      date_ts: 1797752000,
      snippet: "已确认，周五 14:00 同步 Windows 11 ARM64 NSIS 安装包与实测报告。",
      is_read: false,
      is_starred: false,
      has_attachment: false,
      size_bytes: 2800,
      eml_rel_path: "Mail/demo_acc_1/INBOX/2026-12/1797752000_demo_m3.eml",
      content_sha256: "sha_demo_3",
    },
    text_body: "已确认，周五 14:00 同步 Windows 11 ARM64 NSIS 安装包与实测报告。",
    sanitized_html:
      `<div><p>已确认，周五 14:00 同步 Windows 11 ARM64 NSIS 安装包与实测报告。</p>` +
      `<blockquote>在 2026-12-20 09:30，陈工 &lt;chen@163.com&gt; 写道：<br/>本次架构评审确认三项基线：IMAP+SMTP 单轨、开放 .eml 存储、MCP 默认只读。</blockquote></div>`,
    attachments: [],
    labels: [],
    thread: [],
  },
  demo_m4: {
    header: {
      id: "demo_m4",
      account_id: "demo_acc_1",
      folder_id: "demo_inbox",
      imap_uid: 104,
      rfc_message_id: "<demo4@github.com>",
      in_reply_to: null,
      references: [],
      thread_id: "thr_demo_4",
      subject: "[rustyfox] Release v0.2.0-arm64 build checklist",
      from_name: "GitHub Actions",
      from_addr: "noreply@github.com",
      to_addrs: "demo@rustyfox.local",
      cc_addrs: "",
      date_ts: 1797660000,
      snippet: "PE Machine 0xAA64 verified for rustyfox.exe, rustyfox-mcp.exe, rustyfox-cli.exe.",
      is_read: true,
      is_starred: false,
      has_attachment: false,
      size_bytes: 1900,
      eml_rel_path: "Mail/demo_acc_1/INBOX/2026-12/1797660000_demo_m4.eml",
      content_sha256: "sha_demo_4",
    },
    text_body: "All three Windows ARM64 binaries passed PE 0xAA64 header verification and clippy -D warnings.",
    sanitized_html: null,
    attachments: [],
    labels: [],
    thread: [],
  },
  demo_m5: {
    header: {
      id: "demo_m5",
      account_id: "demo_archive_tb",
      folder_id: "arch_2025",
      imap_uid: null,
      rfc_message_id: "<arch2025@vendor.cn>",
      in_reply_to: null,
      references: [],
      thread_id: "thr_arch_1",
      subject: "【历史归档】2025年度设备采购合同扫描件（GB18030）",
      from_name: "采购部档案",
      from_addr: "procurement@vendor.cn",
      to_addrs: "demo@rustyfox.local",
      cc_addrs: "",
      date_ts: 1750000000,
      snippet: "此邮件由 Thunderbird mbox 流式导入至本地归档账户，无 IMAP UID 依赖，可直接全文检索。",
      is_read: true,
      is_starred: true,
      has_attachment: false,
      size_bytes: 4200,
      eml_rel_path: "Mail/demo_archive_tb/2025/项目合同/2025-06/1750000000_demo_m5.eml",
      content_sha256: "sha_demo_5",
    },
    text_body: "此邮件由 Thunderbird mbox 流式导入至本地归档账户，保留原始 RFC 5322 .eml 文件，可随时导出为标准 mbox 或重建索引。",
    sanitized_html: null,
    attachments: [],
    labels: [],
    thread: [],
  },
};

let previewTrustedSenders: string[] = [];
const previewSignatures: Record<string, string> = {};

const previewAudits: AuditLogEntry[] = [
  { id: 2, ts: 1797758900, transport: "stdio", tool_name: "send_email", account_id: "demo_acc_1", args_digest: "to=finance@partner.cn", allowed: false, outcome: "denied", detail: "policy denied: permissions.allow_send = false" },
  { id: 1, ts: 1797758500, transport: "http", tool_name: "search_messages", account_id: "demo_acc_1", args_digest: "query=发票", allowed: true, outcome: "ok", detail: "returned 1 message(s)" },
];

function previewLabelsFor(mid: string): Label[] {
  const ids = previewMessageLabels[mid] ?? [];
  return previewLabels.filter((l) => ids.includes(l.id));
}

export const api = {
  async getShellStatus(): Promise<ShellStatus> {
    if (isTauriRuntime()) return invoke<ShellStatus>("get_shell_status");
    const mode = !previewPolicy.server.http_enabled
      ? "OFF"
      : previewPolicy.permissions.allow_send || previewPolicy.permissions.allow_delete
        ? "RW"
        : "RO";
    return {
      app_name: "RustyFox",
      arch: "aarch64",
      demo_mode: true,
      data_dir: "%LOCALAPPDATA%\\RustyFox",
      mica_applied: false,
      mica_status: "Macro neutral solid surfaces",
      decorum_status: "Snap Layouts ready",
      mcp_endpoint: previewPolicy.server.http_bind,
      mcp_running: previewPolicy.server.http_enabled,
      mcp_mode: mode,
      policy_path: "%APPDATA%\\RustyFox\\mcp_policy.toml",
    };
  },

  async setWindowTheme(isDark: boolean): Promise<void> {
    if (isTauriRuntime()) {
      await invoke("set_window_theme", { isDark });
    }
  },

  async showSnapOverlay(): Promise<void> {
    if (isTauriRuntime()) {
      await invoke("plugin:decorum|show_snap_overlay");
    }
  },

  async listPresets(): Promise<ProviderPreset[]> {
    if (isTauriRuntime()) return invoke<ProviderPreset[]>("list_presets");
    return PREVIEW_PRESETS;
  },

  async lookupPreset(email: string): Promise<ProviderPreset | null> {
    if (isTauriRuntime()) return invoke<ProviderPreset | null>("lookup_preset", { email });
    const domain = email.split("@")[1]?.toLowerCase() ?? "";
    return PREVIEW_PRESETS.find((p) => p.domains.includes(domain)) ?? null;
  },

  async listAccounts(): Promise<Account[]> {
    if (isTauriRuntime()) return invoke<Account[]>("list_accounts");
    return [...previewAccounts];
  },

  async testImapConnection(input: {
    account_id?: string | null;
    email: string;
    password?: string;
    imap_host?: string;
    imap_port?: number;
    imap_tls?: string;
    send_imap_id?: boolean;
  }): Promise<ImapConnectionTestResult> {
    if (isTauriRuntime()) {
      return invoke<ImapConnectionTestResult>("test_imap_connection", { input });
    }
    return {
      ok: true,
      idle_supported: true,
      id_handshake_sent: Boolean(input.send_imap_id),
      folder_count: 5,
      capabilities: ["IMAP4rev1", "IDLE", "ID", "MOVE"],
      sample_folders: ["收件箱", "已发送", "草稿箱", "归档", "已删除"],
    };
  },

  async addImapAccount(input: {
    email: string;
    display_name: string;
    password: string;
    imap_host?: string;
    imap_port?: number;
    imap_tls?: string;
    smtp_host?: string;
    smtp_port?: number;
    smtp_tls?: string;
    send_imap_id?: boolean;
    auto_append_sent?: boolean;
  }): Promise<Account> {
    if (isTauriRuntime()) return invoke<Account>("add_imap_account", { input });
    const acct: Account = {
      id: `acc_${Date.now()}`,
      kind: "imap",
      email: input.email,
      display_name: input.display_name || input.email,
      imap_host: input.imap_host || "imap.example.com",
      imap_port: input.imap_port || 993,
      imap_tls: input.imap_tls === "start_tls" ? "start_tls" : "implicit_tls",
      smtp_host: input.smtp_host || "smtp.example.com",
      smtp_port: input.smtp_port || 465,
      smtp_tls: input.smtp_tls === "start_tls" ? "start_tls" : "implicit_tls",
      username: input.email,
      send_imap_id: Boolean(input.send_imap_id),
      auto_append_sent: input.auto_append_sent ?? true,
    };
    previewAccounts.push(acct);
    return acct;
  },

  async updateImapAccount(input: {
    id: string;
    display_name: string;
    password?: string;
    imap_host?: string;
    imap_port?: number;
    imap_tls?: string;
    smtp_host?: string;
    smtp_port?: number;
    smtp_tls?: string;
    send_imap_id?: boolean;
    auto_append_sent?: boolean;
  }): Promise<Account> {
    if (isTauriRuntime()) return invoke<Account>("update_imap_account", { input });
    const idx = previewAccounts.findIndex((a) => a.id === input.id);
    if (idx < 0) throw new Error(`账户不存在: ${input.id}`);
    const cur = previewAccounts[idx];
    const updated: Account = {
      ...cur,
      display_name: input.display_name.trim() || cur.display_name,
      imap_host: input.imap_host || cur.imap_host,
      imap_port: input.imap_port ?? cur.imap_port,
      imap_tls: input.imap_tls === "start_tls" ? "start_tls" : input.imap_tls === "implicit_tls" ? "implicit_tls" : cur.imap_tls,
      smtp_host: input.smtp_host || cur.smtp_host,
      smtp_port: input.smtp_port ?? cur.smtp_port,
      smtp_tls: input.smtp_tls === "start_tls" ? "start_tls" : input.smtp_tls === "implicit_tls" ? "implicit_tls" : cur.smtp_tls,
      send_imap_id: input.send_imap_id ?? cur.send_imap_id,
      auto_append_sent: input.auto_append_sent ?? cur.auto_append_sent,
    };
    previewAccounts[idx] = updated;
    return updated;
  },

  async deleteAccount(accountId: string, deleteLocalEmls = false): Promise<boolean> {
    if (isTauriRuntime()) {
      return invoke<boolean>("delete_account", { accountId, deleteLocalEmls });
    }
    previewAccounts = previewAccounts.filter((a) => a.id !== accountId);
    previewFolders = previewFolders.filter((f) => f.account_id !== accountId);
    for (const id of Object.keys(previewDetails)) {
      if (previewDetails[id].header.account_id === accountId) {
        delete previewDetails[id];
      }
    }
    return true;
  },

  async listFolders(accountId: string): Promise<Folder[]> {
    if (isTauriRuntime()) return invoke<Folder[]>("list_folders", { accountId });
    return previewFolders.filter((f) => f.account_id === accountId);
  },

  async createFolder(accountId: string, name: string, parentFolderId?: string | null): Promise<Folder> {
    if (isTauriRuntime()) {
      return invoke<Folder>("create_folder", {
        accountId,
        name,
        parentFolderId: parentFolderId ?? null,
      });
    }
    const parent = parentFolderId ? previewFolders.find((f) => f.id === parentFolderId) : undefined;
    const display = parent ? `${parent.display_name}/${name.trim()}` : name.trim();
    const fld: Folder = {
      id: `fld_${Date.now()}`,
      account_id: accountId,
      imap_name: display,
      display_name: display,
      role: "custom",
      uid_validity: 1,
      last_uid: 0,
      unread_count: 0,
    };
    previewFolders.push(fld);
    return fld;
  },

  async renameFolder(folderId: string, newName: string): Promise<Folder> {
    if (isTauriRuntime()) {
      return invoke<Folder>("rename_folder", { folderId, newName });
    }
    const idx = previewFolders.findIndex((f) => f.id === folderId);
    if (idx < 0) throw new Error("文件夹不存在");
    const cur = previewFolders[idx];
    const parts = cur.display_name.split("/");
    parts[parts.length - 1] = newName.trim();
    const nextName = parts.join("/");
    const updated: Folder = { ...cur, display_name: nextName, imap_name: nextName };
    previewFolders[idx] = updated;
    return updated;
  },

  async deleteFolder(folderId: string): Promise<number> {
    if (isTauriRuntime()) return invoke<number>("delete_folder", { folderId });
    previewFolders = previewFolders.filter((f) => f.id !== folderId);
    let removed = 0;
    for (const id of Object.keys(previewDetails)) {
      if (previewDetails[id].header.folder_id === folderId) {
        delete previewDetails[id];
        removed += 1;
      }
    }
    return removed;
  },

  async markFolderAllRead(folderId: string): Promise<number> {
    if (isTauriRuntime()) return invoke<number>("mark_folder_all_read", { folderId });
    let count = 0;
    for (const d of Object.values(previewDetails)) {
      if (d.header.folder_id === folderId && !d.header.is_read) {
        d.header.is_read = true;
        count += 1;
      }
    }
    const f = previewFolders.find((x) => x.id === folderId);
    if (f) f.unread_count = 0;
    return count;
  },

  async emptyTrashFolder(folderId: string): Promise<number> {
    if (isTauriRuntime()) return invoke<number>("empty_trash_folder", { folderId });
    let count = 0;
    for (const id of Object.keys(previewDetails)) {
      if (previewDetails[id].header.folder_id === folderId) {
        delete previewDetails[id];
        count += 1;
      }
    }
    const f = previewFolders.find((x) => x.id === folderId);
    if (f) f.unread_count = 0;
    return count;
  },

  async searchMessages(params: {
    query: string;
    accountId?: string | null;
    folderId?: string | null;
    specialView?: string | null;
    sortBy?: MailSortBy;
    groupByThread?: boolean;
    limit?: number;
    offset?: number;
  }): Promise<MessageListPage> {
    const limit = params.limit ?? 100;
    const offset = params.offset ?? 0;
    const sortBy = params.sortBy ?? "date_desc";
    const groupByThread = Boolean(params.groupByThread);
    if (isTauriRuntime()) {
      return invoke<MessageListPage>("search_messages", {
        query: params.query,
        accountId: params.accountId ?? null,
        folderId: params.folderId ?? null,
        specialView: params.specialView ?? null,
        sortBy,
        groupByThread,
        limit,
        offset,
      });
    }
    let rows = Object.values(previewDetails).map((d) => d.header);
    if (params.specialView?.startsWith("label:")) {
      const targetName = params.specialView.slice(6).toLowerCase();
      rows = rows.filter((m) => previewLabelsFor(m.id).some((l) => l.name.toLowerCase() === targetName));
    } else if (params.specialView === "starred") {
      rows = rows.filter((m) => m.is_starred);
    } else if (params.specialView === "unread") {
      rows = rows.filter((m) => !m.is_read);
    } else if (params.folderId && params.specialView !== "all") {
      rows = rows.filter((m) => m.folder_id === params.folderId);
    } else if (params.accountId && params.specialView !== "all") {
      rows = rows.filter((m) => m.account_id === params.accountId);
    }

    const q = params.query.trim().toLowerCase();
    if (q) {
      rows = rows.filter((m) => {
        if (q.includes("has:attachment") && !m.has_attachment) return false;
        if (q.includes("is:unread") && m.is_read) return false;
        if (q.includes("is:starred") && !m.is_starred) return false;
        const lblMatch = q.match(/label:("([^"]+)"|(\S+))/);
        if (lblMatch) {
          const want = (lblMatch[2] || lblMatch[3] || "").toLowerCase();
          if (!previewLabelsFor(m.id).some((l) => l.name.toLowerCase() === want)) return false;
        }
        const textTerms = q
          .replace(/\b(?:has:attachment|is:unread|is:starred)\b/g, "")
          .replace(/label:(?:"[^"]+"|\S+)/g, "")
          .trim();
        if (!textTerms) return true;
        return `${m.subject} ${m.from_name ?? ""} ${m.from_addr} ${m.snippet}`.toLowerCase().includes(textTerms);
      });
    }
    const compareMsg = (a: MessageHeader, b: MessageHeader): number => {
      switch (sortBy) {
        case "date_asc":
          return a.date_ts - b.date_ts;
        case "from_asc":
          return (a.from_name || a.from_addr).localeCompare(b.from_name || b.from_addr);
        case "subject_asc":
          return a.subject.localeCompare(b.subject);
        case "size_desc":
          return b.size_bytes - a.size_bytes;
        default:
          return b.date_ts - a.date_ts;
      }
    };

    if (groupByThread) {
      const map = new Map<string, MessageHeader[]>();
      for (const m of rows) {
        const list = map.get(m.thread_id) ?? [];
        list.push(m);
        map.set(m.thread_id, list);
      }
      const allThreads: ThreadSummary[] = Array.from(map.entries()).map(([tid, list]) => {
        const asc = [...list].sort((a, b) => a.date_ts - b.date_ts);
        const latest = asc[asc.length - 1];
        const parts = Array.from(new Set(asc.map((x) => x.from_name || x.from_addr)));
        return {
          thread_id: tid,
          latest_message: latest,
          thread_count: asc.length,
          unread_count: asc.filter((x) => !x.is_read).length,
          participants: parts,
          has_attachment: asc.some((x) => x.has_attachment),
          any_starred: asc.some((x) => x.is_starred),
          message_ids: asc.map((x) => x.id),
        };
      });
      allThreads.sort((a, b) => compareMsg(a.latest_message, b.latest_message));
      const pagedThreads = allThreads.slice(offset, offset + limit);
      return {
        items: pagedThreads.map((t) => t.latest_message),
        threads: pagedThreads,
        total: allThreads.length,
        offset,
        has_more: offset + pagedThreads.length < allThreads.length,
      };
    }

    const sorted = rows.sort(compareMsg);
    const items = sorted.slice(offset, offset + limit);
    return {
      items,
      threads: [],
      total: sorted.length,
      offset,
      has_more: offset + items.length < sorted.length,
    };
  },

  async listThreadHeaders(threadId: string): Promise<MessageHeader[]> {
    if (isTauriRuntime()) return invoke<MessageHeader[]>("list_thread_headers", { threadId });
    return Object.values(previewDetails)
      .map((d) => d.header)
      .filter((h) => h.thread_id === threadId)
      .sort((a, b) => a.date_ts - b.date_ts);
  },

  async listAttachmentsCenter(params: {
    query?: string;
    kind?: AttachmentKindFilter;
    accountId?: string | null;
    sortBy?: AttachmentSortBy;
    limit?: number;
    offset?: number;
  }): Promise<AttachmentCenterPage> {
    const limit = params.limit ?? 100;
    const offset = params.offset ?? 0;
    if (isTauriRuntime()) {
      return invoke<AttachmentCenterPage>("list_attachments_center", {
        query: params.query ?? "",
        kind: params.kind ?? "all",
        accountId: params.accountId ?? null,
        sortBy: params.sortBy ?? "date_desc",
        limit,
        offset,
      });
    }
    const items = Object.values(previewDetails)
      .flatMap((d) =>
        d.attachments.map((a) => ({
          id: a.id,
          message_id: d.header.id,
          account_id: d.header.account_id,
          folder_id: d.header.folder_id,
          filename: a.filename,
          content_type: a.content_type,
          size_bytes: a.size_bytes,
          content_id: a.content_id,
          part_index: a.part_index,
          subject: d.header.subject,
          from_name: d.header.from_name,
          from_addr: d.header.from_addr,
          date_ts: d.header.date_ts,
        })),
      )
      .filter((x) => {
        if (params.accountId && x.account_id !== params.accountId) return false;
        const q = (params.query ?? "").trim().toLowerCase();
        if (q && !`${x.filename} ${x.subject} ${x.from_name ?? ""} ${x.from_addr}`.toLowerCase().includes(q)) {
          return false;
        }
        return true;
      });
    return {
      items: items.slice(offset, offset + limit),
      total: items.length,
      offset,
      has_more: offset + limit < items.length,
    };
  },

  async getMessageDetail(messageId: string): Promise<RenderedMessage | null> {
    if (isTauriRuntime()) return invoke<RenderedMessage | null>("get_message_detail", { messageId });
    const item = previewDetails[messageId];
    if (!item) return null;
    const thread = Object.values(previewDetails)
      .filter((d) => d.header.thread_id === item.header.thread_id)
      .sort((a, b) => a.header.date_ts - b.header.date_ts)
      .map((d) => ({
        header: d.header,
        text_body: d.text_body,
        sanitized_html: d.sanitized_html,
        attachments: d.attachments,
      }));
    return { ...item, labels: previewLabelsFor(messageId), thread };
  },

  async setMessageFlags(messageIds: string[], isRead?: boolean, isStarred?: boolean): Promise<number> {
    if (isTauriRuntime()) {
      return invoke<number>("set_message_flags", {
        messageIds,
        isRead: isRead ?? null,
        isStarred: isStarred ?? null,
      });
    }
    for (const id of messageIds) {
      const d = previewDetails[id];
      if (!d) continue;
      if (isRead !== undefined) d.header.is_read = isRead;
      if (isStarred !== undefined) d.header.is_starred = isStarred;
    }
    return messageIds.length;
  },

  async moveMessagesToRole(
    messageIds: string[],
    targetRole: "archive" | "trash" | "inbox" | "junk",
  ): Promise<number> {
    if (isTauriRuntime()) return invoke<number>("move_messages_to_role", { messageIds, targetRole });
    const targetFolder =
      targetRole === "archive"
        ? "demo_archive"
        : targetRole === "trash"
          ? "demo_trash"
          : targetRole === "junk"
            ? "demo_junk"
            : "demo_inbox";
    for (const id of messageIds) {
      if (previewDetails[id]) previewDetails[id].header.folder_id = targetFolder;
    }
    return messageIds.length;
  },

  async moveMessagesToFolder(messageIds: string[], targetFolderId: string): Promise<number> {
    if (isTauriRuntime()) {
      return invoke<number>("move_messages_to_folder", { messageIds, targetFolderId });
    }
    let moved = 0;
    for (const id of messageIds) {
      if (previewDetails[id]) {
        previewDetails[id].header.folder_id = targetFolderId;
        moved += 1;
      }
    }
    return moved;
  },

  async restoreMessagesToFolders(items: { message_id: string; folder_id: string }[]): Promise<number> {
    if (isTauriRuntime()) return invoke<number>("restore_messages_to_folders", { items });
    for (const it of items) {
      if (previewDetails[it.message_id]) previewDetails[it.message_id].header.folder_id = it.folder_id;
    }
    return items.length;
  },

  async deleteMessagesPermanently(messageIds: string[]): Promise<number> {
    if (isTauriRuntime()) return invoke<number>("delete_messages_permanently", { messageIds });
    for (const id of messageIds) {
      delete previewDetails[id];
    }
    return messageIds.length;
  },

  async listLabels(): Promise<LabelWithCounts[]> {
    if (isTauriRuntime()) return invoke<LabelWithCounts[]>("list_labels");
    return previewLabels.map((l) => {
      const matched = Object.values(previewDetails).filter((d) =>
        (previewMessageLabels[d.header.id] ?? []).includes(l.id),
      );
      return {
        ...l,
        total_count: matched.length,
        unread_count: matched.filter((d) => !d.header.is_read).length,
      };
    });
  },

  async upsertLabel(id: string | null, name: string, color: string): Promise<Label> {
    if (isTauriRuntime()) return invoke<Label>("upsert_label", { id, name, color });
    const clean = name.trim();
    const existing = previewLabels.find((l) => (id ? l.id === id : l.name.toLowerCase() === clean.toLowerCase()));
    if (existing) {
      existing.name = clean;
      existing.color = color;
      return { ...existing };
    }
    const created: Label = { id: `lbl_${Date.now()}`, name: clean, color };
    previewLabels.push(created);
    return created;
  },

  async deleteLabel(labelId: string): Promise<boolean> {
    if (isTauriRuntime()) return invoke<boolean>("delete_label", { labelId });
    previewLabels = previewLabels.filter((l) => l.id !== labelId);
    for (const mid of Object.keys(previewMessageLabels)) {
      previewMessageLabels[mid] = previewMessageLabels[mid].filter((id) => id !== labelId);
    }
    return true;
  },

  async getLabelsForMessages(messageIds: string[]): Promise<Record<string, Label[]>> {
    if (isTauriRuntime()) return invoke<Record<string, Label[]>>("get_labels_for_messages", { messageIds });
    const out: Record<string, Label[]> = {};
    for (const mid of messageIds) {
      const list = previewLabelsFor(mid);
      if (list.length > 0) out[mid] = list;
    }
    return out;
  },

  async setMessagesLabel(messageIds: string[], labelName: string, attach: boolean): Promise<number> {
    if (isTauriRuntime()) {
      return invoke<number>("set_messages_label", { messageIds, labelName, attach });
    }
    let lbl = previewLabels.find((l) => l.name.toLowerCase() === labelName.trim().toLowerCase());
    if (!lbl && attach) {
      lbl = { id: `lbl_${Date.now()}`, name: labelName.trim(), color: "#2563eb" };
      previewLabels.push(lbl);
    }
    if (!lbl) return 0;
    for (const mid of messageIds) {
      const cur = previewMessageLabels[mid] ?? [];
      if (attach) {
        if (!cur.includes(lbl.id)) previewMessageLabels[mid] = [...cur, lbl.id];
      } else {
        previewMessageLabels[mid] = cur.filter((x) => x !== lbl.id);
      }
    }
    return messageIds.length;
  },

  async listFilters(): Promise<FilterRule[]> {
    if (isTauriRuntime()) return invoke<FilterRule[]>("list_filters");
    return [...previewFilters].sort((a, b) => a.priority - b.priority);
  },

  async upsertFilter(input: {
    id?: string | null;
    name: string;
    enabled: boolean;
    priority?: number;
    match_mode: FilterMatchMode;
    account_id?: string | null;
    conditions: FilterCondition[];
    actions: FilterAction[];
    stop_processing: boolean;
  }): Promise<FilterRule> {
    if (isTauriRuntime()) return invoke<FilterRule>("upsert_filter", { input });
    const now = Math.floor(Date.now() / 1000);
    const id = input.id || `flt_${Date.now()}`;
    const existingIdx = previewFilters.findIndex((f) => f.id === id);
    const rule: FilterRule = {
      id,
      name: input.name.trim(),
      enabled: input.enabled,
      priority: input.priority ?? (existingIdx >= 0 ? previewFilters[existingIdx].priority : (previewFilters.length + 1) * 10),
      match_mode: input.match_mode,
      account_id: input.account_id ?? null,
      conditions: input.conditions,
      actions: input.actions,
      stop_processing: input.stop_processing,
      created_at: existingIdx >= 0 ? previewFilters[existingIdx].created_at : now,
      updated_at: now,
    };
    if (existingIdx >= 0) previewFilters[existingIdx] = rule;
    else previewFilters.push(rule);
    return rule;
  },

  async deleteFilter(filterId: string): Promise<boolean> {
    if (isTauriRuntime()) return invoke<boolean>("delete_filter", { filterId });
    previewFilters = previewFilters.filter((f) => f.id !== filterId);
    return true;
  },

  async reorderFilters(orderedIds: string[]): Promise<void> {
    if (isTauriRuntime()) return invoke<void>("reorder_filters", { orderedIds });
    orderedIds.forEach((id, idx) => {
      const f = previewFilters.find((x) => x.id === id);
      if (f) f.priority = (idx + 1) * 10;
    });
  },

  async runFiltersOnFolder(
    folderId: string,
    filterIds: string[] | null,
    dryRun: boolean,
  ): Promise<FilterRunReport> {
    if (isTauriRuntime()) {
      return invoke<FilterRunReport>("run_filters_on_folder", { folderId, filterIds, dryRun });
    }
    const msgs = Object.values(previewDetails).filter((d) => d.header.folder_id === folderId);
    const rules = previewFilters
      .filter((r) => r.enabled && (!filterIds || filterIds.includes(r.id)))
      .sort((a, b) => a.priority - b.priority);
    const previews: FilterRunReport["previews"] = [];
    for (const d of msgs) {
      const matchedNames: string[] = [];
      const actionsSummary: string[] = [];
      for (const r of rules) {
        const hit =
          r.match_mode === "all"
            ? r.conditions.every((c) => evalPreviewCond(c, d))
            : r.conditions.some((c) => evalPreviewCond(c, d));
        if (!hit) continue;
        matchedNames.push(r.name);
        for (const a of r.actions) {
          if (a.type === "mark_read") {
            actionsSummary.push("标为已读");
            if (!dryRun) d.header.is_read = true;
          } else if (a.type === "star") {
            actionsSummary.push("加星标");
            if (!dryRun) d.header.is_starred = true;
          } else if (a.type === "add_label") {
            actionsSummary.push(`贴标签:${a.label_name}`);
            if (!dryRun) void this.setMessagesLabel([d.header.id], a.label_name, true);
          } else if (a.type === "archive") {
            actionsSummary.push("归档");
            if (!dryRun) d.header.folder_id = "demo_archive";
          } else if (a.type === "move_to_trash") {
            actionsSummary.push("移至已删除");
            if (!dryRun) d.header.folder_id = "demo_trash";
          } else if (a.type === "move_to_folder") {
            actionsSummary.push(`移动:${a.folder_id}`);
            if (!dryRun) d.header.folder_id = a.folder_id;
          }
        }
        if (r.stop_processing) break;
      }
      if (matchedNames.length > 0) {
        previews.push({
          message_id: d.header.id,
          subject: d.header.subject,
          from_addr: d.header.from_addr,
          matched_rules: matchedNames,
          actions_summary: actionsSummary,
        });
      }
    }
    return { scanned: msgs.length, matched: previews.length, dry_run: dryRun, previews };
  },

  async listDrafts(accountId?: string | null): Promise<Draft[]> {
    if (isTauriRuntime()) return invoke<Draft[]>("list_drafts", { accountId: accountId ?? null });
    return accountId ? previewDrafts.filter((d) => d.account_id === accountId) : [...previewDrafts];
  },

  async getDraft(draftId: string): Promise<Draft | null> {
    if (isTauriRuntime()) return invoke<Draft | null>("get_draft", { draftId });
    return previewDrafts.find((d) => d.id === draftId) ?? null;
  },

  async deleteDraft(draftId: string): Promise<boolean> {
    if (isTauriRuntime()) return invoke<boolean>("delete_draft", { draftId });
    previewDrafts = previewDrafts.filter((d) => d.id !== draftId);
    return true;
  },

  async listDraftAttachments(draftId: string): Promise<DraftAttachmentView[]> {
    if (isTauriRuntime()) {
      return invoke<DraftAttachmentView[]>("list_draft_attachments", { draftId });
    }
    return [...(previewDraftAttachments[draftId] ?? [])];
  },

  async saveDraft(input: {
    id?: string | null;
    account_id: string;
    to_addrs: string;
    cc_addrs?: string;
    bcc_addrs?: string;
    subject: string;
    html_body?: string;
    text_body: string;
    in_reply_to?: string | null;
    attachments?: {
      id?: string;
      filename: string;
      content_type?: string;
      base64?: string;
      source_message_id?: string;
      source_part_index?: number;
      draft_attachment_id?: string;
      content_id?: string;
      is_inline?: boolean;
    }[];
  }): Promise<Draft> {
    if (isTauriRuntime()) return invoke<Draft>("save_draft", { input });
    const draft: Draft = {
      id: input.id || `drf_${Date.now()}`,
      account_id: input.account_id,
      to_addrs: input.to_addrs,
      cc_addrs: input.cc_addrs ?? "",
      bcc_addrs: input.bcc_addrs ?? "",
      subject: input.subject,
      html_body: input.html_body ?? "",
      text_body: input.text_body,
      in_reply_to: input.in_reply_to ?? null,
      updated_at: Math.floor(Date.now() / 1000),
    };
    const idx = previewDrafts.findIndex((d) => d.id === draft.id);
    if (idx >= 0) previewDrafts[idx] = draft;
    else previewDrafts.unshift(draft);
    if (input.attachments) {
      previewDraftAttachments[draft.id] = input.attachments.map((a, i) => ({
        id: a.draft_attachment_id || a.id || `da_${Date.now()}_${i}`,
        draft_id: draft.id,
        filename: a.filename,
        content_type: a.content_type || "application/octet-stream",
        size_bytes: a.base64 ? Math.floor((a.base64.length * 3) / 4) : 0,
        content_id: a.content_id ?? null,
        is_inline: Boolean(a.is_inline),
        data_uri: a.is_inline && a.base64 ? `data:${a.content_type || "image/png"};base64,${a.base64}` : null,
      }));
    }
    return draft;
  },

  async sendEmail(input: {
    account_id: string;
    to: string[];
    cc?: string[];
    bcc?: string[];
    subject: string;
    text_body: string;
    html_body?: string;
    in_reply_to?: string | null;
    references?: string[];
    attachments?: {
      filename: string;
      content_type?: string;
      base64?: string;
      source_message_id?: string;
      source_part_index?: number;
      draft_attachment_id?: string;
      content_id?: string;
      is_inline?: boolean;
    }[];
    draft_id?: string | null;
  }): Promise<{ message_id: string; eml_rel_path: string; mode: string; warning?: string | null }> {
    if (isTauriRuntime()) return invoke("send_email_ui", { input });
    if (input.draft_id) {
      previewDrafts = previewDrafts.filter((d) => d.id !== input.draft_id);
      delete previewDraftAttachments[input.draft_id];
    }
    return {
      message_id: `msg_${Date.now()}`,
      eml_rel_path: `Mail/${input.account_id}/Sent/2026-12/demo.eml`,
      mode: "demo-local",
      warning: null,
    };
  },

  async syncAccount(accountId: string): Promise<SyncSummary> {
    if (isTauriRuntime()) return invoke<SyncSummary>("sync_account_ui", { accountId });
    return { account_id: accountId, folders_synced: 1, messages_fetched: 0, filters_matched: 0 };
  },

  async importMbox(sourcePath: string, archiveName: string, mergeAccountId?: string): Promise<ImportStats> {
    if (isTauriRuntime()) {
      return invoke<ImportStats>("import_mbox_ui", {
        sourcePath,
        archiveName,
        mergeAccountId: mergeAccountId || null,
      });
    }
    return { account_id: "demo_archive_tb", folders_touched: 3, imported: 128, skipped_expunged: 14, skipped_duplicates: 2, errors: 0 };
  },

  async importEml(sourceDir: string, archiveName: string, mergeAccountId?: string): Promise<ImportStats> {
    if (isTauriRuntime()) {
      return invoke<ImportStats>("import_eml_ui", {
        sourceDir,
        archiveName,
        mergeAccountId: mergeAccountId || null,
      });
    }
    return { account_id: "demo_archive_tb", folders_touched: 1, imported: 42, skipped_expunged: 0, skipped_duplicates: 0, errors: 0 };
  },

  async exportMbox(folderId: string, destPath: string): Promise<number> {
    if (isTauriRuntime()) return invoke<number>("export_mbox_ui", { folderId, destPath });
    return 12;
  },

  async rebuildIndex(): Promise<ImportStats> {
    if (isTauriRuntime()) return invoke<ImportStats>("rebuild_index_ui");
    return { account_id: "*", folders_touched: 6, imported: 5, skipped_expunged: 0, skipped_duplicates: 0, errors: 0 };
  },

  async extractAttachment(messageId: string, partIndex: number, filename: string): Promise<string> {
    if (isTauriRuntime()) {
      return invoke<string>("extract_attachment_to_downloads", { messageId, partIndex, filename });
    }
    return `%USERPROFILE%\\Downloads\\${filename}`;
  },

  async extractAttachmentToPath(messageId: string, partIndex: number, destPath: string): Promise<string> {
    if (isTauriRuntime()) {
      return invoke<string>("extract_attachment_to_path", { messageId, partIndex, destPath });
    }
    return destPath;
  },

  async extractAllAttachmentsToDir(messageId: string, destDir: string): Promise<string[]> {
    if (isTauriRuntime()) {
      return invoke<string[]>("extract_all_attachments_to_dir", { messageId, destDir });
    }
    return [`${destDir}\\demo_attachment.pdf`];
  },

  async readAttachmentPreview(messageId: string, partIndex: number): Promise<AttachmentPreviewPayload> {
    if (isTauriRuntime()) {
      return invoke<AttachmentPreviewPayload>("read_attachment_preview", { messageId, partIndex });
    }
    return {
      filename: "preview_demo.txt",
      content_type: "text/plain",
      size_bytes: 128,
      kind: "text",
      data_uri: null,
      text_content: "预览模式占位内容（在 Tauri 桌面环境中将直接从 SSOT .eml 实时解码预览图片、PDF 与文本）。",
      message: null,
    };
  },

  async exportMessageEml(messageId: string, destPath: string): Promise<string> {
    if (isTauriRuntime()) {
      return invoke<string>("export_message_eml", { messageId, destPath });
    }
    return destPath;
  },

  async pickSaveAttachmentPath(defaultName: string): Promise<string | null> {
    if (!isTauriRuntime()) return `C:\\Users\\demo\\Downloads\\${defaultName}`;
    const res = await saveDialog({
      title: "附件另存为",
      defaultPath: defaultName,
    });
    return typeof res === "string" ? res : null;
  },

  async pickSaveEmlPath(defaultName: string): Promise<string | null> {
    if (!isTauriRuntime()) return `C:\\Users\\demo\\Downloads\\${defaultName}`;
    const res = await saveDialog({
      title: "导出邮件为 .eml",
      defaultPath: defaultName.endsWith(".eml") ? defaultName : `${defaultName}.eml`,
      filters: [{ name: "EML 邮件文件", extensions: ["eml"] }],
    });
    return typeof res === "string" ? res : null;
  },

  async pickDirectory(title = "选择保存目录"): Promise<string | null> {
    if (!isTauriRuntime()) return "C:\\Users\\demo\\Downloads";
    const res = await openDialog({ directory: true, multiple: false, title });
    return typeof res === "string" ? res : null;
  },

  async fetchRemoteImages(urls: string[]): Promise<Record<string, string>> {
    if (isTauriRuntime()) return invoke<Record<string, string>>("fetch_remote_images", { urls });
    return {};
  },

  async listTrustedRemoteSenders(): Promise<string[]> {
    if (isTauriRuntime()) return invoke<string[]>("list_trusted_remote_senders");
    return [...previewTrustedSenders];
  },

  async trustRemoteSender(senderAddr: string): Promise<string[]> {
    if (isTauriRuntime()) return invoke<string[]>("trust_remote_sender", { senderAddr });
    const norm = senderAddr.trim().toLowerCase();
    if (norm && !previewTrustedSenders.includes(norm)) previewTrustedSenders.push(norm);
    return [...previewTrustedSenders];
  },

  async untrustRemoteSender(senderAddr: string): Promise<string[]> {
    if (isTauriRuntime()) return invoke<string[]>("untrust_remote_sender", { senderAddr });
    const norm = senderAddr.trim().toLowerCase();
    previewTrustedSenders = previewTrustedSenders.filter((s) => s !== norm);
    return [...previewTrustedSenders];
  },

  async listAccountSignatures(): Promise<Record<string, string>> {
    if (isTauriRuntime()) return invoke<Record<string, string>>("list_account_signatures");
    return { ...previewSignatures };
  },

  async setAccountSignature(accountId: string, signatureText: string): Promise<void> {
    if (isTauriRuntime()) return invoke("set_account_signature", { accountId, signatureText });
    previewSignatures[accountId] = signatureText;
  },

  async getMcpSettings(): Promise<McpSettingsSnapshot> {
    if (isTauriRuntime()) return invoke<McpSettingsSnapshot>("get_mcp_settings");
    const modeBadge = !previewPolicy.server.http_enabled
      ? "OFF"
      : previewPolicy.permissions.allow_draft ||
          previewPolicy.permissions.allow_attachment_write ||
          previewPolicy.permissions.allow_send ||
          previewPolicy.permissions.allow_delete ||
          previewPolicy.permissions.allow_permanent_delete ||
          previewPolicy.permissions.allow_move_archive_label ||
          previewPolicy.permissions.allow_mark_read_flag
        ? "RW"
        : "RO";
    return {
      policy: previewPolicy,
      bearer_token: "rfx_9b4f21c8e7a04d1f8c3a9e6b2d4f1a0c9e8d7c6b5a4f3e2d1c0b9a8f7e6d5c4b",
      token_warning: null,
      endpoint: previewPolicy.server.http_bind,
      running: previewPolicy.server.http_enabled,
      mode_badge: modeBadge,
      policy_path: "%APPDATA%\\RustyFox\\mcp_policy.toml",
      stdio_config_json: JSON.stringify(
        { mcpServers: { rustyfox: { command: "rustyfox-mcp.exe", args: [] } } },
        null,
        2,
      ),
    };
  },

  async saveMcpPolicy(policy: McpPolicy): Promise<McpPolicy> {
    if (isTauriRuntime()) return invoke<McpPolicy>("save_mcp_policy_ui", { policy });
    previewPolicy = policy;
    return policy;
  },

  async listMcpAuditLog(limit = 50): Promise<AuditLogEntry[]> {
    if (isTauriRuntime()) return invoke<AuditLogEntry[]>("list_mcp_audit_log", { limit });
    return previewAudits;
  },

  async openExternalUrl(url: string): Promise<void> {
    if (isTauriRuntime()) {
      await invoke("open_external_url", { url });
    } else {
      window.open(url, "_blank", "noopener,noreferrer");
    }
  },

  async openDataDir(): Promise<void> {
    if (isTauriRuntime()) {
      await invoke("open_data_dir");
    }
  },

  async getMessageRawSource(messageId: string): Promise<string> {
    if (isTauriRuntime()) {
      return invoke<string>("get_message_raw_source", { messageId });
    }
    const found = previewDetails[messageId];
    if (!found) {
      return "Subject: (预览邮件)\r\n\r\n无法找到演示邮件源码。";
    }
    return [
      `From: ${found.header.from_name ? `"${found.header.from_name}" <${found.header.from_addr}>` : found.header.from_addr}`,
      `To: ${found.header.to_addrs}`,
      found.header.cc_addrs ? `Cc: ${found.header.cc_addrs}` : "",
      `Subject: ${found.header.subject}`,
      found.header.rfc_message_id ? `Message-ID: ${found.header.rfc_message_id}` : "",
      `Content-Type: text/plain; charset="utf-8"`,
      "",
      found.text_body,
    ]
      .filter(Boolean)
      .join("\r\n");
  },

  async listSignatures(): Promise<Signature[]> {
    if (isTauriRuntime()) return invoke<Signature[]>("list_signatures");
    return [...previewNamedSignatures];
  },

  async upsertSignature(input: {
    id?: string | null;
    name: string;
    account_id?: string | null;
    html_body: string;
    text_body: string;
    is_default_new?: boolean;
    is_default_reply?: boolean;
  }): Promise<Signature> {
    if (isTauriRuntime()) return invoke<Signature>("upsert_signature", { input });
    const sig: Signature = {
      id: input.id || `sig_${Date.now()}`,
      name: input.name.trim() || "未命名签名",
      account_id: input.account_id || null,
      html_body: input.html_body,
      text_body: input.text_body,
      is_default_new: Boolean(input.is_default_new),
      is_default_reply: Boolean(input.is_default_reply),
      updated_at: Math.floor(Date.now() / 1000),
    };
    if (sig.is_default_new) {
      previewNamedSignatures.forEach((s) => {
        if (s.account_id === sig.account_id && s.id !== sig.id) s.is_default_new = false;
      });
    }
    if (sig.is_default_reply) {
      previewNamedSignatures.forEach((s) => {
        if (s.account_id === sig.account_id && s.id !== sig.id) s.is_default_reply = false;
      });
    }
    const idx = previewNamedSignatures.findIndex((s) => s.id === sig.id);
    if (idx >= 0) previewNamedSignatures[idx] = sig;
    else previewNamedSignatures.unshift(sig);
    return sig;
  },

  async deleteSignature(signatureId: string): Promise<boolean> {
    if (isTauriRuntime()) return invoke<boolean>("delete_signature", { signatureId });
    previewNamedSignatures = previewNamedSignatures.filter((s) => s.id !== signatureId);
    return true;
  },

  async setDefaultSignature(
    accountId: string | null,
    kind: "new" | "reply",
    signatureId: string | null,
  ): Promise<void> {
    if (isTauriRuntime()) {
      await invoke("set_default_signature", {
        accountId,
        kind,
        signatureId,
      });
      return;
    }
    previewNamedSignatures.forEach((s) => {
      if (s.account_id === accountId) {
        if (kind === "new") s.is_default_new = s.id === signatureId;
        else s.is_default_reply = s.id === signatureId;
      }
    });
  },

  async listContacts(query?: string, groupName?: string): Promise<Contact[]> {
    if (isTauriRuntime()) {
      return invoke<Contact[]>("list_contacts", {
        query: query || null,
        groupName: groupName || null,
      });
    }
    const q = (query ?? "").trim().toLowerCase();
    return previewContacts.filter((c) => {
      if (groupName && c.group_name !== groupName) return false;
      if (!q) return true;
      return (
        c.display_name.toLowerCase().includes(q) ||
        c.email.toLowerCase().includes(q) ||
        c.group_name.toLowerCase().includes(q)
      );
    });
  },

  async upsertContact(input: {
    id?: string | null;
    display_name: string;
    email: string;
    group_name?: string;
    notes?: string;
  }): Promise<Contact> {
    if (isTauriRuntime()) return invoke<Contact>("upsert_contact", { input });
    const email = input.email.trim().toLowerCase();
    const existing = previewContacts.find((c) => (input.id ? c.id === input.id : c.email === email));
    if (existing) {
      existing.display_name = input.display_name.trim() || email;
      existing.email = email;
      existing.group_name = (input.group_name ?? "").trim();
      existing.notes = (input.notes ?? "").trim();
      return { ...existing };
    }
    const created: Contact = {
      id: `cnt_${Date.now()}`,
      display_name: input.display_name.trim() || email.split("@")[0],
      email,
      group_name: (input.group_name ?? "").trim(),
      notes: (input.notes ?? "").trim(),
      frequency: 0,
      last_used_at: 0,
      created_at: Math.floor(Date.now() / 1000),
    };
    previewContacts.unshift(created);
    return created;
  },

  async deleteContact(contactId: string): Promise<boolean> {
    if (isTauriRuntime()) return invoke<boolean>("delete_contact", { contactId });
    previewContacts = previewContacts.filter((c) => c.id !== contactId);
    return true;
  },

  async suggestContacts(query: string, limit = 8): Promise<ContactSuggestion[]> {
    if (isTauriRuntime()) return invoke<ContactSuggestion[]>("suggest_contacts", { query, limit });
    const q = query.trim().toLowerCase();
    const list: ContactSuggestion[] = previewContacts.map((c) => ({
      display_name: c.display_name,
      email: c.email,
      group_name: c.group_name,
      frequency: c.frequency + 1,
      last_used_at: c.last_used_at,
      is_saved_contact: true,
    }));
    return list
      .filter((c) => !q || c.email.includes(q) || c.display_name.toLowerCase().includes(q))
      .slice(0, limit);
  },

  async importContactsVcf(sourcePath: string): Promise<{ imported: number; updated: number }> {
    if (isTauriRuntime()) {
      return invoke<{ imported: number; updated: number }>("import_contacts_vcf", { sourcePath });
    }
    return { imported: 2, updated: 0 };
  },

  async exportContactsVcf(destPath: string): Promise<number> {
    if (isTauriRuntime()) return invoke<number>("export_contacts_vcf", { destPath });
    return previewContacts.length;
  },

  async pickPath(kind: "mbox-file" | "folder" | "save-mbox" | "vcf-file" | "save-vcf"): Promise<string | null> {
    if (!isTauriRuntime()) return null;
    if (kind === "save-mbox") {
      const picked = await saveDialog({
        title: "选择导出 mbox 保存路径",
        defaultPath: "export.mbox",
        filters: [{ name: "MBOX 归档", extensions: ["mbox"] }],
      });
      return typeof picked === "string" ? picked : null;
    }
    if (kind === "save-vcf") {
      const picked = await saveDialog({
        title: "导出通讯录为 vCard (.vcf)",
        defaultPath: "rustyfox-contacts.vcf",
        filters: [{ name: "vCard 联系人", extensions: ["vcf"] }],
      });
      return typeof picked === "string" ? picked : null;
    }
    if (kind === "vcf-file") {
      const picked = await openDialog({
        title: "选择 vCard (.vcf) 联系人文件",
        directory: false,
        multiple: false,
        filters: [{ name: "vCard 联系人", extensions: ["vcf"] }],
      });
      return typeof picked === "string" ? picked : null;
    }
    const picked = await openDialog({
      title: kind === "folder" ? "选择文件夹" : "选择 mbox 邮件归档文件",
      directory: kind === "folder",
      multiple: false,
    });
    return typeof picked === "string" ? picked : null;
  },

  async buildReplyQuote(input: {
    chinese_locale: boolean;
    from: string;
    date_display: string;
    to: string;
    subject: string;
    original_html?: string | null;
    original_text: string;
  }): Promise<string> {
    if (isTauriRuntime()) {
      return invoke<string>("build_reply_quote_ui", {
        chineseLocale: input.chinese_locale,
        from: input.from,
        dateDisplay: input.date_display,
        to: input.to,
        subject: input.subject,
        originalHtml: input.original_html ?? null,
        originalText: input.original_text,
      });
    }
    const esc = (s: string) =>
      s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");
    const divider = input.chinese_locale
      ? "------------------ 原始邮件 ------------------"
      : "------------------ Original ------------------";
    const body = input.original_html?.trim()
      ? input.original_html
      : `<p>${esc(input.original_text).replace(/\r\n/g, "\n").replace(/\n/g, "<br/>")}</p>`;
    return `<br/><div class="rf-quote-divider">${divider}</div><blockquote class="rf-quote" style="margin:8px 0 0 0;padding-left:10px;border-left:2px solid #d6d3cd;"><div class="rf-quote-meta" style="font-size:12px;color:#57534e;margin-bottom:8px;"><div><b>发件人:</b> ${esc(input.from)}</div><div><b>发送时间:</b> ${esc(input.date_display)}</div><div><b>收件人:</b> ${esc(input.to)}</div><div><b>主题:</b> ${esc(input.subject)}</div></div>${body}</blockquote>`;
  },

  async setAppBehaviorPrefs(closeToTray: boolean, desktopNotifications: boolean): Promise<void> {
    if (isTauriRuntime()) {
      await invoke("set_app_behavior_prefs", { closeToTray, desktopNotifications });
    }
  },

  async updateTrayUnreadCount(unreadTotal: number): Promise<void> {
    if (isTauriRuntime()) {
      await invoke("update_tray_unread_count", { unreadTotal });
    }
  },

  async sendTestNotification(): Promise<void> {
    if (isTauriRuntime()) {
      await invoke("send_test_notification");
    }
  },

  async quitApp(): Promise<void> {
    if (isTauriRuntime()) {
      await invoke("quit_app");
    }
  },
};

function evalPreviewCond(c: FilterCondition, d: RenderedMessage): boolean {
  const val = c.value.trim().toLowerCase();
  if (c.field === "has_attachment") {
    return c.op === "is_false" ? !d.header.has_attachment : d.header.has_attachment;
  }
  const text =
    c.field === "from"
      ? `${d.header.from_name ?? ""} ${d.header.from_addr}`.toLowerCase()
      : c.field === "to"
        ? `${d.header.to_addrs} ${d.header.cc_addrs}`.toLowerCase()
        : c.field === "subject"
          ? d.header.subject.toLowerCase()
          : c.field === "account"
            ? d.header.account_id.toLowerCase()
            : d.text_body.toLowerCase();
  if (c.op === "contains") return Boolean(val) && text.includes(val);
  if (c.op === "not_contains") return !val || !text.includes(val);
  if (c.op === "equals") return text.trim() === val;
  if (c.op === "starts_with") return Boolean(val) && text.startsWith(val);
  if (c.op === "ends_with") return Boolean(val) && text.endsWith(val);
  return false;
}
