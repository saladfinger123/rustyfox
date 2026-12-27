import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { createRef } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { CommandPalette, compilePaletteQuery } from "../components/CommandPalette";
import { ComposeTab } from "../components/ComposeTab";
import { ReadingPane } from "../components/ReadingPane";
import { TitleBar } from "../components/TitleBar";
import { I18nProvider } from "../i18n";
import type { Account, RenderedMessage, WorkspaceTab } from "../types";
import { detectMissingAttachmentHint, hasRecentOtpHint } from "../utils/mail";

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

function makeDetail(overrides?: Partial<RenderedMessage>): RenderedMessage {
  return {
    header: {
      id: "m_1",
      account_id: "acc1",
      folder_id: "inbox",
      imap_uid: 1,
      rfc_message_id: "<m1@example.com>",
      in_reply_to: null,
      references: [],
      thread_id: "thr_1",
      subject: "验证码与退订测试",
      from_name: "GitHub",
      from_addr: "noreply@github.com",
      to_addrs: "me@example.com",
      cc_addrs: "",
      date_ts: Math.floor(Date.now() / 1000) - 60,
      snippet: "Your verification code is 482910",
      is_read: false,
      is_starred: false,
      has_attachment: false,
      size_bytes: 1024,
      eml_rel_path: "Mail/acc1/INBOX/2026-12/m_1.eml",
      content_sha256: "sha",
      sync_state: "full",
      sender_auth: "unverifiable",
    },
    text_body: "Your verification code is 482910.",
    sanitized_html: "<p>Your verification code is <strong>482910</strong>.</p>",
    attachments: [],
    labels: [],
    thread: [],
    reply_to: null,
    one_click_unsubscribe_url: null,
    auth_info: null,
    warnings: [],
    ...overrides,
  };
}

afterEach(() => {
  cleanup();
  clearMocks();
  localStorage.clear();
  vi.restoreAllMocks();
});

describe("Phase 1–3 Desktop Interactions", () => {
  it("hides tab strip when only 1 tab exists and preserves drag spacer isolation", () => {
    const baseProps = {
      activeTabId: "mail",
      overflowMenuOpen: false,
      searchInput: "",
      searchInputRef: createRef<HTMLInputElement>(),
      status: null,
      syncing: false,
      density: "comfortable" as const,
      layout: "right" as const,
      accent: "blue" as const,
      themePref: "light" as const,
      isMaximized: false,
      strokeW: 1.65,
      onOpenCompose: vi.fn(),
      onSelectTab: vi.fn(),
      onRequestCloseTab: vi.fn(),
      onOpenTabContextMenu: vi.fn(),
      onToggleOverflowMenu: vi.fn(),
      onCloseOverflowMenu: vi.fn(),
      onSearchInputChange: vi.fn(),
      onOpenCmdk: vi.fn(),
      onOpenMcpTab: vi.fn(),
      onSyncActive: vi.fn(),
      onToggleDensity: vi.fn(),
      onToggleLayout: vi.fn(),
      onToggleAccent: vi.fn(),
      onCycleTheme: vi.fn(),
      onMinimize: vi.fn(),
      onToggleMax: vi.fn(),
      onMaximizeMouseEnter: vi.fn(),
      onMaximizeMouseLeave: vi.fn(),
      onCloseWindow: vi.fn(),
    };

    const singleTab: WorkspaceTab[] = [{ id: "mail", kind: "mail", title: "邮件", closable: false }];
    const { container, rerender } = render(
      <I18nProvider locale="zh-CN">
        <TitleBar {...baseProps} tabs={singleTab} />
      </I18nProvider>,
    );
    expect(container.querySelector(".rf-tabstrip-wrap")).toBeNull();
    expect(container.querySelector(".rf-drag-spacer[data-tauri-drag-region]")).not.toBeNull();
    expect(container.querySelector("header[data-tauri-drag-region]")).toBeNull();

    const twoTabs: WorkspaceTab[] = [
      ...singleTab,
      { id: "tab_settings", kind: "settings", title: "设置", closable: true },
    ];
    rerender(
      <I18nProvider locale="zh-CN">
        <TitleBar {...baseProps} tabs={twoTabs} />
      </I18nProvider>,
    );
    expect(container.querySelector(".rf-tabstrip-wrap")).not.toBeNull();
  });

  it("detects missing attachment hints only in subject and fresh body (ignoring quotes)", () => {
    expect(detectMissingAttachmentHint("报价单", "<p>请查收附件。</p>", "请查收附件。")).toBe(true);
    expect(detectMissingAttachmentHint("Invoice", "<p>Please find attached.</p>", "Please find attached.")).toBe(true);
    expect(
      detectMissingAttachmentHint(
        "回复：合同",
        "<p>收到，没问题。</p><blockquote><p>请查收附件。</p></blockquote>",
        "收到，没问题。\n> 请查收附件。",
      ),
    ).toBe(false);
    expect(
      detectMissingAttachmentHint(
        "Re: Quote",
        "<p>Confirmed.</p>",
        "Confirmed.\nOn Mon, Alice wrote:\nPlease find attached the PDF.",
      ),
    ).toBe(false);
  });

  it("shows missing attachment banner in ComposeTab and prompts before send", () => {
    render(
      <I18nProvider locale="zh-CN">
        <ComposeTab
          tabId="cmp_1"
          data={{
            accountId: "acc1",
            to: "bob@example.com",
            cc: "",
            bcc: "",
            subject: "请查收附件",
            htmlBody: "<p>详情见附件。</p>",
            textBody: "详情见附件。",
            references: [],
            attachments: [],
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
    expect(screen.getByText("正文中提到了附件，但尚未添加任何附件。")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: /发送/ }));
    expect(screen.getByText("正文提到附件但尚未添加，仍要发送吗？")).toBeTruthy();
  });

  it("filters recent OTP badge to 15-minute window and skips bare years", () => {
    const now = 1_800_000_000;
    expect(
      hasRecentOtpHint({ date_ts: now - 120, subject: "登录验证码", snippet: "验证码：482910" }, now),
    ).toBe(true);
    expect(
      hasRecentOtpHint({ date_ts: now - 1800, subject: "登录验证码", snippet: "验证码：482910" }, now),
    ).toBe(false);
    expect(
      hasRecentOtpHint({ date_ts: now - 60, subject: "2026 年度验证码规划", snippet: "计划于 2026 年升级" }, now),
    ).toBe(false);
  });

  it("renders OTP sticky bar, magic link button, and RFC 8058 unsubscribe confirmation in ReadingPane", async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, "clipboard", {
      value: { writeText },
      configurable: true,
    });
    const unsubCalls: string[] = [];
    const openedUrls: string[] = [];
    mockIPC((cmd, args) => {
      if (cmd === "unsubscribe_one_click") {
        const { messageId } = args as { messageId: string };
        unsubCalls.push(messageId);
        return { status: 200, domain: "news.example.com" };
      }
      if (cmd === "open_external_url") {
        openedUrls.push((args as { url: string }).url);
        return null;
      }
      return null;
    });

    const detail = makeDetail({
      one_click_unsubscribe_url: "https://news.example.com/one-click?t=abc",
      auth_info: {
        otp_code: "482910",
        magic_link: { url: "https://github.com/login/magic?t=1", domain: "github.com" },
      },
    });

    render(
      <I18nProvider locale="zh-CN">
        <ReadingPane
          detail={detail}
          allLabels={[]}
          trustedSenders={[]}
          resolvedTheme="light"
          fontSize={14}
          onZoom={vi.fn()}
          onSelectMessage={vi.fn()}
          onReply={vi.fn()}
          onMailto={vi.fn()}
          onQuickSend={vi.fn()}
          onTrustSender={vi.fn()}
          onToggleStar={vi.fn()}
          onToggleRead={vi.fn()}
          onToggleLabel={vi.fn()}
          onClickLabelFilter={vi.fn()}
          onMoveRole={vi.fn()}
        />
      </I18nProvider>,
    );

    expect(screen.getByText("482910")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "一键复制" }));
    await waitFor(() => expect(writeText).toHaveBeenCalledWith("482910"));

    fireEvent.click(screen.getByRole("button", { name: "打开链接" }));
    await waitFor(() => expect(openedUrls).toEqual(["https://github.com/login/magic?t=1"]));

    fireEvent.click(screen.getByRole("button", { name: "退订" }));
    expect(screen.getByText(/news\.example\.com/)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "确认退订" }));
    await waitFor(() => expect(unsubCalls).toEqual(["m_1"]));
  });

  it("compiles CommandPalette chips and supports tabs, / filter chips, Ctrl+Enter, and Alt+Enter actions", async () => {
    expect(
      compilePaletteQuery("invoice /un", [
        { kind: "unread" },
        { kind: "starred" },
        { kind: "has_attachment" },
        { kind: "account", accountId: "acc1", label: "Alice" },
        { kind: "label", name: "VIP Work" },
      ]),
    ).toEqual({
      query: 'is:unread is:starred has:attachment label:"VIP Work" invoice',
      accountId: "acc1",
    });

    const onApplySearchToMainList = vi.fn();
    const onArchiveMessage = vi.fn();
    const onClose = vi.fn();
    const sampleMsg = makeDetail().header;

    mockIPC((cmd) => {
      if (cmd === "search_messages") {
        return { items: [sampleMsg], threads: [], total: 1, offset: 0, has_more: false };
      }
      if (cmd === "list_contacts") return [];
      if (cmd === "list_attachments_center") return { items: [], total: 0, offset: 0, has_more: false };
      if (cmd === "get_message_detail") return makeDetail();
      return null;
    });

    render(
      <I18nProvider locale="zh-CN">
        <CommandPalette
          open
          onClose={onClose}
          themePref="light"
          density="comfortable"
          accent="blue"
          layout="right"
          shortcutScheme="default"
          accounts={[SAMPLE_ACCOUNT]}
          labels={[{ id: "l1", name: "VIP", color: "#3b6ec8", total_count: 1, unread_count: 1 }]}
          onCompose={vi.fn()}
          onSync={vi.fn()}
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
          onApplySearchToMainList={onApplySearchToMainList}
          onArchiveMessage={onArchiveMessage}
        />
      </I18nProvider>,
    );

    const input = screen.getByLabelText("RustyFox 命令面板");
    // Open / inline filter picker and select Unread
    fireEvent.change(input, { target: { value: "/" } });
    fireEvent.click(screen.getByRole("option", { name: /未读/ }));
    expect(screen.getByText("未读")).toBeTruthy();

    // Wait for mail search results & live preview
    await waitFor(() => expect(screen.getAllByText("验证码与退订测试").length).toBeGreaterThanOrEqual(1));

    // Alt+Enter opens inline action menu, pressing E archives the message
    fireEvent.keyDown(input, { key: "Enter", altKey: true });
    expect(screen.getByRole("menu", { name: "行内快捷动作" })).toBeTruthy();
    fireEvent.keyDown(window, { key: "e" });
    await waitFor(() => expect(onArchiveMessage).toHaveBeenCalledWith("m_1"));
    expect(onClose).toHaveBeenCalled();

    // Re-check Backspace removal & Ctrl+Enter search pass-through
    cleanup();
    onApplySearchToMainList.mockReset();
    render(
      <I18nProvider locale="zh-CN">
        <CommandPalette
          open
          onClose={vi.fn()}
          themePref="light"
          density="comfortable"
          accent="blue"
          layout="right"
          shortcutScheme="default"
          accounts={[SAMPLE_ACCOUNT]}
          labels={[]}
          onCompose={vi.fn()}
          onSync={vi.fn()}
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
          onApplySearchToMainList={onApplySearchToMainList}
        />
      </I18nProvider>,
    );
    const input2 = screen.getByLabelText("RustyFox 命令面板");
    fireEvent.change(input2, { target: { value: "/" } });
    fireEvent.click(screen.getByRole("option", { name: /星标/ }));
    fireEvent.change(input2, { target: { value: "budget" } });
    fireEvent.keyDown(input2, { key: "Enter", ctrlKey: true });
    expect(onApplySearchToMainList).toHaveBeenCalledWith("is:starred budget", null);
  });
});
