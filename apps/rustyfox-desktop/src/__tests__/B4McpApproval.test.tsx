import { useState } from "react";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ConfirmDialog } from "../components/ConfirmDialog";
import { McpApprovalModal, sanitizePlainApprovalText } from "../components/McpApprovalModal";
import { McpTab } from "../components/McpTab";
import type { ApprovalRequestPayload, McpSettingsSnapshot } from "../types";

function makeApproval(overrides: Partial<ApprovalRequestPayload> = {}): ApprovalRequestPayload {
  const now = Date.now();
  return {
    request_id: "req_b4_1",
    kind: "send_email",
    tool_name: "send_email",
    content_hash: "a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4e5f6a1b2",
    account_id: "acc1",
    account_email: "me@myenterprise.com",
    created_at_ms: now,
    expires_at_ms: now + 55_000,
    timeout_secs: 55,
    from_addr: "Me <me@myenterprise.com>",
    to_addrs: Array.from({ length: 12 }, (_, i) => `rcpt${i + 1}@partner.com`),
    cc_addrs: ["audit@partner.com"],
    bcc_addrs: [],
    subject: "Wire\u202ETransfer\u200BNow",
    text_body: "Please wire\u202E$5000\u0007now",
    html_body: null,
    attachments: ["invoice.pdf (1200 B)"],
    outgoing_warnings: [
      {
        kind: "lookalike_recipient",
        severity: "danger",
        affected_addresses: ["rcpt1@partnar.com"],
        reference_value: "partner.com",
        external_domain_count: null,
      },
    ],
    message_id: null,
    folder_name: null,
    permanent: false,
    ...overrides,
  };
}

function makeMcpSnapshot(
  allowSend: boolean | "ask" = false,
): McpSettingsSnapshot {
  return {
    policy: {
      server: { http_enabled: true, http_bind: "127.0.0.1:47291", require_bearer_token: true },
      permissions: {
        allow_read: true,
        hide_auth_messages: true,
        allow_draft: false,
        allow_attachment_write: false,
        allow_mark_read_flag: false,
        allow_move_archive_label: false,
        allow_delete: false,
        allow_permanent_delete: false,
        allow_send: allowSend,
      },
      limits: {
        max_sends_per_hour: 20,
        max_attachment_read_mb: 10,
        max_recipients_per_send: 20,
        approval_timeout_secs: 55,
        allowed_accounts: [],
        allowed_recipient_domains: [],
      },
    },
    bearer_token: "rfx_test_1234567890abcdef1234567890",
    token_warning: null,
    endpoint: "127.0.0.1:47291",
    running: true,
    mode_badge: allowSend === false ? "RO" : "RW",
    policy_path: "C:\\demo\\mcp_policy.toml",
    stdio_config_json: "{}",
    mcp_client_configs: [
      {
        id: "claude_code",
        label_en: "Claude Code",
        label_zh: "Claude Code",
        target_file: "~/.claude.json (project: .mcp.json)",
        target_file_zh: "~/.claude.json（项目级：.mcp.json）",
        format: "json",
        snippet: "{}",
        doc_url: "https://code.claude.com/docs/en/mcp",
      },
    ],
  };
}

describe("B4 MCP interactive ask approval modal & tri-state McpTab", () => {
  afterEach(() => {
    cleanup();
    clearMocks();
  });

  it("sanitizes invisible, Default_Ignorable, Tag, and BiDi override characters into visible markers", () => {
    const cleaned = sanitizePlainApprovalText(
      "abc\u202Edef\u200Bghi\u0007\u00AD\u2028\u3164\u{E0041}\nline2",
    );
    expect(cleaned).toBe(
      "abc[U+202E]def[U+200B]ghi[U+0007][U+00AD][U+2028][U+3164][U+E0041]\nline2",
    );
  });

  it("renders opaque modal class, HTML body text/links, raw HTML toggle, and HTML-vs-plain mismatch alert (P0-1, P0-2, P1-1)", async () => {
    const onResolve = vi.fn();
    const req = makeApproval({
      text_body: "Harmless summary for approval",
      html_body:
        '<p>Wire $99,000 urgently via <a href="https://evil-pay.example/wire">https://bank.example/pay</a></p>',
    });

    const { container } = render(
      <McpApprovalModal
        requests={[req]}
        onResolve={onResolve}
        allowDelayMs={0}
        rejectDelayMs={0}
      />,
    );

    const dialog = screen.getByRole("alertdialog");
    expect(dialog.className).toContain("rf-modal-box");
    expect(dialog.className).toContain("rf-approval-modal");
    expect(dialog.className).not.toContain("rf-confirm-modal");

    // HTML mismatch alert, extracted HTML text, and explicit link destination are shown
    expect(screen.getByText(/HTML 正文与纯文本内容不一致/)).toBeTruthy();
    expect(screen.getByText(/Wire \$99,000 urgently/)).toBeTruthy();
    expect(screen.getByText(/https:\/\/evil-pay\.example\/wire/)).toBeTruthy();

    // Raw HTML source toggle reveals raw markup
    fireEvent.click(screen.getByRole("button", { name: /查看 HTML 源码/ }));
    expect(screen.getByText(/<p>Wire \$99,000 urgently/)).toBeTruthy();

    // Clicking backdrop keeps window Escape working
    const backdrop = container.querySelector(".rf-modal-backdrop") as HTMLElement;
    fireEvent.mouseDown(backdrop);
    fireEvent.keyDown(window, { key: "Escape" });
    await waitFor(() =>
      expect(onResolve).toHaveBeenCalledWith(req.request_id, req.content_hash, false),
    );
  });

  it("stacked ConfirmDialog + McpApprovalModal routes Tab and Escape strictly to top approval modal even after lower rerender (Batch 0.1)", async () => {
    const onLowerCancel = vi.fn();
    const onResolve = vi.fn();
    const req = makeApproval();

    function StackedHarness() {
      const [lowerOpen, setLowerOpen] = useState(true);
      const [approvals, setApprovals] = useState<ApprovalRequestPayload[]>([req]);
      const [tick, setTick] = useState(0);
      return (
        <div>
          <button type="button" onClick={() => setTick((n) => n + 1)}>
            rerender-{tick}
          </button>
          <ConfirmDialog
            open={lowerOpen}
            title="Delete message?"
            description={`Confirm delete (${tick})`}
            cancelLabel="Keep"
            confirmLabel="Delete"
            onCancel={() => {
              onLowerCancel();
              setLowerOpen(false);
            }}
            onConfirm={() => setLowerOpen(false)}
          />
          <McpApprovalModal
            requests={approvals}
            allowDelayMs={0}
            rejectDelayMs={0}
            onResolve={(id, hash, approved) => {
              onResolve(id, hash, approved);
              setApprovals([]);
            }}
          />
        </div>
      );
    }

    render(<StackedHarness />);
    const rejectBtn = screen.getByRole("button", { name: /拒绝/ });
    const allowBtn = screen.getByRole("button", { name: /仅本次允许/ });
    await waitFor(() => expect(document.activeElement).toBe(rejectBtn));

    // Re-render lower dialog — must NOT steal topmost stack slot from approval modal
    fireEvent.click(screen.getByRole("button", { name: /rerender-0/ }));
    rejectBtn.focus();

    // Tab cycles inside approval modal (not trapped back to Reject by lower ConfirmDialog)
    fireEvent.keyDown(rejectBtn, { key: "Tab" });
    // Normal forward Tab between Reject and Allow is NOT prevented by stack top
    allowBtn.focus();
    fireEvent.keyDown(allowBtn, { key: "Tab" });
    expect(document.activeElement).toBe(rejectBtn);

    fireEvent.keyDown(rejectBtn, { key: "Tab", shiftKey: true });
    expect(document.activeElement).toBe(allowBtn);

    // Escape rejects top approval modal ONLY and leaves lower ConfirmDialog open
    fireEvent.keyDown(window, { key: "Escape" });
    await waitFor(() =>
      expect(onResolve).toHaveBeenCalledWith(req.request_id, req.content_hash, false),
    );
    expect(onLowerCancel).not.toHaveBeenCalled();
    expect(screen.getByRole("dialog", { name: "Delete message?" })).toBeTruthy();

    // Next Escape closes the lower ConfirmDialog
    fireEvent.keyDown(window, { key: "Escape" });
    await waitFor(() => expect(onLowerCancel).toHaveBeenCalledTimes(1));
  });

  it("focuses Reject by default, blocks Enter on Allow, guards initial Allow click, shows all recipients & countdown, and has no Always Allow", async () => {
    const onResolve = vi.fn();
    const req = makeApproval();

    render(<McpApprovalModal requests={[req]} onResolve={onResolve} allowDelayMs={350} />);

    // Renders all 12 recipients, B3 warning, countdown, and sanitized control chars
    expect(screen.getByText(/rcpt12@partner\.com/)).toBeTruthy();
    expect(screen.getAllByText(/\[U\+202E\]/).length).toBeGreaterThanOrEqual(2);
    expect(screen.getByText(/\[U\+200B\]/)).toBeTruthy();
    expect(screen.getByText(/剩余 \d+s/)).toBeTruthy();
    expect(screen.queryByText(/始终允许|Always allow/i)).toBeNull();

    const rejectBtn = screen.getByRole("button", { name: /拒绝/ });
    const allowBtn = screen.getByRole("button", { name: /仅本次允许/ }) as HTMLButtonElement;

    // Allow button is initially disabled synchronously on mount to prevent focus-jump accidents
    expect(allowBtn.disabled).toBe(true);
    fireEvent.click(allowBtn);
    expect(onResolve).not.toHaveBeenCalled();

    await waitFor(() => expect(document.activeElement).toBe(rejectBtn));

    // Once armed, focusing Allow and pressing Enter MUST NOT approve
    await waitFor(() => expect(allowBtn.disabled).toBe(false), { timeout: 2000 });
    allowBtn.focus();
    fireEvent.keyDown(allowBtn, { key: "Enter" });
    expect(onResolve).not.toHaveBeenCalled();

    // Pressing Escape rejects with exact request_id + content_hash
    fireEvent.keyDown(allowBtn, { key: "Escape" });
    await waitFor(() =>
      expect(onResolve).toHaveBeenCalledWith(req.request_id, req.content_hash, false),
    );
  });

  it("McpTab Decision 2: enabling from off writes ask, direct true requires confirmation, and legacy true loads untouched", async () => {
    const savedPolicies: Array<McpSettingsSnapshot["policy"]> = [];
    let currentSnapshot = makeMcpSnapshot(false);

    mockIPC((cmd, args) => {
      if (cmd === "get_mcp_settings") return currentSnapshot;
      if (cmd === "list_mcp_audit_log") return [];
      if (cmd === "list_skill_targets") return [];
      if (cmd === "save_mcp_policy_ui") {
        const pol = (args as { policy: McpSettingsSnapshot["policy"] }).policy;
        savedPolicies.push(pol);
        currentSnapshot = { ...currentSnapshot, policy: pol };
        return pol;
      }
      return null;
    });

    const onDirty = vi.fn();
    render(<McpTab onPolicySaved={vi.fn()} onDirtyChange={onDirty} />);

    // 1. Clicking label when off enables `ask` (NOT `true`) and marks tab dirty
    const sendLabel = await screen.findByText(/^发送邮件$/);
    fireEvent.click(sendLabel);
    const sendGroup = screen.getByRole("radiogroup", { name: /^发送邮件$/ });
    const askBtn = within(sendGroup).getByRole("radio", { name: "每次询问" });
    expect(askBtn.getAttribute("aria-checked")).toBe("true");
    await waitFor(() => expect(onDirty).toHaveBeenCalledWith(true));
    expect(screen.getByText("未保存修改")).toBeTruthy();

    // Refresh while dirty prompts before overwriting
    fireEvent.click(screen.getByRole("button", { name: /刷新状态/ }));
    const refreshDialog = screen.getByRole("dialog", { name: /刷新并覆盖未保存的修改/ });
    fireEvent.click(within(refreshDialog).getByRole("button", { name: "取消" }));

    // Arrow key navigation works on tri-state radiogroup (P2-14)
    askBtn.focus();
    fireEvent.keyDown(askBtn, { key: "ArrowLeft" });
    expect(within(sendGroup).getByRole("radio", { name: "关闭" }).getAttribute("aria-checked")).toBe("true");
    fireEvent.keyDown(within(sendGroup).getByRole("radio", { name: "关闭" }), { key: "ArrowRight" });
    expect(askBtn.getAttribute("aria-checked")).toBe("true");

    // Out-of-range timeout shows range clamp feedback (P2-15)
    const timeoutInput = screen.getByLabelText(/审批超时/);
    fireEvent.change(timeoutInput, { target: { value: "5" } });
    fireEvent.blur(timeoutInput);
    expect((timeoutInput as HTMLInputElement).value).toBe("15");
    expect(screen.getByText(/已自动调整至有效范围（15–300）/)).toBeTruthy();
    fireEvent.change(timeoutInput, { target: { value: "55" } });
    fireEvent.blur(timeoutInput);

    fireEvent.click(screen.getByRole("button", { name: "保存安全策略" }));
    await waitFor(() => expect(savedPolicies.length).toBe(1));
    expect(savedPolicies[0].permissions.allow_send).toBe("ask");

    // 2. Clicking "直接允许" opens secondary confirmation; cancelling keeps "ask"
    const directBtn = within(sendGroup).getByRole("radio", { name: "直接允许" });
    fireEvent.click(directBtn);
    const directDialog = screen.getByRole("dialog", { name: /确认切换为「直接允许」/ });
    fireEvent.click(within(directDialog).getByRole("button", { name: "取消" }));
    expect(askBtn.getAttribute("aria-checked")).toBe("true");

    // Confirming switches to `true` and saves `true`
    fireEvent.click(directBtn);
    const directDialog2 = screen.getByRole("dialog", { name: /确认切换为「直接允许」/ });
    fireEvent.click(within(directDialog2).getByRole("button", { name: "确认直接允许" }));
    expect(directBtn.getAttribute("aria-checked")).toBe("true");
    fireEvent.click(screen.getByRole("button", { name: "保存安全策略" }));
    await waitFor(() => expect(savedPolicies.length).toBe(2));
    expect(savedPolicies[1].permissions.allow_send).toBe(true);

    // 3. Existing `true` in loaded policy stays `true` without dialog or mutation
    cleanup();
    currentSnapshot = makeMcpSnapshot(true);
    render(<McpTab onPolicySaved={vi.fn()} />);
    const legacyGroup = await screen.findByRole("radiogroup", { name: /^发送邮件$/ });
    expect(
      within(legacyGroup).getByRole("radio", { name: "直接允许" }).getAttribute("aria-checked"),
    ).toBe("true");
    expect(screen.queryByText(/确认切换为「直接允许」/)).toBeNull();
  });
});
