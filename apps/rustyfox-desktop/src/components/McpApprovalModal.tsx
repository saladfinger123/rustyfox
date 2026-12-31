import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type React from "react";
import { AlertTriangle, ChevronDown, ChevronRight, ShieldAlert } from "lucide-react";
import { acquireScrollLock } from "../hooks/useAnimatedPresence";
import { useModalKeyTrap } from "../hooks/useModalKeyTrap";
import { useI18n } from "../i18n";
import type { ApprovalRequestPayload } from "../types";
import { formatOutgoingWarning } from "../utils/mail";

/**
 * Replaces invisible Default_Ignorable_Code_Point characters, BiDi overrides/isolates,
 * line/paragraph separators, Tag characters (U+E0000..U+E0FFF), and non-whitespace
 * ASCII/C1 control characters with explicit visible `[U+XXXX]` markers so hidden
 * prompt-injection or spoofed RTL sequences cannot deceive the approving user.
 */
export function sanitizePlainApprovalText(input: string): string {
  if (!input) return "";
  let out = "";
  for (const ch of input) {
    const code = ch.codePointAt(0) ?? 0;
    const isAllowedWs = code === 0x09 || code === 0x0a || code === 0x0d;
    const isControl =
      (!isAllowedWs && code <= 0x1f) ||
      (code >= 0x7f && code <= 0x9f);
    const isInvisibleOrBidi =
      code === 0x00ad ||
      code === 0x034f ||
      code === 0x061c ||
      (code >= 0x115f && code <= 0x1160) ||
      (code >= 0x17b4 && code <= 0x17b5) ||
      (code >= 0x180b && code <= 0x180f) ||
      (code >= 0x200b && code <= 0x200f) ||
      (code >= 0x2028 && code <= 0x202e) ||
      (code >= 0x2060 && code <= 0x206f) ||
      code === 0x3164 ||
      (code >= 0xfe00 && code <= 0xfe0f) ||
      code === 0xfeff ||
      code === 0xffa0 ||
      (code >= 0xfff0 && code <= 0xfff8) ||
      (code >= 0x1bca0 && code <= 0x1bca3) ||
      (code >= 0x1d173 && code <= 0x1d17a) ||
      (code >= 0xe0000 && code <= 0xe0fff);
    if (isControl || isInvisibleOrBidi) {
      const hex = code.toString(16).toUpperCase().padStart(4, "0");
      out += `[U+${hex}]`;
    } else {
      out += ch;
    }
  }
  return out;
}

export interface ExtractedApprovalHtml {
  text: string;
  links: Array<{ href: string; label: string }>;
}

/**
 * Safely parses untrusted HTML via DOMParser (no script execution or network loads)
 * to extract visible text and all `<a href>` targets for human approval review.
 */
export function extractApprovalHtmlPreview(html: string): ExtractedApprovalHtml {
  if (!html || !html.trim()) return { text: "", links: [] };
  try {
    const doc = new DOMParser().parseFromString(html, "text/html");
    const links: Array<{ href: string; label: string }> = [];
    const seen = new Set<string>();
    doc.querySelectorAll("a[href]").forEach((a) => {
      const href = (a.getAttribute("href") ?? "").trim();
      if (!href) return;
      const label = (a.textContent ?? "").replace(/\s+/g, " ").trim();
      const key = `${href}\u0000${label}`;
      if (!seen.has(key)) {
        seen.add(key);
        links.push({ href, label });
      }
    });
    doc.querySelectorAll("script, style, noscript, template").forEach((el) => el.remove());
    // Insert line breaks around block elements so extracted text remains readable.
    doc.querySelectorAll("br").forEach((br) => br.replaceWith("\n"));
    doc.querySelectorAll("p, div, li, tr, h1, h2, h3, h4, h5, h6, blockquote").forEach((el) => {
      el.append("\n");
    });
    const rawText = (doc.body?.textContent ?? "")
      .replace(/\r\n/g, "\n")
      .replace(/[ \t]+\n/g, "\n")
      .replace(/\n{3,}/g, "\n\n")
      .trim();
    return { text: rawText, links };
  } catch {
    return { text: html.replace(/<[^>]+>/g, " ").replace(/\s+/g, " ").trim(), links: [] };
  }
}

function normalizeForBodyDiff(text: string): string {
  return text.replace(/\s+/g, " ").trim().toLowerCase();
}

export interface McpApprovalModalProps {
  requests: ApprovalRequestPayload[];
  onResolve: (requestId: string, contentHash: string, approved: boolean) => Promise<void> | void;
  /** Initial disable duration on the Allow button to prevent accidental focus-jump clicks. */
  allowDelayMs?: number;
  /** Brief initial guard on Reject click/Space so focus steal mid-typing cannot accidentally reject. */
  rejectDelayMs?: number;
}

const APPROVAL_FOCUSABLE_SELECTOR =
  'button:not([disabled]), [tabindex]:not([tabindex="-1"])';

export function McpApprovalModal({
  requests,
  onResolve,
  allowDelayMs = 800,
  rejectDelayMs = 350,
}: McpApprovalModalProps) {
  const { t } = useI18n();
  const active = requests[0] ?? null;
  const activeId = active?.request_id ?? null;
  const rejectBtnRef = useRef<HTMLButtonElement | null>(null);
  const modalRef = useRef<HTMLDivElement | null>(null);
  const previousFocusRef = useRef<HTMLElement | null>(null);
  const [busy, setBusy] = useState(false);
  const [allowArmed, setAllowArmed] = useState(allowDelayMs <= 0);
  const [rejectArmed, setRejectArmed] = useState(rejectDelayMs <= 0);
  const [showRawHtml, setShowRawHtml] = useState(false);
  const [nowMs, setNowMs] = useState(() => Date.now());

  // Capture focus once when transitioning from closed -> open, and restore on full close.
  const isOpen = activeId !== null;
  useEffect(() => {
    if (!isOpen) return;
    previousFocusRef.current = document.activeElement as HTMLElement | null;
    return () => {
      const prev = previousFocusRef.current;
      previousFocusRef.current = null;
      if (prev && prev.isConnected) {
        prev.focus();
      }
    };
  }, [isOpen]);

  useEffect(() => {
    if (!activeId) return;
    setBusy(false);
    setShowRawHtml(false);
    setNowMs(Date.now());
    const releaseScroll = acquireScrollLock();

    const focusTimer = window.setTimeout(() => {
      rejectBtnRef.current?.focus();
    }, 0);

    if (allowDelayMs <= 0) {
      setAllowArmed(true);
    } else {
      setAllowArmed(false);
    }
    const armTimer =
      allowDelayMs > 0
        ? window.setTimeout(() => setAllowArmed(true), allowDelayMs)
        : null;

    if (rejectDelayMs <= 0) {
      setRejectArmed(true);
    } else {
      setRejectArmed(false);
    }
    const rejectArmTimer =
      rejectDelayMs > 0
        ? window.setTimeout(() => setRejectArmed(true), rejectDelayMs)
        : null;

    const tick = window.setInterval(() => {
      setNowMs(Date.now());
    }, 250);

    return () => {
      releaseScroll();
      window.clearTimeout(focusTimer);
      if (armTimer !== null) window.clearTimeout(armTimer);
      if (rejectArmTimer !== null) window.clearTimeout(rejectArmTimer);
      window.clearInterval(tick);
    };
  }, [activeId, allowDelayMs, rejectDelayMs]);

  const remainingSecs = useMemo(() => {
    if (!active) return 0;
    return Math.max(0, Math.ceil((active.expires_at_ms - nowMs) / 1000));
  }, [active, nowMs]);

  const isExpired = remainingSecs <= 0;

  const submitDecision = useCallback(
    async (approved: boolean, options?: { fromEscape?: boolean }) => {
      if (!active || busy) return;
      if (approved && (!allowArmed || isExpired)) return;
      if (!approved && !options?.fromEscape && !rejectArmed) return;
      setBusy(true);
      try {
        await onResolve(active.request_id, active.content_hash, approved);
      } finally {
        setBusy(false);
      }
    },
    [active, allowArmed, busy, isExpired, onResolve, rejectArmed],
  );

  useModalKeyTrap({
    active: Boolean(activeId),
    containerRef: modalRef,
    focusableSelector: APPROVAL_FOCUSABLE_SELECTOR,
    onEscape: () => {
      void submitDecision(false, { fromEscape: true });
    },
  });

  const htmlPreview = useMemo(
    () => (active?.html_body ? extractApprovalHtmlPreview(active.html_body) : null),
    [active?.html_body],
  );

  const htmlDiffersFromPlain = useMemo(() => {
    if (!active?.html_body || !htmlPreview) return false;
    const normHtml = normalizeForBodyDiff(htmlPreview.text);
    const normPlain = normalizeForBodyDiff(active.text_body ?? "");
    if (!normHtml && !normPlain) return htmlPreview.links.length > 0;
    return normHtml !== normPlain;
  }, [active?.html_body, active?.text_body, htmlPreview]);

  if (!active) return null;

  const isDanger =
    active.kind === "delete_message_permanently" ||
    htmlDiffersFromPlain ||
    active.outgoing_warnings.some((w) => w.severity === "danger");

  const heading =
    active.kind === "send_email"
      ? t("mcp.approvalTitleSend")
      : active.kind === "delete_message_permanently"
        ? t("mcp.approvalTitlePermDelete")
        : active.kind === "resolve_sync_divergence"
          ? t("mcp.approvalTitleResolveDivergence")
          : t("mcp.approvalTitleDelete");

  const handleKeyDown = (e: React.KeyboardEvent<HTMLDivElement>) => {
    if (e.key === "Escape" || e.key === "Tab") {
      return;
    }
    if (e.key === "Enter") {
      // Enter MUST NEVER trigger "Allow"; only permit Enter if focused explicitly on the Reject button (after reject guard).
      if (document.activeElement !== rejectBtnRef.current || !rejectArmed) {
        e.preventDefault();
        e.stopPropagation();
      }
      return;
    }
    if (e.key === " " && document.activeElement === rejectBtnRef.current && !rejectArmed) {
      e.preventDefault();
      e.stopPropagation();
      return;
    }
    e.stopPropagation();
  };

  const hasHtmlBody = Boolean(active.html_body && active.html_body.trim());
  const plainBodyText = active.text_body ?? "";

  return (
    <div
      className="rf-modal-backdrop"
      data-state="open"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) {
          e.preventDefault();
          modalRef.current?.focus();
        }
      }}
    >
      <div
        ref={modalRef}
        className="rf-modal-box rf-approval-modal"
        tabIndex={-1}
        data-state="open"
        role="alertdialog"
        aria-modal="true"
        aria-label={heading}
        onClick={(e) => e.stopPropagation()}
        onKeyDown={handleKeyDown}
      >
        <div
          style={{
            display: "flex",
            alignItems: "center",
            justifyContent: "space-between",
            gap: 10,
            paddingBottom: 8,
            borderBottom: "1px solid var(--edge)",
          }}
        >
          <div style={{ display: "flex", alignItems: "center", gap: 8, minWidth: 0 }}>
            <ShieldAlert
              size={16}
              style={{ color: isDanger ? "var(--status-danger)" : "var(--status-warn)", flexShrink: 0 }}
            />
            <strong style={{ fontSize: 14 }}>{heading}</strong>
            <span className="mono" style={{ fontSize: 11, color: "var(--ink-tertiary)" }}>
              {active.tool_name}
            </span>
          </div>
          <div style={{ display: "flex", alignItems: "center", gap: 8, flexShrink: 0 }}>
            {requests.length > 1 && (
              <span className="mono tabular" style={{ fontSize: 11, color: "var(--ink-secondary)" }}>
                1 / {requests.length}
              </span>
            )}
            <span
              className="mono tabular"
              style={{
                fontSize: 11.5,
                color: remainingSecs <= 10 ? "var(--status-danger)" : "var(--ink-secondary)",
              }}
            >
              {isExpired
                ? t("mcp.approvalExpired")
                : t("mcp.approvalCountdown", { secs: remainingSecs })}
            </span>
          </div>
        </div>

        <div
          style={{
            flex: 1,
            overflowY: "auto",
            display: "flex",
            flexDirection: "column",
            gap: 8,
            padding: "10px 0",
            fontSize: 12.5,
          }}
        >
          {active.outgoing_warnings.length > 0 && (
            <div
              role="alert"
              style={{
                padding: "8px 10px",
                border: "1px solid color-mix(in oklch, var(--status-danger) 45%, var(--edge))",
                borderRadius: 4,
                background: "color-mix(in oklch, var(--status-danger) 8%, var(--surface-0))",
                display: "flex",
                flexDirection: "column",
                gap: 4,
              }}
            >
              {active.outgoing_warnings.map((w, idx) => (
                <div
                  key={`${w.kind}_${idx}`}
                  style={{ display: "flex", alignItems: "flex-start", gap: 6, color: "var(--status-danger)" }}
                >
                  <AlertTriangle size={13} style={{ flexShrink: 0, marginTop: 2 }} />
                  <span>{formatOutgoingWarning(w, t, sanitizePlainApprovalText)}</span>
                </div>
              ))}
            </div>
          )}

          <div
            style={{
              display: "grid",
              gridTemplateColumns: "84px 1fr",
              gap: "4px 8px",
              alignItems: "baseline",
            }}
          >
            <span style={{ color: "var(--ink-tertiary)" }}>{t("mcp.approvalAccount")}</span>
            <span className="mono" style={{ wordBreak: "break-all" }}>
              {sanitizePlainApprovalText(active.account_email || active.account_id)}
            </span>

            {active.from_addr && (
              <>
                <span style={{ color: "var(--ink-tertiary)" }}>{t("mcp.approvalFrom")}</span>
                <span className="mono" style={{ wordBreak: "break-all" }}>
                  {sanitizePlainApprovalText(active.from_addr)}
                </span>
              </>
            )}

            {active.to_addrs.length > 0 && (
              <>
                <span style={{ color: "var(--ink-tertiary)" }}>
                  {t("mcp.approvalTo")} ({active.to_addrs.length})
                </span>
                <div
                  className="mono"
                  style={{
                    maxHeight: 96,
                    overflowY: "auto",
                    wordBreak: "break-all",
                    whiteSpace: "pre-wrap",
                  }}
                >
                  {active.to_addrs.map(sanitizePlainApprovalText).join("\n")}
                </div>
              </>
            )}

            {active.cc_addrs.length > 0 && (
              <>
                <span style={{ color: "var(--ink-tertiary)" }}>
                  {t("mcp.approvalCc")} ({active.cc_addrs.length})
                </span>
                <div
                  className="mono"
                  style={{
                    maxHeight: 72,
                    overflowY: "auto",
                    wordBreak: "break-all",
                    whiteSpace: "pre-wrap",
                  }}
                >
                  {active.cc_addrs.map(sanitizePlainApprovalText).join("\n")}
                </div>
              </>
            )}

            {active.bcc_addrs.length > 0 && (
              <>
                <span style={{ color: "var(--ink-tertiary)" }}>
                  {t("mcp.approvalBcc")} ({active.bcc_addrs.length})
                </span>
                <div
                  className="mono"
                  style={{
                    maxHeight: 72,
                    overflowY: "auto",
                    wordBreak: "break-all",
                    whiteSpace: "pre-wrap",
                  }}
                >
                  {active.bcc_addrs.map(sanitizePlainApprovalText).join("\n")}
                </div>
              </>
            )}

            {active.folder_name && (
              <>
                <span style={{ color: "var(--ink-tertiary)" }}>{t("mcp.approvalFolder")}</span>
                <span>{sanitizePlainApprovalText(active.folder_name)}</span>
              </>
            )}

            <span style={{ color: "var(--ink-tertiary)" }}>{t("mcp.approvalSubject")}</span>
            <span style={{ fontWeight: 600, wordBreak: "break-word" }}>
              {sanitizePlainApprovalText(active.subject || t("common.noSubject"))}
            </span>

            {active.attachments.length > 0 && (
              <>
                <span style={{ color: "var(--ink-tertiary)" }}>{t("mcp.approvalAttachments")}</span>
                <span className="mono" style={{ wordBreak: "break-word" }}>
                  {active.attachments.map(sanitizePlainApprovalText).join(", ")}
                </span>
              </>
            )}
          </div>

          {htmlDiffersFromPlain && (
            <div
              role="alert"
              style={{
                padding: "8px 10px",
                border: "1px solid color-mix(in oklch, var(--status-danger) 45%, var(--edge))",
                borderRadius: 4,
                background: "color-mix(in oklch, var(--status-danger) 8%, var(--surface-0))",
                display: "flex",
                alignItems: "flex-start",
                gap: 6,
                color: "var(--status-danger)",
              }}
            >
              <AlertTriangle size={13} style={{ flexShrink: 0, marginTop: 2 }} />
              <span>{t("mcp.approvalHtmlMismatchWarn")}</span>
            </div>
          )}

          {hasHtmlBody && htmlPreview && (
            <div style={{ display: "flex", flexDirection: "column", gap: 6 }}>
              <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 8 }}>
                <span style={{ fontSize: 11.5, color: "var(--ink-secondary)", fontWeight: 600 }}>
                  {t("mcp.approvalHtmlBodyLabel")}
                </span>
                <button
                  type="button"
                  className="rf-chip"
                  style={{ height: 22, fontSize: 11, padding: "0 6px" }}
                  aria-expanded={showRawHtml}
                  onClick={() => setShowRawHtml((v) => !v)}
                >
                  {showRawHtml ? <ChevronDown size={11} /> : <ChevronRight size={11} />}
                  <span>{showRawHtml ? t("mcp.approvalHideHtmlSource") : t("mcp.approvalShowHtmlSource")}</span>
                </button>
              </div>
              <pre
                className="mono"
                style={{
                  margin: 0,
                  padding: "8px 10px",
                  maxHeight: 160,
                  overflowY: "auto",
                  whiteSpace: "pre-wrap",
                  wordBreak: "break-word",
                  fontSize: 12,
                  lineHeight: 1.45,
                  background: "var(--surface-1)",
                  border: "1px solid var(--edge)",
                  borderRadius: 4,
                  color: "var(--ink-primary)",
                }}
              >
                {sanitizePlainApprovalText(htmlPreview.text || t("mcp.approvalHtmlEmptyText"))}
              </pre>
              {htmlPreview.links.length > 0 && (
                <div style={{ display: "flex", flexDirection: "column", gap: 3 }}>
                  <span style={{ fontSize: 11.5, color: "var(--ink-tertiary)" }}>
                    {t("mcp.approvalHtmlLinksLabel", { count: htmlPreview.links.length })}
                  </span>
                  <div
                    className="mono"
                    style={{
                      padding: "6px 8px",
                      maxHeight: 96,
                      overflowY: "auto",
                      fontSize: 11.5,
                      lineHeight: 1.45,
                      background: "var(--surface-1)",
                      border: "1px solid var(--edge)",
                      borderRadius: 4,
                      wordBreak: "break-all",
                      display: "flex",
                      flexDirection: "column",
                      gap: 2,
                    }}
                  >
                    {htmlPreview.links.map((lk, i) => (
                      <div key={`lnk_${i}`}>
                        {lk.label && lk.label !== lk.href
                          ? `${sanitizePlainApprovalText(lk.label)} -> ${sanitizePlainApprovalText(lk.href)}`
                          : sanitizePlainApprovalText(lk.href)}
                      </div>
                    ))}
                  </div>
                </div>
              )}
              {showRawHtml && active.html_body && (
                <pre
                  className="mono"
                  style={{
                    margin: 0,
                    padding: "8px 10px",
                    maxHeight: 150,
                    overflowY: "auto",
                    whiteSpace: "pre-wrap",
                    wordBreak: "break-word",
                    fontSize: 11.5,
                    lineHeight: 1.4,
                    background: "var(--surface-2)",
                    border: "1px solid var(--edge)",
                    borderRadius: 4,
                    color: "var(--ink-secondary)",
                  }}
                >
                  {sanitizePlainApprovalText(active.html_body)}
                </pre>
              )}
            </div>
          )}

          {plainBodyText && (
            <div style={{ display: "flex", flexDirection: "column", gap: 4 }}>
              <span style={{ fontSize: 11.5, color: "var(--ink-tertiary)" }}>
                {hasHtmlBody ? t("mcp.approvalPlainFallbackLabel") : t("mcp.approvalBodyLabel")}
              </span>
              <pre
                className="mono"
                style={{
                  margin: 0,
                  padding: "8px 10px",
                  maxHeight: hasHtmlBody ? 110 : 180,
                  overflowY: "auto",
                  whiteSpace: "pre-wrap",
                  wordBreak: "break-word",
                  fontSize: 12,
                  lineHeight: 1.45,
                  background: "var(--surface-1)",
                  border: "1px solid var(--edge)",
                  borderRadius: 4,
                  color: "var(--ink-primary)",
                }}
              >
                {sanitizePlainApprovalText(plainBodyText)}
              </pre>
            </div>
          )}

          <div className="mono" style={{ fontSize: 10.5, color: "var(--ink-tertiary)" }}>
            SHA-256: {active.content_hash.slice(0, 16)}…
          </div>
        </div>

        <div className="rf-approval-modal-actions">
          <button
            ref={rejectBtnRef}
            type="button"
            className="rf-btn-secondary"
            disabled={busy}
            aria-disabled={busy || !rejectArmed}
            onClick={() => void submitDecision(false)}
          >
            {t("mcp.approvalRejectBtn")}
          </button>
          <button
            type="button"
            className={isDanger ? "rf-btn-danger" : "rf-btn-primary"}
            disabled={busy || !allowArmed || isExpired}
            onClick={() => void submitDecision(true)}
          >
            {t("mcp.approvalAllowOnceBtn")}
          </button>
        </div>
      </div>
    </div>
  );
}
