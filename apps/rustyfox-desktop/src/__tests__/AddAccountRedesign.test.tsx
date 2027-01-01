import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { afterEach, describe, expect, it, vi } from "vitest";
import { AccountsAndArchiveTab } from "../components/AccountsAndArchiveTab";
import { ProviderLogo, getProviderLogoKind } from "../components/ProviderLogo";
import { Sidebar } from "../components/Sidebar";
import { classifyAccountError } from "../data/providerMeta";
import { I18nProvider } from "../i18n";
import type { Account, Folder, ProviderPreset } from "../types";

const PRESET_163: ProviderPreset = {
  label: "NetEase 163",
  domains: ["163.com"],
  imap_host: "imap.163.com",
  imap_port: 993,
  imap_tls: "implicit_tls",
  smtp_host: "smtp.163.com",
  smtp_port: 465,
  smtp_tls: "implicit_tls",
  send_imap_id: true,
  auto_append_sent: true,
  requires_oauth: false,
  auth_hint: "163 授权码提示",
};

const PRESET_QQ: ProviderPreset = {
  label: "QQ 邮箱",
  domains: ["qq.com", "vip.qq.com"],
  imap_host: "imap.qq.com",
  imap_port: 993,
  imap_tls: "implicit_tls",
  smtp_host: "smtp.qq.com",
  smtp_port: 465,
  smtp_tls: "implicit_tls",
  send_imap_id: false,
  auto_append_sent: true,
  requires_oauth: false,
  auth_hint: "QQ 授权码提示",
};

const PRESET_GMAIL: ProviderPreset = {
  label: "Gmail",
  domains: ["gmail.com", "googlemail.com"],
  imap_host: "imap.gmail.com",
  imap_port: 993,
  imap_tls: "implicit_tls",
  smtp_host: "smtp.gmail.com",
  smtp_port: 465,
  smtp_tls: "implicit_tls",
  send_imap_id: false,
  auto_append_sent: false,
  requires_oauth: false,
  auth_hint: "Gmail App Password",
};

const PRESET_139: ProviderPreset = {
  label: "China Mobile 139",
  domains: ["139.com"],
  imap_host: "imap.139.com",
  imap_port: 993,
  imap_tls: "implicit_tls",
  smtp_host: "smtp.139.com",
  smtp_port: 465,
  smtp_tls: "implicit_tls",
  send_imap_id: false,
  auto_append_sent: true,
  requires_oauth: false,
  auth_hint: "139 授权码提示",
};

const PRESET_OUTLOOK: ProviderPreset = {
  label: "Outlook / Hotmail",
  domains: ["outlook.com", "hotmail.com", "live.com", "live.cn"],
  imap_host: "outlook.office365.com",
  imap_port: 993,
  imap_tls: "implicit_tls",
  smtp_host: "smtp-mail.outlook.com",
  smtp_port: 587,
  smtp_tls: "start_tls",
  send_imap_id: false,
  auto_append_sent: true,
  requires_oauth: true,
  auth_hint: "OAuth2 unsupported",
};

const ALL_MOCK_PRESETS = [PRESET_QQ, PRESET_163, PRESET_GMAIL, PRESET_139, PRESET_OUTLOOK];

function lookupMockPreset(email: string): ProviderPreset | null {
  const domain = email.trim().split("@")[1]?.toLowerCase() ?? "";
  return ALL_MOCK_PRESETS.find((p) => p.domains.includes(domain)) ?? null;
}

const SAMPLE_ACCOUNTS: Account[] = [
  {
    id: "acc_qq",
    kind: "imap",
    email: "alice@qq.com",
    display_name: "Alice",
    imap_host: "imap.qq.com",
    imap_port: 993,
    imap_tls: "implicit_tls",
    smtp_host: "smtp.qq.com",
    smtp_port: 465,
    smtp_tls: "implicit_tls",
    username: "alice@qq.com",
    send_imap_id: false,
    auto_append_sent: true,
  },
];

const SAMPLE_FOLDERS: Folder[] = [
  {
    id: "fld_inbox",
    account_id: "acc_qq",
    imap_name: "INBOX",
    display_name: "收件箱",
    role: "inbox",
    uid_validity: 1,
    last_uid: 10,
    unread_count: 1,
  },
];

describe("Add Account Redesign & ProviderLogo", () => {
  afterEach(() => {
    cleanup();
    clearMocks();
    vi.restoreAllMocks();
  });

  it("quick-pick remembers pending domain on empty input, completes on Enter, and replaces existing domain", async () => {
    mockIPC((cmd, args) => {
      if (cmd === "lookup_preset") {
        return lookupMockPreset(String((args as { email: string }).email));
      }
      return null;
    });

    render(
      <I18nProvider locale="zh-CN">
        <AccountsAndArchiveTab
          section="accounts"
          accounts={[]}
          folders={[]}
          signatures={{}}
          onChangeSection={vi.fn()}
          onDataChanged={vi.fn()}
          onSignatureSaved={vi.fn()}
        />
      </I18nProvider>,
    );

    const emailInput = screen.getByLabelText("邮箱地址") as HTMLInputElement;
    const btn163 = screen.getByRole("button", { name: "网易 163" });

    // Empty input -> remembers pending domain and shows suffix hint
    fireEvent.click(btn163);
    expect(btn163.getAttribute("aria-pressed")).toBe("true");
    expect(screen.getByRole("button", { name: "@163.com" })).toBeTruthy();

    // Type local prefix and press Enter -> completes alice@163.com and matches preset
    fireEvent.change(emailInput, { target: { value: "alice" } });
    fireEvent.keyDown(emailInput, { key: "Enter" });

    await waitFor(() => expect(emailInput.value).toBe("alice@163.com"));
    expect(await screen.findByTestId("provider-identity-row")).toBeTruthy();

    // Click Change -> quick-picks reopen, click Gmail -> replaces domain cleanly
    fireEvent.click(screen.getByRole("button", { name: "更换" }));
    fireEvent.click(screen.getByRole("button", { name: "Gmail" }));

    await waitFor(() => expect(emailInput.value).toBe("alice@gmail.com"));
    expect(await screen.findByLabelText("Google 应用专用密码")).toBeTruthy();
  });

  it("switches password label and guidance above password input and opens verified official help URL only when verified", async () => {
    const openedUrls: string[] = [];
    mockIPC((cmd, args) => {
      if (cmd === "lookup_preset") {
        return lookupMockPreset(String((args as { email: string }).email));
      }
      if (cmd === "open_external_url") {
        openedUrls.push(String((args as { url: string }).url));
        return null;
      }
      return null;
    });

    render(
      <I18nProvider locale="zh-CN">
        <AccountsAndArchiveTab
          section="accounts"
          accounts={[]}
          folders={[]}
          signatures={{}}
          onChangeSection={vi.fn()}
          onDataChanged={vi.fn()}
          onSignatureSaved={vi.fn()}
        />
      </I18nProvider>,
    );

    const emailInput = screen.getByLabelText("邮箱地址");
    fireEvent.change(emailInput, { target: { value: "alice@163.com" } });

    const pwInput = await screen.findByLabelText("163 客户端授权码");
    const guidance = screen.getByTestId("provider-auth-guidance");
    expect(guidance.textContent).toContain("不是网页登录密码");

    // Verify guidance appears ABOVE password input in document order
    expect(
      guidance.compareDocumentPosition(pwInput) & Node.DOCUMENT_POSITION_FOLLOWING,
    ).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "打开官方设置 / 帮助页" }));
    await waitFor(() =>
      expect(openedUrls).toEqual([
        "https://help.mail.163.com/faqDetail.do?code=d7a5dc8471cd0c0e8b4b8f4f8e49998b374173cfe9171305fa1ce630d7f67ac2a5feb28b66796d3b",
      ]),
    );

    // Switch to 139 (unverified help URL -> no help button rendered)
    fireEvent.change(emailInput, { target: { value: "bob@139.com" } });
    expect(await screen.findByLabelText("139 邮箱授权码")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "打开官方设置 / 帮助页" })).toBeNull();
  });

  it("blocks OAuth preset immediately with no password input and disabled submit button", async () => {
    mockIPC((cmd, args) => {
      if (cmd === "lookup_preset") {
        return lookupMockPreset(String((args as { email: string }).email));
      }
      return null;
    });

    render(
      <I18nProvider locale="zh-CN">
        <AccountsAndArchiveTab
          section="accounts"
          accounts={[]}
          folders={[]}
          signatures={{}}
          onChangeSection={vi.fn()}
          onDataChanged={vi.fn()}
          onSignatureSaved={vi.fn()}
        />
      </I18nProvider>,
    );

    fireEvent.change(screen.getByLabelText("邮箱地址"), {
      target: { value: "dana@outlook.com" },
    });

    expect(await screen.findByText("当前版本不支持添加此邮箱")).toBeTruthy();
    expect(screen.queryByLabelText(/密码|授权码/)).toBeNull();
    const submitBtn = screen.getByRole("button", { name: "自动配置并添加" }) as HTMLButtonElement;
    expect(submitBtn.disabled).toBe(true);
  });

  it("does not trigger network discovery while typing an unknown domain and shows neutral icon", async () => {
    const discoverCalls: string[] = [];
    mockIPC((cmd, args) => {
      if (cmd === "lookup_preset") return null;
      if (cmd === "discover_mail_config") {
        discoverCalls.push(String((args as { email: string }).email));
        return null;
      }
      return null;
    });

    render(
      <I18nProvider locale="zh-CN">
        <AccountsAndArchiveTab
          section="accounts"
          accounts={[]}
          folders={[]}
          signatures={{}}
          onChangeSection={vi.fn()}
          onDataChanged={vi.fn()}
          onSignatureSaved={vi.fn()}
        />
      </I18nProvider>,
    );

    fireEvent.change(screen.getByLabelText("邮箱地址"), {
      target: { value: "erin@acme-corp.example" },
    });

    const idRow = await screen.findByTestId("provider-identity-row");
    expect(idRow.querySelector('[data-provider-logo="custom"]')).toBeTruthy();
    expect(screen.getByTestId("custom-domain-guidance").textContent).toContain("acme-corp.example");
    expect(discoverCalls.length).toBe(0);
  });

  it("retains inputs on login failure, places auth error below password with raw details toggle, and falls back conservatively", async () => {
    mockIPC((cmd, args) => {
      if (cmd === "lookup_preset") {
        return lookupMockPreset(String((args as { email: string }).email));
      }
      if (cmd === "test_imap_connection") {
        throw new Error("IMAP LOGIN failed: NO [AUTHENTICATIONFAILED] Invalid credentials");
      }
      return null;
    });

    render(
      <I18nProvider locale="zh-CN">
        <AccountsAndArchiveTab
          section="accounts"
          accounts={[]}
          folders={[]}
          signatures={{}}
          onChangeSection={vi.fn()}
          onDataChanged={vi.fn()}
          onSignatureSaved={vi.fn()}
        />
      </I18nProvider>,
    );

    const emailInput = screen.getByLabelText("邮箱地址") as HTMLInputElement;
    fireEvent.change(emailInput, { target: { value: "alice@163.com" } });

    const pwInput = (await screen.findByLabelText("163 客户端授权码")) as HTMLInputElement;
    fireEvent.change(pwInput, { target: { value: "wrong-code-123" } });
    fireEvent.click(screen.getByRole("button", { name: "自动配置并添加" }));

    const alertBox = await screen.findByRole("alert");
    expect(alertBox.textContent).toContain("登录验证失败");
    // Inputs must not be cleared
    expect(emailInput.value).toBe("alice@163.com");
    expect(pwInput.value).toBe("wrong-code-123");

    // Auth error sits after password input and before More Options button
    const moreBtn = screen.getByRole("button", { name: /更多选项/ });
    expect(pwInput.compareDocumentPosition(alertBox) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(alertBox.compareDocumentPosition(moreBtn) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();

    // Expandable raw error details
    fireEvent.click(screen.getByRole("button", { name: "查看原始错误信息" }));
    expect(alertBox.textContent).toContain("AUTHENTICATIONFAILED");

    // Conservative classifier falls back to "general" on unknown error messages
    expect(
      classifyAccountError("unexpected sqlite busy state", { stage: "verifying", isPreset: true })
        .category,
    ).toBe("general");
  });

  it("keeps More Options defaults unchanged and highlights newly added account on return to list", async () => {
    const addedPayloads: Array<Record<string, unknown>> = [];
    mockIPC((cmd, args) => {
      if (cmd === "lookup_preset") {
        return lookupMockPreset(String((args as { email: string }).email));
      }
      if (cmd === "test_imap_connection") {
        return {
          ok: true,
          idle_supported: true,
          id_handshake_sent: true,
          folder_count: 5,
          capabilities: ["IMAP4rev1", "IDLE"],
          sample_folders: ["INBOX"],
          smtp_tested: true,
          smtp_ok: true,
          smtp_error: null,
          resolved_smtp_port: 465,
          resolved_smtp_tls: "implicit_tls",
        };
      }
      if (cmd === "add_imap_account") {
        const inp = (args as { input: Record<string, unknown> }).input;
        addedPayloads.push(inp);
        return {
          ...SAMPLE_ACCOUNTS[0],
          id: "acc_new_163",
          email: String(inp.email),
          display_name: String(inp.display_name),
          imap_host: "imap.163.com",
        };
      }
      return null;
    });

    const onDataChanged = vi.fn();
    const { rerender } = render(
      <I18nProvider locale="zh-CN">
        <AccountsAndArchiveTab
          section="accounts"
          accounts={SAMPLE_ACCOUNTS}
          folders={SAMPLE_FOLDERS}
          signatures={{}}
          onChangeSection={vi.fn()}
          onDataChanged={onDataChanged}
          onSignatureSaved={vi.fn()}
        />
      </I18nProvider>,
    );

    // Clicking Add replaces the account list with the focused form + back button
    fireEvent.click(screen.getByRole("button", { name: "添加邮箱账户" }));
    expect(screen.queryByText("已配置账户（共 1 个）")).toBeNull();
    expect(screen.getByRole("button", { name: "返回账户列表" })).toBeTruthy();

    fireEvent.change(screen.getByLabelText("邮箱地址"), { target: { value: "bob@163.com" } });
    const pwInput = await screen.findByLabelText("163 客户端授权码");
    // Collapsed More options summarizes default sync scope
    expect(screen.getByRole("button", { name: /更多选项/ }).textContent).toContain("全部历史邮件");

    fireEvent.change(pwInput, { target: { value: "auth-secret-16" } });
    fireEvent.click(screen.getByRole("button", { name: "自动配置并添加" }));

    await waitFor(() => expect(addedPayloads.length).toBe(1));
    expect(addedPayloads[0]).toMatchObject({
      email: "bob@163.com",
      display_name: "bob",
      sync_policy: {
        auto_sync_enabled: true,
        time_window: "all",
        download_scope: "full",
        max_auto_download_mb: 0,
      },
    });

    // Parent updates accounts list -> newly added account is highlighted
    const newAcct: Account = {
      ...SAMPLE_ACCOUNTS[0],
      id: "acc_new_163",
      email: "bob@163.com",
      display_name: "bob",
      imap_host: "imap.163.com",
    };
    rerender(
      <I18nProvider locale="zh-CN">
        <AccountsAndArchiveTab
          section="accounts"
          accounts={[...SAMPLE_ACCOUNTS, newAcct]}
          folders={SAMPLE_FOLDERS}
          signatures={{}}
          onChangeSection={vi.fn()}
          onDataChanged={onDataChanged}
          onSignatureSaved={vi.fn()}
        />
      </I18nProvider>,
    );
    expect(screen.getByText("刚刚添加")).toBeTruthy();
  });

  it("moves plaintext signature editing into Edit view and preserves reading and saving", async () => {
    const savedSigs: Array<{ accountId: string; signatureText: string }> = [];
    mockIPC((cmd, args) => {
      if (cmd === "get_account_sync_policy") {
        return {
          account_id: "acc_qq",
          auto_sync_enabled: true,
          time_window: "all",
          since_date: null,
          download_scope: "full",
          max_auto_download_mb: 0,
          download_inline_images_kb: 512,
          sync_junk_and_trash: true,
          excluded_folders: [],
          max_messages_per_folder: 500,
          hydrate_on_open: "auto_body",
          retention_policy: "keep_local",
          sync_interval_mins: 30,
        };
      }
      if (cmd === "get_folder_role_overrides") return [];
      if (cmd === "set_account_signature") {
        savedSigs.push(args as { accountId: string; signatureText: string });
        return null;
      }
      return null;
    });

    const onSignatureSaved = vi.fn();
    render(
      <I18nProvider locale="zh-CN">
        <AccountsAndArchiveTab
          section="accounts"
          accounts={SAMPLE_ACCOUNTS}
          folders={SAMPLE_FOLDERS}
          signatures={{ acc_qq: "Best regards,\nAlice" }}
          onChangeSection={vi.fn()}
          onDataChanged={vi.fn()}
          onSignatureSaved={onSignatureSaved}
        />
      </I18nProvider>,
    );

    // Account list row should NOT show permanent signature textarea or server host line
    expect(screen.queryByLabelText("发件签名")).toBeNull();
    expect(screen.queryByText(/IMAP imap\.qq\.com/)).toBeNull();

    // Open Edit view -> signature textarea loads existing text and saves cleanly
    fireEvent.click(screen.getByRole("button", { name: "编辑" }));
    const sigArea = (await screen.findByLabelText("发件签名")) as HTMLTextAreaElement;
    expect(sigArea.value).toBe("Best regards,\nAlice");

    fireEvent.change(sigArea, { target: { value: "Updated signature" } });
    fireEvent.click(screen.getByRole("button", { name: "保存签名" }));

    await waitFor(() =>
      expect(savedSigs).toEqual([{ accountId: "acc_qq", signatureText: "Updated signature" }]),
    );
    expect(onSignatureSaved).toHaveBeenCalledTimes(1);
  });

  it("maps all 17 built-in presets, neutral fallbacks, decorative a11y, and Sidebar integration", () => {
    const expected: Array<[string, string]> = [
      ["imap.qq.com", "qq"],
      ["imap.163.com", "monogram_163"],
      ["imap.126.com", "monogram_126"],
      ["imap.vip.163.com", "monogram_vip163"],
      ["imap.yeah.net", "monogram_yeah"],
      ["imap.139.com", "monogram_139"],
      ["imap.189.cn", "monogram_189"],
      ["imap.aliyun.com", "aliyun"],
      ["imap.sina.com", "monogram_sina"],
      ["imap.gmail.com", "gmail"],
      ["imap.mail.me.com", "icloud"],
      ["imap.mail.yahoo.com", "yahoo"],
      ["imap.fastmail.com", "fastmail"],
      ["imap.zoho.com", "zoho"],
      ["imap.zoho.com.cn", "zoho"],
      ["imap.sohu.com", "monogram_sohu"],
      ["outlook.office365.com", "outlook"],
    ];

    for (const [host, logoKind] of expected) {
      expect(getProviderLogoKind(host)).toBe(logoKind);
    }
    expect(getProviderLogoKind("IMAP.QQ.COM")).toBe("qq");
    expect(getProviderLogoKind("imap.unknown-mx.example")).toBe("custom");
    expect(getProviderLogoKind(null)).toBe("custom");
    expect(getProviderLogoKind("", "local_archive")).toBe("local_archive");

    const { container } = render(<ProviderLogo imapHost="imap.gmail.com" size={18} decorative />);
    const el = container.querySelector('[data-provider-logo="gmail"]');
    expect(el?.getAttribute("aria-hidden")).toBe("true");
    cleanup();

    const sidebarProps = {
      railCollapsed: false,
      specialView: null,
      activeFolderId: "fld_inbox",
      accounts: SAMPLE_ACCOUNTS,
      foldersByAccount: { acc_qq: SAMPLE_FOLDERS },
      labels: [],
      shortcutScheme: "default" as const,
      strokeW: 1.65,
      draggingPayload: null,
      onToggleCollapse: vi.fn(),
      onSelectSpecialView: vi.fn(),
      onSelectFolder: vi.fn(),
      onJumpToLabel: vi.fn(),
      onOpenSingletonTab: vi.fn(),
      onOpenSettings: vi.fn(),
      onOpenFolderContextMenu: vi.fn(),
      onRequestCreateFolder: vi.fn(),
      onDropMessagesToFolder: vi.fn(),
    };
    const { container: sidebarContainer, rerender: rerenderSidebar } = render(
      <I18nProvider locale="zh-CN">
        <Sidebar {...sidebarProps} />
      </I18nProvider>,
    );
    expect(sidebarContainer.querySelector('.rf-rail-acct-toggle [data-provider-logo="qq"]')).toBeTruthy();

    // Collapsed rail keeps clean icon-only layout without rendering expanded account header
    rerenderSidebar(
      <I18nProvider locale="zh-CN">
        <Sidebar {...sidebarProps} railCollapsed={true} />
      </I18nProvider>,
    );
    expect(sidebarContainer.querySelector(".rf-rail-acct-toggle")).toBeNull();
  });
});
