import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { CommandPalette, compilePaletteQuery } from "../components/CommandPalette";
import { MailList } from "../components/MailList";
import { SearchFilterPopover } from "../components/SearchFilterPopover";
import { Sidebar } from "../components/Sidebar";
import { StackedThreadCard } from "../components/StackedThreadCard";
import { I18nProvider, translate } from "../i18n";
import type {
  Account,
  Folder,
  LabelWithCounts,
  MessageHeader,
  SavedSearch,
  SearchFilterDraft,
  SearchLocalCoverage,
  SearchMatchContext,
  SearchWarning,
  ThreadItem,
  ThreadSummary,
} from "../types";
import { extractHighlightTerms, splitHighlightSegments } from "../utils/mail";
import {
  EMPTY_SEARCH_FILTER_DRAFT,
  buildActiveFilterChips,
  computeVisibleExtraChipCount,
  countStructuredFilters,
  formatSearchWarningMessage,
  isHalfTypedSearchInput,
} from "../utils/searchUi";

vi.mock("@tanstack/react-virtual", () => ({
  useVirtualizer: ({ count, estimateSize }: { count: number; estimateSize: (i: number) => number }) => {
    let start = 0;
    const items = Array.from({ length: count }, (_, index) => {
      const size = estimateSize(index);
      const item = { key: index, index, start, size, end: start + size, lane: 0 };
      start += size;
      return item;
    });
    return {
      getVirtualItems: () => items,
      getTotalSize: () => start,
      scrollToIndex: vi.fn(),
      measure: vi.fn(),
    };
  },
}));

const ACCOUNTS: Account[] = [
  {
    id: "acc_1",
    kind: "imap",
    email: "alice@example.com",
    display_name: "Alice Work",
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

const FOLDERS: Folder[] = [
  {
    id: "fld_inbox",
    account_id: "acc_1",
    imap_name: "INBOX",
    display_name: "收件箱",
    role: "inbox",
    uid_validity: 1,
    last_uid: 10,
    unread_count: 2,
  },
  {
    id: "fld_proj",
    account_id: "acc_1",
    imap_name: "Projects",
    display_name: "项目归档",
    role: "custom",
    uid_validity: 1,
    last_uid: 5,
    unread_count: 0,
  },
];

const LABELS: LabelWithCounts[] = [
  { id: "lbl_1", name: "财务发票", color: "#d97706", total_count: 3, unread_count: 1 },
];

function makeMsg(overrides: Partial<MessageHeader> & { id: string }): MessageHeader {
  return {
    account_id: "acc_1",
    folder_id: "fld_inbox",
    imap_uid: 1,
    rfc_message_id: `<${overrides.id}@example.com>`,
    in_reply_to: null,
    references: [],
    thread_id: `thr_${overrides.id}`,
    subject: `Subject ${overrides.id}`,
    from_name: "周明",
    from_addr: "finance@partner.cn",
    to_addrs: "alice@example.com",
    cc_addrs: "",
    date_ts: 1797758000,
    snippet: "默认摘要",
    is_read: false,
    is_starred: false,
    has_attachment: false,
    size_bytes: 2048,
    eml_rel_path: `Mail/acc_1/INBOX/2026-12/${overrides.id}.eml`,
    content_sha256: `sha_${overrides.id}`,
    sync_state: "full",
    sender_auth: "unverifiable",
    ...overrides,
  };
}

describe("Stage 2 search UI (A-H)", () => {
  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  it("A: filter panel keeps extra fields collapsed by default, expands More conditions, and applies structured filters", async () => {
    const onApply = vi.fn();
    const onClose = vi.fn();
    render(
      <I18nProvider locale="zh-CN">
        <SearchFilterPopover
          open
          currentQuery=""
          currentScope="folder"
          activeAccountId="acc_1"
          activeFolderId="fld_inbox"
          accounts={ACCOUNTS}
          foldersByAccount={{ acc_1: FOLDERS }}
          labels={LABELS}
          savedSearches={[]}
          onClose={onClose}
          onApply={onApply}
          onSavePreset={vi.fn(async () => null)}
          onRenamePreset={vi.fn(async () => {})}
          onDeletePreset={vi.fn(async () => {})}
        />
      </I18nProvider>,
    );

    // Core fields visible; extra fields collapsed
    expect(screen.getByPlaceholderText("姓名或邮箱地址")).toBeTruthy();
    expect(screen.queryByPlaceholderText("抄送人姓名或邮箱")).toBeNull();

    // Expand "更多条件"
    fireEvent.click(screen.getByRole("button", { name: /更多条件/ }));
    expect(screen.getByPlaceholderText("抄送人姓名或邮箱")).toBeTruthy();
    expect(screen.getByPlaceholderText("例如 报价单 或 Datasheet")).toBeTruthy();

    // Fill from, cc, recent 7d, PDF filetype, filename, and submit
    fireEvent.change(screen.getByPlaceholderText("姓名或邮箱地址"), { target: { value: "周明" } });
    fireEvent.change(screen.getByPlaceholderText("抄送人姓名或邮箱"), { target: { value: "carol" } });
    fireEvent.click(screen.getByRole("radio", { name: "最近 7 天" }));
    fireEvent.click(screen.getByRole("button", { name: "PDF" }));
    fireEvent.change(screen.getByPlaceholderText("例如 报价单 或 Datasheet"), { target: { value: "发票" } });

    fireEvent.click(screen.getByRole("button", { name: "应用筛选" }));

    await waitFor(() => expect(onApply).toHaveBeenCalledTimes(1));
    const applied = onApply.mock.calls[0][0];
    expect(applied.query).toContain("from:周明");
    expect(applied.query).toContain("cc:carol");
    expect(applied.query).toContain("after:7d");
    expect(applied.query).toContain("filetype:pdf");
    expect(applied.query).toContain("filename:发票");
    expect(applied.scope).toBe("folder");
    expect(applied.folderId).toBe("fld_inbox");
    expect(onClose).toHaveBeenCalled();
  });

  it("B: condition chips synchronize with quick toggles without duplicating unread/starred/attachment", () => {
    const t = (key: Parameters<typeof translate>[1], vars?: Record<string, string | number>) =>
      translate("zh-CN", key, vars);
    const draft: SearchFilterDraft = {
      ...EMPTY_SEARCH_FILTER_DRAFT,
      from: ["周明"],
      cc: ["carol"],
      after: "7d",
      filetypes: ["pdf"],
      is_unread: true,
      is_starred: true,
      has_attachment: true,
    };

    const chips = buildActiveFilterChips(draft, t);
    const labels = chips.map((c) => c.label);
    expect(labels).toContain("发件人：周明");
    expect(labels).toContain("抄送：carol");
    expect(labels).toContain("最近 7 天");
    expect(labels).toContain("附件：PDF");
    // Quick toggle pills own unread/starred/attachment when true; chips must not duplicate them
    expect(labels.some((l) => l.includes("未读") || l.includes("星标") || l.includes("含附件"))).toBe(false);

    // Removing the "cc" chip produces updated draft without cc while keeping other fields
    const ccChip = chips.find((c) => c.label === "抄送：carol")!;
    const nextDraft = ccChip.removeFromDraft(draft);
    expect(nextDraft.cc).toEqual([]);
    expect(nextDraft.from).toEqual(["周明"]);
    expect(nextDraft.is_unread).toBe(true);
  });

  it("C: saved preset with deleted folder does NOT silently widen to All Mail and prompts explicit choice", async () => {
    const onApply = vi.fn();
    const onSavePreset = vi.fn(async () => null);
    const onDeletePreset = vi.fn(async () => {});
    const brokenPreset: SavedSearch = {
      id: "saved_broken",
      name: "旧项目图纸",
      query: "QX-042 filetype:pdf",
      account_id: "acc_1",
      folder_id: "deleted_fld_99",
      account_label: "Alice Work",
      folder_label: "2024 旧项目",
      scope_status: "missing_folder",
      sort_order: 0,
      created_at: 1700000000,
      updated_at: 1700000000,
    };
    const validPreset: SavedSearch = {
      id: "saved_valid",
      name: "近7天发票",
      query: "after:7d 发票",
      account_id: null,
      folder_id: null,
      account_label: "",
      folder_label: "",
      scope_status: "valid",
      sort_order: 1,
      created_at: 1700000001,
      updated_at: 1700000001,
    };

    render(
      <I18nProvider locale="zh-CN">
        <SearchFilterPopover
          open
          currentQuery=""
          currentScope="folder"
          activeAccountId="acc_1"
          activeFolderId="fld_inbox"
          accounts={ACCOUNTS}
          foldersByAccount={{ acc_1: FOLDERS }}
          labels={LABELS}
          savedSearches={[brokenPreset, validPreset]}
          onClose={vi.fn()}
          onApply={onApply}
          onSavePreset={onSavePreset}
          onRenamePreset={vi.fn(async () => {})}
          onDeletePreset={onDeletePreset}
        />
      </I18nProvider>,
    );

    // Click broken preset pill -> must NOT call onApply silently
    fireEvent.click(screen.getByText("旧项目图纸"));
    expect(onApply).not.toHaveBeenCalled();
    expect(screen.getByRole("alert").textContent).toContain("2024 旧项目");

    // User explicitly chooses "本次在全部邮件中搜索"
    fireEvent.click(screen.getByRole("button", { name: "本次在全部邮件中搜索" }));
    expect(onApply).toHaveBeenCalledWith({
      query: "QX-042 filetype:pdf",
      scope: "all",
      accountId: null,
      folderId: null,
    });

    // Clicking a valid preset applies immediately
    fireEvent.click(screen.getByText("近7天发票"));
    expect(onApply).toHaveBeenLastCalledWith({
      query: "after:7d 发票",
      scope: "all",
      accountId: null,
      folderId: null,
    });
  });

  it("D: plain-language warnings never expose internal codes and suppress mid-typing/IME flashes", () => {
    const t = (key: Parameters<typeof translate>[1], vars?: Record<string, string | number>) =>
      translate("zh-CN", key, vars);

    expect(isHalfTypedSearchInput("from:")).toBe(true);
    expect(isHalfTypedSearchInput("after:2026-")).toBe(true);
    expect(isHalfTypedSearchInput("after:7")).toBe(true);
    expect(isHalfTypedSearchInput("larger:5.")).toBe(true);
    expect(isHalfTypedSearchInput("after:7d")).toBe(false);
    expect(isHalfTypedSearchInput("after:2026-13-40")).toBe(false);

    const invalidDateWarn: SearchWarning = {
      kind: "invalid_value",
      raw: "after:2026-13-40",
      operator: "after",
      value: "2026-13-40",
    };
    const msgDate = formatSearchWarningMessage(invalidDateWarn, t);
    expect(msgDate).toContain("after:2026-13-40");
    expect(msgDate).not.toContain("invalid_value");

    const unsupportedWarn: SearchWarning = {
      kind: "unsupported_operator",
      raw: "bcc:carol",
      operator: "bcc",
      value: "carol",
    };
    const msgUnsup = formatSearchWarningMessage(unsupportedWarn, t);
    expect(msgUnsup).toContain("bcc:carol");
    expect(msgUnsup).not.toContain("unsupported_operator");
  });

  it("E & F & G: MailList shows search-all button on scoped empty search, local coverage reasons, hit excerpt + CC badge, and conversation matched-message jump", () => {
    const onChangeSearchScope = vi.fn();
    const onSelectRow = vi.fn();
    const onOpenMessageTab = vi.fn();
    const coverage: SearchLocalCoverage = {
      may_be_incomplete: true,
      has_imap_accounts: true,
      reasons: ["headers_only_messages", "time_window_limited", "incomplete_folder_sync"],
      headers_only_count: 2,
      incomplete_folder_count: 1,
      limited_time_window: "days30",
    };

    const baseProps = {
      viewKey: "v1",
      loadedViewKey: "v1",
      motionMode: "off" as const,
      listMotionIntent: null,
      hasActiveFilter: true,
      hasAccounts: true,
      onClearFilters: vi.fn(),
      activeFolderLabel: "收件箱",
      isInboxView: true,
      isDraftsView: false,
      density: "comfortable" as const,
      conversationMode: false,
      mailSort: "date_desc" as const,
      searchInput: "notfound_xyz",
      searchQuery: "notfound_xyz",
      searchScope: "folder" as const,
      searchComposing: false,
      searchCommitted: true,
      searchWarnings: [] as SearchWarning[],
      parsedSearchDraft: { ...EMPTY_SEARCH_FILTER_DRAFT, keywords: ["notfound_xyz"] },
      matchContexts: {} as Record<string, SearchMatchContext>,
      threadMatchContexts: {} as Record<string, SearchMatchContext>,
      localCoverage: coverage,
      canScopeFolder: true,
      canScopeAccount: true,
      scopeFolderLabel: "收件箱",
      scopeAccountLabel: "Alice Work",
      onChangeSearchScope,
      onApplyFilterDraft: vi.fn(),
      onOpenMoveTo: vi.fn(),
      messages: [] as MessageHeader[],
      threads: [] as ThreadSummary[],
      totalMessages: 0,
      hasMoreMessages: false,
      loadingMessages: false,
      messagesError: null,
      loadingMore: false,
      loadMoreFailed: false,
      canLoadOlder: false,
      loadingOlder: false,
      drafts: [],
      labels: LABELS,
      labelsByMsg: {},
      selectedId: null,
      checkedIds: new Set<string>(),
      allMatchingSelected: false,
      listItems: [] as { key: string; ids: string[] }[],
      bulkLabelMenuOpen: false,
      scrollToIndexRef: { current: null },
      onToggleConversationMode: vi.fn(),
      onSetMailSort: vi.fn(),
      onToggleOperatorChip: vi.fn(),
      onToggleBulkLabelMenu: vi.fn(),
      onCloseBulkLabelMenu: vi.fn(),
      onToggleLabel: vi.fn(),
      onMoveRole: vi.fn(),
      onBulkSetFlags: vi.fn(),
      onBulkQueryAction: vi.fn(),
      onClearChecked: vi.fn(),
      onSetCheckedIds: vi.fn(),
      onToggleCheck: vi.fn(),
      onSelectRow,
      onToggleRowSelection: vi.fn(),
      onRangeSelectRow: vi.fn(),
      onMoveActiveByDelta: vi.fn(),
      onMoveActiveToEdge: vi.fn(),
      onSelectAllLoaded: vi.fn(),
      onSelectAllMatching: vi.fn(),
      onSelectMessage: vi.fn(),
      onOpenMessageTab,
      onOpenMailContextMenu: vi.fn(),
      onToggleStar: vi.fn(),
      onOpenCompose: vi.fn(),
      onOpenDraft: vi.fn(),
      onOpenSingletonTab: vi.fn(),
      onDeleteDraft: vi.fn(),
      onDragStartMessages: vi.fn(),
      onDragEndMessages: vi.fn(),
      onLoadMore: vi.fn(async () => {}),
      onLoadOlder: undefined,
      onRetryMessages: vi.fn(async () => {}),
    };

    const { rerender } = render(
      <I18nProvider locale="zh-CN">
        <MailList {...baseProps} />
      </I18nProvider>,
    );

    // E: Empty result in folder scope offers "搜索全部邮件"
    const searchAllBtn = screen.getByRole("button", { name: "搜索全部邮件" });
    fireEvent.click(searchAllBtn);
    expect(onChangeSearchScope).toHaveBeenCalledWith("all");

    // F: Restrained local coverage footer expands concrete reasons on click
    const covToggle = screen.getByRole("button", { name: /查看本机搜索范围说明/ });
    expect(covToggle).toBeTruthy();
    fireEvent.click(covToggle);
    expect(screen.getAllByText(/仅下载了邮件头/).length).toBeGreaterThan(0);
    expect(screen.getAllByText(/同步窗口仅含最近 30 天/).length).toBeGreaterThan(0);

    // G (single message): CC match badge & code highlight boundary
    const terms = extractHighlightTerms("QX042");
    const segs = splitHighlightSegments("编号 QX-042 合格，QX-0420 不应误亮", terms);
    expect(segs.filter((s) => s.match).map((s) => s.text)).toEqual(["QX-042"]);

    const mCc = makeMsg({ id: "m_cc", subject: "季度对账", cc_addrs: "carol@partner.cn" });
    rerender(
      <I18nProvider locale="zh-CN">
        <MailList
          {...baseProps}
          searchInput="carol"
          searchQuery="carol"
          searchScope="all"
          messages={[mCc]}
          totalMessages={1}
          listItems={[{ key: "m_cc", ids: ["m_cc"] }]}
          matchContexts={{
            m_cc: {
              matched_field: "cc",
              matched_fields: ["cc"],
              excerpt: "carol@partner.cn",
              matched_message_id: "m_cc",
            },
          }}
        />
      </I18nProvider>,
    );
    expect(screen.getByText("抄送命中")).toBeTruthy();

    // G (conversation mode): earlier message in thread matched -> shows "第 1/2 封命中", highlights QX-042, and clicks into m_old
    const mOld = makeMsg({ id: "m_old", thread_id: "thr_1", subject: "压降复核", date_ts: 1000 });
    const mNew = makeMsg({ id: "m_new", thread_id: "thr_1", subject: "回复：压降复核", date_ts: 2000 });
    const thread: ThreadSummary = {
      thread_id: "thr_1",
      latest_message: mNew,
      thread_count: 2,
      unread_count: 1,
      participants: ["周明", "林华"],
      has_attachment: false,
      any_starred: false,
      message_ids: ["m_old", "m_new"],
    };

    rerender(
      <I18nProvider locale="zh-CN">
        <MailList
          {...baseProps}
          conversationMode
          searchInput="QX042"
          searchQuery="QX042"
          searchScope="all"
          threads={[thread]}
          totalMessages={1}
          listItems={[{ key: "m_old", ids: ["m_old", "m_new"] }]}
          threadMatchContexts={{
            thr_1: {
              matched_field: "body",
              matched_fields: ["body"],
              excerpt: "附 QX-042 压降复核记录",
              matched_message_id: "m_old",
            },
          }}
        />
      </I18nProvider>,
    );

    expect(screen.getByText("第 1/2 封命中")).toBeTruthy();
    expect(screen.getByText("QX-042")).toBeTruthy();
    fireEvent.click(screen.getByText("第 1/2 封命中"));
    expect(onSelectRow).toHaveBeenCalledWith(0);
    fireEvent.doubleClick(screen.getByText("第 1/2 封命中"));
    expect(onOpenMessageTab).toHaveBeenCalledWith("m_old", mNew.subject);

    // StackedThreadCard marks matched card with "命中此封"
    const cardItem: ThreadItem = {
      header: mOld,
      reply_to: null,
      text_body: "附 QX-042 压降复核记录",
      sanitized_html: null,
      attachments: [],
      body_loaded: true,
      warnings: [],
    };
    render(
      <I18nProvider locale="zh-CN">
        <StackedThreadCard
          item={cardItem}
          expanded
          isCurrent
          isSearchMatch
          fontSize={14}
          darkPaper={false}
          collapseQuotes
          highlightTerms={["QX042"]}
          strokeW={1.65}
          accounts={ACCOUNTS}
          folders={FOLDERS}
          trustedSenders={[]}
          shouldLoadRemote={false}
          loadingRemote={false}
          resolvedImages={{}}
          onToggleExpand={vi.fn()}
          onRetryLoad={vi.fn()}
          onReplyItem={vi.fn()}
          onMailto={vi.fn()}
          onTrustSender={vi.fn(async () => {})}
          onExportEml={vi.fn()}
          onPreviewAttachment={vi.fn()}
          onBindIframeEvents={vi.fn()}
        />
      </I18nProvider>,
    );
    expect(screen.getByText("命中此封")).toBeTruthy();
    // Conversation card date uses human-readable UI sans font + tabular numerals (never .mono)
    const dateSpans = screen.getAllByText(/^(?:今天 \d{2}:\d{2}|昨天|周[日一二三四五六]|\d{1,2}月\d{1,2}日|\d{4}年\d{1,2}月\d{1,2}日)$/);
    expect(dateSpans.length).toBeGreaterThan(0);
    for (const dateSpan of dateSpans) {
      expect(dateSpan.className).toContain("tabular");
      expect(dateSpan.className).not.toContain("mono");
    }
  });

  it("H: CommandPalette compiles relative date chips cleanly without duplicating typed operators or clashing with date slashes", async () => {
    const compiled = compilePaletteQuery("is:unread after:2026/12/08 QX042", [
      { kind: "unread" },
      { kind: "range", range: "7d" },
    ]);
    expect(compiled.query).toBe("after:7d is:unread after:2026/12/08 QX042");
    // Does not duplicate is:unread and preserves after:2026/12/08
    expect(compiled.query.match(/is:unread/g)?.length).toBe(1);

    const { container } = render(
      <I18nProvider locale="zh-CN">
        <CommandPalette
          open
          onClose={vi.fn()}
          languagePref="zh-CN"
          themePref="light"
          density="comfortable"
          accent="copper"
          layout="right"
          shortcutScheme="default"
          canViewRawSource={false}
          canMoveSelection={false}
          accounts={ACCOUNTS}
          labels={LABELS}
          onCompose={vi.fn()}
          onSync={vi.fn()}
          onViewRawSource={vi.fn()}
          onOpenMoveTo={vi.fn()}
          onCycleLanguage={vi.fn()}
          onCycleTheme={vi.fn()}
          onToggleDensity={vi.fn()}
          onToggleAccent={vi.fn()}
          onToggleLayout={vi.fn()}
          onCycleShortcuts={vi.fn()}
          onOpenMcpTab={vi.fn()}
          onOpenAccountsTab={vi.fn()}
          onOpenArchiveTab={vi.fn()}
          onOpenFiltersTab={vi.fn()}
          onOpenContactsTab={vi.fn()}
          onOpenAttachmentsTab={vi.fn()}
          onOpenSettings={vi.fn()}
          onRebuildIndex={vi.fn()}
          onCheckUpdate={vi.fn()}
          onLocateMessage={vi.fn()}
          onApplySearchToMainList={vi.fn()}
          onReplyMessageById={vi.fn()}
          onArchiveMessage={vi.fn()}
          onToggleReadMessage={vi.fn()}
          onToggleLabelMessage={vi.fn()}
        />
      </I18nProvider>,
    );

    const input = container.querySelector(".rf-cmdk-search-input") as HTMLInputElement;
    expect(input).toBeTruthy();
    fireEvent.change(input, { target: { value: "after:2026-13-40" } });
    await waitFor(() => {
      expect(screen.getByText(/after:2026-13-40/)).toBeTruthy();
    });
  });

  it("Polish 1-4: Sidebar pins footer outside scrollable folders, structured title stays concise, and >2-row chips collapse to +N and expand on click", () => {
    // 1. Sidebar separates .rf-rail-scroll from pinned .rf-rail-footer across normal, collapsed, and expanded modes
    const sidebarProps = {
      accounts: ACCOUNTS,
      foldersByAccount: { acc_1: FOLDERS },
      labels: LABELS,
      activeAccountId: "acc_1",
      activeFolderId: "fld_inbox",
      specialView: null,
      railCollapsed: false,
      footerExpanded: false,
      shortcutScheme: "default" as const,
      strokeW: 1.65,
      unifiedInboxUnread: 2,
      totalUnreadCount: 2,
      draftCountsByAccount: {},
      draggingPayload: null,
      onToggleCollapse: vi.fn(),
      onSelectSpecialView: vi.fn(),
      onSelectFolder: vi.fn(),
      onJumpToLabel: vi.fn(),
      onOpenSingletonTab: vi.fn(),
      onOpenSettings: vi.fn(),
      onRequestCreateFolder: vi.fn(),
      onDropMessagesToFolder: vi.fn(),
      onOpenFolderContextMenu: vi.fn(),
      onOpenLabelContextMenu: vi.fn(),
    };
    const { container, rerender } = render(
      <I18nProvider locale="zh-CN">
        <Sidebar {...sidebarProps} />
      </I18nProvider>,
    );
    const rail = container.querySelector(".rf-rail") as HTMLElement;
    const scrollArea = rail.querySelector(":scope > .rf-rail-scroll");
    const footerArea = rail.querySelector(":scope > .rf-rail-footer");
    expect(scrollArea).toBeTruthy();
    expect(footerArea).toBeTruthy();
    expect(footerArea?.querySelector('button[aria-label="软件设置"]')).toBeTruthy();

    rerender(
      <I18nProvider locale="zh-CN">
        <Sidebar {...sidebarProps} railCollapsed />
      </I18nProvider>,
    );
    expect(container.querySelector(".rf-rail.collapsed > .rf-rail-footer")).toBeTruthy();
    expect(container.querySelector('.rf-rail-footer button[aria-label="软件设置"]')).toBeTruthy();

    rerender(
      <I18nProvider locale="zh-CN">
        <Sidebar {...sidebarProps} footerExpanded />
      </I18nProvider>,
    );
    expect(container.querySelector(".rf-rail-footer.expanded")).toBeTruthy();
    cleanup();

    // 3. Structured vs pure-keyword search title rule
    const structuredDraft: SearchFilterDraft = {
      ...EMPTY_SEARCH_FILTER_DRAFT,
      from: ["周明"],
      filetypes: ["pdf"],
      after: "7d",
    };
    expect(countStructuredFilters(structuredDraft)).toBeGreaterThan(0);
    expect(countStructuredFilters({ ...EMPTY_SEARCH_FILTER_DRAFT, keywords: ["QX042"] })).toBe(0);

    // 4. Two-row chip overflow packing & interactive +N expansion + deletion
    const visibleAt960 = computeVisibleExtraChipCount(
      234,
      [42, 54, 42, 1],
      [94, 80, 84],
      36,
      32,
      6,
      2,
    );
    expect(visibleAt960).toBe(1); // 2 hidden -> "+2"
    const visibleAt1280 = computeVisibleExtraChipCount(
      345,
      [42, 54, 42, 1],
      [94, 80, 84],
      36,
      32,
      6,
      2,
    );
    expect(visibleAt1280).toBe(3); // all 3 fit in 2 rows

    // DOM interaction: narrow MailList collapses >2-row chips into "+N", expands on click, and removes a hidden chip
    const onApplyFilterDraft = vi.fn();
    const originalClientWidth = Object.getOwnPropertyDescriptor(HTMLElement.prototype, "clientWidth");
    Object.defineProperty(HTMLElement.prototype, "clientWidth", {
      configurable: true,
      get() {
        if ((this as HTMLElement).classList?.contains("rf-filter-chips-inner")) return 230;
        return 0;
      },
    });
    try {
      render(
        <I18nProvider locale="zh-CN">
          <MailList
            viewKey="v_chips"
            loadedViewKey="v_chips"
            motionMode="off"
            listMotionIntent={null}
            hasActiveFilter
            hasAccounts
            onClearFilters={vi.fn()}
            activeFolderLabel="搜索结果"
            isInboxView={false}
            isDraftsView={false}
            density="comfortable"
            conversationMode={false}
            mailSort="date_desc"
            searchInput="from:周明 filetype:pdf after:7d cc:carol"
            searchQuery="from:周明 filetype:pdf after:7d cc:carol"
            searchScope="folder"
            searchComposing={false}
            searchCommitted
            searchWarnings={[]}
            parsedSearchDraft={{
              ...structuredDraft,
              cc: ["carol"],
              is_unread: true,
            }}
            matchContexts={{}}
            threadMatchContexts={{}}
            localCoverage={null}
            canScopeFolder
            canScopeAccount
            scopeFolderLabel="收件箱"
            scopeAccountLabel="Alice Work"
            onChangeSearchScope={vi.fn()}
            onApplyFilterDraft={onApplyFilterDraft}
            onOpenMoveTo={vi.fn()}
            messages={[]}
            threads={[]}
            totalMessages={0}
            hasMoreMessages={false}
            loadingMessages={false}
            messagesError={null}
            loadingMore={false}
            loadMoreFailed={false}
            canLoadOlder={false}
            loadingOlder={false}
            drafts={[]}
            labels={LABELS}
            labelsByMsg={{}}
            selectedId={null}
            checkedIds={new Set<string>()}
            allMatchingSelected={false}
            listItems={[]}
            bulkLabelMenuOpen={false}
            scrollToIndexRef={{ current: null }}
            onToggleConversationMode={vi.fn()}
            onSetMailSort={vi.fn()}
            onToggleOperatorChip={vi.fn()}
            onToggleBulkLabelMenu={vi.fn()}
            onCloseBulkLabelMenu={vi.fn()}
            onToggleLabel={vi.fn()}
            onMoveRole={vi.fn()}
            onBulkSetFlags={vi.fn()}
            onBulkQueryAction={vi.fn()}
            onClearChecked={vi.fn()}
            onSetCheckedIds={vi.fn()}
            onToggleCheck={vi.fn()}
            onSelectRow={vi.fn()}
            onToggleRowSelection={vi.fn()}
            onRangeSelectRow={vi.fn()}
            onMoveActiveByDelta={vi.fn()}
            onMoveActiveToEdge={vi.fn()}
            onSelectAllLoaded={vi.fn()}
            onSelectAllMatching={vi.fn()}
            onSelectMessage={vi.fn()}
            onOpenMessageTab={vi.fn()}
            onOpenMailContextMenu={vi.fn()}
            onToggleStar={vi.fn()}
            onOpenCompose={vi.fn()}
            onOpenDraft={vi.fn()}
            onOpenSingletonTab={vi.fn()}
            onDeleteDraft={vi.fn()}
            onDragStartMessages={vi.fn()}
            onDragEndMessages={vi.fn()}
            onLoadMore={vi.fn(async () => {})}
            onLoadOlder={undefined}
            onRetryMessages={vi.fn(async () => {})}
          />
        </I18nProvider>,
      );

      expect(screen.getByText("搜索结果")).toBeTruthy();
      const moreBtn = screen.getByRole("button", { name: /展开其余 \d+ 个条件/ });
      expect(moreBtn.textContent).toMatch(/^\+\d+$/);
      expect(screen.queryByText("附件：PDF")).toBeNull();

      // Click "+N" -> expands all chips so PDF chip becomes visible and removable
      fireEvent.click(moreBtn);
      expect(screen.getByText("附件：PDF")).toBeTruthy();
      fireEvent.click(screen.getByRole("button", { name: /移除条件：附件：PDF/ }));
      expect(onApplyFilterDraft).toHaveBeenCalledWith(
        expect.objectContaining({ filetypes: [] }),
      );
    } finally {
      if (originalClientWidth) {
        Object.defineProperty(HTMLElement.prototype, "clientWidth", originalClientWidth);
      } else {
        delete (HTMLElement.prototype as { clientWidth?: number }).clientWidth;
      }
    }
  });
});
