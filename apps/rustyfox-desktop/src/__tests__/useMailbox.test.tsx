import { act, renderHook, waitFor } from "@testing-library/react";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { afterEach, describe, expect, it, vi } from "vitest";
import { toast } from "sonner";
import { mergeHeadMessages, mergeHeadThreads, useMailbox } from "../hooks/useMailbox";
import type { MessageHeader, ThreadSummary } from "../types";

function makeMsg(id: string, dateTs: number, subject = `Subject ${id}`): MessageHeader {
  return {
    id,
    account_id: "acc1",
    folder_id: "fld_inbox",
    imap_uid: Number(id.replace(/\D/g, "")) || 1,
    rfc_message_id: `<${id}@example.com>`,
    in_reply_to: null,
    references: [],
    thread_id: `thr_${id}`,
    subject,
    from_name: "Tester",
    from_addr: "tester@example.com",
    to_addrs: "me@example.com",
    cc_addrs: "",
    date_ts: dateTs,
    snippet: "snippet",
    is_read: false,
    is_starred: false,
    has_attachment: false,
    size_bytes: 512,
    eml_rel_path: `Mail/acc1/INBOX/2026-12/${id}.eml`,
    content_sha256: `sha_${id}`,
    sync_state: "full",
    sender_auth: "unverifiable",
  };
}

function makeThread(tid: string, latestTs: number): ThreadSummary {
  const latest = makeMsg(`m_${tid}`, latestTs);
  return {
    thread_id: tid,
    latest_message: { ...latest, thread_id: tid },
    thread_count: 1,
    unread_count: 1,
    participants: ["Tester"],
    has_attachment: false,
    any_starred: false,
    message_ids: [latest.id],
  };
}

describe("useMailbox refresh preservation & tabDetails eviction", () => {
  afterEach(() => {
    clearMocks();
  });

  it("merges incoming page-1 rows at head without dropping tail pages", () => {
    const prevMsgs = [makeMsg("m3", 300), makeMsg("m2", 200), makeMsg("m1", 100)];
    const incomingMsgs = [makeMsg("m4", 400), { ...makeMsg("m3", 300), is_read: true }];
    const mergedMsgs = mergeHeadMessages(prevMsgs, incomingMsgs);
    expect(mergedMsgs.map((m) => m.id)).toEqual(["m4", "m3", "m2", "m1"]);
    expect(mergedMsgs[1].is_read).toBe(true);

    const prevThreads = [makeThread("t2", 200), makeThread("t1", 100)];
    const incomingThreads = [makeThread("t3", 300), makeThread("t2", 250)];
    const mergedThreads = mergeHeadThreads(prevThreads, incomingThreads);
    expect(mergedThreads.map((t) => t.thread_id)).toEqual(["t3", "t2", "t1"]);
    expect(mergedThreads[1].latest_message.date_ts).toBe(250);
  });

  it("preserves page-2 selection & loaded rows across background refresh, and evicts closed tabDetails", async () => {
    const allRows = Array.from({ length: 120 }, (_, i) => makeMsg(`m_${120 - i}`, 1000 - i));
    let pushArrival = false;

    mockIPC((cmd, args) => {
      switch (cmd) {
        case "get_shell_status":
          return {
            app_name: "RustyFox",
            app_version: "0.0.3",
            arch: "aarch64",
            demo_mode: false,
            data_dir: "C:\\data",
            mica_applied: false,
            mica_status: "solid",
            decorum_status: "ok",
            mcp_endpoint: "127.0.0.1:47291",
            mcp_running: false,
            mcp_mode: "RO",
            policy_path: "C:\\data\\mcp_policy.toml",
          };
        case "list_accounts":
          return [
            {
              id: "acc1",
              kind: "imap",
              email: "me@example.com",
              display_name: "Me",
              imap_host: "imap.example.com",
              imap_port: 993,
              imap_tls: "implicit_tls",
              smtp_host: "smtp.example.com",
              smtp_port: 465,
              smtp_tls: "implicit_tls",
              username: "me@example.com",
              send_imap_id: false,
              auto_append_sent: true,
            },
          ];
        case "list_labels":
          return [];
        case "list_trusted_remote_senders":
          return [];
        case "list_account_signatures":
          return {};
        case "list_signatures":
          return [];
        case "list_folders":
          return [
            {
              id: "fld_inbox",
              account_id: "acc1",
              imap_name: "INBOX",
              display_name: "收件箱",
              role: "inbox",
              uid_validity: 1,
              last_uid: 120,
              unread_count: 10,
            },
          ];
        case "search_messages": {
          const offset = Number((args as { offset?: number }).offset ?? 0);
          const limit = Number((args as { limit?: number }).limit ?? 100);
          const list = pushArrival ? [makeMsg("m_new", 2000), ...allRows] : allRows;
          const items = list.slice(offset, offset + limit);
          return {
            items,
            threads: [],
            total: list.length,
            offset,
            has_more: offset + items.length < list.length,
          };
        }
        case "get_labels_for_messages":
          return {};
        case "get_message_detail": {
          const mid = (args as { messageId?: string; message_id?: string }).messageId ?? (args as { message_id?: string }).message_id ?? "m_1";
          const hdr = makeMsg(mid, 500);
          return {
            header: hdr,
            text_body: `body ${mid}`,
            sanitized_html: `<p>body ${mid}</p>`,
            attachments: [],
            labels: [],
            thread: [],
            reply_to: null,
          };
        }
        default:
          return null;
      }
    });

    let tabId: string | null = "m_tab_1";
    const { result, rerender } = renderHook(
      ({ activeMessageTabId }) =>
        useMailbox({
          activeMessageTabId,
          conversationMode: false,
          mailSort: "date_desc",
        }),
      { initialProps: { activeMessageTabId: tabId as string | null } },
    );

    await waitFor(() => expect(result.current.messages.length).toBe(100));
    await waitFor(() => expect(result.current.tabDetails["m_tab_1"]).toBeDefined());

    // Load page 2 and select a page-2 message (`m_10`).
    await act(async () => {
      await result.current.loadMoreMessages();
    });
    expect(result.current.messages.length).toBe(120);

    act(() => {
      result.current.setSelectedId("m_10");
    });

    // Simulate background push arrival + background refresh.
    pushArrival = true;
    await act(async () => {
      await result.current.refreshMessages({ background: true });
    });

    expect(result.current.selectedId).toBe("m_10");
    expect(result.current.messages[0].id).toBe("m_new");
    expect(result.current.messages.length).toBe(121);
    expect(result.current.messages.some((m) => m.id === "m_10")).toBe(true);

    // Open a second tab, then evict the first tab's cached detail.
    tabId = "m_tab_2";
    rerender({ activeMessageTabId: tabId });
    await waitFor(() => expect(result.current.tabDetails["m_tab_2"]).toBeDefined());

    act(() => {
      result.current.evictTabDetails(["m_tab_1"]);
    });
    expect(result.current.tabDetails["m_tab_1"]).toBeUndefined();
    expect(result.current.tabDetails["m_tab_2"]).toBeDefined();

    // Switching folders/special views must clear checkedIds so bulk actions never hit hidden emails.
    act(() => {
      result.current.toggleCheck("m_10");
    });
    expect(result.current.checkedIds.has("m_10")).toBe(true);
    act(() => {
      result.current.setSpecialView("unread");
    });
    await waitFor(() => expect(result.current.checkedIds.size).toBe(0));
  });

  it("surfaces skipped/failed error count via warning toast when rebuildIndex reports errors", async () => {
    const warnSpy = vi.spyOn(toast, "warning").mockImplementation(() => "");
    const okSpy = vi.spyOn(toast, "success").mockImplementation(() => "");

    mockIPC((cmd) => {
      switch (cmd) {
        case "get_shell_status":
          return {
            app_name: "RustyFox",
            app_version: "0.4.4",
            arch: "aarch64",
            demo_mode: false,
            data_dir: "C:\\data",
            mica_applied: false,
            mica_status: "solid",
            decorum_status: "ok",
            mcp_endpoint: "127.0.0.1:47291",
            mcp_running: false,
            mcp_mode: "RO",
            policy_path: "C:\\data\\mcp_policy.toml",
          };
        case "list_accounts":
        case "list_labels":
        case "list_trusted_remote_senders":
        case "list_signatures":
        case "list_folders":
          return [];
        case "list_account_signatures":
          return {};
        case "search_messages":
          return { items: [], threads: [], total: 0, offset: 0, has_more: false };
        case "rebuild_index_ui":
          return {
            account_id: "",
            folders_touched: 1,
            imported: 5,
            skipped_expunged: 0,
            skipped_duplicates: 0,
            errors: 2,
          };
        default:
          return null;
      }
    });

    const { result } = renderHook(() =>
      useMailbox({
        activeMessageTabId: null,
        conversationMode: false,
        mailSort: "date_desc",
      }),
    );

    await act(async () => {
      await result.current.handleRebuildIndex();
    });

    expect(warnSpy).toHaveBeenCalledTimes(1);
    expect(String(warnSpy.mock.calls[0]?.[0])).toContain("2");
    expect(okSpy).not.toHaveBeenCalled();

    warnSpy.mockRestore();
    okSpy.mockRestore();
  });
});
