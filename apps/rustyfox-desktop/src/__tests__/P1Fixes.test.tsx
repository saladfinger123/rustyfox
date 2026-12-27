import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { api } from "../api";
import { MailList } from "../components/MailList";
import { MoveToModal } from "../components/MoveToModal";
import { ReadingPane } from "../components/ReadingPane";
import { I18nProvider } from "../i18n";
import type { Account, Folder, MessageHeader, RenderedMessage, ThreadSummary } from "../types";

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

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

function makeHeader(id: string, subject: string, fromAddr = "trusted@partner.cn"): MessageHeader {
  return {
    id,
    account_id: "acc1",
    folder_id: "fld_drafts",
    imap_uid: 10,
    rfc_message_id: `<${id}@example.com>`,
    in_reply_to: null,
    references: [],
    thread_id: `thr_${id}`,
    subject,
    from_name: "Partner",
    from_addr: fromAddr,
    to_addrs: "me@example.com",
    cc_addrs: "",
    date_ts: Math.floor(Date.now() / 1000) - 60,
    snippet: "snippet",
    is_read: false,
    is_starred: false,
    has_attachment: false,
    size_bytes: 1024,
    eml_rel_path: "",
    content_sha256: "",
    sync_state: "full",
    sender_auth: "pass",
  };
}

function baseMailListProps() {
  return {
    searchInput: "",
    mailSort: "date_desc" as const,
    loadingMessages: false,
    messagesError: null,
    hasMoreMessages: false,
    loadingMore: false,
    density: "comfortable" as const,
    selectedId: null,
    checkedIds: new Set<string>(),
    labels: [],
    labelsByMsg: {},
    bulkLabelMenuOpen: false,
    scrollToIndexRef: { current: null },
    onToggleConversationMode: vi.fn(),
    onSetMailSort: vi.fn(),
    onToggleOperatorChip: vi.fn(),
    onToggleBulkLabelMenu: vi.fn(),
    onCloseBulkLabelMenu: vi.fn(),
    onToggleLabel: vi.fn(async () => {}),
    onMoveRole: vi.fn(async () => {}),
    onBulkSetFlags: vi.fn(async () => {}),
    onClearChecked: vi.fn(),
    onSetCheckedIds: vi.fn(),
    onToggleCheck: vi.fn(),
    onSelectMessage: vi.fn(),
    onOpenMessageTab: vi.fn(),
    onOpenMailContextMenu: vi.fn(),
    onToggleStar: vi.fn(async () => {}),
    onOpenCompose: vi.fn(),
    onOpenSingletonTab: vi.fn(),
    onDeleteDraft: vi.fn(async () => {}),
    onLoadMore: vi.fn(async () => {}),
    onRetryMessages: vi.fn(async () => {}),
    hasActiveFilter: false,
  };
}

describe("P1 Frontend Fixes", () => {
  it("P1-4: Drafts view renders remote IMAP drafts even when local drafts list is empty", () => {
    const remoteDraft = makeHeader("m_remote_draft", "Remote Server Draft");
    render(
      <I18nProvider locale="zh-CN">
        <MailList
          {...baseMailListProps()}
          activeFolderLabel="草稿箱"
          viewKey="acc1|fld_drafts"
          loadedViewKey="acc1|fld_drafts"
          messages={[remoteDraft]}
          threads={[]}
          totalMessages={1}
          drafts={[]}
          isDraftsView={true}
          conversationMode={false}
        />
      </I18nProvider>,
    );

    expect(screen.queryByText(/暂无草稿/)).toBeNull();
    expect(screen.getByText("1 份")).toBeTruthy();
  });

  it("P1-7: Conversation mode shows 'Select all N matching' banner when totalMessages > threads.length", () => {
    const m1 = makeHeader("m1", "Thread 1 msg 1");
    const m2 = makeHeader("m2", "Thread 1 msg 2");
    const m3 = makeHeader("m3", "Thread 1 msg 3");
    const thr: ThreadSummary = {
      thread_id: "thr1",
      latest_message: m1,
      thread_count: 3,
      unread_count: 1,
      any_starred: false,
      has_attachment: false,
      participants: ["Partner"],
      message_ids: ["m1", "m2", "m3"],
    };
    const onSelectAllMatching = vi.fn();

    render(
      <I18nProvider locale="zh-CN">
        <MailList
          {...baseMailListProps()}
          activeFolderLabel="收件箱"
          viewKey="acc1|fld_inbox"
          loadedViewKey="acc1|fld_inbox"
          messages={[m1, m2, m3]}
          threads={[thr]}
          totalMessages={2}
          drafts={[]}
          isDraftsView={false}
          conversationMode={true}
          hasMoreMessages={true}
          selectedId="m1"
          checkedIds={new Set(["m1", "m2", "m3"])}
          allMatchingSelected={false}
          onSelectAllMatching={onSelectAllMatching}
        />
      </I18nProvider>,
    );

    const expandBtn = screen.getByRole("button", { name: "全选 2 封" });
    fireEvent.click(expandBtn);
    expect(onSelectAllMatching).toHaveBeenCalledTimes(1);
  });

  it("P1-10: MoveToModal ignores Enter while IME composition is active", () => {
    const onSelectFolder = vi.fn().mockResolvedValue(undefined);
    const folder: Folder = {
      id: "fld_proj",
      account_id: "acc1",
      imap_name: "Projects",
      display_name: "项目",
      role: "custom",
      uid_validity: 1,
      last_uid: 10,
      unread_count: 0,
    };

    render(
      <I18nProvider locale="zh-CN">
        <MoveToModal
          open={true}
          targetCount={1}
          accounts={[SAMPLE_ACCOUNT]}
          folders={[folder]}
          targetAccountIds={["acc1"]}
          onSelectFolder={onSelectFolder}
          onClose={vi.fn()}
        />
      </I18nProvider>,
    );

    const dialog = screen.getByRole("dialog");
    fireEvent.keyDown(dialog, { key: "Enter", keyCode: 229 });
    expect(onSelectFolder).not.toHaveBeenCalled();
  });

  it("P1-8: ReadingPane reloads trusted-sender remote image with identical URL on second message", async () => {
    const fetchSpy = vi
      .spyOn(api, "fetchRemoteImages")
      .mockResolvedValue({ "https://cdn.partner.cn/logo.png": "data:image/png;base64,AAA" });
    vi.spyOn(api, "getDraft").mockResolvedValue(null);

    const makeDetail = (id: string): RenderedMessage => ({
      header: makeHeader(id, `Msg ${id}`, "trusted@partner.cn"),
      text_body: "hello",
      sanitized_html: '<p><img src="https://cdn.partner.cn/logo.png" /></p>',
      attachments: [],
      thread: [],
      labels: [],
      reply_to: null,
      one_click_unsubscribe_url: null,
      auth_info: null,
      warnings: [],
    });

    const { rerender } = render(
      <I18nProvider locale="zh-CN">
        <ReadingPane
          detail={makeDetail("m_img_1")}
          allLabels={[]}
          trustedSenders={["trusted@partner.cn"]}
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
        />
      </I18nProvider>,
    );

    await waitFor(() => expect(fetchSpy).toHaveBeenCalledTimes(1));

    rerender(
      <I18nProvider locale="zh-CN">
        <ReadingPane
          detail={makeDetail("m_img_2")}
          allLabels={[]}
          trustedSenders={["trusted@partner.cn"]}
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
        />
      </I18nProvider>,
    );

    await waitFor(() => expect(fetchSpy).toHaveBeenCalledTimes(2));
  });
});
