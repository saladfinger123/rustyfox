import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { api } from "../api";
import { ComposeTab } from "../components/ComposeTab";
import { InterruptedOutboxBanner } from "../components/InterruptedOutboxBanner";
import { I18nProvider } from "../i18n";
import type { Account, ComposeAttachment, ComposeData, OutboxMessage, OutboxSendEvent } from "../types";
import { hydrateDraftInlineImages } from "../utils/signatures";

const SAMPLE_ACCOUNT: Account = {
  id: "acc1",
  kind: "imap",
  email: "me@example.com",
  display_name: "Alice",
  imap_host: "imap.example.com",
  imap_port: 993,
  imap_tls: "implicit_tls",
  smtp_host: "smtp.example.com",
  smtp_port: 465,
  smtp_tls: "implicit_tls",
  username: "me@example.com",
  send_imap_id: false,
  auto_append_sent: true,
};

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe("A2 Persistent Outbox backend Undo-Send", () => {
  it("schedules via backend not_before and cancels via cancelScheduledSend without calling sendEmail", async () => {
    const sendEmailSpy = vi.spyOn(api, "sendEmail");
    const scheduleSpy = vi.spyOn(api, "scheduleSendEmail").mockResolvedValue({
      outbox_id: "out_1",
      not_before: Math.floor(Date.now() / 1000) + 10,
      mode: "smtp-live",
    });
    const cancelSpy = vi.spyOn(api, "cancelScheduledSend").mockResolvedValue(true);
    const onSent = vi.fn();

    render(
      <I18nProvider locale="zh-CN">
        <ComposeTab
          tabId="cmp_undo"
          isActive={true}
          data={{
            accountId: "acc1",
            to: "bob@example.com",
            cc: "",
            bcc: "",
            subject: "Undo Test",
            htmlBody: "<p>Hold on</p>",
            textBody: "Hold on",
            references: [],
            attachments: [],
            composeKind: "new",
            dirty: true,
          }}
          accounts={[SAMPLE_ACCOUNT]}
          signatures={[]}
          undoSendSecs={10}
          onChange={vi.fn()}
          onSent={onSent}
        />
      </I18nProvider>,
    );

    fireEvent.click(screen.getByRole("button", { name: /^发送/ }));
    await waitFor(() => expect(scheduleSpy).toHaveBeenCalledTimes(1));
    expect(scheduleSpy.mock.calls[0][1]).toBe(10);
    expect(sendEmailSpy).not.toHaveBeenCalled();

    const undoBtn = await screen.findByRole("button", { name: /撤销发送/ });
    fireEvent.click(undoBtn);
    await waitFor(() => expect(cancelSpy).toHaveBeenCalledWith("out_1"));
    expect(onSent).not.toHaveBeenCalled();
  });

  it("handles outbox-send-result events for failed (with retryOutboxMessage), unknown (no auto-retry), and sent", async () => {
    const listenerRef: { current: ((evt: OutboxSendEvent) => void) | null } = { current: null };
    vi.spyOn(api, "subscribeOutboxSendResult").mockImplementation(async (fn) => {
      listenerRef.current = fn;
      return () => {
        listenerRef.current = null;
      };
    });
    vi.spyOn(api, "scheduleSendEmail")
      .mockResolvedValueOnce({
        outbox_id: "out_fail",
        not_before: Math.floor(Date.now() / 1000) + 5,
        mode: "smtp-live",
      })
      .mockResolvedValueOnce({
        outbox_id: "out_unk",
        not_before: Math.floor(Date.now() / 1000) + 5,
        mode: "smtp-live",
      });
    const retrySpy = vi.spyOn(api, "retryOutboxMessage").mockResolvedValue({
      message_id: "msg_retry_ok",
      eml_rel_path: "Mail/acc1/Sent/2026-12/msg_retry_ok.eml",
      mode: "smtp-live",
      warning: null,
    });
    const onSent = vi.fn();

    const { unmount } = render(
      <I18nProvider locale="zh-CN">
        <ComposeTab
          tabId="cmp_ev1"
          isActive={true}
          data={{
            accountId: "acc1",
            to: "bob@example.com",
            cc: "",
            bcc: "",
            subject: "Retryable Failure",
            htmlBody: "<p>Body</p>",
            textBody: "Body",
            references: [],
            attachments: [],
            composeKind: "new",
            dirty: true,
          }}
          accounts={[SAMPLE_ACCOUNT]}
          signatures={[]}
          undoSendSecs={5}
          onChange={vi.fn()}
          onSent={onSent}
        />
      </I18nProvider>,
    );

    fireEvent.click(screen.getByRole("button", { name: /^发送/ }));
    await screen.findByRole("button", { name: /撤销发送/ });
    expect(document.querySelector('[data-send-dock-state="scheduled"]')).not.toBeNull();

    // Backend reports SMTP rejection -> shows persistent error bar + Retry button wired to retryOutboxMessage
    listenerRef.current?.({
      outbox_id: "out_fail",
      status: "failed",
      message_id: null,
      eml_rel_path: null,
      mode: "smtp-live",
      warning: null,
      error: "550 User unknown",
    });

    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain("550 User unknown");
    fireEvent.click(screen.getByRole("button", { name: "重试发送" }));
    await waitFor(() => expect(retrySpy).toHaveBeenCalledWith("out_fail"));
    await waitFor(() => expect(onSent).toHaveBeenCalledWith("cmp_ev1"));
    unmount();

    // Case 2: Backend reports `unknown` (TCP dropped after DATA) -> shows warning banner WITHOUT auto-retry button!
    render(
      <I18nProvider locale="zh-CN">
        <ComposeTab
          tabId="cmp_ev2"
          isActive={true}
          data={{
            accountId: "acc1",
            to: "bob@example.com",
            cc: "",
            bcc: "",
            subject: "Unknown Outcome",
            htmlBody: "<p>Body</p>",
            textBody: "Body",
            references: [],
            attachments: [],
            composeKind: "new",
            dirty: true,
          }}
          accounts={[SAMPLE_ACCOUNT]}
          signatures={[]}
          undoSendSecs={5}
          onChange={vi.fn()}
          onSent={vi.fn()}
        />
      </I18nProvider>,
    );

    fireEvent.click(screen.getByRole("button", { name: /^发送/ }));
    await screen.findByRole("button", { name: /撤销发送/ });
    expect(document.querySelector('[data-send-dock-state="scheduled"]')).not.toBeNull();

    listenerRef.current?.({
      outbox_id: "out_unk",
      status: "unknown",
      message_id: null,
      eml_rel_path: null,
      mode: "smtp-live",
      warning: null,
      error: "incomplete response",
    });

    const unkAlert = await screen.findByRole("alert");
    expect(unkAlert.textContent).toContain("投递结果不明");
    expect(screen.queryByRole("button", { name: "重试发送" })).toBeNull();
    expect(document.querySelector('[data-send-dock-state="unknown"]')).not.toBeNull();
    expect(document.querySelector(".rf-send-flight")).toBeNull();
  });

  it("Send Now flushes ONLY its own outbox_id, and direct 550 User unknown is treated as retryable failure", async () => {
    // 1. Send Now passes exact outbox_id (never flushes sibling scheduled messages)
    vi.spyOn(api, "scheduleSendEmail").mockResolvedValue({
      outbox_id: "out_only_bbb",
      not_before: Math.floor(Date.now() / 1000) + 10,
      mode: "smtp-live",
    });
    const flushSpy = vi.spyOn(api, "flushScheduledOutbox").mockResolvedValue(1);

    const { unmount } = render(
      <I18nProvider locale="zh-CN">
        <ComposeTab
          tabId="cmp_bbb"
          isActive={true}
          data={{
            accountId: "acc1",
            to: "bob@example.com",
            cc: "",
            bcc: "",
            subject: "BBB",
            htmlBody: "<p>BBB</p>",
            textBody: "BBB",
            references: [],
            attachments: [],
            composeKind: "new",
            dirty: true,
          }}
          accounts={[SAMPLE_ACCOUNT]}
          signatures={[]}
          undoSendSecs={10}
          onChange={vi.fn()}
          onSent={vi.fn()}
        />
      </I18nProvider>,
    );

    fireEvent.click(screen.getByRole("button", { name: /^发送/ }));
    const sendNowBtn = await screen.findByRole("button", { name: "立即发送" });
    fireEvent.click(sendNowBtn);
    await waitFor(() => expect(flushSpy).toHaveBeenCalledWith("out_only_bbb"));
    unmount();

    // 2. Direct send (undoSendSecs=0) returning "550 5.1.1 User unknown" must NOT be misclassified as unknown
    vi.spyOn(api, "sendEmail").mockRejectedValueOnce("smtp delivery rejected: 550 5.1.1 User unknown");
    render(
      <I18nProvider locale="zh-CN">
        <ComposeTab
          tabId="cmp_550"
          isActive={true}
          data={{
            accountId: "acc1",
            to: "nobody@example.com",
            cc: "",
            bcc: "",
            subject: "Bounce Test",
            htmlBody: "<p>Hello</p>",
            textBody: "Hello",
            references: [],
            attachments: [],
            composeKind: "new",
            dirty: true,
          }}
          accounts={[SAMPLE_ACCOUNT]}
          signatures={[]}
          undoSendSecs={0}
          onChange={vi.fn()}
          onSent={vi.fn()}
        />
      </I18nProvider>,
    );

    fireEvent.click(screen.getByRole("button", { name: /^发送/ }));
    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain("550 5.1.1 User unknown");
    expect(screen.getByRole("button", { name: "重试发送" })).toBeTruthy();
    expect(document.querySelector('[data-send-dock-state="unknown"]')).toBeNull();
  });

  it("discards stale failed outbox row when user edits subject and resends", async () => {
    const listenerRef: { current: ((evt: OutboxSendEvent) => void) | null } = { current: null };
    vi.spyOn(api, "subscribeOutboxSendResult").mockImplementation(async (fn) => {
      listenerRef.current = fn;
      return () => {
        listenerRef.current = null;
      };
    });
    const scheduleSpy = vi
      .spyOn(api, "scheduleSendEmail")
      .mockResolvedValueOnce({
        outbox_id: "out_old_fail",
        not_before: Math.floor(Date.now() / 1000) + 5,
        mode: "smtp-live",
      })
      .mockResolvedValueOnce({
        outbox_id: "out_new_ok",
        not_before: Math.floor(Date.now() / 1000) + 5,
        mode: "smtp-live",
      });
    const discardSpy = vi.spyOn(api, "discardOutboxMessage").mockResolvedValue(true);

    let composeState: ComposeData = {
      accountId: "acc1",
      to: "bob@example.com",
      cc: "",
      bcc: "",
      subject: "Draft v1",
      htmlBody: "<p>Body</p>",
      textBody: "Body",
      references: [],
      attachments: [],
      composeKind: "new",
      dirty: true,
    };

    const { rerender } = render(
      <I18nProvider locale="zh-CN">
        <ComposeTab
          tabId="cmp_edit_resend"
          isActive={true}
          data={composeState}
          accounts={[SAMPLE_ACCOUNT]}
          signatures={[]}
          undoSendSecs={5}
          onChange={(updater) => {
            composeState = updater(composeState);
            rerender(
              <I18nProvider locale="zh-CN">
                <ComposeTab
                  tabId="cmp_edit_resend"
                  isActive={true}
                  data={composeState}
                  accounts={[SAMPLE_ACCOUNT]}
                  signatures={[]}
                  undoSendSecs={5}
                  onChange={vi.fn()}
                  onSent={vi.fn()}
                />
              </I18nProvider>,
            );
          }}
          onSent={vi.fn()}
        />
      </I18nProvider>,
    );

    // 1. Send v1 -> backend reports failed
    fireEvent.click(screen.getByRole("button", { name: /^发送/ }));
    await screen.findByRole("button", { name: /撤销发送/ });
    listenerRef.current?.({
      outbox_id: "out_old_fail",
      status: "failed",
      message_id: null,
      eml_rel_path: null,
      mode: "smtp-live",
      warning: null,
      error: "550 Temporary failure",
    });
    await screen.findByRole("alert");

    // 2. Edit subject (triggers emitDirtyChange), then click Send again
    const subjInput = screen.getByPlaceholderText(/主题/) as HTMLInputElement;
    fireEvent.change(subjInput, { target: { value: "Draft v2 edited" } });
    fireEvent.click(screen.getByRole("button", { name: /^发送/ }));

    await waitFor(() => expect(scheduleSpy).toHaveBeenCalledTimes(2));
    expect(discardSpy).toHaveBeenCalledWith("out_old_fail");
  });

  it("P0-1: discarding pending sends on window close invokes onDiscardPendingSends before quitting", async () => {
    const { WorkspaceModals } = await import("../components/WorkspaceModals");
    const discardPending = vi.fn().mockResolvedValue(undefined);
    const allowWindowCloseRef = { current: false };
    const setWindowCloseConfirmOpen = vi.fn();

    render(
      <I18nProvider locale="zh-CN">
        <WorkspaceModals
          folderNameModal={null}
          setFolderNameModal={vi.fn()}
          folderDeleteTarget={null}
          setFolderDeleteTarget={vi.fn()}
          emptyTrashTarget={null}
          setEmptyTrashTarget={vi.fn()}
          dirtyCloseTabId={null}
          setDirtyCloseTabId={vi.fn()}
          windowCloseConfirmOpen={true}
          setWindowCloseConfirmOpen={setWindowCloseConfirmOpen}
          permDeleteTarget={null}
          setPermDeleteTarget={vi.fn()}
          rawSourceTarget={null}
          setRawSourceTarget={vi.fn()}
          cmdkOpen={false}
          setCmdkOpen={vi.fn()}
          tabs={[
            {
              id: "cmp_pending",
              kind: "compose",
              title: "Pending",
              closable: true,
              compose: {
                accountId: "acc1",
                to: "bob@example.com",
                cc: "",
                bcc: "",
                subject: "Pending",
                htmlBody: "<p>hi</p>",
                textBody: "hi",
                references: [],
                attachments: [],
                composeKind: "new",
                dirty: true,
                sendingPending: true,
              },
            },
          ]}
          allowWindowCloseRef={allowWindowCloseRef}
          themePref="light"
          density="comfortable"
          accent="blue"
          layout="right"
          shortcutScheme="default"
          canViewRawSource={false}
          onCreateFolder={vi.fn()}
          onRenameFolder={vi.fn()}
          onDeleteFolder={vi.fn()}
          onEmptyTrashFolder={vi.fn()}
          onForceCloseTab={vi.fn()}
          onDiscardPendingSends={discardPending}
          onRefreshMessages={vi.fn()}
          onDeletePermanently={vi.fn()}
          onCompose={vi.fn()}
          onSync={vi.fn()}
          onViewCurrentRawSource={vi.fn()}
          onCycleTheme={vi.fn()}
          onToggleDensity={vi.fn()}
          onToggleAccent={vi.fn()}
          onToggleLayout={vi.fn()}
          onCycleShortcuts={vi.fn()}
          onOpenMcpTab={vi.fn()}
          onOpenAccountsTab={vi.fn()}
          onOpenArchiveTab={vi.fn()}
          onOpenFiltersTab={vi.fn()}
          onOpenContactsTab={vi.fn()}
          onOpenAttachmentsTab={vi.fn()}
          onOpenSettings={vi.fn()}
          onRebuildIndex={vi.fn()}
        />
      </I18nProvider>,
    );

    const discardBtn = await screen.findByRole("button", { name: /中止发送并退出/ });
    fireEvent.click(discardBtn);
    await waitFor(() => expect(discardPending).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(allowWindowCloseRef.current).toBe(true));
  });

  it("renders startup-paused interrupted outbox banner for multiple messages with single-click Send now and Move to drafts", async () => {
    const items: OutboxMessage[] = [
      {
        id: "out_p1",
        account_id: "acc1",
        rfc_message_id: "<p1@example.com>",
        subject: "Delayed Report 1",
        to_addrs: '["bob@example.com"]',
        cc_addrs: "[]",
        bcc_addrs: "[]",
        eml_rel_path: "Outbox/acc1/p1.eml",
        content_sha256: "sha1",
        status: "interrupted_scheduled",
        schedule_kind: "undo",
        interrupted_reason: "app_restarted",
        not_before: 1700000000,
        draft_id: null,
        sent_message_id: null,
        sent_folder_imap: "Sent",
        append_claimed_by: null,
        append_claimed_at: null,
        followup_delay_secs: null,
        followup_remind_at: null,
        attempts: 0,
        last_error: "",
        created_at: 1700000000,
        updated_at: 1700000100,
      },
      {
        id: "out_p2",
        account_id: "acc1",
        rfc_message_id: "<p2@example.com>",
        subject: "Delayed Report 2",
        to_addrs: '["carol@example.com"]',
        cc_addrs: "[]",
        bcc_addrs: "[]",
        eml_rel_path: "Outbox/acc1/p2.eml",
        content_sha256: "sha2",
        status: "interrupted_scheduled",
        schedule_kind: "undo",
        interrupted_reason: "app_restarted",
        not_before: 1700000010,
        draft_id: null,
        sent_message_id: null,
        sent_folder_imap: "Sent",
        append_claimed_by: null,
        append_claimed_at: null,
        followup_delay_secs: null,
        followup_remind_at: null,
        attempts: 0,
        last_error: "",
        created_at: 1700000010,
        updated_at: 1700000100,
      },
    ];

    let resolveSend!: () => void;
    const sendPromise = new Promise<void>((r) => {
      resolveSend = r;
    });
    const onSendNow = vi.fn().mockImplementation(() => sendPromise);
    const onMoveToDraft = vi.fn().mockResolvedValue(undefined);

    render(
      <I18nProvider locale="zh-CN">
        <InterruptedOutboxBanner
          items={items}
          accounts={[SAMPLE_ACCOUNT]}
          onSendNow={onSendNow}
          onMoveToDraft={onMoveToDraft}
        />
      </I18nProvider>,
    );

    const banner = screen.getByTestId("interrupted-outbox-banner");
    expect(banner.textContent).toContain("2 封待发邮件");
    const rows = screen.getAllByTestId("interrupted-outbox-item");
    expect(rows).toHaveLength(2);

    // Double-clicking "立即发送" while in flight must invoke onSendNow only once.
    const sendBtns = screen.getAllByTestId("interrupted-outbox-send-now");
    fireEvent.click(sendBtns[0]);
    fireEvent.click(sendBtns[0]);
    expect(onSendNow).toHaveBeenCalledTimes(1);
    expect(onSendNow).toHaveBeenCalledWith("out_p1");

    resolveSend();
    await waitFor(() => expect((sendBtns[1] as HTMLButtonElement).disabled).toBe(false));

    // Clicking "改回草稿" on item #2 invokes onMoveToDraft with out_p2.
    const draftBtns = screen.getAllByTestId("interrupted-outbox-to-draft");
    fireEvent.click(draftBtns[1]);
    await waitFor(() => expect(onMoveToDraft).toHaveBeenCalledTimes(1));
    expect(onMoveToDraft).toHaveBeenCalledWith("out_p2");
  });

  it("hydrateDraftInlineImages resolves all signature logo and quoted original CIDs on restored outbox draft", () => {
    const restoredHtml = [
      "<p>您好，附件为最新季度报价单，请查收。</p>",
      '<div data-rf-signature="1"><table><tr><td><img src="cid:sig_logo@rf" alt="Logo"></td><td>林晨 · 工程部</td></tr></table></div>',
      '<div class="rf-quote-wrap"><blockquote class="rf-quote"><p>原始引用附图：<img src="cid:quote_chart@rf" alt="Chart"></p></blockquote></div>',
    ].join("");
    const restoredAtts: ComposeAttachment[] = [
      {
        id: "datt_1",
        draft_attachment_id: "datt_1",
        filename: "sig_logo.png",
        content_type: "image/png",
        size_bytes: 67,
        content_id: "sig_logo@rf",
        is_inline: true,
        data_uri: "data:image/png;base64,SIGLOGO==",
      },
      {
        id: "datt_2",
        draft_attachment_id: "datt_2",
        filename: "quote_chart.png",
        content_type: "image/png",
        size_bytes: 67,
        content_id: "quote_chart@rf",
        is_inline: true,
        data_uri: "data:image/png;base64,QUOTECHART==",
      },
      {
        id: "datt_3",
        draft_attachment_id: "datt_3",
        filename: "季度报价单_2026.txt",
        content_type: "text/plain",
        size_bytes: 24,
        is_inline: false,
      },
    ];

    const hydrated = hydrateDraftInlineImages(restoredHtml, restoredAtts);
    expect(hydrated).toContain('src="data:image/png;base64,SIGLOGO=="');
    expect(hydrated).toContain('data-cid="sig_logo@rf"');
    expect(hydrated).toContain('src="data:image/png;base64,QUOTECHART=="');
    expect(hydrated).toContain('data-cid="quote_chart@rf"');
    expect(hydrated).not.toContain('src="cid:');
  });
});
