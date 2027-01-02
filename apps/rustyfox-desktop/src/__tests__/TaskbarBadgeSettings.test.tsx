import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { afterEach, describe, expect, it, vi } from "vitest";
import { SettingsTab } from "../components/SettingsTab";
import { useSettings } from "../hooks/useSettings";
import { I18nProvider } from "../i18n";

function SettingsHarness() {
  const s = useSettings();
  return (
    <I18nProvider locale="zh-CN">
      <SettingsTab
        section="general"
        status={null}
        accounts={[]}
        signatures={[]}
        labels={[]}
        trustedSenders={[]}
        remoteImagePolicy={s.remoteImagePolicy}
        blockTrackingPixels={s.blockTrackingPixels}
        strokeW={1.65}
        themePref={s.themePref}
        accent={s.accent}
        density={s.density}
        layout={s.layout}
        shortcutScheme={s.shortcutScheme}
        fontSize={s.fontSize}
        collapseQuotesDefault={s.collapseQuotesDefault}
        markReadDelayMs={s.markReadDelayMs}
        confirmShortcutSend={s.confirmShortcutSend}
        composeAutoSaveSecs={s.composeAutoSaveSecs}
        undoSendSecs={s.undoSendSecs}
        closeToTray={s.closeToTray}
        desktopNotifications={s.desktopNotifications}
        taskbarBadgeMode={s.taskbarBadgeMode}
        autoCheckUpdates={s.autoCheckUpdates}
        defaultSendAccountId={s.defaultSendAccountId}
        onChangeSection={vi.fn()}
        onSetRemoteImagePolicy={s.setRemoteImagePolicy}
        onSetBlockTrackingPixels={s.setBlockTrackingPixels}
        onSetThemePref={s.setThemePref}
        onSetAccent={s.setAccent}
        onSetDensity={s.setDensity}
        onSetLayout={s.setLayout}
        onSetShortcutScheme={s.setShortcutScheme}
        onSetFontSize={s.setFontSize}
        onSetCollapseQuotesDefault={s.setCollapseQuotesDefault}
        onSetMarkReadDelayMs={s.setMarkReadDelayMs}
        onSetConfirmShortcutSend={s.setConfirmShortcutSend}
        onSetComposeAutoSaveSecs={s.setComposeAutoSaveSecs}
        onSetUndoSendSecs={s.setUndoSendSecs}
        onSetCloseToTray={s.setCloseToTray}
        onSetDesktopNotifications={s.setDesktopNotifications}
        onSetTaskbarBadgeMode={s.setTaskbarBadgeMode}
        onSetAutoCheckUpdates={s.setAutoCheckUpdates}
        onSetDefaultSendAccountId={s.setDefaultSendAccountId}
        onResetPreferences={s.resetPreferences}
        onRefreshSignatures={vi.fn(async () => {})}
        onTrustSender={vi.fn(async () => {})}
        onUntrustSender={vi.fn(async () => {})}
        onRebuildIndex={vi.fn(async () => {})}
        onJumpToWorkspaceTab={vi.fn()}
      />
    </I18nProvider>
  );
}

describe("TaskbarBadgeSettings", () => {
  afterEach(() => {
    cleanup();
    clearMocks();
    localStorage.clear();
    vi.restoreAllMocks();
  });

  it("defaults to count, persists selection, and syncs set_taskbar_badge_mode immediately", async () => {
    const modesSent: string[] = [];
    mockIPC((cmd, args) => {
      if (cmd === "set_taskbar_badge_mode") {
        modesSent.push((args as { mode: string }).mode);
      }
      return null;
    });

    render(<SettingsHarness />);

    const badgeGroup = screen.getByRole("radiogroup", { name: "任务栏未读角标" });
    const countBtn = within(badgeGroup).getByRole("radio", { name: "数字" });
    const dotBtn = within(badgeGroup).getByRole("radio", { name: "红点" });
    const offBtn = within(badgeGroup).getByRole("radio", { name: "关闭" });

    expect(countBtn.getAttribute("aria-checked")).toBe("true");
    await waitFor(() => expect(modesSent).toContain("count"));

    fireEvent.click(dotBtn);
    expect(dotBtn.getAttribute("aria-checked")).toBe("true");
    expect(localStorage.getItem("rf.taskbarBadgeMode")).toBe("dot");
    await waitFor(() => expect(modesSent).toContain("dot"));

    fireEvent.click(offBtn);
    expect(offBtn.getAttribute("aria-checked")).toBe("true");
    expect(localStorage.getItem("rf.taskbarBadgeMode")).toBe("off");
    await waitFor(() => expect(modesSent).toContain("off"));
  });
});
