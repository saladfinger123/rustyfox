import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ContactsTab } from "../components/ContactsTab";

describe("ContactsTab", () => {
  afterEach(() => {
    cleanup();
    clearMocks();
    vi.restoreAllMocks();
  });

  it("renders canonical page layout classes and filters contacts by search and group", async () => {
    mockIPC((cmd) => {
      if (cmd === "list_contacts") {
        return [
          {
            id: "c1",
            display_name: "周明 · 财务部",
            email: "finance@partner.cn",
            group_name: "合作伙伴",
            notes: "Q3 发票对接人",
            frequency: 6,
            last_used_at: 1797750000,
            created_at: 1797740000,
          },
          {
            id: "c2",
            display_name: "林清 · 运营",
            email: "ops@internal.cn",
            group_name: "内部",
            notes: "",
            frequency: 2,
            last_used_at: 1797745000,
            created_at: 1797740000,
          },
        ];
      }
      return null;
    });

    const onComposeTo = vi.fn();
    const { container } = render(<ContactsTab onComposeTo={onComposeTo} />);

    expect(container.querySelector(".rf-page-tab")).toBeTruthy();
    expect(container.querySelector(".rf-page-header")).toBeTruthy();
    expect(container.querySelector(".rf-page-scroll")).toBeTruthy();
    expect(container.querySelector(".rf-search-bar")).toBeTruthy();
    expect(container.querySelector(".rf-page-shell")).toBeNull();
    expect(container.querySelector(".rf-page-body")).toBeNull();
    expect(container.querySelector(".rf-chip-btn")).toBeNull();

    await waitFor(() => {
      expect(screen.getByText("周明 · 财务部")).toBeTruthy();
      expect(screen.getByText("林清 · 运营")).toBeTruthy();
    });

    fireEvent.click(screen.getByRole("button", { name: "合作伙伴 (1)" }));
    expect(screen.getByText("周明 · 财务部")).toBeTruthy();
    expect(screen.queryByText("林清 · 运营")).toBeNull();

    fireEvent.click(screen.getByRole("button", { name: /全部/ }));
    const searchInput = screen.getByPlaceholderText(/搜索/);
    fireEvent.change(searchInput, { target: { value: "ops@" } });
    expect(screen.queryByText("周明 · 财务部")).toBeNull();
    expect(screen.getByText("林清 · 运营")).toBeTruthy();
  });

  it("blocks silently overwriting another contact on duplicate email", async () => {
    const upsertCalls: unknown[] = [];
    mockIPC((cmd, args) => {
      if (cmd === "list_contacts") {
        return [
          {
            id: "c1",
            display_name: "周明 · 财务部",
            email: "finance@partner.cn",
            group_name: "合作伙伴",
            notes: "",
            frequency: 6,
            last_used_at: 1797750000,
            created_at: 1797740000,
          },
        ];
      }
      if (cmd === "upsert_contact") {
        upsertCalls.push(args);
        return args;
      }
      return null;
    });

    render(<ContactsTab onComposeTo={vi.fn()} />);
    await waitFor(() => expect(screen.getByText("周明 · 财务部")).toBeTruthy());

    // D7: Add contact form starts collapsed when list is displayed; expand on demand
    expect(screen.queryByPlaceholderText("name@example.com")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "新增联系人" }));

    fireEvent.change(screen.getByPlaceholderText("name@example.com"), {
      target: { value: "finance@partner.cn" },
    });
    fireEvent.click(screen.getByRole("button", { name: "添加联系人" }));

    expect(upsertCalls.length).toBe(0);
  });
});
