import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

if (typeof globalThis.ResizeObserver === "undefined") {
  globalThis.ResizeObserver = class ResizeObserver {
    observe() {}
    unobserve() {}
    disconnect() {}
  };
}
if (typeof Element !== "undefined" && !Element.prototype.scrollIntoView) {
  Element.prototype.scrollIntoView = () => {};
}
import { CommandPalette } from "../components/CommandPalette";
import { SettingsTab } from "../components/SettingsTab";
import { Sidebar } from "../components/Sidebar";
import {
  I18nProvider,
  localizeFolderName,
  localizePreset,
  resolveLanguage,
  translate,
  type I18nKey,
} from "../i18n";
import { enUS } from "../i18n/en-US";
import { zhCN } from "../i18n/zh-CN";
import type { Account, Folder, ProviderPreset, ShellStatus } from "../types";
import { buildReplySubject } from "../utils/mail";

function extractPlaceholders(template: string): string[] {
  const matches = template.match(/\{[a-zA-Z0-9_]+\}/g) ?? [];
  return [...matches].sort();
}

const ALL_PRESET_HOSTS: string[] = [
  "imap.qq.com",
  "imap.163.com",
  "imap.126.com",
  "imap.vip.163.com",
  "imap.yeah.net",
  "imap.139.com",
  "imap.189.cn",
  "imap.aliyun.com",
  "imap.sina.com",
  "imap.gmail.com",
  "imap.mail.me.com",
  "outlook.office365.com",
  "imap.mail.yahoo.com",
  "imap.fastmail.com",
  "imap.zoho.com",
  "imap.zoho.com.cn",
  "imap.sohu.com",
];

const DEMO_STATUS: ShellStatus = {
  app_name: "RustyFox",
  app_version: "0.0.3",
  arch: "aarch64",
  demo_mode: false,
  data_dir: "C:\\demo",
  mica_applied: true,
  mica_status: "ok",
  decorum_status: "ok",
  mcp_endpoint: "127.0.0.1:47291",
  mcp_running: true,
  mcp_mode: "RO",
  policy_path: "C:\\demo\\mcp_policy.toml",
};

const DEMO_ACCOUNT: Account = {
  id: "acc_1",
  email: "alice@example.com",
  display_name: "Alice",
  kind: "imap",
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

const DEMO_FOLDERS: Folder[] = [
  { id: "f_inbox", account_id: "acc_1", imap_name: "INBOX", display_name: "收件箱", role: "inbox", uid_validity: 1, last_uid: 10, unread_count: 2 },
  { id: "f_sent", account_id: "acc_1", imap_name: "Sent", display_name: "Sent", role: "sent", uid_validity: 1, last_uid: 3, unread_count: 0 },
  { id: "f_drafts", account_id: "acc_1", imap_name: "Drafts", display_name: "草稿箱", role: "drafts", uid_validity: 1, last_uid: 1, unread_count: 0 },
  { id: "f_archive", account_id: "acc_1", imap_name: "Archive", display_name: "归档", role: "archive", uid_validity: 1, last_uid: 4, unread_count: 0 },
  { id: "f_trash", account_id: "acc_1", imap_name: "Trash", display_name: "已删除", role: "trash", uid_validity: 1, last_uid: 0, unread_count: 0 },
  { id: "f_junk", account_id: "acc_1", imap_name: "Junk", display_name: "垃圾邮件", role: "junk", uid_validity: 1, last_uid: 0, unread_count: 0 },
  { id: "f_custom", account_id: "acc_1", imap_name: "Projects/Q3", display_name: "Projects/Q3", role: "custom", uid_validity: 1, last_uid: 2, unread_count: 1 },
];

describe("bilingual i18n dictionary & components", () => {
  afterEach(() => {
    cleanup();
  });

  it("maintains 1:1 key and placeholder parity between zhCN and enUS", () => {
    const zhKeys = Object.keys(zhCN).sort();
    const enKeys = Object.keys(enUS).sort();
    expect(enKeys).toEqual(zhKeys);

    for (const key of zhKeys as I18nKey[]) {
      expect(zhCN[key].length).toBeGreaterThan(0);
      expect(enUS[key].length).toBeGreaterThan(0);
      expect(extractPlaceholders(enUS[key])).toEqual(extractPlaceholders(zhCN[key]));
    }
  });

  it("resolves system and explicit language preferences accurately", () => {
    expect(resolveLanguage("system", "zh-CN")).toBe("zh-CN");
    expect(resolveLanguage("system", "zh-Hans-CN")).toBe("zh-CN");
    expect(resolveLanguage("system", "en-US")).toBe("en-US");
    expect(resolveLanguage("system", "fr-FR")).toBe("en-US");
    expect(resolveLanguage("zh-CN", "en-US")).toBe("zh-CN");
    expect(resolveLanguage("en-US", "zh-CN")).toBe("en-US");
  });

  it("formats reply/forward subjects cleanly across zh-CN and en-US", () => {
    expect(buildReplySubject("Q3 Budget", "reply", "zh-CN")).toBe("回复：Q3 Budget");
    expect(buildReplySubject("回复：Q3 Budget", "reply_all", "zh-CN")).toBe("回复：Q3 Budget");
    expect(buildReplySubject("Re: Q3 Budget", "forward", "zh-CN")).toBe("转发：Q3 Budget");

    expect(buildReplySubject("Q3 Budget", "reply", "en-US")).toBe("Re: Q3 Budget");
    expect(buildReplySubject("回复：Q3 Budget", "reply", "en-US")).toBe("Re: Q3 Budget");
    expect(buildReplySubject("转发：Re: Q3 Budget", "forward", "en-US")).toBe("Fwd: Q3 Budget");
  });

  it("localizes standard folder names and preserves custom folders", () => {
    expect(localizeFolderName("inbox", "收件箱", "en-US")).toBe("Inbox");
    expect(localizeFolderName("sent", "Sent Messages", "zh-CN")).toBe("已发送");
    expect(localizeFolderName("drafts", "Drafts", "zh-CN")).toBe("草稿箱");
    expect(localizeFolderName("archive", "Archive", "zh-CN")).toBe("归档");
    expect(localizeFolderName("trash", "Deleted Items", "en-US")).toBe("Trash");
    expect(localizeFolderName("junk", "Spam", "en-US")).toBe("Junk");
    expect(localizeFolderName("custom", "Invoices", "en-US")).toBe("Invoices");
    expect(localizeFolderName("custom", "发票", "en-US")).toBe("发票");
  });

  it("localizes all 12 provider presets without CJK leftovers in en-US", () => {
    for (const host of ALL_PRESET_HOSTS) {
      const dummyPreset: ProviderPreset = {
        label: host,
        domains: [],
        imap_host: host,
        imap_port: 993,
        imap_tls: "implicit_tls",
        smtp_host: host,
        smtp_port: 465,
        smtp_tls: "implicit_tls",
        send_imap_id: false,
        auto_append_sent: true,
        requires_oauth: host === "outlook.office365.com",
        auth_hint: "fallback",
      };
      const zh = localizePreset(dummyPreset, "zh-CN");
      const en = localizePreset(dummyPreset, "en-US");
      expect(zh.label.length).toBeGreaterThan(0);
      expect(zh.auth_hint.length).toBeGreaterThan(0);
      expect(en.label).not.toMatch(/[\u4e00-\u9fff]/);
      expect(en.auth_hint).not.toMatch(/[\u4e00-\u9fff]/);
      if (host === "outlook.office365.com") {
        expect(zh.auth_hint).toContain("OAuth2");
        expect(zh.auth_hint).not.toContain("应用密码");
        expect(en.auth_hint).toContain("OAuth2");
        expect(en.auth_hint.toLowerCase()).not.toContain("app password");
      }
    }
    expect(translate("en-US", "lang.zhCN")).toBe("简体中文");
  });

  it("renders Sidebar in en-US with English labels and zero CJK text", () => {
    const { container } = render(
      <I18nProvider locale="en-US">
        <Sidebar
          railCollapsed={false}
          specialView="all"
          activeFolderId={null}
          accounts={[DEMO_ACCOUNT]}
          foldersByAccount={{ acc_1: DEMO_FOLDERS }}
          labels={[]}
          shortcutScheme="default"
          strokeW={1.65}
          draggingPayload={null}
          onToggleCollapse={vi.fn()}
          onSelectSpecialView={vi.fn()}
          onSelectFolder={vi.fn()}
          onJumpToLabel={vi.fn()}
          onOpenSingletonTab={vi.fn()}
          onOpenSettings={vi.fn()}
          onOpenFolderContextMenu={vi.fn()}
          onRequestCreateFolder={vi.fn()}
          onDropMessagesToFolder={vi.fn()}
        />
      </I18nProvider>,
    );

    expect(screen.getByText("All Mail")).toBeTruthy();
    expect(screen.getByText("Inbox")).toBeTruthy();
    expect(screen.getByText("Drafts")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Settings" })).toBeTruthy();
    expect(container.textContent).not.toMatch(/[\u4e00-\u9fff]/);
  });

  it("renders SettingsTab and CommandPalette in en-US and fires language switcher", () => {
    const onSetLanguagePref = vi.fn();
    const { container } = render(
      <I18nProvider locale="en-US">
        <SettingsTab
          section="general"
          status={DEMO_STATUS}
          accounts={[DEMO_ACCOUNT]}
          signatures={[]}
          labels={[]}
          trustedSenders={[]}
          strokeW={1.65}
          languagePref="en-US"
          themePref="light"
          accent="blue"
          density="comfortable"
          layout="right"
          shortcutScheme="default"
          fontSize={14}
          collapseQuotesDefault
          markReadDelayMs={0}
          confirmShortcutSend={false}
          composeAutoSaveSecs={30}
          undoSendSecs={5}
          closeToTray
          desktopNotifications
          autoCheckUpdates
          defaultSendAccountId={null}
          onChangeSection={vi.fn()}
          onSetLanguagePref={onSetLanguagePref}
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
          onResetPreferences={vi.fn()}
          onRefreshSignatures={vi.fn(async () => {})}
          onTrustSender={vi.fn(async () => {})}
          onUntrustSender={vi.fn(async () => {})}
          onRebuildIndex={vi.fn(async () => {})}
          onJumpToWorkspaceTab={vi.fn()}
        />
      </I18nProvider>,
    );

    expect(screen.getByText("Interface Language")).toBeTruthy();
    fireEvent.click(screen.getByRole("radio", { name: "简体中文" }));
    expect(onSetLanguagePref).toHaveBeenCalledWith("zh-CN");

    const cleanedText = (container.textContent ?? "").replaceAll("简体中文", "");
    expect(cleanedText).not.toMatch(/[\u4e00-\u9fff]/);

    cleanup();

    const paletteView = render(
      <I18nProvider locale="en-US">
        <CommandPalette
          open
          onClose={vi.fn()}
          languagePref="en-US"
          themePref="light"
          density="comfortable"
          accent="blue"
          layout="right"
          shortcutScheme="default"
          onCompose={vi.fn()}
          onSync={vi.fn()}
          onCycleLanguage={vi.fn()}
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

    expect(screen.getByText("New Compose Tab")).toBeTruthy();
    const paletteCleaned = (paletteView.container.textContent ?? "").replaceAll("简体中文", "");
    expect(paletteCleaned).not.toMatch(/[\u4e00-\u9fff]/);
  });
});
