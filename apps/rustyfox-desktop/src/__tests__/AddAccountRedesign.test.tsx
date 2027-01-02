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

const OK_VERIFY_RESULT = {
  ok: true,
  idle_supported: true,
  id_handshake_sent: false,
  folder_count: 5,
  capabilities: ["IMAP4rev1", "IDLE"],
  sample_folders: ["INBOX"],
  smtp_tested: true,
  smtp_ok: true,
  smtp_error: null,
  resolved_smtp_port: 465,
  resolved_smtp_tls: "implicit_tls",
};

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

    fireEvent.click(btn163);
    expect(btn163.getAttribute("aria-pressed")).toBe("true");
    expect(screen.getByRole("button", { name: "@163.com" })).toBeTruthy();

    fireEvent.change(emailInput, { target: { value: "alice" } });
    fireEvent.keyDown(emailInput, { key: "Enter" });

    await waitFor(() => expect(emailInput.value).toBe("alice@163.com"));
    expect(await screen.findByTestId("provider-identity-row")).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "更换" }));
    fireEvent.click(screen.getByRole("button", { name: "Gmail" }));

    await waitFor(() => expect(emailInput.value).toBe("alice@gmail.com"));
    expect(await screen.findByLabelText("Google 应用专用密码")).toBeTruthy();
  });

  it("clears stale server settings and manual flag when domain changes, preserves them on local-part edit, and never sends credentials to old host while lookup fails/pends", async () => {
    const testInputs: Array<Record<string, unknown>> = [];
    const addedInputs: Array<Record<string, unknown>> = [];
    const discoverEmails: string[] = [];
    let failGmailLookup = false;

    mockIPC((cmd, args) => {
      if (cmd === "lookup_preset") {
        const em = String((args as { email: string }).email);
        if (failGmailLookup && em.endsWith("@gmail.com")) {
          throw new Error("transient lookup error");
        }
        return lookupMockPreset(em);
      }
      if (cmd === "discover_mail_config") {
        const em = String((args as { email: string }).email);
        discoverEmails.push(em);
        return {
          email: em,
          domain: "gmail.com",
          source: "preset",
          provider_label: "Gmail",
          imap_host: "imap.gmail.com",
          imap_port: 993,
          imap_tls: "implicit_tls",
          smtp_host: "smtp.gmail.com",
          smtp_port: 465,
          smtp_tls: "implicit_tls",
          send_imap_id: false,
          auto_append_sent: false,
          requires_oauth: false,
          requires_host_confirmation: false,
          auth_hint: null,
        };
      }
      if (cmd === "check_cross_domain_host_confirmation") return false;
      if (cmd === "test_imap_connection") {
        testInputs.push((args as { input: Record<string, unknown> }).input);
        return OK_VERIFY_RESULT;
      }
      if (cmd === "add_imap_account") {
        const inp = (args as { input: Record<string, unknown> }).input;
        addedInputs.push(inp);
        return { ...SAMPLE_ACCOUNTS[0], id: "acc_saved", email: String(inp.email) };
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

    // 1. Start with alice@163.com and manually edit IMAP port in More options
    const emailInput = screen.getByLabelText("邮箱地址") as HTMLInputElement;
    fireEvent.change(emailInput, { target: { value: "alice@163.com" } });
    await screen.findByLabelText("163 客户端授权码");

    fireEvent.click(screen.getByRole("button", { name: /更多选项/ }));
    const imapInput = screen.getByPlaceholderText("imap.qq.com") as HTMLInputElement;
    expect(imapInput.value).toBe("imap.163.com");
    const portInputs = screen.getAllByDisplayValue("993");
    fireEvent.change(portInputs[0], { target: { value: "1993" } });

    // 2. Editing ONLY local part (alice@163.com -> bob@163.com) MUST preserve manual port 1993
    fireEvent.change(emailInput, { target: { value: "bob@163.com" } });
    await waitFor(() => expect(emailInput.value).toBe("bob@163.com"));
    expect((screen.getByPlaceholderText("imap.qq.com") as HTMLInputElement).value).toBe("imap.163.com");
    expect((screen.getByDisplayValue("1993") as HTMLInputElement).value).toBe("1993");

    // 3. Switch provider to Gmail via Change button -> MUST clear imap.163.com & port 1993
    fireEvent.click(screen.getByRole("button", { name: "更换" }));
    fireEvent.click(screen.getByRole("button", { name: "Gmail" }));
    await screen.findByLabelText("Google 应用专用密码");

    expect((screen.getByPlaceholderText("imap.qq.com") as HTMLInputElement).value).toBe("imap.gmail.com");
    expect((screen.getByPlaceholderText("smtp.qq.com") as HTMLInputElement).value).toBe("smtp.gmail.com");

    fireEvent.change(screen.getByLabelText("Google 应用专用密码"), {
      target: { value: "gmail-app-pw" },
    });
    fireEvent.click(screen.getByRole("button", { name: "添加账户" }));

    await waitFor(() => expect(addedInputs.length).toBe(1));
    expect(testInputs[0]).toMatchObject({
      email: "bob@gmail.com",
      imap_host: "imap.gmail.com",
      imap_port: 993,
      smtp_host: "smtp.gmail.com",
      send_imap_id: false,
    });
    expect(addedInputs[0]).toMatchObject({
      email: "bob@gmail.com",
      imap_host: "imap.gmail.com",
      imap_port: 993,
      smtp_host: "smtp.gmail.com",
      auto_append_sent: false,
    });

    // 4. Even if lookup_preset fails on domain change, old 163 host is cleared and discover runs for new domain
    cleanup();
    testInputs.length = 0;
    addedInputs.length = 0;
    discoverEmails.length = 0;
    failGmailLookup = true;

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
    const em2 = screen.getByLabelText("邮箱地址");
    fireEvent.change(em2, { target: { value: "alice@163.com" } });
    await screen.findByLabelText("163 客户端授权码");

    fireEvent.change(em2, { target: { value: "alice@gmail.com" } });
    const pw2 = await screen.findByLabelText("密码 / 客户端授权码");
    fireEvent.change(pw2, { target: { value: "gmail-secret" } });
    fireEvent.click(screen.getByRole("button", { name: "添加账户" }));

    await waitFor(() => expect(addedInputs.length).toBe(1));
    expect(discoverEmails).toEqual(["alice@gmail.com"]);
    expect(testInputs[0].imap_host).toBe("imap.gmail.com");
    expect(addedInputs[0].imap_host).toBe("imap.gmail.com");
  });

  it("always verifies before saving on primary button and Enter, preserves manual checkbox edits, and only bypasses verify via secondary Save anyway", async () => {
    const testInputs: Array<Record<string, unknown>> = [];
    const addedInputs: Array<Record<string, unknown>> = [];
    let discoverCount = 0;
    let shouldFailVerify = true;

    mockIPC((cmd, args) => {
      if (cmd === "lookup_preset") return null;
      if (cmd === "discover_mail_config") {
        discoverCount += 1;
        return {
          email: "carol@custom.io",
          domain: "custom.io",
          source: "host_probe",
          provider_label: null,
          imap_host: "imap.custom.io",
          imap_port: 993,
          imap_tls: "implicit_tls",
          smtp_host: "smtp.custom.io",
          smtp_port: 465,
          smtp_tls: "implicit_tls",
          send_imap_id: false,
          auto_append_sent: true,
          requires_oauth: false,
          requires_host_confirmation: false,
          auth_hint: null,
        };
      }
      if (cmd === "check_cross_domain_host_confirmation") return false;
      if (cmd === "test_imap_connection") {
        testInputs.push((args as { input: Record<string, unknown> }).input);
        if (shouldFailVerify) {
          throw new Error(
            'IMAP 连接测试失败: imap protocol error: login failed: No(Response { code: Some(AuthenticationFailed), information: "Invalid credentials" })',
          );
        }
        return OK_VERIFY_RESULT;
      }
      if (cmd === "add_imap_account") {
        const inp = (args as { input: Record<string, unknown> }).input;
        addedInputs.push(inp);
        return { ...SAMPLE_ACCOUNTS[0], id: "acc_custom", email: String(inp.email) };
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
      target: { value: "carol@custom.io" },
    });
    const pwInput = await screen.findByLabelText("密码 / 客户端授权码");
    fireEvent.change(pwInput, { target: { value: "wrong-pw" } });

    // First submit fails verification -> add_imap_account MUST NOT be called
    fireEvent.click(screen.getByRole("button", { name: "添加账户" }));
    await screen.findByRole("alert");
    expect(testInputs.length).toBe(1);
    expect(addedInputs.length).toBe(0);
    expect(screen.getByRole("button", { name: "仍然保存" })).toBeTruthy();

    // Clicking primary "添加账户" again MUST still verify and NOT save on failure
    fireEvent.click(screen.getByRole("button", { name: "添加账户" }));
    await waitFor(() => expect(testInputs.length).toBe(2));
    expect(addedInputs.length).toBe(0);

    // Pressing Enter in password field MUST also verify and NOT save on failure
    fireEvent.keyDown(pwInput, { key: "Enter" });
    await waitFor(() => expect(testInputs.length).toBe(3));
    expect(addedInputs.length).toBe(0);

    // Toggling send_imap_id checkbox preserves the user's choice without re-running discovery
    const discoverBeforeCheckbox = discoverCount;
    const imapIdCheckbox = screen.getByLabelText(/发送 RFC 2971 IMAP ID 握手/) as HTMLInputElement;
    fireEvent.click(imapIdCheckbox);
    expect(imapIdCheckbox.checked).toBe(true);

    // Editing a manual server field (port) disables automatic SMTP fallback
    const portInputs = screen.getAllByDisplayValue("993");
    fireEvent.change(portInputs[0], { target: { value: "1993" } });

    fireEvent.click(screen.getByRole("button", { name: "添加账户" }));
    await waitFor(() => expect(testInputs.length).toBe(4));
    expect(discoverCount).toBe(discoverBeforeCheckbox);
    expect(testInputs[3]).toMatchObject({
      imap_host: "imap.custom.io",
      imap_port: 1993,
      send_imap_id: true,
      try_smtp_fallback: false,
    });
    expect(addedInputs.length).toBe(0);

    // Clicking secondary "仍然保存" explicitly saves without blocking on verification
    fireEvent.click(screen.getByRole("button", { name: "仍然保存" }));
    await waitFor(() => expect(addedInputs.length).toBe(1));
    expect(addedInputs[0]).toMatchObject({
      email: "carol@custom.io",
      imap_host: "imap.custom.io",
      imap_port: 1993,
      send_imap_id: true,
    });
  });

  it("auto-discovers servers for a custom domain when only checkboxes were toggled while preserving checkbox choices", async () => {
    const testInputs: Array<Record<string, unknown>> = [];
    const addedInputs: Array<Record<string, unknown>> = [];
    let discoverCalls = 0;

    mockIPC((cmd, args) => {
      if (cmd === "lookup_preset") return null;
      if (cmd === "discover_mail_config") {
        discoverCalls += 1;
        return {
          email: "erin@custom-flags.example",
          domain: "custom-flags.example",
          source: "host_probe",
          provider_label: null,
          imap_host: "imap.custom-flags.example",
          imap_port: 993,
          imap_tls: "implicit_tls",
          smtp_host: "smtp.custom-flags.example",
          smtp_port: 465,
          smtp_tls: "implicit_tls",
          send_imap_id: false,
          auto_append_sent: true,
          requires_oauth: false,
          requires_host_confirmation: false,
          auth_hint: null,
        };
      }
      if (cmd === "check_cross_domain_host_confirmation") return false;
      if (cmd === "test_imap_connection") {
        testInputs.push((args as { input: Record<string, unknown> }).input);
        return OK_VERIFY_RESULT;
      }
      if (cmd === "add_imap_account") {
        const inp = (args as { input: Record<string, unknown> }).input;
        addedInputs.push(inp);
        return { ...SAMPLE_ACCOUNTS[0], id: "acc_flags", email: String(inp.email) };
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
      target: { value: "erin@custom-flags.example" },
    });
    const pwInput = await screen.findByLabelText("密码 / 客户端授权码");
    fireEvent.change(pwInput, { target: { value: "secret-pw" } });

    // Open More Options, leave IMAP/SMTP host blank, toggle ONLY checkboxes
    fireEvent.click(screen.getByRole("button", { name: /更多选项/ }));
    const imapIdCb = screen.getByLabelText(/发送 RFC 2971 IMAP ID 握手/) as HTMLInputElement;
    const appendSentCb = screen.getByLabelText(/发信后自动写入已发送/) as HTMLInputElement;
    fireEvent.click(imapIdCb);
    fireEvent.click(appendSentCb);
    expect(imapIdCb.checked).toBe(true);
    expect(appendSentCb.checked).toBe(false);

    fireEvent.click(screen.getByRole("button", { name: "添加账户" }));

    await waitFor(() => expect(addedInputs.length).toBe(1));
    expect(discoverCalls).toBe(1);
    expect(testInputs[0]).toMatchObject({
      email: "erin@custom-flags.example",
      imap_host: "imap.custom-flags.example",
      smtp_host: "smtp.custom-flags.example",
      send_imap_id: true,
    });
    expect(addedInputs[0]).toMatchObject({
      email: "erin@custom-flags.example",
      imap_host: "imap.custom-flags.example",
      smtp_host: "smtp.custom-flags.example",
      send_imap_id: true,
      auto_append_sent: false,
    });
  });

  it("discards stale handleDetectServers result if email domain changes while discovery is in flight", async () => {
    let resolveStaleDetect!: (val: unknown) => void;
    const staleDetectPromise = new Promise((resolve) => {
      resolveStaleDetect = resolve;
    });
    const testInputs: Array<Record<string, unknown>> = [];

    mockIPC((cmd, args) => {
      if (cmd === "lookup_preset") {
        return lookupMockPreset(String((args as { email: string }).email));
      }
      if (cmd === "discover_mail_config") {
        const em = String((args as { email: string }).email);
        if (em.endsWith("@old.example")) {
          return staleDetectPromise;
        }
        return {
          email: em,
          domain: "new.example",
          source: "host_probe",
          provider_label: null,
          imap_host: "imap.new.example",
          imap_port: 993,
          imap_tls: "implicit_tls",
          smtp_host: "smtp.new.example",
          smtp_port: 465,
          smtp_tls: "implicit_tls",
          send_imap_id: false,
          auto_append_sent: true,
          requires_oauth: false,
          auth_hint: null,
        };
      }
      if (cmd === "test_imap_connection") {
        testInputs.push((args as { input: Record<string, unknown> }).input);
        return OK_VERIFY_RESULT;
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
    fireEvent.change(emailInput, { target: { value: "carol@old.example" } });
    await screen.findByLabelText("密码 / 客户端授权码");

    fireEvent.click(screen.getByRole("button", { name: /更多选项/ }));
    fireEvent.click(screen.getByRole("button", { name: "自动检测" }));

    // While old.example discovery is still in flight, change email domain to gmail.com
    fireEvent.change(emailInput, { target: { value: "carol@gmail.com" } });
    await screen.findByLabelText("Google 应用专用密码");
    expect((screen.getByPlaceholderText("imap.qq.com") as HTMLInputElement).value).toBe("imap.gmail.com");

    // Now resolve the stale old.example discovery response -> MUST be discarded!
    resolveStaleDetect({
      email: "carol@old.example",
      domain: "old.example",
      source: "host_probe",
      provider_label: null,
      imap_host: "imap.old.example",
      imap_port: 993,
      imap_tls: "implicit_tls",
      smtp_host: "smtp.old.example",
      smtp_port: 465,
      smtp_tls: "implicit_tls",
      send_imap_id: true,
      auto_append_sent: true,
      requires_oauth: false,
      auth_hint: null,
    });
    await new Promise((r) => setTimeout(r, 20));

    expect((screen.getByPlaceholderText("imap.qq.com") as HTMLInputElement).value).toBe("imap.gmail.com");
    expect((screen.getByPlaceholderText("smtp.qq.com") as HTMLInputElement).value).toBe("smtp.gmail.com");

    // Clicking Test Connection uses imap.gmail.com, NOT imap.old.example
    fireEvent.click(screen.getByRole("button", { name: "测试连接" }));
    await waitFor(() => expect(testInputs.length).toBe(1));
    expect(testInputs[0]).toMatchObject({
      email: "carol@gmail.com",
      imap_host: "imap.gmail.com",
      smtp_host: "smtp.gmail.com",
    });
  });

  it("shows a single unified alert box on SMTP failure (no duplicate status box) and keeps server error visible when More options collapses", async () => {
    mockIPC((cmd) => {
      if (cmd === "lookup_preset") return null;
      if (cmd === "discover_mail_config") {
        return {
          email: "dan@custom.io",
          domain: "custom.io",
          source: "host_probe",
          provider_label: null,
          imap_host: "imap.custom.io",
          imap_port: 993,
          imap_tls: "implicit_tls",
          smtp_host: "smtp.custom.io",
          smtp_port: 465,
          smtp_tls: "implicit_tls",
          send_imap_id: false,
          auto_append_sent: true,
          requires_oauth: false,
          requires_host_confirmation: false,
          auth_hint: null,
        };
      }
      if (cmd === "check_cross_domain_host_confirmation") return false;
      if (cmd === "test_imap_connection") {
        return {
          ...OK_VERIFY_RESULT,
          smtp_tested: true,
          smtp_ok: false,
          smtp_error: "SMTP connection timed out on smtp.custom.io:465",
        };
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

    fireEvent.change(screen.getByLabelText("邮箱地址"), { target: { value: "dan@custom.io" } });
    fireEvent.change(await screen.findByLabelText("密码 / 客户端授权码"), {
      target: { value: "pw123" },
    });
    fireEvent.click(screen.getByRole("button", { name: "添加账户" }));

    const alertBoxes = await screen.findAllByRole("alert");
    expect(alertBoxes.length).toBe(1);
    expect(alertBoxes[0].textContent).toContain("IMAP 已连通，SMTP 验证失败");
    expect(alertBoxes[0].textContent).not.toContain("下方");
    // Must NOT render a second duplicate status box alongside the error alert
    expect(screen.queryByRole("status")).toBeNull();
    // Raw error is expandable inside the single box
    fireEvent.click(screen.getByRole("button", { name: "查看原始错误信息" }));
    expect(alertBoxes[0].textContent).toContain("SMTP connection timed out");

    // Collapsing More options must keep the server error visible
    fireEvent.click(screen.getByRole("button", { name: /更多选项/ }));
    expect(screen.getByRole("alert").textContent).toContain("IMAP 已连通，SMTP 验证失败");
  });

  it("switches password label and plain guidance above password input and opens verified official help URL only when verified", async () => {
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
    expect(guidance.textContent).not.toContain("RFC 2971");

    expect(
      guidance.compareDocumentPosition(pwInput) & Node.DOCUMENT_POSITION_FOLLOWING,
    ).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "打开官方设置 / 帮助页" }));
    await waitFor(() =>
      expect(openedUrls).toEqual([
        "https://help.mail.163.com/faqDetail.do?code=d7a5dc8471cd0c0e8b4b8f4f8e49998b374173cfe9171305fa1ce630d7f67ac2a5feb28b66796d3b",
      ]),
    );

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
    const submitBtn = screen.getByRole("button", { name: "添加账户" }) as HTMLButtonElement;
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

  it("classifies real backend map_imap_err strings accurately and retains inputs on auth failure", async () => {
    // Real backend error strings from crates/rustyfox-proto/src/imap.rs:
    expect(
      classifyAccountError("IMAP 连接测试失败: io error: login failed: connection lost", {
        stage: "verifying",
        isPreset: true,
      }).category,
    ).toBe("server");
    expect(
      classifyAccountError("IMAP 连接测试失败: io error: IMAP LOGIN timed out after 20s", {
        stage: "verifying",
        isPreset: true,
      }).category,
    ).toBe("server");
    expect(
      classifyAccountError("IMAP 连接测试失败: tls error: invalid peer certificate", {
        stage: "verifying",
        isPreset: true,
      }).category,
    ).toBe("server");
    expect(
      classifyAccountError(
        'IMAP 连接测试失败: imap protocol error: login failed: No(Response { code: Some(AuthenticationFailed), information: "Invalid credentials" })',
        { stage: "verifying", isPreset: true },
      ).category,
    ).toBe("auth");
    expect(
      classifyAccountError(
        'IMAP 连接测试失败: imap protocol error: login failed: No(Response { information: "Unsafe Login" })',
        { stage: "verifying", isPreset: true },
      ).category,
    ).toBe("auth");
    // Explicit auth rejections mentioning tls/ssl/dns MUST still classify as auth (not server)
    expect(
      classifyAccountError(
        'IMAP 连接测试失败: imap protocol error: login failed: No(Response { code: Some(AuthenticationFailed), information: "Please enable SSL/TLS and check DNS policy" })',
        { stage: "verifying", isPreset: true },
      ).category,
    ).toBe("auth");
    expect(
      classifyAccountError(
        'SMTP error: 535 5.7.8 Error: authentication failed (TLS/SSL/DNS policy)',
        { stage: "verifying", isSmtpFailure: true, isPreset: true },
      ),
    ).toMatchObject({
      category: "auth",
      summaryKey: "acct.errSmtpAuthFriendly",
    });
    expect(
      classifyAccountError(
        "IMAP 连接测试失败: imap protocol error: login failed: Parse(unexpected token)",
        { stage: "verifying", isPreset: true },
      ).category,
    ).toBe("general");
    expect(
      classifyAccountError("unexpected sqlite busy state", { stage: "verifying", isPreset: true })
        .category,
    ).toBe("general");

    mockIPC((cmd, args) => {
      if (cmd === "lookup_preset") {
        return lookupMockPreset(String((args as { email: string }).email));
      }
      if (cmd === "test_imap_connection") {
        throw new Error(
          'IMAP 连接测试失败: imap protocol error: login failed: No(Response { code: Some(AuthenticationFailed), information: "Invalid credentials" })',
        );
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
    fireEvent.click(screen.getByRole("button", { name: "添加账户" }));

    const alertBox = await screen.findByRole("alert");
    expect(alertBox.textContent).toContain("登录验证失败");
    expect(emailInput.value).toBe("alice@163.com");
    expect(pwInput.value).toBe("wrong-code-123");

    const moreBtn = screen.getByRole("button", { name: /更多选项/ });
    expect(pwInput.compareDocumentPosition(alertBox) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(alertBox.compareDocumentPosition(moreBtn) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "查看原始错误信息" }));
    expect(alertBox.textContent).toContain("AuthenticationFailed");
  });

  it("keeps More Options defaults unchanged and highlights newly added account on return to list", async () => {
    const addedPayloads: Array<Record<string, unknown>> = [];
    mockIPC((cmd, args) => {
      if (cmd === "lookup_preset") {
        return lookupMockPreset(String((args as { email: string }).email));
      }
      if (cmd === "test_imap_connection") {
        return { ...OK_VERIFY_RESULT, id_handshake_sent: true };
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

    fireEvent.click(screen.getByRole("button", { name: "添加邮箱账户" }));
    expect(screen.queryByText("已配置账户（共 1 个）")).toBeNull();
    expect(screen.getByRole("button", { name: "返回账户列表" })).toBeTruthy();

    fireEvent.change(screen.getByLabelText("邮箱地址"), { target: { value: "bob@163.com" } });
    const pwInput = await screen.findByLabelText("163 客户端授权码");
    expect(screen.getByRole("button", { name: /更多选项/ }).textContent).toContain("全部历史邮件");

    fireEvent.change(pwInput, { target: { value: "auth-secret-16" } });
    fireEvent.click(screen.getByRole("button", { name: "添加账户" }));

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
      if (cmd === "upsert_signature") {
        const input = (args as { input: Record<string, unknown> }).input;
        return {
          id: "sig_converted",
          name: input.name,
          account_id: input.account_id ?? null,
          html_body: input.html_body,
          text_body: input.text_body,
          is_default_new: Boolean(input.is_default_new),
          is_default_reply: Boolean(input.is_default_reply),
          include_separator: Boolean(input.include_separator),
          updated_at: 1,
        };
      }
      return null;
    });

    const onSignatureSaved = vi.fn();
    const onOpenSig = vi.fn();
    render(
      <I18nProvider locale="zh-CN">
        <AccountsAndArchiveTab
          section="accounts"
          accounts={SAMPLE_ACCOUNTS}
          folders={SAMPLE_FOLDERS}
          signatures={{ acc_qq: "Best regards,\nAlice" }}
          onChangeSection={vi.fn()}
          onOpenSignatureSettings={onOpenSig}
          onDataChanged={vi.fn()}
          onSignatureSaved={onSignatureSaved}
        />
      </I18nProvider>,
    );

    expect(screen.queryByTitle("当前账户签名预览")).toBeNull();
    expect(screen.queryByText(/IMAP imap\.qq\.com/)).toBeNull();

    fireEvent.click(screen.getByRole("button", { name: "编辑" }));
    const previewFrame = await screen.findByTitle("当前账户签名预览");
    expect(previewFrame.getAttribute("srcdoc")).toContain("Best regards,");
    expect(previewFrame.getAttribute("srcdoc")).toContain("Alice");

    fireEvent.click(screen.getByRole("button", { name: "转为富文本签名" }));

    await waitFor(() =>
      expect(savedSigs).toEqual([{ accountId: "acc_qq", signatureText: "" }]),
    );
    expect(onSignatureSaved).toHaveBeenCalledTimes(1);
    expect(onOpenSig).toHaveBeenCalledWith({ signatureId: "sig_converted" });
  });

  it("maps all 17 built-in presets to official/open-source logos, neutral fallbacks, decorative a11y, and Sidebar integration", () => {
    const expected: Array<[string, string]> = [
      ["imap.qq.com", "qq"],
      ["imap.163.com", "netease_163"],
      ["imap.126.com", "netease_126"],
      ["imap.vip.163.com", "netease_vip163"],
      ["imap.yeah.net", "netease_yeah"],
      ["imap.139.com", "cmcc_139"],
      ["imap.189.cn", "telecom_189"],
      ["imap.aliyun.com", "aliyun"],
      ["imap.sina.com", "sina"],
      ["imap.gmail.com", "gmail"],
      ["imap.mail.me.com", "icloud"],
      ["imap.mail.yahoo.com", "yahoo"],
      ["imap.fastmail.com", "fastmail"],
      ["imap.zoho.com", "zoho"],
      ["imap.zoho.com.cn", "zoho"],
      ["imap.sohu.com", "sohu"],
      ["outlook.office365.com", "outlook"],
    ];

    for (const [host, logoKind] of expected) {
      expect(getProviderLogoKind(host)).toBe(logoKind);
    }
    expect(getProviderLogoKind("IMAP.QQ.COM")).toBe("qq");
    expect(getProviderLogoKind("imap.unknown-mx.example")).toBe("custom");
    expect(getProviderLogoKind(null)).toBe("custom");
    expect(getProviderLogoKind("", "local_archive")).toBe("local_archive");

    // Transparent-bg official PNG assets render decorative local <img> inside a uniform light tile
    for (const [host, kind] of [
      ["imap.163.com", "netease_163"],
      ["imap.126.com", "netease_126"],
      ["imap.vip.163.com", "netease_vip163"],
      ["imap.yeah.net", "netease_yeah"],
      ["imap.sina.com", "sina"],
      ["imap.sohu.com", "sohu"],
    ]) {
      const { container: c } = render(<ProviderLogo imapHost={host} size={24} decorative />);
      const el = c.querySelector(`[data-provider-logo="${kind}"]`);
      expect(el?.getAttribute("aria-hidden")).toBe("true");
      expect(el?.getAttribute("data-logo-tile")).toBe("light");
      expect(el?.className).toContain("rf-plogo-light-tile");
      expect(el?.querySelector("img")?.getAttribute("src")).toBeTruthy();
      cleanup();
    }

    // Solid-bg 139 and 189 official PNGs stay unboxed (no white tile)
    for (const [host, kind] of [
      ["imap.139.com", "cmcc_139"],
      ["imap.189.cn", "telecom_189"],
    ]) {
      const { container: c } = render(<ProviderLogo imapHost={host} size={24} decorative />);
      const el = c.querySelector(`[data-provider-logo="${kind}"]`);
      expect(el?.getAttribute("data-logo-tile")).toBeNull();
      expect(el?.className).not.toContain("rf-plogo-light-tile");
      expect(el?.querySelector("img")?.getAttribute("src")).toBeTruthy();
      cleanup();
    }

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
    const sidebarLogo = sidebarContainer.querySelector(
      '.rf-rail-acct-toggle [data-provider-logo="qq"]',
    ) as HTMLElement | null;
    expect(sidebarLogo).toBeTruthy();
    expect(sidebarLogo?.style.width).toBe("16px");
    expect(sidebarLogo?.style.height).toBe("16px");

    rerenderSidebar(
      <I18nProvider locale="zh-CN">
        <Sidebar {...sidebarProps} railCollapsed={true} />
      </I18nProvider>,
    );
    expect(sidebarContainer.querySelector(".rf-rail-acct-toggle")).toBeNull();
  });

  it("blocks sending password to cross-domain unknown auto-discovered servers until user explicitly confirms hostnames", async () => {
    const testInputs: Array<Record<string, unknown>> = [];
    const addedInputs: Array<Record<string, unknown>> = [];

    mockIPC((cmd, args) => {
      if (cmd === "lookup_preset") return null;
      if (cmd === "discover_mail_config") {
        return {
          email: "alice@corp.example",
          domain: "corp.example",
          source: "autoconfig_domain",
          provider_label: "External Relay",
          imap_host: "imap.other-relay.example",
          imap_port: 993,
          imap_tls: "implicit_tls",
          smtp_host: "smtp.other-relay.example",
          smtp_port: 465,
          smtp_tls: "implicit_tls",
          send_imap_id: false,
          auto_append_sent: true,
          requires_oauth: false,
          requires_host_confirmation: true,
          auth_hint: null,
        };
      }
      if (cmd === "test_imap_connection") {
        testInputs.push((args as { input: Record<string, unknown> }).input);
        return OK_VERIFY_RESULT;
      }
      if (cmd === "add_imap_account") {
        const inp = (args as { input: Record<string, unknown> }).input;
        addedInputs.push(inp);
        return { ...SAMPLE_ACCOUNTS[0], id: "acc_cross", email: String(inp.email) };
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
      target: { value: "alice@corp.example" },
    });
    const pwInput = await screen.findByLabelText("密码 / 客户端授权码");
    fireEvent.change(pwInput, { target: { value: "secret-app-pw" } });

    // First click discovers cross-domain hosts -> MUST stop before calling test_imap_connection or add_imap_account
    fireEvent.click(screen.getByRole("button", { name: "添加账户" }));
    const confirmBox = await screen.findByTestId("cross-domain-host-confirm");
    expect(confirmBox.textContent).toContain("imap.other-relay.example");
    expect(confirmBox.textContent).toContain("smtp.other-relay.example");
    // Rework #3: once discovery has resolved servers, do not show the contradictory "will auto-detect on click" hint
    expect(screen.queryByTestId("custom-domain-guidance")).toBeNull();
    expect(testInputs.length).toBe(0);
    expect(addedInputs.length).toBe(0);

    // Explicit checkbox confirmation unlocks test & save with confirm_cross_domain_hosts: true
    const checkbox = screen.getByTestId("cross-domain-host-confirm-checkbox") as HTMLInputElement;
    expect(checkbox.checked).toBe(false);
    fireEvent.click(checkbox);
    expect(checkbox.checked).toBe(true);

    fireEvent.click(screen.getByRole("button", { name: "添加账户" }));
    await waitFor(() => expect(addedInputs.length).toBe(1));
    expect(testInputs.length).toBe(1);
    expect(testInputs[0].confirm_cross_domain_hosts).toBe(true);
    expect(addedInputs[0].confirm_cross_domain_hosts).toBe(true);
  });

  it("enforces backend SSOT cross-domain confirmation on test connection, edit hosts, host edits invalidating old confirmation, query failures, and backend rejection recovery", async () => {
    const testInputs: Array<Record<string, unknown>> = [];
    const updateInputs: Array<Record<string, unknown>> = [];
    const checkCalls: Array<{ email: string; imapHost: string; smtpHost: string | null }> = [];
    let checkBehavior:
      | "truthy_cross"
      | "throw_err"
      | "pending_never"
      | "false_then_backend_reject" = "truthy_cross";
    let rejectedOnce = false;

    mockIPC((cmd, args) => {
      const payload = (args ?? {}) as Record<string, unknown>;
      if (cmd === "lookup_preset") return null;
      if (cmd === "check_cross_domain_host_confirmation") {
        const email = String(payload.email ?? "");
        const imapHost = String(payload.imapHost ?? "");
        const smtpHost = (payload.smtpHost as string | null) ?? null;
        checkCalls.push({ email, imapHost, smtpHost });
        if (checkBehavior === "throw_err") {
          throw new Error("IPC temporarily unavailable");
        }
        if (checkBehavior === "pending_never") {
          return new Promise(() => {});
        }
        if (checkBehavior === "false_then_backend_reject") {
          return false;
        }
        // Mirror backend SSOT: 263.net and distinct multi-part public suffix orgs require confirmation
        const domain = email.split("@")[1]?.toLowerCase() ?? "";
        const host = imapHost.toLowerCase();
        return host !== `imap.${domain}`;
      }
      if (cmd === "test_imap_connection") {
        const inp = (payload.input ?? {}) as Record<string, unknown>;
        testInputs.push(inp);
        if (
          checkBehavior === "false_then_backend_reject" &&
          !inp.confirm_cross_domain_hosts &&
          !rejectedOnce
        ) {
          rejectedOnce = true;
          throw new Error(
            "[CROSS_DOMAIN_HOST_CONFIRM_REQUIRED] Server host differs from email domain",
          );
        }
        return OK_VERIFY_RESULT;
      }
      if (cmd === "update_imap_account") {
        const inp = (payload.input ?? {}) as Record<string, unknown>;
        updateInputs.push(inp);
        return {
          ...SAMPLE_ACCOUNTS[0],
          imap_host: String(inp.imap_host ?? SAMPLE_ACCOUNTS[0].imap_host),
          smtp_host: String(inp.smtp_host ?? SAMPLE_ACCOUNTS[0].smtp_host),
        };
      }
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
      if (cmd === "set_folder_role_overrides") return [];
      return null;
    });

    // 1. Test Connection path + host change invalidates prior confirmation (including 263.net & com.tr)
    const { unmount } = render(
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
      target: { value: "alice@org-a.com.tr" },
    });
    fireEvent.change(await screen.findByLabelText("密码 / 客户端授权码"), {
      target: { value: "secret-pw" },
    });
    fireEvent.click(screen.getByRole("button", { name: /更多选项/ }));
    const imapInput = screen.getByPlaceholderText("imap.qq.com") as HTMLInputElement;
    const smtpInput = screen.getByPlaceholderText("smtp.qq.com") as HTMLInputElement;
    fireEvent.change(imapInput, { target: { value: "imap.263.net" } });
    fireEvent.change(smtpInput, { target: { value: "smtp.263.net" } });

    // Confirm box appears via backend SSOT IPC and blocks test_imap_connection until checked
    const confirmBox = await screen.findByTestId("cross-domain-host-confirm");
    expect(confirmBox.textContent).toContain("imap.263.net");
    expect(screen.queryByTestId("custom-domain-guidance")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "测试连接" }));
    await waitFor(() => expect(checkCalls.length).toBeGreaterThan(0));
    expect(testInputs.length).toBe(0);

    // Check confirmation, then change host -> old confirmation MUST be invalidated immediately
    const cb1 = screen.getByTestId("cross-domain-host-confirm-checkbox") as HTMLInputElement;
    fireEvent.click(cb1);
    expect(cb1.checked).toBe(true);

    fireEvent.change(imapInput, { target: { value: "mail.org-b.com.tr" } });
    await waitFor(() => {
      const cbAfter = screen.getByTestId("cross-domain-host-confirm-checkbox") as HTMLInputElement;
      expect(cbAfter.checked).toBe(false);
    });
    // Even changing back to imap.263.net must NOT restore the invalidated confirmation
    fireEvent.change(imapInput, { target: { value: "imap.263.net" } });
    await waitFor(() => {
      const cbBack = screen.getByTestId("cross-domain-host-confirm-checkbox") as HTMLInputElement;
      expect(cbBack.checked).toBe(false);
    });

    // Re-confirming unlocks Test Connection with confirm_cross_domain_hosts: true
    fireEvent.click(screen.getByTestId("cross-domain-host-confirm-checkbox"));
    fireEvent.click(screen.getByRole("button", { name: "测试连接" }));
    await waitFor(() => expect(testInputs.length).toBe(1));
    expect(testInputs[0]).toMatchObject({
      email: "alice@org-a.com.tr",
      imap_host: "imap.263.net",
      confirm_cross_domain_hosts: true,
    });
    unmount();

    // 2. Fail-closed when check_cross_domain_host_confirmation fails
    checkBehavior = "throw_err";
    testInputs.length = 0;
    const { unmount: unmountFailClosed } = render(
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
      target: { value: "bob@ministry-a.gov.sa" },
    });
    fireEvent.change(await screen.findByLabelText("密码 / 客户端授权码"), {
      target: { value: "secret-pw" },
    });
    fireEvent.click(screen.getByRole("button", { name: /更多选项/ }));
    fireEvent.change(screen.getByPlaceholderText("imap.qq.com"), {
      target: { value: "mail.ministry-b.gov.sa" },
    });
    expect(await screen.findByTestId("cross-domain-host-confirm")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "测试连接" }));
    await new Promise((r) => setTimeout(r, 20));
    expect(testInputs.length).toBe(0);
    unmountFailClosed();

    // 2b. Fail-closed when check_cross_domain_host_confirmation has not returned (pending)
    checkBehavior = "pending_never";
    testInputs.length = 0;
    const { unmount: unmountPending } = render(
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
      target: { value: "dave@agency-a.gov.sa" },
    });
    fireEvent.change(await screen.findByLabelText("密码 / 客户端授权码"), {
      target: { value: "secret-pw" },
    });
    fireEvent.click(screen.getByRole("button", { name: /更多选项/ }));
    fireEvent.change(screen.getByPlaceholderText("imap.qq.com"), {
      target: { value: "mail.agency-b.gov.sa" },
    });
    fireEvent.click(screen.getByRole("button", { name: "测试连接" }));
    expect(await screen.findByTestId("cross-domain-host-confirm")).toBeTruthy();
    expect(testInputs.length).toBe(0);
    unmountPending();

    // 3. Backend rejection with CROSS_DOMAIN_HOST_CONFIRM_REQUIRED opens confirm box & hides raw marker
    checkBehavior = "false_then_backend_reject";
    rejectedOnce = false;
    testInputs.length = 0;
    const { unmount: unmountReject } = render(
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
      target: { value: "carol@company.example" },
    });
    fireEvent.change(await screen.findByLabelText("密码 / 客户端授权码"), {
      target: { value: "secret-pw" },
    });
    fireEvent.click(screen.getByRole("button", { name: /更多选项/ }));
    fireEvent.change(screen.getByPlaceholderText("imap.qq.com"), {
      target: { value: "imap.unexpected-relay.example" },
    });
    await waitFor(() => expect(screen.queryByTestId("cross-domain-host-confirm")).toBeNull());
    fireEvent.click(screen.getByRole("button", { name: "测试连接" }));
    const forcedBox = await screen.findByTestId("cross-domain-host-confirm");
    expect(forcedBox.textContent).toContain("imap.unexpected-relay.example");
    // Raw internal marker MUST NOT be rendered to the user
    expect(document.body.textContent).not.toContain("CROSS_DOMAIN_HOST_CONFIRM_REQUIRED");
    expect(screen.queryByRole("alert")).toBeNull();

    // Confirming after forced rejection retries with confirm_cross_domain_hosts: true and succeeds
    fireEvent.click(screen.getByTestId("cross-domain-host-confirm-checkbox"));
    fireEvent.click(screen.getByRole("button", { name: "测试连接" }));
    await waitFor(() => expect(testInputs.length).toBe(2));
    expect(testInputs[1].confirm_cross_domain_hosts).toBe(true);
    unmountReject();

    // 4. Edit account hosts path: unchanged hosts save without prompt; changing to cross-domain host requires confirmation
    checkBehavior = "truthy_cross";
    updateInputs.length = 0;
    render(
      <I18nProvider locale="zh-CN">
        <AccountsAndArchiveTab
          section="accounts"
          accounts={SAMPLE_ACCOUNTS}
          folders={SAMPLE_FOLDERS}
          signatures={{}}
          onChangeSection={vi.fn()}
          onDataChanged={vi.fn()}
          onSignatureSaved={vi.fn()}
        />
      </I18nProvider>,
    );
    fireEvent.click(screen.getByRole("button", { name: "编辑" }));
    const editImap = (await screen.findByPlaceholderText("imap.qq.com")) as HTMLInputElement;
    expect(screen.queryByTestId("cross-domain-host-confirm")).toBeNull();

    fireEvent.change(editImap, { target: { value: "imap.foreign-relay.example" } });
    const editConfirmBox = await screen.findByTestId("cross-domain-host-confirm");
    expect(editConfirmBox.textContent).toContain("imap.foreign-relay.example");

    // Save is blocked before checking confirmation
    fireEvent.click(screen.getByRole("button", { name: "保存修改" }));
    await new Promise((r) => setTimeout(r, 20));
    expect(updateInputs.length).toBe(0);

    // Check confirmation -> Save succeeds with confirm_cross_domain_hosts: true
    fireEvent.click(screen.getByTestId("cross-domain-host-confirm-checkbox"));
    fireEvent.click(screen.getByRole("button", { name: "保存修改" }));
    await waitFor(() => expect(updateInputs.length).toBe(1));
    expect(updateInputs[0]).toMatchObject({
      id: "acc_qq",
      imap_host: "imap.foreign-relay.example",
      confirm_cross_domain_hosts: true,
    });
  });
});
