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
  DivergenceMergePreview,
  DivergenceResolutionAction,
  DivergenceResolutionReport,
  Draft,
  DraftAttachmentView,
  FilterAction,
  FilterCondition,
  FilterMatchMode,
  FilterRule,
  FilterRunReport,
  Folder,
  FolderRoleOverride,
  FolderStats,
  FolderSyncDivergence,
  FollowupDueEvent,
  FollowupReminder,
  FollowupReminderView,
  FollowupTargetLocation,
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
  ParsedSearchQueryResult,
  ProviderPreset,
  CalendarInviteCardState,
  RenderedMessage,
  SavedSearch,
  SavedSearchScopeStatus,
  ScheduledSendOutput,
  SearchFilterDraft,
  SearchFilterDraftInput,
  SearchLocalCoverage,
  SearchMatchContext,
  SearchMatchField,
  SearchWarning,
  ShellStatus,
  SanitizedSignatureResult,
  Signature,
  SyncSummary,
  ThreadItem,
  ThreadSummary,
  UpdateCheckResult,
} from "./types";
import { getPreviewQueryParam } from "./utils/mail";

function isPreviewEmptyMode(): boolean {
  return getPreviewQueryParam("empty") === "1";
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
    label: "NetEase 126",
    domains: ["126.com"],
    imap_host: "imap.126.com",
    imap_port: 993,
    imap_tls: "implicit_tls",
    smtp_host: "smtp.126.com",
    smtp_port: 465,
    smtp_tls: "implicit_tls",
    send_imap_id: true,
    auto_append_sent: true,
    requires_oauth: false,
    auth_hint: "126 邮箱需开启 IMAP 服务并使用客户端授权密码。",
  },
  {
    label: "NetEase VIP 163",
    domains: ["vip.163.com"],
    imap_host: "imap.vip.163.com",
    imap_port: 993,
    imap_tls: "implicit_tls",
    smtp_host: "smtp.vip.163.com",
    smtp_port: 465,
    smtp_tls: "implicit_tls",
    send_imap_id: true,
    auto_append_sent: true,
    requires_oauth: false,
    auth_hint: "VIP 163 邮箱需开启 IMAP 服务并使用客户端授权密码。",
  },
  {
    label: "NetEase Yeah",
    domains: ["yeah.net"],
    imap_host: "imap.yeah.net",
    imap_port: 993,
    imap_tls: "implicit_tls",
    smtp_host: "smtp.yeah.net",
    smtp_port: 465,
    smtp_tls: "implicit_tls",
    send_imap_id: true,
    auto_append_sent: true,
    requires_oauth: false,
    auth_hint: "yeah.net 邮箱需开启 IMAP 服务并使用客户端授权密码。",
  },
  {
    label: "China Mobile 139",
    domains: ["139.com"],
    imap_host: "imap.139.com",
    imap_port: 993,
    imap_tls: "implicit_tls",
    smtp_host: "smtp.139.com",
    smtp_port: 465,
    smtp_tls: "implicit_tls",
    send_imap_id: false,
    auto_append_sent: true,
    requires_oauth: false,
    auth_hint: "请在 139 邮箱设置中启用 IMAP 并获取授权码。",
  },
  {
    label: "China Telecom 189",
    domains: ["189.cn"],
    imap_host: "imap.189.cn",
    imap_port: 993,
    imap_tls: "implicit_tls",
    smtp_host: "smtp.189.cn",
    smtp_port: 465,
    smtp_tls: "implicit_tls",
    send_imap_id: false,
    auto_append_sent: true,
    requires_oauth: false,
    auth_hint: "请在 189 邮箱设置中启用 IMAP 客户端授权码。",
  },
  {
    label: "Aliyun Mail",
    domains: ["aliyun.com"],
    imap_host: "imap.aliyun.com",
    imap_port: 993,
    imap_tls: "implicit_tls",
    smtp_host: "smtp.aliyun.com",
    smtp_port: 465,
    smtp_tls: "implicit_tls",
    send_imap_id: false,
    auto_append_sent: true,
    requires_oauth: false,
    auth_hint: "请使用阿里云邮箱密码或三方客户端专用密码。",
  },
  {
    label: "Sina Mail",
    domains: ["sina.com", "sina.cn", "vip.sina.com"],
    imap_host: "imap.sina.com",
    imap_port: 993,
    imap_tls: "implicit_tls",
    smtp_host: "smtp.sina.com",
    smtp_port: 465,
    smtp_tls: "implicit_tls",
    send_imap_id: false,
    auto_append_sent: true,
    requires_oauth: false,
    auth_hint: "请在新浪邮箱设置中开启 IMAP/SMTP 服务并使用授权码。",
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
    label: "iCloud Mail",
    domains: ["icloud.com", "me.com", "mac.com"],
    imap_host: "imap.mail.me.com",
    imap_port: 993,
    imap_tls: "implicit_tls",
    smtp_host: "smtp.mail.me.com",
    smtp_port: 587,
    smtp_tls: "start_tls",
    send_imap_id: false,
    auto_append_sent: true,
    requires_oauth: false,
    auth_hint: "请在 appleid.apple.com 生成 App 专用密码。",
  },
  {
    label: "Yahoo Mail",
    domains: ["yahoo.com", "ymail.com", "rocketmail.com"],
    imap_host: "imap.mail.yahoo.com",
    imap_port: 993,
    imap_tls: "implicit_tls",
    smtp_host: "smtp.mail.yahoo.com",
    smtp_port: 465,
    smtp_tls: "implicit_tls",
    send_imap_id: false,
    auto_append_sent: true,
    requires_oauth: false,
    auth_hint: "请在 Yahoo 账号安全设置中生成 App Password 登录。",
  },
  {
    label: "Fastmail",
    domains: ["fastmail.com", "fastmail.fm"],
    imap_host: "imap.fastmail.com",
    imap_port: 993,
    imap_tls: "implicit_tls",
    smtp_host: "smtp.fastmail.com",
    smtp_port: 465,
    smtp_tls: "implicit_tls",
    send_imap_id: false,
    auto_append_sent: true,
    requires_oauth: false,
    auth_hint: "请在 Fastmail Settings -> Privacy & Security -> App Passwords 生成客户端专用密码。",
  },
  {
    label: "Zoho Mail",
    domains: ["zoho.com", "zohomail.com"],
    imap_host: "imap.zoho.com",
    imap_port: 993,
    imap_tls: "implicit_tls",
    smtp_host: "smtp.zoho.com",
    smtp_port: 465,
    smtp_tls: "implicit_tls",
    send_imap_id: false,
    auto_append_sent: true,
    requires_oauth: false,
    auth_hint: "请在 Zoho Mail 设置中启用 IMAP 访问。",
  },
  {
    label: "Zoho Mail CN",
    domains: ["zoho.com.cn"],
    imap_host: "imap.zoho.com.cn",
    imap_port: 993,
    imap_tls: "implicit_tls",
    smtp_host: "smtp.zoho.com.cn",
    smtp_port: 465,
    smtp_tls: "implicit_tls",
    send_imap_id: false,
    auto_append_sent: true,
    requires_oauth: false,
    auth_hint: "请在 Zoho Mail 中国区设置中启用 IMAP 访问。",
  },
  {
    label: "Sohu Mail",
    domains: ["sohu.com"],
    imap_host: "imap.sohu.com",
    imap_port: 993,
    imap_tls: "implicit_tls",
    smtp_host: "smtp.sohu.com",
    smtp_port: 465,
    smtp_tls: "implicit_tls",
    send_imap_id: false,
    auto_append_sent: true,
    requires_oauth: false,
    auth_hint: "请在搜狐邮箱设置中开启 IMAP/SMTP 服务并使用授权码或客户端密码。",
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
    hide_auth_messages: true,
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
    display_name: "Sam",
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
    id: "demo_acc_gmail",
    kind: "imap",
    email: "alex@gmail.com",
    display_name: "Alex (Work)",
    imap_host: "imap.gmail.com",
    imap_port: 993,
    imap_tls: "implicit_tls",
    smtp_host: "smtp.gmail.com",
    smtp_port: 465,
    smtp_tls: "implicit_tls",
    username: "alex@gmail.com",
    send_imap_id: false,
    auto_append_sent: false,
  },
  {
    id: "demo_acc_163",
    kind: "imap",
    email: "lin@163.com",
    display_name: "Lin",
    imap_host: "imap.163.com",
    imap_port: 993,
    imap_tls: "implicit_tls",
    smtp_host: "smtp.163.com",
    smtp_port: 465,
    smtp_tls: "implicit_tls",
    username: "lin@163.com",
    send_imap_id: true,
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
  { id: "demo_gmail_inbox", account_id: "demo_acc_gmail", imap_name: "INBOX", display_name: "收件箱", role: "inbox", uid_validity: 101, last_uid: 12, unread_count: 1 },
  { id: "demo_163_inbox", account_id: "demo_acc_163", imap_name: "INBOX", display_name: "收件箱", role: "inbox", uid_validity: 102, last_uid: 8, unread_count: 0 },
  { id: "arch_2025", account_id: "demo_archive_tb", imap_name: "2025/项目合同", display_name: "2025/项目合同", role: "custom", uid_validity: null, last_uid: 0, unread_count: 0 },
];

let previewLabels: Label[] = [
  { id: "lbl_finance", name: "财务发票", color: "#d97706" },
  { id: "lbl_arch", name: "项目评审", color: "#2563eb" },
  { id: "lbl_contract", name: "法务合同", color: "#16a34a" },
];

const previewMessageLabels: Record<string, string[]> = {
  demo_m1: ["lbl_finance"],
  demo_m2: ["lbl_arch"],
  demo_m3: ["lbl_arch"],
  demo_m3b: ["lbl_arch"],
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

let previewSavedSearches: SavedSearch[] = [
  {
    id: "saved_demo_pdf",
    name: "近7天PDF发票",
    query: "filetype:pdf after:7d 发票",
    account_id: "demo_acc_1",
    folder_id: "demo_inbox",
    account_label: "Sam",
    folder_label: "收件箱",
    scope_status: "valid",
    sort_order: 0,
    created_at: 1797750000,
    updated_at: 1797750000,
  },
  {
    id: "saved_demo_cc",
    name: "抄送Carol未读",
    query: "cc:carol is:unread",
    account_id: null,
    folder_id: null,
    account_label: "",
    folder_label: "",
    scope_status: "valid",
    sort_order: 1,
    created_at: 1797740000,
    updated_at: 1797740000,
  },
  {
    id: "saved_demo_broken",
    name: "2024旧项目图纸",
    query: "DOC-204 filetype:pdf",
    account_id: "demo_acc_1",
    folder_id: "deleted_folder_2024",
    account_label: "Sam",
    folder_label: "2024 项目归档",
    scope_status: "missing_folder",
    sort_order: 2,
    created_at: 1797700000,
    updated_at: 1797700000,
  },
];

function computePreviewScopeStatus(s: SavedSearch): SavedSearch {
  if (!s.account_id && !s.folder_id) {
    return { ...s, scope_status: "valid" };
  }
  const acct = s.account_id ? previewAccounts.find((a) => a.id === s.account_id) : null;
  if (s.account_id && !acct) {
    return { ...s, scope_status: "missing_account" };
  }
  if (s.folder_id) {
    const fld = previewFolders.find((f) => f.id === s.folder_id) ?? null;
    if (!fld) {
      return {
        ...s,
        account_label: acct?.display_name ?? s.account_label,
        scope_status: "missing_folder",
      };
    }
    return {
      ...s,
      account_label: acct?.display_name ?? s.account_label,
      folder_label: fld.display_name,
      scope_status: "valid",
    };
  }
  return {
    ...s,
    account_label: acct?.display_name ?? s.account_label,
    scope_status: "valid",
  };
}

function normalizePreviewSearchText(raw: string): string {
  return Array.from(raw)
    .map((ch) => {
      const code = ch.charCodeAt(0);
      if (code === 0x3000) return " ";
      if (code >= 0xff01 && code <= 0xff5e) {
        const mapped = String.fromCharCode(code - 0xfee0);
        return mapped === ":" ? ":" : mapped;
      }
      return ch;
    })
    .join("");
}

const PREVIEW_KNOWN_OPS = new Set([
  "from",
  "to",
  "cc",
  "subject",
  "after",
  "before",
  "folder",
  "label",
  "is",
  "has",
  "filename",
  "filetype",
  "larger",
  "smaller",
]);

function previewParseDateValid(val: string): boolean {
  const mRel = val.match(/^(\d+)([dwmy])$/i);
  if (mRel) {
    const n = Number(mRel[1]);
    return Number.isFinite(n) && n > 0;
  }
  const mAbs = val.match(/^(\d{4})[-/](\d{1,2})[-/](\d{1,2})$/);
  if (!mAbs) return false;
  const y = Number(mAbs[1]);
  const mo = Number(mAbs[2]);
  const d = Number(mAbs[3]);
  if (mo < 1 || mo > 12 || d < 1 || d > 31) return false;
  const dt = new Date(Date.UTC(y, mo - 1, d));
  return dt.getUTCFullYear() === y && dt.getUTCMonth() === mo - 1 && dt.getUTCDate() === d;
}

function previewParseSizeBytes(val: string): number | null {
  const m = val.match(/^(\d+(?:\.\d+)?)([kmg]?b?)?$/i);
  if (!m) return null;
  const n = Number(m[1]);
  if (!Number.isFinite(n) || n <= 0) return null;
  const u = (m[2] ?? "").toLowerCase();
  if (!u || u === "b") return Math.round(n);
  if (u === "k" || u === "kb") return Math.round(n * 1024);
  if (u === "m" || u === "mb") return Math.round(n * 1024 * 1024);
  if (u === "g" || u === "gb") return Math.round(n * 1024 * 1024 * 1024);
  return null;
}

function previewParseQueryImpl(query: string): ParsedSearchQueryResult {
  const draft: SearchFilterDraft = {
    from: [],
    exclude_from: [],
    to: [],
    cc: [],
    subject: [],
    keywords: [],
    exclude_terms: [],
    after: null,
    before: null,
    folder: null,
    label: null,
    is_unread: null,
    is_starred: null,
    has_attachment: null,
    filenames: [],
    filetypes: [],
    larger: null,
    smaller: null,
  };
  const warnings: SearchWarning[] = [];
  let hasBlocking = false;
  const normalized = normalizePreviewSearchText(query).trim();
  if (!normalized) {
    return { draft, warnings, has_blocking_error: false };
  }

  const tokens: string[] = [];
  let cur = "";
  let inQuote = false;
  for (let i = 0; i < normalized.length; i += 1) {
    const ch = normalized[i];
    if (ch === '"') {
      inQuote = !inQuote;
      cur += ch;
    } else if (/\s/.test(ch) && !inQuote) {
      if (cur) {
        tokens.push(cur);
        cur = "";
      }
    } else {
      cur += ch;
    }
  }
  if (cur) tokens.push(cur);

  const stripQuotes = (s: string) =>
    s.length >= 2 && s.startsWith('"') && s.endsWith('"') ? s.slice(1, -1) : s;

  for (const rawTok of tokens) {
    const neg = rawTok.startsWith("-") && rawTok.length > 1;
    const body = neg ? rawTok.slice(1) : rawTok;
    const colonIdx = body.indexOf(":");
    if (colonIdx > 0) {
      const key = body.slice(0, colonIdx).toLowerCase();
      const valRaw = body.slice(colonIdx + 1);
      const val = stripQuotes(valRaw);
      const looksLikeUrlOrTime =
        key === "http" || key === "https" || key === "mailto" || key === "re" || key === "fw" || key === "fwd" || /^\d+$/.test(key);
      if (PREVIEW_KNOWN_OPS.has(key)) {
        if (!val) {
          warnings.push({ kind: "invalid_value", raw: rawTok, operator: key, value: null });
          hasBlocking = true;
          continue;
        }
        switch (key) {
          case "from":
            if (neg) draft.exclude_from.push(val);
            else draft.from.push(val);
            break;
          case "to":
            draft.to.push(val);
            break;
          case "cc":
            draft.cc.push(val);
            break;
          case "subject":
            draft.subject.push(val);
            break;
          case "after":
            if (neg) {
              warnings.push({ kind: "unsupported_negation", raw: rawTok, operator: "after", value: val });
              hasBlocking = true;
            } else if (previewParseDateValid(val)) {
              draft.after = val;
            } else {
              warnings.push({ kind: "invalid_value", raw: rawTok, operator: "after", value: val });
              hasBlocking = true;
            }
            break;
          case "before":
            if (neg) {
              warnings.push({ kind: "unsupported_negation", raw: rawTok, operator: "before", value: val });
              hasBlocking = true;
            } else if (previewParseDateValid(val)) {
              draft.before = val;
            } else {
              warnings.push({ kind: "invalid_value", raw: rawTok, operator: "before", value: val });
              hasBlocking = true;
            }
            break;
          case "folder":
            draft.folder = val;
            break;
          case "label":
            draft.label = val;
            break;
          case "is":
            if (val.toLowerCase() === "unread") draft.is_unread = !neg;
            else if (val.toLowerCase() === "read") draft.is_unread = neg;
            else if (val.toLowerCase() === "starred") draft.is_starred = !neg;
            else {
              warnings.push({ kind: "invalid_value", raw: rawTok, operator: "is", value: val });
              hasBlocking = true;
            }
            break;
          case "has":
            if (val.toLowerCase() === "attachment") draft.has_attachment = !neg;
            else {
              warnings.push({ kind: "invalid_value", raw: rawTok, operator: "has", value: val });
              hasBlocking = true;
            }
            break;
          case "filename":
            draft.filenames.push(val);
            break;
          case "filetype":
            draft.filetypes.push(val.toLowerCase());
            break;
          case "larger":
            if (previewParseSizeBytes(val) !== null) draft.larger = val.toUpperCase();
            else {
              warnings.push({ kind: "invalid_value", raw: rawTok, operator: "larger", value: val });
              hasBlocking = true;
            }
            break;
          case "smaller":
            if (previewParseSizeBytes(val) !== null) draft.smaller = val.toUpperCase();
            else {
              warnings.push({ kind: "invalid_value", raw: rawTok, operator: "smaller", value: val });
              hasBlocking = true;
            }
            break;
        }
        continue;
      } else if (!looksLikeUrlOrTime && /^[a-z][a-z0-9_-]{1,19}$/i.test(key) && valRaw.length > 0) {
        warnings.push({ kind: "unsupported_operator", raw: rawTok, operator: key, value: val || null });
        continue;
      }
    }
    const clean = stripQuotes(body);
    if (clean) {
      if (neg) draft.exclude_terms.push(clean);
      else draft.keywords.push(clean);
    }
  }
  return { draft, warnings, has_blocking_error: hasBlocking };
}

function previewQuoteVal(v: string): string {
  const t = v.trim();
  if (/[\s":]/.test(t)) return `"${t.replace(/"/g, '\\"')}"`;
  return t;
}

function previewFormatQueryImpl(draft: SearchFilterDraftInput): string {
  const parts: string[] = [];
  for (const v of draft.from ?? []) parts.push(`from:${previewQuoteVal(v)}`);
  for (const v of draft.exclude_from ?? []) parts.push(`-from:${previewQuoteVal(v)}`);
  for (const v of draft.to ?? []) parts.push(`to:${previewQuoteVal(v)}`);
  for (const v of draft.cc ?? []) parts.push(`cc:${previewQuoteVal(v)}`);
  for (const v of draft.subject ?? []) parts.push(`subject:${previewQuoteVal(v)}`);
  if (draft.after) parts.push(`after:${previewQuoteVal(draft.after)}`);
  if (draft.before) parts.push(`before:${previewQuoteVal(draft.before)}`);
  if (draft.folder) parts.push(`folder:${previewQuoteVal(draft.folder)}`);
  if (draft.label) parts.push(`label:${previewQuoteVal(draft.label)}`);
  if (draft.is_unread === true) parts.push("is:unread");
  else if (draft.is_unread === false) parts.push("is:read");
  if (draft.is_starred === true) parts.push("is:starred");
  if (draft.has_attachment === true) parts.push("has:attachment");
  for (const v of draft.filenames ?? []) parts.push(`filename:${previewQuoteVal(v)}`);
  for (const v of draft.filetypes ?? []) parts.push(`filetype:${previewQuoteVal(v)}`);
  if (draft.larger) parts.push(`larger:${previewQuoteVal(draft.larger)}`);
  if (draft.smaller) parts.push(`smaller:${previewQuoteVal(draft.smaller)}`);
  for (const v of draft.keywords ?? []) parts.push(previewQuoteVal(v));
  for (const v of draft.exclude_terms ?? []) parts.push(`-${previewQuoteVal(v)}`);
  return parts.join(" ");
}

function previewCodeVariants(term: string): string[] {
  const m = term.match(/^([A-Za-z]{1,6})[-\s]?(\d{1,6})$/);
  if (!m) return [term.toLowerCase()];
  const prefix = m[1].toLowerCase();
  const num = m[2];
  return [`${prefix}${num}`, `${prefix}-${num}`, `${prefix} ${num}`];
}

function previewTextContainsTerm(haystack: string, term: string): boolean {
  const lower = haystack.toLowerCase();
  const m = term.match(/^([A-Za-z]{1,6})[-\s]?(\d{1,6})$/);
  if (m) {
    const prefix = m[1].toLowerCase();
    const num = m[2];
    const re = new RegExp(`(?<![a-z0-9])${prefix}[-\\s]?${num}(?![a-z0-9])`, "i");
    return re.test(lower);
  }
  return lower.includes(term.toLowerCase());
}

function buildPreviewExcerpt(text: string, term: string): string {
  const clean = text.replace(/\s+/g, " ").trim();
  const variants = previewCodeVariants(term);
  const lower = clean.toLowerCase();
  let idx = -1;
  for (const v of variants) {
    const i = lower.indexOf(v);
    if (i >= 0 && (idx === -1 || i < idx)) idx = i;
  }
  if (idx < 0) return clean.slice(0, 110);
  const start = Math.max(0, idx - 8);
  const end = Math.min(clean.length, idx + 84);
  return `${start > 0 ? "…" : ""}${clean.slice(start, end)}${end < clean.length ? "…" : ""}`;
}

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
    followup_delay_secs: null,
    followup_remind_at: null,
  },
];

const previewDraftAttachments: Record<string, DraftAttachmentView[]> = {};
const previewNowSec = Math.floor(Date.now() / 1000);
const previewOutboxPromptParam =
  typeof window !== "undefined" ? new URLSearchParams(window.location.search).get("outboxPrompt") : null;
const previewOutbox: OutboxMessage[] = [
  ...(previewOutboxPromptParam === "1" || previewOutboxPromptParam === "missed"
    ? [
        {
          id: "out_paused_1",
          account_id: "demo_acc_1",
          rfc_message_id: "<paused-1@demo.local>",
          subject:
            previewOutboxPromptParam === "missed"
              ? "Q1 供应商报价单与交期确认"
              : "Q4 采购合同复核意见（请确认）",
          to_addrs: '["finance@partner.example","legal@partner.example"]',
          cc_addrs: "[]",
          bcc_addrs: "[]",
          eml_rel_path: "Outbox/demo_acc_1/out_paused_1.eml",
          content_sha256: "demo_sha_paused_1",
          status: "interrupted_scheduled" as const,
          schedule_kind:
            previewOutboxPromptParam === "missed"
              ? ("user_scheduled" as const)
              : ("undo" as const),
          interrupted_reason:
            previewOutboxPromptParam === "missed" ? "missed_schedule" : "app_restarted",
          not_before: previewNowSec - 2400,
          draft_id: null,
          sent_message_id: null,
          sent_folder_imap: "Sent",
          append_claimed_by: null,
          append_claimed_at: null,
          followup_delay_secs: 3 * 86400,
          followup_remind_at: null,
          attempts: 0,
          last_error: "",
          created_at: previewNowSec - 7200,
          updated_at: previewNowSec - 600,
        },
        {
          id: "out_paused_2",
          account_id: "demo_acc_163",
          rfc_message_id: "<paused-2@demo.local>",
          subject: "Re: 项目里程碑排期更新",
          to_addrs: '["pm@vendor.example"]',
          cc_addrs: "[]",
          bcc_addrs: "[]",
          eml_rel_path: "Outbox/demo_acc_163/out_paused_2.eml",
          content_sha256: "demo_sha_paused_2",
          status: "interrupted_scheduled" as const,
          schedule_kind:
            previewOutboxPromptParam === "missed"
              ? ("user_scheduled" as const)
              : ("undo" as const),
          interrupted_reason:
            previewOutboxPromptParam === "missed" ? "missed_schedule" : "app_restarted",
          not_before: previewNowSec - 1500,
          draft_id: null,
          sent_message_id: null,
          sent_folder_imap: "Sent",
          append_claimed_by: null,
          append_claimed_at: null,
          followup_delay_secs: null,
          followup_remind_at: null,
          attempts: 0,
          last_error: "",
          created_at: previewNowSec - 5400,
          updated_at: previewNowSec - 300,
        },
      ]
    : []),
  ...(typeof window !== "undefined" &&
  (new URLSearchParams(window.location.search).get("queue") === "scheduled" ||
    new URLSearchParams(window.location.search).get("quitPrompt") === "scheduled")
    ? [
        {
          id: "out_user_sched_1",
          account_id: "demo_acc_1",
          rfc_message_id: "<sched-1@example.com>",
          subject: "2027 Q1 架构评审议程与准备材料",
          to_addrs: '["team-lead@example.com","arch@example.com"]',
          cc_addrs: "[]",
          bcc_addrs: "[]",
          eml_rel_path: "Outbox/demo_acc_1/out_user_sched_1.eml",
          content_sha256: "demo_sha_sched_1",
          status: "scheduled" as const,
          schedule_kind: "user_scheduled" as const,
          interrupted_reason: "",
          not_before: previewNowSec + 5 * 3600,
          draft_id: null,
          sent_message_id: null,
          sent_folder_imap: "Sent",
          append_claimed_by: null,
          append_claimed_at: null,
          followup_delay_secs: 3 * 86400,
          followup_remind_at: null,
          attempts: 0,
          last_error: "",
          created_at: previewNowSec - 600,
          updated_at: previewNowSec - 600,
        },
        {
          id: "out_user_sched_2",
          account_id: "demo_acc_163",
          rfc_message_id: "<sched-2@example.com>",
          subject: "下周二技术对接会议确认函",
          to_addrs: '["partner@example.org"]',
          cc_addrs: "[]",
          bcc_addrs: "[]",
          eml_rel_path: "Outbox/demo_acc_163/out_user_sched_2.eml",
          content_sha256: "demo_sha_sched_2",
          status: "scheduled" as const,
          schedule_kind: "user_scheduled" as const,
          interrupted_reason: "",
          not_before: previewNowSec + 26 * 3600,
          draft_id: null,
          sent_message_id: null,
          sent_folder_imap: "Sent",
          append_claimed_by: null,
          append_claimed_at: null,
          followup_delay_secs: 7 * 86400,
          followup_remind_at: null,
          attempts: 0,
          last_error: "",
          created_at: previewNowSec - 300,
          updated_at: previewNowSec - 300,
        },
      ]
    : []),
];
const previewFollowups: FollowupReminderView[] =
  typeof window !== "undefined" &&
  (new URLSearchParams(window.location.search).get("queue") === "followups" ||
    new URLSearchParams(window.location.search).get("sentFollowup") === "1")
    ? [
        {
          id: "flw_due_1",
          account_id: "demo_acc_1",
          rfc_message_id: "<sent-followup-1@example.com>",
          message_id: "demo_m_sent_1",
          subject: "关于 2027 年度框架协议条款修订确认",
          to_addrs: "legal@example.org, procurement@example.org",
          sent_at: previewNowSec - 4 * 86400,
          remind_at:
            new URLSearchParams(window.location.search).get("sentFollowup") === "1"
              ? previewNowSec + 2 * 86400
              : previewNowSec - 1800,
          status:
            new URLSearchParams(window.location.search).get("sentFollowup") === "1"
              ? "pending"
              : "due",
          notified_at:
            new URLSearchParams(window.location.search).get("sentFollowup") === "1"
              ? null
              : previewNowSec - 1800,
          replied_msg_id: null,
          replied_at: null,
          sync_stale: false,
          sync_state: "connected",
        },
        {
          id: "flw_due_2",
          account_id: "demo_acc_163",
          rfc_message_id: "<sent-followup-2@example.com>",
          message_id: "m_2",
          subject: "测试环境联调排期反馈请确认",
          to_addrs: "qa-lead@example.net",
          sent_at: previewNowSec - 5 * 86400,
          remind_at: previewNowSec - 900,
          status: "due",
          notified_at: previewNowSec - 900,
          replied_msg_id: null,
          replied_at: null,
          sync_stale: true,
          sync_state: "offline",
        },
        {
          id: "flw_pending_1",
          account_id: "demo_acc_1",
          rfc_message_id: "<sent-followup-3@example.com>",
          message_id: "m_3",
          subject: "新版接口文档 v2.4 审阅邀请",
          to_addrs: "api-team@example.com",
          sent_at: previewNowSec - 86400,
          remind_at: previewNowSec + 2 * 86400,
          status: "pending",
          notified_at: null,
          replied_msg_id: null,
          replied_at: null,
          sync_stale: false,
          sync_state: "connected",
        },
      ]
    : [];
const previewFollowupListeners = new Set<() => void>();
const previewFollowupDueListeners = new Set<(evt: FollowupDueEvent) => void>();
function emitPreviewFollowupUpdated() {
  for (const fn of previewFollowupListeners) {
    try {
      fn();
    } catch {
      // ignore
    }
  }
}
const previewOutboxTimers = new Map<string, ReturnType<typeof setTimeout>>();
const previewOutboxListeners = new Set<(evt: OutboxSendEvent) => void>();
const previewRoleOverridesByAccount = new Map<string, FolderRoleOverride[]>();
const previewResolvedDivergences = new Set<string>();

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
    schedule_kind: row.schedule_kind,
    status: "sent",
    message_id: msgId,
    eml_rel_path: relPath,
    mode: "demo-local",
    warning: null,
    error: null,
  });
  return true;
}

const PREVIEW_NORTHSTAR_LOGO_PNG =
  "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAHgAAAAoCAYAAAA16j4lAAAA40lEQVR42u3b3QnCMBSA0T67gBO4hHM4giO4heu4X0REKCK1f9F703Phey89LQk07UopndrNTQAswIoPvD+cSo1ux93ogCQEnoIMJCnwWGQgiYHHIANJDvwNGUgDwEPIQAIDP2Yp8tCF/vIBzN7qwP1Zggw4IPCnmYsMuEHgPjLgRoFfyIAbBn6/MAXZRQMGDDgD8BoDOCjwmjMXeMpnx2z9FbjGAA4E7A3eAHCENRiwXbQAAwYMGDDgCsDny7XoGWDAMU50AE4CPOdMljW44VOVgAELsAALMGDA/vAXYAFWDeA79G8kAxU3nIgAAAAASUVORK5CYII=";

const PREVIEW_BUSINESS_SIG_HTML = `<table cellpadding="0" cellspacing="0" border="0" width="520" bgcolor="#ffffff" style="border-collapse: collapse; font-family: 'Segoe UI', Arial, 'Microsoft YaHei', sans-serif; color: #1f2937;"><tbody><tr><td width="136" valign="top" align="left" style="padding: 4px 14px 4px 0; border-right: 2px solid #b43a0a;"><img src="${PREVIEW_NORTHSTAR_LOGO_PNG}" width="120" height="40" alt="Northstar Process Ltd." style="display: block; border: 0;"></td><td valign="top" style="padding-left: 14px;"><table cellpadding="0" cellspacing="0" border="0" width="100%"><tbody><tr><td style="font-size: 15px; font-weight: bold; color: #172554; padding-bottom: 2px;">Lin Chen · 林晨</td></tr><tr><td style="font-size: 12px; color: #475569; padding-bottom: 6px;">Principal Systems Engineer · Northstar Process Ltd.</td></tr><tr><td style="font-size: 12px; color: #334155;">Tel: +1 555-0142 &nbsp;|&nbsp; <a href="https://northstar.example.com" rel="noopener noreferrer" style="color: #0b63a8; text-decoration: none;">northstar.example.com</a></td></tr></tbody></table></td></tr></tbody></table>`;

const PREVIEW_MISSING_IMG_SIG_HTML = `<table cellpadding="0" cellspacing="0" border="0" width="480" style="border-collapse: collapse; font-family: Arial, sans-serif;"><tbody><tr><td width="132" valign="top" style="padding-right: 12px;"><img data-rf-missing-img="1" data-rf-missing-reason="remote" width="120" height="40" alt="Northstar Logo (点击补图)" style="display: block; border: 0;"></td><td valign="top" style="padding-left: 12px; border-left: 2px solid #b43a0a;"><div style="font-size: 14px; font-weight: bold; color: #172554;">Alex Rivera</div><div style="font-size: 12px; color: #475569;">Operations Lead · Beacon Energy</div><div style="font-size: 12px; color: #0b63a8;"><a href="https://beacon.example.com" rel="noopener noreferrer" style="color: #0b63a8;">beacon.example.com</a></div></td></tr></tbody></table>`;

let previewNamedSignatures: Signature[] = [
  {
    id: "sig_demo_formal",
    name: "正式商务（含 Logo 表格）",
    account_id: "demo_acc_1",
    html_body: PREVIEW_BUSINESS_SIG_HTML,
    text_body:
      "Lin Chen · 林晨\nPrincipal Systems Engineer · Northstar Process Ltd.\nTel: +1 555-0142 | northstar.example.com",
    is_default_new: true,
    is_default_reply: false,
    include_separator: false,
    updated_at: 1797759000,
  },
  {
    id: "sig_demo_missing",
    name: "待补图商务签名",
    account_id: "demo_acc_1",
    html_body: PREVIEW_MISSING_IMG_SIG_HTML,
    text_body: "Alex Rivera\nOperations Lead · Beacon Energy\nbeacon.example.com",
    is_default_new: false,
    is_default_reply: false,
    include_separator: false,
    updated_at: 1797758900,
  },
  {
    id: "sig_demo_short",
    name: "回复简洁",
    account_id: null,
    html_body: "<p>祝好，<br/>Lin Chen</p>",
    text_body: "祝好，\nLin Chen",
    is_default_new: false,
    is_default_reply: true,
    include_separator: true,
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

function previewDayTs(daysAgo: number, hour: number, minute: number): number {
  const now = new Date();
  const d = new Date(now.getFullYear(), now.getMonth(), now.getDate() - daysAgo, hour, minute, 0);
  return Math.floor(d.getTime() / 1000);
}

const TS_TODAY_1420 = previewDayTs(0, 14, 20);
const TS_TODAY_1105 = previewDayTs(0, 11, 5);
const TS_YEST_1840 = previewDayTs(1, 18, 40);
const TS_YEST_1510 = previewDayTs(1, 15, 10);
const TS_YEST_0930 = previewDayTs(1, 9, 30);
const TS_3D_1615 = previewDayTs(3, 16, 15);
const TS_5D_1030 = previewDayTs(5, 10, 30);
const TS_11D_1400 = previewDayTs(11, 14, 0);
const TS_16D_0945 = previewDayTs(16, 9, 45);
const TS_LAST_YEAR = Math.floor(new Date(new Date().getFullYear() - 1, 5, 15, 10, 20, 0).getTime() / 1000);

const previewDetails: Record<
  string,
  Omit<RenderedMessage, "one_click_unsubscribe_url" | "auth_info" | "warnings" | "calendar_invite"> &
    Partial<Pick<RenderedMessage, "one_click_unsubscribe_url" | "auth_info" | "warnings" | "calendar_invite">>
> = {
  demo_m1: {
    header: {
      id: "demo_m1",
      account_id: "demo_acc_1",
      folder_id: "demo_inbox",
      imap_uid: 101,
      rfc_message_id: "<inv2026q3@huadong-partner.cn>",
      in_reply_to: null,
      references: [],
      thread_id: "thr_demo_1",
      subject: "2026年Q3增值税专用发票确认与付款排期",
      from_name: "周明 · 财务部",
      from_addr: "finance@partner.cn",
      to_addrs: "demo@rustyfox.local",
      cc_addrs: "ops@partner.cn, carol.wang@partner.cn",
      date_ts: TS_TODAY_1420,
      snippet: "请核对附件中的 Q3 费用明细表与专票开票信息，如无误本周五安排入账。",
      is_read: false,
      is_starred: true,
      has_attachment: true,
      size_bytes: 184320,
      eml_rel_path: "Mail/demo_acc_1/INBOX/2026-12/1797758000_demo_m1.eml",
      content_sha256: "sha_demo_1",
      sync_state: "full",
      sender_auth: "pass",
    },
    text_body: "你好，请核对 2026 年 Q3 增值税专用发票与预算明细表（对应华东区第三季度结算），确认无误后请在本周五 17:00 前回复。",
    sanitized_html:
      `<div><p>你好，</p><p>请核对附件中的 <strong>2026年Q3增值税专用发票</strong> 与 <strong>Q3费用明细表.csv</strong>（对应 <strong>华东区第三季度</strong> 结算）。如有税号或分项金额需要调整，请直接回复此邮件，或联系 <a href="mailto:finance@partner.cn">finance@partner.cn</a>。</p>` +
      `<table cellpadding="8" cellspacing="0" border="1" style="border-collapse:collapse;border-color:#d4d1c9;font-size:13px;margin:14px 0;width:100%;max-width:560px;">` +
      `<tr bgcolor="#f3f2ef"><th align="left">费用明细</th><th align="right">不含税金额</th><th align="right">税额 (6%)</th></tr>` +
      `<tr><td>华东区工程设计咨询费（第三期）</td><td align="right">¥128,000.00</td><td align="right">¥7,680.00</td></tr>` +
      `<tr><td>现场联调与验收驻场支持</td><td align="right">¥42,000.00</td><td align="right">¥2,520.00</td></tr></table>` +
      `<p>对账单与电子签收入口：<a href="https://example.com/invoice-check">查看本期对账单</a>。如周四前确认完毕，财务将于下周一统一安排付款。</p>` +
      `<p>祝好，<br/>周明 · 华东财务结算中心</p></div>`,
    attachments: [
      { id: "att_1", message_id: "demo_m1", filename: "Q3费用明细表.csv", content_type: "text/csv", size_bytes: 18420, content_id: null, part_index: 0, imap_section: null, is_cached: true, is_inline: false },
      { id: "att_2", message_id: "demo_m1", filename: "增值税专用发票_2026Q3.pdf", content_type: "application/pdf", size_bytes: 165900, content_id: null, part_index: 1, imap_section: null, is_cached: true, is_inline: false },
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
      rfc_message_id: "<rev2026-1@eastlab.cn>",
      in_reply_to: null,
      references: [],
      thread_id: "thr_demo_2",
      subject: "华东研发中心二期方案评审纪要与里程碑确认",
      from_name: "陈默",
      from_addr: "chenmo@eastlab.cn",
      to_addrs: "demo@rustyfox.local, linhua@qq.com",
      cc_addrs: "sarah.lin@eastlab.cn",
      date_ts: TS_YEST_0930,
      snippet: "附上昨天二期方案评审纪要与 DOC-204 办公区照明复核记录，请各组在周四前反馈意见。",
      is_read: true,
      is_starred: false,
      has_attachment: true,
      size_bytes: 412800,
      eml_rel_path: "Mail/demo_acc_1/INBOX/2026-12/1797742000_demo_m2.eml",
      content_sha256: "sha_demo_2",
      sync_state: "full",
      sender_auth: "pass",
    },
    text_body: "各位好，附上昨天华东研发中心二期方案评审纪要及 DOC-204 办公区照明复核记录，请建筑与设施团队确认主通道净高与空间布局。",
    sanitized_html:
      `<div><p>各位好，</p><p>昨天下午的华东研发中心二期方案评审已达成三项结论（同步更新 <strong>DOC-204</strong> 办公区照明复核记录）：</p><ol>` +
      `<li>主楼三层实验区净高维持 <strong>3.8 m</strong>，风管与桥架改走北侧管廊；</li>` +
      `<li>地下配电间新增一组冗余冷备回路，设备进场窗口锁定下月 15 日；</li>` +
      `<li>外立面幕墙样板段将于下周二下午在现场封样确认。</li></ol>` +
      `<p>完整图纸与问题跟踪表已附在邮件中，请各专业在周四中午前补充修订意见。</p></div>`,
    attachments: [
      { id: "att_m2_1", message_id: "demo_m2", filename: "二期配电与管廊平面图_RevB.pdf", content_type: "application/pdf", size_bytes: 386400, content_id: null, part_index: 0, imap_section: null, is_cached: true, is_inline: false },
    ],
    labels: [],
    thread: [],
    reply_to: null,
  },
  demo_m3b: {
    header: {
      id: "demo_m3b",
      account_id: "demo_acc_1",
      folder_id: "demo_inbox",
      imap_uid: 109,
      rfc_message_id: "<rev2026-2@eastlab.cn>",
      in_reply_to: "<rev2026-1@eastlab.cn>",
      references: ["<rev2026-1@eastlab.cn>"],
      thread_id: "thr_demo_2",
      subject: "回复：华东研发中心二期方案评审纪要与里程碑确认",
      from_name: "Sarah Lin",
      from_addr: "sarah.lin@eastlab.cn",
      to_addrs: "chenmo@eastlab.cn, demo@rustyfox.local",
      cc_addrs: "linhua@qq.com",
      date_ts: TS_YEST_1510,
      snippet: "Confirmed on the structural load checks — curtain wall mock-up samples arrive Tuesday morning.",
      is_read: true,
      is_starred: false,
      has_attachment: false,
      size_bytes: 3200,
      eml_rel_path: "Mail/demo_acc_1/INBOX/2026-12/1797748000_demo_m3b.eml",
      content_sha256: "sha_demo_3b",
      sync_state: "full",
      sender_auth: "pass",
    },
    text_body: "Thanks Mo. Structural load checks for the basement switchgear room are signed off. Curtain wall mock-up samples will be on site Tuesday at 09:30.",
    sanitized_html:
      `<div><p>Thanks Mo — structural load checks for the basement switchgear room are signed off, and the facade vendor confirmed mock-up panels will arrive <strong>Tuesday at 09:30</strong>.</p>` +
      `<p>Let's walk the site together right after the 10:00 safety briefing.</p></div>`,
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
      rfc_message_id: "<rev2026-3@qq.com>",
      in_reply_to: "<rev2026-2@eastlab.cn>",
      references: ["<rev2026-1@eastlab.cn>", "<rev2026-2@eastlab.cn>"],
      thread_id: "thr_demo_2",
      subject: "回复：华东研发中心二期方案评审纪要与里程碑确认",
      from_name: "林华",
      from_addr: "linhua@qq.com",
      to_addrs: "demo@rustyfox.local, chenmo@eastlab.cn",
      cc_addrs: "sarah.lin@eastlab.cn",
      date_ts: TS_TODAY_1105,
      snippet: "收到，电气组已完成北侧管廊桥架复核，周四 14:00 同步修订后的总包进度表。",
      is_read: false,
      is_starred: false,
      has_attachment: false,
      size_bytes: 2800,
      eml_rel_path: "Mail/demo_acc_1/INBOX/2026-12/1797752000_demo_m3.eml",
      content_sha256: "sha_demo_3",
      sync_state: "full",
      sender_auth: "pass",
    },
    text_body: "收到，电气组已完成北侧管廊桥架复核，周四 14:00 同步修订后的总包进度表与设备清单。",
    sanitized_html:
      `<div><p>收到，电气组已完成北侧管廊桥架净高复核，没有碰撞风险。周四 14:00 前我会把修订后的总包进度表与设备清单发给大家。</p>` +
      `<blockquote>在昨天 15:10，Sarah Lin &lt;sarah.lin@eastlab.cn&gt; 写道：<br/>Structural load checks for the basement switchgear room are signed off.</blockquote></div>`,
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
      rfc_message_id: "<q4design@northstar.studio>",
      in_reply_to: null,
      references: [],
      thread_id: "thr_demo_4",
      subject: "Q4 Design System Review — Updated Typography & Spacing Notes",
      from_name: "Alex Rivera",
      from_addr: "alex@northstar.studio",
      to_addrs: "demo@rustyfox.local",
      cc_addrs: "",
      date_ts: TS_YEST_1840,
      snippet: "Shared the revised type ramp and calm navigation guidelines ahead of Friday's critique.",
      is_read: true,
      is_starred: false,
      has_attachment: false,
      size_bytes: 2450,
      eml_rel_path: "Mail/demo_acc_1/INBOX/2026-12/1797660000_demo_m4.eml",
      content_sha256: "sha_demo_4",
      sync_state: "full",
      sender_auth: "pass",
    },
    text_body:
      "Hi Sam,\n\nI uploaded the revised type scale and quiet navigation guidelines for Q4 before Friday's critique.\n\nMain changes:\n- Stronger contrast between view titles and metadata\n- Fewer chrome borders, more breathing room around primary content\n- Consistent tabular figures for timestamps and invoices\n\nLet me know if you want to walk through it Thursday afternoon.\n\nBest,\nAlex",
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
      rfc_message_id: "<arch2025@legal-archive.cn>",
      in_reply_to: null,
      references: [],
      thread_id: "thr_arch_1",
      subject: "2025年度华东项目主服务协议签署版归档",
      from_name: "法务档案室",
      from_addr: "legal@partner.cn",
      to_addrs: "demo@rustyfox.local",
      cc_addrs: "",
      date_ts: TS_LAST_YEAR,
      snippet: "双方盖章扫描件及补充协议已归档至年度项目目录，供后续结算与审计查验。",
      is_read: true,
      is_starred: true,
      has_attachment: false,
      size_bytes: 4200,
      eml_rel_path: "Mail/demo_archive_tb/2025/项目合同/2025-06/1750000000_demo_m5.eml",
      content_sha256: "sha_demo_5",
      sync_state: "full",
      sender_auth: "unverifiable",
    },
    text_body: "双方盖章扫描件及两份补充协议已归档至年度项目目录，合同编号 HT-2025-0418，供后续结算与审计查验。",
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
      rfc_message_id: "<issue48@nordiccraft.press>",
      in_reply_to: null,
      references: [],
      thread_id: "thr_demo_6",
      subject: "Nordic Craft Weekly #48 · Designing Calm Desktop Workspaces",
      from_name: "Nordic Craft Weekly",
      from_addr: "editors@nordiccraft.press",
      to_addrs: "demo@rustyfox.local",
      cc_addrs: "",
      date_ts: TS_3D_1615,
      snippet: "Why the best productivity tools remove grid lines, widen type hierarchy, and let content carry the frame.",
      is_read: true,
      is_starred: false,
      has_attachment: true,
      size_bytes: 28400,
      eml_rel_path: "Mail/demo_acc_1/INBOX/2026-12/1797650000_demo_m6.eml",
      content_sha256: "sha_demo_6",
      sync_state: "full",
      sender_auth: "pass",
    },
    text_body: "Nordic Craft Weekly #48: Why the best desktop workspaces remove dividing chrome and rely on typography and calm tonal surfaces.",
    sanitized_html:
      `<div style="background-color:#f8fafc;color:#1e293b;padding:20px;border:1px solid #e2e8f0;border-radius:10px;max-width:600px;">` +
      `<h2 style="margin:0 0 8px 0;color:#0f172a;font-size:18px;">Designing Calm Desktop Workspaces</h2>` +
      `<p style="margin:0 0 12px 0;color:#334155;">Great desktop apps feel effortless after six hours of daily use: fewer borders, decisive titles, and secondary actions tucked neatly out of the way.</p>` +
      `<p style="margin:14px 0;"><a href="https://example.com/issue-48" style="display:inline-block;padding:9px 16px;background-color:#2563eb;color:#ffffff;text-decoration:none;border-radius:6px;font-weight:600;">Read Issue #48</a></p>` +
      `<div class="rf-quote-wrap"><div class="rf-quote-divider">------------------ Previous Issue ------------------</div>` +
      `<blockquote class="rf-quote" style="border-left:2px solid #94a3b8;padding-left:10px;color:#475569;">Issue #47: Spatial rhythm and typographic hierarchy in native apps.</blockquote></div>` +
      `</div>`,
    attachments: [
      { id: "att_6", message_id: "demo_m6", filename: "workspace-grid-notes.png", content_type: "image/png", size_bytes: 24576, content_id: null, part_index: 0, imap_section: null, is_cached: true, is_inline: false },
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
      rfc_message_id: "<ship2026@supplychain.cn>",
      in_reply_to: null,
      references: [],
      thread_id: "thr_demo_7",
      subject: "华南仓冷链温控设备发货单与现场验收安排",
      from_name: "陈思远 · 供应链",
      from_addr: "siyuan.chen@supplychain.cn",
      to_addrs: "demo@rustyfox.local",
      cc_addrs: "",
      date_ts: TS_5D_1030,
      snippet: "第二批 12 套温控机组已于今早装车发运，预计周四上午抵达华南仓 B 区月台。",
      is_read: true,
      is_starred: false,
      has_attachment: false,
      size_bytes: 1680,
      eml_rel_path: "Mail/demo_acc_1/INBOX/2026-12/1797640000_demo_m7.eml",
      content_sha256: "sha_demo_7",
      sync_state: "full",
      sender_auth: "pass",
    },
    text_body:
      "各位好，\n\n第二批 12 套冷链温控机组已装车发运，运单跟踪见：https://example.com/logistics/SC-8824。\n" +
      "现场吊装与开箱验收清单见：https://example.com/docs/receiving-checklist。\n\n" +
      "> 仓储部上一封回复：\n> > 请提前半天通知 B 区月台值班主管预留卸货位。",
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
      rfc_message_id: "<cloud2026@procurement.cn>",
      in_reply_to: null,
      references: [],
      thread_id: "thr_demo_8",
      subject: "年度云主机续费与弹性扩容报价对比",
      from_name: "赵敏 · 采购部",
      from_addr: "min.zhao@procurement.cn",
      to_addrs: "demo@rustyfox.local",
      cc_addrs: "",
      date_ts: TS_11D_1400,
      snippet: "三家服务商最终报价已汇总完毕，详见附件 PDF 对比表，下周一前确认选型。",
      is_read: true,
      is_starred: false,
      has_attachment: true,
      size_bytes: 2680000,
      eml_rel_path: "",
      content_sha256: "",
      sync_state: "body_only",
      sender_auth: "pass",
    },
    text_body: "已整理三家服务商的年度云主机续费与弹性扩容报价对比。完整 PDF 附件较大，点击时按需从服务器下载。",
    sanitized_html:
      "<div><p>你好，</p><p>三家服务商的 <strong>年度云主机续费与弹性扩容报价</strong> 已完成终轮议价，综合折扣区间在 68%–74%。完整对比表见下方附件。</p></div>",
    attachments: [
      { id: "att_8", message_id: "demo_m8", filename: "2026云资源年度报价对比.pdf", content_type: "application/pdf", size_bytes: 2580000, content_id: null, part_index: 0, imap_section: "2", is_cached: false, is_inline: false },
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
      rfc_message_id: "<sec-dec@corp-sec.cn>",
      in_reply_to: null,
      references: [],
      thread_id: "thr_demo_9",
      subject: "十二月账号登录与终端合规巡检月报",
      from_name: "企业信息安全中心",
      from_addr: "security@corp-sec.cn",
      to_addrs: "demo@rustyfox.local",
      cc_addrs: "",
      date_ts: TS_16D_0945,
      snippet: "本月共完成 142 台办公终端合规核验，无高危异常登录事件。",
      is_read: true,
      is_starred: false,
      has_attachment: false,
      size_bytes: 48000,
      eml_rel_path: "",
      content_sha256: "",
      sync_state: "headers_only",
      sender_auth: "pass",
    },
    text_body: "",
    sanitized_html: null,
    attachments: [],
    labels: [],
    thread: [],
    reply_to: null,
  },
  demo_m_sent_1: {
    header: {
      id: "demo_m_sent_1",
      account_id: "demo_acc_1",
      folder_id: "demo_sent",
      imap_uid: 201,
      rfc_message_id: "<sent-followup-1@example.com>",
      in_reply_to: null,
      references: [],
      thread_id: "thr_demo_sent_1",
      subject: "关于 2027 年度框架协议条款修订确认",
      from_name: "Sam",
      from_addr: "demo@rustyfox.local",
      to_addrs: "legal@example.org, procurement@example.org",
      cc_addrs: "ops@example.org",
      date_ts: previewNowSec - 86400,
      snippet: "附上修订后的 2027 年度框架协议第 4.2 条与第 8.1 条意见，请在周五前反馈确认。",
      is_read: true,
      is_starred: false,
      has_attachment: false,
      size_bytes: 6420,
      eml_rel_path: "Mail/demo_acc_1/Sent/2027-01/demo_m_sent_1.eml",
      content_sha256: "demo_sha_sent_1",
      sync_state: "full",
      sender_auth: "pass",
    },
    text_body:
      "各位好，\n\n附上修订后的 2027 年度框架协议第 4.2 条（验收周期）与第 8.1 条（结算账期）核对意见，麻烦法务与采购同事在本周五前回复确认。\n\n如无异议，我们将在下周一安排正式签章流程。\n\n谢谢！",
    sanitized_html:
      "<p>各位好，</p><p>附上修订后的 <strong>2027 年度框架协议</strong>第 4.2 条（验收周期）与第 8.1 条（结算账期）核对意见，麻烦法务与采购同事在本周五前回复确认。</p><p>如无异议，我们将在下周一安排正式签章流程。</p><p>谢谢！</p>",
    attachments: [],
    labels: [],
    thread: [],
    reply_to: null,
  },
};

let longListInitialized = false;
function ensurePreviewLongList() {
  if (longListInitialized || getPreviewQueryParam("longlist") !== "1") return;
  longListInitialized = true;
  const senders = [
    ["周明 · 财务部", "finance@partner.cn"],
    ["陈默", "chenmo@eastlab.cn"],
    ["Sarah Lin", "sarah.lin@eastlab.cn"],
    ["林华", "linhua@qq.com"],
    ["Alex Rivera", "alex@northstar.studio"],
    ["陈思远 · 供应链", "siyuan.chen@supplychain.cn"],
    ["赵敏 · 采购部", "min.zhao@procurement.cn"],
    ["王蕾 · 人力资源", "lei.wang@eastlab.cn"],
  ] as const;
  const subjects = [
    "华东园区年度维保计划与预算复核",
    "Weekly Sprint Sync — Milestones & Follow-ups",
    "关于二期配电室竣工资料移交清单的通知",
    "Vendor Onboarding Checklist & NDA Confirmation",
    "Q4 差旅报销截止时间提醒",
    "Design Review Notes: Navigation & Reading Flow",
  ];
  for (let i = 1; i <= 1000; i += 1) {
    const id = `demo_long_${i}`;
    if (previewDetails[id]) continue;
    const [fromName, fromAddr] = senders[i % senders.length];
    const subj = `${subjects[i % subjects.length]} #${i}`;
    const ts = TS_16D_0945 - i * 3600;
    previewDetails[id] = {
      header: {
        id,
        account_id: "demo_acc_1",
        folder_id: "demo_inbox",
        imap_uid: 200 + i,
        rfc_message_id: `<long${i}@eastlab.cn>`,
        in_reply_to: null,
        references: [],
        thread_id: `thr_long_${i}`,
        subject: subj,
        from_name: fromName,
        from_addr: fromAddr,
        to_addrs: "demo@rustyfox.local",
        cc_addrs: "",
        date_ts: ts,
        snippet: `第 ${i} 封归档工作邮件摘要，用于验证长列表虚拟滚动与定位稳定性。`,
        is_read: i % 5 !== 0,
        is_starred: i % 23 === 0,
        has_attachment: i % 7 === 0,
        size_bytes: 4096 + (i % 9) * 1024,
        eml_rel_path: `Mail/demo_acc_1/INBOX/2026/${id}.eml`,
        content_sha256: `sha_long_${i}`,
        sync_state: "full",
        sender_auth: "pass",
      },
      text_body: `这是第 ${i} 封示例邮件的正文内容。`,
      sanitized_html: null,
      attachments: [],
      labels: [],
      thread: [],
      reply_to: null,
    };
  }
}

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
    const showConflict = getPreviewQueryParam("dataDirConflict") === "1";
    return {
      app_name: "RustyFox",
      app_version: "0.4.2",
      arch: "aarch64",
      demo_mode: !isPreviewEmptyMode(),
      data_dir: "C:\\Users\\demo\\AppData\\Local\\dev.rustyfox.mail",
      data_dir_conflict: showConflict
        ? {
            active_path: "C:\\Users\\demo\\AppData\\Local\\dev.rustyfox.mail",
            alternate_path: "C:\\Users\\demo\\AppData\\Local\\RustyFox",
            persisted: true,
            active_messages: 42,
            active_accounts: 2,
            alternate_messages: 318,
            alternate_accounts: 1,
          }
        : null,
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

  async checkCrossDomainHostConfirmation(
    email: string,
    imapHost: string,
    smtpHost?: string | null,
  ): Promise<boolean> {
    const cleanEmail = email.trim().toLowerCase();
    const emailDomain = cleanEmail.split("@")[1] ?? "";
    const imap = imapHost.trim().toLowerCase();
    const smtp = (smtpHost ?? "").trim().toLowerCase();
    if (!emailDomain || !imap) return true;
    const preset = PREVIEW_PRESETS.find((p) => p.domains.includes(emailDomain));
    const isKnown = (h: string) =>
      !h ||
      h === emailDomain ||
      h.endsWith(`.${emailDomain}`) ||
      Boolean(preset && (preset.imap_host === h || preset.smtp_host === h)) ||
      PREVIEW_PRESETS.some((p) => p.imap_host === h || p.smtp_host === h);
    return !isKnown(imap) || !isKnown(smtp);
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
        requires_host_confirmation: false,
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
      requires_host_confirmation: false,
      auth_hint: null,
    };
  },

  async listAccounts(): Promise<Account[]> {
    if (isPreviewEmptyMode()) return [];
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
    const rawBase = previewFolders.filter((f) => f.account_id === accountId);
    const overrides = previewRoleOverridesByAccount.get(accountId) ?? [];
    const byFolder = new Map(overrides.map((o) => [o.folder_id, o.role]));
    const overriddenRoles = new Set(overrides.map((o) => o.role));
    const roleRank = (r: Folder["role"]) =>
      r === "inbox" ? 0 : r === "sent" ? 1 : r === "drafts" ? 2 : r === "archive" ? 3 : r === "junk" ? 4 : r === "trash" ? 5 : 6;
    const base = rawBase
      .map((f) => {
        const direct = byFolder.get(f.id);
        if (direct) return { ...f, role: direct };
        if (overriddenRoles.has(f.role)) return { ...f, role: "custom" as const };
        return f;
      })
      .sort((a, b) => roleRank(a.role) - roleRank(b.role) || a.display_name.localeCompare(b.display_name));
    if (getPreviewQueryParam("manyFolders") === "1" && accountId === "demo_acc_1") {
      const extraNames = [
        "项目/华东一期",
        "项目/华东二期",
        "项目/华南仓配",
        "项目/北区变更",
        "项目/厂家资料",
        "财务/2026 发票",
        "财务/合同审批",
        "研发/架构评审",
        "研发/发布清单",
        "运维/告警通知",
      ];
      return [
        ...base,
        ...extraNames.map((name, idx) => ({
          id: `demo_extra_fld_${idx}`,
          account_id: accountId,
          imap_name: name,
          display_name: name,
          role: "custom" as const,
          uid_validity: 100,
          last_uid: idx + 1,
          unread_count: idx % 3 === 0 ? idx + 1 : 0,
        })),
      ];
    }
    return base;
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
    if (isPreviewEmptyMode()) {
      return {
        items: [],
        threads: [],
        total: 0,
        offset: params.offset ?? 0,
        has_more: false,
        warnings: [],
        match_contexts: {},
        thread_match_contexts: {},
        local_coverage: null,
      };
    }
    const limit = params.limit ?? 100;
    const offset = params.offset ?? 0;
    const sortBy = params.sortBy ?? "date_desc";
    const groupByThread = Boolean(params.groupByThread);
    ensurePreviewLongList();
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

    const parsed = previewParseQueryImpl(params.query);
    const { draft, warnings, has_blocking_error } = parsed;
    const matchContexts: Record<string, SearchMatchContext> = {};

    const matchAttachmentKind = (filename: string, contentType: string, want: string): boolean => {
      const f = filename.toLowerCase();
      const ct = contentType.toLowerCase();
      switch (want) {
        case "pdf":
          return f.endsWith(".pdf") || ct.includes("pdf");
        case "word":
        case "doc":
          return /\.(docx?|rtf)$/.test(f) || ct.includes("word");
        case "excel":
        case "sheet":
          return /\.(xlsx?|csv|ods)$/.test(f) || ct.includes("spreadsheet") || ct.includes("csv");
        case "ppt":
          return /\.(pptx?|key)$/.test(f) || ct.includes("presentation");
        case "image":
          return /\.(png|jpe?g|gif|webp|bmp)$/.test(f) || ct.startsWith("image/");
        case "archive":
          return /\.(zip|rar|7z|tar|gz|tgz)$/.test(f) || ct.includes("zip");
        default:
          return f.endsWith(`.${want.replace(/^\./, "")}`);
      }
    };

    if (params.query.trim()) {
      if (has_blocking_error) {
        rows = [];
      } else {
        rows = rows.filter((m) => {
          const det = previewDetails[m.id];
          const bodyText = det?.text_body ?? m.snippet;
          const atts = (det?.attachments ?? []).filter((a) => !a.is_inline);
          const attNames = atts.map((a) => a.filename).join(" ");
          if (draft.has_attachment === true && !m.has_attachment) return false;
          if (draft.is_unread === true && m.is_read) return false;
          if (draft.is_unread === false && !m.is_read) return false;
          if (draft.is_starred === true && !m.is_starred) return false;
          if (draft.label) {
            const want = draft.label.toLowerCase();
            if (!previewLabelsFor(m.id).some((l) => l.name.toLowerCase() === want)) return false;
          }
          for (const f of draft.from) {
            if (!`${m.from_name ?? ""} ${m.from_addr}`.toLowerCase().includes(f.toLowerCase())) return false;
          }
          for (const f of draft.exclude_from) {
            if (`${m.from_name ?? ""} ${m.from_addr}`.toLowerCase().includes(f.toLowerCase())) return false;
          }
          for (const v of draft.to) {
            if (!m.to_addrs.toLowerCase().includes(v.toLowerCase())) return false;
          }
          for (const v of draft.cc) {
            if (!m.cc_addrs.toLowerCase().includes(v.toLowerCase())) return false;
          }
          for (const v of draft.subject) {
            if (!previewTextContainsTerm(m.subject, v)) return false;
          }
          for (const fn of draft.filenames) {
            if (!atts.some((a) => a.filename.toLowerCase().includes(fn.toLowerCase()))) return false;
          }
          for (const ft of draft.filetypes) {
            if (!atts.some((a) => matchAttachmentKind(a.filename, a.content_type, ft))) return false;
          }
          if (draft.larger) {
            const minB = previewParseSizeBytes(draft.larger);
            if (minB !== null && m.size_bytes < minB) return false;
          }
          if (draft.smaller) {
            const maxB = previewParseSizeBytes(draft.smaller);
            if (maxB !== null && m.size_bytes > maxB) return false;
          }
          for (const ex of draft.exclude_terms) {
            const full = `${m.subject} ${m.from_name ?? ""} ${m.from_addr} ${m.to_addrs} ${m.cc_addrs} ${bodyText} ${attNames}`;
            if (previewTextContainsTerm(full, ex)) return false;
          }
          for (const kw of draft.keywords) {
            const full = `${m.subject} ${m.from_name ?? ""} ${m.from_addr} ${m.to_addrs} ${m.cc_addrs} ${bodyText} ${attNames}`;
            if (!previewTextContainsTerm(full, kw)) return false;
          }

          // Compute realistic match_context
          const primaryTerm = draft.keywords[0] ?? draft.subject[0] ?? draft.cc[0] ?? draft.filenames[0] ?? draft.from[0] ?? "";
          let matchedField: SearchMatchField = "body";
          let excerpt = m.snippet;
          const matchedFields: SearchMatchField[] = [];
          if (draft.filenames.length > 0 || (primaryTerm && previewTextContainsTerm(attNames, primaryTerm))) {
            matchedField = "attachment";
            excerpt = `附件：${atts.map((a) => a.filename).join("、")}`;
            matchedFields.push("attachment");
          } else if (primaryTerm && previewTextContainsTerm(bodyText, primaryTerm)) {
            matchedField = "body";
            excerpt = buildPreviewExcerpt(bodyText, primaryTerm);
            matchedFields.push("body");
          } else if (draft.cc.length > 0 || (primaryTerm && previewTextContainsTerm(m.cc_addrs, primaryTerm))) {
            matchedField = "cc";
            excerpt = m.cc_addrs;
            matchedFields.push("cc");
          } else if (draft.subject.length > 0 || (primaryTerm && previewTextContainsTerm(m.subject, primaryTerm))) {
            matchedField = "subject";
            excerpt = m.snippet;
            matchedFields.push("subject");
          } else if (draft.from.length > 0 || (primaryTerm && previewTextContainsTerm(`${m.from_name ?? ""} ${m.from_addr}`, primaryTerm))) {
            matchedField = "from";
            excerpt = `${m.from_name ? `${m.from_name} ` : ""}<${m.from_addr}>`;
            matchedFields.push("from");
          } else if (draft.to.length > 0 || (primaryTerm && previewTextContainsTerm(m.to_addrs, primaryTerm))) {
            matchedField = "to";
            excerpt = m.to_addrs;
            matchedFields.push("to");
          } else {
            matchedField = "subject";
            matchedFields.push("subject");
          }
          matchContexts[m.id] = {
            matched_message_id: m.id,
            matched_field: matchedField,
            matched_fields: matchedFields,
            excerpt,
          };
          return true;
        });
      }
    }

    const localCoverage: SearchLocalCoverage = {
      may_be_incomplete: true,
      has_imap_accounts: true,
      reasons: ["headers_only_messages", "time_window_limited", "incomplete_folder_sync"],
      headers_only_count: 2,
      incomplete_folder_count: 1,
      limited_time_window: "days30",
    };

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
      const matchedIdSet = new Set(rows.map((r) => r.id));
      const matchedThreadIds = new Set(rows.map((r) => r.thread_id));
      const allByThread = new Map<string, MessageHeader[]>();
      for (const d of Object.values(previewDetails)) {
        if (!matchedThreadIds.has(d.header.thread_id)) continue;
        const list = allByThread.get(d.header.thread_id) ?? [];
        list.push(d.header);
        allByThread.set(d.header.thread_id, list);
      }
      const threadMatchContexts: Record<string, SearchMatchContext> = {};
      const allThreads: ThreadSummary[] = Array.from(allByThread.entries()).map(([tid, list]) => {
        const asc = [...list].sort((a, b) => a.date_ts - b.date_ts);
        const latest = asc[asc.length - 1];
        const matchedInThread = asc.filter((x) => matchedIdSet.has(x.id));
        const bestMatched = matchedInThread[matchedInThread.length - 1] ?? latest;
        const ctx = matchContexts[bestMatched.id];
        if (ctx) {
          threadMatchContexts[tid] = {
            ...ctx,
            matched_message_id: bestMatched.id,
          };
        }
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
        warnings,
        match_contexts: matchContexts,
        thread_match_contexts: threadMatchContexts,
        local_coverage: params.query.trim() ? localCoverage : null,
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
      warnings,
      match_contexts: matchContexts,
      thread_match_contexts: {},
      local_coverage: params.query.trim() ? localCoverage : null,
    };
  },

  async parseSearchQuery(query: string): Promise<ParsedSearchQueryResult> {
    return previewParseQueryImpl(query);
  },

  async formatSearchQuery(draft: SearchFilterDraftInput): Promise<string> {
    return previewFormatQueryImpl(draft);
  },

  async getSearchLocalCoverage(_params?: {
    accountId?: string | null;
    folderId?: string | null;
    specialView?: string | null;
  }): Promise<SearchLocalCoverage> {
    return {
      may_be_incomplete: true,
      has_imap_accounts: true,
      reasons: ["headers_only_messages", "time_window_limited", "incomplete_folder_sync"],
      headers_only_count: 2,
      incomplete_folder_count: 1,
      limited_time_window: "days30",
    };
  },

  async listSavedSearches(): Promise<SavedSearch[]> {
    return previewSavedSearches.map(computePreviewScopeStatus);
  },

  async saveSearchPreset(params: {
    id?: string | null;
    name: string;
    query: string;
    accountId?: string | null;
    folderId?: string | null;
  }): Promise<SavedSearch> {
    const now = Math.floor(Date.now() / 1000);
    const id = params.id || `saved_${Date.now()}`;
    const existingIdx = previewSavedSearches.findIndex((s) => s.id === id);
    const acct = params.accountId ? previewAccounts.find((a) => a.id === params.accountId) : null;
    const fld = params.folderId ? previewFolders.find((f) => f.id === params.folderId) : null;
    const row: SavedSearch = computePreviewScopeStatus({
      id,
      name: params.name.trim(),
      query: params.query.trim(),
      account_id: params.accountId ?? null,
      folder_id: params.folderId ?? null,
      account_label: acct?.display_name ?? "",
      folder_label: fld?.display_name ?? "",
      scope_status: "valid" as SavedSearchScopeStatus,
      sort_order: existingIdx >= 0 ? previewSavedSearches[existingIdx].sort_order : previewSavedSearches.length,
      created_at: existingIdx >= 0 ? previewSavedSearches[existingIdx].created_at : now,
      updated_at: now,
    });
    if (existingIdx >= 0) previewSavedSearches[existingIdx] = row;
    else previewSavedSearches = [row, ...previewSavedSearches];
    return row;
  },

  async renameSavedSearch(id: string, name: string): Promise<SavedSearch | null> {
    let updated: SavedSearch | null = null;
    previewSavedSearches = previewSavedSearches.map((s) => {
      if (s.id !== id) return s;
      updated = computePreviewScopeStatus({
        ...s,
        name: name.trim(),
        updated_at: Math.floor(Date.now() / 1000),
      });
      return updated;
    });
    return updated;
  },

  async deleteSavedSearch(id: string): Promise<boolean> {
    const before = previewSavedSearches.length;
    previewSavedSearches = previewSavedSearches.filter((s) => s.id !== id);
    return previewSavedSearches.length < before;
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
    const rawItem = previewDetails[messageId];
    if (!rawItem) return null;
    const attachScenario = getPreviewQueryParam("attachScenario");
    const remoteScenario = getPreviewQueryParam("remoteScenario");
    const calScenario = getPreviewQueryParam("calScenario");
    let item =
      attachScenario === "multi"
        ? {
            ...rawItem,
            header: { ...rawItem.header, has_attachment: true },
            attachments: [
              { id: "att_sc_1", message_id: messageId, filename: "Q3费用明细表.csv", content_type: "text/csv", size_bytes: 18420, content_id: null, part_index: 0, imap_section: null, is_cached: true, is_inline: false },
              { id: "att_sc_2", message_id: messageId, filename: "增值税专用发票_2026Q3.pdf", content_type: "application/pdf", size_bytes: 165900, content_id: null, part_index: 1, imap_section: null, is_cached: true, is_inline: false },
              { id: "att_sc_3", message_id: messageId, filename: "现场验收照片汇总.png", content_type: "image/png", size_bytes: 492000, content_id: null, part_index: 2, imap_section: "3", is_cached: false, is_inline: false },
              { id: "att_sc_4", message_id: messageId, filename: "施工图会签归档包.zip", content_type: "application/zip", size_bytes: 3420000, content_id: null, part_index: 3, imap_section: "4", is_cached: false, is_inline: false },
            ],
          }
        : attachScenario === "longname"
          ? {
              ...rawItem,
              header: { ...rawItem.header, has_attachment: true },
              attachments: [
                {
                  id: "att_sc_long_1",
                  message_id: messageId,
                  filename: "2026年度华东研发中心二期暖通与配电系统施工图联合审查会议纪要_最终修订版_v3.2_已签批.pdf",
                  content_type: "application/pdf",
                  size_bytes: 1840000,
                  content_id: null,
                  part_index: 0,
                  imap_section: "2",
                  is_cached: false,
                  is_inline: false,
                },
                {
                  id: "att_sc_long_2",
                  message_id: messageId,
                  filename: "quarterly-consolidated-financial-reconciliation-schedule-apac-2026-q3-final-reviewed.xlsx",
                  content_type: "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
                  size_bytes: 642000,
                  content_id: null,
                  part_index: 1,
                  imap_section: null,
                  is_cached: true,
                  is_inline: false,
                },
              ],
            }
          : attachScenario === "missing_cid"
            ? {
                ...rawItem,
                header: { ...rawItem.header, sync_state: "body_only" as const },
                sanitized_html:
                  `${rawItem.sanitized_html ?? "<p>正文内容</p>"}` +
                  `<p><img src="cid:chart-01" alt="成本对比图" /> <img src="cid:chart-02" alt="资源趋势图" /></p>`,
              }
            : attachScenario === "none"
              ? {
                  ...rawItem,
                  header: { ...rawItem.header, has_attachment: false },
                  attachments: [],
                }
              : rawItem;
    if (remoteScenario === "blocked") {
      item = {
        ...item,
        header: { ...item.header, sender_auth: "pass" as const },
        sanitized_html:
          `${item.sanitized_html ?? "<p>正文内容</p>"}` +
          `<p><img src="https://cdn.example.com/q3-banner.png" alt="远程横幅" /><img src="https://cdn.example.com/brand-logo.png" alt="品牌标识" /></p>`,
      };
    } else if (remoteScenario === "auth_fail") {
      item = {
        ...item,
        header: { ...item.header, sender_auth: "fail" as const },
        sanitized_html:
          `${item.sanitized_html ?? "<p>正文内容</p>"}` +
          `<p><img src="https://cdn.example.com/unverified-banner.png" alt="远程横幅" /><img src="https://cdn.example.com/pixel.png" alt="追踪像素" /></p>`,
      };
    } else if (remoteScenario === "junk") {
      item = {
        ...item,
        header: { ...item.header, folder_id: "demo_junk", sender_auth: "pass" as const },
        sanitized_html:
          `${item.sanitized_html ?? "<p>正文内容</p>"}` +
          `<p><img src="https://cdn.example.com/promo.png" alt="推广图片" /></p>`,
      };
    } else if (remoteScenario === "trackers_only") {
      item = {
        ...item,
        header: { ...item.header, sender_auth: "pass" as const },
        sanitized_html:
          `${item.sanitized_html ?? "<p>正文内容</p>"}` +
          `<p><img src="https://cdn.example.com/visible-chart.png" width="320" height="84" alt="趋势图" /></p>` +
          `<img src="https://metrics.example.com/open.gif" width="1" height="1" alt="" />` +
          `<img src="https://us1.list-manage.com/track/open.php?u=abc&id=123" style="display:none" alt="" />`,
      };
    } else if (remoteScenario === "trackers_and_blocked") {
      item = {
        ...item,
        header: { ...item.header, sender_auth: "pass" as const },
        sanitized_html:
          `${item.sanitized_html ?? "<p>正文内容</p>"}` +
          `<p><img src="https://cdn.example.com/q3-banner.png" alt="远程横幅" /></p>` +
          `<img src="https://metrics.example.com/pixel.gif" width="1" height="1" alt="" />` +
          `<img src="https://u123.ct.sendgrid.net/wf/open?upn=xyz" style="opacity:0" alt="" />`,
      };
    }
    const calPatch = buildPreviewCalendarScenario(calScenario);
    if (calPatch) {
      item = {
        ...item,
        header: {
          ...item.header,
          subject: calPatch.subject,
          from_name: calPatch.fromName,
          from_addr: calPatch.fromAddr,
          sender_auth: calPatch.senderAuth,
          has_attachment: false,
        },
        attachments: [],
        text_body: calPatch.bodyText,
        sanitized_html: calPatch.bodyHtml,
        calendar_invite: calPatch.invite,
      };
    }
    const thread: ThreadItem[] =
      calScenario === "stacked" && calPatch
        ? [
            {
              header: {
                ...item.header,
                id: `${messageId}_stack_0`,
                subject: calPatch.subject,
                from_name: "陈工",
                from_addr: "chen@team.example.org",
                date_ts: item.header.date_ts - 7200,
                snippet: "建议周二下午组织一次 Q1 客户端架构评审，确认会议时间后发日程。",
              },
              text_body: "建议周二下午组织一次 Q1 客户端架构评审，确认会议时间后发日程。",
              sanitized_html: "<p>建议周二下午组织一次 Q1 客户端架构评审，确认会议时间后发日程。</p>",
              attachments: [],
              body_loaded: true,
              reply_to: null,
              warnings: [],
              calendar_invite: undefined,
            },
            {
              header: {
                ...item.header,
                id: messageId,
                subject: `Re: ${calPatch.subject}`,
                from_name: "林薇 · 产品组",
                from_addr: "lin.wei@team.example.org",
                date_ts: item.header.date_ts,
                snippet: "已发送 Q1 客户端架构评审会邀请，请查收日程卡片。",
              },
              text_body: calPatch.bodyText,
              sanitized_html: calPatch.bodyHtml,
              attachments: [],
              body_loaded: true,
              reply_to: null,
              warnings: [],
              calendar_invite: calPatch.invite,
            },
          ]
        : Object.values(previewDetails)
            .filter((d) => d.header.thread_id === item.header.thread_id)
            .sort((a, b) => a.header.date_ts - b.header.date_ts)
            .map((d) => {
              const isSelected = d.header.id === item.header.id;
              return {
                header: d.header,
                text_body: isSelected ? item.text_body : "",
                sanitized_html: isSelected ? item.sanitized_html : null,
                attachments: isSelected ? item.attachments : [],
                body_loaded: isSelected,
                reply_to: isSelected ? (item.reply_to ?? null) : null,
                warnings: isSelected
                  ? (item.warnings ?? [])
                  : (d.warnings ?? []).filter((w) => w.kind !== "reply_to_mismatch"),
                calendar_invite: isSelected ? item.calendar_invite : undefined,
              };
            });
    return {
      ...item,
      labels: previewLabelsFor(messageId),
      thread,
      one_click_unsubscribe_url: item.one_click_unsubscribe_url ?? null,
      auth_info: item.auth_info ?? null,
      warnings: item.warnings ?? [],
      calendar_invite: item.calendar_invite,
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
    if (isPreviewEmptyMode()) return [];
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
    if (isPreviewEmptyMode()) return [];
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
    followup_delay_secs?: number | null;
    followup_remind_at?: number | null;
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
      followup_delay_secs: input.followup_delay_secs ?? null,
      followup_remind_at: input.followup_remind_at ?? null,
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
      followup_delay_secs?: number | null;
      followup_remind_at?: number | null;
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
      schedule_kind: "undo",
      interrupted_reason: "",
      not_before: now + clamped,
      draft_id: input.draft_id ?? null,
      sent_message_id: null,
      sent_folder_imap: "Sent",
      append_claimed_by: null,
      append_claimed_at: null,
      followup_delay_secs: input.followup_delay_secs ?? null,
      followup_remind_at: input.followup_remind_at ?? null,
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

  async scheduleUserSendEmail(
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
      followup_delay_secs?: number | null;
      followup_remind_at?: number | null;
    },
    sendAtTs: number,
  ): Promise<ScheduledSendOutput> {
    const now = Math.floor(Date.now() / 1000);
    if (sendAtTs <= now) {
      throw new Error("Scheduled send time must be in the future");
    }
    const id = `out_sched_${Date.now()}_${Math.random().toString(36).slice(2, 7)}`;
    if (input.draft_id) {
      previewDrafts = previewDrafts.filter((d) => d.id !== input.draft_id);
      delete previewDraftAttachments[input.draft_id];
    }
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
      schedule_kind: "user_scheduled",
      interrupted_reason: "",
      not_before: sendAtTs,
      draft_id: null,
      sent_message_id: null,
      sent_folder_imap: "Sent",
      append_claimed_by: null,
      append_claimed_at: null,
      followup_delay_secs: input.followup_delay_secs ?? null,
      followup_remind_at: input.followup_remind_at ?? null,
      attempts: 0,
      last_error: "",
      created_at: now,
      updated_at: now,
    };
    previewOutbox.unshift(row);
    return { outbox_id: id, not_before: sendAtTs, mode: "demo-local" };
  },

  async rescheduleOutboxMessage(outboxId: string, newSendAtTs: number): Promise<OutboxMessage> {
    const now = Math.floor(Date.now() / 1000);
    if (newSendAtTs <= now) {
      throw new Error("Scheduled send time must be in the future");
    }
    const row = previewOutbox.find((x) => x.id === outboxId);
    if (!row || row.status !== "scheduled" || row.schedule_kind !== "user_scheduled") {
      throw new Error("Outbox item cannot be rescheduled");
    }
    row.not_before = newSendAtTs;
    row.updated_at = now;
    return { ...row };
  },

  async sendScheduledOutboxNow(
    outboxId: string,
  ): Promise<{ message_id: string; eml_rel_path: string; mode: string; warning?: string | null }> {
    const ok = deliverPreviewOutbox(outboxId);
    if (!ok) throw new Error("Outbox item is not scheduled");
    const row = previewOutbox.find((x) => x.id === outboxId);
    return {
      message_id: row?.sent_message_id || `msg_${Date.now()}`,
      eml_rel_path: `Mail/${row?.account_id || "acc_qq"}/Sent/${row?.sent_message_id || "m"}.eml`,
      mode: "demo-local",
      warning: null,
    };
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
      if (row.status === "scheduled" && row.schedule_kind === "undo") {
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
      : previewOutbox.filter((row) => row.schedule_kind === "undo");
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
    if (
      !row ||
      (row.status !== "failed" &&
        row.status !== "unknown" &&
        row.status !== "interrupted_scheduled")
    ) {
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

  async moveOutboxToDraft(outboxId: string): Promise<Draft> {
    const idx = previewOutbox.findIndex((x) => x.id === outboxId);
    if (idx < 0) {
      throw new Error("Outbox message not found");
    }
    const row = previewOutbox[idx];
    if (
      row.status !== "scheduled" &&
      row.status !== "interrupted_scheduled" &&
      row.status !== "failed" &&
      row.status !== "unknown"
    ) {
      throw new Error("Outbox item cannot be moved to drafts");
    }
    previewOutbox.splice(idx, 1);
    let toStr = row.to_addrs;
    try {
      const parsed = JSON.parse(row.to_addrs);
      if (Array.isArray(parsed)) toStr = parsed.join(", ");
    } catch {
      // keep raw
    }
    const restored: Draft = {
      id: row.draft_id || `dft_restored_${Date.now()}`,
      account_id: row.account_id,
      to_addrs: toStr,
      cc_addrs: "",
      bcc_addrs: "",
      subject: row.subject,
      html_body: `<p>${row.subject}</p>`,
      text_body: row.subject,
      in_reply_to: null,
      updated_at: Math.floor(Date.now() / 1000),
      followup_delay_secs: row.followup_delay_secs ?? null,
      followup_remind_at: row.followup_remind_at ?? null,
    };
    previewDrafts.unshift(restored);
    return restored;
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

  async listFollowupReminders(
    accountId?: string | null,
    includeInactive = false,
  ): Promise<FollowupReminderView[]> {
    return previewFollowups.filter((f) => {
      if (accountId && f.account_id !== accountId) return false;
      if (!includeInactive && f.status !== "pending" && f.status !== "due") return false;
      return true;
    });
  },

  async getMessageFollowup(
    accountId: string,
    rfcMessageId: string,
  ): Promise<FollowupReminder | null> {
    const norm = rfcMessageId.trim().replace(/^<|>$/g, "").toLowerCase();
    const hit = previewFollowups.find(
      (f) =>
        f.account_id === accountId &&
        f.rfc_message_id.trim().replace(/^<|>$/g, "").toLowerCase() === norm,
    );
    if (!hit) return null;
    return {
      id: hit.id,
      account_id: hit.account_id,
      rfc_message_id: hit.rfc_message_id,
      rfc_message_id_norm: norm,
      message_id: hit.message_id,
      subject: hit.subject,
      to_addrs: hit.to_addrs,
      sent_at: hit.sent_at,
      remind_at: hit.remind_at,
      status: hit.status,
      notified_at: hit.notified_at,
      replied_msg_id: hit.replied_msg_id,
      replied_at: hit.replied_at,
      created_at: hit.sent_at,
      updated_at: hit.sent_at,
    };
  },

  async setMessageFollowup(params: {
    accountId: string;
    messageId?: string | null;
    rfcMessageId: string;
    subject: string;
    toAddrs: string;
    sentAt: number;
    remindAt: number;
  }): Promise<FollowupReminder> {
    const now = Math.floor(Date.now() / 1000);
    const norm = params.rfcMessageId.trim().replace(/^<|>$/g, "").toLowerCase();
    const existing = previewFollowups.find(
      (f) =>
        f.account_id === params.accountId &&
        f.rfc_message_id.trim().replace(/^<|>$/g, "").toLowerCase() === norm,
    );
    if (existing) {
      existing.remind_at = params.remindAt;
      existing.status = "pending";
      existing.notified_at = null;
    } else {
      previewFollowups.push({
        id: `flw_${Date.now()}`,
        account_id: params.accountId,
        rfc_message_id: `<${norm}>`,
        message_id: params.messageId ?? null,
        subject: params.subject,
        to_addrs: params.toAddrs,
        sent_at: params.sentAt,
        remind_at: params.remindAt,
        status: "pending",
        notified_at: null,
        replied_msg_id: null,
        replied_at: null,
        sync_stale: false,
        sync_state: "connected",
      });
    }
    emitPreviewFollowupUpdated();
    return (await this.getMessageFollowup(params.accountId, params.rfcMessageId))!;
  },

  async snoozeFollowupReminder(id: string, newRemindAt: number): Promise<FollowupReminder> {
    const hit = previewFollowups.find((f) => f.id === id);
    if (!hit) throw new Error("Follow-up reminder not found");
    hit.remind_at = newRemindAt;
    hit.status = "pending";
    hit.notified_at = null;
    emitPreviewFollowupUpdated();
    return (await this.getMessageFollowup(hit.account_id, hit.rfc_message_id))!;
  },

  async markFollowupDone(id: string): Promise<boolean> {
    const hit = previewFollowups.find((f) => f.id === id);
    if (!hit) return false;
    hit.status = "done";
    emitPreviewFollowupUpdated();
    return true;
  },

  async cancelFollowupReminder(id: string): Promise<boolean> {
    const hit = previewFollowups.find((f) => f.id === id);
    if (!hit) return false;
    hit.status = "cancelled";
    emitPreviewFollowupUpdated();
    return true;
  },

  async resolveFollowupLocation(id: string): Promise<FollowupTargetLocation | null> {
    const hit = previewFollowups.find((f) => f.id === id);
    if (!hit || !hit.message_id) return null;
    return {
      account_id: hit.account_id,
      folder_id: "f_qq_inbox",
      message_id: hit.message_id,
    };
  },

  async checkScheduledAndFollowupsNow(): Promise<void> {
    emitPreviewFollowupUpdated();
  },

  subscribeFollowupUpdated(handler: () => void): () => void {
    previewFollowupListeners.add(handler);
    return () => {
      previewFollowupListeners.delete(handler);
    };
  },

  subscribeFollowupDue(handler: (evt: FollowupDueEvent) => void): () => void {
    previewFollowupDueListeners.add(handler);
    return () => {
      previewFollowupDueListeners.delete(handler);
    };
  },

  async syncAccount(accountId: string): Promise<SyncSummary> {
    return {
      account_id: accountId,
      folders_synced: 1,
      messages_fetched: 0,
      filters_matched: 0,
      newly_fetched_inbox_ids: [],
      auto_created_folders: [],
      rolled_back_moves: [],
      merged_ghost_folders: 0,
      reset_role_overrides: [],
      diverged_folder_ids: [],
    };
  },

  async syncFolder(accountId: string, _folderId: string, includeSubfolders = false): Promise<SyncSummary> {
    return {
      account_id: accountId,
      folders_synced: includeSubfolders ? 2 : 1,
      messages_fetched: 0,
      filters_matched: 0,
      newly_fetched_inbox_ids: [],
      auto_created_folders: [],
      rolled_back_moves: [],
      merged_ghost_folders: 0,
      reset_role_overrides: [],
      diverged_folder_ids: [],
    };
  },

  async getFolderRoleOverrides(accountId: string): Promise<Array<{ role: "sent" | "drafts" | "trash" | "junk" | "archive" | "inbox" | "custom"; folder_id: string }>> {
    return previewRoleOverridesByAccount.get(accountId) ?? [];
  },

  async setFolderRoleOverrides(
    accountId: string,
    overrides: Array<{ role: "sent" | "drafts" | "trash" | "junk" | "archive" | "inbox" | "custom"; folder_id: string }>,
  ): Promise<Array<{ role: "sent" | "drafts" | "trash" | "junk" | "archive" | "inbox" | "custom"; folder_id: string }>> {
    const seenFolders = new Set<string>();
    for (const ov of overrides) {
      if (seenFolders.has(ov.folder_id)) {
        throw new Error("cannot assign the same folder to multiple special roles");
      }
      seenFolders.add(ov.folder_id);
    }
    previewRoleOverridesByAccount.set(accountId, overrides.map((o) => ({ ...o })));
    return overrides.map((o) => ({ ...o }));
  },

  async listFolderSyncDivergences(accountId?: string | null): Promise<FolderSyncDivergence[]> {
    const mode = getPreviewQueryParam("divergence");
    if (!mode || mode === "0" || previewResolvedDivergences.has("demo_inbox")) {
      return [];
    }
    if (accountId && accountId !== "demo_acc_1") {
      return [];
    }
    const now = Math.floor(Date.now() / 1000);
    return [
      {
        folder_id: "demo_inbox",
        account_id: "demo_acc_1",
        folder_display_name: "INBOX",
        folder_imap_name: "INBOX",
        kind: mode === "vanished" ? "folder_vanished" : mode === "mass" ? "mass_disappeared" : "server_empty",
        local_synced_count: 42,
        missing_count: 42,
        headers_only_count: 3,
        server_count: mode === "mass" ? 5 : 0,
        detected_at: now - 120,
        updated_at: now - 30,
      },
    ];
  },

  async previewDivergenceMerge(folderId: string): Promise<DivergenceMergePreview> {
    return {
      folder_id: folderId,
      total_missing_count: 42,
      uploadable_count: 39,
      uploadable_bytes: 18_432_000,
      headers_only_count: 3,
    };
  },

  async resolveFolderSyncDivergence(
    folderId: string,
    action: DivergenceResolutionAction,
  ): Promise<DivergenceResolutionReport> {
    previewResolvedDivergences.add(folderId);
    return {
      folder_id: folderId,
      action,
      resolved: true,
      processed_count: action === "merge_upload" ? 39 : 42,
      skipped_headers_only_count: action === "merge_upload" ? 3 : 0,
      deduplicated_count: 0,
      remaining_count: 0,
      quarantine_retention_days: 30,
      archive_account_id: action === "keep_local_archive" ? "local_preserved_archive" : null,
      archive_folder_id: action === "keep_local_archive" ? "local_preserved_inbox" : null,
      stopped_reason: null,
    };
  },

  async listAccountStatuses(): Promise<AccountConnectionStatus[]> {
    if (isPreviewEmptyMode()) return [];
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

  async scanEmailClients() {
    const step = getPreviewQueryParam("importStep");
    if (step === "not_found") {
      return [];
    }
    const isRunning = step === "running";
    const isExternalDemo = step === "external";
    return [
      {
        id: "imp_prof_demo_tb",
        client_kind: "thunderbird" as const,
        profile_name: "default-release",
        is_default: true,
        is_manual: false,
        client_running: isRunning,
        running_reason: isRunning ? "lock_file" : null,
        accounts: [
          {
            id: "imp_acc_demo_lf",
            source_kind: "local_folders" as const,
            display_name: "本地文件夹",
            email: null,
            storage_format: "mbox" as const,
            unsupported_format_label: null,
            folder_count: isExternalDemo ? 0 : 6,
            estimated_bytes: isExternalDemo ? 0 : 148 * 1024 * 1024,
            has_local_mail: !isExternalDemo,
            default_import_mail: !isExternalDemo,
            external_storage_required: isExternalDemo,
            external_storage_authorized: false,
            imap_settings: null,
          },
          {
            id: "imp_acc_demo_pop",
            source_kind: "pop3" as const,
            display_name: "archive-pop@example.com",
            email: "archive-pop@example.com",
            storage_format: "mbox" as const,
            unsupported_format_label: null,
            folder_count: 3,
            estimated_bytes: 42 * 1024 * 1024,
            has_local_mail: true,
            default_import_mail: true,
            external_storage_required: false,
            external_storage_authorized: false,
            imap_settings: null,
          },
          {
            id: "imp_acc_demo_imap",
            source_kind: "imap" as const,
            display_name: "Alice Lin",
            email: "alice@163.com",
            storage_format: "mbox" as const,
            unsupported_format_label: null,
            folder_count: 5,
            estimated_bytes: 86 * 1024 * 1024,
            has_local_mail: true,
            default_import_mail: false,
            external_storage_required: false,
            external_storage_authorized: false,
            imap_settings: {
              email: "alice@163.com",
              display_name: "Alice Lin",
              username: "alice@163.com",
              smtp_username: null,
              imap_host: "imap.163.com",
              imap_port: 993,
              imap_security: "implicit_tls" as const,
              smtp_host: "smtp.163.com",
              smtp_port: 465,
              smtp_security: "implicit_tls" as const,
              imap_auth_oauth: false,
              smtp_auth_oauth: false,
              requires_oauth_unsupported: false,
              needs_tls_choice: false,
              signature_text: "Best regards,\nAlice Lin",
              signature_html: null,
              external_signature_skipped: isExternalDemo,
              already_in_rustyfox: false,
            },
          },
          {
            id: "imp_acc_demo_ms",
            source_kind: "imap" as const,
            display_name: "Outlook Demo",
            email: "demo.ms@outlook.com",
            storage_format: "mbox" as const,
            unsupported_format_label: null,
            folder_count: 2,
            estimated_bytes: 24 * 1024 * 1024,
            has_local_mail: true,
            default_import_mail: false,
            external_storage_required: false,
            external_storage_authorized: false,
            imap_settings: {
              email: "demo.ms@outlook.com",
              display_name: "Outlook Demo",
              username: "demo.ms@outlook.com",
              smtp_username: null,
              imap_host: "outlook.office365.com",
              imap_port: 993,
              imap_security: "implicit_tls" as const,
              smtp_host: "smtp-mail.outlook.com",
              smtp_port: 587,
              smtp_security: "start_tls" as const,
              imap_auth_oauth: true,
              smtp_auth_oauth: true,
              requires_oauth_unsupported: true,
              needs_tls_choice: false,
              signature_text: "",
              signature_html: null,
              external_signature_skipped: false,
              already_in_rustyfox: false,
            },
          },
        ],
        contacts_count: 44,
        has_unsupported_legacy_contacts: false,
        warnings: isExternalDemo
          ? ["blocked_unsafe_storage_path", "blocked_unsafe_signature_path"]
          : [],
      },
      {
        id: "imp_prof_demo_bb",
        client_kind: "betterbird" as const,
        profile_name: "工作配置",
        is_default: false,
        is_manual: false,
        client_running: false,
        running_reason: null,
        accounts: [
          {
            id: "imp_acc_demo_bb_lf",
            source_kind: "local_folders" as const,
            display_name: "Local Folders",
            email: null,
            storage_format: "maildir" as const,
            unsupported_format_label: null,
            folder_count: 2,
            estimated_bytes: 18 * 1024 * 1024,
            has_local_mail: true,
            default_import_mail: true,
            external_storage_required: false,
            external_storage_authorized: false,
            imap_settings: null,
          },
        ],
        contacts_count: 12,
        has_unsupported_legacy_contacts: false,
        warnings: [],
      },
    ];
  },

  async inspectManualClientProfile(_sourceDir: string) {
    return this.scanEmailClients();
  },

  async authorizeExternalAccountStorage(
    profileId: string,
    accountId: string,
    _sourceDir: string,
  ) {
    const list = await this.scanEmailClients();
    const prof = list.find((p) => p.id === profileId) ?? list[0];
    return {
      ...prof,
      accounts: prof.accounts.map((a) =>
        a.id === accountId
          ? {
              ...a,
              folder_count: 4,
              estimated_bytes: 96 * 1024 * 1024,
              has_local_mail: true,
              default_import_mail: a.source_kind !== "imap",
              external_storage_authorized: true,
            }
          : a,
      ),
    };
  },

  async getClientImportState() {
    const step = getPreviewQueryParam("importStep");
    if (step === "progress") {
      return {
        phase: "running",
        profile_id: "imp_prof_demo_tb",
        progress: {
          phase: "mail",
          current_account: "Thunderbird · 本地文件夹",
          current_folder: "工作项目/2026合同",
          folders_touched: 6,
          imported_messages: 342,
          skipped_duplicates: 12,
          skipped_expunged: 8,
          failed_folders: 1,
          failed_messages: 2,
          contacts_added: 0,
          contacts_merged: 0,
          done: false,
          cancelled: false,
        },
        result: null,
      };
    }
    if (step === "result" || step === "result_failed_msgs" || step === "result_disk_full") {
      const isDiskFull = step === "result_disk_full";
      return {
        phase: "finished",
        profile_id: "imp_prof_demo_tb",
        progress: null,
        result: {
          cancelled: false,
          fatal_error: isDiskFull ? "disk_full" : null,
          imported_messages: isDiskFull ? 215 : 486,
          skipped_duplicates: 14,
          skipped_expunged: 9,
          folders_touched: isDiskFull ? 4 : 8,
          failed_folders: isDiskFull
            ? []
            : [
                {
                  folder_name: "旧归档/损坏记录",
                  reason: "invalid_mbox_header",
                },
              ],
          failed_messages: isDiskFull
            ? []
            : [
                {
                  folder_name: "工作项目/2026合同",
                  reason: "message_too_large",
                  count: 2,
                },
                {
                  folder_name: "收件箱",
                  reason: "unreadable_message_file",
                  count: 1,
                },
              ],
          failed_messages_count: isDiskFull ? 0 : 3,
          archives: [
            {
              archive_account_id: "archive_imp_demo1234567890ab",
              archive_name: "Thunderbird · 本地文件夹",
              folders_touched: isDiskFull ? 4 : 8,
              imported: isDiskFull ? 215 : 486,
              skipped_duplicates: 14,
              skipped_expunged: 9,
              failed_messages_count: isDiskFull ? 0 : 3,
              failed_messages: [],
              failed_folders: [],
            },
          ],
          contacts_added: isDiskFull ? 0 : 38,
          contacts_merged: isDiskFull ? 0 : 6,
          contacts_skipped: isDiskFull ? 0 : 4,
          pending_accounts: [
            {
              source_client: "thunderbird" as const,
              email: "alice@163.com",
              display_name: "Alice Lin",
              username: "alice@163.com",
              smtp_username: null,
              imap_host: "imap.163.com",
              imap_port: 993,
              imap_security: "implicit_tls" as const,
              smtp_host: "smtp.163.com",
              smtp_port: 465,
              smtp_security: "implicit_tls" as const,
              imap_auth_oauth: false,
              smtp_auth_oauth: false,
              requires_oauth_unsupported: false,
              needs_tls_choice: false,
              signature_text: "Best regards,\nAlice Lin",
              signature_html: null,
              external_signature_skipped: false,
              already_in_rustyfox: false,
            },
            {
              source_client: "thunderbird" as const,
              email: "ops@corp.example.com",
              display_name: "Ops Desk",
              username: "corp_ops",
              smtp_username: "corp_smtp_relay",
              imap_host: "mail.corp.example.com",
              imap_port: 143,
              imap_security: "plaintext" as const,
              smtp_host: "smtp.corp.example.com",
              smtp_port: 25,
              smtp_security: "plaintext" as const,
              imap_auth_oauth: false,
              smtp_auth_oauth: false,
              requires_oauth_unsupported: false,
              needs_tls_choice: true,
              signature_text: "",
              signature_html: null,
              external_signature_skipped: true,
              already_in_rustyfox: false,
            },
          ],
          already_added_emails: ["alex.chen@rustyfox.dev"],
          unsupported_oauth_emails: [],
        },
      };
    }
    return {
      phase: "idle",
      profile_id: null,
      progress: null,
      result: null,
    };
  },

  async clearClientImportResult(): Promise<boolean> {
    return true;
  },

  async getPreviewPendingPrefill() {
    const mode = getPreviewQueryParam("acctMode");
    if (mode === "prefill_smtp_diff") {
      return {
        source_client: "thunderbird" as const,
        email: "ops@corp.example.com",
        display_name: "Ops Desk",
        username: "corp_imap_user",
        smtp_username: "corp_smtp_relay",
        imap_host: "mail.corp.example.com",
        imap_port: 993,
        imap_security: "implicit_tls" as const,
        smtp_host: "smtp.corp.example.com",
        smtp_port: 465,
        smtp_security: "implicit_tls" as const,
        imap_auth_oauth: false,
        smtp_auth_oauth: false,
        requires_oauth_unsupported: false,
        needs_tls_choice: false,
        signature_text: "Best regards,\nOps Desk",
        signature_html: null,
        external_signature_skipped: true,
        already_in_rustyfox: false,
      };
    }
    if (mode === "prefill") {
      return {
        source_client: "thunderbird" as const,
        email: "alice@163.com",
        display_name: "Alice Lin",
        username: "alice_login",
        smtp_username: null,
        imap_host: "imap.163.com",
        imap_port: 993,
        imap_security: "implicit_tls" as const,
        smtp_host: "smtp.163.com",
        smtp_port: 465,
        smtp_security: "implicit_tls" as const,
        imap_auth_oauth: false,
        smtp_auth_oauth: false,
        requires_oauth_unsupported: false,
        needs_tls_choice: false,
        signature_text: "Best regards,\nAlice Lin\nEngineering Team",
        signature_html: null,
        external_signature_skipped: false,
        already_in_rustyfox: false,
      };
    }
    return null;
  },

  async checkClientImportDiskSpace(_profileId: string, importMailAccountIds: string[]) {
    const est = importMailAccountIds.length * 95 * 1024 * 1024;
    const required = est > 0 ? Math.round(est * 1.25) + 32 * 1024 * 1024 : 0;
    const shortMode = getPreviewQueryParam("importStep") === "disk_short";
    const available = shortMode ? 64 * 1024 * 1024 : 128 * 1024 * 1024 * 1024;
    const sufficient = available >= required;
    return {
      estimated_source_bytes: est,
      required_bytes: required,
      available_bytes: available,
      sufficient,
      shortfall_bytes: sufficient ? 0 : required - available,
    };
  },

  async startClientImport(_selection?: unknown) {
    return {
      cancelled: false,
      fatal_error: null,
      imported_messages: 486,
      skipped_duplicates: 14,
      skipped_expunged: 9,
      folders_touched: 8,
      failed_folders: [],
      failed_messages: [],
      failed_messages_count: 0,
      archives: [],
      contacts_added: 38,
      contacts_merged: 6,
      contacts_skipped: 0,
      pending_accounts: [
        {
          source_client: "thunderbird" as const,
          email: "alice@163.com",
          display_name: "Alice Lin",
          username: "alice@163.com",
          smtp_username: null,
          imap_host: "imap.163.com",
          imap_port: 993,
          imap_security: "implicit_tls" as const,
          smtp_host: "smtp.163.com",
          smtp_port: 465,
          smtp_security: "implicit_tls" as const,
          imap_auth_oauth: false,
          smtp_auth_oauth: false,
          requires_oauth_unsupported: false,
          needs_tls_choice: false,
          signature_text: "Best regards,\nAlice Lin",
          signature_html: null,
          external_signature_skipped: false,
          already_in_rustyfox: false,
        },
      ],
      already_added_emails: [],
      unsupported_oauth_emails: [],
    };
  },

  async cancelClientImport(): Promise<boolean> {
    return true;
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
    if (getPreviewQueryParam("previewErr") === "1") {
      throw new Error("IMAP 连接超时，无法从服务器拉取附件段（SECTION 2）");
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
    const out: Record<string, string> = {};
    for (const u of urls) {
      if (u.startsWith("https://cdn.example.com/")) {
        out[u] = PREVIEW_NORTHSTAR_LOGO_PNG;
      }
    }
    return out;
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
    const showConflict = getPreviewQueryParam("dataDirConflict") === "1";
    return {
      policy: previewPolicy,
      bearer_token: "rfx_9b4f21c8e7a04d1f8c3a9e6b2d4f1a0c9e8d7c6b5a4f3e2d1c0b9a8f7e6d5c4b",
      token_warning: null,
      endpoint: previewPolicy.server.http_bind,
      running: previewPolicy.server.http_enabled,
      mode_badge: modeBadge,
      policy_path: "%APPDATA%\\RustyFox\\mcp_policy.toml",
      data_dir_conflict: showConflict
        ? {
            active_path: "C:\\Users\\demo\\AppData\\Local\\dev.rustyfox.mail",
            alternate_path: "C:\\Users\\demo\\AppData\\Local\\RustyFox",
            persisted: true,
            active_messages: 42,
            active_accounts: 2,
            alternate_messages: 318,
            alternate_accounts: 1,
          }
        : null,
      stdio_config_json: JSON.stringify(
        { mcpServers: { rustyfox: { command: "rustyfox-mcp.exe", args: [] } } },
        null,
        2,
      ),
      mcp_client_configs: [
        {
          id: "claude_code",
          label_en: "Claude Code",
          label_zh: "Claude Code",
          target_file: "~/.claude.json (project: .mcp.json)",
          target_file_zh: "~/.claude.json（项目级：.mcp.json）",
          format: "json",
          snippet: JSON.stringify(
            { mcpServers: { rustyfox: { command: "rustyfox-mcp.exe", args: [] } } },
            null,
            2,
          ),
          doc_url: "https://code.claude.com/docs/en/mcp",
        },
        {
          id: "cursor",
          label_en: "Cursor",
          label_zh: "Cursor",
          target_file: "~/.cursor/mcp.json (project: .cursor/mcp.json)",
          target_file_zh: "~/.cursor/mcp.json（项目级：.cursor/mcp.json）",
          format: "json",
          snippet: JSON.stringify(
            { mcpServers: { rustyfox: { command: "rustyfox-mcp.exe", args: [] } } },
            null,
            2,
          ),
          doc_url: "https://cursor.com/docs/context/mcp",
        },
        {
          id: "gemini_cli",
          label_en: "Gemini CLI",
          label_zh: "Gemini CLI",
          target_file: "~/.gemini/settings.json (project: .gemini/settings.json)",
          target_file_zh: "~/.gemini/settings.json（项目级：.gemini/settings.json）",
          format: "json",
          snippet: JSON.stringify(
            { mcpServers: { rustyfox: { command: "rustyfox-mcp.exe", args: [] } } },
            null,
            2,
          ),
          doc_url: "https://geminicli.com/docs/tools/mcp-server/",
        },
        {
          id: "antigravity",
          label_en: "Google Antigravity",
          label_zh: "Google Antigravity",
          target_file: "~/.gemini/config/mcp_config.json",
          target_file_zh: "~/.gemini/config/mcp_config.json",
          format: "json",
          snippet: JSON.stringify(
            { mcpServers: { rustyfox: { command: "rustyfox-mcp.exe", args: [] } } },
            null,
            2,
          ),
          doc_url: "https://antigravity.google/docs/mcp",
        },
        {
          id: "windsurf",
          label_en: "Windsurf / Devin",
          label_zh: "Windsurf / Devin",
          target_file: "~/.config/devin/mcp_config.json (older Windsurf Cascade: see client documentation)",
          target_file_zh: "~/.config/devin/mcp_config.json（旧版 Windsurf Cascade 请见该客户端文档）",
          format: "json",
          snippet: JSON.stringify(
            { mcpServers: { rustyfox: { command: "rustyfox-mcp.exe", args: [] } } },
            null,
            2,
          ),
          doc_url: "https://docs.windsurf.com/windsurf/cascade/mcp",
        },
        {
          id: "vscode_copilot",
          label_en: "VS Code / GitHub Copilot",
          label_zh: "VS Code / GitHub Copilot",
          target_file: "~/.copilot/mcp-config.json (workspace: .mcp.json; legacy Local harness: .vscode/mcp.json)",
          target_file_zh: "~/.copilot/mcp-config.json（工作区：.mcp.json；旧版 Local 模式：.vscode/mcp.json）",
          format: "json",
          snippet: JSON.stringify(
            {
              mcpServers: {
                rustyfox: { type: "stdio", command: "rustyfox-mcp.exe", args: [], tools: ["*"] },
              },
            },
            null,
            2,
          ),
          doc_url: "https://code.visualstudio.com/docs/agents/reference/mcp-configuration",
        },
        {
          id: "codex",
          label_en: "OpenAI Codex",
          label_zh: "OpenAI Codex",
          target_file: "~/.codex/config.toml (project: .codex/config.toml)",
          target_file_zh: "~/.codex/config.toml（项目级：.codex/config.toml）",
          format: "toml",
          snippet: "[mcp_servers.rustyfox]\ncommand = \"rustyfox-mcp.exe\"\nargs = []\n",
          doc_url: "https://developers.openai.com/codex/mcp",
        },
        {
          id: "opencode",
          label_en: "OpenCode",
          label_zh: "OpenCode",
          target_file: "~/.config/opencode/opencode.json (or opencode.jsonc)",
          target_file_zh: "~/.config/opencode/opencode.json（或 opencode.jsonc）",
          format: "json",
          snippet: JSON.stringify(
            { mcp: { servers: { rustyfox: { type: "local", command: ["rustyfox-mcp.exe"] } } } },
            null,
            2,
          ),
          doc_url: "https://opencode.ai/docs/mcp-servers/",
        },
        {
          id: "goose",
          label_en: "Goose",
          label_zh: "Goose",
          target_file: "%APPDATA%\\Block\\goose\\config\\config.yaml (macOS/Linux: ~/.config/goose/config.yaml)",
          target_file_zh: "%APPDATA%\\Block\\goose\\config\\config.yaml（macOS/Linux：~/.config/goose/config.yaml）",
          format: "yaml",
          snippet:
            "extensions:\n  rustyfox:\n    name: RustyFox\n    enabled: true\n    type: stdio\n    cmd: \"rustyfox-mcp.exe\"\n    args: []\n",
          doc_url: "https://github.com/block/goose/blob/main/documentation/docs/guides/config-files.md",
        },
      ],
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

  async listSkillTargets(): Promise<import("./types").SkillTargetStatus[]> {
    const allStates = getPreviewQueryParam("skillStates") === "all";
    return [
      {
        target_id: "shared_agents",
        title_en: "Shared Agent Skills Standard",
        title_zh: "通用 Agent Skills 标准目录",
        display_dir: "~/.agents/skills/rustyfox/",
        resolved_path: "C:\\Users\\demo\\.agents\\skills\\rustyfox",
        doc_url: "https://developers.openai.com/codex/skills",
        verified_date: "2026-12-31",
        detected: true,
        detected_agents: ["Codex", "Cursor", "GitHub Copilot / VS Code"],
        covered_agents: [
          "Codex",
          "Gemini CLI",
          "Cursor",
          "GitHub Copilot / VS Code",
          "OpenCode",
          "Goose",
          "Pi",
        ],
        state: allStates ? "up_to_date" : "not_installed",
        installed_version: allStates ? "0.4.0" : null,
        bundled_version: "0.4.2",
      },
      {
        target_id: "claude_code",
        title_en: "Claude Code",
        title_zh: "Claude Code",
        display_dir: "~/.claude/skills/rustyfox/",
        resolved_path: "C:\\Users\\demo\\.claude\\skills\\rustyfox",
        doc_url: "https://code.claude.com/docs/en/skills",
        verified_date: "2026-12-31",
        detected: true,
        detected_agents: ["Claude Code"],
        covered_agents: ["Claude Code"],
        state: allStates ? "update_available" : "up_to_date",
        installed_version: allStates ? "0.3.1" : "0.4.0",
        bundled_version: "0.4.2",
      },
      {
        target_id: "antigravity",
        title_en: "Google Antigravity",
        title_zh: "Google Antigravity",
        display_dir: "~/.gemini/config/skills/rustyfox/",
        resolved_path: "C:\\Users\\demo\\.gemini\\config\\skills\\rustyfox",
        doc_url: "https://antigravity.google/docs/skills",
        verified_date: "2026-12-31",
        detected: allStates,
        detected_agents: allStates ? ["Antigravity"] : [],
        covered_agents: ["Antigravity"],
        state: allStates ? "user_modified" : "not_installed",
        installed_version: allStates ? "0.4.0" : null,
        bundled_version: "0.4.2",
      },
      {
        target_id: "windsurf",
        title_en: "Windsurf (Cascade)",
        title_zh: "Windsurf (Cascade)",
        display_dir: "~/.codeium/windsurf/skills/rustyfox/",
        resolved_path: "C:\\Users\\demo\\.codeium\\windsurf\\skills\\rustyfox",
        doc_url: "https://docs.windsurf.com/windsurf/cascade/skills",
        verified_date: "2026-12-31",
        detected: false,
        detected_agents: [],
        covered_agents: ["Windsurf"],
        state: "not_installed",
        installed_version: null,
        bundled_version: "0.4.2",
      },
    ];
  },

  async installSkillTargets(
    targetIds: string[],
    _force = false,
  ): Promise<import("./types").SkillInstallOutcome[]> {
    return targetIds.map((id) => ({
      target_id: id,
      installed_path: `C:\\Users\\demo\\skills\\${id}\\SKILL.md`,
      state: "up_to_date",
      skipped_conflict: false,
    }));
  },

  async uninstallSkillTarget(_targetId: string): Promise<boolean> {
    return true;
  },

  async exportSkillToDir(destDir: string, _force = false): Promise<string> {
    return `${destDir}\\rustyfox\\SKILL.md`;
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
    include_separator?: boolean | null;
    sanitize_strict?: boolean | null;
  }): Promise<Signature> {
    const { localSanitizeSignatureHtml } = await import("./utils/signatures");
    const sanitized = localSanitizeSignatureHtml(input.html_body);
    const existing = input.id
      ? previewNamedSignatures.find((s) => s.id === input.id)
      : undefined;
    const sig: Signature = {
      id: input.id || `sig_${Date.now()}`,
      name: input.name.trim() || "未命名签名",
      account_id: input.account_id || null,
      html_body: sanitized.html_body,
      text_body: sanitized.text_body || input.text_body,
      is_default_new: Boolean(input.is_default_new),
      is_default_reply: Boolean(input.is_default_reply),
      include_separator:
        input.include_separator ?? existing?.include_separator ?? false,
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

  async sanitizeSignatureHtml(rawHtml: string): Promise<SanitizedSignatureResult> {
    const { localSanitizeSignatureHtml } = await import("./utils/signatures");
    return localSanitizeSignatureHtml(rawHtml);
  },

  async validateSignatureImage(dataUri: string): Promise<string> {
    const trimmed = dataUri.trim();
    if (!/^data:image\/(?:png|jpeg|jpg|gif|webp|bmp);base64,/i.test(trimmed)) {
      throw new Error("Only PNG, JPEG, GIF, WebP, or BMP raster images are supported");
    }
    return trimmed;
  },

  async importSignatureHtmlFile(_path: string): Promise<SanitizedSignatureResult> {
    return {
      html_body: PREVIEW_BUSINESS_SIG_HTML,
      text_body:
        "Lin Chen · 林晨\nPrincipal Systems Engineer · Northstar Process Ltd.\nTel: +1 555-0142 | northstar.example.com",
      missing_image_count: 0,
      warnings: [],
    };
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

  async pickPath(
    kind: "mbox-file" | "folder" | "save-mbox" | "vcf-file" | "save-vcf" | "html-file",
  ): Promise<string | null> {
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

  async setTaskbarBadgeMode(_mode: "count" | "dot" | "off"): Promise<void> {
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
    return {
      account_id: accountId,
      folders_synced: 1,
      messages_fetched: 0,
      filters_matched: 0,
      newly_fetched_inbox_ids: [],
      auto_created_folders: [],
      rolled_back_moves: [],
      merged_ghost_folders: 0,
      reset_role_overrides: [],
      diverged_folder_ids: [],
    };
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

  async fetchMessageCalendarInvite(
    messageId: string,
    _partIndex: number,
  ): Promise<CalendarInviteCardState | null> {
    const item = previewDetails[messageId];
    return item?.calendar_invite ?? null;
  },

  async openCalendarInviteWithSystemApp(messageId: string): Promise<string> {
    return `%LOCALAPPDATA%\\RustyFox\\AttachmentCache\\${messageId}\\cal\\invite.ics`;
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

function buildPreviewCalendarScenario(scenario: string | null): {
  subject: string;
  fromName: string;
  fromAddr: string;
  senderAuth: "pass" | "fail" | "unverifiable";
  bodyText: string;
  bodyHtml: string;
  invite: CalendarInviteCardState;
} | null {
  if (!scenario) return null;
  const baseAttendees = [
    { name: "Sam", email: "demo@rustyfox.local", role: "required" as const, partstat: "accepted" as const },
    { name: "陈工", email: "chen@team.example.org", role: "required" as const, partstat: "needs_action" as const },
    { name: "赵明", email: "zhao@team.example.org", role: "optional" as const, partstat: "tentative" as const },
    { name: "王敏", email: "wang@team.example.org", role: "required" as const, partstat: "accepted" as const },
    { name: "李强", email: "li@team.example.org", role: "optional" as const, partstat: "needs_action" as const },
    { name: "周洁", email: "zhou@team.example.org", role: "optional" as const, partstat: "accepted" as const },
  ];
  const baseEvent = {
    uid: "preview-cal-01@team.example.org",
    method: "request" as const,
    status: "confirmed" as const,
    sequence: 0,
    dtstamp_ts: 1_798_880_000,
    summary: "Q1 客户端架构与阅读体验评审",
    start: {
      wall: "2027-01-12T14:00:00",
      is_date: false,
      is_floating: false,
      is_utc: false,
      tzid: "Asia/Shanghai",
      resolved_iana: "Asia/Shanghai",
      utc_offset_secs: 8 * 3600,
      utc_ts: 1_799_733_600,
      timezone_unrecognized: false,
    },
    end: {
      wall: "2027-01-12T15:00:00",
      is_date: false,
      is_floating: false,
      is_utc: false,
      tzid: "Asia/Shanghai",
      resolved_iana: "Asia/Shanghai",
      utc_offset_secs: 8 * 3600,
      utc_ts: 1_799_737_200,
      timezone_unrecognized: false,
    },
    location: "线上会议室 · Microsoft Teams",
    join_link: {
      url: "https://teams.microsoft.com/l/meetup-join/example-preview-sync",
      domain: "teams.microsoft.com",
      is_known_provider: true,
      provider: "teams",
    },
    organizer: { name: "林薇", email: "lin.wei@team.example.org" },
    attendees: baseAttendees,
    total_attendees: baseAttendees.length,
    override_occurrences_count: 0,
    additional_events_count: 0,
    open_filename: "invite.ics",
  };

  switch (scenario) {
    case "invite":
    case "stacked":
      return {
        subject: "邀请：Q1 客户端架构与阅读体验评审",
        fromName: "林薇 · 产品组",
        fromAddr: "lin.wei@team.example.org",
        senderAuth: "pass",
        bodyText: "各位好，请准时参加周二下午的架构评审会，议程详见邮件正文。",
        bodyHtml: "<p>各位好，</p><p>请准时参加周二下午的 <strong>Q1 客户端架构与阅读体验评审</strong>，主要议题包括阅读窗格布局、本地搜索性能与 MCP 权限模型。</p>",
        invite: {
          state: "ready",
          event: baseEvent,
          blocked_auth_failed: false,
          blocked_junk_folder: false,
        },
      };
    case "recurring":
      return {
        subject: "邀请：研发周例会（每周二、四）",
        fromName: "林薇 · 产品组",
        fromAddr: "lin.wei@team.example.org",
        senderAuth: "pass",
        bodyText: "研发双周同步例会，每周二与周四上午同步进展与阻塞项。",
        bodyHtml: "<p>研发例会固定在每周二、周四召开，持续 12 次。请会前更新各自模块的进度看板。</p>",
        invite: {
          state: "ready",
          event: {
            ...baseEvent,
            summary: "研发周例会 · 进度与阻塞同步",
            location: "飞书视频会议",
            join_link: {
              url: "https://vc.feishu.cn/j/100200300",
              domain: "vc.feishu.cn",
              is_known_provider: true,
              provider: "feishu",
            },
            recurrence: {
              freq: "weekly",
              interval: 1,
              by_day: ["TU", "TH"],
              by_month_day: [],
              by_month: [],
              count: 12,
              is_complex: false,
            },
            override_occurrences_count: 1,
          },
          blocked_auth_failed: false,
          blocked_junk_folder: false,
        },
      };
    case "recurring_ongoing":
      return {
        subject: "邀请：跨组每周站会（持续进行中）",
        fromName: "林薇 · 产品组",
        fromAddr: "lin.wei@team.example.org",
        senderAuth: "pass",
        bodyText: "上月启动的每周二例会，无截止日期，持续进行中。",
        bodyHtml: "<p>本例会自上月启动，每周二固定召开，暂无截止日期；近期调整了其中一次场次时间。</p>",
        invite: {
          state: "ready",
          event: {
            ...baseEvent,
            summary: "跨组每周站会 · 持续同步",
            start: {
              wall: "2026-12-08T14:00:00",
              is_date: false,
              is_floating: false,
              is_utc: false,
              tzid: "Asia/Shanghai",
              resolved_iana: "Asia/Shanghai",
              utc_offset_secs: 8 * 3600,
              utc_ts: 1_796_709_600,
              timezone_unrecognized: false,
            },
            end: {
              wall: "2026-12-08T15:00:00",
              is_date: false,
              is_floating: false,
              is_utc: false,
              tzid: "Asia/Shanghai",
              resolved_iana: "Asia/Shanghai",
              utc_offset_secs: 8 * 3600,
              utc_ts: 1_796_713_200,
              timezone_unrecognized: false,
            },
            location: "腾讯会议线上房间",
            join_link: {
              url: "https://meeting.tencent.com/dm/demoStandup01",
              domain: "meeting.tencent.com",
              is_known_provider: true,
              provider: "tencent",
            },
            recurrence: {
              freq: "weekly",
              interval: 1,
              by_day: ["TU"],
              by_month_day: [],
              by_month: [],
              is_complex: false,
            },
            override_occurrences_count: 1,
          },
          blocked_auth_failed: false,
          blocked_junk_folder: false,
        },
      };
    case "allday":
      return {
        subject: "日程：2027 年度技术峰会（全天）",
        fromName: "会务组",
        fromAddr: "events@conf.example.org",
        senderAuth: "pass",
        bodyText: "年度技术峰会连续三天全天举办，日程表见正文。",
        bodyHtml: "<p>欢迎参加 <strong>2027 年度技术峰会</strong>，签到将于首日 08:30 开始。</p>",
        invite: {
          state: "ready",
          event: {
            ...baseEvent,
            method: "publish",
            summary: "2027 年度技术峰会",
            start: {
              wall: "2027-01-18",
              is_date: true,
              is_floating: false,
              is_utc: false,
              timezone_unrecognized: false,
            },
            end: {
              wall: "2027-01-21",
              is_date: true,
              is_floating: false,
              is_utc: false,
              timezone_unrecognized: false,
            },
            all_day_inclusive_end_date: "2027-01-20",
            location: "示例国际会议中心 A 厅",
            join_link: {
              url: "https://portal.conf.example.org/schedule",
              domain: "portal.conf.example.org",
              is_known_provider: false,
            },
            organizer: { name: "会务组", email: "events@conf.example.org" },
            attendees: baseAttendees.slice(0, 2),
            total_attendees: 2,
          },
          blocked_auth_failed: false,
          blocked_junk_folder: false,
        },
      };
    case "cancelled":
      return {
        subject: "已取消：供应商接口联调会",
        fromName: "林薇 · 产品组",
        fromAddr: "lin.wei@team.example.org",
        senderAuth: "pass",
        bodyText: "因测试环境维护，本次联调会已取消，改期后另行发送邀请。",
        bodyHtml: "<p>因测试环境临时维护，本次供应商接口联调会已取消，改期后将重新发送日程邀请。</p>",
        invite: {
          state: "ready",
          event: {
            ...baseEvent,
            method: "cancel",
            status: "cancelled",
            sequence: 2,
            summary: "供应商接口联调会",
            recurrence_id: "utc:1799733600",
          },
          blocked_auth_failed: false,
          blocked_junk_folder: false,
        },
      };
    case "updated":
      return {
        subject: "邀请：Q1 客户端架构与阅读体验评审（旧版本）",
        fromName: "林薇 · 产品组",
        fromAddr: "lin.wei@team.example.org",
        senderAuth: "pass",
        bodyText: "原定周二下午的架构评审会邀请（后续已发送改期邮件）。",
        bodyHtml: "<p>原定周二下午的架构评审会，若时间有调整请以最新邮件为准。</p>",
        invite: {
          state: "ready",
          event: {
            ...baseEvent,
            additional_events_count: 2,
            superseded_by: {
              message_id: "demo_m2",
              kind: "updated",
              subject: "已更新：Q1 客户端架构与阅读体验评审（改至周三）",
              date_ts: 1_798_900_000,
            },
          },
          blocked_auth_failed: false,
          blocked_junk_folder: false,
        },
      };
    case "auth_failed":
      return {
        subject: "邀请：紧急财务对账线上会议",
        fromName: "财务审核",
        fromAddr: "billing@unverified.example.org",
        senderAuth: "fail",
        bodyText: "请立即点击会议链接加入对账会议。",
        bodyHtml: "<p>请尽快加入线上会议核对账户信息。</p>",
        invite: {
          state: "ready",
          event: {
            ...baseEvent,
            summary: "紧急财务对账线上会议",
            organizer: { name: "财务审核", email: "billing@unverified.example.org" },
            join_link: {
              url: "https://zoom.us/j/999000111",
              domain: "zoom.us",
              is_known_provider: true,
              provider: "zoom",
            },
          },
          blocked_auth_failed: true,
          blocked_junk_folder: false,
        },
      };
    default:
      return null;
  }
}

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
