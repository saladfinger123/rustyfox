import { useState } from "react";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { afterEach, describe, expect, it, vi } from "vitest";
import { AccountsAndArchiveTab } from "../components/AccountsAndArchiveTab";
import { ReadingPane } from "../components/ReadingPane";
import { I18nProvider } from "../i18n";
import type {
  Account,
  ClientImportResult,
  DiscoveredProfileSummary,
  DiskSpaceCheck,
  Folder,
  ProviderPreset,
} from "../types";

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
  auth_hint: "163 授权码",
};

const PRESET_OUTLOOK: ProviderPreset = {
  label: "Outlook / Hotmail",
  domains: ["outlook.com", "hotmail.com"],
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

const MOCK_PROFILE: DiscoveredProfileSummary = {
  id: "imp_prof_1",
  client_kind: "thunderbird",
  profile_name: "default-release",
  is_default: true,
  is_manual: false,
  client_running: false,
  running_reason: null,
  accounts: [
    {
      id: "imp_acc_lf",
      source_kind: "local_folders",
      display_name: "本地文件夹",
      email: null,
      storage_format: "mbox",
      unsupported_format_label: null,
      folder_count: 4,
      estimated_bytes: 20 * 1024 * 1024,
      has_local_mail: true,
      default_import_mail: true,
      imap_settings: null,
    },
    {
      id: "imp_acc_unsup",
      source_kind: "pop3",
      display_name: "Old Unknown Store",
      email: "old@example.com",
      storage_format: "unsupported",
      unsupported_format_label: "@mozilla.org/msgstore/sqlitestore;1",
      folder_count: 0,
      estimated_bytes: 0,
      has_local_mail: false,
      default_import_mail: false,
      imap_settings: null,
    },
    {
      id: "imp_acc_imap",
      source_kind: "imap",
      display_name: "Alice Lin",
      email: "alice@163.com",
      storage_format: "mbox",
      unsupported_format_label: null,
      folder_count: 2,
      estimated_bytes: 8 * 1024 * 1024,
      has_local_mail: true,
      default_import_mail: false,
      imap_settings: {
        email: "alice@163.com",
        display_name: "Alice Lin",
        username: "alice_login",
        imap_host: "imap.163.com",
        imap_port: 993,
        imap_security: "implicit_tls",
        smtp_host: "smtp.163.com",
        smtp_port: 465,
        smtp_security: "implicit_tls",
        imap_auth_oauth: false,
        smtp_auth_oauth: false,
        requires_oauth_unsupported: false,
        needs_tls_choice: false,
        signature_text: "Best,\nAlice",
        signature_html: null,
        already_in_rustyfox: false,
      },
    },
  ],
  contacts_count: 15,
  has_unsupported_legacy_contacts: false,
  warnings: [],
};

const MOCK_DISK_OK: DiskSpaceCheck = {
  estimated_source_bytes: 20 * 1024 * 1024,
  required_bytes: 57 * 1024 * 1024,
  available_bytes: 20 * 1024 * 1024 * 1024,
  sufficient: true,
  shortfall_bytes: 0,
};

const MOCK_IMPORT_RESULT: ClientImportResult = {
  cancelled: false,
  imported_messages: 42,
  skipped_duplicates: 3,
  skipped_expunged: 1,
  folders_touched: 4,
  failed_folders: [{ folder_name: "损坏文件夹", reason: "permission denied" }],
  archives: [],
  contacts_added: 12,
  contacts_merged: 3,
  contacts_skipped: 0,
  pending_accounts: [
    {
      source_client: "thunderbird",
      email: "alice@163.com",
      display_name: "Alice Lin",
      username: "alice_login",
      imap_host: "imap.163.com",
      imap_port: 993,
      imap_security: "implicit_tls",
      smtp_host: "smtp.163.com",
      smtp_port: 465,
      smtp_security: "implicit_tls",
      imap_auth_oauth: false,
      smtp_auth_oauth: false,
      requires_oauth_unsupported: false,
      needs_tls_choice: false,
      signature_text: "Best,\nAlice",
      signature_html: null,
      already_in_rustyfox: false,
    },
    {
      source_client: "thunderbird",
      email: "plain@corp.example.com",
      display_name: "Plain User",
      username: "plain_login",
      imap_host: "mail.corp.example.com",
      imap_port: 143,
      imap_security: "plaintext",
      smtp_host: "smtp.corp.example.com",
      smtp_port: 25,
      smtp_security: "plaintext",
      imap_auth_oauth: false,
      smtp_auth_oauth: false,
      requires_oauth_unsupported: false,
      needs_tls_choice: true,
      signature_text: "",
      signature_html: null,
      already_in_rustyfox: false,
    },
    {
      source_client: "thunderbird",
      email: "ms@outlook.com",
      display_name: "MS Account",
      username: "ms@outlook.com",
      imap_host: "outlook.office365.com",
      imap_port: 993,
      imap_security: "implicit_tls",
      smtp_host: "smtp-mail.outlook.com",
      smtp_port: 587,
      smtp_security: "start_tls",
      imap_auth_oauth: true,
      smtp_auth_oauth: true,
      requires_oauth_unsupported: true,
      needs_tls_choice: false,
      signature_text: "",
      signature_html: null,
      already_in_rustyfox: false,
    },
  ],
  already_added_emails: ["existing@example.com"],
};

function renderTab(
  initialSection: "accounts" | "archive",
  accounts: Account[] = [],
  onChangeSection = vi.fn(),
) {
  const Wrapper = () => {
    const [section, setSection] = useState<"accounts" | "archive">(initialSection);
    return (
      <I18nProvider locale="zh-CN">
        <AccountsAndArchiveTab
          section={section}
          accounts={accounts}
          folders={[] as Folder[]}
          signatures={{}}
          onChangeSection={(next) => {
            setSection(next);
            onChangeSection(next);
          }}
          onDataChanged={vi.fn()}
          onSignatureSaved={vi.fn()}
        />
      </I18nProvider>
    );
  };
  return { onChangeSection, ...render(<Wrapper />) };
}

afterEach(() => {
  cleanup();
  clearMocks();
});

describe("Import from other email clients UI & prefill flow", () => {
  it("shows secondary entry on Add Account first screen and switches to archive tab", () => {
    mockIPC(() => null);
    const onChangeSection = vi.fn();
    render(
      <I18nProvider locale="zh-CN">
        <AccountsAndArchiveTab
          section="accounts"
          accounts={[]}
          folders={[]}
          signatures={{}}
          onChangeSection={onChangeSection}
          onDataChanged={vi.fn()}
          onSignatureSaved={vi.fn()}
        />
      </I18nProvider>,
    );

    const entry = screen.getByTestId("add-account-import-entry");
    expect(entry).toBeTruthy();
    const btn = entry.querySelector("button");
    expect(btn).toBeTruthy();
    fireEvent.click(btn!);
    expect(onChangeSection).toHaveBeenCalledWith("archive");
  });

  it("shows client import button in zero-account ReadingPane welcome state", () => {
    const onOpenImportArchive = vi.fn();
    render(
      <I18nProvider locale="zh-CN">
        <ReadingPane
          accounts={[]}
          folders={[]}
          detail={null}
          loading={false}
          error={null}
          allLabels={[]}
          trustedSenders={[]}
          resolvedTheme="dark"
          fontSize={14}
          onZoom={vi.fn()}
          onSelectMessage={vi.fn()}
          onReply={vi.fn()}
          onMailto={vi.fn()}
          onQuickSend={vi.fn().mockResolvedValue(undefined)}
          onTrustSender={vi.fn().mockResolvedValue(undefined)}
          onToggleStar={vi.fn()}
          onToggleRead={vi.fn()}
          onToggleLabel={vi.fn().mockResolvedValue(undefined)}
          onClickLabelFilter={vi.fn()}
          onMoveRole={vi.fn()}
          onOpenAddAccount={vi.fn()}
          onOpenImportArchive={onOpenImportArchive}
        />
      </I18nProvider>,
    );

    const btn = screen.getByRole("button", { name: /从其他邮件客户端导入/ });
    fireEvent.click(btn);
    expect(onOpenImportArchive).toHaveBeenCalledTimes(1);
  });

  it("shows empty not-found state with manual folder picker and zero jargon", async () => {
    mockIPC((cmd) => {
      if (cmd === "scan_email_clients") return [];
      return null;
    });

    renderTab("archive");
    const empty = await screen.findByTestId("client-import-not-found");
    expect(empty.textContent).toContain("未自动找到可导入的邮件客户端");
    expect(empty.textContent).toContain("选择配置文件夹");
    expect(empty.textContent?.toLowerCase()).not.toContain("mbox");
    expect(empty.textContent?.toLowerCase()).not.toContain("prefs");
    expect(empty.textContent?.toLowerCase()).not.toContain("mork");
  });

  it("blocks start when source client is running or disk space is insufficient", async () => {
    const runningProfile: DiscoveredProfileSummary = {
      ...MOCK_PROFILE,
      client_running: true,
      running_reason: "lock_file",
    };
    mockIPC((cmd) => {
      if (cmd === "scan_email_clients") return [runningProfile];
      if (cmd === "check_client_import_disk_space") {
        return {
          ...MOCK_DISK_OK,
          available_bytes: 10 * 1024 * 1024,
          sufficient: false,
          shortfall_bytes: 47 * 1024 * 1024,
        };
      }
      return null;
    });

    renderTab("archive");
    expect(await screen.findByTestId("client-import-running-warning")).toBeTruthy();
    expect(await screen.findByTestId("client-import-disk-check")).toBeTruthy();
    const startBtn = screen.getByRole("button", { name: /开始导入/ }) as HTMLButtonElement;
    expect(startBtn.disabled).toBe(true);
  });

  it("runs 3-step flow, blocks save on wrong password in prefill, enforces plaintext TLS choice and Microsoft OAuth block", async () => {
    let addAccountCalls = 0;
    let setSigCalls = 0;
    const captured: {
      testConn: Record<string, unknown> | null;
      addAcct: Record<string, unknown> | null;
    } = { testConn: null, addAcct: null };

    mockIPC((cmd, args) => {
      const payload = (args ?? {}) as Record<string, unknown>;
      if (cmd === "scan_email_clients") return [MOCK_PROFILE];
      if (cmd === "check_client_import_disk_space") return MOCK_DISK_OK;
      if (cmd === "start_client_import") return MOCK_IMPORT_RESULT;
      if (cmd === "lookup_preset") {
        const em = String(payload.email ?? "");
        if (em.endsWith("@163.com")) return PRESET_163;
        if (em.endsWith("@outlook.com")) return PRESET_OUTLOOK;
        return null;
      }
      if (cmd === "test_imap_connection") {
        const inp = (payload.input ?? {}) as Record<string, unknown>;
        captured.testConn = inp;
        if (inp.password === "wrong-pass") {
          throw new Error("AuthenticationFailed: invalid credentials");
        }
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
        addAccountCalls += 1;
        captured.addAcct = (payload.input ?? {}) as Record<string, unknown>;
        return {
          id: "acc_new_163",
          kind: "imap",
          email: "alice@163.com",
          display_name: "Alice Lin",
          imap_host: "imap.163.com",
          imap_port: 993,
          imap_tls: "implicit_tls",
          smtp_host: "smtp.163.com",
          smtp_port: 465,
          smtp_tls: "implicit_tls",
          username: "alice_login",
          send_imap_id: true,
          auto_append_sent: true,
        };
      }
      if (cmd === "set_account_signature") {
        setSigCalls += 1;
        return null;
      }
      if (cmd === "upsert_signature") {
        return null;
      }
      return null;
    });

    renderTab("archive");

    // Step 1: Discovery shows unsupported format badge and default checked items
    expect(await screen.findByText("此格式暂不支持")).toBeTruthy();
    const startBtn = screen.getByRole("button", { name: /开始导入/ });
    fireEvent.click(startBtn);

    // Step 3: Result shows imported count, failed folder, and pending accounts
    const resultEl = await screen.findByTestId("client-import-result");
    expect(resultEl.textContent).toContain("42");
    expect(resultEl.textContent).toContain("损坏文件夹");
    expect(resultEl.textContent).toContain("existing@example.com");

    // Open 1st pending account (alice@163.com) -> prefilled form
    const setupBtns = screen.getAllByRole("button", { name: "完成设置" });
    expect(setupBtns.length).toBe(3);
    fireEvent.click(setupBtns[0]);

    expect(await screen.findByTestId("acct-prefill-banner")).toBeTruthy();
    const emailInput = screen.getByLabelText(/邮箱地址/) as HTMLInputElement;
    expect(emailInput.value).toBe("alice@163.com");
    const usernameInput = screen.getByLabelText(/登录用户名/) as HTMLInputElement;
    expect(usernameInput.value).toBe("alice_login");

    // Enter WRONG password -> verification fails and MUST NOT call add_imap_account or save sig!
    const pwInput = screen.getByLabelText(/授权码|密码/, {
      selector: "input",
    }) as HTMLInputElement;
    fireEvent.change(pwInput, { target: { value: "wrong-pass" } });
    fireEvent.click(screen.getByRole("button", { name: "添加账户" }));

    await waitFor(() => {
      expect(captured.testConn).not.toBeNull();
    });
    expect(captured.testConn?.username).toBe("alice_login");
    expect(addAccountCalls).toBe(0);
    expect(setSigCalls).toBe(0);

    // Enter CORRECT password -> verifies, saves account + username + signature, returns to result!
    fireEvent.change(pwInput, { target: { value: "good-auth-code" } });
    fireEvent.click(screen.getByRole("button", { name: "添加账户" }));

    await waitFor(() => {
      expect(addAccountCalls).toBe(1);
    });
    expect(captured.addAcct?.username).toBe("alice_login");
    expect(setSigCalls).toBe(1);

    // Returned to Result page and alice@163.com is marked done!
    expect(await screen.findByTestId("client-import-result")).toBeTruthy();
    expect(screen.getAllByText("已完成").length).toBeGreaterThan(0);

    // Open 2nd pending account (plaintext) -> must show plaintext warning and refuse submit before TLS choice!
    const remainingSetupBtns = screen.getAllByRole("button", { name: "完成设置" });
    fireEvent.click(remainingSetupBtns[0]);
    expect(await screen.findByTestId("prefill-plaintext-warning")).toBeTruthy();
    const plainPw = screen.getByLabelText(/密码/, {
      selector: "input",
    }) as HTMLInputElement;
    fireEvent.change(plainPw, { target: { value: "secret123" } });
    fireEvent.click(screen.getByRole("button", { name: "添加账户" }));
    // Must not call add_imap_account while TLS is still unselected!
    expect(addAccountCalls).toBe(1);

    // Return to result and open 3rd pending account (Microsoft OAuth) -> submit must be disabled!
    fireEvent.click(screen.getByRole("button", { name: /返回导入结果/ }));
    const msBtns = await screen.findAllByRole("button", { name: "完成设置" });
    fireEvent.click(msBtns[1]);
    await waitFor(() => {
      const submitBtn = screen.getByRole("button", { name: "添加账户" }) as HTMLButtonElement;
      expect(submitBtn.disabled).toBe(true);
    });
  });
});
