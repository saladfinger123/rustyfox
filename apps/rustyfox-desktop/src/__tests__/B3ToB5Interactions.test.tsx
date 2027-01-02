import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { createRef } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { api } from "../api";
import { ComposeTab } from "../components/ComposeTab";
import { TitleBar } from "../components/TitleBar";
import { useShortcuts } from "../hooks/useShortcuts";
import { I18nProvider } from "../i18n";
import type { Account, WorkspaceTab } from "../types";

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

function ShortcutUndoHarness({ onUndo }: { onUndo: () => void }) {
  const mailTab: WorkspaceTab = { id: "mail", kind: "mail", title: "邮件", closable: false };
  useShortcuts({
    activeTab: mailTab,
    activeTabId: "mail",
    tabs: [mailTab],
    shortcutScheme: "default",
    messages: [],
    selectedId: null,
    checkedIds: new Set(),
    labels: [],
    detail: null,
    tabDetails: {},
    hasModalOpen: false,
    onSelectTab: vi.fn(),
    onRequestCloseTab: vi.fn(),
    onOpenCompose: vi.fn(),
    onOpenMessageTab: vi.fn(),
    onOpenSingletonTab: vi.fn(),
    onOpenSettings: vi.fn(),
    onToggleCmdk: vi.fn(),
    onDismissOverlays: vi.fn(),
    onToggleLayout: vi.fn(),
    onZoomFont: vi.fn(),
    onSyncActive: vi.fn(),
    onFocusSearch: vi.fn(),
    onSelectMessage: vi.fn(),
    onUndo,
    onScrollToIndex: vi.fn(),
    onReplyAction: vi.fn(),
    onMoveRole: vi.fn(),
    onRequestPermanentDelete: vi.fn(),
    onToggleStar: vi.fn(),
    onToggleRead: vi.fn(),
    onToggleBulkLabelMenu: vi.fn(),
    onOpenSingleLabelMenu: vi.fn(),
    onOpenRawSource: vi.fn(),
  });
  return (
    <div>
      <button type="button">List Area</button>
      <input aria-label="Text Input" />
    </div>
  );
}

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe("B3–B5 Desktop Interactions", () => {
  it("B3: triggers Ctrl+Z undo outside inputs and preserves native Ctrl+Z inside inputs", () => {
    const onUndo = vi.fn();
    render(<ShortcutUndoHarness onUndo={onUndo} />);

    // Inside text input -> must NOT intercept Ctrl+Z
    const input = screen.getByLabelText("Text Input");
    fireEvent.keyDown(input, { key: "z", ctrlKey: true });
    expect(onUndo).not.toHaveBeenCalled();

    // Outside input -> calls onUndo
    const btn = screen.getByText("List Area");
    fireEvent.keyDown(btn, { key: "z", ctrlKey: true });
    expect(onUndo).toHaveBeenCalledTimes(1);
  });

  it("B4: auto-focuses To for new/forward, body for reply/draft, restores focus on tab switch, and shows inline retry bar on send failure", async () => {
    const sendSpy = vi
      .spyOn(api, "sendEmail")
      .mockRejectedValueOnce(new Error("SMTP 421 temporary failure"))
      .mockResolvedValueOnce({
        message_id: "sent_1",
        eml_rel_path: "Mail/acc1/Sent/2026-12/sent_1.eml",
        mode: "demo",
        warning: null,
      });
    const onSent = vi.fn();

    // 1. New compose focuses To input
    const { rerender, unmount } = render(
      <I18nProvider locale="zh-CN">
        <ComposeTab
          tabId="cmp_new"
          isActive={true}
          data={{
            accountId: "acc1",
            to: "bob@example.com",
            cc: "",
            bcc: "",
            subject: "Hello",
            htmlBody: "<p>Hi Bob</p>",
            textBody: "Hi Bob",
            references: [],
            attachments: [],
            composeKind: "new",
            dirty: true,
          }}
          accounts={[SAMPLE_ACCOUNT]}
          signatures={[]}
          undoSendSecs={0}
          onChange={vi.fn()}
          onSent={onSent}
        />
      </I18nProvider>,
    );

    const toInput = screen.getByLabelText("收件人");
    await waitFor(() => expect(document.activeElement).toBe(toInput));

    // Focus subject, switch tab away (isActive=false), then back (isActive=true) -> restores focus to subject!
    const subjectInput = screen.getByLabelText("主题") as HTMLInputElement;
    subjectInput.focus();
    fireEvent.focus(subjectInput);
    expect(document.activeElement).toBe(subjectInput);

    rerender(
      <I18nProvider locale="zh-CN">
        <ComposeTab
          tabId="cmp_new"
          isActive={false}
          data={{
            accountId: "acc1",
            to: "bob@example.com",
            cc: "",
            bcc: "",
            subject: "Hello",
            htmlBody: "<p>Hi Bob</p>",
            textBody: "Hi Bob",
            references: [],
            attachments: [],
            composeKind: "new",
            dirty: true,
          }}
          accounts={[SAMPLE_ACCOUNT]}
          signatures={[]}
          undoSendSecs={0}
          onChange={vi.fn()}
          onSent={onSent}
        />
      </I18nProvider>,
    );
    subjectInput.blur();

    rerender(
      <I18nProvider locale="zh-CN">
        <ComposeTab
          tabId="cmp_new"
          isActive={true}
          data={{
            accountId: "acc1",
            to: "bob@example.com",
            cc: "",
            bcc: "",
            subject: "Hello",
            htmlBody: "<p>Hi Bob</p>",
            textBody: "Hi Bob",
            references: [],
            attachments: [],
            composeKind: "new",
            dirty: true,
          }}
          accounts={[SAMPLE_ACCOUNT]}
          signatures={[]}
          undoSendSecs={0}
          onChange={vi.fn()}
          onSent={onSent}
        />
      </I18nProvider>,
    );
    await waitFor(() => expect(document.activeElement).toBe(subjectInput));

    // Send failure keeps persistent error bar with Retry button
    fireEvent.click(screen.getByRole("button", { name: /^发送/ }));
    await waitFor(() => expect(screen.getByRole("alert")).toBeTruthy());
    expect(screen.getByText(/SMTP 421 temporary failure/)).toBeTruthy();
    const retryBtn = screen.getByRole("button", { name: "重试发送" });
    fireEvent.click(retryBtn);
    await waitFor(() => expect(onSent).toHaveBeenCalledWith("cmp_new"));
    expect(sendSpy).toHaveBeenCalledTimes(2);
    unmount();

    // 2. Reply compose focuses body editor (ProseMirror contenteditable)
    const { container: replyContainer } = render(
      <I18nProvider locale="zh-CN">
        <ComposeTab
          tabId="cmp_reply"
          isActive={true}
          data={{
            accountId: "acc1",
            to: "bob@example.com",
            cc: "",
            bcc: "",
            subject: "Re: Hello",
            htmlBody: "<p></p>",
            textBody: "",
            references: [],
            attachments: [],
            composeKind: "reply",
            dirty: false,
          }}
          accounts={[SAMPLE_ACCOUNT]}
          signatures={[]}
          undoSendSecs={0}
          onChange={vi.fn()}
          onSent={vi.fn()}
        />
      </I18nProvider>,
    );
    await waitFor(() => {
      const editorEl = replyContainer.querySelector(".ProseMirror");
      expect(editorEl).not.toBeNull();
      expect(editorEl?.contains(document.activeElement) || document.activeElement === editorEl).toBe(true);
    });
  });

  it("B5: pins Mail tab outside scrollable tabs, moves density/layout/accent into view menu, and toggles narrow search", () => {
    const onToggleDensity = vi.fn();
    const onToggleLayout = vi.fn();
    const onToggleAccent = vi.fn();
    const onRequestCloseTab = vi.fn();
    const tabs: WorkspaceTab[] = [
      { id: "mail", kind: "mail", title: "邮件", closable: false },
      { id: "msg_1", kind: "message", title: "项目进度同步与评审纪要", closable: true, messageId: "m1" },
      { id: "msg_2", kind: "message", title: "Q4 预算确认", closable: true, messageId: "m2" },
      { id: "tab_contacts", kind: "contacts", title: "通讯录", closable: true },
      { id: "tab_settings", kind: "settings", title: "设置", closable: true },
    ];
    const { container } = render(
      <I18nProvider locale="zh-CN">
        <TitleBar
          tabs={tabs}
          activeTabId="tab_settings"
          overflowMenuOpen={false}
          searchInput=""
          searchInputRef={createRef<HTMLInputElement>()}
          status={null}
          syncing={false}
          density="comfortable"
          layout="right"
          accent="blue"
          themePref="light"
          isMaximized={false}
          strokeW={1.65}
          onOpenCompose={vi.fn()}
          onSelectTab={vi.fn()}
          onRequestCloseTab={onRequestCloseTab}
          onOpenTabContextMenu={vi.fn()}
          onToggleOverflowMenu={vi.fn()}
          onCloseOverflowMenu={vi.fn()}
          onSearchInputChange={vi.fn()}
          onOpenCmdk={vi.fn()}
          onOpenMcpTab={vi.fn()}
          onSyncActive={vi.fn()}
          onToggleDensity={onToggleDensity}
          onToggleLayout={onToggleLayout}
          onToggleAccent={onToggleAccent}
          onCycleTheme={vi.fn()}
          onMinimize={vi.fn()}
          onToggleMax={vi.fn()}
          onMaximizeMouseEnter={vi.fn()}
          onMaximizeMouseLeave={vi.fn()}
          onCloseWindow={vi.fn()}
        />
      </I18nProvider>,
    );

    // Mail tab is pinned OUTSIDE .rf-tabs scroll area
    const pinnedMail = container.querySelector('.rf-tab-pinned[data-tab-id="mail"]');
    const scrollArea = container.querySelector(".rf-tabs");
    expect(pinnedMail).not.toBeNull();
    expect(scrollArea?.contains(pinnedMail)).toBe(false);
    expect(scrollArea?.querySelectorAll(".rf-tab")).toHaveLength(4);

    // Density / Layout / Accent live inside the View Menu popover
    fireEvent.click(screen.getByRole("button", { name: "视图与外观" }));
    fireEvent.click(screen.getByRole("menuitem", { name: /列表密度/ }));
    expect(onToggleDensity).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getByRole("button", { name: "视图与外观" }));
    fireEvent.click(screen.getByRole("menuitem", { name: /阅读区布局/ }));
    expect(onToggleLayout).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getByRole("button", { name: "视图与外观" }));
    fireEvent.click(screen.getByRole("menuitem", { name: /强调色/ }));
    expect(onToggleAccent).toHaveBeenCalledTimes(1);

    // Narrow search icon button expands search bar
    const searchToggle = container.querySelector<HTMLButtonElement>(".rf-search-toggle")!;
    fireEvent.click(searchToggle);
    expect(container.querySelector(".rf-search-bar.narrow-open")).not.toBeNull();
  });

  it("preserved quote iframe intercepts external http(s) and mailto links without relaxing CSP", async () => {
    const openExternalSpy = vi.spyOn(api, "openExternalUrl").mockResolvedValue(undefined);
    const onMailto = vi.fn();

    const { container } = render(
      <I18nProvider locale="zh-CN">
        <ComposeTab
          tabId="cmp_quote"
          isActive={true}
          data={{
            accountId: "acc1",
            to: "bob@example.com",
            cc: "",
            bcc: "",
            subject: "Re: Link Check",
            htmlBody: "<p>Reply</p>",
            textBody: "Reply",
            quotedHtml:
              '<div data-rf-preview-expanded="1"><a id="ext" href="https://example.org/docs">Docs</a><a id="mail" href="mailto:support@example.org?subject=Help">Mail</a></div>',
            references: [],
            attachments: [],
            composeKind: "reply",
            dirty: false,
          }}
          accounts={[SAMPLE_ACCOUNT]}
          signatures={[]}
          undoSendSecs={0}
          onChange={vi.fn()}
          onSent={vi.fn()}
          onMailto={onMailto}
        />
      </I18nProvider>,
    );

    const iframe = container.querySelector<HTMLIFrameElement>("iframe.rf-preserved-quote-frame");
    expect(iframe).not.toBeNull();
    // Simulate iframe document loaded in jsdom
    const iframeDoc = iframe!.contentDocument!;
    iframeDoc.open();
    iframeDoc.write(iframe!.getAttribute("srcdoc") ?? "");
    iframeDoc.close();
    fireEvent.load(iframe!);

    // Strict CSP must remain intact
    expect(iframe!.getAttribute("srcdoc")).toContain("default-src 'none'");

    // External HTTPS link routes to openExternalUrl
    const extLink = iframeDoc.getElementById("ext") as HTMLAnchorElement;
    expect(extLink).not.toBeNull();
    const extEvt = new MouseEvent("click", { bubbles: true, cancelable: true });
    extLink.dispatchEvent(extEvt);
    expect(extEvt.defaultPrevented).toBe(true);
    expect(openExternalSpy).toHaveBeenCalledWith("https://example.org/docs");

    // mailto link routes to onMailto handler
    const mailLink = iframeDoc.getElementById("mail") as HTMLAnchorElement;
    expect(mailLink).not.toBeNull();
    const mailEvt = new MouseEvent("click", { bubbles: true, cancelable: true });
    mailLink.dispatchEvent(mailEvt);
    expect(mailEvt.defaultPrevented).toBe(true);
    expect(onMailto).toHaveBeenCalledWith("support@example.org", "Help");
  });
});
