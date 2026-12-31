import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { afterEach, describe, expect, it, vi } from "vitest";
import { AccountsAndArchiveTab } from "../components/AccountsAndArchiveTab";
import { I18nProvider } from "../i18n";
import type { Account, Folder } from "../types";

const eventHandlers = new Map<string, (event: { payload: unknown }) => void>();

vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(async (eventName: string, handler: (event: { payload: unknown }) => void) => {
    eventHandlers.set(eventName, handler);
    return () => {
      eventHandlers.delete(eventName);
    };
  }),
}));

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
const SAMPLE_FOLDERS: Folder[] = [];

describe("Delete Account dialog stages and failure recovery", () => {
  afterEach(() => {
    cleanup();
    clearMocks();
    eventHandlers.clear();
    vi.restoreAllMocks();
  });

  it("shows bilingual stage progress during deletion and preserves default unchecked .eml box", async () => {
    let resolveDelete!: (v: boolean) => void;
    const deleteCalls: Array<{ accountId: string; deleteLocalEmls: boolean }> = [];

    mockIPC((cmd, args) => {
      if (cmd === "list_presets") return [];
      if (cmd === "delete_account") {
        const a = args as { accountId: string; deleteLocalEmls: boolean };
        deleteCalls.push(a);
        return new Promise<boolean>((resolve) => {
          resolveDelete = resolve;
        });
      }
      return null;
    });

    const onDataChanged = vi.fn();
    render(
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

    fireEvent.click(screen.getByTitle("删除账户"));
    const checkbox = screen.getByRole("checkbox") as HTMLInputElement;
    expect(checkbox.checked).toBe(false);

    fireEvent.click(screen.getByRole("button", { name: "确认删除" }));
    await waitFor(() => expect(screen.getByRole("status").textContent).toBe("正在停止同步..."));

    act(() => {
      eventHandlers.get("account-delete-progress")?.({
        payload: { account_id: "acc_1", stage: "deleting_data" },
      });
    });
    await waitFor(() => expect(screen.getByRole("status").textContent).toBe("正在删除本地数据..."));

    act(() => {
      resolveDelete(true);
    });
    await waitFor(() => expect(onDataChanged).toHaveBeenCalledTimes(1));
    expect(deleteCalls).toEqual([{ accountId: "acc_1", deleteLocalEmls: false }]);
  });

  it("unlocks dialog on delete failure in en-US and allows retry or close", async () => {
    let attempts = 0;
    mockIPC((cmd) => {
      if (cmd === "list_presets") return [];
      if (cmd === "delete_account") {
        attempts += 1;
        if (attempts === 1) {
          throw new Error("simulated db lock");
        }
        return true;
      }
      return null;
    });

    const onDataChanged = vi.fn();
    render(
      <I18nProvider locale="en-US">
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

    fireEvent.click(screen.getByTitle("Delete account"));
    const dialog = screen.getByRole("dialog");
    fireEvent.click(within(dialog).getByRole("button", { name: "Delete" }));

    // First attempt fails -> dialog stays open, shows error alert, enables Close and Retry
    await waitFor(() => expect(within(dialog).getByRole("alert").textContent).toContain("simulated db lock"));
    const closeBtn = within(dialog).getByRole("button", { name: "Close" }) as HTMLButtonElement;
    const retryBtn = within(dialog).getByRole("button", { name: "Retry" }) as HTMLButtonElement;
    expect(closeBtn.disabled).toBe(false);
    expect(retryBtn.disabled).toBe(false);

    // Retry succeeds and closes dialog
    fireEvent.click(retryBtn);
    await waitFor(() => expect(onDataChanged).toHaveBeenCalledTimes(1));
    expect(attempts).toBe(2);
  });

  it("allows closing the dialog after a delete failure without getting stuck", async () => {
    mockIPC((cmd) => {
      if (cmd === "list_presets") return [];
      if (cmd === "delete_account") {
        throw new Error("disk error");
      }
      return null;
    });

    render(
      <I18nProvider locale="en-US">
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

    fireEvent.click(screen.getByTitle("Delete account"));
    const dialog = screen.getByRole("dialog");
    fireEvent.click(within(dialog).getByRole("button", { name: "Delete" }));
    await waitFor(() => expect(within(dialog).getByRole("alert").textContent).toContain("disk error"));

    fireEvent.click(within(dialog).getByRole("button", { name: "Close" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });
});
