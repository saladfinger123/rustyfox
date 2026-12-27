import type {
  Account,
  AccountConnectionStatus,
  AccountSyncPolicy,
  AttachmentCenterPage,
  AttachmentKindFilter,
  AttachmentPreviewPayload,
  AttachmentSortBy,
  AuditLogEntry,
  Contact,
  ContactSuggestion,
  DiscoveredMailConfig,
  Draft,
  DraftAttachmentView,
  FilterAction,
  FilterCondition,
  FilterMatchMode,
  FilterRule,
  FilterRunReport,
  Folder,
  FolderStats,
  ImapConnectionTestResult,
  ImportStats,
  Label,
  LabelWithCounts,
  MailSortBy,
  MailtoPayload,
  McpPolicy,
  McpSettingsSnapshot,
  MessageHeader,
  MessageListPage,
  OutboxMessage,
  OutboxSendEvent,
  ProviderPreset,
  RenderedMessage,
  ScheduledSendOutput,
  ShellStatus,
  Signature,
  SyncSummary,
  ThreadItem,
  ThreadSummary,
  UpdateCheckResult,
} from "./types";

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
    requires_oauth: false,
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
    requires_oauth: false,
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
    requires_oauth: false,
    auth_hint: "请使用 Google 应用专用密码；Gmail 自动写入已发送，无需客户端重复追加。",
  },
  {
    label: "Outlook / Hotmail",
    domains: ["outlook.com", "hotmail.com", "live.com", "live.cn"],
    imap_host: "outlook.office365.com",
    imap_port: 993,
    imap_tls: "implicit_tls",
    smtp_host: "smtp-mail.outlook.com",
    smtp_port: 587,
    smtp_tls: "start_tls",
    send_imap_id: false,
    auto_append_sent: true,
    requires_oauth: true,
    auth_hint: "当前版本不支持 Microsoft 登录（OAuth2），Outlook.com / Hotmail 通常无法添加。",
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
    approval_timeout_secs: 55,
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
    imap_tls: "implicit_tls",
    smtp_host: "",
    smtp_port: 0,
    smtp_tls: "implicit_tls",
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
const previewOutbox: OutboxMessage[] = [];
const previewOutboxTimers = new Map<string, ReturnType<typeof setTimeout>>();
const previewOutboxListeners = new Set<(evt: OutboxSendEvent) => void>();

function emitPreviewOutboxResult(evt: OutboxSendEvent) {
  for (const fn of previewOutboxListeners) {
    try {
      fn(evt);
    } catch {
      // ignore listener errors in preview mock
    }
  }
}

function deliverPreviewOutbox(outboxId: string): boolean {
  const timer = previewOutboxTimers.get(outboxId);
  if (timer) {
    clearTimeout(timer);
    previewOutboxTimers.delete(outboxId);
  }
  const row = previewOutbox.find((x) => x.id === outboxId);
  if (!row || row.status !== "scheduled") return false;
  row.status = "sending";
  row.updated_at = Math.floor(Date.now() / 1000);
  if (row.draft_id) {
    previewDrafts = previewDrafts.filter((d) => d.id !== row.draft_id);
    delete previewDraftAttachments[row.draft_id];
  }
  const msgId = `msg_${Date.now()}`;
  const relPath = `Mail/${row.account_id}/Sent/2026-12/${msgId}.eml`;
  row.status = "sent_copy_saved";
  row.sent_message_id = msgId;
  row.updated_at = Math.floor(Date.now() / 1000);
  emitPreviewOutboxResult({
    outbox_id: outboxId,
    status: "sent",
    message_id: msgId,
    eml_rel_path: relPath,
    mode: "demo-local",
    warning: null,
    error: null,
  });
  return true;
}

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

const previewDetails: Record<
  string,
  Omit<RenderedMessage, "one_click_unsubscribe_url" | "auth_info" | "warnings"> &
    Partial<Pick<RenderedMessage, "one_click_unsubscribe_url" | "auth_info" | "warnings">>
> = {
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
      sync_state: "full",
      sender_auth: "unverifiable",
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
      { id: "att_1", message_id: "demo_m1", filename: "2026预算清单.csv", content_type: "text/csv", size_bytes: 94, content_id: null, part_index: 0, imap_section: null, is_cached: true, is_inline: false },
      { id: "att_2", message_id: "demo_m1", filename: "增值税发票_2026Q3.pdf", content_type: "application/pdf", size_bytes: 45, content_id: null, part_index: 1, imap_section: null, is_cached: true, is_inline: false },
    ],
    labels: [],
    thread: [],
    reply_to: null,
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
      sync_state: "full",
      sender_auth: "unverifiable",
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
    reply_to: null,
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
      sync_state: "full",
      sender_auth: "unverifiable",
    },
    text_body: "已确认，周五 14:00 同步 Windows 11 ARM64 NSIS 安装包与实测报告。",
    sanitized_html:
      `<div><p>已确认，周五 14:00 同步 Windows 11 ARM64 NSIS 安装包与实测报告。</p>` +
      `<blockquote>在 2026-12-20 09:30，陈工 &lt;chen@163.com&gt; 写道：<br/>本次架构评审确认三项基线：IMAP+SMTP 单轨、开放 .eml 存储、MCP 默认只读。</blockquote></div>`,
    attachments: [],
    labels: [],
    thread: [],
    reply_to: null,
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
      sync_state: "full",
      sender_auth: "unverifiable",
    },
    text_body: "All three Windows ARM64 binaries passed PE 0xAA64 header verification and clippy -D warnings.",
    sanitized_html: null,
    attachments: [],
    labels: [],
    thread: [],
    reply_to: null,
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
      sync_state: "full",
      sender_auth: "unverifiable",
    },
    text_body: "此邮件由 Thunderbird mbox 流式导入至本地归档账户，保留原始 RFC 5322 .eml 文件，可随时导出为标准 mbox 或重建索引。",
    sanitized_html: null,
    attachments: [],
    labels: [],
    thread: [],
    reply_to: null,
  },
  demo_m6: {
    header: {
      id: "demo_m6",
      account_id: "demo_acc_1",
      folder_id: "demo_inbox",
      imap_uid: 105,
      rfc_message_id: "<newsletter@design.example>",
      in_reply_to: null,
      references: [],
      thread_id: "thr_demo_6",
      subject: "Week 51 Engineering Digest · Dark-Safe Rich HTML & CTA",
      from_name: "Design Ops",
      from_addr: "digest@design.example",
      to_addrs: "demo@rustyfox.local",
      cc_addrs: "",
      date_ts: 1797650000,
      snippet: "Highlights: High-contrast dark paper adaptation, button preservation, and collapsible HTML quotes.",
      is_read: true,
      is_starred: false,
      has_attachment: true,
      size_bytes: 9800,
      eml_rel_path: "Mail/demo_acc_1/INBOX/2026-12/1797650000_demo_m6.eml",
      content_sha256: "sha_demo_6",
      sync_state: "full",
      sender_auth: "unverifiable",
    },
    text_body: "Week 51 Engineering Digest: Review Q4 release readiness and open portal https://example.com/portal.",
    sanitized_html:
      `<div style="background-color:#f8fafc;color:#1e293b;padding:18px;border:1px solid #cbd5e1;border-radius:8px;max-width:600px;">` +
      `<h2 style="margin:0 0 8px 0;color:#0f172a;font-size:18px;">Week 51 Engineering Digest</h2>` +
      `<p style="margin:0 0 12px 0;color:#334155;">Light-surface newsletters adapt smoothly in Dark Safe Paper while preserving colored CTA surfaces:</p>` +
      `<p style="margin:14px 0;"><a href="https://example.com/release-checklist" style="display:inline-block;padding:9px 16px;background-color:#2563eb;color:#ffffff;text-decoration:none;border-radius:6px;font-weight:600;">Open Release Checklist</a></p>` +
      `<div class="rf-quote-wrap"><div class="rf-quote-divider">------------------ Original ------------------</div>` +
      `<blockquote class="rf-quote" style="border-left:2px solid #94a3b8;padding-left:10px;color:#475569;">Previous weekly summary archived cleanly.</blockquote></div>` +
      `</div>`,
    attachments: [
      { id: "att_6", message_id: "demo_m6", filename: "architecture-diagram.png", content_type: "image/png", size_bytes: 24576, content_id: null, part_index: 0, imap_section: null, is_cached: true, is_inline: false },
    ],
    labels: [],
    thread: [],
    reply_to: null,
  },
  demo_m7: {
    header: {
      id: "demo_m7",
      account_id: "demo_acc_1",
      folder_id: "demo_inbox",
      imap_uid: 106,
      rfc_message_id: "<plain7@ops.example>",
      in_reply_to: null,
      references: [],
      thread_id: "thr_demo_7",
      subject: "纯文本链接与多级引用展示测试（Plaintext Quotes & CJK URL）",
      from_name: "运维通知",
      from_addr: "ops@ops.example",
      to_addrs: "demo@rustyfox.local",
      cc_addrs: "",
      date_ts: 1797640000,
      snippet: "纯文本正文测试：发布文档见 https://example.com/docs/arm64，详情请查看引用。",
      is_read: true,
      is_starred: false,
      has_attachment: false,
      size_bytes: 1450,
      eml_rel_path: "Mail/demo_acc_1/INBOX/2026-12/1797640000_demo_m7.eml",
      content_sha256: "sha_demo_7",
      sync_state: "full",
      sender_auth: "unverifiable",
    },
    text_body:
      "运维状态正常。\n\n详见发布文档：https://example.com/docs/arm64。\n" +
      "状态看板：https://example.com/status（已验证 PE 0xAA64）。\n\n" +
      "> 上一封说明：\n> > 请确认 ARM64 构建签名与发布说明已就绪。",
    sanitized_html: null,
    attachments: [],
    labels: [],
    thread: [],
    reply_to: null,
  },
  demo_m8: {
    header: {
      id: "demo_m8",
      account_id: "demo_acc_1",
      folder_id: "demo_inbox",
      imap_uid: 107,
      rfc_message_id: "<demo8@partner.cn>",
      in_reply_to: null,
      references: [],
      thread_id: "thr_demo_8",
      subject: "Q4 云资源扩容报价单（仅缓存正文）",
      from_name: "云架构组",
      from_addr: "cloud-ops@partner.cn",
      to_addrs: "demo@rustyfox.local",
      cc_addrs: "",
      date_ts: 1797635000,
      snippet: "正文已按「仅正文」策略缓存至本地；点击或双击附件时将按需拉取。",
      is_read: true,
      is_starred: false,
      has_attachment: true,
      size_bytes: 2680000,
      eml_rel_path: "",
      content_sha256: "",
      sync_state: "body_only",
      sender_auth: "unverifiable",
    },
    text_body: "已整理 Q4 云资源扩容报价汇总。当前仅正文在本地，附件将在点击或双击打开时从服务器按需拉取。",
    sanitized_html:
      "<div><p>已整理 <strong>Q4 云资源扩容报价汇总</strong>。当前处于 <code>body_only</code> 状态，点击下方按钮可补全完整 <code>.eml</code>。</p></div>",
    attachments: [
      { id: "att_8", message_id: "demo_m8", filename: "Q4扩容预算明细_2.5MB.pdf", content_type: "application/pdf", size_bytes: 2580000, content_id: null, part_index: 0, imap_section: "2", is_cached: false, is_inline: false },
    ],
    labels: [],
    thread: [],
    reply_to: null,
  },
  demo_m9: {
    header: {
      id: "demo_m9",
      account_id: "demo_acc_1",
      folder_id: "demo_inbox",
      imap_uid: 108,
      rfc_message_id: "<demo9@partner.cn>",
      in_reply_to: null,
      references: [],
      thread_id: "thr_demo_9",
      subject: "月度安全合规巡检汇总（仅标题）",
      from_name: "安全中心",
      from_addr: "security@partner.cn",
      to_addrs: "demo@rustyfox.local",
      cc_addrs: "",
      date_ts: 1797630000,
      snippet: "仅同步信头与摘要，打开或点击按钮即可从云端下载正文。",
      is_read: true,
      is_starred: false,
      has_attachment: false,
      size_bytes: 48000,
      eml_rel_path: "",
      content_sha256: "",
      sync_state: "headers_only",
      sender_auth: "unverifiable",
    },
    text_body: "",
    sanitized_html: null,
    attachments: [],
    labels: [],
    thread: [],
    reply_to: null,
  },
};

let previewTrustedSenders: string[] = [];
const previewSignatures: Record<string, string> = {};

function makeDefaultPreviewPolicy(accountId: string): AccountSyncPolicy {
  return {
    account_id: accountId,
    auto_sync_enabled: true,
    time_window: "all",
    since_date: null,
    download_scope: "full",
    max_auto_download_mb: 0,
    download_inline_images_kb: 512,
    sync_junk_and_trash: true,
    excluded_folders: [],
    max_messages_per_folder: 500,
    hydrate_on_open: "auto_body",
    retention_policy: "keep_local",
    sync_interval_mins: 30,
  };
}

const previewSyncPolicies: Record<string, AccountSyncPolicy> = {
  demo_acc_1: {
    ...makeDefaultPreviewPolicy("demo_acc_1"),
    time_window: "days30",
    download_scope: "body_only",
    max_auto_download_mb: 10,
  },
};

const previewAudits: AuditLogEntry[] = [
  { id: 2, ts: 1797758900, transport: "stdio", tool_name: "send_email", account_id: "demo_acc_1", args_digest: "to=finance@partner.cn", allowed: false, outcome: "denied", detail: "policy denied: permissions.allow_send = false" },
  { id: 1, ts: 1797758500, transport: "http", tool_name: "search_messages", account_id: "demo_acc_1", args_digest: "query=发票", allowed: true, outcome: "ok", detail: "returned 1 message(s)" },
];

function previewLabelsFor(mid: string): Label[] {
  const ids = previewMessageLabels[mid] ?? [];
  return previewLabels.filter((l) => ids.includes(l.id));
}

function computePreviewMcpMode(): "OFF" | "RO" | "RW" {
  if (!previewPolicy.server.http_enabled) return "OFF";
  const p = previewPolicy.permissions;
  return p.allow_draft ||
    p.allow_attachment_write ||
    p.allow_mark_read_flag ||
    p.allow_move_archive_label ||
    p.allow_delete !== false ||
    p.allow_permanent_delete !== false ||
    p.allow_send !== false
    ? "RW"
    : "RO";
}

export const previewApi = {
  async getShellStatus(): Promise<ShellStatus> {
    return {
      app_name: "RustyFox",
      app_version: "0.1.0",
      arch: "aarch64",
      demo_mode: true,
      data_dir: "%LOCALAPPDATA%\\RustyFox",
      mica_applied: false,
      mica_status: "Macro neutral solid surfaces",
      decorum_status: "Snap Layouts ready",
      mcp_endpoint: previewPolicy.server.http_bind,
      mcp_running: previewPolicy.server.http_enabled,
      mcp_mode: computePreviewMcpMode(),
      policy_path: "%APPDATA%\\RustyFox\\mcp_policy.toml",
    };
  },

  async setWindowTheme(isDark: boolean): Promise<void> {
  },

  async showSnapOverlay(): Promise<void> {
  },

  async listPresets(): Promise<ProviderPreset[]> {
    return PREVIEW_PRESETS;
  },

  async lookupPreset(email: string): Promise<ProviderPreset | null> {
    const domain = email.split("@")[1]?.toLowerCase() ?? "";
    return PREVIEW_PRESETS.find((p) => p.domains.includes(domain)) ?? null;
  },

  async discoverMailConfig(email: string): Promise<DiscoveredMailConfig> {
    const clean = email.trim();
    const domain = (clean.split("@")[1] ?? "").toLowerCase();
    const preset = PREVIEW_PRESETS.find((p) => p.domains.includes(domain));
    if (preset) {
      return {
        email: clean,
        domain,
        source: "preset",
        provider_label: preset.label,
        imap_host: preset.imap_host,
        imap_port: preset.imap_port,
        imap_tls: preset.imap_tls,
        smtp_host: preset.smtp_host,
        smtp_port: preset.smtp_port,
        smtp_tls: preset.smtp_tls,
        send_imap_id: preset.send_imap_id,
        auto_append_sent: preset.auto_append_sent,
        requires_oauth: preset.requires_oauth,
        auth_hint: preset.auth_hint,
      };
    }
    return {
      email: clean,
      domain,
      source: "host_probe",
      provider_label: null,
      imap_host: `imap.${domain}`,
      imap_port: 993,
      imap_tls: "implicit_tls",
      smtp_host: `smtp.${domain}`,
      smtp_port: 465,
      smtp_tls: "implicit_tls",
      send_imap_id: false,
      auto_append_sent: true,
      requires_oauth: false,
      auth_hint: null,
    };
  },

  async listAccounts(): Promise<Account[]> {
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
    smtp_host?: string;
    smtp_port?: number;
    smtp_tls?: string;
    try_smtp_fallback?: boolean;
  }): Promise<ImapConnectionTestResult> {
    const smtpTested = Boolean(input.smtp_host?.trim());
    const resolvedTls = input.smtp_tls === "start_tls" ? "start_tls" : "implicit_tls";
    return {
      ok: true,
      idle_supported: true,
      id_handshake_sent: Boolean(input.send_imap_id),
      folder_count: 5,
      capabilities: ["IMAP4rev1", "IDLE", "ID", "MOVE"],
      sample_folders: ["收件箱", "已发送", "草稿箱", "归档", "已删除"],
      smtp_tested: smtpTested,
      smtp_ok: smtpTested,
      smtp_error: null,
      resolved_smtp_port: smtpTested ? (input.smtp_port ?? 465) : null,
      resolved_smtp_tls: smtpTested ? resolvedTls : null,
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
    sync_policy?: AccountSyncPolicy | null;
  }): Promise<Account> {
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
    if (input.sync_policy) {
      previewSyncPolicies[acct.id] = { ...input.sync_policy, account_id: acct.id };
    } else {
      previewSyncPolicies[acct.id] = makeDefaultPreviewPolicy(acct.id);
    }
    const baseId = acct.id;
    previewFolders.push(
      { id: `${baseId}_inbox`, account_id: acct.id, imap_name: "INBOX", display_name: "收件箱", role: "inbox", uid_validity: 1, last_uid: 0, unread_count: 0 },
      { id: `${baseId}_sent`, account_id: acct.id, imap_name: "Sent", display_name: "已发送", role: "sent", uid_validity: 1, last_uid: 0, unread_count: 0 },
      { id: `${baseId}_drafts`, account_id: acct.id, imap_name: "Drafts", display_name: "草稿箱", role: "drafts", uid_validity: 1, last_uid: 0, unread_count: 0 },
      { id: `${baseId}_archive`, account_id: acct.id, imap_name: "Archive", display_name: "归档", role: "archive", uid_validity: 1, last_uid: 0, unread_count: 0 },
      { id: `${baseId}_trash`, account_id: acct.id, imap_name: "Trash", display_name: "已删除", role: "trash", uid_validity: 1, last_uid: 0, unread_count: 0 },
    );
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
    sync_policy?: AccountSyncPolicy | null;
  }): Promise<Account> {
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
    if (input.sync_policy) {
      previewSyncPolicies[updated.id] = { ...input.sync_policy, account_id: updated.id };
    }
    return updated;
  },

  async getAccountSyncPolicy(accountId: string): Promise<AccountSyncPolicy> {
    return previewSyncPolicies[accountId] ?? makeDefaultPreviewPolicy(accountId);
  },

  async saveAccountSyncPolicy(policy: AccountSyncPolicy): Promise<AccountSyncPolicy> {
    previewSyncPolicies[policy.account_id] = { ...policy };
    return previewSyncPolicies[policy.account_id];
  },

  async hydrateMessageContent(messageId: string, downloadFull: boolean): Promise<RenderedMessage> {
    const item = previewDetails[messageId];
    if (!item) throw new Error(`Message not found: ${messageId}`);
    const nextState = downloadFull ? "full" : item.header.sync_state === "full" ? "full" : "body_only";
    const updated: RenderedMessage = {
      ...item,
      one_click_unsubscribe_url: item.one_click_unsubscribe_url ?? null,
      auth_info: item.auth_info ?? null,
      warnings: item.warnings ?? [],
      header: {
        ...item.header,
        sync_state: nextState,
        eml_rel_path:
          nextState === "full"
            ? item.header.eml_rel_path || `Mail/${item.header.account_id}/INBOX/2026-12/${item.header.id}.eml`
            : item.header.eml_rel_path,
      },
      text_body: item.text_body || `已按需从云端加载正文：${item.header.subject}`,
      sanitized_html:
        item.sanitized_html ?? `<p><strong>${item.header.subject}</strong></p><p>已按需从云端加载正文内容。</p>`,
      attachments:
        nextState === "full"
          ? item.attachments.map((a) => ({ ...a, is_cached: true }))
          : item.attachments,
    };
    previewDetails[messageId] = updated;
    return updated;
  },

  async deleteAccount(accountId: string, deleteLocalEmls = false): Promise<boolean> {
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
    return previewFolders.filter((f) => f.account_id === accountId);
  },

  async createFolder(accountId: string, name: string, parentFolderId?: string | null): Promise<Folder> {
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
    let rows = Object.values(previewDetails).map((d) => d.header);
    if (params.specialView === "unified_inbox") {
      const inboxFolderIds = new Set(
        previewFolders.filter((f) => f.role === "inbox").map((f) => f.id),
      );
      rows = rows.filter((m) => inboxFolderIds.has(m.folder_id));
    } else if (params.specialView?.startsWith("label:")) {
      const targetName = params.specialView.slice(6).toLowerCase();
      rows = rows.filter((m) => previewLabelsFor(m.id).some((l) => l.name.toLowerCase() === targetName));
    } else if (params.specialView === "starred") {
      rows = rows.filter((m) => m.is_starred);
    } else if (params.specialView === "unread") {
      rows = rows.filter((m) => !m.is_read);
    } else if (params.specialView === "has_attachment") {
      rows = rows.filter((m) => m.has_attachment);
    } else if (params.specialView === "today") {
      const todayKey = new Date().toDateString();
      rows = rows.filter((m) => new Date(m.date_ts * 1000).toDateString() === todayKey);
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

  async listThreadHeaders(threadId: string, accountId?: string | null): Promise<MessageHeader[]> {
    return Object.values(previewDetails)
      .map((d) => d.header)
      .filter((h) => h.thread_id === threadId && (!accountId || h.account_id === accountId))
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
    const kind = params.kind ?? "all";
    const sortBy = params.sortBy ?? "date_desc";
    const matchKind = (filename: string, contentType: string): AttachmentKindFilter => {
      const lower = `${filename} ${contentType}`.toLowerCase();
      if (/\.pdf$/i.test(filename) || lower.includes("pdf")) return "pdf";
      if (lower.includes("image/") || /\.(png|jpe?g|gif|webp|bmp)$/i.test(filename)) return "image";
      if (/\.(xlsx?|csv|ods)$/i.test(filename) || lower.includes("spreadsheet") || lower.includes("excel") || lower.includes("text/csv")) return "sheet";
      if (/\.(docx?|txt|md|pptx?|rtf)$/i.test(filename) || lower.includes("wordprocessing")) return "doc";
      if (/\.(zip|rar|7z|tar|gz|tgz)$/i.test(filename) || lower.includes("zip")) return "archive";
      return "other";
    };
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
        if (kind !== "all" && matchKind(x.filename, x.content_type) !== kind) return false;
        const q = (params.query ?? "").trim().toLowerCase();
        if (q && !`${x.filename} ${x.subject} ${x.from_name ?? ""} ${x.from_addr}`.toLowerCase().includes(q)) {
          return false;
        }
        return true;
      })
      .sort((a, b) => {
        switch (sortBy) {
          case "date_asc":
            return a.date_ts - b.date_ts;
          case "size_desc":
            return b.size_bytes - a.size_bytes;
          case "size_asc":
            return a.size_bytes - b.size_bytes;
          case "name_asc":
            return a.filename.localeCompare(b.filename);
          default:
            return b.date_ts - a.date_ts;
        }
      });
    return {
      items: items.slice(offset, offset + limit),
      total: items.length,
      offset,
      has_more: offset + limit < items.length,
    };
  },

  async getMessageDetail(messageId: string): Promise<RenderedMessage | null> {
    const item = previewDetails[messageId];
    if (!item) return null;
    const thread: ThreadItem[] = Object.values(previewDetails)
      .filter((d) => d.header.thread_id === item.header.thread_id)
      .sort((a, b) => a.header.date_ts - b.header.date_ts)
      .map((d) => {
        const isSelected = d.header.id === item.header.id;
        return {
          header: d.header,
          text_body: isSelected ? d.text_body : "",
          sanitized_html: isSelected ? d.sanitized_html : null,
          attachments: isSelected ? d.attachments : [],
          body_loaded: isSelected,
          reply_to: isSelected ? (d.reply_to ?? null) : null,
          warnings: isSelected
            ? (d.warnings ?? [])
            : (d.warnings ?? []).filter((w) => w.kind !== "reply_to_mismatch"),
        };
      });
    return {
      ...item,
      labels: previewLabelsFor(messageId),
      thread,
      one_click_unsubscribe_url: item.one_click_unsubscribe_url ?? null,
      auth_info: item.auth_info ?? null,
      warnings: item.warnings ?? [],
    };
  },

  async getThreadItemBody(messageId: string): Promise<ThreadItem | null> {
    const item = previewDetails[messageId];
    if (!item) return null;
    return {
      header: item.header,
      text_body: item.text_body,
      sanitized_html: item.sanitized_html,
      attachments: item.attachments,
      body_loaded: true,
      reply_to: item.reply_to ?? null,
      warnings: item.warnings ?? [],
    };
  },

  async setMessageFlags(messageIds: string[], isRead?: boolean, isStarred?: boolean): Promise<number> {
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
  ): Promise<{ message_id: string; folder_id: string }[]> {
    const targetFolder =
      targetRole === "archive"
        ? "demo_archive"
        : targetRole === "trash"
          ? "demo_trash"
          : targetRole === "junk"
            ? "demo_junk"
            : "demo_inbox";
    const moved: { message_id: string; folder_id: string }[] = [];
    for (const id of messageIds) {
      if (previewDetails[id]) {
        moved.push({ message_id: id, folder_id: previewDetails[id].header.folder_id });
        previewDetails[id].header.folder_id = targetFolder;
      }
    }
    return moved;
  },

  async moveMessagesToFolder(
    messageIds: string[],
    targetFolderId: string,
  ): Promise<{ message_id: string; folder_id: string }[]> {
    const moved: { message_id: string; folder_id: string }[] = [];
    for (const id of messageIds) {
      if (previewDetails[id]) {
        moved.push({ message_id: id, folder_id: previewDetails[id].header.folder_id });
        previewDetails[id].header.folder_id = targetFolderId;
      }
    }
    return moved;
  },

  async restoreMessagesToFolders(items: { message_id: string; folder_id: string }[]): Promise<number> {
    for (const it of items) {
      if (previewDetails[it.message_id]) previewDetails[it.message_id].header.folder_id = it.folder_id;
    }
    return items.length;
  },

  async deleteMessagesPermanently(messageIds: string[]): Promise<number> {
    for (const id of messageIds) {
      delete previewDetails[id];
    }
    return messageIds.length;
  },

  async bulkActionByQuery(params: {
    query: string;
    accountId?: string | null;
    folderId?: string | null;
    specialView?: string | null;
    action: string;
    labelName?: string | null;
    targetFolderId?: string | null;
  }): Promise<{ affected: number; moved_items: { message_id: string; folder_id: string }[] }> {
    const page = await previewApi.searchMessages({
      query: params.query,
      accountId: params.accountId,
      folderId: params.folderId,
      specialView: params.specialView,
      limit: 5000,
      offset: 0,
    });
    const ids = page.items.map((m) => m.id);
    if (ids.length === 0) return { affected: 0, moved_items: [] };
    switch (params.action) {
      case "mark_read":
        return { affected: await previewApi.setMessageFlags(ids, true, undefined), moved_items: [] };
      case "mark_unread":
        return { affected: await previewApi.setMessageFlags(ids, false, undefined), moved_items: [] };
      case "star":
        return { affected: await previewApi.setMessageFlags(ids, undefined, true), moved_items: [] };
      case "unstar":
        return { affected: await previewApi.setMessageFlags(ids, undefined, false), moved_items: [] };
      case "archive":
      case "junk":
      case "trash":
      case "inbox": {
        const moved_items = await previewApi.moveMessagesToRole(ids, params.action);
        return { affected: moved_items.length, moved_items };
      }
      case "move_to_folder": {
        if (!params.targetFolderId) return { affected: 0, moved_items: [] };
        const targetFolder = previewFolders.find((f) => f.id === params.targetFolderId);
        const sameAccountIds = targetFolder
          ? page.items.filter((m) => m.account_id === targetFolder.account_id).map((m) => m.id)
          : ids;
        const moved_items = await previewApi.moveMessagesToFolder(sameAccountIds, params.targetFolderId);
        return { affected: moved_items.length, moved_items };
      }
      case "add_label":
      case "remove_label":
        return {
          affected: await previewApi.setMessagesLabel(ids, params.labelName ?? "", params.action === "add_label"),
          moved_items: [],
        };
      case "delete_permanent":
        return { affected: await previewApi.deleteMessagesPermanently(ids), moved_items: [] };
      default:
        return { affected: 0, moved_items: [] };
    }
  },

  async listPendingImapOps(_accountId?: string | null) {
    return [];
  },

  async retryPendingImapOps(_opIds?: number[] | null, _accountId?: string | null): Promise<number> {
    return 0;
  },

  async discardPendingImapOps(_opIds: number[]): Promise<number> {
    return 0;
  },

  async checkOutgoingRecipients(
    _accountId: string,
    _toAddrs: string[],
    _ccAddrs: string[],
    _bccAddrs: string[],
    _inReplyTo?: string | null,
  ) {
    return [];
  },

  async getDiagnosticsSummary(): Promise<string> {
    return [
      "RustyFox Diagnostics (preview)",
      "version: 0.2.1",
      "os_arch: windows/aarch64",
      "demo_mode: true",
      `outbox: total=${previewOutbox.length}`,
      "--- recent_logs (sanitized) ---",
      "(preview mode)",
    ].join("\n");
  },

  async listLabels(): Promise<LabelWithCounts[]> {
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
    previewLabels = previewLabels.filter((l) => l.id !== labelId);
    for (const mid of Object.keys(previewMessageLabels)) {
      previewMessageLabels[mid] = previewMessageLabels[mid].filter((id) => id !== labelId);
    }
    return true;
  },

  async getLabelsForMessages(messageIds: string[]): Promise<Record<string, Label[]>> {
    const out: Record<string, Label[]> = {};
    for (const mid of messageIds) {
      const list = previewLabelsFor(mid);
      if (list.length > 0) out[mid] = list;
    }
    return out;
  },

  async setMessagesLabel(messageIds: string[], labelName: string, attach: boolean): Promise<number> {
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
    previewFilters = previewFilters.filter((f) => f.id !== filterId);
    return true;
  },

  async reorderFilters(orderedIds: string[]): Promise<void> {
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
    const msgs = Object.values(previewDetails).filter((d) => d.header.folder_id === folderId);
    const rules = previewFilters
      .filter((r) => r.enabled && (!filterIds || filterIds.includes(r.id)))
      .sort((a, b) => a.priority - b.priority);
    const previews: FilterRunReport["previews"] = [];
    for (const d of msgs) {
      const matchedNames: string[] = [];
      const actionsSummary: string[] = [];
      for (const r of rules) {
        if (r.account_id && r.account_id !== d.header.account_id) continue;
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
          } else if (a.type === "mark_unread") {
            actionsSummary.push("标为未读");
            if (!dryRun) d.header.is_read = false;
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
          } else if (a.type === "move_to_junk") {
            actionsSummary.push("移至垃圾邮件");
            if (!dryRun) d.header.folder_id = "demo_junk";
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
    return accountId ? previewDrafts.filter((d) => d.account_id === accountId) : [...previewDrafts];
  },

  async getDraft(draftId: string): Promise<Draft | null> {
    return previewDrafts.find((d) => d.id === draftId) ?? null;
  },

  async deleteDraft(draftId: string): Promise<boolean> {
    previewDrafts = previewDrafts.filter((d) => d.id !== draftId);
    return true;
  },

  async listDraftAttachments(draftId: string): Promise<DraftAttachmentView[]> {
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

  async scheduleSendEmail(
    input: {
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
    },
    delaySecs: number,
  ): Promise<ScheduledSendOutput> {
    const now = Math.floor(Date.now() / 1000);
    const clamped = Math.max(0, Math.min(3600, Math.floor(delaySecs)));
    const id = `out_${Date.now()}_${Math.random().toString(36).slice(2, 7)}`;
    const row: OutboxMessage = {
      id,
      account_id: input.account_id,
      rfc_message_id: `<${id}@rustyfox.local>`,
      subject: input.subject,
      to_addrs: JSON.stringify(input.to),
      cc_addrs: JSON.stringify(input.cc ?? []),
      bcc_addrs: JSON.stringify(input.bcc ?? []),
      eml_rel_path: `Outbox/${input.account_id}/${id}.eml`,
      content_sha256: "demo",
      status: "scheduled",
      not_before: now + clamped,
      draft_id: input.draft_id ?? null,
      sent_message_id: null,
      sent_folder_imap: "Sent",
      append_claimed_by: null,
      append_claimed_at: null,
      attempts: 0,
      last_error: "",
      created_at: now,
      updated_at: now,
    };
    previewOutbox.unshift(row);
    const timer = setTimeout(() => {
      deliverPreviewOutbox(id);
    }, clamped * 1000);
    previewOutboxTimers.set(id, timer);
    return { outbox_id: id, not_before: row.not_before, mode: "demo-local" };
  },

  async cancelScheduledSend(outboxId: string): Promise<boolean> {
    const row = previewOutbox.find((x) => x.id === outboxId);
    if (!row || row.status !== "scheduled") return false;
    const timer = previewOutboxTimers.get(outboxId);
    if (timer) {
      clearTimeout(timer);
      previewOutboxTimers.delete(outboxId);
    }
    row.status = "cancelled";
    row.updated_at = Math.floor(Date.now() / 1000);
    return true;
  },

  async cancelAllScheduledOutbox(): Promise<number> {
    let cancelled = 0;
    const now = Math.floor(Date.now() / 1000);
    for (const row of previewOutbox) {
      if (row.status === "scheduled") {
        const timer = previewOutboxTimers.get(row.id);
        if (timer) {
          clearTimeout(timer);
          previewOutboxTimers.delete(row.id);
        }
        row.status = "cancelled";
        row.updated_at = now;
        cancelled += 1;
      }
    }
    return cancelled;
  },

  async flushScheduledOutbox(outboxId?: string | null): Promise<number> {
    let flushed = 0;
    const targets = outboxId
      ? previewOutbox.filter((row) => row.id === outboxId)
      : [...previewOutbox];
    for (const row of targets) {
      if (row.status === "scheduled" && deliverPreviewOutbox(row.id)) {
        flushed += 1;
      }
    }
    return flushed;
  },

  async listOutboxMessages(accountId?: string | null): Promise<OutboxMessage[]> {
    return previewOutbox.filter((r) => !accountId || r.account_id === accountId);
  },

  async retryOutboxMessage(
    outboxId: string,
  ): Promise<{ message_id: string; eml_rel_path: string; mode: string; warning?: string | null }> {
    const row = previewOutbox.find((x) => x.id === outboxId);
    if (!row || (row.status !== "failed" && row.status !== "unknown")) {
      throw new Error("Outbox item is not in a retryable state");
    }
    row.status = "sent_copy_saved";
    const msgId = `msg_${Date.now()}`;
    row.sent_message_id = msgId;
    return {
      message_id: msgId,
      eml_rel_path: `Mail/${row.account_id}/Sent/2026-12/${msgId}.eml`,
      mode: "demo-local",
      warning: null,
    };
  },

  async discardOutboxMessage(outboxId: string): Promise<boolean> {
    const idx = previewOutbox.findIndex((x) => x.id === outboxId);
    if (idx < 0) return false;
    const timer = previewOutboxTimers.get(outboxId);
    if (timer) {
      clearTimeout(timer);
      previewOutboxTimers.delete(outboxId);
    }
    previewOutbox.splice(idx, 1);
    return true;
  },

  subscribeOutboxSendResult(handler: (evt: OutboxSendEvent) => void): () => void {
    previewOutboxListeners.add(handler);
    return () => {
      previewOutboxListeners.delete(handler);
    };
  },

  async syncAccount(accountId: string): Promise<SyncSummary> {
    return { account_id: accountId, folders_synced: 1, messages_fetched: 0, filters_matched: 0, newly_fetched_inbox_ids: [] };
  },

  async syncFolder(accountId: string, _folderId: string, includeSubfolders = false): Promise<SyncSummary> {
    return {
      account_id: accountId,
      folders_synced: includeSubfolders ? 2 : 1,
      messages_fetched: 0,
      filters_matched: 0,
      newly_fetched_inbox_ids: [],
    };
  },

  async listAccountStatuses(): Promise<AccountConnectionStatus[]> {
    return [
      {
        account_id: "demo_acc_1",
        state: "connected",
        last_sync_ts: Math.floor(Date.now() / 1000) - 90,
        last_error: null,
      },
    ];
  },

  async getFolderStats(folderId: string): Promise<FolderStats> {
    const f = previewFolders.find((x) => x.id === folderId) ?? previewFolders[0];
    const msgs = Object.values(previewDetails)
      .map((d) => d.header)
      .filter((m) => m.folder_id === f.id);
    const totalBytes = msgs.reduce((sum, m) => sum + m.size_bytes, 0);
    return {
      folder_id: f.id,
      account_id: f.account_id,
      display_name: f.display_name,
      imap_name: f.imap_name,
      message_count: msgs.length,
      unread_count: msgs.filter((m) => !m.is_read).length,
      total_size_bytes: totalBytes,
      disk_size_bytes: totalBytes,
      storage_path: `C:\\Users\\demo\\AppData\\Local\\RustyFox\\Mail\\${f.account_id}\\${f.display_name.replaceAll("/", "\\")}`,
    };
  },

  async openFolderDir(_folderId: string): Promise<void> {
    // no-op in browser preview
  },

  async importMbox(sourcePath: string, archiveName: string, mergeAccountId?: string): Promise<ImportStats> {
    return { account_id: "demo_archive_tb", folders_touched: 3, imported: 128, skipped_expunged: 14, skipped_duplicates: 2, errors: 0 };
  },

  async importEml(sourceDir: string, archiveName: string, mergeAccountId?: string): Promise<ImportStats> {
    return { account_id: "demo_archive_tb", folders_touched: 1, imported: 42, skipped_expunged: 0, skipped_duplicates: 0, errors: 0 };
  },

  async exportMbox(folderId: string, destPath: string): Promise<number> {
    return 12;
  },

  async rebuildIndex(): Promise<ImportStats> {
    return { account_id: "*", folders_touched: 6, imported: 5, skipped_expunged: 0, skipped_duplicates: 0, errors: 0 };
  },

  async extractAttachment(messageId: string, partIndex: number, filename: string): Promise<string> {
    return `%USERPROFILE%\\Downloads\\${filename}`;
  },

  async extractAttachmentToPath(messageId: string, partIndex: number, destPath: string): Promise<string> {
    return destPath;
  },

  async extractAllAttachmentsToDir(messageId: string, destDir: string): Promise<string[]> {
    return [`${destDir}\\demo_attachment.pdf`];
  },

  async readAttachmentPreview(_messageId: string, _partIndex: number): Promise<AttachmentPreviewPayload> {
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

  async listTnefAttachments(_messageId: string, _partIndex: number) {
    return {
      files: [
        {
          index: 0,
          filename: "2026_Budget_Summary.txt",
          content_type: "text/plain",
          size_bytes: 256,
        },
      ],
      unexpandable_items: [],
      partial_warning: false,
    };
  },

  async extractTnefAttachment(_messageId: string, _partIndex: number, tnefIndex: number): Promise<string> {
    return `C:\\Users\\demo\\Downloads\\tnef_file_${tnefIndex}.bin`;
  },

  async extractTnefAttachmentToPath(
    _messageId: string,
    _partIndex: number,
    _tnefIndex: number,
    destPath: string,
  ): Promise<string> {
    return destPath;
  },

  async openTnefAttachmentWithSystemApp(
    messageId: string,
    partIndex: number,
    tnefIndex: number,
  ): Promise<string> {
    return `%LOCALAPPDATA%\\RustyFox\\AttachmentCache\\${messageId}\\p${partIndex}_t${tnefIndex}\\item.txt`;
  },

  async readTnefAttachmentPreview(
    _messageId: string,
    _partIndex: number,
    tnefIndex: number,
  ): Promise<AttachmentPreviewPayload> {
    return {
      filename: `tnef_item_${tnefIndex}.txt`,
      content_type: "text/plain",
      size_bytes: 128,
      kind: "text",
      data_uri: null,
      text_content: "TNEF inner attachment preview content.",
      message: null,
    };
  },

  async exportMessageEml(messageId: string, destPath: string): Promise<string> {
    return destPath;
  },

  async pickSaveAttachmentPath(defaultName: string): Promise<string | null> {
    return `C:\\Users\\demo\\Downloads\\${defaultName}`;
  },

  async pickSaveEmlPath(defaultName: string): Promise<string | null> {
    return `C:\\Users\\demo\\Downloads\\${defaultName}`;
  },

  async pickDirectory(title?: string): Promise<string | null> {
    void title;
    return "C:\\Users\\demo\\Downloads";
  },

  async fetchRemoteImages(urls: string[]): Promise<Record<string, string>> {
    return {};
  },

  async listTrustedRemoteSenders(): Promise<string[]> {
    return [...previewTrustedSenders];
  },

  async trustRemoteSender(senderAddr: string): Promise<string[]> {
    const norm = senderAddr.trim().toLowerCase();
    if (norm && !previewTrustedSenders.includes(norm)) previewTrustedSenders.push(norm);
    return [...previewTrustedSenders];
  },

  async untrustRemoteSender(senderAddr: string): Promise<string[]> {
    const norm = senderAddr.trim().toLowerCase();
    previewTrustedSenders = previewTrustedSenders.filter((s) => s !== norm);
    return [...previewTrustedSenders];
  },

  async listAccountSignatures(): Promise<Record<string, string>> {
    return { ...previewSignatures };
  },

  async setAccountSignature(accountId: string, signatureText: string): Promise<void> {
    previewSignatures[accountId] = signatureText;
  },

  async getMcpSettings(): Promise<McpSettingsSnapshot> {
    const modeBadge = computePreviewMcpMode();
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
    previewPolicy = policy;
    return policy;
  },

  async listMcpAuditLog(limit = 50): Promise<AuditLogEntry[]> {
    void limit;
    return previewAudits;
  },

  async listMcpApprovals() {
    return [];
  },

  async resolveMcpApproval(_requestId: string, _contentHash: string, _approved: boolean): Promise<void> {},

  async openExternalUrl(url: string): Promise<void> {
  },

  async openDataDir(): Promise<void> {
  },

  async getMessageRawSource(messageId: string): Promise<string> {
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
    previewNamedSignatures = previewNamedSignatures.filter((s) => s.id !== signatureId);
    return true;
  },

  async setDefaultSignature(
    accountId: string | null,
    kind: "new" | "reply",
    signatureId: string | null,
  ): Promise<void> {
    const scope = accountId ?? null;
    previewNamedSignatures.forEach((s) => {
      if ((s.account_id ?? null) === scope) {
        if (kind === "new") s.is_default_new = s.id === signatureId;
        else s.is_default_reply = s.id === signatureId;
      }
    });
  },

  async listContacts(query?: string, groupName?: string): Promise<Contact[]> {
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
    previewContacts = previewContacts.filter((c) => c.id !== contactId);
    return true;
  },

  async suggestContacts(query: string, limit = 8): Promise<ContactSuggestion[]> {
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
    return { imported: 2, updated: 0 };
  },

  async exportContactsVcf(destPath: string): Promise<number> {
    return previewContacts.length;
  },

  async pickPath(kind: "mbox-file" | "folder" | "save-mbox" | "vcf-file" | "save-vcf"): Promise<string | null> {
    return null;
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
    const esc = (s: string) =>
      s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");
    const divider = input.chinese_locale
      ? "------------------ 原始邮件 ------------------"
      : "------------------ Original ------------------";
    const lblFrom = input.chinese_locale ? "发件人:" : "From:";
    const lblDate = input.chinese_locale ? "发送时间:" : "Date:";
    const lblTo = input.chinese_locale ? "收件人:" : "To:";
    const lblSubj = input.chinese_locale ? "主题:" : "Subject:";
    const body = input.original_html?.trim()
      ? input.original_html
      : `<p>${esc(input.original_text).replace(/\r\n/g, "\n").replace(/\n/g, "<br/>")}</p>`;
    return `<div class="rf-quote-wrap"><br/><div class="rf-quote-divider">${divider}</div><blockquote class="rf-quote" style="margin:8px 0 0 0;padding-left:10px;border-left:2px solid #d6d3cd;"><div class="rf-quote-meta" style="font-size:12px;color:#57534e;margin-bottom:8px;"><div><b>${lblFrom}</b> ${esc(input.from)}</div><div><b>${lblDate}</b> ${esc(input.date_display)}</div><div><b>${lblTo}</b> ${esc(input.to)}</div><div><b>${lblSubj}</b> ${esc(input.subject)}</div></div>${body}</blockquote></div>`;
  },

  async setAppBehaviorPrefs(closeToTray: boolean, desktopNotifications: boolean): Promise<void> {
  },

  async setAppLanguage(_language: string): Promise<void> {
  },

  async updateTrayUnreadCount(unreadTotal: number): Promise<void> {
  },

  async sendTestNotification(): Promise<void> {
  },

  async quitApp(): Promise<void> {
  },

  async takePendingMailto(): Promise<MailtoPayload | null> {
    return null;
  },

  async checkForUpdate(): Promise<UpdateCheckResult> {
    return {
      current_version: "0.1.1",
      available: false,
      version: null,
      date: null,
      notes: null,
    };
  },

  async installPendingUpdate(): Promise<void> {
  },

  async syncFolderOlder(accountId: string, _folderId: string, _limit?: number | null): Promise<SyncSummary> {
    return { account_id: accountId, folders_synced: 1, messages_fetched: 0, filters_matched: 0, newly_fetched_inbox_ids: [] };
  },

  async openAttachmentWithSystemApp(
    messageId: string,
    _partIndex: number,
    filename: string,
  ): Promise<string> {
    if (/\.(exe|bat|cmd|ps1|vbs|js|msi|lnk)$/i.test(filename)) {
      throw new Error(`出于安全原因，禁止直接系统打开可执行脚本附件：${filename}`);
    }
    return `%LOCALAPPDATA%\\RustyFox\\AttachmentCache\\${messageId}\\${filename}`;
  },

  async getMessageUnsubscribeInfo(messageId: string): Promise<{ url: string; domain: string } | null> {
    const item = previewDetails[messageId];
    if (!item?.one_click_unsubscribe_url) return null;
    try {
      const parsed = new URL(item.one_click_unsubscribe_url);
      if (parsed.protocol !== "https:") return null;
      return { url: item.one_click_unsubscribe_url, domain: parsed.hostname.toLowerCase() };
    } catch {
      return null;
    }
  },

  async unsubscribeOneClick(messageId: string): Promise<{ status: number; domain: string }> {
    const info = await previewApi.getMessageUnsubscribeInfo(messageId);
    if (!info) throw new Error("Message does not contain valid RFC 8058 one-click unsubscribe headers");
    return { status: 200, domain: info.domain };
  },
};

function evalPreviewCond(
  c: FilterCondition,
  d: Pick<RenderedMessage, "header" | "text_body" | "sanitized_html">,
): boolean {
  const val = c.value.trim().toLowerCase();
  if (c.field === "has_attachment") {
    return c.op === "is_false" ? !d.header.has_attachment : d.header.has_attachment;
  }
  if (c.field === "size_kb") {
    const threshold = Number.parseInt(val, 10);
    if (!Number.isFinite(threshold)) return false;
    const kb = Math.round(d.header.size_bytes / 1024);
    if (c.op === "greater_than") return kb > threshold;
    if (c.op === "less_than") return kb < threshold;
    return kb === threshold;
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
