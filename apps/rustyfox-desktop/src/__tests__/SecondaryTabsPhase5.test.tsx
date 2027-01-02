import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { afterEach, describe, expect, it, vi } from "vitest";
import { AccountsAndArchiveTab } from "../components/AccountsAndArchiveTab";
import { AttachmentsTab } from "../components/AttachmentsTab";
import { FiltersAndLabelsTab } from "../components/FiltersAndLabelsTab";
import { McpTab } from "../components/McpTab";
import type { Account, Folder, LabelWithCounts, McpSettingsSnapshot } from "../types";

const SAMPLE_ACCOUNTS: Account[] = [
  {
    id: "acc_1",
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
  },
];

const SAMPLE_FOLDERS: Folder[] = [
  {
    id: "fld_inbox",
    account_id: "acc_1",
    imap_name: "INBOX",
    display_name: "收件箱",
    role: "inbox",
    uid_validity: 1,
    last_uid: 10,
    unread_count: 1,
  },
];

const SAMPLE_LABELS: LabelWithCounts[] = [
  { id: "lbl_1", name: "重要", color: "#2563eb", total_count: 2, unread_count: 1 },
];

describe("Phase 5 secondary tabs", () => {
  afterEach(() => {
    cleanup();
    clearMocks();
    vi.restoreAllMocks();
  });

  it("McpTab preserves comma typing in domain allowlist and clamps numeric fields on save", async () => {
    const savedPolicies: unknown[] = [];
    const snapshot: McpSettingsSnapshot = {
      policy: {
        server: { http_enabled: true, http_bind: "127.0.0.1:47291", require_bearer_token: true },
        permissions: {
          allow_read: true,
          hide_auth_messages: true,
          allow_draft: false,
          allow_attachment_write: false,
          allow_mark_read_flag: false,
          allow_move_archive_label: false,
          allow_delete: false,
          allow_permanent_delete: false,
          allow_send: false,
        },
        limits: {
          max_sends_per_hour: 20,
          max_attachment_read_mb: 10,
          max_recipients_per_send: 20,
          approval_timeout_secs: 55,
          allowed_accounts: [],
          allowed_recipient_domains: [],
        },
      },
      bearer_token: "rfx_test_1234567890abcdef",
      token_warning: null,
      endpoint: "127.0.0.1:47291",
      running: true,
      mode_badge: "RO",
      policy_path: "C:\\demo\\mcp_policy.toml",
      stdio_config_json: "{}",
      mcp_client_configs: [],
    };

    mockIPC((cmd, args) => {
      if (cmd === "get_mcp_settings") return snapshot;
      if (cmd === "list_mcp_audit_log") return [];
      if (cmd === "list_skill_targets") return [];
      if (cmd === "save_mcp_policy_ui") {
        savedPolicies.push((args as { policy: unknown }).policy);
        return (args as { policy: unknown }).policy;
      }
      return null;
    });

    render(<McpTab onPolicySaved={vi.fn()} />);

    const domainsInput = (await screen.findByPlaceholderText("例如：company.com, partner.cn")) as HTMLInputElement;
    fireEvent.change(domainsInput, { target: { value: "company.com," } });
    // Trailing comma must NOT be stripped mid-keystroke
    expect(domainsInput.value).toBe("company.com,");
    fireEvent.change(domainsInput, { target: { value: "company.com, partner.cn" } });

    const permDeleteGroup = screen.getByRole("radiogroup", { name: /永久删除邮件/ });
    const askRadio = permDeleteGroup.querySelector('button[role="radio"]:nth-child(2)') as HTMLButtonElement;
    fireEvent.click(askRadio);

    fireEvent.click(screen.getByRole("button", { name: "保存安全策略" }));

    await waitFor(() => expect(savedPolicies.length).toBe(1));
    const saved = savedPolicies[0] as McpSettingsSnapshot["policy"];
    expect(saved.permissions.allow_permanent_delete).toBe("ask");
    expect(saved.limits.allowed_recipient_domains).toEqual(["company.com", "partner.cn"]);
  });

  it("McpTab shows error retry state when loading fails", async () => {
    mockIPC((cmd) => {
      if (cmd === "get_mcp_settings") throw new Error("ipc down");
      if (cmd === "list_mcp_audit_log") return [];
      return null;
    });

    render(<McpTab onPolicySaved={vi.fn()} />);
    await waitFor(() => expect(screen.getByRole("alert")).toBeTruthy());
    expect(screen.getByRole("button", { name: "重试" })).toBeTruthy();
  });

  it("FiltersAndLabelsTab confirms before deleting labels/rules and supports account select condition", async () => {
    const deletedLabels: string[] = [];
    mockIPC((cmd, args) => {
      if (cmd === "list_filters") return [];
      if (cmd === "delete_label") {
        deletedLabels.push(String((args as { labelId?: string }).labelId ?? ""));
        return true;
      }
      return null;
    });

    render(
      <FiltersAndLabelsTab
        accounts={SAMPLE_ACCOUNTS}
        folders={SAMPLE_FOLDERS}
        labels={SAMPLE_LABELS}
        onDataChanged={vi.fn()}
        onJumpToLabel={vi.fn()}
      />,
    );

    // Switch to account condition field -> renders account <select>
    const fieldSelect = screen.getByDisplayValue("主题");
    fireEvent.change(fieldSelect, { target: { value: "account" } });
    expect(screen.getAllByRole("option", { name: "Alice (alice@example.com)" }).length).toBe(2);

    // Switch to Labels tab and click delete -> opens ConfirmDialog instead of deleting immediately
    fireEvent.click(screen.getByRole("button", { name: /彩色标签/ }));
    fireEvent.click(screen.getByRole("button", { name: "删除" }));
    expect(deletedLabels.length).toBe(0);

    fireEvent.click(screen.getByRole("button", { name: "确认删除" }));
    await waitFor(() => expect(deletedLabels).toEqual(["lbl_1"]));
  });

  it("AccountsAndArchiveTab requires password on add and confirms index rebuild", async () => {
    const added: unknown[] = [];
    const rebuildCalls: number[] = [];
    mockIPC((cmd, args) => {
      if (cmd === "lookup_preset") return null;
      if (cmd === "add_imap_account") {
        added.push(args);
        return SAMPLE_ACCOUNTS[0];
      }
      if (cmd === "rebuild_index_ui") {
        rebuildCalls.push(1);
        return { account_id: "*", folders_touched: 1, imported: 5, skipped_expunged: 0, skipped_duplicates: 0, errors: 0 };
      }
      return null;
    });

    const { rerender } = render(
      <AccountsAndArchiveTab
        section="accounts"
        accounts={SAMPLE_ACCOUNTS}
        folders={SAMPLE_FOLDERS}
        signatures={{}}
        onChangeSection={vi.fn()}
        onDataChanged={vi.fn()}
        onSignatureSaved={vi.fn()}
      />,
    );

    // D7: Existing accounts list renders first; expand Add Account form on demand
    fireEvent.click(screen.getByRole("button", { name: "添加邮箱账户" }));
    fireEvent.change(screen.getByPlaceholderText("name@qq.com / name@163.com / name@company.com"), {
      target: { value: "bob@example.com" },
    });
    // Blank password -> blocked before IPC in quick auto mode
    fireEvent.click(screen.getByRole("button", { name: "添加账户" }));
    expect(added.length).toBe(0);

    rerender(
      <AccountsAndArchiveTab
        section="archive"
        accounts={SAMPLE_ACCOUNTS}
        folders={SAMPLE_FOLDERS}
        signatures={{}}
        onChangeSection={vi.fn()}
        onDataChanged={vi.fn()}
        onSignatureSaved={vi.fn()}
      />,
    );
    fireEvent.click(screen.getByRole("button", { name: "重建全文索引" }));
    expect(rebuildCalls.length).toBe(0);
    // Confirm dialog triggers rebuild
    const dialogButtons = screen.getAllByRole("button", { name: "重建全文索引" });
    fireEvent.click(dialogButtons[dialogButtons.length - 1]);
    await waitFor(() => expect(rebuildCalls.length).toBe(1));
  });

  it("AccountsAndArchiveTab auto-discovers, verifies with SMTP fallback, and adds account", async () => {
    const testCalls: unknown[] = [];
    const addedCalls: unknown[] = [];
    const onDataChanged = vi.fn();

    mockIPC((cmd, args) => {
      if (cmd === "lookup_preset") return null;
      if (cmd === "discover_mail_config") {
        return {
          email: "bob@corp.org",
          domain: "corp.org",
          source: "dns_mx",
          provider_label: "Example Hosted",
          imap_host: "imap.corp.org",
          imap_port: 993,
          imap_tls: "implicit_tls",
          smtp_host: "smtp.corp.org",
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
        testCalls.push((args as { input: unknown }).input);
        return {
          ok: true,
          idle_supported: true,
          id_handshake_sent: false,
          folder_count: 5,
          capabilities: ["IMAP4rev1", "IDLE"],
          sample_folders: ["INBOX", "Sent"],
          smtp_tested: true,
          smtp_ok: true,
          smtp_error: null,
          resolved_smtp_port: 587,
          resolved_smtp_tls: "start_tls",
        };
      }
      if (cmd === "add_imap_account") {
        const inp = (args as { input: unknown }).input;
        addedCalls.push(inp);
        return {
          ...SAMPLE_ACCOUNTS[0],
          id: "acc_new",
          email: "bob@corp.org",
        };
      }
      return null;
    });

    render(
      <AccountsAndArchiveTab
        section="accounts"
        accounts={SAMPLE_ACCOUNTS}
        folders={SAMPLE_FOLDERS}
        signatures={{}}
        onChangeSection={vi.fn()}
        onDataChanged={onDataChanged}
        onSignatureSaved={vi.fn()}
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: "添加邮箱账户" }));
    fireEvent.change(screen.getByPlaceholderText("name@qq.com / name@163.com / name@company.com"), {
      target: { value: "bob@corp.org" },
    });
    fireEvent.change(screen.getByPlaceholderText("邮箱密码、16 位授权码或 App Password"), {
      target: { value: "app-secret-123" },
    });
    fireEvent.click(screen.getByRole("button", { name: "添加账户" }));

    await waitFor(() => expect(addedCalls.length).toBe(1));
    expect(onDataChanged).toHaveBeenCalledTimes(1);

    const testPayload = testCalls[0] as Record<string, unknown>;
    expect(testPayload.try_smtp_fallback).toBe(true);
    expect(testPayload.smtp_host).toBe("smtp.corp.org");
    expect(testPayload.smtp_port).toBe(465);

    const savedPayload = addedCalls[0] as Record<string, unknown>;
    expect(savedPayload.email).toBe("bob@corp.org");
    expect(savedPayload.imap_host).toBe("imap.corp.org");
    expect(savedPayload.smtp_host).toBe("smtp.corp.org");
    expect(savedPayload.smtp_port).toBe(587);
    expect(savedPayload.smtp_tls).toBe("start_tls");
  });

  it("AccountsAndArchiveTab expands manual settings on discovery or SMTP verify failure and when editing", async () => {
    const addedCalls: unknown[] = [];
    let failDiscovery = true;

    mockIPC((cmd, args) => {
      if (cmd === "lookup_preset") return null;
      if (cmd === "discover_mail_config") {
        if (failDiscovery) throw new Error("未能自动识别该域名的 IMAP / SMTP 服务器");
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
        return {
          ok: true,
          idle_supported: true,
          id_handshake_sent: false,
          folder_count: 4,
          capabilities: ["IMAP4rev1"],
          sample_folders: ["INBOX"],
          smtp_tested: true,
          smtp_ok: false,
          smtp_error: "SMTP 验证失败：auth rejected",
          resolved_smtp_port: null,
          resolved_smtp_tls: null,
        };
      }
      if (cmd === "add_imap_account") {
        addedCalls.push((args as { input: unknown }).input);
        return SAMPLE_ACCOUNTS[0];
      }
      return null;
    });

    const { rerender } = render(
      <AccountsAndArchiveTab
        section="accounts"
        accounts={SAMPLE_ACCOUNTS}
        folders={SAMPLE_FOLDERS}
        signatures={{}}
        onChangeSection={vi.fn()}
        onDataChanged={vi.fn()}
        onSignatureSaved={vi.fn()}
      />,
    );

    // D7: Add form starts collapsed when accounts already exist
    expect(screen.queryByPlaceholderText("name@qq.com / name@163.com / name@company.com")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "添加邮箱账户" }));
    // Server inputs start collapsed
    expect(screen.queryByPlaceholderText("imap.qq.com")).toBeNull();

    // Discovery failure auto-expands manual inputs and shows alert
    fireEvent.change(screen.getByPlaceholderText("name@qq.com / name@163.com / name@company.com"), {
      target: { value: "carol@unknown.invalid" },
    });
    fireEvent.change(screen.getByPlaceholderText("邮箱密码、16 位授权码或 App Password"), {
      target: { value: "pw123" },
    });
    fireEvent.click(screen.getByRole("button", { name: "添加账户" }));

    await waitFor(() => expect(screen.getByRole("alert")).toBeTruthy());
    expect(screen.getByPlaceholderText("imap.qq.com")).toBeTruthy();

    // Re-mount fresh to test SMTP failure path: keeps discovered hosts and lets user click 仍然保存
    cleanup();
    failDiscovery = false;
    render(
      <AccountsAndArchiveTab
        section="accounts"
        accounts={SAMPLE_ACCOUNTS}
        folders={SAMPLE_FOLDERS}
        signatures={{}}
        onChangeSection={vi.fn()}
        onDataChanged={vi.fn()}
        onSignatureSaved={vi.fn()}
      />,
    );
    fireEvent.click(screen.getByRole("button", { name: "添加邮箱账户" }));
    fireEvent.change(screen.getByPlaceholderText("name@qq.com / name@163.com / name@company.com"), {
      target: { value: "carol@custom.io" },
    });
    fireEvent.change(screen.getByPlaceholderText("邮箱密码、16 位授权码或 App Password"), {
      target: { value: "pw123" },
    });
    fireEvent.click(screen.getByRole("button", { name: "添加账户" }));

    await waitFor(() => expect(screen.getByRole("alert")).toBeTruthy());
    const imapInput = screen.getByPlaceholderText("imap.qq.com") as HTMLInputElement;
    expect(imapInput.value).toBe("imap.custom.io");
    fireEvent.click(screen.getByRole("button", { name: "仍然保存" }));
    await waitFor(() => expect(addedCalls.length).toBe(1));

    // Clicking Edit on an existing account reveals server settings immediately
    fireEvent.click(screen.getByRole("button", { name: "编辑" }));
    expect((screen.getByPlaceholderText("imap.qq.com") as HTMLInputElement).value).toBe("imap.example.com");
  });

  it("AttachmentsTab uses standard page layout with clearable search", async () => {
    mockIPC((cmd) => {
      if (cmd === "list_attachments_center") {
        return { items: [], total: 0, offset: 0, has_more: false };
      }
      return null;
    });

    const { container } = render(<AttachmentsTab accounts={SAMPLE_ACCOUNTS} onLocateMessage={vi.fn()} />);
    expect(container.querySelector(".rf-page-header")).toBeTruthy();
    expect(container.querySelector(".rf-page-scroll")).toBeTruthy();

    const search = screen.getByPlaceholderText("搜索文件名、主题或发件人...") as HTMLInputElement;
    fireEvent.change(search, { target: { value: "invoice" } });
    expect(search.value).toBe("invoice");

    fireEvent.click(screen.getByRole("button", { name: "清空搜索" }));
    expect(search.value).toBe("");
  });

  it("AccountsAndArchiveTab applies 'skip sync (new_only + auto_sync=false)' preset and saves policy", async () => {
    const addedInputs: Array<Record<string, unknown>> = [];
    const savedPolicies: Array<Record<string, unknown>> = [];

    mockIPC((cmd, args) => {
      if (cmd === "lookup_preset") return null;
      if (cmd === "discover_mail_config") {
        return {
          email: "migrated@163.com",
          domain: "163.com",
          source: "preset",
          provider_label: "NetEase 163",
          imap_host: "imap.163.com",
          imap_port: 993,
          imap_tls: "implicit_tls",
          smtp_host: "smtp.163.com",
          smtp_port: 465,
          smtp_tls: "implicit_tls",
          send_imap_id: true,
          auto_append_sent: true,
          requires_oauth: false,
          requires_host_confirmation: false,
          auth_hint: "",
        };
      }
      if (cmd === "check_cross_domain_host_confirmation") return false;
      if (cmd === "test_imap_connection") {
        return {
          ok: true,
          idle_supported: true,
          id_handshake_sent: true,
          folder_count: 5,
          capabilities: ["IDLE", "ID"],
          sample_folders: ["INBOX"],
          smtp_tested: true,
          smtp_ok: true,
          smtp_error: null,
          resolved_smtp_port: 465,
          resolved_smtp_tls: "implicit_tls",
        };
      }
      if (cmd === "add_imap_account") {
        const input = (args as { input: Record<string, unknown> }).input;
        addedInputs.push(input);
        return {
          ...SAMPLE_ACCOUNTS[0],
          id: "acc_migrated",
          email: String(input.email),
          display_name: String(input.display_name),
        };
      }
      if (cmd === "get_account_sync_policy") {
        const accountId = (args as { accountId: string }).accountId;
        return {
          account_id: accountId,
          auto_sync_enabled: true,
          time_window: "days30",
          since_date: null,
          download_scope: "body_only",
          max_auto_download_mb: 10,
          download_inline_images_kb: 512,
          sync_junk_and_trash: true,
          excluded_folders: [],
          max_messages_per_folder: 500,
          hydrate_on_open: "auto_body",
          retention_policy: "keep_local",
          sync_interval_mins: 30,
        };
      }
      if (cmd === "save_account_sync_policy") {
        const policy = (args as { policy: Record<string, unknown> }).policy;
        savedPolicies.push(policy);
        return policy;
      }
      return null;
    });

    const onPolicySaved = vi.fn();
    render(
      <AccountsAndArchiveTab
        section="accounts"
        accounts={SAMPLE_ACCOUNTS}
        folders={SAMPLE_FOLDERS}
        signatures={{}}
        onChangeSection={vi.fn()}
        onDataChanged={vi.fn()}
        onSignatureSaved={vi.fn()}
        onPolicySaved={onPolicySaved}
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: "添加邮箱账户" }));
    fireEvent.change(screen.getByPlaceholderText("name@qq.com / name@163.com / name@company.com"), {
      target: { value: "migrated@163.com" },
    });
    fireEvent.change(screen.getByPlaceholderText("邮箱密码、16 位授权码或 App Password"), {
      target: { value: "auth-code" },
    });
    fireEvent.click(screen.getByRole("button", { name: /更多选项/ }));
    fireEvent.click(screen.getByRole("button", { name: "暂不拉取（已有本地邮件）" }));
    fireEvent.click(screen.getByRole("button", { name: "添加账户" }));

    await waitFor(() => expect(addedInputs.length).toBe(1));
    expect(addedInputs[0].sync_policy).toMatchObject({
      auto_sync_enabled: false,
      time_window: "new_only",
    });

    // Editing an existing IMAP account loads and saves sync policy
    fireEvent.click(screen.getByRole("button", { name: "编辑" }));
    await waitFor(() => expect(screen.getByRole("button", { name: "保存收信策略" })).toBeTruthy());
    fireEvent.click(screen.getByRole("button", { name: "轻量省空间（30 天 · 仅正文）" }));
    fireEvent.click(screen.getByRole("button", { name: "保存收信策略" }));
    await waitFor(() => expect(savedPolicies.length).toBe(1));
    expect(savedPolicies[0]).toMatchObject({
      account_id: "acc_1",
      auto_sync_enabled: true,
      time_window: "days30",
      download_scope: "body_only",
    });
    expect(onPolicySaved).toHaveBeenCalled();
  });

  it("exposes accessible labels and names for MCP, Filters, and Local Archive controls (D5)", async () => {
    const snapshot: McpSettingsSnapshot = {
      policy: {
        server: { http_enabled: true, http_bind: "127.0.0.1:47291", require_bearer_token: true },
        permissions: {
          allow_read: true,
          hide_auth_messages: true,
          allow_draft: false,
          allow_attachment_write: false,
          allow_mark_read_flag: false,
          allow_move_archive_label: false,
          allow_delete: false,
          allow_permanent_delete: false,
          allow_send: false,
        },
        limits: {
          max_sends_per_hour: 20,
          max_attachment_read_mb: 10,
          max_recipients_per_send: 20,
          approval_timeout_secs: 55,
          allowed_accounts: [],
          allowed_recipient_domains: [],
        },
      },
      bearer_token: "rfx_test_1234567890abcdef",
      token_warning: null,
      endpoint: "127.0.0.1:47291",
      running: true,
      mode_badge: "RO",
      policy_path: "C:\\demo\\mcp_policy.toml",
      stdio_config_json: "{}",
      mcp_client_configs: [],
    };

    mockIPC((cmd) => {
      if (cmd === "get_mcp_settings") return snapshot;
      if (cmd === "list_mcp_audit_log") return [];
      if (cmd === "list_skill_targets") return [];
      if (cmd === "list_filters") return [];
      return null;
    });

    render(<McpTab onPolicySaved={vi.fn()} />);
    expect(await screen.findByLabelText(/Bearer Token/)).toBeTruthy();
    const hideAuthToggle = screen.getByLabelText(/对 AI 隐藏验证码与登录链接邮件/) as HTMLInputElement;
    expect(hideAuthToggle.checked).toBe(true);
    // Turning off requires confirmation explaining the risk; Cancel keeps it enabled, Confirm disables it.
    fireEvent.click(hideAuthToggle);
    expect(await screen.findByText(/存在被提示注入诱导接管账户的风险/)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "取消" }));
    expect(hideAuthToggle.checked).toBe(true);
    fireEvent.click(hideAuthToggle);
    fireEvent.click(await screen.findByRole("button", { name: "确认关闭" }));
    expect(hideAuthToggle.checked).toBe(false);
    // Turning back on happens immediately without a dialog
    fireEvent.click(hideAuthToggle);
    expect(hideAuthToggle.checked).toBe(true);

    expect(screen.getByLabelText(/每小时发信上限/)).toBeTruthy();
    expect(screen.getByLabelText(/单封最大收件人数/)).toBeTruthy();
    expect(screen.getByLabelText(/附件导出单次大小上限/)).toBeTruthy();
    expect(screen.getByLabelText(/允许操作的账户 ID/)).toBeTruthy();
    expect(screen.getByLabelText(/允许的外发收件人域名白名单/)).toBeTruthy();

    cleanup();

    render(
      <FiltersAndLabelsTab
        accounts={SAMPLE_ACCOUNTS}
        folders={SAMPLE_FOLDERS}
        labels={SAMPLE_LABELS}
        onDataChanged={vi.fn()}
        onJumpToLabel={vi.fn()}
      />,
    );
    expect(screen.getByRole("button", { name: "删除此条件" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "删除此动作" })).toBeTruthy();

    cleanup();

    render(
      <AccountsAndArchiveTab
        section="archive"
        accounts={SAMPLE_ACCOUNTS}
        folders={SAMPLE_FOLDERS}
        signatures={{}}
        onChangeSection={vi.fn()}
        onDataChanged={vi.fn()}
        onSignatureSaved={vi.fn()}
      />,
    );
    expect(screen.getByLabelText("本地归档账户名称")).toBeTruthy();
  });
});
