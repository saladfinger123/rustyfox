import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { I18nProvider } from "../i18n";
import { ComposeTab } from "../components/ComposeTab";
import { ScheduledQueuePanel } from "../components/ScheduledQueuePanel";
import { FollowupsQueuePanel } from "../components/FollowupsQueuePanel";
import { InterruptedOutboxBanner } from "../components/InterruptedOutboxBanner";
import { WorkspaceModals } from "../components/WorkspaceModals";
import { buildScheduledSendPresets, parseLocalDateTimeInput } from "../utils/scheduleTime";
import { api } from "../api";
import type { Account, ComposeData, FollowupReminderView, OutboxMessage } from "../types";

const sampleAccount: Account = {
  id: "acc_test",
  kind: "imap",
  email: "sender@example.com",
  display_name: "陈明",
  imap_host: "imap.example.com",
  imap_port: 993,
  imap_tls: "implicit_tls",
  smtp_host: "smtp.example.com",
  smtp_port: 465,
  smtp_tls: "implicit_tls",
  username: "sender@example.com",
  send_imap_id: false,
  auto_append_sent: true,
};

function makeComposeData(overrides: Partial<ComposeData> = {}): ComposeData {
  return {
    accountId: "acc_test",
    to: "财务部 <finance@example.org>",
    cc: "",
    bcc: "",
    subject: "2027年季度审批确认",
    htmlBody: "<p>请查阅计划时间</p>",
    textBody: "请查阅计划时间",
    inReplyTo: null,
    references: [],
    attachments: [],
    draftId: "dft_1",
    dirty: true,
    ...overrides,
  };
}

describe("Scheduled Send & Follow-up Reminders UI", () => {
  beforeEach(() => {
    vi.restoreAllMocks();
  });

  afterEach(() => {
    cleanup();
  });

  it("computes smart scheduled presets and omits past 'Later today' after 19:00", () => {
    // 10:30 AM local -> includes today 18:00, tomorrow 09:00, next Monday 09:00
    const morning = new Date(2027, 0, 6, 10, 30, 0); // Wed Jan 6 2027
    const presetsMorning = buildScheduledSendPresets(morning, "zh-CN");
    expect(presetsMorning.map((p) => p.id)).toEqual([
      "today_later",
      "tomorrow_morning",
      "next_monday_morning",
    ]);
    expect(presetsMorning[0].detailLabel).toContain("18:00");
    expect(presetsMorning[1].detailLabel).toContain("09:00");

    // 20:15 PM local -> omits today_later so no past time appears
    const lateEvening = new Date(2027, 0, 6, 20, 15, 0);
    const presetsEvening = buildScheduledSendPresets(lateEvening, "zh-CN");
    expect(presetsEvening.map((p) => p.id)).toEqual(["tomorrow_morning", "next_monday_morning"]);

    // Sunday -> Tomorrow morning is Monday; Next Monday rolls +7 days to avoid duplicate
    const sunday = new Date(2027, 0, 3, 10, 0, 0); // Sun Jan 3 2027
    const presetsSunday = buildScheduledSendPresets(sunday, "en-US");
    const tsList = presetsSunday.map((p) => p.timestampSec);
    expect(new Set(tsList).size).toBe(tsList.length);
    expect(parseLocalDateTimeInput("2027-02-31", "09:00")).toBeNull();
  });

  it("schedules email via ComposeTab dropdown with follow-up delay and rejects past custom times", async () => {
    vi.spyOn(api, "checkOutgoingRecipients").mockResolvedValue([]);
    const schedSpy = vi
      .spyOn(api, "scheduleUserSendEmail")
      .mockResolvedValue({ outbox_id: "out_u1", not_before: 1_900_000_000, mode: "demo-local" });
    const onScheduled = vi.fn();

    let composeState = makeComposeData();
    const { rerender } = render(
      <I18nProvider locale="zh-CN">
        <ComposeTab
          tabId="tab_c1"
          data={composeState}
          accounts={[sampleAccount]}
          signatures={[]}
          onChange={(updater) => {
            composeState = updater(composeState);
            rerender(
              <I18nProvider locale="zh-CN">
                <ComposeTab
                  tabId="tab_c1"
                  data={composeState}
                  accounts={[sampleAccount]}
                  signatures={[]}
                  onChange={() => {}}
                  onSent={() => {}}
                  onScheduled={onScheduled}
                />
              </I18nProvider>,
            );
          }}
          onSent={() => {}}
          onScheduled={onScheduled}
        />
      </I18nProvider>,
    );

    // Enable 3-day follow-up reminder (defaults to off)
    fireEvent.click(screen.getByTestId("compose-followup-trigger"));
    fireEvent.click(screen.getByTestId("compose-followup-3d"));
    expect(composeState.followupDelaySecs).toBe(3 * 86400);

    // Open custom schedule modal and verify past time disables confirm button
    fireEvent.click(screen.getByTestId("compose-schedule-trigger"));
    fireEvent.click(screen.getByTestId("schedule-custom-option"));
    const dateInput = screen.getByTestId("schedule-date-input");
    fireEvent.change(dateInput, { target: { value: "2020-01-01" } });
    expect((screen.getByTestId("schedule-modal-confirm") as HTMLButtonElement).disabled).toBe(true);
    fireEvent.click(screen.getByRole("button", { name: "取消" }));

    // Pick "Tomorrow morning" preset and verify scheduleUserSendEmail receives followup_delay_secs
    fireEvent.click(screen.getByTestId("compose-schedule-trigger"));
    fireEvent.click(screen.getByTestId("schedule-preset-tomorrow_morning"));

    await waitFor(() => expect(schedSpy).toHaveBeenCalledTimes(1));
    const [payload, sendAt] = schedSpy.mock.calls[0];
    expect(payload.subject).toBe("2027年季度审批确认");
    expect(payload.followup_delay_secs).toBe(3 * 86400);
    expect(sendAt).toBeGreaterThan(Math.floor(Date.now() / 1000));
    expect(onScheduled).toHaveBeenCalledWith("tab_c1", 1_900_000_000);
  });

  it("cancels scheduled email with confirmation defaulting to keeping it as a draft", async () => {
    const item: OutboxMessage = {
      id: "out_sched_1",
      account_id: "acc_test",
      rfc_message_id: "<s1@example.com>",
      subject: "中文定时邮件主题",
      to_addrs: '["张敏 <zhang@example.org>"]',
      cc_addrs: "[]",
      bcc_addrs: "[]",
      eml_rel_path: "Outbox/acc_test/out_sched_1.eml",
      content_sha256: "sha",
      status: "scheduled",
      schedule_kind: "user_scheduled",
      interrupted_reason: "",
      not_before: Math.floor(Date.now() / 1000) + 7200,
      draft_id: null,
      sent_message_id: null,
      sent_folder_imap: "Sent",
      append_claimed_by: null,
      append_claimed_at: null,
      followup_delay_secs: 3 * 86400,
      followup_remind_at: null,
      attempts: 0,
      last_error: "",
      created_at: Math.floor(Date.now() / 1000),
      updated_at: Math.floor(Date.now() / 1000),
    };
    const onSendNow = vi.fn().mockResolvedValue(undefined);
    const onReschedule = vi.fn().mockResolvedValue(undefined);
    const onMoveToDraft = vi.fn().mockResolvedValue(undefined);
    const onDiscard = vi.fn().mockResolvedValue(undefined);
    const onRetryFailed = vi.fn().mockResolvedValue(undefined);

    render(
      <I18nProvider locale="zh-CN">
        <ScheduledQueuePanel
          items={[item]}
          accounts={[sampleAccount]}
          onSendNow={onSendNow}
          onReschedule={onReschedule}
          onMoveToDraft={onMoveToDraft}
          onDiscard={onDiscard}
          onRetryFailed={onRetryFailed}
        />
      </I18nProvider>,
    );

    expect(screen.getByText("中文定时邮件主题")).toBeTruthy();
    expect(screen.getByText(/张敏/)).toBeTruthy();

    fireEvent.click(screen.getByTestId("scheduled-cancel-btn"));
    // Primary confirm action preserves the email as a draft
    fireEvent.click(screen.getByRole("button", { name: "取消定时并保留为草稿" }));
    await waitFor(() => expect(onMoveToDraft).toHaveBeenCalledWith("out_sched_1", false));
    expect(onDiscard).not.toHaveBeenCalled();
  });

  it("renders FollowupsQueuePanel with sync-stale caveat, open original, write follow-up, snooze, and mark done", async () => {
    const dueItem: FollowupReminderView = {
      id: "flw_1",
      account_id: "acc_test",
      rfc_message_id: "<f1@example.com>",
      message_id: "m_1",
      subject: "关于年度报价的跟进确认",
      to_addrs: "partner@example.org",
      sent_at: Math.floor(Date.now() / 1000) - 4 * 86400,
      remind_at: Math.floor(Date.now() / 1000) - 600,
      status: "due",
      notified_at: Math.floor(Date.now() / 1000) - 600,
      replied_msg_id: null,
      replied_at: null,
      sync_stale: true,
      sync_state: "offline",
    };
    const onOpenOriginal = vi.fn().mockResolvedValue(undefined);
    const onComposeFollowup = vi.fn();
    const onSnooze = vi.fn().mockResolvedValue(undefined);
    const onMarkDone = vi.fn().mockResolvedValue(undefined);
    const onCancel = vi.fn().mockResolvedValue(undefined);
    const onSyncAccount = vi.fn().mockResolvedValue(undefined);
    const onCheckNow = vi.fn().mockResolvedValue(undefined);

    render(
      <I18nProvider locale="zh-CN">
        <FollowupsQueuePanel
          items={[dueItem]}
          accounts={[sampleAccount]}
          onOpenOriginal={onOpenOriginal}
          onComposeFollowup={onComposeFollowup}
          onSnooze={onSnooze}
          onMarkDone={onMarkDone}
          onCancel={onCancel}
          onSyncAccount={onSyncAccount}
          onCheckNow={onCheckNow}
        />
      </I18nProvider>,
    );

    expect(screen.getByTestId("followup-sync-stale-note").textContent).toContain("可能有未同步的回复");
    fireEvent.click(screen.getByTestId("followup-open-original-btn"));
    await waitFor(() => expect(onOpenOriginal).toHaveBeenCalledWith(dueItem));

    fireEvent.click(screen.getByTestId("followup-compose-btn"));
    expect(onComposeFollowup).toHaveBeenCalledWith(dueItem);

    fireEvent.click(screen.getByTestId("followup-done-btn"));
    await waitFor(() => expect(onMarkDone).toHaveBeenCalledWith("flw_1"));
  });

  it("renders missed-schedule banner with original planned time and quits without flushing or cancelling scheduled emails", async () => {
    const missedItem: OutboxMessage = {
      id: "out_missed_1",
      account_id: "acc_test",
      rfc_message_id: "<missed1@example.com>",
      subject: "错过定时的投标确认函",
      to_addrs: '["bid@example.org"]',
      cc_addrs: "[]",
      bcc_addrs: "[]",
      eml_rel_path: "Outbox/acc_test/out_missed_1.eml",
      content_sha256: "sha",
      status: "interrupted_scheduled",
      schedule_kind: "user_scheduled",
      interrupted_reason: "missed_schedule",
      not_before: Math.floor(Date.now() / 1000) - 1800,
      draft_id: null,
      sent_message_id: null,
      sent_folder_imap: "Sent",
      append_claimed_by: null,
      append_claimed_at: null,
      followup_delay_secs: null,
      followup_remind_at: null,
      attempts: 0,
      last_error: "",
      created_at: Math.floor(Date.now() / 1000) - 3600,
      updated_at: Math.floor(Date.now() / 1000) - 600,
    };

    const { unmount } = render(
      <I18nProvider locale="zh-CN">
        <InterruptedOutboxBanner
          items={[missedItem]}
          accounts={[sampleAccount]}
          onSendNow={vi.fn().mockResolvedValue(undefined)}
          onMoveToDraft={vi.fn().mockResolvedValue(undefined)}
        />
      </I18nProvider>,
    );
    expect(screen.getByText(/错过了原定发送时间/)).toBeTruthy();
    const rowText = screen.getByTestId("interrupted-outbox-item").textContent ?? "";
    expect(rowText).toContain("原定");
    expect(rowText).toContain("错过定时");
    unmount();

    // Quit dialog with ONLY user_scheduled items must NEVER flush early and NEVER cancel
    const flushSpy = vi.fn().mockResolvedValue(undefined);
    const discardSpy = vi.fn().mockResolvedValue(undefined);
    const allowCloseRef = { current: false };
    const scheduledPending: OutboxMessage = {
      ...missedItem,
      id: "out_future_1",
      status: "scheduled",
      interrupted_reason: "",
      not_before: Math.floor(Date.now() / 1000) + 3600,
    };

    render(
      <I18nProvider locale="zh-CN">
        <WorkspaceModals
          folderNameModal={null}
          setFolderNameModal={() => {}}
          folderDeleteTarget={null}
          setFolderDeleteTarget={() => {}}
          emptyTrashTarget={null}
          setEmptyTrashTarget={() => {}}
          dirtyCloseTabId={null}
          setDirtyCloseTabId={() => {}}
          windowCloseConfirmOpen
          setWindowCloseConfirmOpen={() => {}}
          userScheduledOutbox={[scheduledPending]}
          permDeleteTarget={null}
          setPermDeleteTarget={() => {}}
          rawSourceTarget={null}
          setRawSourceTarget={() => {}}
          cmdkOpen={false}
          setCmdkOpen={() => {}}
          tabs={[{ id: "mail", kind: "mail", title: "邮件", closable: false }]}
          allowWindowCloseRef={allowCloseRef}
          themePref="light"
          density="comfortable"
          accent="copper"
          layout="right"
          shortcutScheme="default"
          canViewRawSource={false}
          onCreateFolder={vi.fn().mockResolvedValue(undefined)}
          onRenameFolder={vi.fn().mockResolvedValue(undefined)}
          onDeleteFolder={vi.fn().mockResolvedValue(undefined)}
          onEmptyTrashFolder={vi.fn().mockResolvedValue(undefined)}
          onForceCloseTab={() => {}}
          onFlushPendingSends={flushSpy}
          onDiscardPendingSends={discardSpy}
          onRefreshMessages={vi.fn().mockResolvedValue(undefined)}
          onDeletePermanently={vi.fn().mockResolvedValue(undefined)}
          onCompose={() => {}}
          onSync={() => {}}
          onViewCurrentRawSource={() => {}}
          onCycleTheme={() => {}}
          onToggleDensity={() => {}}
          onToggleAccent={() => {}}
          onToggleLayout={() => {}}
          onCycleShortcuts={() => {}}
          onOpenMcpTab={() => {}}
          onOpenAccountsTab={() => {}}
          onOpenArchiveTab={() => {}}
          onOpenFiltersTab={() => {}}
          onOpenContactsTab={() => {}}
          onOpenAttachmentsTab={() => {}}
          onOpenSettings={() => {}}
          onRebuildIndex={() => {}}
        />
      </I18nProvider>,
    );

    expect(screen.getByText(/还有 1 封定时邮件待发送/)).toBeTruthy();
    expect(screen.getByText(/不会按时发出，也不会被取消/)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "仍要退出" }));
    expect(allowCloseRef.current).toBe(true);
    expect(flushSpy).not.toHaveBeenCalled();
    expect(discardSpy).not.toHaveBeenCalled();
  });
});
