import { beforeEach, describe, expect, it } from "vitest";
import { api } from "../api";

describe("preview API conversation mode, sorting & settings persistence", () => {
  beforeEach(() => {
    localStorage.clear();
  });

  it("groups preview messages into conversation threads and preserves sorting", async () => {
    const singlePage = await api.searchMessages({
      query: "",
      specialView: "all",
      sortBy: "date_desc",
      groupByThread: false,
      limit: 50,
      offset: 0,
    });
    expect(singlePage.items.length).toBeGreaterThan(0);

    const threadPage = await api.searchMessages({
      query: "",
      specialView: "all",
      sortBy: "date_desc",
      groupByThread: true,
      limit: 50,
      offset: 0,
    });
    expect(threadPage.threads.length).toBeGreaterThan(0);
    expect(threadPage.threads.length).toBeLessThanOrEqual(singlePage.items.length);
    for (const t of threadPage.threads) {
      expect(t.thread_count).toBe(t.message_ids.length);
      expect(t.message_ids).toContain(t.latest_message.id);
    }

    const sizePage = await api.searchMessages({
      query: "",
      specialView: "all",
      sortBy: "size_desc",
      groupByThread: false,
      limit: 50,
      offset: 0,
    });
    for (let i = 1; i < sizePage.items.length; i += 1) {
      expect(sizePage.items[i - 1].size_bytes).toBeGreaterThanOrEqual(sizePage.items[i].size_bytes);
    }
  });

  it("returns attachments center items and supports contact suggestions in preview mode", async () => {
    const attPage = await api.listAttachmentsCenter({ query: "", kind: "all", limit: 50, offset: 0 });
    expect(attPage.total).toBeGreaterThanOrEqual(attPage.items.length);

    const suggestions = await api.suggestContacts("", 10);
    expect(Array.isArray(suggestions)).toBe(true);
    expect(suggestions.length).toBeGreaterThan(0);
  });
});
