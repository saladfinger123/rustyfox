import DOMPurify from "dompurify";
import type { ComposeAttachment, Signature } from "../types";

export const SIG_SEPARATOR_HTML =
  '<hr id="FMSigSeperator" style="width: 210px; height: 1px; border: 0; background-color: #d6d3cd; margin: 12px 0 8px 0;" />';

export const SIG_SEPARATOR_TEXT = "\r\n\r\n--------------\r\n";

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

export function buildSignatureBlockHtml(sig: Signature): string {
  const inner = sig.html_body.trim()
    ? sig.html_body
    : `<p>${sig.text_body
        .replace(/&/g, "&amp;")
        .replace(/</g, "&lt;")
        .replace(/>/g, "&gt;")
        .replace(/\r\n/g, "\n")
        .replace(/\n/g, "<br/>")}</p>`;
  return `<div data-rf-signature="1" data-rf-sig-id="${sig.id}">${SIG_SEPARATOR_HTML}${inner}</div>`;
}

export function buildSignatureBlockText(sig: Signature | null | undefined): string {
  if (!sig) return "";
  const clean = sig.text_body.trim();
  if (!clean) return "";
  return `${SIG_SEPARATOR_TEXT}${clean}`;
}

/**
 * Insert or replace the `[data-rf-signature]` block inside a compose HTML document
 * without disturbing user-typed body content or any reply/forward quote block below.
 */
export function applySignatureToHtml(rawHtml: string, sig: Signature | null): string {
  if (typeof DOMParser === "undefined") {
    return sig ? `${rawHtml}${buildSignatureBlockHtml(sig)}` : rawHtml;
  }
  const doc = new DOMParser().parseFromString(rawHtml || "<p></p>", "text/html");
  doc.querySelectorAll('[data-rf-signature="1"]').forEach((el) => el.remove());

  if (sig) {
    const wrapper = doc.createElement("div");
    wrapper.setAttribute("data-rf-signature", "1");
    wrapper.setAttribute("data-rf-sig-id", sig.id);
    wrapper.innerHTML = DOMPurify.sanitize(
      `${SIG_SEPARATOR_HTML}${
        sig.html_body.trim()
          ? sig.html_body
          : `<p>${sig.text_body
              .replace(/&/g, "&amp;")
              .replace(/</g, "&lt;")
              .replace(/>/g, "&gt;")
              .replace(/\r\n/g, "\n")
              .replace(/\n/g, "<br/>")}</p>`
      }`,
      { ADD_ATTR: ["id", "style", "data-rf-signature", "data-rf-sig-id"] },
    );
    const quoteAnchor = doc.body.querySelector(".rf-quote-divider, blockquote.rf-quote, blockquote");
    if (quoteAnchor && quoteAnchor.parentNode === doc.body) {
      doc.body.insertBefore(wrapper, quoteAnchor);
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
  return id || null;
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
 * Convert inline pasted `<img data-cid="...">` elements from `data:` preview URIs
 * to `cid:<id>` right before MIME/SMTP sending.
 */
export function prepareHtmlForCidSend(html: string, attachments: ComposeAttachment[]): string {
  const inlineCids = new Set(
    attachments
      .filter((a) => a.is_inline && a.content_id)
      .map((a) => a.content_id as string),
  );
  if (inlineCids.size === 0 || typeof DOMParser === "undefined") return html;

  const doc = new DOMParser().parseFromString(html, "text/html");
  doc.querySelectorAll("img[data-cid]").forEach((img) => {
    const cid = img.getAttribute("data-cid")?.trim();
    if (cid && inlineCids.has(cid)) {
      img.setAttribute("src", `cid:${cid}`);
    }
  });
  return doc.body.innerHTML;
}

/**
 * Hydrate `<img src="cid:...">` back into `data:` URIs when reopening a persisted draft.
 */
export function hydrateDraftInlineImages(html: string, attachments: ComposeAttachment[]): string {
  const byCid = new Map<string, string>();
  for (const att of attachments) {
    if (att.is_inline && att.content_id && att.data_uri) {
      byCid.set(att.content_id, att.data_uri);
    }
  }
  if (byCid.size === 0 || typeof DOMParser === "undefined") return html;

  const doc = new DOMParser().parseFromString(html, "text/html");
  doc.querySelectorAll("img").forEach((img) => {
    const cidAttr = img.getAttribute("data-cid")?.trim();
    const src = img.getAttribute("src")?.trim() ?? "";
    const cidFromSrc = src.startsWith("cid:") ? src.slice(4) : null;
    const cid = cidAttr || cidFromSrc;
    if (cid && byCid.has(cid)) {
      img.setAttribute("src", byCid.get(cid)!);
      img.setAttribute("data-cid", cid);
    }
  });
  return doc.body.innerHTML;
}
