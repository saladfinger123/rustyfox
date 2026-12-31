import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { toast } from "sonner";
import { api } from "../api";
import { I18nProvider } from "../i18n";
import type { FolderSyncDivergence } from "../types";
import { FolderDivergenceBanner } from "./FolderDivergenceBanner";

const sampleDivergence: FolderSyncDivergence = {
  folder_id: "fld_inbox_1",
  account_id: "acc_1",
  folder_display_name: "INBOX",
  folder_imap_name: "INBOX",
  kind: "server_empty",
  local_synced_count: 42,
  missing_count: 42,
  headers_only_count: 3,
  server_count: 0,
  detected_at: 1_775_000_000,
  updated_at: 1_775_000_120,
};

describe("FolderDivergenceBanner (B2)", () => {
  beforeEach(() => {
    vi.restoreAllMocks();
  });

  afterEach(() => {
    cleanup();
  });

  it("renders non-modal banner with missing count, 30-day quarantine note, and 3 equal-weight options without pre-selection", () => {
    render(
      <I18nProvider locale="zh-CN">
        <FolderDivergenceBanner divergence={sampleDivergence} onResolved={() => {}} />
      </I18nProvider>,
    );

    expect(screen.getByTestId("folder-divergence-banner")).toBeTruthy();
    expect(screen.getByText(/服务器上少了 42 封，本地仍保留/)).toBeTruthy();
    expect(screen.getByText(/本机隔离文件夹/)).toBeTruthy();
    expect(screen.getByText(/30 天/)).toBeTruthy();
    expect(screen.getByText(/手动取回 \.eml/)).toBeTruthy();
    expect(screen.getByTestId("divergence-headers-only-warn").textContent).toContain("3");
    expect(screen.getByText(/只读本地存档/)).toBeTruthy();

    const acceptBtn = screen.getByRole("button", { name: "以线上为准" });
    const keepBtn = screen.getByRole("button", { name: "保留本地" });
    const mergeBtn = screen.getByRole("button", { name: "合并补传" });
    // Equal-weight secondary buttons — no pre-selected primary default
    expect(acceptBtn.className).toContain("rf-btn-secondary");
    expect(keepBtn.className).toContain("rf-btn-secondary");
    expect(mergeBtn.className).toContain("rf-btn-secondary");
    expect(screen.queryByTestId("divergence-merge-confirm")).toBeNull();
  });

  it("shows merge preview confirmation with uploadable count, size, and headers_only count before executing merge_upload", async () => {
    const previewSpy = vi.spyOn(api, "previewDivergenceMerge").mockResolvedValue({
      folder_id: "fld_inbox_1",
      total_missing_count: 42,
      uploadable_count: 39,
      uploadable_bytes: 18_432_000,
      headers_only_count: 3,
    });
    const resolveSpy = vi.spyOn(api, "resolveFolderSyncDivergence").mockResolvedValue({
      folder_id: "fld_inbox_1",
      action: "merge_upload",
      resolved: true,
      processed_count: 39,
      skipped_headers_only_count: 3,
      deduplicated_count: 0,
      remaining_count: 0,
      quarantine_retention_days: 30,
      archive_account_id: null,
      archive_folder_id: null,
      stopped_reason: null,
    });
    const onResolved = vi.fn();

    render(
      <I18nProvider locale="zh-CN">
        <FolderDivergenceBanner divergence={sampleDivergence} onResolved={onResolved} />
      </I18nProvider>,
    );

    fireEvent.click(screen.getByRole("button", { name: "合并补传" }));

    await waitFor(() => {
      expect(screen.getByTestId("divergence-merge-confirm")).toBeTruthy();
    });
    expect(previewSpy).toHaveBeenCalledWith("fld_inbox_1");
    expect(resolveSpy).not.toHaveBeenCalled();
    const confirmText = screen.getByTestId("divergence-merge-confirm").textContent ?? "";
    expect(confirmText).toContain("39 封");
    expect(confirmText).toContain("17.6 MB");
    expect(confirmText).toContain("3 封");

    fireEvent.click(screen.getByRole("button", { name: "确认开始补传" }));

    await waitFor(() => {
      expect(resolveSpy).toHaveBeenCalledWith("fld_inbox_1", "merge_upload");
      expect(onResolved).toHaveBeenCalledTimes(1);
    });
  });

  it("executes accept_server and keep_local_archive directly and renders partial-stop notice when upload stops early", async () => {
    const resolveSpy = vi
      .spyOn(api, "resolveFolderSyncDivergence")
      .mockResolvedValueOnce({
        folder_id: "fld_inbox_1",
        action: "accept_server",
        resolved: true,
        processed_count: 42,
        skipped_headers_only_count: 0,
        deduplicated_count: 0,
        remaining_count: 0,
        quarantine_retention_days: 30,
        archive_account_id: null,
        archive_folder_id: null,
        stopped_reason: null,
      })
      .mockResolvedValueOnce({
        folder_id: "fld_inbox_1",
        action: "keep_local_archive",
        resolved: true,
        processed_count: 42,
        skipped_headers_only_count: 0,
        deduplicated_count: 0,
        remaining_count: 0,
        quarantine_retention_days: 30,
        archive_account_id: "local_preserved_archive",
        archive_folder_id: "local_preserved_fld",
        stopped_reason: null,
      })
      .mockResolvedValueOnce({
        folder_id: "fld_inbox_1",
        action: "merge_upload",
        resolved: false,
        processed_count: 10,
        skipped_headers_only_count: 0,
        deduplicated_count: 0,
        remaining_count: 32,
        quarantine_retention_days: 30,
        archive_account_id: null,
        archive_folder_id: null,
        stopped_reason: "OVERQUOTA mailbox full",
      });
    vi.spyOn(api, "previewDivergenceMerge").mockResolvedValue({
      folder_id: "fld_inbox_1",
      total_missing_count: 42,
      uploadable_count: 42,
      uploadable_bytes: 1_048_576,
      headers_only_count: 0,
    });
    const onResolved = vi.fn();

    const toastSuccessSpy = vi.spyOn(toast, "success");
    const openQuarantineSpy = vi.spyOn(api, "openQuarantineDir").mockResolvedValue(undefined);

    render(
      <I18nProvider locale="zh-CN">
        <FolderDivergenceBanner divergence={sampleDivergence} onResolved={onResolved} />
      </I18nProvider>,
    );

    fireEvent.click(screen.getByRole("button", { name: "以线上为准" }));
    await waitFor(() => {
      expect(resolveSpy).toHaveBeenCalledWith("fld_inbox_1", "accept_server");
    });
    // R8: Completion toast exposes "打开文件夹" action wired to api.openQuarantineDir
    const acceptCall = toastSuccessSpy.mock.calls[0];
    expect(String(acceptCall?.[0] ?? "")).toContain("隔离文件夹");
    const actionObj = (acceptCall?.[1] as { action?: { label: string; onClick: () => void } } | undefined)?.action;
    expect(actionObj?.label).toBe("打开文件夹");
    actionObj?.onClick();
    expect(openQuarantineSpy).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getByRole("button", { name: "保留本地" }));
    await waitFor(() => {
      expect(resolveSpy).toHaveBeenCalledWith("fld_inbox_1", "keep_local_archive");
    });

    fireEvent.click(screen.getByRole("button", { name: "合并补传" }));
    await waitFor(() => {
      expect(screen.getByTestId("divergence-merge-confirm")).toBeTruthy();
    });
    fireEvent.click(screen.getByRole("button", { name: "确认开始补传" }));
    await waitFor(() => {
      const alertText = screen.getByRole("alert").textContent ?? "";
      expect(alertText).toContain("10");
      expect(alertText).toContain("32");
      expect(alertText).toContain("OVERQUOTA");
    });
  });

  it("renders vanished-folder wording in en-US", () => {
    render(
      <I18nProvider locale="en-US">
        <FolderDivergenceBanner
          divergence={{ ...sampleDivergence, kind: "folder_vanished", missing_count: 15 }}
          onResolved={() => {}}
        />
      </I18nProvider>,
    );

    expect(screen.getByText(/This folder is missing on the server/i)).toBeTruthy();
    expect(screen.getByText(/15 local message\(s\) are still kept/i)).toBeTruthy();
    expect(screen.getByText(/local Quarantine folder/i)).toBeTruthy();
    expect(screen.getByTestId("divergence-headers-only-warn").textContent).toMatch(/3 message\(s\) have headers only/i);
    expect(screen.getByRole("button", { name: "Use Server" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Keep Local" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Merge & Upload" })).toBeTruthy();
  });
});
