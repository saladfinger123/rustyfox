import DOMPurify from "dompurify";
import type { ComposeAttachment, Signature } from "../types";

export const SIG_SEPARATOR_HTML_LEGACY =
  '<hr id="FMSigSeperator" style="width: 210px; height: 1px; border: 0; background-color: #d6d3cd; margin: 12px 0 8px 0;" />';

export const SIG_SEPARATOR_HTML =
  '<hr style="width: 210px; height: 1px; border: 0; background-color: #d6d3cd; margin: 12px 0 8px 0;" />';

export const SIG_SEPARATOR_HTML_DRAFT =
  '<hr data-rf-sig-separator="1" style="width: 210px; height: 1px; border: 0; background-color: #d6d3cd; margin: 12px 0 8px 0;" />';

export const SIG_SEPARATOR_TEXT = "\r\n\r\n--------------\r\n";

export const MAX_SIGNATURE_IMAGE_BYTES = 2 * 1024 * 1024;
export const MAX_SIGNATURE_HTML_FILE_BYTES = 1024 * 1024;

export interface SignatureBlockAttrs {
  sigId: string;
  rawHtml: string;
  includeSeparator: boolean;
  customized?: boolean;
}

export type EffectiveSignature =
  | { kind: "named"; signature: Signature }
  | { kind: "legacy"; text: string; html: string };

export interface LocalSanitizedSignatureResult {
  html_body: string;
  text_body: string;
  missing_image_count: number;
  warnings: string[];
}

export function escapeHtmlBasic(text: string): string {
  return text
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;");
}

export function plainTextToSignatureHtml(text: string): string {
  const trimmed = text.trim();
  if (!trimmed) return "";
  return `<p>${escapeHtmlBasic(trimmed).replace(/\r\n/g, "\n").replace(/\n/g, "<br/>")}</p>`;
}

export function encodeSignatureAttrHtml(html: string): string {
  if (!html) return "";
  try {
    const bytes = new TextEncoder().encode(html);
    let binary = "";
    const chunkSize = 0x8000;
    for (let i = 0; i < bytes.length; i += chunkSize) {
      binary += String.fromCharCode(...bytes.subarray(i, i + chunkSize));
    }
    return btoa(binary);
  } catch {
    return encodeURIComponent(html);
  }
}

export function decodeSignatureAttrHtml(encoded: string): string {
  if (!encoded) return "";
  try {
    const binary = atob(encoded);
    const bytes = new Uint8Array(binary.length);
    for (let i = 0; i < binary.length; i++) {
      bytes[i] = binary.charCodeAt(i);
    }
    return new TextDecoder().decode(bytes);
  } catch {
    try {
      return decodeURIComponent(encoded);
    } catch {
      return encoded;
    }
  }
}

export function resolveDefaultSignature(
  signatures: Signature[],
  accountId: string | null | undefined,
  kind: "new" | "reply" | "forward" | "draft" = "new",
): Signature | null {
  const isReply = kind === "reply" || kind === "forward";
  const pred = (s: Signature) => (isReply ? s.is_default_reply : s.is_default_new);

  if (accountId) {
    const exact = signatures.find((s) => s.account_id === accountId && pred(s));
    if (exact) return exact;
  }
  const globalDefault = signatures.find((s) => s.account_id === null && pred(s));
  return globalDefault ?? null;
}

export function resolveEffectiveSignature(
  signatures: Signature[],
  legacyByAccount: Record<string, string> | undefined,
  accountId: string | null | undefined,
  kind: "new" | "reply" | "forward" | "draft" = "new",
): EffectiveSignature | null {
  const named = resolveDefaultSignature(signatures, accountId, kind);
  if (named) {
    return { kind: "named", signature: named };
  }
  if (accountId && legacyByAccount) {
    const legacy = legacyByAccount[accountId]?.trim() ?? "";
    if (legacy) {
      return {
        kind: "legacy",
        text: legacy,
        html: plainTextToSignatureHtml(legacy),
      };
    }
  }
  return null;
}

export function signatureToBlockAttrs(sig: Signature | EffectiveSignature): SignatureBlockAttrs {
  if ("kind" in sig) {
    if (sig.kind === "legacy") {
      return {
        sigId: "__legacy__",
        rawHtml: sig.html,
        includeSeparator: true,
        customized: false,
      };
    }
    return signatureToBlockAttrs(sig.signature);
  }
  const rawHtml = sig.html_body.trim()
    ? sig.html_body
    : plainTextToSignatureHtml(sig.text_body);
  return {
    sigId: sig.id,
    rawHtml,
    includeSeparator: sig.include_separator ?? true,
    customized: false,
  };
}

/**
 * Convert signature HTML to readable plain text:
 * - Preserves line breaks on block elements (`<tr>`, `<p>`, `<div>`, `<br>`, `<li>`, `<hr>`).
 * - Separates sibling non-empty table cells (`<td>`/`<th>`) with ` | ` without gluing text
 *   or leaving stray separators after image-only cells.
 */
export function signatureHtmlToText(html: string): string {
  if (!html || !html.trim()) return "";
  if (typeof DOMParser === "undefined") {
    return html
      .replace(/<br\s*\/?>/gi, "\n")
      .replace(/<\/(p|div|tr|li|h[1-6]|blockquote)>/gi, "\n")
      .replace(/<\/(td|th)>/gi, " | ")
      .replace(/<[^>]+>/g, "")
      .replace(/&nbsp;/gi, " ")
      .replace(/&amp;/gi, "&")
      .replace(/&lt;/gi, "<")
      .replace(/&gt;/gi, ">")
      .replace(/&quot;/gi, '"')
      .replace(/&#39;/gi, "'")
      .trim();
  }

  const doc = new DOMParser().parseFromString(html, "text/html");
  const lines: string[] = [];
  let curLine = "";
  let pendingCellSep = false;

  const flushLine = () => {
    const cleaned = curLine.replace(/\s+/g, " ").trim();
    curLine = "";
    pendingCellSep = false;
    if (!cleaned) {
      if (lines.length > 0 && lines[lines.length - 1] !== "") {
        lines.push("");
      }
    } else {
      lines.push(cleaned);
    }
  };

  const walk = (node: Node) => {
    if (node.nodeType === Node.TEXT_NODE) {
      const raw = (node.textContent ?? "").replace(/\u00a0/g, " ");
      const collapsed = raw.replace(/\s+/g, " ").trim();
      if (!collapsed) return;
      if (pendingCellSep && curLine.trim()) {
        curLine += " | ";
        pendingCellSep = false;
      } else if (curLine && !curLine.endsWith(" ") && /^\s/.test(raw)) {
        curLine += " ";
      }
      curLine += collapsed;
      if (/\s$/.test(raw)) curLine += " ";
      return;
    }
    if (node.nodeType !== Node.ELEMENT_NODE) return;
    const el = node as Element;
    const tag = el.tagName.toLowerCase();
    if (tag === "script" || tag === "style" || tag === "noscript" || tag === "svg") {
      return;
    }
    if (tag === "br") {
      flushLine();
      return;
    }
    if (tag === "hr") {
      flushLine();
      lines.push("--------------");
      return;
    }
    const isBlock =
      tag === "p" ||
      tag === "div" ||
      tag === "tr" ||
      tag === "li" ||
      tag === "blockquote" ||
      tag === "pre" ||
      tag === "table" ||
      /^h[1-6]$/.test(tag);
    if (isBlock && curLine.trim()) {
      flushLine();
    }
    for (const child of Array.from(el.childNodes)) {
      walk(child);
    }
    if (tag === "td" || tag === "th") {
      if (curLine.trim()) {
        pendingCellSep = true;
      }
    } else if (isBlock) {
      if (curLine.trim()) {
        flushLine();
      } else if (tag === "tr") {
        pendingCellSep = false;
      }
    }
  };

  walk(doc.body);
  if (curLine.trim()) flushLine();
  while (lines.length > 0 && lines[0] === "") lines.shift();
  while (lines.length > 0 && lines[lines.length - 1] === "") lines.pop();
  return lines.join("\n");
}

export function countMissingSignatureImages(html: string): number {
  if (!html) return 0;
  return (html.match(/data-rf-missing-img\s*=\s*["']1["']/gi) ?? []).length;
}

export function countMissingSignatureImagesInComposeHtml(html: string): number {
  if (!html) return 0;
  return countMissingSignatureImages(expandSignatureBlocksInHtml(html, "draft"));
}

/**
 * Validate a `tel:` hyperlink consistently with the Rust backend:
 * allows digits, `+ - ( ) . space , * #`, and RFC 3966 `;param=value` extensions.
 * Blocks `:` (scheme smuggling) and script payloads.
 */
export function isSafeTelHref(raw: string): boolean {
  const trimmed = raw.trim();
  if (!/^tel:/i.test(trimmed)) return false;
  const body = trimmed.slice(4).trim();
  if (!body || body.length > 64 || body.includes(":")) return false;
  let hasDigit = false;
  let inParam = false;
  for (let i = 0; i < body.length; i++) {
    const ch = body[i];
    if (ch >= "0" && ch <= "9") {
      hasDigit = true;
    } else if (ch === ";") {
      inParam = true;
    } else if (
      ch === "+" ||
      ch === "-" ||
      ch === "(" ||
      ch === ")" ||
      ch === "." ||
      ch === " " ||
      ch === "," ||
      ch === "*" ||
      ch === "#"
    ) {
      // allowed phone punctuation
    } else if (
      inParam &&
      ((ch >= "a" && ch <= "z") || (ch >= "A" && ch <= "Z") || ch === "=")
    ) {
      // allowed RFC 3966 extension parameter (e.g. ;ext=108)
    } else {
      return false;
    }
  }
  return hasDigit;
}

export function isSafeSignatureLinkHref(raw: string): boolean {
  const trimmed = raw.trim();
  return /^(?:https?:\/\/|mailto:)/i.test(trimmed) || isSafeTelHref(trimmed);
}

const ALLOWED_SIG_STYLE_PROPS = new Set([
  "color",
  "background",
  "background-color",
  "font",
  "font-family",
  "font-size",
  "font-weight",
  "font-style",
  "font-variant",
  "line-height",
  "letter-spacing",
  "word-spacing",
  "text-align",
  "text-decoration",
  "text-decoration-color",
  "text-decoration-line",
  "text-decoration-style",
  "text-indent",
  "text-transform",
  "vertical-align",
  "white-space",
  "word-break",
  "word-wrap",
  "overflow-wrap",
  "direction",
  "margin",
  "margin-top",
  "margin-right",
  "margin-bottom",
  "margin-left",
  "padding",
  "padding-top",
  "padding-right",
  "padding-bottom",
  "padding-left",
  "border",
  "border-top",
  "border-right",
  "border-bottom",
  "border-left",
  "border-color",
  "border-top-color",
  "border-right-color",
  "border-bottom-color",
  "border-left-color",
  "border-width",
  "border-top-width",
  "border-right-width",
  "border-bottom-width",
  "border-left-width",
  "border-style",
  "border-top-style",
  "border-right-style",
  "border-bottom-style",
  "border-left-style",
  "border-radius",
  "border-collapse",
  "border-spacing",
  "width",
  "min-width",
  "max-width",
  "height",
  "min-height",
  "max-height",
  "display",
  "list-style",
  "list-style-type",
  "table-layout",
  "box-sizing",
  "opacity",
  "float",
  "clear",
]);

function filterInlineStyleLocal(rawStyle: string): string {
  const kept: string[] = [];
  for (const decl of rawStyle.split(";")) {
    const trimmed = decl.trim();
    if (!trimmed) continue;
    // Drop any declaration containing CSS backslash escapes or inline comments
    if (trimmed.includes("\\") || trimmed.includes("/*") || trimmed.includes("*/")) {
      continue;
    }
    const colon = trimmed.indexOf(":");
    if (colon <= 0) continue;
    const prop = trimmed.slice(0, colon).trim().toLowerCase();
    const val = trimmed.slice(colon + 1).trim();
    if (!ALLOWED_SIG_STYLE_PROPS.has(prop)) continue;
    const compact = val.replace(/[\s\u0000-\u001f\u007f]+/g, "").toLowerCase();
    if (
      compact.includes("url(") ||
      compact.includes("expression(") ||
      compact.includes("javascript:") ||
      compact.includes("vbscript:") ||
      compact.includes("file:") ||
      compact.includes("data:") ||
      compact.includes("-moz-binding") ||
      compact.includes("behavior:") ||
      compact.includes("image-set(") ||
      compact.includes("@import")
    ) {
      continue;
    }
    kept.push(`${prop}: ${val}`);
  }
  return kept.join("; ");
}

interface SimpleCssRuleLocal {
  tag: string | null;
  cls: string | null;
  specificity: number;
  order: number;
  decls: Array<[string, string]>;
}

function inlineSimpleStyleRulesLocal(doc: Document): void {
  const MAX_CSS_BYTES = 64 * 1024;
  const MAX_RULES = 256;
  const styleEls = Array.from(doc.querySelectorAll("style"));
  if (styleEls.length === 0) return;

  const rules: SimpleCssRuleLocal[] = [];
  let totalBytes = 0;
  let order = 0;

  for (const styleEl of styleEls) {
    let css = styleEl.textContent ?? "";
    if (!css.trim()) continue;
    if (totalBytes + css.length > MAX_CSS_BYTES) {
      css = css.slice(0, Math.max(0, MAX_CSS_BYTES - totalBytes));
    }
    totalBytes += css.length;
    // Strip Word HTML comment wrappers and CSS comments
    css = css.replace(/<!--/g, " ").replace(/-->/g, " ").replace(/\/\*[\s\S]*?\*\//g, "");

    let i = 0;
    while (i < css.length && rules.length < MAX_RULES) {
      while (i < css.length && /\s/.test(css[i])) i++;
      if (i >= css.length) break;
      if (css[i] === "@") {
        let depth = 0;
        while (i < css.length) {
          if (css[i] === "{") depth++;
          else if (css[i] === "}") {
            if (depth > 0) depth--;
            if (depth === 0) {
              i++;
              break;
            }
          } else if (css[i] === ";" && depth === 0) {
            i++;
            break;
          }
          i++;
        }
        continue;
      }
      const openBrace = css.indexOf("{", i);
      if (openBrace < 0) break;
      const closeBrace = css.indexOf("}", openBrace + 1);
      if (closeBrace < 0) break;
      const selGroup = css.slice(i, openBrace);
      const declBlock = css.slice(openBrace + 1, closeBrace);
      i = closeBrace + 1;

      const filtered = filterInlineStyleLocal(declBlock);
      if (!filtered) continue;
      const decls: Array<[string, string]> = [];
      for (const d of filtered.split(";")) {
        const c = d.indexOf(":");
        if (c <= 0) continue;
        const p = d.slice(0, c).trim().toLowerCase();
        const v = d.slice(c + 1).trim().replace(/\s*!important$/i, "").trim();
        if (p && v) decls.push([p, v]);
      }
      if (decls.length === 0) continue;

      for (const rawSel of selGroup.split(",")) {
        if (rules.length >= MAX_RULES) break;
        const sel = rawSel.trim();
        if (!sel || /[\s:[\]>+~#*]/.test(sel)) continue;
        if (sel.startsWith(".")) {
          const cls = sel.slice(1);
          if (/^[A-Za-z0-9_-]+$/.test(cls)) {
            rules.push({ tag: null, cls, specificity: 2, order: order++, decls });
          }
        } else if (sel.includes(".")) {
          const parts = sel.split(".");
          if (
            parts.length === 2 &&
            /^[A-Za-z0-9]+$/.test(parts[0]) &&
            /^[A-Za-z0-9_-]+$/.test(parts[1])
          ) {
            rules.push({
              tag: parts[0].toLowerCase(),
              cls: parts[1],
              specificity: 3,
              order: order++,
              decls,
            });
          }
        } else if (/^[A-Za-z0-9]+$/.test(sel)) {
          rules.push({ tag: sel.toLowerCase(), cls: null, specificity: 1, order: order++, decls });
        }
      }
    }
    if (totalBytes >= MAX_CSS_BYTES) break;
  }

  if (rules.length === 0) return;

  doc.body.querySelectorAll("*").forEach((el) => {
    const tag = el.tagName.toLowerCase();
    const classList = (el.getAttribute("class") ?? "").split(/\s+/).filter(Boolean);
    const matched = rules
      .filter(
        (r) =>
          (r.tag === null || r.tag === tag) &&
          (r.cls === null || classList.includes(r.cls)),
      )
      .sort((a, b) => a.specificity - b.specificity || a.order - b.order);
    if (matched.length === 0) return;

    const merged = new Map<string, string>();
    for (const r of matched) {
      for (const [p, v] of r.decls) {
        merged.set(p, v);
      }
    }
    const existing = el.getAttribute("style");
    if (existing) {
      const safeExisting = filterInlineStyleLocal(existing);
      for (const d of safeExisting.split(";")) {
        const c = d.indexOf(":");
        if (c <= 0) continue;
        const p = d.slice(0, c).trim().toLowerCase();
        const v = d.slice(c + 1).trim();
        if (p && v) merged.set(p, v);
      }
    }
    if (merged.size > 0) {
      el.setAttribute(
        "style",
        Array.from(merged.entries())
          .map(([p, v]) => `${p}: ${v}`)
          .join("; "),
      );
    }
  });
}

/**
 * Browser-side fallback signature sanitizer (used in preview mock / Vitest when Tauri IPC
 * is unavailable). Production saves always sanitize authoritatively on the Rust backend.
 */
export function localSanitizeSignatureHtml(rawHtml: string): LocalSanitizedSignatureResult {
  const warnings: string[] = [];
  const pushWarn = (w: string) => {
    if (!warnings.includes(w)) warnings.push(w);
  };
  if (typeof DOMParser === "undefined") {
    return {
      html_body: rawHtml,
      text_body: signatureHtmlToText(rawHtml),
      missing_image_count: countMissingSignatureImages(rawHtml),
      warnings,
    };
  }
  // Pre-scan images and inline simple `<style>` rules BEFORE DOMPurify so Word/Outlook styles
  // survive and `file://`, `cid:`, and `https://` become placeholders instead of being stripped.
  const preDoc = new DOMParser().parseFromString(rawHtml, "text/html");
  inlineSimpleStyleRulesLocal(preDoc);
  preDoc.body.querySelectorAll("img").forEach((img) => {
    const src = (img.getAttribute("src") ?? "").trim();
    const alreadyMissing = img.getAttribute("data-rf-missing-img") === "1";
    if (!src) {
      if (!alreadyMissing) img.remove();
      return;
    }
    const lower = src.toLowerCase();
    if (
      lower.startsWith("javascript:") ||
      lower.startsWith("vbscript:") ||
      lower.startsWith("data:image/svg") ||
      lower.startsWith("data:text/") ||
      lower.startsWith("data:application/")
    ) {
      pushWarn("blocked_unsafe_image");
      img.remove();
      return;
    }
    if (/^data:image\/(?:png|jpeg|jpg|gif|webp|bmp);base64,/i.test(src)) {
      const b64 = src.slice(src.indexOf(",") + 1).replace(/\s+/g, "");
      const approxBytes = Math.floor((b64.length * 3) / 4);
      if (approxBytes > MAX_SIGNATURE_IMAGE_BYTES) {
        pushWarn("image_too_large");
        img.removeAttribute("src");
        img.setAttribute("data-rf-missing-img", "1");
        img.setAttribute("data-rf-missing-reason", "too_large");
        return;
      }
      img.removeAttribute("data-rf-missing-img");
      img.removeAttribute("data-rf-missing-reason");
      return;
    }
    if (lower.startsWith("http://") || lower.startsWith("https://") || lower.startsWith("//")) {
      pushWarn("remote_image_placeholder");
      img.removeAttribute("src");
      img.setAttribute("data-rf-missing-img", "1");
      img.setAttribute("data-rf-missing-reason", "remote");
      return;
    }
    if (lower.startsWith("cid:")) {
      pushWarn("cid_image_placeholder");
      img.removeAttribute("src");
      img.setAttribute("data-rf-missing-img", "1");
      img.setAttribute("data-rf-missing-reason", "cid");
      return;
    }
    pushWarn("local_image_placeholder");
    img.removeAttribute("src");
    img.setAttribute("data-rf-missing-img", "1");
    img.setAttribute("data-rf-missing-reason", "local");
  });

  const preClean = DOMPurify.sanitize(preDoc.body.innerHTML, {
    USE_PROFILES: { html: true },
    FORBID_TAGS: [
      "script",
      "style",
      "iframe",
      "object",
      "embed",
      "form",
      "input",
      "button",
      "textarea",
      "select",
      "option",
      "svg",
      "math",
      "meta",
      "link",
      "base",
      "noscript",
      "template",
      "audio",
      "video",
      "canvas",
    ],
    ADD_TAGS: ["font", "center"],
    ADD_ATTR: [
      "style",
      "align",
      "valign",
      "width",
      "height",
      "dir",
      "lang",
      "title",
      "color",
      "size",
      "face",
      "bgcolor",
      "cellpadding",
      "cellspacing",
      "border",
      "colspan",
      "rowspan",
      "nowrap",
      "hspace",
      "vspace",
      "data-rf-missing-img",
      "data-rf-missing-reason",
    ],
  });
  const doc = new DOMParser().parseFromString(preClean, "text/html");

  doc.body.querySelectorAll("*").forEach((el) => {
    el.removeAttribute("class");
    el.removeAttribute("id");
    const style = el.getAttribute("style");
    if (style !== null) {
      const filtered = filterInlineStyleLocal(style);
      if (filtered) el.setAttribute("style", filtered);
      else el.removeAttribute("style");
    }
    if (el.tagName.toLowerCase() === "a") {
      const href = (el.getAttribute("href") ?? "").trim();
      if (isSafeSignatureLinkHref(href)) {
        el.setAttribute("href", href);
        el.setAttribute("rel", "noopener noreferrer");
      } else {
        el.removeAttribute("href");
      }
    }
  });

  const html_body = doc.body.innerHTML.trim();
  return {
    html_body,
    text_body: signatureHtmlToText(html_body),
    missing_image_count: countMissingSignatureImages(html_body),
    warnings,
  };
}

/**
 * Build the atomic Tiptap marker element for a signature block.
 * Tiptap's atomic `SignatureBlock` node reads `data-rf-sig-html` verbatim without parsing
 * or stripping nested tables, inline styles, or image dimensions.
 */
export function buildSignatureMarkerHtml(attrs: SignatureBlockAttrs): string {
  const sigId = escapeHtmlBasic(attrs.sigId || "");
  const sep = attrs.includeSeparator ? "1" : "0";
  const cust = attrs.customized ? ' data-rf-sig-custom="1"' : "";
  const encoded = encodeSignatureAttrHtml(attrs.rawHtml);
  return `<div data-rf-signature="1" data-rf-sig-id="${sigId}" data-rf-sig-sep="${sep}"${cust} data-rf-sig-html="${encoded}"></div>`;
}

export function buildSignatureBlockHtml(sig: Signature): string {
  const inner = sig.html_body.trim()
    ? sig.html_body
    : plainTextToSignatureHtml(sig.text_body);
  const sep = sig.include_separator ? SIG_SEPARATOR_HTML_DRAFT : "";
  return `<div data-rf-signature="1" data-rf-sig-id="${escapeHtmlBasic(sig.id)}" data-rf-sig-sep="${sig.include_separator ? "1" : "0"}">${sep}${inner}</div>`;
}

export function buildSignatureBlockText(sig: Signature | null | undefined): string {
  if (!sig) return "";
  const clean = sig.text_body.trim() || signatureHtmlToText(sig.html_body);
  if (!clean) return "";
  return sig.include_separator ? `${SIG_SEPARATOR_TEXT}${clean}` : `\r\n\r\n${clean}`;
}

export function buildSignatureBlockTextFromAttrs(attrs: SignatureBlockAttrs | null): string {
  if (!attrs) return "";
  const clean = signatureHtmlToText(attrs.rawHtml);
  if (!clean) return "";
  return attrs.includeSeparator ? `${SIG_SEPARATOR_TEXT}${clean}` : `\r\n\r\n${clean}`;
}

/**
 * Extract `SignatureBlockAttrs` from either:
 * - our atomic marker (`div[data-rf-signature="1"][data-rf-sig-html]`),
 * - a new persisted draft (`div[data-rf-signature="1"][data-rf-sig-sep]`), or
 * - a legacy v0.4.4 draft (`div[data-rf-signature="1"]` with `<hr id="FMSigSeperator">`).
 */
export function extractSignatureAttrsFromElement(el: Element): SignatureBlockAttrs {
  const sigId = el.getAttribute("data-rf-sig-id")?.trim() ?? "";
  const customized = el.getAttribute("data-rf-sig-custom") === "1";
  const encoded = el.getAttribute("data-rf-sig-html");
  if (encoded !== null) {
    return {
      sigId,
      rawHtml: decodeSignatureAttrHtml(encoded),
      includeSeparator: el.getAttribute("data-rf-sig-sep") === "1",
      customized,
    };
  }

  const clone = el.cloneNode(true) as Element;
  const sepAttr = el.getAttribute("data-rf-sig-sep");
  let includeSeparator = sepAttr === "1";
  const firstEl = clone.firstElementChild;
  if (
    firstEl &&
    firstEl.tagName.toLowerCase() === "hr" &&
    (firstEl.id === "FMSigSeperator" || firstEl.getAttribute("data-rf-sig-separator") === "1")
  ) {
    includeSeparator = sepAttr === null ? true : includeSeparator;
    firstEl.remove();
  }
  return {
    sigId,
    rawHtml: clone.innerHTML.trim(),
    includeSeparator,
    customized,
  };
}

export function hasSignatureBlock(rawHtml: string): boolean {
  if (!rawHtml) return false;
  return /data-rf-signature\s*=\s*["']1["']/i.test(rawHtml);
}

/**
 * Insert or replace the `[data-rf-signature]` atomic marker inside a compose HTML document
 * without disturbing user-typed body content or any reply/forward quote block below.
 */
export function applySignatureToHtml(
  rawHtml: string,
  sig: Signature | EffectiveSignature | SignatureBlockAttrs | null,
): string {
  const attrs: SignatureBlockAttrs | null = !sig
    ? null
    : "rawHtml" in sig
      ? sig
      : signatureToBlockAttrs(sig);
  if (typeof DOMParser === "undefined") {
    return attrs ? `${rawHtml}${buildSignatureMarkerHtml(attrs)}` : rawHtml;
  }
  const doc = new DOMParser().parseFromString(rawHtml || "<p></p>", "text/html");
  doc.querySelectorAll('[data-rf-signature="1"]').forEach((el) => el.remove());

  if (attrs) {
    const wrapper = doc.createElement("div");
    wrapper.setAttribute("data-rf-signature", "1");
    wrapper.setAttribute("data-rf-sig-id", attrs.sigId);
    wrapper.setAttribute("data-rf-sig-sep", attrs.includeSeparator ? "1" : "0");
    if (attrs.customized) wrapper.setAttribute("data-rf-sig-custom", "1");
    wrapper.setAttribute("data-rf-sig-html", encodeSignatureAttrHtml(attrs.rawHtml));
    const quoteAnchor = doc.body.querySelector(
      ".rf-quote-wrap, .rf-quote-divider, blockquote.rf-quote, blockquote",
    );
    if (quoteAnchor && quoteAnchor.parentNode === doc.body) {
      let insertBeforeNode: ChildNode = quoteAnchor;
      if (quoteAnchor.tagName.toLowerCase() === "blockquote") {
        const prev = quoteAnchor.previousElementSibling;
        if (prev && prev.tagName.toLowerCase() === "p" && isQuoteDividerText(prev.textContent ?? "")) {
          insertBeforeNode = prev;
        }
      }
      doc.body.insertBefore(wrapper, insertBeforeNode);
    } else {
      doc.body.appendChild(wrapper);
    }
  }

  return doc.body.innerHTML;
}

export function extractSignatureIdFromHtml(rawHtml: string): string | null {
  if (!rawHtml || typeof DOMParser === "undefined") return null;
  const doc = new DOMParser().parseFromString(rawHtml, "text/html");
  const sigEl = doc.body.querySelector('[data-rf-signature="1"]');
  const id = sigEl?.getAttribute("data-rf-sig-id")?.trim();
  return id && id !== "__legacy__" ? id : null;
}

export function splitQuotedHtmlFromDraft(rawHtml: string): { bodyHtml: string; quotedHtml: string } {
  if (!rawHtml || typeof DOMParser === "undefined") {
    return { bodyHtml: rawHtml, quotedHtml: "" };
  }
  const doc = new DOMParser().parseFromString(rawHtml, "text/html");
  const wrap = doc.body.querySelector(".rf-quote-wrap");
  if (wrap) {
    const quotedHtml = wrap.outerHTML;
    wrap.remove();
    return { bodyHtml: doc.body.innerHTML || "<p></p>", quotedHtml };
  }
  const divider = doc.body.querySelector(".rf-quote-divider");
  const quote = doc.body.querySelector("blockquote.rf-quote");
  if (divider && quote) {
    const quotedHtml = `${divider.outerHTML}${quote.outerHTML}`;
    divider.remove();
    quote.remove();
    return { bodyHtml: doc.body.innerHTML || "<p></p>", quotedHtml };
  }
  return { bodyHtml: rawHtml, quotedHtml: "" };
}

export function collectPresentCids(html: string): Set<string> {
  const present = new Set<string>();
  if (!html || typeof DOMParser === "undefined") return present;
  const doc = new DOMParser().parseFromString(html, "text/html");
  doc.querySelectorAll("img").forEach((img) => {
    const cidAttr = img.getAttribute("data-cid")?.trim();
    const src = img.getAttribute("src")?.trim() ?? "";
    const cidFromSrc = src.toLowerCase().startsWith("cid:") ? src.slice(4).trim() : "";
    const cid = cidAttr || cidFromSrc;
    if (cid) present.add(cid.replace(/^<|>$/g, "").trim());
  });
  return present;
}

/**
 * Expand atomic `SignatureBlock` markers into real HTML for either:
 * - `"draft"`: preserves `data-rf-signature="1"`, `data-rf-sig-id`, `data-rf-sig-sep`, and any
 *   missing-image placeholders so reopening the draft restores exact state.
 * - `"send"`: produces clean outgoing email HTML with ALL app-internal attributes, classes,
 *   and IDs removed (no `data-rf-*`, no `FMSigSeperator`, no `rf-sig-block`, no `rf-inline-img`),
 *   and drops any unreplaced missing-image placeholders.
 */
export function expandSignatureBlocksInHtml(
  rawHtml: string,
  mode: "draft" | "send",
): string {
  if (!rawHtml || typeof DOMParser === "undefined") return rawHtml;
  const doc = new DOMParser().parseFromString(rawHtml, "text/html");

  doc.body.querySelectorAll('[data-rf-signature="1"]').forEach((el) => {
    const attrs = extractSignatureAttrsFromElement(el);
    const outWrap = doc.createElement("div");
    if (mode === "draft") {
      outWrap.setAttribute("data-rf-signature", "1");
      if (attrs.sigId) outWrap.setAttribute("data-rf-sig-id", attrs.sigId);
      outWrap.setAttribute("data-rf-sig-sep", attrs.includeSeparator ? "1" : "0");
      if (attrs.customized) outWrap.setAttribute("data-rf-sig-custom", "1");
      const sep = attrs.includeSeparator ? SIG_SEPARATOR_HTML_DRAFT : "";
      outWrap.innerHTML = `${sep}${attrs.rawHtml}`;
    } else {
      const sep = attrs.includeSeparator ? SIG_SEPARATOR_HTML : "";
      outWrap.innerHTML = `${sep}${attrs.rawHtml}`;
      // Strip any unreplaced missing-image placeholders and internal attributes from sent email
      outWrap.querySelectorAll('img[data-rf-missing-img="1"]').forEach((img) => img.remove());
      outWrap.querySelectorAll("*").forEach((node) => {
        for (const attr of Array.from(node.attributes)) {
          if (attr.name.startsWith("data-rf-")) {
            node.removeAttribute(attr.name);
          }
        }
        if (node.id === "FMSigSeperator") node.removeAttribute("id");
      });
    }
    el.replaceWith(outWrap);
  });

  if (mode === "send") {
    doc.body.querySelectorAll('img[data-rf-missing-img="1"]').forEach((img) => img.remove());
    doc.body.querySelectorAll("*").forEach((node) => {
      if (node.id === "FMSigSeperator") node.removeAttribute("id");
      const cls = node.getAttribute("class");
      if (cls) {
        const cleanedClasses = cls
          .split(/\s+/)
          .filter(
            (c) =>
              c &&
              c !== "rf-inline-img" &&
              c !== "rf-sig-block" &&
              c !== "rf-quote-wrap" &&
              c !== "rf-quote-divider" &&
              c !== "rf-quote" &&
              c !== "rf-quote-meta",
          );
        if (cleanedClasses.length > 0) node.setAttribute("class", cleanedClasses.join(" "));
        else node.removeAttribute("class");
      }
      for (const attr of Array.from(node.attributes)) {
        if (attr.name.startsWith("data-rf-")) {
          node.removeAttribute(attr.name);
        }
      }
    });
  }

  return doc.body.innerHTML;
}

function hashInlineData(input: string): string {
  let h1 = 0x811c9dc5;
  let h2 = 0x01000193;
  for (let i = 0; i < input.length; i++) {
    const c = input.charCodeAt(i);
    h1 = Math.imul(h1 ^ c, 0x01000193);
    h2 = Math.imul(h2 ^ c, 0x85ebca6b);
  }
  return `${(h1 >>> 0).toString(36)}${(h2 >>> 0).toString(36)}_${input.length.toString(36)}`;
}

/**
 * Convert inline pasted `<img data-cid="...">` elements from `data:` preview URIs
 * to `cid:<id>` right before MIME/SMTP sending or draft saving.
 */
export function prepareHtmlForCidSend(
  html: string,
  attachments: ComposeAttachment[],
  stripDataCid = false,
): string {
  const inlineCids = new Set(
    attachments
      .filter((a) => a.is_inline && a.content_id)
      .map((a) => (a.content_id as string).trim().replace(/^<|>$/g, "").trim()),
  );
  if (typeof DOMParser === "undefined") return html;
  if (inlineCids.size === 0 && !stripDataCid) return html;

  const doc = new DOMParser().parseFromString(html, "text/html");
  doc.querySelectorAll("img").forEach((img) => {
    const cid = img.getAttribute("data-cid")?.trim().replace(/^<|>$/g, "").trim();
    if (cid && inlineCids.has(cid)) {
      img.setAttribute("src", `cid:${cid}`);
    }
    if (stripDataCid) {
      img.removeAttribute("data-cid");
    }
  });
  return doc.body.innerHTML;
}

/**
 * Full pipeline for preparing compose/quick-reply HTML + inline attachments for either
 * draft persistence or SMTP/MIME sending:
 * 1. Expands atomic `SignatureBlock` nodes (`mode: "draft" | "send"`).
 * 2. Converts every embedded raster `data:image/...;base64,...` `<img>` into a content-hashed
 *    `cid:` inline attachment, deduplicating identical images so each unique image is attached once.
 * 3. Rewrites `<img src="cid:...">` (and strips `data-cid` on `"send"`).
 * 4. Prunes orphaned inline attachments not referenced in the resulting HTML.
 */
export function prepareComposeHtmlAndAttachments(
  rawHtml: string,
  attachments: ComposeAttachment[],
  mode: "draft" | "send",
): { html: string; attachments: ComposeAttachment[] } {
  const expanded = expandSignatureBlocksInHtml(rawHtml, mode);
  if (typeof DOMParser === "undefined") {
    return { html: expanded, attachments };
  }

  const doc = new DOMParser().parseFromString(expanded || "<p></p>", "text/html");
  const nextAttachments: ComposeAttachment[] = [...attachments];
  const seenCidSet = new Set<string>();
  for (const att of nextAttachments) {
    if (att.is_inline && att.content_id) {
      seenCidSet.add(att.content_id.trim().replace(/^<|>$/g, "").trim());
    }
  }

  doc.querySelectorAll("img[src]").forEach((img) => {
    const src = (img.getAttribute("src") ?? "").trim();
    const existingCid = img.getAttribute("data-cid")?.trim().replace(/^<|>$/g, "").trim();
    if (!existingCid && /^data:image\/(?:png|jpeg|jpg|gif|webp|bmp);base64,/i.test(src)) {
      const match = src.match(/^data:(image\/[a-z0-9]+);base64,([\s\S]+)$/i);
      if (match) {
        const mime = match[1].toLowerCase() === "image/jpg" ? "image/jpeg" : match[1].toLowerCase();
        const b64 = match[2].replace(/\s+/g, "");
        const ext = mime.split("/")[1] === "jpeg" ? "jpg" : mime.split("/")[1] || "png";
        const hash = hashInlineData(b64);
        const cid = `inline_${hash}@rustyfox.local`;
        img.setAttribute("data-cid", cid);
        if (!seenCidSet.has(cid)) {
          seenCidSet.add(cid);
          const inSig = Boolean(img.closest('[data-rf-signature="1"]'));
          nextAttachments.push({
            id: `att_${hash}`,
            filename: img.getAttribute("alt")?.trim() || (inSig ? `signature_${hash.slice(0, 6)}.${ext}` : `image.${ext}`),
            content_type: mime,
            size_bytes: Math.floor((b64.length * 3) / 4),
            base64: b64,
            content_id: cid,
            is_inline: true,
            data_uri: `data:${mime};base64,${b64}`,
          });
        }
      }
    }
  });

  const normalizedHtml = doc.body.innerHTML;
  const presentCids = collectPresentCids(normalizedHtml);

  // Deduplicate inline attachments by normalized CID and prune unreferenced inline images
  const emittedCids = new Set<string>();
  const prunedAttachments = nextAttachments.filter((att) => {
    if (!att.is_inline) return true;
    const cid = att.content_id?.trim().replace(/^<|>$/g, "").trim();
    if (!cid || !presentCids.has(cid)) return false;
    if (emittedCids.has(cid)) return false;
    emittedCids.add(cid);
    return true;
  });

  const finalHtml = prepareHtmlForCidSend(normalizedHtml, prunedAttachments, mode === "send");
  return { html: finalHtml, attachments: prunedAttachments };
}

/**
 * Hydrate `<img src="cid:...">` back into `data:` URIs when reopening a persisted draft.
 */
export function hydrateDraftInlineImages(html: string, attachments: ComposeAttachment[]): string {
  const byCid = new Map<string, string>();
  for (const att of attachments) {
    if (att.is_inline && att.content_id && att.data_uri) {
      byCid.set(att.content_id.trim().replace(/^<|>$/g, "").trim(), att.data_uri);
    }
  }
  if (byCid.size === 0 || typeof DOMParser === "undefined") return html;

  const doc = new DOMParser().parseFromString(html, "text/html");
  doc.querySelectorAll("img").forEach((img) => {
    const cidAttr = img.getAttribute("data-cid")?.trim().replace(/^<|>$/g, "").trim();
    const src = img.getAttribute("src")?.trim() ?? "";
    const cidFromSrc = src.toLowerCase().startsWith("cid:")
      ? src.slice(4).trim().replace(/^<|>$/g, "").trim()
      : null;
    const cid = cidAttr || cidFromSrc;
    if (cid && byCid.has(cid)) {
      img.setAttribute("src", byCid.get(cid)!);
      img.setAttribute("data-cid", cid);
    }
  });
  return doc.body.innerHTML;
}

/**
 * Build a quick-reply outgoing payload (HTML + plaintext + deduplicated inline CID attachments)
 * consistent with ComposeTab whenever the account has a default reply signature (or legacy fallback).
 */
export function buildQuickReplyWithSignature(
  replyText: string,
  effectiveSig: EffectiveSignature | null,
): {
  text_body: string;
  html_body?: string;
  attachments: ComposeAttachment[];
} {
  if (!effectiveSig) {
    return { text_body: replyText, attachments: [] };
  }
  const attrs = signatureToBlockAttrs(effectiveSig);
  const leadHtml = `<p>${escapeHtmlBasic(replyText).replace(/\r\n/g, "\n").replace(/\n/g, "<br/>")}</p>`;
  const combined = `${leadHtml}${buildSignatureMarkerHtml(attrs)}`;
  const { html, attachments } = prepareComposeHtmlAndAttachments(combined, [], "send");
  const sigText = buildSignatureBlockTextFromAttrs(attrs);
  const text_body = sigText ? `${replyText}${sigText}` : replyText;
  return {
    text_body,
    html_body: html,
    attachments,
  };
}

export function isQuoteDividerText(rawText: string): boolean {
  const trimmed = rawText.trim();
  if (!trimmed) return false;
  return (
    /^[-—–]{3,}\s*(?:原始邮件|转发邮件|Original\s+Message|Forwarded\s+Message|Original|Forwarded)?\s*[-—–]{3,}$/i.test(
      trimmed,
    ) ||
    /^On\s+.+\s+wrote:\s*$/i.test(trimmed) ||
    /^在\s+.+\s*写道[:：]\s*$/.test(trimmed)
  );
}

function parseDimensionCssValue(raw: string | null | undefined): { css: string; px: number | null } | null {
  if (!raw) return null;
  const trimmed = raw.trim();
  if (!trimmed) return null;
  if (/^\d+(?:\.\d+)?$/.test(trimmed)) {
    const n = Math.round(Number(trimmed));
    if (n >= 8 && n <= 1600) return { css: `${n}px`, px: n };
    return null;
  }
  const pxMatch = trimmed.match(/^(\d+(?:\.\d+)?)px$/i);
  if (pxMatch) {
    const n = Math.round(Number(pxMatch[1]));
    if (n >= 8 && n <= 1600) return { css: `${n}px`, px: n };
    return null;
  }
  return null;
}

/**
 * Transform canonical `<img data-rf-missing-img="1" ...>` tags into clean non-`<img>`
 * visual placeholder boxes (dashed frame + pure-CSS picture icon + localized label) so
 * Chromium/Edge never draws a broken-image icon inside the signature canvas or preview.
 * Original `<img>` markup is preserved verbatim in `data-rf-orig-img` for lossless readback.
 */
export function renderMissingImgPlaceholdersForDisplay(
  html: string,
  missingLabel = "点击补图",
): string {
  if (!html || !html.includes("data-rf-missing-img")) return html;
  if (typeof DOMParser === "undefined") return html;
  const doc = new DOMParser().parseFromString(html, "text/html");
  let changed = false;

  doc.body.querySelectorAll('img[data-rf-missing-img="1"]').forEach((img) => {
    changed = true;
    const origOuter = img.outerHTML;
    const reason = img.getAttribute("data-rf-missing-reason") ?? "local";
    const alt = img.getAttribute("alt")?.trim() ?? "";

    const wAttr = parseDimensionCssValue(img.getAttribute("width"));
    const hAttr = parseDimensionCssValue(img.getAttribute("height"));
    const styleEl = img as HTMLElement;
    const wStyle = parseDimensionCssValue(styleEl.style?.width);
    const hStyle = parseDimensionCssValue(styleEl.style?.height);
    const widthSpec = wAttr ?? wStyle;
    const heightSpec = hAttr ?? hStyle;

    const styleParts: string[] = [];
    if (widthSpec) styleParts.push(`width:${widthSpec.css}`);
    else styleParts.push("min-width:104px");
    if (heightSpec) styleParts.push(`height:${heightSpec.css}`);
    else styleParts.push("min-height:36px");

    const isTiny =
      (widthSpec?.px !== null && widthSpec?.px !== undefined && widthSpec.px < 72) ||
      (heightSpec?.px !== null && heightSpec?.px !== undefined && heightSpec.px < 24);

    const wrap = doc.createElement("span");
    wrap.className = isTiny ? "rf-missing-img-box rf-missing-img-compact" : "rf-missing-img-box";
    wrap.setAttribute("data-rf-missing-wrap", "1");
    wrap.setAttribute("data-rf-missing-reason", reason);
    wrap.setAttribute("data-rf-orig-img", encodeSignatureAttrHtml(origOuter));
    if (alt) wrap.setAttribute("data-rf-alt", alt);
    if (widthSpec?.px) wrap.setAttribute("data-rf-w", String(widthSpec.px));
    wrap.setAttribute("contenteditable", "false");
    wrap.setAttribute("role", "button");
    wrap.setAttribute("tabindex", "0");
    wrap.setAttribute("aria-label", alt ? `${missingLabel}: ${alt}` : missingLabel);
    wrap.setAttribute("title", alt ? `${missingLabel} (${alt})` : missingLabel);
    wrap.setAttribute("style", styleParts.join(";"));

    const glyph = doc.createElement("span");
    glyph.className = "rf-missing-img-glyph";
    glyph.setAttribute("aria-hidden", "true");
    wrap.appendChild(glyph);

    if (!isTiny) {
      const labelSpan = doc.createElement("span");
      labelSpan.className = "rf-missing-img-text";
      labelSpan.textContent = missingLabel;
      wrap.appendChild(labelSpan);
    }

    img.replaceWith(wrap);
  });

  return changed ? doc.body.innerHTML : html;
}

/**
 * Restore all display placeholder wrappers (`[data-rf-missing-wrap="1"]`) back to their
 * canonical `<img data-rf-missing-img="1" ...>` elements before persisting or switching to source mode.
 */
export function restoreMissingImgPlaceholders(root: HTMLElement): void {
  if (typeof DOMParser === "undefined") return;
  root.querySelectorAll('[data-rf-missing-wrap="1"]').forEach((wrap) => {
    const encoded = wrap.getAttribute("data-rf-orig-img") ?? "";
    const decoded = decodeSignatureAttrHtml(encoded);
    if (decoded) {
      const parsed = new DOMParser().parseFromString(decoded, "text/html");
      const origImg = parsed.body.querySelector("img");
      if (origImg) {
        origImg.removeAttribute("data-rf-selected");
        wrap.replaceWith(root.ownerDocument.importNode(origImg, true));
        return;
      }
    }
    const fallback = root.ownerDocument.createElement("img");
    fallback.setAttribute("data-rf-missing-img", "1");
    fallback.setAttribute(
      "data-rf-missing-reason",
      wrap.getAttribute("data-rf-missing-reason") ?? "local",
    );
    wrap.replaceWith(fallback);
  });
}

/**
 * Rebuild the original `<img>` from a missing-image placeholder wrapper with a newly validated
 * `data:image/...` URI while preserving original `width`, `height`, `style`, `alt`, `border`, and `align`.
 */
export function buildImgElementFromPlaceholder(
  doc: Document,
  wrap: Element,
  validDataUri: string,
): HTMLImageElement {
  let img: HTMLImageElement | null = null;
  const encoded = wrap.getAttribute("data-rf-orig-img") ?? "";
  const decoded = decodeSignatureAttrHtml(encoded);
  if (decoded && typeof DOMParser !== "undefined") {
    const parsed = new DOMParser().parseFromString(decoded, "text/html");
    const orig = parsed.body.querySelector("img");
    if (orig) {
      img = doc.importNode(orig, true) as HTMLImageElement;
    }
  }
  if (!img) {
    img = doc.createElement("img");
  }
  img.setAttribute("src", validDataUri);
  img.removeAttribute("data-rf-missing-img");
  img.removeAttribute("data-rf-missing-reason");
  img.removeAttribute("data-rf-selected");
  return img;
}

/**
 * Build an isolated `srcDoc` for rendering or visually editing a signature on a crisp `#FFFFFF`
 * paper surface with strict CSP (zero script execution, zero remote resource loading).
 */
export function buildSignatureIframeSrcDoc(
  innerHtml: string,
  opts?: {
    includeSeparator?: boolean;
    editable?: boolean;
    padding?: string;
    minHeightPx?: number;
    missingLabel?: string;
  },
): string {
  const editable = Boolean(opts?.editable);
  const padding = opts?.padding ?? "10px 12px";
  const minHeight = opts?.minHeightPx ?? (editable ? 140 : 48);
  const sep = opts?.includeSeparator ? SIG_SEPARATOR_HTML : "";
  const displayHtml = renderMissingImgPlaceholdersForDisplay(
    innerHtml,
    opts?.missingLabel ?? "点击补图",
  );
  const bodyContent = editable
    ? `<div id="rf-sig-canvas" contenteditable="true" spellcheck="true">${displayHtml}</div>`
    : `<div id="rf-sig-canvas">${sep}${displayHtml}</div>`;

  return `<!doctype html><html><head><meta charset="utf-8" /><meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src data:; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none';" /><style>
:root { color-scheme: light; }
html, body {
  margin: 0;
  padding: 0;
  background: #ffffff;
  color: #171719;
  font-family: "Segoe UI Variable Text", "Microsoft YaHei UI", Arial, system-ui, sans-serif;
  font-size: 13px;
  line-height: 1.5;
  -webkit-font-smoothing: antialiased;
}
#rf-sig-canvas {
  box-sizing: border-box;
  min-height: ${minHeight}px;
  padding: ${padding};
  outline: none;
  word-break: break-word;
}
#rf-sig-canvas img {
  max-width: 100%;
}
#rf-sig-canvas .rf-missing-img-box {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 6px;
  box-sizing: border-box;
  padding: 4px 8px;
  border: 1.5px dashed #b43a0a;
  border-radius: 4px;
  background: #fff7ed;
  color: #9a3412;
  font-family: "Segoe UI Variable Text", "Microsoft YaHei UI", Arial, sans-serif;
  font-size: 11px;
  font-weight: 500;
  line-height: 1.2;
  cursor: pointer;
  vertical-align: middle;
  overflow: hidden;
  white-space: nowrap;
  user-select: none;
}
#rf-sig-canvas .rf-missing-img-box:hover {
  background: #ffedd5;
  border-color: #9a3412;
}
#rf-sig-canvas .rf-missing-img-box:focus-visible {
  outline: 2px solid #0b63a8;
  outline-offset: 2px;
}
#rf-sig-canvas .rf-missing-img-box.rf-missing-img-compact {
  padding: 2px 4px;
  gap: 0;
}
#rf-sig-canvas .rf-missing-img-glyph {
  position: relative;
  display: inline-block;
  width: 15px;
  height: 12px;
  flex-shrink: 0;
  border: 1.5px solid #b43a0a;
  border-radius: 2px;
  background: #ffffff;
  box-sizing: border-box;
}
#rf-sig-canvas .rf-missing-img-glyph::before {
  content: "";
  position: absolute;
  top: 1.5px;
  left: 2px;
  width: 2.5px;
  height: 2.5px;
  border-radius: 50%;
  background: #b43a0a;
}
#rf-sig-canvas .rf-missing-img-glyph::after {
  content: "";
  position: absolute;
  right: 1.5px;
  bottom: 1px;
  width: 0;
  height: 0;
  border-left: 4px solid transparent;
  border-right: 3px solid transparent;
  border-bottom: 5px solid #b43a0a;
}
#rf-sig-canvas .rf-missing-img-text {
  overflow: hidden;
  text-overflow: ellipsis;
}
#rf-sig-canvas img[data-rf-selected="1"],
#rf-sig-canvas .rf-missing-img-box[data-rf-selected="1"] {
  outline: 2px solid #0b63a8;
  outline-offset: 2px;
}
a { color: #0b63a8; }
</style></head><body>${bodyContent}</body></html>`;
}
