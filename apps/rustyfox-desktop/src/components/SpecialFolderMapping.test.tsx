import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi, beforeEach } from "vitest";
import { I18nProvider } from "../i18n";
import { AccountsAndArchiveTab } from "./AccountsAndArchiveTab";
import { api } from "../api";
import type { Account, Folder } from "../types";

const sampleAccount: Account = {
  id: "acc_imap_1",
  kind: "imap",
  email: "tester@example.com",
  display_name: "Tester",
  imap_host: "imap.example.com",
  imap_port: 993,
  imap_tls: "implicit_tls",
  smtp_host: "smtp.example.com",
  smtp_port: 465,
  smtp_tls: "implicit_tls",
  username: "tester@example.com",
  send_imap_id: false,
  auto_append_sent: true,
};

const sampleFolders: Folder[] = [
  {
    id: "fld_inbox",
    account_id: "acc_imap_1",
    imap_name: "INBOX",
    display_name: "INBOX",
    role: "inbox",
    uid_validity: 1,
    last_uid: 10,
    unread_count: 0,
  },
  {
    id: "fld_sent",
    account_id: "acc_imap_1",
    imap_name: "INBOX.Sent Items",
    display_name: "INBOX.Sent Items",
    role: "sent",
    uid_validity: 2,
    last_uid: 5,
    unread_count: 0,
  },
  {
    id: "fld_custom_arch",
    account_id: "acc_imap_1",
    imap_name: "Work/Archive 2026",
    display_name: "Work/Archive 2026",
    role: "custom",
    uid_validity: 3,
    last_uid: 1,
    unread_count: 0,
  },
];

describe("AccountsAndArchiveTab special folder mapping (A4.1)", () => {
  beforeEach(() => {
    vi.restoreAllMocks();
    vi.spyOn(api, "getAccountSyncPolicy").mockResolvedValue({
      account_id: "acc_imap_1",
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
    });
    vi.spyOn(api, "getFolderRoleOverrides").mockResolvedValue([]);
    vi.spyOn(api, "setFolderRoleOverrides").mockImplementation(async (_aid, overrides) => overrides);
  });

  it("renders 5 role dropdowns with Auto-detect default, full paths, duplicate prevention, and saves overrides", async () => {
    const onDataChanged = vi.fn();
    render(
      <I18nProvider locale="zh-CN">
        <AccountsAndArchiveTab
          section="accounts"
          accounts={[sampleAccount]}
          folders={sampleFolders}
          signatures={{}}
          onChangeSection={() => {}}
          onDataChanged={onDataChanged}
          onSignatureSaved={() => {}}
        />
      </I18nProvider>,
    );

    // Click Edit on the IMAP account.
    fireEvent.click(screen.getByRole("button", { name: "编辑" }));

    const section = await screen.findByTestId("special-folder-mapping-section");
    expect(section).toBeTruthy();

    const sentSelect = screen.getByLabelText("已发送") as HTMLSelectElement;
    const draftsSelect = screen.getByLabelText("草稿") as HTMLSelectElement;
    const trashSelect = screen.getByLabelText("已删除") as HTMLSelectElement;
    const junkSelect = screen.getByLabelText("垃圾邮件") as HTMLSelectElement;
    const archiveSelect = screen.getByLabelText("归档") as HTMLSelectElement;

    // Default value for all 5 roles is Auto-detect ("").
    expect(sentSelect.value).toBe("");
    expect(draftsSelect.value).toBe("");
    expect(trashSelect.value).toBe("");
    expect(junkSelect.value).toBe("");
    expect(archiveSelect.value).toBe("");

    // Full path shown and INBOX excluded from options.
    const sentOptionTexts = Array.from(sentSelect.options).map((o) => o.textContent);
    expect(sentOptionTexts).toContain("自动识别");
    expect(sentOptionTexts).toContain("INBOX.Sent Items");
    expect(sentOptionTexts).toContain("Work/Archive 2026");
    expect(sentOptionTexts).not.toContain("INBOX");

    // Assign Work/Archive 2026 to Archive -> it becomes disabled in Sent dropdown.
    fireEvent.change(archiveSelect, { target: { value: "fld_custom_arch" } });
    expect(archiveSelect.value).toBe("fld_custom_arch");
    const archOptInSent = Array.from(sentSelect.options).find((o) => o.value === "fld_custom_arch");
    expect(archOptInSent?.disabled).toBe(true);

    // Assign INBOX.Sent Items to Sent and click Save Mapping.
    fireEvent.change(sentSelect, { target: { value: "fld_sent" } });
    fireEvent.click(screen.getByRole("button", { name: "保存指定" }));

    await waitFor(() => {
      expect(api.setFolderRoleOverrides).toHaveBeenCalledWith("acc_imap_1", [
        { role: "sent", folder_id: "fld_sent" },
        { role: "archive", folder_id: "fld_custom_arch" },
      ]);
      expect(onDataChanged).toHaveBeenCalledTimes(1);
    });
  });
});
