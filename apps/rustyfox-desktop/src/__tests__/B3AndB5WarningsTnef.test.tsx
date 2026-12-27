import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ComposeTab } from "../components/ComposeTab";
import { ConfirmDialog } from "../components/ConfirmDialog";
import { ReadingPane, formatPlaintextToSafeHtml } from "../components/ReadingPane";
import { detectLinkDomainMismatch } from "../utils/mail";
import type { Account, ComposeData, RenderedMessage } from "../types";

function makeAccount(): Account {
  return {
    id: "acc1",
    kind: "imap",
    email: "me@myenterprise.com",
    display_name: "Me",
    imap_host: "imap.myenterprise.com",
    imap_port: 993,
    imap_tls: "implicit_tls",
    smtp_host: "smtp.myenterprise.com",
    smtp_port: 465,
    smtp_tls: "implicit_tls",
    username: "me@myenterprise.com",
    send_imap_id: false,
    auto_append_sent: true,
  };
}

function makeDetail(overrides: Partial<RenderedMessage> = {}): RenderedMessage {
  return {
    header: {
      id: "m_b3_b5",
      account_id: "acc1",
      folder_id: "fld_inbox",
      imap_uid: 101,
      rfc_message_id: "<m101@evil-corp.com>",
      in_reply_to: null,
      references: [],
      thread_id: "thr_101",
      subject: "Urgent Payment",
      from_name: "Finance",
      from_addr: "billing@contsoo.com",
      to_addrs: "me@myenterprise.com",
      cc_addrs: "",
      date_ts: 1_790_000_000,
      snippet: "Please verify",
      is_read: true,
      is_starred: false,
      has_attachment: true,
      size_bytes: 4096,
      eml_rel_path: "Mail/acc1/INBOX/2026-12/m101.eml",
      content_sha256: "sha101",
      sync_state: "full",
      sender_auth: "fail",
    },
    text_body: "Please check attached.",
    sanitized_html:
      '<p><a id="phish" href="https://evil-phish.net/login">https://bank.example.com/login</a></p>',
    attachments: [
      {
        id: "att_winmail",
        message_id: "m_b3_b5",
        filename: "winmail.dat",
        content_type: "application/ms-tnef",
        size_bytes: 2048,
        content_id: null,
        part_index: 0,
        imap_section: null,
        is_cached: true,
        is_inline: false,
      },
    ],
    labels: [],
    thread: [],
    reply_to: null,
    one_click_unsubscribe_url: null,
    auth_info: null,
    warnings: [
      {
        kind: "auth_failed",
        severity: "danger",
        subject_value: "billing@contsoo.com",
        reference_value: null,
      },
      {
        kind: "lookalike_sender_domain",
        severity: "danger",
        subject_value: "contsoo.com",
        reference_value: "contoso.com",
      },
    ],
    ...overrides,
  };
}

describe("B5 TNEF winmail.dat & B3 incoming/outgoing security warnings", () => {
  afterEach(() => {
    cleanup();
    clearMocks();
  });
  it("expands winmail.dat on demand, shows partial/unexpandable notices, and previews inner files", async () => {
    const tnefListCalls: Array<{ messageId: string; partIndex: number }> = [];
    const tnefPreviewCalls: Array<{ messageId: string; partIndex: number; tnefIndex: number }> = [];

    mockIPC((cmd, args) => {
      if (cmd === "get_draft") return null;
      if (cmd === "list_tnef_attachments") {
        tnefListCalls.push(args as { messageId: string; partIndex: number });
        return {
          files: [
            {
              index: 0,
              filename: "预算清单.txt",
              content_type: "text/plain",
              size_bytes: 512,
            },
          ],
          unexpandable_items: ["forwarded.msg (embedded message)"],
          partial_warning: true,
        };
      }
      if (cmd === "read_tnef_attachment_preview") {
        tnefPreviewCalls.push(args as { messageId: string; partIndex: number; tnefIndex: number });
        return {
          filename: "预算清单.txt",
          content_type: "text/plain",
          size_bytes: 512,
          kind: "text",
          data_uri: null,
          text_content: "Q4 Budget OK",
          message: null,
        };
      }
      return null;
    });

    render(
      <ReadingPane
        detail={makeDetail()}
        allLabels={[]}
        trustedSenders={[]}
        resolvedTheme="light"
        fontSize={14}
        onZoom={vi.fn()}
        onSelectMessage={vi.fn()}
        onReply={vi.fn()}
        onMailto={vi.fn()}
        onQuickSend={vi.fn(async () => {})}
        onTrustSender={vi.fn(async () => {})}
        onToggleStar={vi.fn()}
        onToggleRead={vi.fn()}
        onToggleLabel={vi.fn(async () => {})}
        onClickLabelFilter={vi.fn()}
        onMoveRole={vi.fn()}
      />,
    );

    expect(tnefListCalls.length).toBe(0);
    fireEvent.click(screen.getByRole("button", { name: "展开内容" }));

    await waitFor(() => expect(screen.getByText("预算清单.txt")).toBeTruthy());
    expect(tnefListCalls).toEqual([{ messageId: "m_b3_b5", partIndex: 0 }]);
    expect(screen.getByText(/部分内容无法读取/)).toBeTruthy();
    expect(screen.getByText(/forwarded\.msg/)).toBeTruthy();

    fireEvent.click(screen.getByText("预算清单.txt").closest("button")!);
    await waitFor(() => expect(screen.getByText("Q4 Budget OK")).toBeTruthy());
    expect(tnefPreviewCalls[0]).toMatchObject({ messageId: "m_b3_b5", partIndex: 0, tnefIndex: 0 });
  });

  it("renders incoming auth/lookalike header warning, hover URL strip, and link-mismatch confirmation before opening", async () => {
    const openedUrls: string[] = [];
    mockIPC((cmd, args) => {
      if (cmd === "get_draft") return null;
      if (cmd === "open_external_url") {
        openedUrls.push((args as { url: string }).url);
        return null;
      }
      return null;
    });

    render(
      <ReadingPane
        detail={makeDetail()}
        allLabels={[]}
        trustedSenders={[]}
        resolvedTheme="light"
        fontSize={14}
        onZoom={vi.fn()}
        onSelectMessage={vi.fn()}
        onReply={vi.fn()}
        onMailto={vi.fn()}
        onQuickSend={vi.fn(async () => {})}
        onTrustSender={vi.fn(async () => {})}
        onToggleStar={vi.fn()}
        onToggleRead={vi.fn()}
        onToggleLabel={vi.fn(async () => {})}
        onClickLabelFilter={vi.fn()}
        onMoveRole={vi.fn()}
      />,
    );

    expect(screen.getByText(/发件人认证失败/)).toBeTruthy();
    expect(screen.getByText(/contsoo\.com.*contoso\.com/)).toBeTruthy();

    const iframe = screen.getByTitle("邮件正文") as HTMLIFrameElement;
    const doc = iframe.contentDocument!;
    doc.open();
    doc.write(
      '<html><body><a id="phish" href="https://evil-phish.net/login">https://bank.example.com/login</a></body></html>',
    );
    doc.close();
    fireEvent.load(iframe);

    const anchor = doc.getElementById("phish")!;
    fireEvent.mouseOver(anchor);
    await waitFor(() => expect(screen.getByText(/evil-phish\.net\/login/)).toBeTruthy());

    anchor.click();
    await waitFor(() => expect(screen.getByText("链接实际指向另一网站")).toBeTruthy());
    expect(openedUrls).toEqual([]);

    fireEvent.click(screen.getByRole("button", { name: "仍然打开" }));
    await waitFor(() => expect(openedUrls).toEqual(["https://evil-phish.net/login"]));
  });

  it("prompts on outgoing recipient warning and double-clicking Send enqueues only once", async () => {
    let checkCalls = 0;
    let scheduleCalls = 0;
    mockIPC((cmd) => {
      if (cmd === "list_signatures") return [];
      if (cmd === "suggest_contacts") return [];
      if (cmd === "save_draft") return null;
      if (cmd === "check_outgoing_recipients") {
        checkCalls += 1;
        return [
          {
            kind: "lookalike_recipient",
            severity: "danger",
            affected_addresses: ["zhangsann@partner-co.com"],
            reference_value: "zhangsan@partner-co.com",
            external_domain_count: null,
          },
        ];
      }
      if (cmd === "schedule_send_email_ui") {
        scheduleCalls += 1;
        return { outbox_id: "ob_1", scheduled_at: 1_790_000_010 };
      }
      return null;
    });

    const initial: ComposeData = {
      draftId: "dr_warn_1",
      accountId: "acc1",
      to: "zhangsann@partner-co.com",
      cc: "",
      bcc: "",
      subject: "Contract",
      htmlBody: "<p>Hello</p>",
      textBody: "Hello",
      inReplyTo: null,
      references: [],
      attachments: [],
      dirty: false,
    };

    render(
      <ComposeTab
        tabId="compose_warn"
        isActive={false}
        data={initial}
        accounts={[makeAccount()]}
        signatures={[]}
        undoSendSecs={5}
        autoSaveSecs={0}
        confirmShortcutSend={false}
        onChange={vi.fn()}
        onSent={vi.fn()}
      />,
    );

    const sendBtn = screen.getByRole("button", { name: /发送/ });
    // Rapid double click triggers only 1 check & 0 sends before confirmation
    fireEvent.click(sendBtn);
    fireEvent.click(sendBtn);

    await waitFor(() => expect(screen.getByText("发信前安全提示")).toBeTruthy());
    expect(checkCalls).toBe(1);
    expect(scheduleCalls).toBe(0);

    // Click "仍然发送" -> enqueues exactly once
    fireEvent.click(screen.getByRole("button", { name: "仍然发送" }));
    await waitFor(() => expect(scheduleCalls).toBe(1));
  });

  it("guards quick reply when Reply-To differs from From and shows actual Reply-To address (P1-2)", async () => {
    const onQuickSend = vi.fn(async () => {});
    mockIPC((cmd) => {
      if (cmd === "get_draft") return null;
      if (cmd === "check_outgoing_recipients") return [];
      return null;
    });

    const detail = makeDetail({
      reply_to: "attacker@evil.com",
      warnings: [],
    });

    render(
      <ReadingPane
        detail={detail}
        accounts={[makeAccount()]}
        allLabels={[]}
        trustedSenders={[]}
        resolvedTheme="light"
        fontSize={14}
        onZoom={vi.fn()}
        onSelectMessage={vi.fn()}
        onReply={vi.fn()}
        onMailto={vi.fn()}
        onQuickSend={onQuickSend}
        onTrustSender={vi.fn(async () => {})}
        onToggleStar={vi.fn()}
        onToggleRead={vi.fn()}
        onToggleLabel={vi.fn(async () => {})}
        onClickLabelFilter={vi.fn()}
        onMoveRole={vi.fn()}
      />,
    );

    const input = screen.getByPlaceholderText(/attacker@evil\.com/) as HTMLInputElement;
    fireEvent.change(input, { target: { value: "Sending now" } });
    fireEvent.click(screen.getByRole("button", { name: /^发送$/ }));

    await waitFor(() => expect(screen.getByText("发信前安全提示")).toBeTruthy());
    expect(screen.getByText(/attacker@evil\.com/)).toBeTruthy();
    expect(onQuickSend).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole("button", { name: "仍然发送" }));
    await waitFor(() => expect(onQuickSend).toHaveBeenCalledTimes(1));
  });

  it("drops stale TNEF expansion responses when switching messages (P1-7)", async () => {
    let resolveA!: (val: unknown) => void;
    mockIPC((cmd) => {
      if (cmd === "get_draft") return null;
      if (cmd === "list_tnef_attachments") {
        return new Promise((resolve) => {
          resolveA = resolve;
        });
      }
      return null;
    });

    const detailA = makeDetail({ header: { ...makeDetail().header, id: "msg_a" } });
    const detailB = makeDetail({ header: { ...makeDetail().header, id: "msg_b" } });

    const { rerender } = render(
      <ReadingPane
        detail={detailA}
        allLabels={[]}
        trustedSenders={[]}
        resolvedTheme="light"
        fontSize={14}
        onZoom={vi.fn()}
        onSelectMessage={vi.fn()}
        onReply={vi.fn()}
        onMailto={vi.fn()}
        onQuickSend={vi.fn(async () => {})}
        onTrustSender={vi.fn(async () => {})}
        onToggleStar={vi.fn()}
        onToggleRead={vi.fn()}
        onToggleLabel={vi.fn(async () => {})}
        onClickLabelFilter={vi.fn()}
        onMoveRole={vi.fn()}
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: "展开内容" }));

    // Switch to message B before A's TNEF listing returns
    rerender(
      <ReadingPane
        detail={detailB}
        allLabels={[]}
        trustedSenders={[]}
        resolvedTheme="light"
        fontSize={14}
        onZoom={vi.fn()}
        onSelectMessage={vi.fn()}
        onReply={vi.fn()}
        onMailto={vi.fn()}
        onQuickSend={vi.fn(async () => {})}
        onTrustSender={vi.fn(async () => {})}
        onToggleStar={vi.fn()}
        onToggleRead={vi.fn()}
        onToggleLabel={vi.fn(async () => {})}
        onClickLabelFilter={vi.fn()}
        onMoveRole={vi.fn()}
      />,
    );

    resolveA({
      files: [{ index: 0, filename: "stale_from_a.pdf", content_type: "application/pdf", size_bytes: 100 }],
      unexpandable_items: [],
      partial_warning: false,
    });
    await new Promise((r) => setTimeout(r, 30));
    expect(screen.queryByText("stale_from_a.pdf")).toBeNull();
  });

  it("focuses ConfirmDialog after mounted transition, excludes full-width bracket from plain URL, and detects spaced link mismatch (P1-8, P2-16, P2-20)", async () => {
    const { rerender } = render(
      <ConfirmDialog
        open={false}
        title="Check Focus"
        description={"Line 1\nLine 2"}
        cancelLabel="Back"
        confirmLabel="Proceed"
        initialFocus="cancel"
        onCancel={vi.fn()}
        onConfirm={vi.fn()}
      />,
    );
    rerender(
      <ConfirmDialog
        open={true}
        title="Check Focus"
        description={"Line 1\nLine 2"}
        cancelLabel="Back"
        confirmLabel="Proceed"
        initialFocus="cancel"
        onCancel={vi.fn()}
        onConfirm={vi.fn()}
      />,
    );
    const backBtn = await screen.findByRole("button", { name: "Back" });
    await waitFor(() => expect(document.activeElement).toBe(backBtn));

    const html = formatPlaintextToSafeHtml("状态：https://example.com/status（已验证）");
    expect(html).toContain('href="https://example.com/status"');
    expect(html).not.toContain('href="https://example.com/status（');

    const mismatch = detectLinkDomainMismatch(
      "Visit https://bank.example.com/login now",
      "https://evil-phish.net/steal",
    );
    expect(mismatch).toEqual({
      displayedHost: "bank.example.com",
      actualHost: "evil-phish.net",
    });
  });
});
