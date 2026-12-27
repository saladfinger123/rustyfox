import { useEffect, useMemo, useRef, useState } from "react";
import type React from "react";
import { AlertTriangle, ShieldAlert } from "lucide-react";
import { acquireScrollLock } from "../hooks/useAnimatedPresence";
import { useI18n } from "../i18n";
import type { ApprovalRequestPayload } from "../types";

/**
 * Replaces invisible zero-width, BiDi override, and non-whitespace ASCII/C1 control
 * characters with explicit visible `[U+XXXX]` markers so hidden prompt-injection or
 * spoofed RTL sequences cannot deceive the approving user.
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
      (code >= 0x200b && code <= 0x200f) ||
      (code >= 0x202a && code <= 0x202e) ||
      (code >= 0x2060 && code <= 0x2069) ||
      code === 0x061c ||
      code === 0xfeff;
    if (isControl || isInvisibleOrBidi) {
      const hex = code.toString(16).toUpperCase().padStart(4, "0");
      out += `[U+${hex}]`;
    } else {
      out += ch;
    }
  }
  return out;
}

export interface McpApprovalModalProps {
  requests: ApprovalRequestPayload[];
  onResolve: (requestId: string, contentHash: string, approved: boolean) => Promise<void> | void;
  /** Initial disable duration on the Allow button to prevent accidental focus-jump clicks. */
  allowDelayMs?: number;
}

export function McpApprovalModal({
  requests,
  onResolve,
  allowDelayMs = 800,
}: McpApprovalModalProps) {
  const { t } = useI18n();
  const active = requests[0] ?? null;
  const activeId = active?.request_id ?? null;
  const rejectBtnRef = useRef<HTMLButtonElement | null>(null);
  const modalRef = useRef<HTMLDivElement | null>(null);
  const [busy, setBusy] = useState(false);
  const [allowArmed, setAllowArmed] = useState(allowDelayMs <= 0);
  const [nowMs, setNowMs] = useState(() => Date.now());

  useEffect(() => {
    if (!activeId) return;
    setBusy(false);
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

    const tick = window.setInterval(() => {
      setNowMs(Date.now());
    }, 250);

    return () => {
      releaseScroll();
      window.clearTimeout(focusTimer);
      if (armTimer !== null) window.clearTimeout(armTimer);
      window.clearInterval(tick);
    };
  }, [activeId, allowDelayMs]);

  const remainingSecs = useMemo(() => {
    if (!active) return 0;
    return Math.max(0, Math.ceil((active.expires_at_ms - nowMs) / 1000));
  }, [active, nowMs]);

  if (!active) return null;

  const isExpired = remainingSecs <= 0;
  const isDanger =
    active.kind === "delete_message_permanently" ||
    active.outgoing_warnings.some((w) => w.severity === "danger");

  const heading =
    active.kind === "send_email"
      ? t("mcp.approvalTitleSend")
      : active.kind === "delete_message_permanently"
        ? t("mcp.approvalTitlePermDelete")
        : t("mcp.approvalTitleDelete");

  const submitDecision = async (approved: boolean) => {
    if (busy) return;
    if (approved && (!allowArmed || isExpired)) return;
    setBusy(true);
    try {
      await onResolve(active.request_id, active.content_hash, approved);
    } finally {
      setBusy(false);
    }
  };

  const handleKeyDown = (e: React.KeyboardEvent<HTMLDivElement>) => {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      void submitDecision(false);
      return;
    }
    if (e.key === "Enter") {
      // Enter MUST NEVER trigger "Allow"; only permit Enter if focused explicitly on the Reject button.
      if (document.activeElement !== rejectBtnRef.current) {
        e.preventDefault();
        e.stopPropagation();
      }
      return;
    }
    if (e.key === "Tab") {
      const box = modalRef.current;
      if (!box) return;
      const focusables = Array.from(
        box.querySelectorAll<HTMLElement>(
          'button:not([disabled]), [tabindex]:not([tabindex="-1"])',
        ),
      );
      if (focusables.length === 0) return;
      const first = focusables[0];
      const last = focusables[focusables.length - 1];
      if (e.shiftKey && (document.activeElement === first || document.activeElement === box)) {
        e.preventDefault();
        last.focus();
      } else if (!e.shiftKey && document.activeElement === last) {
        e.preventDefault();
        first.focus();
      }
      return;
    }
    e.stopPropagation();
  };

  const bodyText = active.text_body ?? active.html_body ?? "";

  return (
    <div className="rf-modal-backdrop" data-state="open">
      <div
        ref={modalRef}
        className="rf-confirm-modal"
        style={{ width: "min(620px, 94vw)", maxHeight: "86vh", display: "flex", flexDirection: "column" }}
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
                  <span>
                    {w.kind === "lookalike_recipient"
                      ? t("compose.outgoingWarnLookalike", {
                          addr: sanitizePlainApprovalText(w.affected_addresses.join(", ")),
                          ref: sanitizePlainApprovalText(w.reference_value ?? ""),
                        })
                      : t("compose.outgoingWarnMultiExternal", {
                          count: w.affected_addresses.length,
                          domains: w.external_domain_count ?? 2,
                        })}
                  </span>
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

          {bodyText && (
            <div style={{ display: "flex", flexDirection: "column", gap: 4 }}>
              <span style={{ fontSize: 11.5, color: "var(--ink-tertiary)" }}>
                {t("mcp.approvalBodyLabel")}
              </span>
              <pre
                className="mono"
                style={{
                  margin: 0,
                  padding: "8px 10px",
                  maxHeight: 180,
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
                {sanitizePlainApprovalText(bodyText)}
              </pre>
            </div>
          )}

          <div className="mono" style={{ fontSize: 10.5, color: "var(--ink-tertiary)" }}>
            SHA-256: {active.content_hash.slice(0, 16)}…
          </div>
        </div>

        <div
          className="rf-confirm-modal-actions"
          style={{
            borderTop: "1px solid var(--edge)",
            paddingTop: 10,
            display: "flex",
            justifyContent: "flex-end",
            gap: 8,
          }}
        >
          <button
            ref={rejectBtnRef}
            type="button"
            className="rf-btn-secondary"
            disabled={busy}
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
