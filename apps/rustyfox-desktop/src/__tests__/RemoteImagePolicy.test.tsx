import { useState } from "react";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ReadingPane } from "../components/ReadingPane";
import { SettingsTab } from "../components/SettingsTab";
import { useSettings } from "../hooks/useSettings";
import { I18nProvider } from "../i18n";
import type { Folder, RemoteImagePolicy, RenderedMessage } from "../types";
import { evaluateRemoteImagePolicy } from "../utils/emailHtml";

const INBOX_FOLDER: Folder = {
  id: "fld_inbox",
  account_id: "acc1",
  imap_name: "INBOX",
  display_name: "收件箱",
  role: "inbox",
  uid_validity: 1,
  last_uid: 10,
  unread_count: 1,
};

const JUNK_FOLDER: Folder = {
  id: "fld_junk",
  account_id: "acc1",
  imap_name: "Junk",
  display_name: "垃圾邮件",
  role: "junk",
  uid_validity: 2,
  last_uid: 5,
  unread_count: 0,
};

function makeMessage(overrides: Partial<RenderedMessage> = {}): RenderedMessage {
  return {
    header: {
      id: "msg_remote_1",
      account_id: "acc1",
      folder_id: "fld_inbox",
      imap_uid: 101,
      rfc_message_id: "<r1@example.com>",
      in_reply_to: null,
      references: [],
      thread_id: "thr_r1",
      subject: "远程图片测试邮件",
      from_name: "测试发件人",
      from_addr: "sender@example.com",
      to_addrs: "me@example.com",
      cc_addrs: "",
      date_ts: 1730000000,
      snippet: "含外部图片",
      is_read: true,
      is_starred: false,
      has_attachment: false,
      size_bytes: 2048,
      eml_rel_path: "Mail/acc1/INBOX/2026-12/msg_remote_1.eml",
      content_sha256: "sha_r1",
      sync_state: "full",
      sender_auth: "pass",
    },
    text_body: "正文",
    sanitized_html: '<p>内容</p><img src="https://cdn.example.com/banner.png" alt="banner" />',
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

function commonReadingProps() {
  return {
    allLabels: [],
    folders: [INBOX_FOLDER, JUNK_FOLDER],
    resolvedTheme: "light" as const,
    fontSize: 14,
    onZoom: vi.fn(),
    onSelectMessage: vi.fn(),
    onReply: vi.fn(),
    onMailto: vi.fn(),
    onQuickSend: vi.fn(async () => {}),
    onTrustSender: vi.fn(async () => {}),
    onToggleStar: vi.fn(),
    onToggleRead: vi.fn(),
    onToggleLabel: vi.fn(async () => {}),
    onClickLabelFilter: vi.fn(),
    onMoveRole: vi.fn(),
  };
}

describe("RemoteImagePolicy (trusted_only vs always)", () => {
  afterEach(() => {
    cleanup();
    clearMocks();
    localStorage.clear();
    vi.restoreAllMocks();
  });

  it("evaluates converged policy rules identically across modes, auth states, and junk folder", () => {
    const trusted = new Set(["trusted@partner.cn"]);
    const junkIds = new Set(["fld_junk"]);

    // Default trusted_only preserves v0.4.1 semantics
    expect(
      evaluateRemoteImagePolicy({
        header: { from_addr: "stranger@example.com", sender_auth: "pass", folder_id: "fld_inbox" },
        policy: "trusted_only",
        allowForMessage: false,
        trustedSet: trusted,
        junkFolderIds: junkIds,
      }),
    ).toEqual({ allowed: false, reason: "untrusted_sender" });

    expect(
      evaluateRemoteImagePolicy({
        header: { from_addr: "trusted@partner.cn", sender_auth: "pass", folder_id: "fld_inbox" },
        policy: "trusted_only",
        allowForMessage: false,
        trustedSet: trusted,
        junkFolderIds: junkIds,
      }),
    ).toEqual({ allowed: true, reason: null });

    expect(
      evaluateRemoteImagePolicy({
        header: { from_addr: "trusted@partner.cn", sender_auth: "unverifiable", folder_id: "fld_inbox" },
        policy: "trusted_only",
        allowForMessage: false,
        trustedSet: trusted,
        junkFolderIds: junkIds,
      }),
    ).toEqual({ allowed: false, reason: "trusted_auth_unverifiable" });

    // Always mode: pass & unverifiable auto-load; fail & junk stay blocked unless allowForMessage
    expect(
      evaluateRemoteImagePolicy({
        header: { from_addr: "stranger@example.com", sender_auth: "pass", folder_id: "fld_inbox" },
        policy: "always",
        allowForMessage: false,
        trustedSet: trusted,
        junkFolderIds: junkIds,
      }),
    ).toEqual({ allowed: true, reason: null });

    expect(
      evaluateRemoteImagePolicy({
        header: { from_addr: "stranger@example.com", sender_auth: "unverifiable", folder_id: "fld_inbox" },
        policy: "always",
        allowForMessage: false,
        trustedSet: trusted,
        junkFolderIds: junkIds,
      }),
    ).toEqual({ allowed: true, reason: null });

    expect(
      evaluateRemoteImagePolicy({
        header: { from_addr: "stranger@example.com", sender_auth: "fail", folder_id: "fld_inbox" },
        policy: "always",
        allowForMessage: false,
        trustedSet: trusted,
        junkFolderIds: junkIds,
      }),
    ).toEqual({ allowed: false, reason: "sender_auth_fail" });

    expect(
      evaluateRemoteImagePolicy({
        header: { from_addr: "trusted@partner.cn", sender_auth: "pass", folder_id: "fld_junk" },
        policy: "always",
        allowForMessage: false,
        trustedSet: trusted,
        junkFolderIds: junkIds,
      }),
    ).toEqual({ allowed: false, reason: "junk_folder" });

    // Manual "Show Once" overrides even fail & junk
    expect(
      evaluateRemoteImagePolicy({
        header: { from_addr: "stranger@example.com", sender_auth: "fail", folder_id: "fld_junk" },
        policy: "always",
        allowForMessage: true,
        trustedSet: trusted,
        junkFolderIds: junkIds,
      }),
    ).toEqual({ allowed: true, reason: null });
  });

  it("auto-loads pass and unverifiable senders under always mode via local proxy, while keeping fail and junk blocked with Show Once", async () => {
    const fetchedBatches: string[][] = [];
    mockIPC((cmd, args) => {
      if (cmd === "get_draft") return null;
      if (cmd === "fetch_remote_images") {
        const urls = (args as { urls: string[] }).urls;
        fetchedBatches.push(urls);
        return Object.fromEntries(urls.map((u) => [u, "data:image/png;base64,AA=="]));
      }
      return null;
    });

    // 1. Unverifiable untrusted sender auto-loads under "always"
    const unverifiableMsg = makeMessage({
      header: {
        ...makeMessage().header,
        id: "msg_unverif",
        from_addr: "newsletter@unverif.example",
        sender_auth: "unverifiable",
      },
      sanitized_html: '<img src="https://cdn.example.com/unverif.png" />',
    });

    const { rerender } = render(
      <ReadingPane
        detail={unverifiableMsg}
        trustedSenders={[]}
        remoteImagePolicy="always"
        {...commonReadingProps()}
      />,
    );

    await waitFor(() =>
      expect(fetchedBatches).toContainEqual(["https://cdn.example.com/unverif.png"]),
    );
    expect(screen.queryByRole("button", { name: "本次显示" })).toBeNull();

    // 2. Explicit auth fail stays blocked under "always" and offers Show Once
    fetchedBatches.length = 0;
    const authFailMsg = makeMessage({
      header: {
        ...makeMessage().header,
        id: "msg_fail",
        from_addr: "spoof@evil.example",
        sender_auth: "fail",
      },
      sanitized_html: '<img src="https://cdn.example.com/fail.png" />',
    });

    rerender(
      <ReadingPane
        detail={authFailMsg}
        trustedSenders={[]}
        remoteImagePolicy="always"
        {...commonReadingProps()}
      />,
    );

    expect(
      await screen.findByText("发件人认证未通过，图片未自动加载（已拦截 1 张远程图片）"),
    ).toBeTruthy();
    expect(fetchedBatches.length).toBe(0);
    fireEvent.click(screen.getByRole("button", { name: "本次显示" }));
    await waitFor(() => expect(fetchedBatches).toContainEqual(["https://cdn.example.com/fail.png"]));

    // 3. Junk folder stays blocked under "always" and offers Show Once
    fetchedBatches.length = 0;
    const junkMsg = makeMessage({
      header: {
        ...makeMessage().header,
        id: "msg_junk",
        folder_id: "fld_junk",
        from_addr: "promo@shop.example",
        sender_auth: "pass",
      },
      sanitized_html: '<img src="https://cdn.example.com/junk.png" />',
    });

    rerender(
      <ReadingPane
        detail={junkMsg}
        trustedSenders={["promo@shop.example"]}
        remoteImagePolicy="always"
        {...commonReadingProps()}
      />,
    );

    expect(
      await screen.findByText("垃圾邮件中的远程图片未自动加载（已拦截 1 张远程图片）"),
    ).toBeTruthy();
    expect(fetchedBatches.length).toBe(0);
    fireEvent.click(screen.getByRole("button", { name: "本次显示" }));
    await waitFor(() => expect(fetchedBatches).toContainEqual(["https://cdn.example.com/junk.png"]));
  });

  it("enables Always Show immediately from banner button, persists policy, and preserves allowlist when switched back to trusted_only", async () => {
    const fetchedBatches: string[][] = [];
    mockIPC((cmd, args) => {
      if (cmd === "get_draft") return null;
      if (cmd === "fetch_remote_images") {
        const urls = (args as { urls: string[] }).urls;
        fetchedBatches.push(urls);
        return Object.fromEntries(urls.map((u) => [u, "data:image/png;base64,AA=="]));
      }
      return null;
    });

    const untrustedMsg = makeMessage({
      header: { ...makeMessage().header, id: "msg_banner_1", from_addr: "news@other.example" },
      sanitized_html: '<img src="https://cdn.example.com/a.png" />',
    });
    const trustedMsg = makeMessage({
      header: { ...makeMessage().header, id: "msg_banner_2", from_addr: "vip@partner.cn", sender_auth: "pass" },
      sanitized_html: '<img src="https://cdn.example.com/vip.png" />',
    });

    function Harness() {
      const settings = useSettings();
      const [active, setActive] = useState<RenderedMessage>(untrustedMsg);
      return (
        <div>
          <button type="button" onClick={() => settings.setRemoteImagePolicy("trusted_only")}>
            切回默认
          </button>
          <button type="button" onClick={() => setActive(trustedMsg)}>
            切到白名单邮件
          </button>
          <ReadingPane
            detail={active}
            trustedSenders={["vip@partner.cn"]}
            remoteImagePolicy={settings.remoteImagePolicy}
            onSetRemoteImagePolicy={settings.setRemoteImagePolicy}
            {...commonReadingProps()}
          />
        </div>
      );
    }

    render(
      <I18nProvider locale="zh-CN">
        <Harness />
      </I18nProvider>,
    );

    expect(await screen.findByText("已拦截 1 张远程图片以保护隐私")).toBeTruthy();
    expect(fetchedBatches.length).toBe(0);

    // Clicking "总是显示" immediately loads images & persists to localStorage
    fireEvent.click(screen.getByRole("button", { name: "总是显示" }));
    await waitFor(() => expect(fetchedBatches).toContainEqual(["https://cdn.example.com/a.png"]));
    await waitFor(() => expect(localStorage.getItem("rf.remoteImagePolicy")).toBe("always"));

    // Switching back to trusted_only still auto-loads allowlisted sender
    fetchedBatches.length = 0;
    fireEvent.click(screen.getByRole("button", { name: "切回默认" }));
    await waitFor(() => expect(localStorage.getItem("rf.remoteImagePolicy")).toBe("trusted_only"));
    fireEvent.click(screen.getByRole("button", { name: "切到白名单邮件" }));
    await waitFor(() => expect(fetchedBatches).toContainEqual(["https://cdn.example.com/vip.png"]));
  });

  it("applies always-show and auth-fail exceptions consistently in stacked conversation view", async () => {
    const fetchedBatches: string[][] = [];
    mockIPC((cmd, args) => {
      if (cmd === "get_draft") return null;
      if (cmd === "fetch_remote_images") {
        const urls = (args as { urls: string[] }).urls;
        fetchedBatches.push(urls);
        return Object.fromEntries(urls.map((u) => [u, "data:image/png;base64,AA=="]));
      }
      return null;
    });

    const base = makeMessage();
    const convDetail: RenderedMessage = {
      ...base,
      thread: [
        {
          header: {
            ...base.header,
            id: "m_conv_ok",
            from_name: "普通发件人",
            from_addr: "ok@example.com",
            sender_auth: "unverifiable",
          },
          text_body: "ok",
          sanitized_html: '<img src="https://cdn.example.com/ok.png" />',
          attachments: [],
          body_loaded: true,
          reply_to: null,
          warnings: [],
        },
        {
          header: {
            ...base.header,
            id: "m_conv_fail",
            from_name: "伪造发件人",
            from_addr: "spoof@example.com",
            sender_auth: "fail",
          },
          text_body: "fail",
          sanitized_html: '<img src="https://cdn.example.com/fail_conv.png" />',
          attachments: [],
          body_loaded: true,
          reply_to: null,
          warnings: [],
        },
      ],
    };

    render(
      <ReadingPane
        detail={convDetail}
        trustedSenders={[]}
        remoteImagePolicy="always"
        conversationMode
        {...commonReadingProps()}
      />,
    );

    // Unverifiable item loads automatically; auth-fail item stays blocked and surfaces danger banner
    await waitFor(() => expect(fetchedBatches).toContainEqual(["https://cdn.example.com/ok.png"]));
    expect(fetchedBatches.flat()).not.toContain("https://cdn.example.com/fail_conv.png");
    expect(
      await screen.findByText("发件人认证未通过，图片未自动加载（已拦截 1 张远程图片）"),
    ).toBeTruthy();
  });

  it("persists remoteImagePolicy across remount (restart) and renders privacy radio group with impact note in SettingsTab", async () => {
    function SettingsProbe() {
      const s = useSettings();
      return (
        <SettingsTab
          section="privacy"
          status={null}
          accounts={[]}
          folders={[INBOX_FOLDER, JUNK_FOLDER]}
          signatures={[]}
          labels={[]}
          trustedSenders={["billing@partner.cn"]}
          remoteImagePolicy={s.remoteImagePolicy}
          strokeW={1.65}
          themePref="light"
          accent="copper"
          density="comfortable"
          layout="right"
          shortcutScheme="default"
          fontSize={14}
          collapseQuotesDefault
          markReadDelayMs={2000}
          confirmShortcutSend={false}
          composeAutoSaveSecs={30}
          undoSendSecs={5}
          closeToTray
          desktopNotifications
          autoCheckUpdates
          defaultSendAccountId={null}
          onChangeSection={vi.fn()}
          onSetRemoteImagePolicy={s.setRemoteImagePolicy}
          onSetThemePref={vi.fn()}
          onSetAccent={vi.fn()}
          onSetDensity={vi.fn()}
          onSetLayout={vi.fn()}
          onSetShortcutScheme={vi.fn()}
          onSetFontSize={vi.fn()}
          onSetCollapseQuotesDefault={vi.fn()}
          onSetMarkReadDelayMs={vi.fn()}
          onSetConfirmShortcutSend={vi.fn()}
          onSetComposeAutoSaveSecs={vi.fn()}
          onSetUndoSendSecs={vi.fn()}
          onSetCloseToTray={vi.fn()}
          onSetDesktopNotifications={vi.fn()}
          onSetAutoCheckUpdates={vi.fn()}
          onSetDefaultSendAccountId={vi.fn()}
          onResetPreferences={s.resetPreferences}
          onRefreshSignatures={vi.fn(async () => {})}
          onTrustSender={vi.fn(async () => {})}
          onUntrustSender={vi.fn(async () => {})}
          onRebuildIndex={vi.fn(async () => {})}
          onJumpToWorkspaceTab={vi.fn()}
        />
      );
    }

    const first = render(
      <I18nProvider locale="zh-CN">
        <SettingsProbe />
      </I18nProvider>,
    );

    expect(screen.getByText("发件人可能知道你何时打开了邮件，以及你的网络地址。")).toBeTruthy();
    const trustedRadio = screen.getByRole("radio", { name: /仅信任的发件人/ }) as HTMLInputElement;
    const alwaysRadio = screen.getByRole("radio", { name: /总是显示/ }) as HTMLInputElement;
    expect(trustedRadio.checked).toBe(true);
    expect(alwaysRadio.checked).toBe(false);

    fireEvent.click(alwaysRadio);
    await waitFor(() => expect(localStorage.getItem("rf.remoteImagePolicy")).toBe("always"));
    expect(screen.getByText("billing@partner.cn")).toBeTruthy();

    // Simulate app restart by unmounting and remounting fresh hook state
    first.unmount();
    render(
      <I18nProvider locale="zh-CN">
        <SettingsProbe />
      </I18nProvider>,
    );

    const alwaysAfterRestart = screen.getByRole("radio", { name: /总是显示/ }) as HTMLInputElement;
    expect(alwaysAfterRestart.checked).toBe(true);
    expect(screen.getByText("billing@partner.cn")).toBeTruthy();
  });
});
