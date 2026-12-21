import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  ReadingPane,
  adaptHtmlForDarkPaper,
  applyTextNodeHighlights,
  buildSandboxedSrcDoc,
  extractHighlightTerms,
  formatPlaintextToSafeHtml,
  prepareBodyHtmlWithRemoteImages,
  safeEmlFilename,
} from "../components/ReadingPane";
import type { RenderedMessage } from "../types";

function sampleDetail(overrides?: Partial<RenderedMessage>): RenderedMessage {
  return {
    header: {
      id: "msg_rp_1",
      account_id: "acc1",
      folder_id: "inbox",
      imap_uid: 101,
      rfc_message_id: "<rp1@example.com>",
      in_reply_to: null,
      references: [],
      thread_id: "thr_rp_1",
      subject: "增值税发票与远程图片测试",
      from_name: "发件人",
      from_addr: "sender@example.com",
      to_addrs: "alice@example.com",
      cc_addrs: "",
      date_ts: 1797750000,
      snippet: "测试摘要",
      is_read: true,
      is_starred: false,
      has_attachment: false,
      size_bytes: 1024,
      eml_rel_path: "Mail/acc1/INBOX/2026-12/msg_rp_1.eml",
      content_sha256: "sha_rp",
      sync_state: "full",
    },
    text_body: "你好，请核对增值税发票。",
    sanitized_html:
      '<p>请查看<img src="https://cdn.example.com/logo.png" alt="徽标" />，点击<a href="https://example.com/report">报告</a>或<a href="mailto:help@example.com?subject=咨询">联系</a>或<a href="javascript:alert(1)">危险</a>。</p>',
    attachments: [],
    labels: [],
    thread: [],
    reply_to: null,
    ...overrides,
  };
}

describe("ReadingPane helpers & sandbox behaviors", () => {
  afterEach(() => {
    cleanup();
    clearMocks();
  });

  it("extracts search highlight terms excluding DSL qualifiers and negative filters", () => {
    expect(extractHighlightTerms('from:alice@qq.com -垃圾 发票 "预算" after:2026-01-01')).toEqual([
      "发票",
      "预算",
    ]);
  });

  it("highlights text nodes without corrupting HTML attributes or style blocks", () => {
    const out = applyTextNodeHighlights(
      '<div><style>.发票{color:red}</style><p class="发票">请查收2026发票明细</p></div>',
      ["发票"],
    );
    expect(out).toContain("<style>.发票{color:red}</style>");
    expect(out).toContain('<mark class="rf-hl">发票</mark>');
    expect(out).toContain('class="发票"');
  });

  it("enforces strict iframe CSP, strips scripts/events, and sets dark paper & quote collapse CSS", () => {
    const srcDoc = buildSandboxedSrcDoc(
      '<p onclick="alert(1)">内容</p><script>alert(2)</script><blockquote>引用</blockquote>',
      15,
      true,
      true,
      ["内容"],
    );
    expect(srcDoc).toContain(
      '<meta http-equiv="Content-Security-Policy" content="default-src \'none\'; img-src data: cid:; style-src \'unsafe-inline\';" />',
    );
    expect(srcDoc).not.toContain("<script");
    expect(srcDoc).not.toContain("onclick");
    expect(srcDoc).toContain("color-scheme: dark;");
    expect(srcDoc).toContain("display: none;");
    expect(srcDoc).toContain('<mark class="rf-hl">内容</mark>');
  });

  it("blocks untrusted remote images cleanly and resolves trusted data URIs", () => {
    const blocked = prepareBodyHtmlWithRemoteImages(
      '<p><img src="https://tracker.example.com/p.png"></p>',
      "fallback",
      false,
      {},
    );
    expect(blocked.html).not.toContain("https://tracker.example.com/p.png");
    expect(blocked.html).toContain('alt="[已拦截远程图片]"');

    const allowed = prepareBodyHtmlWithRemoteImages(
      '<p><img src="https://tracker.example.com/p.png"></p>',
      "fallback",
      true,
      { "https://tracker.example.com/p.png": "data:image/png;base64,AAAA" },
    );
    expect(allowed.html).toContain('src="data:image/png;base64,AAAA"');
    expect(safeEmlFilename("a/b:c?d", "id1")).toBe("a_b_c_d.eml");
  });

  it("gates remote image fetch by sender trust and intercepts mailto/http/unsafe links inside iframe", async () => {
    const fetchedUrls: string[][] = [];
    const openedUrls: string[] = [];

    mockIPC((cmd, args) => {
      if (cmd === "fetch_remote_images") {
        const urls = (args as { urls: string[] }).urls;
        fetchedUrls.push(urls);
        return { "https://cdn.example.com/logo.png": "data:image/png;base64,AA==" };
      }
      if (cmd === "open_external_url") {
        openedUrls.push((args as { url: string }).url);
        return null;
      }
      if (cmd === "get_draft") return null;
      return null;
    });

    const onMailto = vi.fn();
    const { rerender } = render(
      <ReadingPane
        detail={sampleDetail()}
        allLabels={[]}
        trustedSenders={[]}
        resolvedTheme="light"
        fontSize={14}
        onZoom={vi.fn()}
        onSelectMessage={vi.fn()}
        onReply={vi.fn()}
        onMailto={onMailto}
        onQuickSend={vi.fn(async () => {})}
        onTrustSender={vi.fn(async () => {})}
        onToggleStar={vi.fn()}
        onToggleRead={vi.fn()}
        onToggleLabel={vi.fn(async () => {})}
        onClickLabelFilter={vi.fn()}
        onMoveRole={vi.fn()}
      />,
    );

    expect(await screen.findByText("已拦截 1 张远程图片以保护隐私")).toBeTruthy();
    expect(fetchedUrls).toHaveLength(0);

    // Trusting the sender triggers fetch_remote_images via real IPC wrapper
    rerender(
      <ReadingPane
        detail={sampleDetail()}
        allLabels={[]}
        trustedSenders={["sender@example.com"]}
        resolvedTheme="light"
        fontSize={14}
        onZoom={vi.fn()}
        onSelectMessage={vi.fn()}
        onReply={vi.fn()}
        onMailto={onMailto}
        onQuickSend={vi.fn(async () => {})}
        onTrustSender={vi.fn(async () => {})}
        onToggleStar={vi.fn()}
        onToggleRead={vi.fn()}
        onToggleLabel={vi.fn(async () => {})}
        onClickLabelFilter={vi.fn()}
        onMoveRole={vi.fn()}
      />,
    );

    await waitFor(() =>
      expect(fetchedUrls).toEqual([["https://cdn.example.com/logo.png"]]),
    );

    // Inspect iframe link interception (mailto:, https://, javascript:)
    const iframe = screen.getByTitle("邮件正文") as HTMLIFrameElement;
    expect(iframe.getAttribute("sandbox")).toBe("allow-same-origin");

    const doc = iframe.contentDocument!;
    doc.open();
    doc.write(
      '<html><body><a id="l_mailto" href="mailto:help@example.com?subject=%E5%92%A8%E8%AF%A2">m</a>' +
        '<a id="l_https" href="https://example.com/report">h</a>' +
        '<a id="l_js" href="javascript:alert(1)">j</a></body></html>',
    );
    doc.close();
    fireEvent.load(iframe);

    doc.getElementById("l_mailto")!.click();
    expect(onMailto).toHaveBeenCalledWith("help@example.com", "咨询");

    doc.getElementById("l_https")!.click();
    await waitFor(() => expect(openedUrls).toEqual(["https://example.com/report"]));

    doc.getElementById("l_js")!.click();
    expect(openedUrls).toEqual(["https://example.com/report"]);
  });

  it("isolates remote image trust per sender in Conversation Mode", async () => {
    const fetchedUrls: string[][] = [];
    mockIPC((cmd, args) => {
      if (cmd === "fetch_remote_images") {
        const urls = (args as { urls: string[] }).urls;
        fetchedUrls.push(urls);
        return { "https://trusted.example.com/ok.png": "data:image/png;base64,AA==" };
      }
      if (cmd === "get_draft") return null;
      return null;
    });

    const base = sampleDetail();
    const convDetail: RenderedMessage = {
      ...base,
      header: { ...base.header, id: "m_trusted", from_addr: "colleague@company.com" },
      sanitized_html: '<p>Hi <img src="https://trusted.example.com/ok.png" /></p>',
      thread: [
        {
          header: { ...base.header, id: "m_evil", from_addr: "tracker@evil.com" },
          text_body: "promo",
          sanitized_html: '<p>Promo <img src="https://evil.com/pixel.png" /></p>',
          attachments: [],
          body_loaded: true,
        },
        {
          header: { ...base.header, id: "m_trusted", from_addr: "colleague@company.com" },
          text_body: "reply",
          sanitized_html: '<p>Hi <img src="https://trusted.example.com/ok.png" /></p>',
          attachments: [],
          body_loaded: true,
        },
      ],
    };

    const onTrustSender = vi.fn(async () => {});
    render(
      <ReadingPane
        detail={convDetail}
        allLabels={[]}
        trustedSenders={["colleague@company.com"]}
        resolvedTheme="light"
        fontSize={14}
        conversationMode
        onZoom={vi.fn()}
        onSelectMessage={vi.fn()}
        onReply={vi.fn()}
        onMailto={vi.fn()}
        onQuickSend={vi.fn(async () => {})}
        onTrustSender={onTrustSender}
        onToggleStar={vi.fn()}
        onToggleRead={vi.fn()}
        onToggleLabel={vi.fn(async () => {})}
        onClickLabelFilter={vi.fn()}
        onMoveRole={vi.fn()}
      />,
    );

    // Trusted sender's image loads, while untrusted sender's tracking pixel stays blocked
    await waitFor(() =>
      expect(fetchedUrls).toEqual([["https://trusted.example.com/ok.png"]]),
    );
    expect(await screen.findByText("已拦截 1 张远程图片以保护隐私")).toBeTruthy();

    // Clicking "总是信任此发件人" must trust the blocked sender, NOT the already-trusted selected sender
    fireEvent.click(screen.getByText("总是信任此发件人"));
    expect(onTrustSender).toHaveBeenCalledWith("tracker@evil.com");
  });

  it("lazy-loads collapsed thread item body only when expanded", async () => {
    const lazyCalls: string[] = [];
    const base = sampleDetail();
    mockIPC((cmd, args) => {
      if (cmd === "get_thread_item_body") {
        const messageId = (args as { messageId?: string; message_id?: string }).messageId ?? (args as { message_id?: string }).message_id ?? "";
        lazyCalls.push(messageId);
        return {
          header: { ...base.header, id: messageId, is_read: true, from_name: "历史发件人", snippet: "历史摘要" },
          text_body: "懒加载历史正文内容",
          sanitized_html: "<p>懒加载历史正文内容</p>",
          attachments: [],
          body_loaded: true,
        };
      }
      if (cmd === "get_draft") return null;
      return null;
    });

    const convDetail: RenderedMessage = {
      ...base,
      header: { ...base.header, id: "m_latest", is_read: true },
      sanitized_html: "<p>最新一封正文</p>",
      thread: [
        {
          header: {
            ...base.header,
            id: "m_older_collapsed",
            is_read: true,
            from_name: "历史发件人",
            snippet: "历史摘要",
            has_attachment: true,
          },
          text_body: "",
          sanitized_html: null,
          attachments: [],
          body_loaded: false,
        },
        {
          header: { ...base.header, id: "m_latest", is_read: true, from_name: "当前发件人" },
          text_body: "最新一封正文",
          sanitized_html: "<p>最新一封正文</p>",
          attachments: [],
          body_loaded: true,
        },
      ],
    };

    render(
      <ReadingPane
        detail={convDetail}
        allLabels={[]}
        trustedSenders={[]}
        resolvedTheme="light"
        fontSize={14}
        conversationMode
        onZoom={vi.fn()}
        onSelectMessage={vi.fn()}
        onReply={vi.fn()}
        onMailto={vi.fn()}
        onQuickSend={vi.fn(async () => {})}
        onTrustSender={vi.fn(async () => {})}
        onToggleStar={vi.fn()}
        onToggleRead={vi.fn()}
        onToggleLabel={vi.fn(async () => {})}
        onClickLabelFilter={vi.fn()}
        onMoveRole={vi.fn()}
      />,
    );

    // Older collapsed card should NOT trigger get_thread_item_body on initial render.
    expect(screen.getByText("历史摘要")).toBeTruthy();
    expect(lazyCalls).toEqual([]);

    // Expanding the collapsed card triggers get_thread_item_body once.
    fireEvent.click(screen.getByText("历史发件人"));
    await waitFor(() => expect(lazyCalls).toEqual(["m_older_collapsed"]));
    await waitFor(() => {
      const cardIframe = screen.getAllByTitle(/邮件/)[0] as HTMLIFrameElement;
      expect(cardIframe.getAttribute("srcdoc")).toContain("懒加载历史正文内容");
    });
  });

  it("remaps light containers and dark text in dark paper mode while preserving CTA button contrast", () => {
    const html =
      '<div id="card" style="background-color: #ffffff; color: #111111;">' +
      '<p id="body" style="color: rgb(30, 30, 30);">正文</p>' +
      '<p id="muted" style="color: #666666;">次要说明</p>' +
      '<a id="cta" style="background-color: #1a73e8; color: #ffffff;" href="https://example.com">立即查看</a>' +
      "</div>";
    const doc = new DOMParser().parseFromString(html, "text/html");
    adaptHtmlForDarkPaper(doc);

    expect(doc.getElementById("card")!.style.backgroundColor).toBe("rgb(25, 25, 25)");
    expect(doc.getElementById("body")!.style.color).toBe("rgb(234, 234, 234)");
    expect(doc.getElementById("muted")!.style.color).toBe("rgb(184, 184, 184)");
    expect(doc.getElementById("cta")!.style.backgroundColor).toBe("rgb(26, 115, 232)");
    expect(doc.getElementById("cta")!.style.color).toBe("rgb(255, 255, 255)");

    // Pale slate surface (#f8fafc) with dark ink (#0f172a) must also adapt cleanly
    const slateDoc = new DOMParser().parseFromString(
      '<div style="background-color:#f8fafc;color:#0f172a"><h2 style="color:#0f172a">Digest</h2></div>',
      "text/html",
    );
    adaptHtmlForDarkPaper(slateDoc);
    expect(slateDoc.querySelector("div")!.style.backgroundColor).toBe("rgb(25, 25, 25)");
    expect(slateDoc.querySelector("h2")!.style.color).not.toBe("rgb(15, 23, 42)");
  });

  it("formats plaintext links and quote blocks and hides blocked 1x1 tracking pixels", () => {
    const plain = formatPlaintextToSafeHtml("请访问 https://example.com/a?b=1。\n> 第一行引用\n> 第二行引用");
    expect(plain).toContain('<a href="https://example.com/a?b=1">https://example.com/a?b=1</a>。');
    expect(plain).toContain('<blockquote class="rf-quote rf-plain-quote">');

    const masked = prepareBodyHtmlWithRemoteImages(
      '<p><img src="https://tracker.example.com/pixel.gif" width="1" height="1" /><img src="https://cdn.example.com/banner.png" /></p>',
      "",
      false,
      {},
    );
    expect(masked.html).toContain("display: none");
    expect(masked.html).toContain('data-rf-blocked="1"');
  });

  it("filters CID-referenced inline images from AttachmentStrip and forwards mailto cc/body", async () => {
    mockIPC((cmd) => {
      if (cmd === "get_draft") return null;
      return null;
    });
    const onMailto = vi.fn();
    const detailWithInline = sampleDetail({
      sanitized_html: '<p>Hi <img src="cid:sig@rf" /></p>',
      attachments: [
        {
          id: "att_inline",
          message_id: "msg_rp_1",
          filename: "sig.png",
          content_type: "image/png",
          size_bytes: 512,
          content_id: "<sig@rf>",
          part_index: 0,
          imap_section: null,
          is_cached: true,
        },
        {
          id: "att_pdf",
          message_id: "msg_rp_1",
          filename: "contract.pdf",
          content_type: "application/pdf",
          size_bytes: 2048,
          content_id: null,
          part_index: 1,
          imap_section: null,
          is_cached: true,
        },
      ],
    });
    render(
      <ReadingPane
        detail={detailWithInline}
        allLabels={[]}
        trustedSenders={[]}
        resolvedTheme="light"
        fontSize={14}
        onZoom={vi.fn()}
        onSelectMessage={vi.fn()}
        onReply={vi.fn()}
        onMailto={onMailto}
        onQuickSend={vi.fn(async () => {})}
        onTrustSender={vi.fn(async () => {})}
        onToggleStar={vi.fn()}
        onToggleRead={vi.fn()}
        onToggleLabel={vi.fn(async () => {})}
        onClickLabelFilter={vi.fn()}
        onMoveRole={vi.fn()}
      />,
    );

    expect(screen.getByText("contract.pdf")).toBeTruthy();
    expect(screen.queryByText("sig.png")).toBeNull();

    const iframe = screen.getByTitle("邮件正文") as HTMLIFrameElement;
    const doc = iframe.contentDocument!;
    doc.open();
    doc.write('<html><body><a id="m2" href="mailto:bob@example.com?cc=c@example.com&body=Hello">m2</a></body></html>');
    doc.close();
    fireEvent.load(iframe);
    doc.getElementById("m2")!.click();
    expect(onMailto).toHaveBeenCalledWith("bob@example.com", undefined, {
      cc: "c@example.com",
      bcc: undefined,
      body: "Hello",
    });
  });

  it("renders headers_only & body_only hydration banners and opens attachment on double click", async () => {
    const hydrateCalls: Array<{ messageId: string; downloadFull: boolean }> = [];
    const openedAttachments: Array<{ messageId: string; partIndex: number; filename: string }> = [];
    const previewCalls: number[] = [];

    mockIPC((cmd, args) => {
      if (cmd === "get_draft") return null;
      if (cmd === "read_attachment_preview") {
        previewCalls.push(1);
        return {
          filename: "report.pdf",
          content_type: "application/pdf",
          size_bytes: 2048,
          kind: "unsupported",
          data_uri: null,
          text_content: null,
          message: null,
        };
      }
      if (cmd === "open_attachment_with_system_app") {
        const a = args as { messageId: string; partIndex: number; filename: string };
        openedAttachments.push(a);
        return `C:\\cache\\${a.filename}`;
      }
      return null;
    });

    const onHydrateMessage = vi.fn(async (messageId: string, downloadFull: boolean) => {
      hydrateCalls.push({ messageId, downloadFull });
    });

    const headersOnly = sampleDetail({
      header: {
        ...sampleDetail().header,
        id: "msg_hdr_only",
        sync_state: "headers_only",
        eml_rel_path: "",
      },
      text_body: "",
      sanitized_html: null,
    });

    const { rerender } = render(
      <ReadingPane
        detail={headersOnly}
        allLabels={[]}
        trustedSenders={[]}
        resolvedTheme="light"
        fontSize={14}
        onHydrateMessage={onHydrateMessage}
        onZoom={vi.fn()}
        onSelectMessage={vi.fn()}
        onReply={vi.fn()}
        onMailto={vi.fn()}
        onQuickSend={vi.fn(async () => {})}
        onTrustSender={vi.fn(async () => {})}
        onToggleStar={vi.fn()}
        onToggleRead={vi.fn()}
        onToggleLabel={vi.fn(async () => {})}
        onClickLabelFilter={vi.fn()}
        onMoveRole={vi.fn()}
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: "下载正文" }));
    await waitFor(() =>
      expect(hydrateCalls).toContainEqual({ messageId: "msg_hdr_only", downloadFull: false }),
    );

    const bodyOnlyWithUncached = sampleDetail({
      header: {
        ...sampleDetail().header,
        id: "msg_body_only",
        sync_state: "body_only",
        eml_rel_path: "",
      },
      attachments: [
        {
          id: "att_uncached",
          message_id: "msg_body_only",
          filename: "report.pdf",
          content_type: "application/pdf",
          size_bytes: 2048,
          content_id: null,
          part_index: 0,
          imap_section: "2",
          is_cached: false,
        },
      ],
    });

    rerender(
      <ReadingPane
        detail={bodyOnlyWithUncached}
        allLabels={[]}
        trustedSenders={[]}
        resolvedTheme="light"
        fontSize={14}
        onHydrateMessage={onHydrateMessage}
        onZoom={vi.fn()}
        onSelectMessage={vi.fn()}
        onReply={vi.fn()}
        onMailto={vi.fn()}
        onQuickSend={vi.fn(async () => {})}
        onTrustSender={vi.fn(async () => {})}
        onToggleStar={vi.fn()}
        onToggleRead={vi.fn()}
        onToggleLabel={vi.fn(async () => {})}
        onClickLabelFilter={vi.fn()}
        onMoveRole={vi.fn()}
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: "下载完整原件 (.eml)" }));
    await waitFor(() =>
      expect(hydrateCalls).toContainEqual({ messageId: "msg_body_only", downloadFull: true }),
    );

    const chip = screen.getByText("report.pdf").closest("button")!;
    fireEvent.click(chip);
    fireEvent.doubleClick(chip);

    await waitFor(() =>
      expect(openedAttachments).toEqual([
        { messageId: "msg_body_only", partIndex: 0, filename: "report.pdf" },
      ]),
    );
    expect(previewCalls.length).toBe(0);
  });
});
