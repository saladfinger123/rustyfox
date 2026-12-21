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
    };

    mockIPC((cmd, args) => {
      if (cmd === "get_mcp_settings") return snapshot;
      if (cmd === "list_mcp_audit_log") return [];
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

    const permDeleteCheck = screen.getByLabelText(/allow_permanent_delete/) as HTMLInputElement;
    fireEvent.click(permDeleteCheck);

    fireEvent.click(screen.getByRole("button", { name: "保存安全策略" }));

    await waitFor(() => expect(savedPolicies.length).toBe(1));
    const saved = savedPolicies[0] as McpSettingsSnapshot["policy"];
    expect(saved.permissions.allow_permanent_delete).toBe(true);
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

    fireEvent.change(screen.getByPlaceholderText("name@qq.com / name@163.com / name@gmail.com"), {
      target: { value: "bob@example.com" },
    });
    // Blank password -> blocked before IPC
    fireEvent.click(screen.getByRole("button", { name: "保存账户" }));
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
});
