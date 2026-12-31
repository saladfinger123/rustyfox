import { isTauriRuntime } from "../api";
import { translate } from "../i18n";
import type { ResolvedLanguage, ShortcutScheme } from "../types";

export const PAGE_SIZE = 100;

function normalizeFullwidthAscii(s: string): string {
  let out = "";
  for (const ch of s) {
    const cp = ch.codePointAt(0) ?? 0;
    if (
      (cp >= 0xff10 && cp <= 0xff19) ||
      (cp >= 0xff21 && cp <= 0xff3a) ||
      (cp >= 0xff41 && cp <= 0xff5a)
    ) {
      out += String.fromCodePoint(cp - 0xfee0);
    } else if (cp === 0xff0d) {
      out += "-";
    } else if (cp === 0xff3f) {
      out += "_";
    } else {
      out += ch;
    }
  }
  return out;
}

export function extractHighlightTerms(rawQuery: string): string[] {
  const normalized = normalizeFullwidthAscii(rawQuery);
  const terms: string[] = [];

  // Also highlight quoted or plain subject:/filename: values when present
  const valueOpRe =
    /(?:^|\s)(?:subject|filename)[:：](?:"((?:\\.|[^"\\])*)"|([^\s]+))/gi;
  let vm: RegExpExecArray | null;
  while ((vm = valueOpRe.exec(normalized)) !== null) {
    const rawVal = (vm[1] ?? vm[2] ?? "").replace(/\\(["\\])/g, "$1").trim();
    if (rawVal) terms.push(rawVal);
  }

  const cleaned = normalized
    .replace(
      /(?:^|\s)-?(?:from|to|cc|subject|folder|label|after|before|has|is|filename|filetype|larger|smaller)[:：](?:"(?:\\.|[^"\\])*"|\S*)/gi,
      " ",
    )
    .replace(/(?:^|\s)-(?:"(?:\\.|[^"\\])*"|\S+)/g, " ")
    .trim();

  // Extract quoted phrases and remaining free terms
  const tokRe = /"((?:\\.|[^"\\])*)"|(\S+)/g;
  let m: RegExpExecArray | null;
  while ((m = tokRe.exec(cleaned)) !== null) {
    const val = (m[1] ?? m[2] ?? "").replace(/\\(["\\])/g, "$1").trim();
    if (val.length >= 1) terms.push(val);
  }
  return Array.from(new Set(terms)).slice(0, 8);
}

export interface HighlightSegment {
  text: string;
  match: boolean;
}

export function buildHighlightPattern(term: string): string {
  const codeMatch = /^([A-Za-z]{1,12})[-_\s]?(\d{1,8})$/.exec(term);
  if (codeMatch) {
    const letters = codeMatch[1].replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
    const digits = codeMatch[2];
    // Match QX042 / QX-042 / QX 042 / QX_042 with strict alphanumeric boundaries so PKG3 won't highlight PKG-30
    return `(?<![A-Za-z0-9])${letters}[-_\\s\uFF0D\uFF3F\u3000]?${digits}(?![A-Za-z0-9])`;
  }
  return term.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

export function splitHighlightSegments(text: string, terms: string[]): HighlightSegment[] {
  if (!text || terms.length === 0) return [{ text, match: false }];
  const sorted = [...terms]
    .filter((t) => t.length > 0)
    .sort((a, b) => b.length - a.length);
  if (sorted.length === 0) return [{ text, match: false }];
  const patterns = sorted.map(buildHighlightPattern);
  const regex = new RegExp(`(${patterns.join("|")})`, "gi");
  const out: HighlightSegment[] = [];
  let lastIndex = 0;
  let match: RegExpExecArray | null;
  while ((match = regex.exec(text)) !== null) {
    if (match[0].length === 0) {
      regex.lastIndex += 1;
      continue;
    }
    if (match.index > lastIndex) {
      out.push({ text: text.slice(lastIndex, match.index), match: false });
    }
    out.push({ text: match[0], match: true });
    lastIndex = match.index + match[0].length;
  }
  if (lastIndex < text.length) {
    out.push({ text: text.slice(lastIndex), match: false });
  }
  return out.length > 0 ? out : [{ text, match: false }];
}

export const SCHEME_LABELS: Record<ShortcutScheme, string> = {
  default: translate("zh-CN", "scheme.default"),
  outlook: "Outlook",
  gmail: "Gmail",
};

export function getSchemeLabel(scheme: ShortcutScheme, lang: ResolvedLanguage = "zh-CN"): string {
  if (scheme === "default") return translate(lang, "scheme.default");
  if (scheme === "outlook") return translate(lang, "scheme.outlook");
  return translate(lang, "scheme.gmail");
}

const ZH_WEEKDAYS = ["周日", "周一", "周二", "周三", "周四", "周五", "周六"] as const;
const EN_WEEKDAYS = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"] as const;
const EN_MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"] as const;

export function formatShortDate(ts: number, lang: ResolvedLanguage = "zh-CN"): string {
  const d = new Date(ts * 1000);
  const now = new Date();
  const p = (n: number) => String(n).padStart(2, "0");
  const startOfDay = (x: Date) => new Date(x.getFullYear(), x.getMonth(), x.getDate()).getTime();
  const diffDays = Math.round((startOfDay(now) - startOfDay(d)) / 86_400_000);

  if (diffDays === 0) {
    const hm = `${p(d.getHours())}:${p(d.getMinutes())}`;
    return lang === "en-US" ? `Today ${hm}` : `今天 ${hm}`;
  }
  if (diffDays === 1) {
    return lang === "en-US" ? "Yesterday" : "昨天";
  }
  if (diffDays > 1 && diffDays < 7) {
    return lang === "en-US" ? EN_WEEKDAYS[d.getDay()] : ZH_WEEKDAYS[d.getDay()];
  }
  if (d.getFullYear() === now.getFullYear()) {
    return lang === "en-US"
      ? `${EN_MONTHS[d.getMonth()]} ${d.getDate()}`
      : `${d.getMonth() + 1}月${d.getDate()}日`;
  }
  return lang === "en-US"
    ? `${EN_MONTHS[d.getMonth()]} ${d.getDate()}, ${d.getFullYear()}`
    : `${d.getFullYear()}年${d.getMonth() + 1}月${d.getDate()}日`;
}

export function formatFullDateTime(ts: number, lang: ResolvedLanguage = "zh-CN"): string {
  try {
    return new Date(ts * 1000).toLocaleString(lang, {
      year: "numeric",
      month: "2-digit",
      day: "2-digit",
      weekday: "short",
      hour: "2-digit",
      minute: "2-digit",
      second: "2-digit",
      hour12: false,
    });
  } catch {
    const d = new Date(ts * 1000);
    const p = (n: number) => String(n).padStart(2, "0");
    return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())} ${p(d.getHours())}:${p(d.getMinutes())}`;
  }
}

export function formatPlaintextQuote(headerLine: string, body: string): string {
  const quotedLines = body
    .replace(/\r\n/g, "\n")
    .split("\n")
    .map((line) => (line.length > 0 ? `> ${line}` : ">"));
  return `\n\n> ${headerLine}\n${quotedLines.join("\n")}`;
}

export function formatSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
}

export function parseEmailList(raw: string): string[] {
  const out: string[] = [];
  let buf = "";
  let inQuotes = false;
  let angleDepth = 0;
  for (let i = 0; i < raw.length; i++) {
    const ch = raw[i];
    if (ch === '"' && raw[i - 1] !== "\\") {
      inQuotes = !inQuotes;
      buf += ch;
      continue;
    }
    if (!inQuotes) {
      if (ch === "<") {
        angleDepth += 1;
        buf += ch;
        continue;
      }
      if (ch === ">") {
        if (angleDepth > 0) angleDepth -= 1;
        buf += ch;
        continue;
      }
      if (angleDepth === 0 && (ch === "," || ch === ";" || ch === "，" || ch === "；")) {
        const trimmed = buf.trim();
        if (trimmed) out.push(trimmed);
        buf = "";
        continue;
      }
    }
    buf += ch;
  }
  const tail = buf.trim();
  if (tail) out.push(tail);
  return out;
}

export function extractBareEmail(entry: string): string {
  const match = entry.match(/<([^>]+)>/);
  return (match ? match[1] : entry).trim().toLowerCase();
}

export interface ParsedAddress {
  raw: string;
  name: string;
  address: string;
  domain: string;
  valid: boolean;
}

const SIMPLE_ADDR_RE = /^[^\s@<>]+@[^\s@<>]+\.[^\s@<>]+$/;

function unquoteDisplayName(raw: string): string {
  const trimmed = raw.trim();
  if (trimmed.length >= 2 && trimmed.startsWith('"') && trimmed.endsWith('"')) {
    return trimmed.slice(1, -1).replace(/\\(["\\])/g, "$1").trim();
  }
  return trimmed;
}

export function getEmailDomain(email: string): string {
  const at = email.lastIndexOf("@");
  if (at < 0 || at === email.length - 1) return "";
  return email.slice(at + 1).trim().toLowerCase();
}

export function parseAddressEntry(entry: string): ParsedAddress {
  const raw = entry.trim();
  if (!raw) {
    return { raw: "", name: "", address: "", domain: "", valid: false };
  }
  const angleMatch = raw.match(/^(.*)<([^>]+)>\s*$/);
  if (angleMatch) {
    const rawName = unquoteDisplayName(angleMatch[1]);
    const address = angleMatch[2].trim();
    const valid = SIMPLE_ADDR_RE.test(address);
    const name = rawName && rawName.toLowerCase() === address.toLowerCase() ? "" : rawName;
    return {
      raw,
      name,
      address,
      domain: valid ? getEmailDomain(address) : "",
      valid,
    };
  }
  const valid = SIMPLE_ADDR_RE.test(raw);
  return {
    raw,
    name: "",
    address: raw,
    domain: valid ? getEmailDomain(raw) : "",
    valid,
  };
}

export function parseAddressList(raw: string): ParsedAddress[] {
  if (!raw || !raw.trim()) return [];
  return parseEmailList(raw)
    .map(parseAddressEntry)
    .filter((a) => a.raw.length > 0);
}

export function dedupeAddresses(addrs: ParsedAddress[]): ParsedAddress[] {
  const seen = new Set<string>();
  const out: ParsedAddress[] = [];
  for (const addr of addrs) {
    const key = (addr.valid ? addr.address : addr.raw).trim().toLowerCase();
    if (!key || seen.has(key)) continue;
    seen.add(key);
    out.push(addr);
  }
  return out;
}

export function formatAddressFull(addr: ParsedAddress): string {
  if (!addr.valid) return addr.raw;
  if (addr.name && addr.name.toLowerCase() !== addr.address.toLowerCase()) {
    return `${addr.name} <${addr.address}>`;
  }
  return addr.address;
}

export function formatAddressListCopy(addrs: ParsedAddress[], sep: ", " | "; "): string {
  return addrs.map(formatAddressFull).filter(Boolean).join(sep);
}

export function escapeHtmlInline(s: string): string {
  return s
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;")
    .replace(/'/g, "&#39;");
}

/**
 * Normalizes leading reply/forward prefixes before adding localized prefix so
 * subjects like "Re: 发票" become "回复：发票" (or "Re: 发票" in en-US) cleanly.
 */
export function buildReplySubject(
  subject: string,
  mode: "reply" | "reply_all" | "forward",
  lang: ResolvedLanguage = "zh-CN",
): string {
  const stripped = subject
    .trim()
    .replace(/^(?:\[(?:external|ext|外部|外部邮件)\]\s*|(?:re|fw|fwd|aw|sv|rv|tr|wg|回复|答复|转发)(?:\[\d+\])?\s*[:：]\s*)+/i, "")
    .trim();
  const base = stripped || translate(lang, "common.noSubject");
  const prefix =
    lang === "en-US"
      ? mode === "forward"
        ? "Fwd: "
        : "Re: "
      : mode === "forward"
        ? "转发："
        : "回复：";
  return `${prefix}${base}`;
}

export function readStored<T extends string>(key: string, allowed: readonly T[], fallback: T): T {
  try {
    const val = localStorage.getItem(key) as T | null;
    if (val && allowed.includes(val)) return val;
  } catch {
    // Ignore storage quota / privacy errors
  }
  return fallback;
}

export function getPreviewQueryParam(key: string): string | null {
  if (!import.meta.env.DEV || isTauriRuntime() || typeof window === "undefined") return null;
  return new URLSearchParams(window.location.search).get(key);
}

/**
 * Detect whether a compose draft mentions an attachment inside the subject or newly written body,
 * stripping quoted reply blocks and signatures to avoid false positives.
 */
export function detectMissingAttachmentHint(
  subject: string,
  htmlBody: string,
  textBody: string,
): boolean {
  let cleanBody = "";
  if (htmlBody && typeof DOMParser !== "undefined") {
    try {
      const doc = new DOMParser().parseFromString(htmlBody, "text/html");
      doc
        .querySelectorAll(
          "blockquote, .rf-sig-block, [data-rf-signature], .rf-preserved-quote-card, .rf-quote-wrap, .rf-quote-divider, .gmail_quote, .yahoo_quoted, #divRplyFwdMsg, style, script",
        )
        .forEach((el) => el.remove());
      cleanBody = doc.body.textContent ?? "";
    } catch {
      cleanBody = textBody;
    }
  } else {
    cleanBody = textBody;
  }

  const freshLines: string[] = [];
  for (const rawLine of cleanBody.replace(/\r\n/g, "\n").split("\n")) {
    const trimmed = rawLine.trim();
    if (
      /^-{4,}\s*(?:原始邮件|Original Message)\s*-{4,}/i.test(trimmed) ||
      /^-{8,}$/.test(trimmed) ||
      /^On .+ wrote:\s*$/i.test(trimmed) ||
      /^在 .+写道[:：]\s*$/.test(trimmed)
    ) {
      break;
    }
    if (trimmed.startsWith(">")) continue;
    freshLines.push(rawLine);
  }

  const haystack = `${subject}\n${freshLines.join("\n")}`;
  if (!haystack.trim()) return false;
  if (/(?:附件|附上|随信附|见附|附表|附图|详见附)/.test(haystack)) {
    return true;
  }
  return /\b(?:attached|attachment|attachments|enclosed|find attached|see attached)\b/i.test(haystack);
}

const RECENT_OTP_WINDOW_SECS = 15 * 60;
const OTP_PREVIEW_KW_ZH = /(?:验证码|动态码|校验码|授权码|登录码|确认码|一次性密码|安全码)/;
const OTP_PREVIEW_KW_EN = /\b(?:verification code|security code|sign-in code|login code|one-time password|one-time code|passcode|auth code|otp|2fa code)\b/i;

/**
 * Lightweight list-level check for displaying a minimal monospace OTP badge
 * on messages received within the last 15 minutes.
 */
export function hasRecentOtpHint(
  msg: { date_ts: number; subject: string; snippet: string },
  nowSec = Math.floor(Date.now() / 1000),
): boolean {
  const age = nowSec - msg.date_ts;
  if (age < -300 || age > RECENT_OTP_WINDOW_SECS) return false;
  const text = `${msg.subject} ${msg.snippet}`;
  if (!OTP_PREVIEW_KW_ZH.test(text) && !OTP_PREVIEW_KW_EN.test(text)) return false;
  const tokens = text.match(/(?<![A-Za-z0-9$¥￥€£+#/.@])[A-Za-z0-9]{4,8}(?![A-Za-z0-9%/.@])/g) ?? [];
  return tokens.some((tok) => {
    if (/^\d{4}$/.test(tok)) {
      const n = Number(tok);
      if (n >= 1900 && n <= 2099) return false;
      return true;
    }
    if (/^\d{5,8}$/.test(tok)) return true;
    return tok.length >= 5 && /\d/.test(tok) && /[A-Z]/.test(tok);
  });
}

export function extractHttpsHost(rawUrl: string): string {
  try {
    const parsed = new URL(rawUrl);
    if (parsed.protocol !== "https:") return "";
    return parsed.hostname.toLowerCase();
  } catch {
    return "";
  }
}

import { TWO_LEVEL_PUBLIC_SUFFIXES } from "../bindings";
import type { OutgoingWarning } from "../types";
import type { I18nKey } from "../i18n";

const TWO_LEVEL_PUBLIC_SUFFIX_SET = new Set<string>(TWO_LEVEL_PUBLIC_SUFFIXES);

function registrableDomainClient(host: string): string {
  const labels = host.trim().replace(/\.+$/, "").toLowerCase().split(".").filter(Boolean);
  if (labels.length <= 2) return labels.join(".");
  const lastTwo = `${labels[labels.length - 2]}.${labels[labels.length - 1]}`;
  if (TWO_LEVEL_PUBLIC_SUFFIX_SET.has(lastTwo) && labels.length >= 3) {
    return `${labels[labels.length - 3]}.${lastTwo}`;
  }
  return lastTwo;
}

export function formatOutgoingWarning(
  warning: OutgoingWarning,
  t: (key: I18nKey, vars?: Record<string, string | number>) => string,
  sanitize: (value: string) => string = (value) => value,
): string {
  if (warning.kind === "lookalike_recipient") {
    return t("compose.outgoingWarnLookalike", {
      addr: sanitize(warning.affected_addresses.join(", ")),
      ref: sanitize(warning.reference_value ?? ""),
    });
  }
  return t("compose.outgoingWarnMultiExternal", {
    count: warning.affected_addresses.length,
    domains: warning.external_domain_count ?? 2,
  });
}

function extractDisplayedHostCandidate(token: string): string | null {
  const cleaned = token
    .trim()
    .replace(/^[<[\]("'\u2018\u201c\uff08\u3010\u300a]+|[>[\])"'\u2019\u201d.,;:!?\uff09\u3011\u300b]+$/g, "");
  if (!cleaned || cleaned.length > 256) return null;

  let withoutScheme: string;
  if (/^https?:\/\//i.test(cleaned)) {
    withoutScheme = cleaned.replace(/^https?:\/\//i, "");
  } else if (/^www\./i.test(cleaned)) {
    withoutScheme = cleaned;
  } else {
    if (cleaned.includes("@")) return null;
    const hostPart = cleaned.split(/[/?#]/)[0] ?? "";
    const labels = hostPart.split(".");
    if (labels.length < 2) return null;
    const tld = labels[labels.length - 1] ?? "";
    if (!/^[a-z]{2,10}$/i.test(tld)) return null;
    if (!labels.every((l) => /^[a-z0-9-]+$/i.test(l))) return null;
    withoutScheme = cleaned;
  }

  const authority = withoutScheme.split(/[/?#]/)[0] ?? "";
  if (authority.includes("@")) return null;
  const displayedHost = authority.split(":")[0].replace(/\.+$/, "").toLowerCase();
  if (!displayedHost || !displayedHost.includes(".")) return null;
  return displayedHost;
}

/**
 * Returns `{ displayedHost, actualHost }` when anchor visible text explicitly
 * displays a URL or domain name pointing to a different registrable domain than `href`.
 */
export function detectLinkDomainMismatch(
  linkText: string,
  href: string,
): { displayedHost: string; actualHost: string } | null {
  const trimmed = linkText.trim();
  if (!trimmed || trimmed.length > 512) return null;

  let actualHost = "";
  try {
    const parsed = new URL(href);
    if (parsed.protocol !== "http:" && parsed.protocol !== "https:") return null;
    actualHost = parsed.hostname.replace(/\.+$/, "").toLowerCase();
  } catch {
    return null;
  }
  if (!actualHost) return null;
  const actualReg = registrableDomainClient(actualHost);

  const tokens = /\s/.test(trimmed) ? trimmed.split(/\s+/) : [trimmed];
  for (const tok of tokens) {
    const displayedHost = extractDisplayedHostCandidate(tok);
    if (!displayedHost || displayedHost === actualHost) continue;
    if (registrableDomainClient(displayedHost) !== actualReg) {
      return { displayedHost, actualHost };
    }
  }
  return null;
}
