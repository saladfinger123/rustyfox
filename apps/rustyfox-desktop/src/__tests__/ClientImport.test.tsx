import { useState } from "react";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { emit } from "@tauri-apps/api/event";
import { clearMocks, mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import { afterEach, describe, expect, it, vi } from "vitest";
import { toast } from "sonner";
import { AccountFormPanel } from "../components/AccountFormPanel";
import { AccountsAndArchiveTab } from "../components/AccountsAndArchiveTab";
import { ClientImportPanel } from "../components/ClientImportPanel";
import { ReadingPane } from "../components/ReadingPane";
import { I18nProvider } from "../i18n";
import type {
  Account,
  ClientImportResult,
  ClientImportStateSnapshot,
  DiscoveredProfileSummary,
  DiskSpaceCheck,
  Folder,
  PendingAccountSetup,
  ProviderPreset,
} from "../types";

const IDLE_STATE: ClientImportStateSnapshot = {
  phase: "idle",
  profile_id: null,
  progress: null,
  result: null,
};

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
      external_storage_required: false,
      external_storage_authorized: false,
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
      external_storage_required: false,
      external_storage_authorized: false,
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
      external_storage_required: false,
      external_storage_authorized: false,
      imap_settings: {
        email: "alice@163.com",
        display_name: "Alice Lin",
        username: "alice_login",
        smtp_username: null,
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
        external_signature_skipped: false,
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
  fatal_error: null,
  imported_messages: 42,
  skipped_duplicates: 3,
  skipped_expunged: 1,
  folders_touched: 4,
  failed_folders: [{ folder_name: "损坏文件夹", reason: "permission denied" }],
  failed_messages: [],
  failed_messages_count: 0,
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
      smtp_username: null,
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
      external_signature_skipped: false,
      already_in_rustyfox: false,
    },
    {
      source_client: "thunderbird",
      email: "plain@corp.example.com",
      display_name: "Plain User",
      username: "plain_login",
      smtp_username: null,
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
      external_signature_skipped: false,
      already_in_rustyfox: false,
    },
  ],
  already_added_emails: ["existing@example.com"],
  unsupported_oauth_emails: ["ms@outlook.com"],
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
      if (cmd === "get_client_import_state") return IDLE_STATE;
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
      if (cmd === "get_client_import_state") return IDLE_STATE;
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
      if (cmd === "get_client_import_state") return IDLE_STATE;
      if (cmd === "scan_email_clients") return [MOCK_PROFILE];
      if (cmd === "check_client_import_disk_space") return MOCK_DISK_OK;
      if (cmd === "start_client_import") return MOCK_IMPORT_RESULT;
      if (cmd === "lookup_preset") {
        const em = String(payload.email ?? "");
        if (em.endsWith("@163.com")) return PRESET_163;
        if (em.endsWith("@outlook.com")) return PRESET_OUTLOOK;
        return null;
      }
      if (cmd === "check_cross_domain_host_confirmation") return false;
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
    expect(setupBtns.length).toBe(2);
    expect(resultEl.textContent).toContain("ms@outlook.com");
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
  });

  it("item2: displays warnings and authorizes external account storage via pickPath", async () => {
    const extProfile: DiscoveredProfileSummary = {
      ...MOCK_PROFILE,
      warnings: ["blocked_unsafe_storage_path", "blocked_unsafe_signature_path"],
      accounts: [
        {
          id: "imp_acc_ext_lf",
          source_kind: "local_folders",
          display_name: "外部本地文件夹",
          email: null,
          storage_format: "mbox",
          unsupported_format_label: null,
          folder_count: 0,
          estimated_bytes: 0,
          has_local_mail: false,
          default_import_mail: false,
          external_storage_required: true,
          external_storage_authorized: false,
          imap_settings: null,
        },
      ],
    };
    const authCalls: Record<string, unknown>[] = [];
    const diskCalls: string[][] = [];

    mockIPC((cmd, args) => {
      const payload = (args ?? {}) as Record<string, unknown>;
      if (cmd === "get_client_import_state") return IDLE_STATE;
      if (cmd === "scan_email_clients") return [extProfile];
      if (cmd === "pick_dialog_path") return "D:\\MovedMail\\Local Folders";
      if (cmd === "authorize_external_account_storage") {
        authCalls.push(payload);
        return {
          ...extProfile,
          accounts: [
            {
              ...extProfile.accounts[0],
              folder_count: 3,
              estimated_bytes: 32 * 1024 * 1024,
              has_local_mail: true,
              default_import_mail: true,
              external_storage_authorized: true,
            },
          ],
        };
      }
      if (cmd === "check_client_import_disk_space") {
        diskCalls.push((payload.importMailAccountIds ?? []) as string[]);
        return MOCK_DISK_OK;
      }
      return null;
    });

    renderTab("archive");
    const warnEl = await screen.findByTestId("client-import-warnings");
    expect(warnEl.textContent).toContain("其他位置");
    expect(warnEl.textContent).toContain("外部文件");

    const pickBtn = screen.getByRole("button", { name: /选择该文件夹/ });
    fireEvent.click(pickBtn);

    await waitFor(() => {
      expect(authCalls.length).toBe(1);
    });
    expect(authCalls[0].profileId).toBe("imp_prof_1");
    expect(authCalls[0].accountId).toBe("imp_acc_ext_lf");
    expect(await screen.findByText(/3 个文件夹/)).toBeTruthy();
    await waitFor(() => {
      expect(diskCalls.some((ids) => ids.includes("imp_acc_ext_lf"))).toBe(true);
    });
  });

  it("item4: separates failed individual messages from failed folders in progress and result", async () => {
    const resultWithFailedMsgs: ClientImportResult = {
      ...MOCK_IMPORT_RESULT,
      failed_messages_count: 2,
      failed_messages: [
        { folder_name: "合同归档", reason: "message_too_large", count: 2 },
      ],
      failed_folders: [
        { folder_name: "损坏目录", reason: "invalid_mbox_header" },
      ],
    };

    mockIPC((cmd) => {
      if (cmd === "get_client_import_state") {
        return {
          phase: "finished",
          profile_id: "imp_prof_1",
          progress: null,
          result: resultWithFailedMsgs,
        };
      }
      return null;
    });

    renderTab("archive");
    const failedMsgsBox = await screen.findByTestId("client-import-failed-messages");
    expect(failedMsgsBox.textContent).toContain("合同归档");
    expect(failedMsgsBox.textContent).toContain("超过大小上限");
    const failedFoldersBox = await screen.findByTestId("client-import-failed-folders");
    expect(failedFoldersBox.textContent).toContain("损坏目录");
    expect(failedFoldersBox.textContent).toContain("不是有效的邮件归档格式");
  });

  it("item8: tab switch re-entry restores running progress with working cancel and finished result until cleared", async () => {
    let getStateCalls = 0;
    let cancelCalls = 0;
    let clearCalls = 0;
    let backendPhase: ClientImportStateSnapshot = {
      phase: "running",
      profile_id: "imp_prof_1",
      progress: {
        phase: "mail",
        current_account: "Thunderbird · 本地文件夹",
        current_folder: "项目/2026",
        folders_touched: 3,
        imported_messages: 120,
        skipped_duplicates: 4,
        skipped_expunged: 1,
        failed_folders: 0,
        failed_messages: 1,
        contacts_added: 0,
        contacts_merged: 0,
        done: false,
        cancelled: false,
      },
      result: null,
    };

    mockIPC((cmd) => {
      if (cmd === "get_client_import_state") {
        getStateCalls += 1;
        return backendPhase;
      }
      if (cmd === "cancel_client_import") {
        cancelCalls += 1;
        return true;
      }
      if (cmd === "clear_client_import_result") {
        clearCalls += 1;
        backendPhase = IDLE_STATE;
        return true;
      }
      if (cmd === "scan_email_clients") return [MOCK_PROFILE];
      if (cmd === "check_client_import_disk_space") return MOCK_DISK_OK;
      return null;
    });

    // Mount -> restores running progress immediately (never bounces to Step 1!)
    const { unmount } = render(
      <I18nProvider locale="zh-CN">
        <ClientImportPanel
          accounts={[]}
          completedPendingEmails={[]}
          onDataChanged={vi.fn()}
          onSetupPendingAccount={vi.fn()}
        />
      </I18nProvider>,
    );
    const prog = await screen.findByTestId("client-import-progress");
    expect(prog.textContent).toContain("项目/2026");
    expect(prog.textContent).toContain("未导入邮件 1 封");

    // Cancel works after tab re-entry
    fireEvent.click(screen.getByRole("button", { name: /取消导入/ }));
    await waitFor(() => {
      expect(cancelCalls).toBe(1);
    });

    // Unmount (user leaves tab), import finishes in backend, user returns -> restores Result!
    unmount();
    backendPhase = {
      phase: "finished",
      profile_id: "imp_prof_1",
      progress: null,
      result: MOCK_IMPORT_RESULT,
    };

    render(
      <I18nProvider locale="zh-CN">
        <ClientImportPanel
          accounts={[]}
          completedPendingEmails={[]}
          onDataChanged={vi.fn()}
          onSetupPendingAccount={vi.fn()}
        />
      </I18nProvider>,
    );
    const resEl = await screen.findByTestId("client-import-result");
    expect(resEl.textContent).toContain("42");
    expect(screen.getByTestId("pending-accounts-section")).toBeTruthy();
    // Guard against infinite restore loops when persistedResult updates
    expect(getStateCalls).toBe(2);

    // Clicking "返回导入页" clears backend result and returns to discovery
    fireEvent.click(screen.getByRole("button", { name: /返回导入页/ }));
    await waitFor(() => {
      expect(clearCalls).toBe(1);
    });
    expect(await screen.findByRole("button", { name: /开始导入/ })).toBeTruthy();
  });

  it("item9: mid-import fatal error stays on result page with retained count and pending accounts", async () => {
    const fatalResult: ClientImportResult = {
      ...MOCK_IMPORT_RESULT,
      fatal_error: "disk_full",
      imported_messages: 88,
    };
    mockIPC((cmd) => {
      if (cmd === "get_client_import_state") return IDLE_STATE;
      if (cmd === "scan_email_clients") return [MOCK_PROFILE];
      if (cmd === "check_client_import_disk_space") return MOCK_DISK_OK;
      if (cmd === "start_client_import") return fatalResult;
      return null;
    });

    renderTab("archive");
    const startBtn = await screen.findByRole("button", { name: /开始导入/ });
    fireEvent.click(startBtn);

    const fatalBox = await screen.findByTestId("client-import-fatal-error");
    expect(fatalBox.textContent).toContain("88");
    expect(fatalBox.textContent).toContain("磁盘空间已满");
    expect(fatalBox.textContent).toContain("自动跳过");
    expect(screen.getByTestId("pending-accounts-section")).toBeTruthy();
  });

  it("item11: Microsoft OAuth account is unchecked and disabled while its offline cache remains selectable", async () => {
    const msProfile: DiscoveredProfileSummary = {
      ...MOCK_PROFILE,
      accounts: [
        {
          id: "imp_acc_ms",
          source_kind: "imap",
          display_name: "Outlook User",
          email: "ms@outlook.com",
          storage_format: "mbox",
          unsupported_format_label: null,
          folder_count: 2,
          estimated_bytes: 12 * 1024 * 1024,
          has_local_mail: true,
          default_import_mail: false,
          external_storage_required: false,
          external_storage_authorized: false,
          imap_settings: {
            email: "ms@outlook.com",
            display_name: "Outlook User",
            username: "ms@outlook.com",
            smtp_username: null,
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
            external_signature_skipped: false,
            already_in_rustyfox: false,
          },
        },
      ],
      contacts_count: 0,
    };

    mockIPC((cmd) => {
      if (cmd === "get_client_import_state") return IDLE_STATE;
      if (cmd === "scan_email_clients") return [msProfile];
      if (cmd === "check_client_import_disk_space") return MOCK_DISK_OK;
      return null;
    });

    renderTab("archive");
    const row = await screen.findByTestId("cimp-account-row-imp_acc_ms");
    const checkboxes = row.querySelectorAll<HTMLInputElement>("input[type='checkbox']");
    expect(checkboxes.length).toBe(2);
    // Main account-settings checkbox must be unchecked and disabled
    expect(checkboxes[0].checked).toBe(false);
    expect(checkboxes[0].disabled).toBe(true);
    // Offline cache sub-checkbox remains enabled & selectable!
    expect(checkboxes[1].disabled).toBe(false);
    fireEvent.click(checkboxes[1]);
    expect(checkboxes[1].checked).toBe(true);
  });

  it("item12: prefill edits override html sig, surfaces sig save error, clears username on domain change, sets 163 IMAP ID synchronously, and warns on SMTP username mismatch", async () => {
    const prefill: PendingAccountSetup = {
      source_client: "thunderbird",
      email: "user@custom-company.example",
      display_name: "Custom NetEase",
      username: "legacy_imap_user",
      smtp_username: "different_smtp_user",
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
      signature_text: "Original Sig",
      signature_html: "<p>Original <b>HTML</b> Sig</p>",
      external_signature_skipped: false,
      already_in_rustyfox: false,
    };

    const captured: {
      testConn: Record<string, unknown> | null;
      addAcct: Record<string, unknown> | null;
      upsertSig: Record<string, unknown> | null;
    } = { testConn: null, addAcct: null, upsertSig: null };
    let failSigSave = true;

    const warnSpy = vi.spyOn(toast, "warning");

    mockIPC((cmd, args) => {
      const payload = (args ?? {}) as Record<string, unknown>;
      // Intentionally return null for lookup_preset to prove custom domain on imap.163.com
      // STILL sets send_imap_id=true synchronously!
      if (cmd === "lookup_preset") return null;
      if (cmd === "check_cross_domain_host_confirmation") return false;
      if (cmd === "test_imap_connection") {
        captured.testConn = (payload.input ?? {}) as Record<string, unknown>;
        return {
          ok: true,
          idle_supported: true,
          id_handshake_sent: true,
          folder_count: 5,
          capabilities: ["IMAP4rev1", "ID"],
          sample_folders: ["INBOX"],
          smtp_tested: true,
          smtp_ok: true,
          smtp_error: null,
          resolved_smtp_port: 465,
          resolved_smtp_tls: "implicit_tls",
        };
      }
      if (cmd === "add_imap_account") {
        captured.addAcct = (payload.input ?? {}) as Record<string, unknown>;
        return {
          id: "acc_item12",
          kind: "imap",
          email: "user@custom-company.example",
          display_name: "Custom NetEase",
          imap_host: "imap.163.com",
          imap_port: 993,
          imap_tls: "implicit_tls",
          smtp_host: "smtp.163.com",
          smtp_port: 465,
          smtp_tls: "implicit_tls",
          username: "legacy_imap_user",
          send_imap_id: true,
          auto_append_sent: true,
        };
      }
      if (cmd === "set_account_signature") return null;
      if (cmd === "upsert_signature") {
        captured.upsertSig = (payload.input ?? {}) as Record<string, unknown>;
        if (failSigSave) {
          throw new Error("DB locked on signature");
        }
        return null;
      }
      return null;
    });

    const onAccountSaved = vi.fn();
    const { unmount } = render(
      <I18nProvider locale="zh-CN">
        <AccountFormPanel
          editingAccount={null}
          prefill={prefill}
          canGoBack={false}
          folders={[]}
          signatures={{}}
          onCancel={vi.fn()}
          onAccountSaved={onAccountSaved}
          onSignatureSaved={vi.fn()}
          onDataChanged={vi.fn()}
        />
      </I18nProvider>,
    );

    // 12.6: SMTP username mismatch warning shown
    const smtpNotice = screen.getByTestId("acct-smtp-username-notice");
    expect(smtpNotice.textContent).toContain("different_smtp_user");
    expect(smtpNotice.textContent).toContain("legacy_imap_user");

    // 12.1: Prefill shows rich HTML preview iframe & import checkbox (no plaintext textarea mangling HTML!)
    const sigCheck = screen.getByLabelText(/导入此签名/) as HTMLInputElement;
    expect(sigCheck.checked).toBe(true);
    const sigPreview = screen.getByTitle(/将随账户保存的签名/);
    expect(sigPreview.getAttribute("srcdoc")).toContain("Original <b>HTML</b>");

    // Enter password and submit immediately (without waiting for preset lookup)
    const pwInput = screen.getByLabelText(/授权码|密码/, {
      selector: "input",
    }) as HTMLInputElement;
    fireEvent.change(pwInput, { target: { value: "netease-auth-code" } });
    fireEvent.click(screen.getByRole("button", { name: "添加账户" }));

    await waitFor(() => {
      expect(onAccountSaved).toHaveBeenCalledTimes(1);
    });
    // 12.5: send_imap_id inferred synchronously from imap.163.com even without preset!
    expect(captured.testConn?.send_imap_id).toBe(true);
    expect(captured.addAcct?.send_imap_id).toBe(true);
    // 12.1: Imported HTML signature preserved verbatim with include_separator: false!
    expect(captured.upsertSig?.text_body).toBe("Original Sig");
    expect(String(captured.upsertSig?.html_body)).toContain("Original <b>HTML</b>");
    expect(captured.upsertSig?.include_separator).toBe(false);
    // 12.2: Signature save failure surfaced as warning toast (not swallowed!)
    expect(warnSpy).toHaveBeenCalled();
    expect(String(warnSpy.mock.calls[0]?.[0] ?? "")).toContain("签名未保存");

    // 12.4: Changing email domain clears stale login username AND server host!
    unmount();
    failSigSave = false;
    render(
      <I18nProvider locale="zh-CN">
        <AccountFormPanel
          editingAccount={null}
          prefill={prefill}
          canGoBack={false}
          folders={[]}
          signatures={{}}
          onCancel={vi.fn()}
          onAccountSaved={vi.fn()}
          onSignatureSaved={vi.fn()}
          onDataChanged={vi.fn()}
        />
      </I18nProvider>,
    );
    const emailInput = screen.getByLabelText(/邮箱地址/) as HTMLInputElement;
    const usernameInput = screen.getByLabelText(/登录用户名/) as HTMLInputElement;
    expect(usernameInput.value).toBe("legacy_imap_user");
    fireEvent.change(emailInput, { target: { value: "new@other-domain.example" } });
    await waitFor(() => {
      expect(usernameInput.value).toBe("");
    });
    // SMTP mismatch notice for old prefill domain must also disappear
    expect(screen.queryByTestId("acct-smtp-username-notice")).toBeNull();
    warnSpy.mockRestore();
  });

  it("race1: remounting while running and later receiving done event transitions smoothly to result", async () => {
    mockWindows("main");
    let backendPhase: ClientImportStateSnapshot = {
      phase: "running",
      profile_id: "imp_prof_1",
      progress: {
        phase: "mail",
        current_account: "Thunderbird · 本地文件夹",
        current_folder: "收件箱",
        folders_touched: 1,
        imported_messages: 10,
        skipped_duplicates: 0,
        skipped_expunged: 0,
        failed_folders: 0,
        failed_messages: 0,
        contacts_added: 0,
        contacts_merged: 0,
        done: false,
        cancelled: false,
      },
      result: null,
    };

    mockIPC(
      (cmd) => {
        if (cmd === "get_client_import_state") return backendPhase;
        return null;
      },
      { shouldMockEvents: true },
    );

    const onDataChanged = vi.fn();
    render(
      <I18nProvider locale="zh-CN">
        <ClientImportPanel
          accounts={[]}
          completedPendingEmails={[]}
          onDataChanged={onDataChanged}
          onSetupPendingAccount={vi.fn()}
        />
      </I18nProvider>,
    );

    expect(await screen.findByTestId("client-import-progress")).toBeTruthy();

    // Backend commits `finished` state FIRST, then emits `done=true`
    backendPhase = {
      phase: "finished",
      profile_id: "imp_prof_1",
      progress: null,
      result: MOCK_IMPORT_RESULT,
    };

    await act(async () => {
      await emit("client-import-progress", {
        phase: "done",
        current_account: "",
        current_folder: "",
        folders_touched: 4,
        imported_messages: 42,
        skipped_duplicates: 3,
        skipped_expunged: 1,
        failed_folders: 1,
        failed_messages: 0,
        contacts_added: 12,
        contacts_merged: 3,
        done: true,
        cancelled: false,
      });
    });

    const resultEl = await screen.findByTestId("client-import-result");
    expect(resultEl.textContent).toContain("42");
    expect(onDataChanged).toHaveBeenCalled();
  });

  it("race2: completing between subscribe and initial getClientImportState response still reaches result", async () => {
    mockWindows("main");
    let queryCount = 0;
    let resolveFirstQuery!: (snap: ClientImportStateSnapshot) => void;
    const firstQueryPromise = new Promise<ClientImportStateSnapshot>((resolve) => {
      resolveFirstQuery = resolve;
    });

    const staleRunning: ClientImportStateSnapshot = {
      phase: "running",
      profile_id: "imp_prof_1",
      progress: {
        phase: "mail",
        current_account: "Thunderbird · 本地文件夹",
        current_folder: "收件箱",
        folders_touched: 1,
        imported_messages: 25,
        skipped_duplicates: 0,
        skipped_expunged: 0,
        failed_folders: 0,
        failed_messages: 0,
        contacts_added: 0,
        contacts_merged: 0,
        done: false,
        cancelled: false,
      },
      result: null,
    };
    const committedFinished: ClientImportStateSnapshot = {
      phase: "finished",
      profile_id: "imp_prof_1",
      progress: null,
      result: MOCK_IMPORT_RESULT,
    };

    mockIPC(
      (cmd) => {
        if (cmd === "get_client_import_state") {
          queryCount += 1;
          if (queryCount === 1) return firstQueryPromise;
          return committedFinished;
        }
        return null;
      },
      { shouldMockEvents: true },
    );

    render(
      <I18nProvider locale="zh-CN">
        <ClientImportPanel
          accounts={[]}
          completedPendingEmails={[]}
          onDataChanged={vi.fn()}
          onSetupPendingAccount={vi.fn()}
        />
      </I18nProvider>,
    );

    // Wait until subscription succeeded and the initial `get_client_import_state` is in flight
    await waitFor(() => {
      expect(queryCount).toBe(1);
    });

    // `done=true` arrives AFTER subscribe, BEFORE the first query resolves!
    await act(async () => {
      await emit("client-import-progress", {
        phase: "done",
        current_account: "",
        current_folder: "",
        folders_touched: 4,
        imported_messages: 42,
        skipped_duplicates: 3,
        skipped_expunged: 1,
        failed_folders: 1,
        failed_messages: 0,
        contacts_added: 12,
        contacts_merged: 3,
        done: true,
        cancelled: false,
      });
    });

    // Even if the in-flight first query now resolves with a stale `running` snapshot,
    // the component MUST NOT revert to Step 2 and must stay on Step 3 Result!
    await act(async () => {
      resolveFirstQuery(staleRunning);
      await Promise.resolve();
    });

    const resultEl = await screen.findByTestId("client-import-result");
    expect(resultEl.textContent).toContain("42");
    expect(screen.queryByTestId("client-import-progress")).toBeNull();
  });
});
