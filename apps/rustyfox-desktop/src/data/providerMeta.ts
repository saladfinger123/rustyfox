import type { I18nKey, ResolvedLanguage } from "../i18n";

export type ProviderSecretKind =
  | "auth_code"
  | "app_password"
  | "password_or_app"
  | "oauth_unsupported";

export interface ProviderUiMeta {
  imapHost: string;
  quickDomain?: string;
  secretKind: ProviderSecretKind;
  passwordLabelKey: I18nKey;
  stepsKey: I18nKey;
  notWebPassword: boolean;
  /** Official HTTPS help URL verified live (HTTP 200). Omitted when unverified. */
  helpUrl?: string | { zh: string; en: string };
}

export interface QuickProviderItem {
  id: string;
  imapHost: string | null;
  domain: string | null;
  labelKey: I18nKey;
}

/**
 * Common provider shortcuts shown on Step 1 of Add Account.
 * Strict IMAP+SMTP presets only; never includes Tencent Exmail or POP3.
 */
export const QUICK_PROVIDERS: QuickProviderItem[] = [
  { id: "qq", imapHost: "imap.qq.com", domain: "qq.com", labelKey: "acct.quickQq" },
  { id: "163", imapHost: "imap.163.com", domain: "163.com", labelKey: "acct.quick163" },
  { id: "126", imapHost: "imap.126.com", domain: "126.com", labelKey: "acct.quick126" },
  { id: "gmail", imapHost: "imap.gmail.com", domain: "gmail.com", labelKey: "acct.quickGmail" },
  { id: "icloud", imapHost: "imap.mail.me.com", domain: "icloud.com", labelKey: "acct.quickIcloud" },
  { id: "outlook", imapHost: "outlook.office365.com", domain: "outlook.com", labelKey: "acct.quickOutlook" },
  { id: "other", imapHost: null, domain: null, labelKey: "acct.quickOther" },
];

const NETEASE_HELP_URL =
  "https://help.mail.163.com/faqDetail.do?code=d7a5dc8471cd0c0e8b4b8f4f8e49998b374173cfe9171305fa1ce630d7f67ac2a5feb28b66796d3b";

/**
 * Provider-specific guidance & verified official HTTPS help links, keyed strictly by imap_host.
 * Every helpUrl here has been directly fetched and verified (HTTP 200) against the official site.
 * Providers without a verified dedicated IMAP/auth-code help URL intentionally omit helpUrl.
 */
export const PROVIDER_UI_META: Record<string, ProviderUiMeta> = {
  "imap.qq.com": {
    imapHost: "imap.qq.com",
    quickDomain: "qq.com",
    secretKind: "auth_code",
    passwordLabelKey: "acct.pwLabel.qq",
    stepsKey: "acct.guideSteps.qq",
    notWebPassword: true,
    helpUrl: "https://service.mail.qq.com/detail/123/141",
  },
  "imap.163.com": {
    imapHost: "imap.163.com",
    quickDomain: "163.com",
    secretKind: "auth_code",
    passwordLabelKey: "acct.pwLabel.163",
    stepsKey: "acct.guideSteps.netease",
    notWebPassword: true,
    helpUrl: NETEASE_HELP_URL,
  },
  "imap.126.com": {
    imapHost: "imap.126.com",
    quickDomain: "126.com",
    secretKind: "auth_code",
    passwordLabelKey: "acct.pwLabel.126",
    stepsKey: "acct.guideSteps.netease",
    notWebPassword: true,
    helpUrl: NETEASE_HELP_URL,
  },
  "imap.vip.163.com": {
    imapHost: "imap.vip.163.com",
    secretKind: "auth_code",
    passwordLabelKey: "acct.pwLabel.vip163",
    stepsKey: "acct.guideSteps.netease",
    notWebPassword: true,
    helpUrl: NETEASE_HELP_URL,
  },
  "imap.yeah.net": {
    imapHost: "imap.yeah.net",
    secretKind: "auth_code",
    passwordLabelKey: "acct.pwLabel.yeah",
    stepsKey: "acct.guideSteps.netease",
    notWebPassword: true,
    helpUrl: NETEASE_HELP_URL,
  },
  "imap.139.com": {
    imapHost: "imap.139.com",
    secretKind: "auth_code",
    passwordLabelKey: "acct.pwLabel.139",
    stepsKey: "acct.guideSteps.139",
    notWebPassword: true,
  },
  "imap.189.cn": {
    imapHost: "imap.189.cn",
    secretKind: "auth_code",
    passwordLabelKey: "acct.pwLabel.189",
    stepsKey: "acct.guideSteps.189",
    notWebPassword: true,
  },
  "imap.aliyun.com": {
    imapHost: "imap.aliyun.com",
    secretKind: "password_or_app",
    passwordLabelKey: "acct.pwLabel.aliyun",
    stepsKey: "acct.guideSteps.aliyun",
    notWebPassword: false,
  },
  "imap.sina.com": {
    imapHost: "imap.sina.com",
    secretKind: "auth_code",
    passwordLabelKey: "acct.pwLabel.sina",
    stepsKey: "acct.guideSteps.sina",
    notWebPassword: true,
  },
  "imap.gmail.com": {
    imapHost: "imap.gmail.com",
    quickDomain: "gmail.com",
    secretKind: "app_password",
    passwordLabelKey: "acct.pwLabel.gmail",
    stepsKey: "acct.guideSteps.gmail",
    notWebPassword: true,
    helpUrl: "https://support.google.com/accounts/answer/185833",
  },
  "imap.mail.me.com": {
    imapHost: "imap.mail.me.com",
    quickDomain: "icloud.com",
    secretKind: "app_password",
    passwordLabelKey: "acct.pwLabel.icloud",
    stepsKey: "acct.guideSteps.icloud",
    notWebPassword: true,
    helpUrl: {
      zh: "https://support.apple.com/zh-cn/102654",
      en: "https://support.apple.com/en-us/102654",
    },
  },
  "imap.mail.yahoo.com": {
    imapHost: "imap.mail.yahoo.com",
    secretKind: "app_password",
    passwordLabelKey: "acct.pwLabel.yahoo",
    stepsKey: "acct.guideSteps.yahoo",
    notWebPassword: true,
    helpUrl: "https://help.yahoo.com/kb/SLN15241.html",
  },
  "imap.fastmail.com": {
    imapHost: "imap.fastmail.com",
    secretKind: "app_password",
    passwordLabelKey: "acct.pwLabel.fastmail",
    stepsKey: "acct.guideSteps.fastmail",
    notWebPassword: true,
    helpUrl: "https://www.fastmail.com/help/articles/360058752854/",
  },
  "imap.zoho.com": {
    imapHost: "imap.zoho.com",
    secretKind: "password_or_app",
    passwordLabelKey: "acct.pwLabel.zoho",
    stepsKey: "acct.guideSteps.zoho",
    notWebPassword: false,
    helpUrl: "https://www.zoho.com/mail/help/imap-access.html",
  },
  "imap.zoho.com.cn": {
    imapHost: "imap.zoho.com.cn",
    secretKind: "password_or_app",
    passwordLabelKey: "acct.pwLabel.zohoCn",
    stepsKey: "acct.guideSteps.zohoCn",
    notWebPassword: false,
    helpUrl: "https://www.zoho.com.cn/mail/help/imap-access.html",
  },
  "imap.sohu.com": {
    imapHost: "imap.sohu.com",
    secretKind: "password_or_app",
    passwordLabelKey: "acct.pwLabel.sohu",
    stepsKey: "acct.guideSteps.sohu",
    notWebPassword: false,
  },
  "outlook.office365.com": {
    imapHost: "outlook.office365.com",
    quickDomain: "outlook.com",
    secretKind: "oauth_unsupported",
    passwordLabelKey: "acct.pwLabel.generic",
    stepsKey: "acct.oauthPersonalNotice",
    notWebPassword: false,
    helpUrl:
      "https://support.microsoft.com/en-us/office/modern-authentication-methods-now-needed-to-continue-syncing-outlook-email-in-non-microsoft-email-apps-c5d65390-9676-4763-b41f-d7986499a90d",
  },
};

export function getProviderUiMeta(imapHost?: string | null): ProviderUiMeta | null {
  if (!imapHost) return null;
  return PROVIDER_UI_META[imapHost.trim().toLowerCase()] ?? null;
}

export function resolveProviderHelpUrl(
  meta: ProviderUiMeta | null,
  lang: ResolvedLanguage,
): string | null {
  if (!meta?.helpUrl) return null;
  if (typeof meta.helpUrl === "string") return meta.helpUrl;
  return lang === "zh-CN" ? meta.helpUrl.zh : meta.helpUrl.en;
}

/**
 * Checks whether an email address has a syntactically complete domain (local@host.tld with >=2-char TLD)
 * purely locally, without triggering any network probe.
 */
export function hasCompleteEmailDomain(raw: string): boolean {
  const trimmed = raw.trim();
  const atIdx = trimmed.indexOf("@");
  if (atIdx <= 0 || atIdx !== trimmed.lastIndexOf("@")) return false;
  const local = trimmed.slice(0, atIdx);
  const domain = trimmed.slice(atIdx + 1);
  if (!local || /\s/.test(trimmed)) return false;
  const parts = domain.split(".");
  if (parts.length < 2) return false;
  if (parts.some((p) => p.length === 0)) return false;
  const tld = parts[parts.length - 1];
  return /^[a-z0-9-]{2,}$/i.test(tld);
}

/**
 * Applies a selected quick-pick domain to the current email input:
 * - If a local prefix already exists (e.g. "alice" or "alice@qq.com"), returns "alice@<domain>".
 * - If no local prefix exists, returns null so the caller can remember the pending domain suffix.
 */
export function applyQuickDomainToEmail(currentEmail: string, domain: string): string | null {
  const trimmed = currentEmail.trim();
  if (!trimmed) return null;
  const atIdx = trimmed.indexOf("@");
  const local = (atIdx === -1 ? trimmed : trimmed.slice(0, atIdx)).trim();
  if (!local) return null;
  return `${local}@${domain}`;
}

export type AccountErrorCategory = "auth" | "server" | "general";

export interface ClassifiedAccountError {
  category: AccountErrorCategory;
  summaryKey: I18nKey;
  rawError: string;
  shouldExpandServer: boolean;
}

const AUTH_ERROR_RE =
  /imap protocol error:\s*login failed:\s*no\b|login failed:\s*no\s*\(|authenticationfailed|authentication\s*(failed|rejected|error)|auth\s*(failed|rejected|error)|invalid\s*(credentials|password|login|username)|bad\s*credentials|\b535\b|unsafe\s*login|application-specific\s*password|app\s*password|授权码|密码错误|认证失败|用户名或密码|身份验证失败/i;

const SERVER_TRANSPORT_RE =
  /\bio error:|tls error:|invalid server name|connection\s*lost|connection\s*refused|connection\s*reset|timed?\s*out|timeout|dns|resolve|lookup|nodename|getaddrinfo|tls|ssl|certificate|handshake|unreachable|broken\s*pipe|unexpected\s*eof|connect\s*failed|could\s*not\s*connect|smtp server host is empty|未能自动识别|无法自动识别|连接超时|无法连接|证书|端口/i;

/**
 * Conservative error classifier aligned with real backend `ImapError` / `SmtpError` strings.
 * Checks explicit server authentication rejections (`login failed: No(`, `AUTHENTICATIONFAILED`,
 * `535`, etc.) BEFORE broad transport keywords (`tls`/`ssl`/`dns`) so rejection messages that
 * mention TLS/SSL/DNS are still treated as credential/auth-code issues, while transport failures
 * like `"io error: login failed: connection lost"` or `"io error: IMAP LOGIN timed out"` never
 * match `AUTH_ERROR_RE` and remain classified as `"server"`. Falls back to `"general"` when uncertain.
 */
export function classifyAccountError(
  rawError: string,
  context: {
    stage: "discovering" | "verifying" | "saving" | "test";
    isSmtpFailure?: boolean;
    isPreset?: boolean;
  },
): ClassifiedAccountError {
  const raw = rawError.trim();

  if (context.stage === "discovering") {
    return {
      category: "server",
      summaryKey: "acct.errDiscoveryFriendly",
      rawError: raw,
      shouldExpandServer: true,
    };
  }

  if (AUTH_ERROR_RE.test(raw)) {
    return {
      category: "auth",
      summaryKey: context.isSmtpFailure
        ? "acct.errSmtpAuthFriendly"
        : context.isPreset
          ? "acct.errAuthPresetFriendly"
          : "acct.errAuthGenericFriendly",
      rawError: raw,
      shouldExpandServer: Boolean(context.isSmtpFailure || !context.isPreset),
    };
  }

  if (SERVER_TRANSPORT_RE.test(raw)) {
    return {
      category: "server",
      summaryKey: context.isSmtpFailure ? "acct.errSmtpServerFriendly" : "acct.errServerFriendly",
      rawError: raw,
      shouldExpandServer: true,
    };
  }

  if (context.isSmtpFailure) {
    return {
      category: "server",
      summaryKey: "acct.errSmtpGeneralFriendly",
      rawError: raw,
      shouldExpandServer: true,
    };
  }

  return {
    category: "general",
    summaryKey: "acct.errGeneralFriendly",
    rawError: raw,
    shouldExpandServer: false,
  };
}
