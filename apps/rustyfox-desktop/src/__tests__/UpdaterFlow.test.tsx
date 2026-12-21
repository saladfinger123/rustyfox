import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { emit } from "@tauri-apps/api/event";
import { clearMocks, mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import { afterEach, describe, expect, it, vi } from "vitest";
import { SettingsTab } from "../components/SettingsTab";
import type { ShellStatus } from "../types";

const BASE_STATUS: ShellStatus = {
  app_name: "RustyFox",
  app_version: "0.0.2",
  arch: "aarch64",
  demo_mode: false,
  data_dir: "C:\\demo",
  mica_applied: true,
  mica_status: "ok",
  decorum_status: "ok",
  mcp_endpoint: "127.0.0.1:47291",
  mcp_running: true,
  mcp_mode: "RO",
  policy_path: "C:\\demo\\mcp_policy.toml",
};

function renderSettings(overrides?: Partial<React.ComponentProps<typeof SettingsTab>>) {
  return render(
    <SettingsTab
      section="storage_about"
      status={BASE_STATUS}
      accounts={[]}
      signatures={[]}
      labels={[]}
      trustedSenders={[]}
      strokeW={1.65}
      themePref="light"
      accent="blue"
      density="comfortable"
      layout="right"
      shortcutScheme="default"
      fontSize={14}
      collapseQuotesDefault
      markReadOnSelect="immediate"
      confirmShortcutSend={false}
      composeAutoSaveSecs={30}
      undoSendSecs={5}
      closeToTray
      desktopNotifications
      autoCheckUpdates
      defaultSendAccountId={null}
      onChangeSection={vi.fn()}
      onSetThemePref={vi.fn()}
      onSetAccent={vi.fn()}
      onSetDensity={vi.fn()}
      onSetLayout={vi.fn()}
      onSetShortcutScheme={vi.fn()}
      onSetFontSize={vi.fn()}
      onSetCollapseQuotesDefault={vi.fn()}
      onSetMarkReadOnSelect={vi.fn()}
      onSetConfirmShortcutSend={vi.fn()}
      onSetComposeAutoSaveSecs={vi.fn()}
      onSetUndoSendSecs={vi.fn()}
      onSetCloseToTray={vi.fn()}
      onSetDesktopNotifications={vi.fn()}
      onSetAutoCheckUpdates={vi.fn()}
      onSetDefaultSendAccountId={vi.fn()}
      onResetPreferences={vi.fn()}
      onRefreshSignatures={vi.fn(async () => {})}
      onTrustSender={vi.fn(async () => {})}
      onUntrustSender={vi.fn(async () => {})}
      onRebuildIndex={vi.fn(async () => {})}
      onJumpToWorkspaceTab={vi.fn()}
      {...overrides}
    />,
  );
}

describe("SettingsTab online updater flow", () => {
  afterEach(() => {
    cleanup();
    clearMocks();
  });

  it("shows up-to-date status when check_for_update returns available=false", async () => {
    mockWindows("main");
    mockIPC(
      (cmd) => {
        if (cmd === "check_for_update") {
          return {
            current_version: "0.0.2",
            available: false,
            version: null,
            date: null,
            notes: null,
          };
        }
        return null;
      },
      { shouldMockEvents: true },
    );

    renderSettings();
    fireEvent.click(screen.getByRole("button", { name: "检查更新" }));
    expect(await screen.findByText("当前已是最新版本 v0.0.2")).toBeTruthy();
  });

  it("renders release notes, streams update-progress events, and guards dirty compose tabs before install", async () => {
    mockWindows("main");
    let installCalls = 0;
    const opened: string[] = [];

    mockIPC(
      (cmd, args) => {
        if (cmd === "check_for_update") {
          return {
            current_version: "0.0.2",
            available: true,
            version: "0.0.3",
            date: "2026-12-21T00:00:00Z",
            notes: "修复若干问题",
          };
        }
        if (cmd === "install_pending_update") {
          installCalls += 1;
          return new Promise<null>(() => {});
        }
        if (cmd === "open_external_url") {
          opened.push((args as { url: string }).url);
          return null;
        }
        return null;
      },
      { shouldMockEvents: true },
    );

    renderSettings({ hasDirtyComposeTabs: true });
    fireEvent.click(screen.getByRole("button", { name: "检查更新" }));

    expect(await screen.findByText(/发现新版本/)).toBeTruthy();
    expect(screen.getByText("修复若干问题")).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "浏览器下载" }));
    await waitFor(() =>
      expect(opened).toEqual(["https://github.com/saladfinger123/rustyfox/releases/tag/v0.0.3"]),
    );

    fireEvent.click(screen.getByRole("button", { name: "下载并安装" }));
    expect(await screen.findByText("确认安装更新并重启？")).toBeTruthy();
    expect(installCalls).toBe(0);

    fireEvent.click(screen.getByRole("button", { name: "继续安装更新" }));
    await waitFor(() => expect(installCalls).toBe(1));
    expect(await screen.findByText("正在连接更新服务器...")).toBeTruthy();
    expect(screen.getByRole("progressbar")).toBeTruthy();

    await act(async () => {
      await emit("update-progress", {
        stage: "downloading",
        downloaded: 512 * 1024,
        total: 1024 * 1024,
      });
    });
    expect(await screen.findByText(/正在下载：50%/)).toBeTruthy();

    await act(async () => {
      await emit("update-progress", {
        stage: "installing",
        downloaded: 1024 * 1024,
        total: 1024 * 1024,
      });
    });
    expect(await screen.findByText("已完成下载，正在启动安装并重启...")).toBeTruthy();
  });

  it("displays fallback GitHub Releases button when update check fails", async () => {
    mockWindows("main");
    const opened: string[] = [];

    mockIPC(
      (cmd, args) => {
        if (cmd === "check_for_update") {
          throw new Error("检查更新失败：network timeout");
        }
        if (cmd === "open_external_url") {
          opened.push((args as { url: string }).url);
          return null;
        }
        return null;
      },
      { shouldMockEvents: true },
    );

    renderSettings();
    fireEvent.click(screen.getByRole("button", { name: "检查更新" }));
    expect(await screen.findByRole("alert")).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "前往 GitHub Releases" }));
    await waitFor(() =>
      expect(opened).toEqual(["https://github.com/saladfinger123/rustyfox/releases"]),
    );
  });
});
