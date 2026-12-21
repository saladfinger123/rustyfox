import { isTauriRuntime } from "../api";
import { translate } from "../i18n";
import type { ResolvedLanguage, ShortcutScheme } from "../types";

export const PAGE_SIZE = 100;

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

export function formatShortDate(ts: number): string {
  const d = new Date(ts * 1000);
  const now = new Date();
  const p = (n: number) => String(n).padStart(2, "0");
  if (d.toDateString() === now.toDateString()) {
    return `${p(d.getHours())}:${p(d.getMinutes())}`;
  }
  if (d.getFullYear() === now.getFullYear()) {
    return `${d.getMonth() + 1}/${d.getDate()}`;
  }
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}`;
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
  if (isTauriRuntime() || typeof window === "undefined") return null;
  return new URLSearchParams(window.location.search).get(key);
}
