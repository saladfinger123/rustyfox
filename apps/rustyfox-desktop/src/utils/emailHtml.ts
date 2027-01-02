import DOMPurify from "dompurify";
import { translate } from "../i18n";
import type { AttachmentMeta, RemoteImagePolicy, ResolvedLanguage } from "../types";
import { buildHighlightPattern, extractHighlightTerms } from "./mail";
import {
  analyzeHtmlRemoteImages,
  extractRemoteUrlsFromCss,
  isKnownTrackingPixelUrl,
  isTinyTrackingImage,
  stripTrackingPixelsFromHtml,
} from "./trackingPixels";

export {
  analyzeHtmlRemoteImages,
  extractHighlightTerms,
  isKnownTrackingPixelUrl,
  stripTrackingPixelsFromHtml,
};

export function formatDateTime(ts: number): string {
  const d = new Date(ts * 1000);
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}


export function applyTextNodeHighlights(html: string, terms: string[]): string {
  if (terms.length === 0) return html;
  try {
    const doc = new DOMParser().parseFromString(html, "text/html");
    const escaped = terms.map((t) => buildHighlightPattern(t));
    const regex = new RegExp(`(${escaped.join("|")})`, "gi");
    const walker = doc.createTreeWalker(doc.body, NodeFilter.SHOW_TEXT);
    const textNodes: Text[] = [];
    let current = walker.nextNode();
    while (current) {
      const parentTag = current.parentElement?.tagName;
      if (
        parentTag !== "SCRIPT" &&
        parentTag !== "STYLE" &&
        parentTag !== "MARK" &&
        current.nodeValue &&
        regex.test(current.nodeValue)
      ) {
        textNodes.push(current as Text);
      }
      regex.lastIndex = 0;
      current = walker.nextNode();
    }
    for (const node of textNodes) {
      const val = node.nodeValue ?? "";
      regex.lastIndex = 0;
      const parts = val.split(regex);
      if (parts.length <= 1) continue;
      const frag = doc.createDocumentFragment();
      parts.forEach((part, idx) => {
        if (!part) return;
        if (idx % 2 === 1) {
          const mark = doc.createElement("mark");
          mark.className = "rf-hl";
          mark.textContent = part;
          frag.appendChild(mark);
        } else {
          frag.appendChild(doc.createTextNode(part));
        }
      });
      node.parentNode?.replaceChild(frag, node);
    }
    return doc.body.innerHTML;
  } catch {
    return html;
  }
}

const NAMED_COLORS: Record<string, [number, number, number]> = {
  black: [0, 0, 0],
  white: [255, 255, 255],
  gray: [128, 128, 128],
  grey: [128, 128, 128],
  darkgray: [169, 169, 169],
  darkgrey: [169, 169, 169],
  dimgray: [105, 105, 105],
  dimgrey: [105, 105, 105],
  silver: [192, 192, 192],
  lightgray: [211, 211, 211],
  lightgrey: [211, 211, 211],
  gainsboro: [220, 220, 220],
  whitesmoke: [245, 245, 245],
  snow: [255, 250, 250],
  ivory: [255, 255, 240],
  beige: [245, 245, 220],
  cornsilk: [255, 248, 220],
  linen: [250, 240, 230],
  aliceblue: [240, 248, 255],
  ghostwhite: [248, 248, 255],
  floralwhite: [255, 250, 240],
  seashell: [255, 245, 238],
  navy: [0, 0, 128],
  darkblue: [0, 0, 139],
  midnightblue: [25, 25, 112],
  darkslategray: [47, 79, 79],
  darkslategrey: [47, 79, 79],
  maroon: [128, 0, 0],
  darkred: [139, 0, 0],
};

function parseCssColor(raw: string): { r: number; g: number; b: number; a: number } | null {
  const val = raw.trim().toLowerCase().replace(/\s*!important\s*$/, "");
  if (!val || val === "transparent" || val === "inherit" || val === "initial" || val === "none") {
    return null;
  }
  const named = NAMED_COLORS[val];
  if (named) return { r: named[0], g: named[1], b: named[2], a: 1 };
  const hex = val.match(/^#([0-9a-f]{3,8})$/);
  if (hex) {
    const h = hex[1];
    if (h.length === 3 || h.length === 4) {
      return {
        r: parseInt(h[0] + h[0], 16),
        g: parseInt(h[1] + h[1], 16),
        b: parseInt(h[2] + h[2], 16),
        a: h.length === 4 ? parseInt(h[3] + h[3], 16) / 255 : 1,
      };
    }
    if (h.length === 6 || h.length === 8) {
      return {
        r: parseInt(h.slice(0, 2), 16),
        g: parseInt(h.slice(2, 4), 16),
        b: parseInt(h.slice(4, 6), 16),
        a: h.length === 8 ? parseInt(h.slice(6, 8), 16) / 255 : 1,
      };
    }
  }
  const rgb = val.match(/^rgba?\(\s*([0-9.]+)\s*[,\s]\s*([0-9.]+)\s*[,\s]\s*([0-9.]+)(?:\s*[,/]\s*([0-9.]+%?))?\s*\)$/);
  if (rgb) {
    let a = 1;
    if (rgb[4]) {
      a = rgb[4].endsWith("%") ? parseFloat(rgb[4]) / 100 : parseFloat(rgb[4]);
    }
    return {
      r: Math.min(255, Math.max(0, Number(rgb[1]))),
      g: Math.min(255, Math.max(0, Number(rgb[2]))),
      b: Math.min(255, Math.max(0, Number(rgb[3]))),
      a,
    };
  }
  return null;
}

function relativeLuminance(r: number, g: number, b: number): number {
  const lin = (c: number) => {
    const v = c / 255;
    return v <= 0.03928 ? v / 12.92 : Math.pow((v + 0.055) / 1.055, 2.4);
  };
  return 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b);
}

function colorSaturation(r: number, g: number, b: number): number {
  const max = Math.max(r, g, b) / 255;
  const min = Math.min(r, g, b) / 255;
  if (max === 0 || max === min) return 0;
  // Use HSV saturation so near-white tinted surfaces (#f8fafc, #f1f5f9) stay neutral rather than inflating HSL saturation.
  return (max - min) / max;
}

export function adaptHtmlForDarkPaper(doc: Document): void {
  const adjustNode = (el: HTMLElement, insidePreservedSurface: boolean) => {
    const rawBg = el.style.backgroundColor || el.getAttribute("bgcolor") || "";
    const parsedBg = parseCssColor(rawBg);
    let childPreserved = insidePreservedSurface;

    if (parsedBg && parsedBg.a > 0.15) {
      const lum = relativeLuminance(parsedBg.r, parsedBg.g, parsedBg.b);
      const sat = colorSaturation(parsedBg.r, parsedBg.g, parsedBg.b);
      const chroma = (Math.max(parsedBg.r, parsedBg.g, parsedBg.b) - Math.min(parsedBg.r, parsedBg.g, parsedBg.b)) / 255;
      if (lum > 0.72 && (sat < 0.25 || chroma < 0.12)) {
        // Remap bright white/light neutral container surfaces to dark paper
        el.style.backgroundColor = lum > 0.9 ? "#1d1d20" : "#26262a";
        if (el.hasAttribute("bgcolor")) el.removeAttribute("bgcolor");
        childPreserved = false;
      } else if (lum > 0.55 || sat >= 0.25) {
        // Keep brand CTA button / colored alert background and ensure light preserved surfaces don't inherit white dark-paper ink
        if (lum > 0.55 && !el.style.color && !(el.tagName === "FONT" && el.hasAttribute("color"))) {
          el.style.color = "#171719";
        }
        childPreserved = true;
      } else if (lum < 0.12 && sat < 0.2) {
        el.style.backgroundColor = "#222226";
        if (el.hasAttribute("bgcolor")) el.removeAttribute("bgcolor");
        childPreserved = false;
      }
    }

    if (!childPreserved) {
      const rawColor =
        el.style.color || (el.tagName === "FONT" ? el.getAttribute("color") ?? "" : "");
      const parsedColor = parseCssColor(rawColor);
      if (parsedColor) {
        const lum = relativeLuminance(parsedColor.r, parsedColor.g, parsedColor.b);
        const sat = colorSaturation(parsedColor.r, parsedColor.g, parsedColor.b);
        if (lum < 0.28) {
          if (sat < 0.25) {
            el.style.color = lum < 0.08 ? "#eaeaea" : "#b8b8b8";
          } else {
            // Brighten dark saturated brand links/accents on dark paper
            el.style.color = `rgb(${Math.min(255, Math.round(parsedColor.r * 0.55 + 115))}, ${Math.min(255, Math.round(parsedColor.g * 0.55 + 115))}, ${Math.min(255, Math.round(parsedColor.b * 0.55 + 115))})`;
          }
          if (el.tagName === "FONT" && el.hasAttribute("color")) {
            el.removeAttribute("color");
          }
        }
      }

      for (const prop of [
        "borderColor",
        "borderTopColor",
        "borderRightColor",
        "borderBottomColor",
        "borderLeftColor",
      ] as const) {
        const rawBorder = el.style[prop];
        if (rawBorder) {
          const bc = parseCssColor(rawBorder);
          if (bc && relativeLuminance(bc.r, bc.g, bc.b) > 0.72) {
            el.style[prop] = "#2e2e2e";
          }
        }
      }
    }

    for (const child of Array.from(el.children)) {
      if (child instanceof HTMLElement) {
        adjustNode(child, childPreserved);
      }
    }
  };

  if (doc.body) {
    adjustNode(doc.body, false);
  }
}

export function escapeHtmlPlain(s: string): string {
  return s
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;");
}

function linkifyPlainLine(escapedLine: string): string {
  return escapedLine.replace(
    /((?:https?:\/\/|mailto:)[^\s<>"'\u3002\uff0c\uff1b\uff1a\uff1f\uff01\u3001\uff08\uff09\u3010\u3011\u300a\u300b]+)/gi,
    (match) => {
      const stripped = match.replace(/[.,);:!?]+$/, "");
      const suffix = match.slice(stripped.length);
      return `<a href="${stripped}">${stripped}</a>${suffix}`;
    },
  );
}

export function formatPlaintextToSafeHtml(textBody: string): string {
  const lines = textBody.replace(/\r\n/g, "\n").split("\n");
  const blocks: string[] = [];
  let quoteBuf: string[] = [];
  let textBuf: string[] = [];

  const flushText = () => {
    if (textBuf.length === 0) return;
    blocks.push(`<div class="rf-plain-seg">${textBuf.join("\n")}</div>`);
    textBuf = [];
  };
  const flushQuote = () => {
    if (quoteBuf.length === 0) return;
    blocks.push(`<blockquote class="rf-quote rf-plain-quote">${quoteBuf.join("\n")}</blockquote>`);
    quoteBuf = [];
  };

  for (const line of lines) {
    const trimmedStart = line.trimStart();
    if (trimmedStart.startsWith("&gt;") || trimmedStart.startsWith(">")) {
      flushText();
      quoteBuf.push(linkifyPlainLine(escapeHtmlPlain(line)));
    } else {
      flushQuote();
      textBuf.push(linkifyPlainLine(escapeHtmlPlain(line)));
    }
  }
  flushText();
  flushQuote();
  return `<div class="rf-plain-body">${blocks.join("")}</div>`;
}

export function buildSandboxedSrcDoc(
  bodyHtml: string,
  fontSize: number,
  darkPaper: boolean,
  collapseQuotes: boolean,
  highlightTerms: string[] = [],
  lang: ResolvedLanguage = "zh-CN",
  compactPadding = false,
): string {
  let clean = DOMPurify.sanitize(bodyHtml, {
    USE_PROFILES: { html: true },
    FORBID_TAGS: ["script", "iframe", "object", "embed", "form"],
    FORBID_ATTR: ["onerror", "onload", "onclick", "onmouseover"],
  });
  if (darkPaper) {
    try {
      const darkDoc = new DOMParser().parseFromString(clean, "text/html");
      adaptHtmlForDarkPaper(darkDoc);
      clean = darkDoc.body.innerHTML;
    } catch {
      // Fallback to CSS base colors
    }
  }
  if (highlightTerms.length > 0) {
    clean = applyTextNodeHighlights(clean, highlightTerms);
  }
  const bg = darkPaper ? "#1d1d20" : "#ffffff";
  const fg = darkPaper ? "#e6e6ea" : "#171719";
  const muted = darkPaper ? "#9e9da6" : "#595962";
  const border = darkPaper ? "#2c2c31" : "#e4e4e1";
  const quoteBorder = darkPaper ? "#3e3e44" : "#dadad6";
  const linkColor = darkPaper ? "#74a8fa" : "#0b63a8";
  const markBg = darkPaper ? "#664d03" : "#fef08a";
  const markFg = darkPaper ? "#fff8dc" : "#171719";
  const quoteCollapseCss = collapseQuotes
    ? `.rf-quote-wrap, .rf-quote, .rf-quote-divider, .gmail_quote, .yahoo_quoted, blockquote[type="cite"], #divRplyFwdMsg { display: none; }`
    : "";
  const darkBaseCss = darkPaper
    ? `html { color-scheme: dark; }
  th { background-color: #26262a; font-weight: 600; }
  table, th, td { border-color: ${border} !important; }
  .rf-quote-meta, .rf-quote-divider { color: ${muted} !important; }
  blockquote.rf-quote { border-left-color: ${quoteBorder} !important; }`
    : `html { color-scheme: light; }
  .rf-quote-meta { color: #595962; }`;

  const bodyLayoutCss = compactPadding
    ? `body { padding: 4px 0 6px; font-family: "Segoe UI Variable Text", "Microsoft YaHei UI", system-ui, sans-serif; font-size: ${fontSize}px; line-height: 1.7; word-break: break-word; overflow-wrap: anywhere; }
  body > :first-child, body > div > :first-child { margin-top: 0; }
  body > :last-child, body > div > :last-child { margin-bottom: 0; }`
    : `body { max-width: 860px; margin: 0 auto; padding: 14px 36px 28px; font-family: "Segoe UI Variable Text", "Microsoft YaHei UI", system-ui, sans-serif; font-size: ${fontSize}px; line-height: 1.7; word-break: break-word; overflow-wrap: anywhere; }
  body > :first-child, body > div > :first-child { margin-top: 0; }
  @media (max-width: 680px) { body { padding: 12px 20px 24px; } }`;

  return `<!doctype html>
<html lang="${lang}">
<head>
<meta charset="utf-8" />
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src data: cid:; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none';" />
<style>
  *, *::before, *::after { box-sizing: border-box; }
  ${darkBaseCss}
  html, body { margin: 0; padding: 0; background: ${bg}; color: ${fg}; }
  ${bodyLayoutCss}
  a { color: ${linkColor}; text-decoration: underline; text-underline-offset: 2px; }
  img { max-width: 100%; height: auto; }
  img[data-rf-blocked="1"] { display: inline-block; padding: 2px 6px; border: 1px dashed ${border}; border-radius: 4px; font-size: 11px; color: ${muted}; }
  table { max-width: 100%; border-color: ${border}; border-collapse: collapse; }
  pre { overflow-x: auto; max-width: 100%; white-space: pre-wrap; padding: 10px 12px; border-radius: 6px; background: ${darkPaper ? "#26262a" : "#f3f3f2"}; border: 1px solid ${border}; font-family: "Cascadia Mono", Consolas, monospace; font-size: 0.9em; }
  hr { border: 0; border-top: 1px solid ${border}; margin: 14px 0; }
  .rf-plain-body { white-space: pre-wrap; overflow-wrap: anywhere; max-width: 78ch; }
  blockquote { margin: 12px 0; padding: 6px 12px; border-left: 2px solid ${quoteBorder}; color: ${muted}; }
  ${quoteCollapseCss}
  mark.rf-hl { background: ${markBg}; color: ${markFg}; padding: 0 2px; border-radius: 2px; }
  code { font-family: "Cascadia Mono", Consolas, monospace; font-size: 0.92em; padding: 1px 4px; border-radius: 3px; background: ${darkPaper ? "#242424" : "#f2f2f2"}; }
</style>
</head>
<body>${clean}</body>
</html>`;
}

export type RemoteImageBlockReason =
  | "sender_auth_fail"
  | "junk_folder"
  | "trusted_auth_unverifiable"
  | "untrusted_sender";

export interface RemoteImageDecision {
  allowed: boolean;
  reason: RemoteImageBlockReason | null;
}

/**
 * Single source of truth for whether a message may load remote images through the local proxy.
 * Shared across single-message view, stacked conversation cards, and print rendering.
 */
export function evaluateRemoteImagePolicy(params: {
  header: { from_addr?: string; sender_auth?: string; folder_id?: string } | undefined;
  policy: RemoteImagePolicy;
  allowForMessage: boolean;
  trustedSet: ReadonlySet<string>;
  junkFolderIds: ReadonlySet<string>;
}): RemoteImageDecision {
  const { header, policy, allowForMessage, trustedSet, junkFolderIds } = params;
  if (!header) return { allowed: false, reason: null };
  if (allowForMessage) return { allowed: true, reason: null };

  const senderAuth = header.sender_auth ?? "unverifiable";
  const isJunk = Boolean(header.folder_id && junkFolderIds.has(header.folder_id));
  const isTrusted = Boolean(header.from_addr && trustedSet.has(header.from_addr.trim().toLowerCase()));

  if (policy === "always") {
    if (senderAuth === "fail") {
      return { allowed: false, reason: "sender_auth_fail" };
    }
    if (isJunk) {
      return { allowed: false, reason: "junk_folder" };
    }
    return { allowed: true, reason: null };
  }

  // Default "trusted_only" behavior: auto-load ONLY when sender is allowlisted AND auth passed.
  if (isTrusted) {
    if (senderAuth === "pass") {
      return { allowed: true, reason: null };
    }
    if (senderAuth === "fail") {
      return { allowed: false, reason: "sender_auth_fail" };
    }
    return { allowed: false, reason: "trusted_auth_unverifiable" };
  }
  return { allowed: false, reason: "untrusted_sender" };
}

export interface PrepareBodyRemoteOptions {
  blockTrackingPixels?: boolean;
  blockedTrackerUrls?: ReadonlySet<string>;
}

export function prepareBodyHtmlWithRemoteImages(
  sanitizedHtml: string | null,
  textBody: string,
  shouldLoadRemote: boolean,
  resolvedImages: Record<string, string>,
  blockedImageAlt = translate("zh-CN", "reading.blockedImageAlt"),
  remoteFetchState: "idle" | "loading" | "done" = "done",
  loadingImageAlt = translate("zh-CN", "reading.loadingImageAlt"),
  failedImageAlt = translate("zh-CN", "reading.failedImageAlt"),
  options?: PrepareBodyRemoteOptions,
): { html: string; isPlainText: boolean } {
  if (!sanitizedHtml || !sanitizedHtml.trim()) {
    return { html: formatPlaintextToSafeHtml(textBody), isPlainText: true };
  }
  const blockTrackingPixels = options?.blockTrackingPixels ?? true;
  const trackerSet: ReadonlySet<string> = blockTrackingPixels
    ? (options?.blockedTrackerUrls ??
      new Set(analyzeHtmlRemoteImages(sanitizedHtml, true).trackerUrls))
    : new Set<string>();
  try {
    const doc = new DOMParser().parseFromString(sanitizedHtml, "text/html");
    doc.querySelectorAll("img").forEach((img) => {
      if (img.hasAttribute("srcset")) {
        img.removeAttribute("srcset");
      }
      const origSrc = (img.getAttribute("src") ?? "").trim();
      if (!/^https?:\/\//i.test(origSrc)) return;
      if (blockTrackingPixels && trackerSet.has(origSrc)) {
        img.removeAttribute("src");
        img.removeAttribute("data-rf-blocked");
        (img as HTMLElement).style.display = "none";
        return;
      }
      const resolved = shouldLoadRemote ? resolvedImages[origSrc] : undefined;
      if (resolved) {
        img.setAttribute("src", resolved);
        img.removeAttribute("data-rf-blocked");
      } else {
        const isTinyBlocked = isTinyTrackingImage(img);
        img.removeAttribute("src");
        if (isTinyBlocked) {
          (img as HTMLElement).style.display = "none";
          return;
        }
        img.setAttribute("data-rf-blocked", "1");
        if (!img.getAttribute("alt")) {
          if (!shouldLoadRemote) {
            img.setAttribute("alt", blockedImageAlt);
          } else if (remoteFetchState === "loading") {
            img.setAttribute("alt", loadingImageAlt);
          } else {
            img.setAttribute("alt", failedImageAlt);
          }
        }
      }
    });
    doc.querySelectorAll("source[srcset]").forEach((srcEl) => {
      srcEl.removeAttribute("srcset");
    });
    doc.querySelectorAll("[background]").forEach((el) => {
      const bg = (el.getAttribute("background") ?? "").trim();
      if (!/^https?:\/\//i.test(bg)) return;
      if (blockTrackingPixels && trackerSet.has(bg)) {
        el.removeAttribute("background");
        return;
      }
      const resolved = shouldLoadRemote ? resolvedImages[bg] : undefined;
      if (resolved) {
        el.setAttribute("background", resolved);
      } else {
        el.removeAttribute("background");
      }
    });
    doc.querySelectorAll("[style]").forEach((el) => {
      const styleAttr = el.getAttribute("style") ?? "";
      if (!/url\s*\(/i.test(styleAttr)) return;
      const remoteUrls = extractRemoteUrlsFromCss(styleAttr);
      if (remoteUrls.length === 0) return;
      const rewrittenDecls: string[] = [];
      for (const decl of styleAttr.split(";")) {
        const trimmed = decl.trim();
        if (!trimmed) continue;
        const declUrls = extractRemoteUrlsFromCss(trimmed);
        if (declUrls.length === 0) {
          rewrittenDecls.push(trimmed);
          continue;
        }
        if (blockTrackingPixels && declUrls.some((u) => trackerSet.has(u))) {
          continue;
        }
        if (!shouldLoadRemote) {
          continue;
        }
        let replaced = trimmed;
        let allResolved = true;
        for (const u of declUrls) {
          const dataUri = resolvedImages[u];
          if (!dataUri) {
            allResolved = false;
            break;
          }
          replaced = replaced.split(u).join(dataUri);
        }
        if (allResolved) {
          rewrittenDecls.push(replaced);
        }
      }
      if (rewrittenDecls.length > 0) {
        el.setAttribute("style", rewrittenDecls.join("; "));
      } else {
        el.removeAttribute("style");
      }
    });
    return { html: doc.body.innerHTML, isPlainText: false };
  } catch {
    return { html: sanitizedHtml, isPlainText: false };
  }
}

export function safeEmlFilename(subject: string, id: string): string {
  const clean = subject.replace(/[<>:"/\\|?*]/g, "_").trim().slice(0, 60);
  return `${clean || id}.eml`;
}

export function filterVisibleAttachments(attachments: AttachmentMeta[], htmlBody: string | null | undefined): AttachmentMeta[] {
  if (!attachments.length) return attachments;
  const html = htmlBody ?? "";
  return attachments.filter((att) => {
    if (att.is_inline) return false;
    const cid = att.content_id?.trim().replace(/^<|>$/g, "").trim();
    if (!cid) return true;
    const escaped = cid.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
    return !new RegExp(`cid:${escaped}(?:$|["'\\s>/?#&])`, "i").test(html);
  });
}

export function isTnefAttachmentMeta(att: AttachmentMeta): boolean {
  const ct = (att.content_type || "").split(";")[0].trim().toLowerCase();
  if (ct === "application/ms-tnef" || ct === "application/vnd.ms-tnef") {
    return true;
  }
  return (att.filename || "").trim().toLowerCase() === "winmail.dat";
}

