import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { StatusBar } from "../components/StatusBar";
import { WorkspaceContextMenus } from "../components/WorkspaceContextMenus";
import { I18nProvider } from "../i18n";
import type { Account, MessageHeader, OutboxMessage, PendingImapOp } from "../types";

const SAMPLE_ACCOUNT: Account = {
  id: "acc1",
  kind: "imap",
  email: "alice@example.com",
  display_name: "Alice",
  imap_host: "imap.example.com",
  imap_port: 993,
  imap_tls: "implicit_tls",
  smtp_host: "smtp.example.com",
  smtp_port: 465,
  smtp_tls: "implicit_tls",
  username: "alice@example.com",
  send_imap_id: false,
  auto_append_sent: true,
};

const SAMPLE_MSG: MessageHeader = {
  id: "msg_1",
  account_id: "acc1",
  folder_id: "fld_inbox",
  imap_uid: 10,
  rfc_message_id: "<m1@example.com>",
  in_reply_to: null,
  references: [],
  thread_id: "thr_1",
  subject: "Q4 Budget Review",
  from_name: "Bob",
  from_addr: "bob@example.com",
  to_addrs: "alice@example.com",
  cc_addrs: "",
  date_ts: 1_797_740_000,
  snippet: "Please review",
  is_read: false,
  is_starred: false,
  has_attachment: false,
  size_bytes: 2048,
  eml_rel_path: "Mail/acc1/INBOX/2026-12/m1.eml",
  content_sha256: "abc",
  sync_state: "full",
  sender_auth: "unverifiable",
};

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe("B6 Context menu reply actions & StatusBar unsynced operations panel", () => {
  it("shows Reply, Reply All, and Forward at the top of the mail context menu", () => {
    const onReplyMessage = vi.fn();
    const onDismissMailMenu = vi.fn();

    render(
      <I18nProvider locale="zh-CN">
        <WorkspaceContextMenus
          tabContextMenu={null}
          mailContextMenu={{ x: 100, y: 120, msg: SAMPLE_MSG }}
          folderContextMenu={null}
          labels={[]}
          labelsByMsg={{}}
          onDismissTabMenu={vi.fn()}
          onDismissMailMenu={onDismissMailMenu}
          onDismissFolderMenu={vi.fn()}
          onRequestCloseTab={vi.fn()}
          onCloseOtherTabs={vi.fn()}
          onCloseTabsToRight={vi.fn()}
          onOpenMessageTab={vi.fn()}
          onReplyMessage={onReplyMessage}
          onViewRawSource={vi.fn()}
          onToggleRead={vi.fn().mockResolvedValue(undefined)}
          onToggleStar={vi.fn().mockResolvedValue(undefined)}
          onToggleLabel={vi.fn().mockResolvedValue(undefined)}
          onMoveRole={vi.fn().mockResolvedValue(undefined)}
          onRejectSender={vi.fn().mockResolvedValue(undefined)}
          onRequestPermDelete={vi.fn()}
          onOpenFolderNameModal={vi.fn()}
          onMarkFolderAllRead={vi.fn().mockResolvedValue(undefined)}
          onRequestDeleteFolder={vi.fn()}
          onRequestEmptyTrash={vi.fn()}
        />
      </I18nProvider>,
    );

    const items = screen.getAllByRole("menuitem");
    expect(items[0].textContent).toContain("回复");
    expect(items[1].textContent).toContain("全部回复");
    expect(items[2].textContent).toContain("转发");

    fireEvent.click(items[0]);
    expect(onReplyMessage).toHaveBeenCalledWith("reply", SAMPLE_MSG);
    fireEvent.click(items[1]);
    expect(onReplyMessage).toHaveBeenCalledWith("reply_all", SAMPLE_MSG);
    fireEvent.click(items[2]);
    expect(onReplyMessage).toHaveBeenCalledWith("forward", SAMPLE_MSG);
  });

  it("displays unsynced count in StatusBar and opens retry/discard panel (hiding retry on unknown outbox)", async () => {
    const pendingOps: PendingImapOp[] = [
      {
        id: 7,
        account_id: "acc1",
        op_kind: "move",
        src_folder_imap: "INBOX",
        target_folder_imap: "Archive",
        uid: 42,
        message_id: "msg_1",
        payload_json: "{}",
        attempts: 5,
        last_error: "NO Mailbox does not exist",
        created_at: 1_797_740_000,
      },
    ];
    const failedOutbox: OutboxMessage[] = [
      {
        id: "out_failed",
        account_id: "acc1",
        rfc_message_id: "<f@example.com>",
        subject: "Rejected Mail",
        to_addrs: '["bob@example.com"]',
        cc_addrs: "[]",
        bcc_addrs: "[]",
        eml_rel_path: "Outbox/acc1/out_failed.eml",
        content_sha256: "h1",
        status: "failed",
        schedule_kind: "undo",
        interrupted_reason: "",
        not_before: 1_797_740_000,
        draft_id: null,
        sent_message_id: null,
        sent_folder_imap: "Sent",
        append_claimed_by: null,
        append_claimed_at: null,
        followup_delay_secs: null,
        followup_remind_at: null,
        attempts: 1,
        last_error: "550 User unknown",
        created_at: 1_797_740_000,
        updated_at: 1_797_740_000,
      },
      {
        id: "out_unknown",
        account_id: "acc1",
        rfc_message_id: "<u@example.com>",
        subject: "Dropped Mid-Flight",
        to_addrs: '["bob@example.com"]',
        cc_addrs: "[]",
        bcc_addrs: "[]",
        eml_rel_path: "Outbox/acc1/out_unknown.eml",
        content_sha256: "h2",
        status: "unknown",
        schedule_kind: "undo",
        interrupted_reason: "",
        not_before: 1_797_740_000,
        draft_id: null,
        sent_message_id: null,
        sent_folder_imap: "Sent",
        append_claimed_by: null,
        append_claimed_at: null,
        followup_delay_secs: null,
        followup_remind_at: null,
        attempts: 1,
        last_error: "incomplete response",
        created_at: 1_797_740_000,
        updated_at: 1_797_740_000,
      },
    ];
    const onRetryPendingOps = vi.fn().mockResolvedValue(undefined);
    const onDiscardPendingOps = vi.fn().mockResolvedValue(undefined);
    const onRetryOutboxItem = vi.fn().mockResolvedValue(undefined);
    const onDiscardOutboxItem = vi.fn().mockResolvedValue(undefined);

    render(
      <I18nProvider locale="zh-CN">
        <StatusBar
          demoMode={false}
          accounts={[SAMPLE_ACCOUNT]}
          activeAccountId="acc1"
          activeFolder={null}
          accountStatuses={{}}
          syncingAccounts={{}}
          syncProgressByAccount={{}}
          lastSyncDone={null}
          importProgress={null}
          updateProgress={null}
          loadingMessages={false}
          loadingOlder={false}
          isMailTab={true}
          isDraftsView={false}
          showFolderUnread={false}
          totalMessages={12}
          checkedCount={0}
          strokeW={1.7}
          pendingImapOps={pendingOps}
          failedOutbox={failedOutbox}
          onRetryPendingOps={onRetryPendingOps}
          onDiscardPendingOps={onDiscardPendingOps}
          onRetryOutboxItem={onRetryOutboxItem}
          onDiscardOutboxItem={onDiscardOutboxItem}
          onOpenAccounts={vi.fn()}
        />
      </I18nProvider>,
    );

    const badge = screen.getByRole("button", { name: "3 项未同步" });
    fireEvent.click(badge);

    const dialog = screen.getByRole("dialog", { name: "未同步操作与待处理发件" });
    expect(dialog.textContent).toContain("Rejected Mail");
    expect(dialog.textContent).toContain("Dropped Mid-Flight");
    expect(dialog.textContent).toContain("移动邮件");
    expect(dialog.textContent).toContain("已暂停自动重试");
    expect(dialog.textContent).toContain("投递结果不明");

    // Retry buttons should only exist for `out_failed` and `pendingOp #7` (2 total, NOT for `out_unknown`!)
    const retryButtons = screen.getAllByRole("button", { name: "重试" });
    expect(retryButtons).toHaveLength(2);

    fireEvent.click(retryButtons[0]);
    expect(onRetryOutboxItem).toHaveBeenCalledWith("out_failed");
    await waitFor(() => expect((retryButtons[1] as HTMLButtonElement).disabled).toBe(false));

    fireEvent.click(retryButtons[1]);
    expect(onRetryPendingOps).toHaveBeenCalledWith([7]);
    const retryAllBtn = screen.getByRole("button", { name: "全部重试" }) as HTMLButtonElement;
    await waitFor(() => expect(retryAllBtn.disabled).toBe(false));

    fireEvent.click(retryAllBtn);
    expect(onRetryPendingOps).toHaveBeenCalledWith();

    const discardButtons = screen.getAllByRole("button", { name: "放弃" }) as HTMLButtonElement[];
    expect(discardButtons).toHaveLength(3);
    await waitFor(() => expect(discardButtons[2].disabled).toBe(false));
    fireEvent.click(discardButtons[2]);
    expect(onDiscardPendingOps).toHaveBeenCalledWith([7]);
  });
});
