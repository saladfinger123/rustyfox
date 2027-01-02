import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ReadingPane } from "../components/ReadingPane";
import { SettingsTab } from "../components/SettingsTab";
import { I18nProvider } from "../i18n";
import type { Folder, RenderedMessage } from "../types";
import {
  analyzeHtmlRemoteImages,
  isKnownTrackingPixelUrl,
  prepareBodyHtmlWithRemoteImages,
  stripTrackingPixelsFromHtml,
} from "../utils/emailHtml";

const INBOX_FOLDER: Folder = {
  id: "fld_inbox",
  account_id: "acc1",
  imap_name: "INBOX",
  display_name: "收件箱",
  role: "inbox",
  uid_validity: 1,
  last_uid: 10,
  unread_count: 1,
};

function makeMessage(html: string, overrides: Partial<RenderedMessage> = {}): RenderedMessage {
  return {
    header: {
      id: "msg_tp_1",
      account_id: "acc1",
      folder_id: "fld_inbox",
      imap_uid: 101,
      rfc_message_id: "<tp1@example.test>",
      in_reply_to: null,
      references: [],
      thread_id: "thr_tp1",
      subject: "项目月报与追踪像素测试",
      from_name: "Newsletter",
      from_addr: "news@partner.example",
      to_addrs: "me@example.test",
      cc_addrs: "",
      date_ts: 1730000000,
      snippet: "月报正文",
      is_read: true,
      is_starred: false,
      has_attachment: false,
      size_bytes: 2048,
      eml_rel_path: "Mail/acc1/INBOX/2026-12/msg_tp_1.eml",
      content_sha256: "sha_tp1",
      sync_state: "full",
      sender_auth: "pass",
    },
    text_body: "月报正文",
    sanitized_html: html,
    attachments: [],
    labels: [],
    thread: [],
    reply_to: null,
    one_click_unsubscribe_url: null,
    auth_info: null,
    warnings: [],
    ...overrides,
  };
}

function commonReadingProps() {
  return {
    allLabels: [],
    folders: [INBOX_FOLDER],
    resolvedTheme: "light" as const,
    fontSize: 14,
    onZoom: vi.fn(),
    onSelectMessage: vi.fn(),
    onReply: vi.fn(),
    onMailto: vi.fn(),
    onQuickSend: vi.fn(async () => {}),
    onTrustSender: vi.fn(async () => {}),
    onToggleStar: vi.fn(),
    onToggleRead: vi.fn(),
    onToggleLabel: vi.fn(async () => {}),
    onClickLabelFilter: vi.fn(),
    onMoveRole: vi.fn(),
  };
}

describe("Tracking pixel blocking", () => {
  afterEach(() => {
    cleanup();
    clearMocks();
    localStorage.clear();
    vi.restoreAllMocks();
  });

  it("classifies tiny, hidden, and known host+path open trackers without false positives on dividers, icons, or dual-use URLs", () => {
    const html = [
      // Trackers: both dims <= 2px (attr & style, including 0), display:none, visibility:hidden, opacity:0, known endpoint
      `<img src="https://t.example.test/p1.gif" width="1" height="1" />`,
      `<img src="https://t.example.test/p0.gif" style="width:0;height:0px" />`,
      `<img src="https://t.example.test/p2.gif" width="2" style="height:2px" />`,
      `<img src="https://t.example.test/hidden-disp.png" style="display: none !important" width="100" height="50" />`,
      `<img src="https://t.example.test/hidden-vis.png" style="visibility:hidden" />`,
      `<img src="https://t.example.test/hidden-op.png" style="opacity:0" />`,
      `<div style="display:none"><img src="https://t.example.test/inside-hidden-div.png" width="40" height="40" /></div>`,
      `<img src="https://u1.ct.sendgrid.net/wf/open?upn=abc" width="20" height="20" />`,
      `<img src="https://us1.list-manage.com/track/open.php?u=1&id=2" />`,
      // Dual-use URL: used as 1x1 pixel AND as a normal visible banner -> MUST be treated as normal
      `<img src="https://cdn.example.test/dual.png" width="1" height="1" />`,
      `<img src="https://cdn.example.test/dual.png" width="320" height="80" />`,
      // Non-trackers: horizontal divider (1 side small), vertical divider (1 side small), 16x16 icon, non-tracker path on same vendor domain
      `<img src="https://cdn.example.test/h-divider.png" width="600" height="1" />`,
      `<img src="https://cdn.example.test/v-divider.png" width="1" height="24" />`,
      `<img src="https://cdn.example.test/icon16.png" width="16" height="16" />`,
      `<img src="https://cdn.sendgrid.net/assets/logo.png" width="120" height="40" />`,
      `<img src="https://cdn.example.test/normal.jpg" srcset="https://cdn.example.test/normal-2x.jpg 2x" />`,
    ].join("");

    const analysis = analyzeHtmlRemoteImages(html, true);

    expect(analysis.trackerUrls).toEqual(
      expect.arrayContaining([
        "https://t.example.test/p1.gif",
        "https://t.example.test/p0.gif",
        "https://t.example.test/p2.gif",
        "https://t.example.test/hidden-disp.png",
        "https://t.example.test/hidden-vis.png",
        "https://t.example.test/hidden-op.png",
        "https://t.example.test/inside-hidden-div.png",
        "https://u1.ct.sendgrid.net/wf/open?upn=abc",
        "https://us1.list-manage.com/track/open.php?u=1&id=2",
      ]),
    );
    expect(analysis.trackerUrls).not.toContain("https://cdn.example.test/dual.png");
    expect(analysis.trackerUrls).not.toContain("https://cdn.example.test/h-divider.png");
    expect(analysis.trackerUrls).not.toContain("https://cdn.example.test/v-divider.png");
    expect(analysis.trackerUrls).not.toContain("https://cdn.example.test/icon16.png");
    expect(analysis.trackerUrls).not.toContain("https://cdn.sendgrid.net/assets/logo.png");

    expect(analysis.normalUrls).toEqual(
      expect.arrayContaining([
        "https://cdn.example.test/dual.png",
        "https://cdn.example.test/h-divider.png",
        "https://cdn.example.test/v-divider.png",
        "https://cdn.example.test/icon16.png",
        "https://cdn.sendgrid.net/assets/logo.png",
        "https://cdn.example.test/normal.jpg",
        "https://cdn.example.test/normal-2x.jpg",
      ]),
    );

    // Host+path specificity check: known open-track paths match, regular paths on same domain do NOT
    expect(isKnownTrackingPixelUrl("https://www.google-analytics.com/collect?v=1&t=event")).toBe(true);
    expect(isKnownTrackingPixelUrl("https://www.google-analytics.com/images/logo.png")).toBe(false);
    expect(isKnownTrackingPixelUrl("https://cdn.mailgun.org/o/abc123")).toBe(true);
    expect(isKnownTrackingPixelUrl("https://cdn.mailgun.org/images/hero.png")).toBe(false);
  });

  it("sends ZERO HTTP requests to a local loopback server for tracking pixels even under always-show policy", async () => {
    const requestedPaths: string[] = [];
    const pngBase64 =
      "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNkYAAAAAYAAjCB0C8AAAAASUVORK5CYII=";
    const pngBytes = Uint8Array.from(atob(pngBase64), (c) => c.charCodeAt(0));
    // Load Node's built-in http module without requiring @types/node in browser tsconfig.
    const httpModName = "node:http";
    const httpMod = (await import(/* @vite-ignore */ httpModName)) as {
      createServer: (
        handler: (
          req: { url?: string },
          res: { writeHead: (code: number, headers: Record<string, string>) => void; end: (body: Uint8Array) => void },
        ) => void,
      ) => {
        listen: (port: number, host: string, cb: () => void) => void;
        address: () => { port: number };
        close: (cb: () => void) => void;
      };
    };
    const server = httpMod.createServer((req, res) => {
      requestedPaths.push(req.url ?? "/");
      res.writeHead(200, { "Content-Type": "image/png" });
      res.end(pngBytes);
    });
    await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", () => resolve()));
    const { port } = server.address();
    const base = `http://127.0.0.1:${port}`;

    try {
      mockIPC(async (cmd, args) => {
        if (cmd === "get_draft") return null;
        if (cmd === "fetch_remote_images") {
          const urls = (args as { urls: string[] }).urls;
          const out: Record<string, string> = {};
          for (const u of urls) {
            const resp = await fetch(u);
            const arr = new Uint8Array(await resp.arrayBuffer());
            let bin = "";
            for (const b of arr) bin += String.fromCharCode(b);
            out[u] = `data:image/png;base64,${btoa(bin)}`;
          }
          return out;
        }
        return null;
      });

      const html = [
        `<p>月报内容</p>`,
        `<img src="${base}/normal-banner.png" width="400" height="120" alt="Banner" />`,
        `<img src="${base}/dual-use.png" width="1" height="1" />`,
        `<img src="${base}/dual-use.png" width="200" height="60" />`,
        `<img src="${base}/tracker-1x1.gif" width="1" height="1" />`,
        `<img src="${base}/tracker-style.gif" style="width:1px;height:1px" />`,
        `<img src="${base}/tracker-hidden.gif" style="display:none" />`,
        `<img src="${base}/tracker-opacity.gif" style="opacity:0" />`,
      ].join("");

      render(
        <I18nProvider locale="zh-CN">
          <ReadingPane
            detail={makeMessage(html)}
            trustedSenders={["news@partner.example"]}
            remoteImagePolicy="always"
            blockTrackingPixels={true}
            {...commonReadingProps()}
          />
        </I18nProvider>,
      );

      await waitFor(() => {
        expect(requestedPaths).toContain("/normal-banner.png");
        expect(requestedPaths).toContain("/dual-use.png");
      });

      // Zero requests to any of the 4 tracking pixels!
      expect(requestedPaths).not.toContain("/tracker-1x1.gif");
      expect(requestedPaths).not.toContain("/tracker-style.gif");
      expect(requestedPaths).not.toContain("/tracker-hidden.gif");
      expect(requestedPaths).not.toContain("/tracker-opacity.gif");
      expect(requestedPaths).toHaveLength(2);

      // Quiet indicator in header details; MUST NOT pop up the "Blocked remote images" banner
      expect(await screen.findByText("已拦截 4 个追踪像素")).toBeTruthy();
      expect(screen.queryByRole("button", { name: "本次显示" })).toBeNull();
      expect(screen.queryByText(/已拦截.*张远程图片/)).toBeNull();
    } finally {
      await new Promise<void>((resolve) => server.close(() => resolve()));
    }
  });

  it("hides remote-image banner when only tracking pixels exist, and combines note when normal images are also blocked", async () => {
    mockIPC((cmd) => {
      if (cmd === "get_draft") return null;
      if (cmd === "fetch_remote_images") return {};
      return null;
    });

    // Case 1: Only tracking pixels (no normal images) under trusted_only -> NO blocked-images banner!
    const trackerOnlyMsg = makeMessage(
      `<p>纯文字内容</p><img src="https://metrics.example.test/open.gif" width="1" height="1" />`,
    );
    const { rerender } = render(
      <I18nProvider locale="zh-CN">
        <ReadingPane
          detail={trackerOnlyMsg}
          trustedSenders={[]}
          remoteImagePolicy="trusted_only"
          blockTrackingPixels={true}
          {...commonReadingProps()}
        />
      </I18nProvider>,
    );
    expect(await screen.findByText("已拦截 1 个追踪像素")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "本次显示" })).toBeNull();

    // Case 2: Normal blocked image + tracking pixel -> single banner combining both counts;
    // clicking "本次显示" loads ONLY the normal image and moves tracker note quietly to header.
    const fetchedUrls: string[] = [];
    mockIPC((cmd, args) => {
      if (cmd === "get_draft") return null;
      if (cmd === "fetch_remote_images") {
        const urls = (args as { urls: string[] }).urls;
        fetchedUrls.push(...urls);
        return Object.fromEntries(urls.map((u) => [u, "data:image/png;base64,AA=="]));
      }
      return null;
    });

    const mixedMsg = makeMessage(
      `<p>报告</p><img src="https://cdn.example.test/chart.png" width="300" height="120" /><img src="https://metrics.example.test/open.gif" width="1" height="1" />`,
      { header: { ...makeMessage("").header, id: "msg_tp_mixed" } },
    );
    rerender(
      <I18nProvider locale="zh-CN">
        <ReadingPane
          detail={mixedMsg}
          trustedSenders={[]}
          remoteImagePolicy="trusted_only"
          blockTrackingPixels={true}
          {...commonReadingProps()}
        />
      </I18nProvider>,
    );
    expect(await screen.findByText(/已拦截 1 张远程图片以保护隐私 · 已拦截 1 个追踪像素/)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "本次显示" }));
    await waitFor(() => expect(fetchedUrls).toEqual(["https://cdn.example.test/chart.png"]));
    expect(screen.queryByRole("button", { name: "本次显示" })).toBeNull();
    expect(await screen.findByText("已拦截 1 个追踪像素")).toBeTruthy();
  });

  it("strips tracking pixels from prepared body HTML and quoted reply HTML, and exposes toggle in SettingsTab", () => {
    const raw = `<p>Hi</p><img src="https://cdn.example.test/ok.png" width="100" height="40" /><img src="https://t.example.test/px.gif" width="1" height="1" /><div style="background-image:url(https://us1.list-manage.com/track/open.php?u=1)">x</div>`;
    const prepared = prepareBodyHtmlWithRemoteImages(
      raw,
      "",
      true,
      {
        "https://cdn.example.test/ok.png": "data:image/png;base64,OK",
        "https://t.example.test/px.gif": "data:image/png;base64,SHOULD_NOT_APPEAR",
      },
      "blocked",
      "done",
      "loading",
      "failed",
      { blockTrackingPixels: true },
    );
    expect(prepared.html).toContain("data:image/png;base64,OK");
    expect(prepared.html).not.toContain("SHOULD_NOT_APPEAR");
    expect(prepared.html).not.toContain("list-manage.com/track/open.php");

    const strippedQuote = stripTrackingPixelsFromHtml(raw, true);
    expect(strippedQuote).toContain("https://cdn.example.test/ok.png");
    expect(strippedQuote).not.toContain("px.gif");
    expect(strippedQuote).not.toContain("list-manage.com/track/open.php");

    const onToggle = vi.fn();
    render(
      <I18nProvider locale="zh-CN">
        <SettingsTab
          section="privacy"
          status={null}
          accounts={[]}
          signatures={[]}
          labels={[]}
          trustedSenders={[]}
          remoteImagePolicy="always"
          blockTrackingPixels={true}
          strokeW={1.65}
          themePref="light"
          accent="copper"
          density="comfortable"
          layout="right"
          shortcutScheme="default"
          fontSize={14}
          collapseQuotesDefault={true}
          markReadDelayMs={2000}
          confirmShortcutSend={false}
          composeAutoSaveSecs={30}
          undoSendSecs={5}
          closeToTray={true}
          desktopNotifications={true}
          autoCheckUpdates={true}
          defaultSendAccountId={null}
          onChangeSection={vi.fn()}
          onSetRemoteImagePolicy={vi.fn()}
          onSetBlockTrackingPixels={onToggle}
          onSetThemePref={vi.fn()}
          onSetAccent={vi.fn()}
          onSetDensity={vi.fn()}
          onSetLayout={vi.fn()}
          onSetShortcutScheme={vi.fn()}
          onSetFontSize={vi.fn()}
          onSetCollapseQuotesDefault={vi.fn()}
          onSetMarkReadDelayMs={vi.fn()}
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
        />
      </I18nProvider>,
    );
    const toggle = screen.getByRole("switch", { name: "始终拦截追踪像素" });
    expect(toggle.getAttribute("aria-checked")).toBe("true");
    fireEvent.click(toggle);
    expect(onToggle).toHaveBeenCalledWith(false);
  });
});
