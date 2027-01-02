import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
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
import type { Account, Folder, RenderedMessage } from "../types";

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
      sender_auth: "pass",
    },
    text_body: "你好，请核对增值税发票。",
    sanitized_html:
      '<p>请查看<img src="https://cdn.example.com/logo.png" alt="徽标" />，点击<a href="https://example.com/report">报告</a>或<a href="mailto:help@example.com?subject=咨询">联系</a>或<a href="javascript:alert(1)">危险</a>。</p>',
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
      '<meta http-equiv="Content-Security-Policy" content="default-src \'none\'; img-src data: cid:; style-src \'unsafe-inline\'; base-uri \'none\'; form-action \'none\';" />',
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
    const { container, rerender } = render(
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
          reply_to: null,
          warnings: [],
        },
        {
          header: { ...base.header, id: "m_trusted", from_addr: "colleague@company.com" },
          text_body: "reply",
          sanitized_html: '<p>Hi <img src="https://trusted.example.com/ok.png" /></p>',
          attachments: [],
          body_loaded: true,
          reply_to: null,
          warnings: [],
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
          reply_to: null,
          warnings: [],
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
          reply_to: null,
          warnings: [],
        },
        {
          header: { ...base.header, id: "m_latest", is_read: true, from_name: "当前发件人" },
          text_body: "最新一封正文",
          sanitized_html: "<p>最新一封正文</p>",
          attachments: [],
          body_loaded: true,
          reply_to: null,
          warnings: [],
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

    expect(doc.getElementById("card")!.style.backgroundColor).toBe("rgb(29, 29, 32)");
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
    expect(slateDoc.querySelector("div")!.style.backgroundColor).toBe("rgb(29, 29, 32)");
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
          is_inline: true,
        },
        {
          id: "att_inline_no_cid",
          message_id: "msg_rp_1",
          filename: "image001.png",
          content_type: "image/png",
          size_bytes: 379,
          content_id: null,
          part_index: 1,
          imap_section: "1.2",
          is_cached: false,
          is_inline: true,
        },
        {
          id: "att_pdf",
          message_id: "msg_rp_1",
          filename: "contract.pdf",
          content_type: "application/pdf",
          size_bytes: 2048,
          content_id: null,
          part_index: 2,
          imap_section: null,
          is_cached: true,
          is_inline: false,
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
    expect(screen.queryByText("image001.png")).toBeNull();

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
        sender_auth: "unverifiable",
        eml_rel_path: "",
      },
      text_body: "",
      sanitized_html: null,
    });

    const { container, rerender } = render(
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

    // headers_only without error shows only "加载正文" (fallback full-message button stays hidden)
    expect(screen.queryByRole("button", { name: "改为加载完整邮件" })).toBeNull();
    expect(screen.queryByRole("button", { name: "下载完整原件 (.eml)" })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "加载正文" }));
    await waitFor(() =>
      expect(hydrateCalls).toContainEqual({ messageId: "msg_hdr_only", downloadFull: false }),
    );

    const bodyOnlyWithUncached = sampleDetail({
      header: {
        ...sampleDetail().header,
        id: "msg_body_only",
        sync_state: "body_only",
        sender_auth: "unverifiable",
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
          is_inline: false,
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

    // body_only without missing inline images no longer shows the redundant full-.eml banner
    expect(screen.queryByRole("button", { name: "下载完整原件 (.eml)" })).toBeNull();
    expect(container.querySelector(".rf-inline-img-bar")).toBeNull();

    // Attachment bar sits below .rf-reading-head (never duplicated inside header) with count, total size, Save All, and cloud indicator
    expect(container.querySelector(".rf-reading-head .rf-attach-strip")).toBeNull();
    const attachBar = container.querySelector(".rf-reading-attach-bar");
    expect(attachBar).toBeTruthy();
    expect(screen.getByText("1 个附件 · 2.0 KB")).toBeTruthy();
    expect(screen.getByRole("button", { name: "全部保存" })).toBeTruthy();
    expect(attachBar?.querySelector(".rf-attach-cloud-icon")).toBeTruthy();

    // "仅正文" pill carries an explanatory hover tooltip without extra controls
    const bodyOnlyPill = screen.getByText("仅正文").closest(".rf-hdr-sync-pill");
    expect(bodyOnlyPill?.getAttribute("title")).toContain("本地仅缓存正文");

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

  it("supports collapsible recipient header, self/duplicate/reply-to hints, inline filter, and address hyperlinks", async () => {
    const accounts: Account[] = [
      {
        id: "acc1",
        kind: "imap",
        email: "me@corp.sa",
        display_name: "Me",
        imap_host: "imap.corp.sa",
        imap_port: 993,
        imap_tls: "implicit_tls",
        smtp_host: "smtp.corp.sa",
        smtp_port: 465,
        smtp_tls: "implicit_tls",
        username: "me@corp.sa",
        send_imap_id: false,
        auto_append_sent: true,
      },
    ];
    const folders: Folder[] = [
      {
        id: "inbox",
        account_id: "acc1",
        imap_name: "INBOX",
        display_name: "收件箱",
        role: "inbox",
        uid_validity: 1,
        last_uid: 10,
        unread_count: 1,
      },
    ];
    const toList = [
      "a1@corp.sa",
      "a2@corp.sa",
      "me@corp.sa",
      "dup@partner.cn <dup@partner.cn>",
      "a5@corp.sa",
      "a6@corp.sa",
      "a7@corp.sa",
      "a8@corp.sa",
    ].join(", ");
    const ccList = ["dup@partner.cn", "c1@vendor.ae", "c2@vendor.ae", "c3@gmail.com"].join(", ");
    const detailMany = sampleDetail({
      header: {
        ...sampleDetail().header,
        from_name: "boss@fake-corp.com",
        from_addr: "real@other.net",
        to_addrs: toList,
        cc_addrs: ccList,
        size_bytes: 2048,
      },
      reply_to: "reply@diff.org",
    });

    mockIPC((cmd) => {
      if (cmd === "get_draft") return null;
      if (cmd === "list_contacts") return [];
      return null;
    });

    const onMailto = vi.fn();
    const onSelectFolder = vi.fn();
    render(
      <ReadingPane
        detail={detailMany}
        allLabels={[]}
        trustedSenders={[]}
        accounts={accounts}
        folders={folders}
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
        onSelectFolder={onSelectFolder}
      />,
    );

    // Collapsed by default: shows summary count badges and Me badge
    const expandBtn = screen.getByRole("button", { name: "展开收发件人" });
    expect(expandBtn.getAttribute("aria-expanded")).toBe("false");
    expect(screen.getByText("我")).toBeTruthy();
    expect(screen.getByText("等 8 人")).toBeTruthy();
    expect(screen.getByText("4 人")).toBeTruthy();

    // Clicking address link calls onMailto without expanding header
    fireEvent.click(screen.getByRole("link", { name: /a1@corp\.sa/ }));
    expect(onMailto).toHaveBeenCalledWith("a1@corp.sa");
    expect(screen.getByRole("button", { name: "展开收发件人" }).getAttribute("aria-expanded")).toBe("false");

    // Expand header
    fireEvent.click(expandBtn);
    expect(screen.getByRole("button", { name: "收起收发件人" }).getAttribute("aria-expanded")).toBe("true");
    expect(screen.getByText("回复地址与发件人不同")).toBeTruthy();
    expect(screen.getByText("显示名包含另一邮箱，请核实真实发件地址")).toBeTruthy();

    // Redundant name==email collapsed cleanly and duplicate in Cc marked .is-dup
    const dupLinks = screen.getAllByRole("link", { name: "dup@partner.cn" });
    expect(dupLinks).toHaveLength(2);
    expect(dupLinks[0].textContent).toBe("dup@partner.cn");
    expect(dupLinks[1].className).toContain("is-dup");

    // Folder pill jumps cleanly
    fireEvent.click(screen.getByRole("button", { name: "收件箱" }));
    expect(onSelectFolder).toHaveBeenCalledWith("acc1", "inbox");

    // Inline filter box appears when >= 10 unique recipients
    const filterInput = screen.getByRole("textbox", { name: "筛选收发件人" });
    fireEvent.change(filterInput, { target: { value: "gmail" } });
    expect(screen.getByRole("link", { name: "c3@gmail.com" }).className).toContain("is-match");
    expect(screen.getByRole("link", { name: "a1@corp.sa" }).className).toContain("is-dimmed");
    fireEvent.keyDown(filterInput, { key: "Escape" });
    expect((filterInput as HTMLInputElement).value).toBe("");
  });

  it("opens address & subject context menus with copy, search, reply-only, deduped contact add, and trust/reject actions", async () => {
    const writeText = vi.fn(async () => {});
    Object.defineProperty(navigator, "clipboard", {
      value: { writeText },
      configurable: true,
    });

    const upsertCalls: unknown[] = [];
    let existingList: Array<{
      id: string;
      display_name: string;
      email: string;
      group_name: string;
      notes: string;
      frequency: number;
      last_used_at: number;
      created_at: number;
    }> = [];

    mockIPC((cmd, args) => {
      if (cmd === "get_draft") return null;
      if (cmd === "list_contacts") return existingList;
      if (cmd === "upsert_contact") {
        upsertCalls.push(args);
        return {
          id: "cnt_new",
          display_name: "Alice",
          email: "alice@example.com",
          group_name: "",
          notes: "",
          frequency: 0,
          last_used_at: 0,
          created_at: 0,
        };
      }
      return null;
    });

    const detailMulti = sampleDetail({
      header: {
        ...sampleDetail().header,
        from_name: "Sender One",
        from_addr: "sender@example.com",
        to_addrs: "Alice <alice@example.com>, bob@partner.cn",
        cc_addrs: "",
        rfc_message_id: "<msg-ctx@example.com>",
        eml_rel_path: "Mail/acc1/INBOX/2026-12/ctx.eml",
      },
    });

    const onReplyToAddress = vi.fn();
    const onSearchAddress = vi.fn();
    const onOpenContacts = vi.fn();
    const onTrustSender = vi.fn(async () => {});
    const onUntrustSender = vi.fn(async () => {});
    const onRejectSender = vi.fn(async () => {});

    const { container, rerender } = render(
      <ReadingPane
        detail={detailMulti}
        allLabels={[]}
        trustedSenders={["sender@example.com"]}
        resolvedTheme="light"
        fontSize={14}
        headerExpanded
        onToggleHeaderExpanded={vi.fn()}
        onZoom={vi.fn()}
        onSelectMessage={vi.fn()}
        onReply={vi.fn()}
        onReplyToAddress={onReplyToAddress}
        onMailto={vi.fn()}
        onSearchAddress={onSearchAddress}
        onOpenContacts={onOpenContacts}
        onQuickSend={vi.fn(async () => {})}
        onTrustSender={onTrustSender}
        onUntrustSender={onUntrustSender}
        onRejectSender={onRejectSender}
        onToggleStar={vi.fn()}
        onToggleRead={vi.fn()}
        onToggleLabel={vi.fn(async () => {})}
        onClickLabelFilter={vi.fn()}
        onMoveRole={vi.fn()}
      />,
    );

    // Right-click sender (already trusted) -> untrust & reject available
    fireEvent.contextMenu(screen.getByRole("link", { name: /Sender One/ }), { clientX: 40, clientY: 60 });
    expect(screen.getByRole("menuitem", { name: "取消信任远程图片" })).toBeTruthy();
    fireEvent.click(screen.getByRole("menuitem", { name: "复制名称与邮箱" }));
    expect(writeText).toHaveBeenLastCalledWith("Sender One <sender@example.com>");

    // Right-click sender again -> reject sender
    fireEvent.contextMenu(screen.getByRole("link", { name: /Sender One/ }), { clientX: 40, clientY: 60 });
    fireEvent.click(screen.getByRole("menuitem", { name: "拒收此发件人（移入垃圾邮件）" }));
    expect(onRejectSender).toHaveBeenCalledWith(detailMulti.header);

    // Right-click recipient row item -> semicolon copy, reply-only, search cc:, add contact (not existing)
    fireEvent.contextMenu(screen.getByRole("link", { name: /Alice/ }), { clientX: 100, clientY: 100 });
    fireEvent.click(screen.getByRole("menuitem", { name: "以分号复制当前行 (2)" }));
    expect(writeText).toHaveBeenLastCalledWith("Alice <alice@example.com>; bob@partner.cn");

    fireEvent.contextMenu(screen.getByRole("link", { name: /Alice/ }), { clientX: 100, clientY: 100 });
    fireEvent.click(screen.getByRole("menuitem", { name: "仅回复 TA" }));
    expect(onReplyToAddress).toHaveBeenCalledWith(detailMulti, "Alice <alice@example.com>");

    fireEvent.contextMenu(screen.getByRole("link", { name: /Alice/ }), { clientX: 100, clientY: 100 });
    fireEvent.click(screen.getByRole("menuitem", { name: "查找抄送 TA 的邮件" }));
    expect(onSearchAddress).toHaveBeenCalledWith("cc:alice@example.com");

    fireEvent.contextMenu(screen.getByRole("link", { name: /Alice/ }), { clientX: 100, clientY: 100 });
    fireEvent.click(screen.getByRole("menuitem", { name: "添加到通讯录" }));
    await waitFor(() => expect(upsertCalls).toHaveLength(1));

    // When contact already exists, menu switches to view-in-contacts and never overwrites notes/group
    existingList = [
      {
        id: "c1",
        display_name: "Alice Saved",
        email: "alice@example.com",
        group_name: "VIP",
        notes: "keep me",
        frequency: 5,
        last_used_at: 100,
        created_at: 10,
      },
    ];
    rerender(
      <ReadingPane
        detail={detailMulti}
        allLabels={[]}
        trustedSenders={[]}
        resolvedTheme="light"
        fontSize={14}
        headerExpanded
        onToggleHeaderExpanded={vi.fn()}
        onZoom={vi.fn()}
        onSelectMessage={vi.fn()}
        onReply={vi.fn()}
        onReplyToAddress={onReplyToAddress}
        onMailto={vi.fn()}
        onSearchAddress={onSearchAddress}
        onOpenContacts={onOpenContacts}
        onQuickSend={vi.fn(async () => {})}
        onTrustSender={onTrustSender}
        onUntrustSender={onUntrustSender}
        onRejectSender={onRejectSender}
        onToggleStar={vi.fn()}
        onToggleRead={vi.fn()}
        onToggleLabel={vi.fn(async () => {})}
        onClickLabelFilter={vi.fn()}
        onMoveRole={vi.fn()}
      />,
    );
    fireEvent.contextMenu(screen.getByRole("link", { name: /Alice/ }), { clientX: 100, clientY: 100 });
    const viewContactItem = await screen.findByRole("menuitem", { name: "在通讯录中查看" });
    fireEvent.click(viewContactItem);
    expect(onOpenContacts).toHaveBeenCalledWith("alice@example.com");
    expect(upsertCalls).toHaveLength(1);

    // Subject right-click menu copies .eml path and dismisses on Escape
    const heading = screen.getByRole("heading", { name: "增值税发票与远程图片测试" });
    fireEvent.contextMenu(heading, { clientX: 80, clientY: 40 });
    fireEvent.click(screen.getByRole("menuitem", { name: "复制 .eml 相对路径" }));
    expect(writeText).toHaveBeenLastCalledWith("Mail/acc1/INBOX/2026-12/ctx.eml");

    fireEvent.contextMenu(heading, { clientX: 80, clientY: 40 });
    expect(screen.getByRole("menu")).toBeTruthy();
    fireEvent.keyDown(window, { key: "Escape" });
    expect(screen.queryByRole("menu")).toBeNull();
  });

  it("collapses long attachment strips, promotes full .eml on BODYSTRUCTURE failure, and opens in-message find bar", () => {
    const manyAtts = Array.from({ length: 6 }, (_, i) => ({
      id: `att_many_${i}`,
      message_id: "msg_phase_a",
      filename: `spec_${i + 1}.pdf`,
      content_type: "application/pdf",
      size_bytes: 1024 * (i + 1),
      content_id: null,
      part_index: i,
      imap_section: `${i + 2}`,
      is_cached: false,
      is_inline: false,
    }));
    const onEditRemoteDraft = vi.fn();
    const d = sampleDetail({
      header: {
        ...sampleDetail().header,
        id: "msg_phase_a",
        folder_id: "fld_drafts",
        sync_state: "headers_only",
        sender_auth: "unverifiable",
        eml_rel_path: "",
      },
      attachments: manyAtts,
      sanitized_html: null,
    });
    render(
      <ReadingPane
        detail={d}
        allLabels={[]}
        trustedSenders={[]}
        folders={[
          {
            id: "fld_drafts",
            account_id: "acc1",
            imap_name: "Drafts",
            display_name: "草稿箱",
            role: "drafts",
            uid_validity: 1,
            last_uid: 1,
            unread_count: 0,
          },
        ]}
        resolvedTheme="dark"
        fontSize={14}
        findTrigger={1}
        hydrationError="imap protocol error: missing BODYSTRUCTURE on server"
        onEditRemoteDraft={onEditRemoteDraft}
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

    // 1. Attachment strip collapses >4 items and expands on click
    expect(screen.getByText("spec_1.pdf")).toBeTruthy();
    expect(screen.queryByText("spec_6.pdf")).toBeNull();
    fireEvent.click(screen.getByText("展开其余 2 个"));
    expect(screen.getByText("spec_6.pdf")).toBeTruthy();

    // 2. Sync badge accurately shows 仅信头 (not 已同步), and fallback full-message button is promoted to primary on error
    expect(screen.getByText("仅信头")).toBeTruthy();
    const fullBtn = screen.getByRole("button", { name: "改为加载完整邮件" });
    expect(fullBtn.className).toContain("rf-btn-primary");

    // 3. Remote draft read-only banner triggers edit callback
    fireEvent.click(screen.getByRole("button", { name: "编辑此草稿" }));
    expect(onEditRemoteDraft).toHaveBeenCalledTimes(1);

    // 4. Ctrl+F find bar is visible
    expect(screen.getByPlaceholderText("在邮件正文中查找...")).toBeTruthy();
  });

  it("manages More actions overflow menu with keyboard navigation, focus return, persistent zoom, and conditional items", async () => {
    const exportedPaths: string[] = [];
    mockIPC((cmd, args) => {
      if (cmd === "get_draft") return null;
      if (cmd === "pick_dialog_path") return "C:\\tmp\\out.eml";
      if (cmd === "export_message_eml") {
        exportedPaths.push(String((args as { destPath?: string }).destPath ?? ""));
        return "C:\\tmp\\out.eml";
      }
      return null;
    });

    const onZoom = vi.fn();
    const onOpenInTab = vi.fn();
    const onViewSource = vi.fn();
    const onToggleDarkSafePaper = vi.fn();

    const base = sampleDetail({
      sanitized_html: "<p>正文</p><blockquote>历史引用</blockquote>",
      one_click_unsubscribe_url: "https://lists.example.com/unsub",
    });
    const convDetail: RenderedMessage = {
      ...base,
      thread: [
        {
          header: { ...base.header, id: "m_prev", is_read: true, from_name: "早先发件人" },
          text_body: "早先内容",
          sanitized_html: "<p>早先内容</p>",
          attachments: [],
          body_loaded: true,
          reply_to: null,
          warnings: [],
        },
        {
          header: base.header,
          text_body: base.text_body,
          sanitized_html: base.sanitized_html,
          attachments: [],
          body_loaded: true,
          reply_to: null,
          warnings: [],
        },
      ],
    };

    const { container, rerender } = render(
      <ReadingPane
        detail={convDetail}
        allLabels={[]}
        trustedSenders={[]}
        resolvedTheme="dark"
        darkSafePaper={false}
        onToggleDarkSafePaper={onToggleDarkSafePaper}
        fontSize={14}
        conversationMode
        onZoom={onZoom}
        onSelectMessage={vi.fn()}
        onOpenInTab={onOpenInTab}
        onViewSource={onViewSource}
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

    // Icon-only collapsible toolbar buttons always expose explicit aria-label
    const toolbar = container.querySelector(".rf-reading-toolbar") as HTMLElement;
    expect(within(toolbar).getByRole("button", { name: "全部回复" }).getAttribute("aria-label")).toBe("全部回复");
    expect(within(toolbar).getByRole("button", { name: "转发" }).getAttribute("aria-label")).toBe("转发");
    expect(within(toolbar).getByRole("button", { name: "标签" }).getAttribute("aria-label")).toBe("标签");
    expect(within(toolbar).getByRole("button", { name: "退订" }).getAttribute("aria-label")).toBe("退订");

    // Open More actions menu
    const moreBtn = screen.getByRole("button", { name: "更多操作" });
    expect(moreBtn.getAttribute("aria-expanded")).toBe("false");
    fireEvent.click(moreBtn);
    expect(moreBtn.getAttribute("aria-expanded")).toBe("true");
    expect(screen.getByRole("menu", { name: "更多操作" })).toBeTruthy();

    // Conditional display & message items are all present
    expect(screen.getByRole("menuitem", { name: "展开引用" })).toBeTruthy();
    expect(screen.getByRole("menuitem", { name: "全部展开" })).toBeTruthy();
    expect(screen.getByRole("menuitemcheckbox", { name: "原色白底" })).toBeTruthy();
    expect(screen.getByRole("menuitem", { name: "在独立标签页中打开" })).toBeTruthy();
    expect(screen.getByRole("menuitem", { name: "导出为 .eml" })).toBeTruthy();
    expect(screen.getByRole("menuitem", { name: /打印/ })).toBeTruthy();
    expect(screen.getByRole("menuitem", { name: /查看原始源码/ })).toBeTruthy();

    // ArrowDown moves focus between menuitems
    const quoteItem = screen.getByRole("menuitem", { name: "展开引用" });
    const expandAllItem = screen.getByRole("menuitem", { name: "全部展开" });
    quoteItem.focus();
    fireEvent.keyDown(window, { key: "ArrowDown" });
    expect(document.activeElement).toBe(expandAllItem);
    fireEvent.keyDown(window, { key: "ArrowUp" });
    expect(document.activeElement).toBe(quoteItem);

    // Zoom buttons do NOT close menu so user can adjust repeatedly
    fireEvent.click(screen.getByRole("menuitem", { name: "放大正文 (Ctrl+Shift+>)" }));
    fireEvent.click(screen.getByRole("menuitem", { name: "缩小正文 (Ctrl+Shift+<)" }));
    expect(onZoom).toHaveBeenNthCalledWith(1, 1);
    expect(onZoom).toHaveBeenNthCalledWith(2, -1);
    expect(screen.getByRole("menu", { name: "更多操作" })).toBeTruthy();

    // Escape closes menu and returns focus to trigger button
    fireEvent.keyDown(window, { key: "Escape" });
    expect(screen.queryByRole("menu", { name: "更多操作" })).toBeNull();
    expect(document.activeElement).toBe(moreBtn);

    // Trigger dark paper toggle
    fireEvent.click(moreBtn);
    fireEvent.click(screen.getByRole("menuitemcheckbox", { name: "原色白底" }));
    expect(onToggleDarkSafePaper).toHaveBeenCalledTimes(1);
    expect(screen.queryByRole("menu", { name: "更多操作" })).toBeNull();

    // Trigger open in tab, view source, and export .eml callbacks
    fireEvent.click(moreBtn);
    fireEvent.click(screen.getByRole("menuitem", { name: "在独立标签页中打开" }));
    expect(onOpenInTab).toHaveBeenCalledWith("msg_rp_1", "增值税发票与远程图片测试");

    fireEvent.click(moreBtn);
    fireEvent.click(screen.getByRole("menuitem", { name: /查看原始源码/ }));
    expect(onViewSource).toHaveBeenCalledTimes(1);

    fireEvent.click(moreBtn);
    fireEvent.click(screen.getByRole("menuitem", { name: "导出为 .eml" }));
    await waitFor(() => expect(exportedPaths).toEqual(["C:\\tmp\\out.eml"]));

    // Conditional items hide when light theme, no quotes, non-conversation, standalone tab, and no onViewSource
    const plainDetail = sampleDetail({ sanitized_html: "<p>纯正文无引用</p>", text_body: "纯正文无引用" });
    rerender(
      <ReadingPane
        detail={plainDetail}
        allLabels={[]}
        trustedSenders={[]}
        resolvedTheme="light"
        fontSize={14}
        isStandaloneTab
        onZoom={onZoom}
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

    fireEvent.click(screen.getByRole("button", { name: "更多操作" }));
    expect(screen.queryByRole("menuitem", { name: "展开引用" })).toBeNull();
    expect(screen.queryByRole("menuitem", { name: "全部展开" })).toBeNull();
    expect(screen.queryByRole("menuitemcheckbox", { name: "原色白底" })).toBeNull();
    expect(screen.queryByRole("menuitem", { name: "在独立标签页中打开" })).toBeNull();
    expect(screen.queryByRole("menuitem", { name: /查看原始源码/ })).toBeNull();
    expect(screen.getByRole("menuitem", { name: "导出为 .eml" })).toBeTruthy();
    expect(screen.getByRole("menuitem", { name: /打印/ })).toBeTruthy();
  });

  it("A2: prepareBodyHtmlWithRemoteImages matches Rust display_text selection rules", () => {
    // Non-empty sanitized HTML -> HTML mode (even when text_body exists)
    const htmlChosen = prepareBodyHtmlWithRemoteImages(
      "<p>HTML body</p>",
      "Plain body",
      false,
      {},
    );
    expect(htmlChosen.isPlainText).toBe(false);

    // Image-only sanitized HTML -> still HTML mode
    const imgOnly = prepareBodyHtmlWithRemoteImages(
      '<img src="https://cdn.example.com/banner.png" />',
      "",
      false,
      {},
    );
    expect(imgOnly.isPlainText).toBe(false);

    // Null or whitespace-only sanitized HTML -> plaintext fallback
    expect(prepareBodyHtmlWithRemoteImages(null, "Plain body", false, {}).isPlainText).toBe(true);
    expect(prepareBodyHtmlWithRemoteImages("   \n ", "Plain body", false, {}).isPlainText).toBe(true);
  });

  it("A3 Decision 1: trusted sender only auto-loads remote images when sender_auth is pass across single, thread, and print paths", async () => {
    const fetchedUrls: string[][] = [];
    mockIPC((cmd, args) => {
      if (cmd === "fetch_remote_images") {
        const urls = (args as { urls: string[] }).urls;
        fetchedUrls.push(urls);
        return { "https://cdn.example.com/logo.png": "data:image/png;base64,AA==" };
      }
      if (cmd === "get_draft") return null;
      return null;
    });

    const base = sampleDetail();
    // 1. Trusted sender + unverifiable -> MUST NOT auto-load, shows neutral copy, manual click loads
    const unvDetail: RenderedMessage = {
      ...base,
      header: { ...base.header, id: "msg_auth_unv", sender_auth: "unverifiable" },
    };
    const { rerender } = render(
      <ReadingPane
        detail={unvDetail}
        allLabels={[]}
        trustedSenders={["sender@example.com"]}
        resolvedTheme="light"
        fontSize={14}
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

    expect(
      await screen.findByText("无法验证发件人，图片未自动加载（已拦截 1 张远程图片）"),
    ).toBeTruthy();
    expect(fetchedUrls).toHaveLength(0);

    // Print path must also keep remote image blocked for unverifiable trusted sender
    fireEvent.click(screen.getByRole("button", { name: "更多操作" }));
    fireEvent.click(screen.getByRole("menuitem", { name: /打印/ }));
    const printFrames1 = document.querySelectorAll("iframe[srcdoc]");
    const lastPrintDoc1 = printFrames1[printFrames1.length - 1]?.getAttribute("srcdoc") ?? "";
    expect(lastPrintDoc1).toContain("data-rf-blocked");
    expect(lastPrintDoc1).not.toContain("data:image/png;base64,AA==");

    // Manual "本次显示" loads images for this message
    fireEvent.click(screen.getByRole("button", { name: "本次显示" }));
    await waitFor(() => expect(fetchedUrls).toEqual([["https://cdn.example.com/logo.png"]]));

    // 2. Trusted sender + fail in Conversation Mode -> MUST NOT auto-load, shows warning copy
    fetchedUrls.length = 0;
    const failDetail: RenderedMessage = {
      ...base,
      header: { ...base.header, id: "msg_auth_fail", sender_auth: "fail" },
      thread: [
        {
          header: { ...base.header, id: "msg_auth_fail", sender_auth: "fail" },
          text_body: base.text_body,
          sanitized_html: base.sanitized_html,
          attachments: [],
          body_loaded: true,
          reply_to: null,
          warnings: [],
        },
      ],
    };
    rerender(
      <ReadingPane
        detail={failDetail}
        allLabels={[]}
        trustedSenders={["sender@example.com"]}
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
    expect(
      await screen.findByText("发件人认证未通过，图片未自动加载（已拦截 1 张远程图片）"),
    ).toBeTruthy();
    expect(fetchedUrls).toHaveLength(0);

    // 3. Trusted sender + pass -> auto-loads without manual click
    const passDetail: RenderedMessage = {
      ...base,
      header: { ...base.header, id: "msg_auth_pass", sender_auth: "pass" },
    };
    rerender(
      <ReadingPane
        detail={passDetail}
        allLabels={[]}
        trustedSenders={["sender@example.com"]}
        resolvedTheme="light"
        fontSize={14}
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
    await waitFor(() => expect(fetchedUrls).toEqual([["https://cdn.example.com/logo.png"]]));
  });

  it("blocks replying to an unloaded thread card when loading its body fails (Batch 0.2)", async () => {
    mockIPC((cmd) => {
      if (cmd === "get_draft") return null;
      if (cmd === "get_thread_item_body") throw new Error("disk read error");
      return null;
    });

    const onReply = vi.fn();
    const base = sampleDetail();
    const detail: RenderedMessage = {
      ...base,
      thread: [
        {
          header: { ...base.header, id: "m_unloaded_old", from_name: "Old Sender", from_addr: "old@example.com" },
          text_body: "",
          sanitized_html: null,
          attachments: [],
          body_loaded: false,
          reply_to: null,
          warnings: [],
        },
        {
          header: base.header,
          text_body: base.text_body,
          sanitized_html: base.sanitized_html,
          attachments: [],
          body_loaded: true,
          reply_to: null,
          warnings: [],
        },
      ],
    };

    render(
      <ReadingPane
        detail={detail}
        allLabels={[]}
        trustedSenders={[]}
        resolvedTheme="light"
        fontSize={14}
        conversationMode
        onZoom={vi.fn()}
        onSelectMessage={vi.fn()}
        onReply={onReply}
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

    // Expand old unloaded card -> body load fails
    fireEvent.click(screen.getByText("Old Sender"));
    await waitFor(() => expect(screen.getByText("未能加载该封邮件正文")).toBeTruthy());

    // Clicking Reply on the unloaded card must NOT invoke onReply (would drop Reply-To)
    const replyBtns = screen.getAllByTitle("回复此封");
    fireEvent.click(replyBtns[0]);
    await new Promise((r) => setTimeout(r, 30));
    expect(onReply).not.toHaveBeenCalled();
  });

  it("hides attachment bar with zero blank wrapper when there are no visible attachments", () => {
    mockIPC((cmd) => {
      if (cmd === "get_draft") return null;
      return null;
    });

    const d = sampleDetail({
      header: {
        ...sampleDetail().header,
        id: "msg_no_vis_attach",
        sync_state: "body_only",
        has_attachment: false,
      },
      sanitized_html: '<p>正文 <img src="cid:logo1@example" alt="logo" /></p>',
      attachments: [
        {
          id: "att_inline_only",
          message_id: "msg_no_vis_attach",
          filename: "logo.png",
          content_type: "image/png",
          size_bytes: 1200,
          content_id: "<logo1@example>",
          part_index: 0,
          imap_section: null,
          is_cached: true,
          is_inline: true,
        },
      ],
    });

    const { container } = render(
      <ReadingPane
        detail={d}
        allLabels={[]}
        trustedSenders={[]}
        resolvedTheme="light"
        fontSize={14}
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

    expect(container.querySelector(".rf-reading-attach-bar")).toBeNull();
    expect(container.querySelector(".rf-attach-strip")).toBeNull();
    expect(screen.queryByRole("button", { name: "全部保存" })).toBeNull();
  });

  it("coexists compact missing-inline-image bar with attachment bar on body_only messages", async () => {
    mockIPC((cmd) => {
      if (cmd === "get_draft") return null;
      return null;
    });
    const onHydrateMessage = vi.fn(async () => {});
    const d = sampleDetail({
      header: {
        ...sampleDetail().header,
        id: "msg_cid_and_att",
        sync_state: "body_only",
        has_attachment: true,
      },
      sanitized_html: '<p>图表见下：<img src="cid:chart1" /><img src="cid:chart2" /></p>',
      attachments: [
        {
          id: "att_pdf_1",
          message_id: "msg_cid_and_att",
          filename: "报价单.pdf",
          content_type: "application/pdf",
          size_bytes: 51200,
          content_id: null,
          part_index: 0,
          imap_section: "2",
          is_cached: false,
          is_inline: false,
        },
      ],
    });

    const { container } = render(
      <ReadingPane
        detail={d}
        allLabels={[]}
        trustedSenders={[]}
        resolvedTheme="dark"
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

    expect(container.querySelector(".rf-reading-attach-bar")).toBeTruthy();
    expect(screen.getByText("1 个附件 · 50.0 KB")).toBeTruthy();
    expect(container.querySelector(".rf-inline-img-bar")).toBeTruthy();
    expect(screen.getByText("当前正文有 2 张内嵌图片未下载")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "加载内嵌图片" }));
    await waitFor(() => expect(onHydrateMessage).toHaveBeenCalledWith("msg_cid_and_att", true));
  });

  it("opens preview on single click of uncached cloud attachment without writing Downloads, and keeps cloud icon after explicit download", async () => {
    const extractCalls: unknown[] = [];
    const previewCalls: unknown[] = [];
    const pending: { resolve?: (val: string) => void } = {};
    mockIPC((cmd, args) => {
      if (cmd === "get_draft") return null;
      if (cmd === "extract_attachment_to_downloads") {
        extractCalls.push(args);
        return new Promise<string>((resolve) => {
          pending.resolve = resolve;
        });
      }
      if (cmd === "read_attachment_preview") {
        previewCalls.push(args);
        return {
          filename: "cloud_spec.pdf",
          content_type: "text/plain",
          size_bytes: 102400,
          kind: "text",
          data_uri: null,
          text_content: "已从服务器按需取回预览正文",
          message: null,
        };
      }
      return null;
    });

    const d = sampleDetail({
      header: {
        ...sampleDetail().header,
        id: "msg_cloud_click",
        sync_state: "body_only",
        has_attachment: true,
      },
      attachments: [
        {
          id: "att_cloud_1",
          message_id: "msg_cloud_click",
          filename: "cloud_spec.pdf",
          content_type: "application/pdf",
          size_bytes: 102400,
          content_id: null,
          part_index: 0,
          imap_section: "2",
          is_cached: false,
          is_inline: false,
        },
      ],
    });

    const { container } = render(
      <ReadingPane
        detail={d}
        allLabels={[]}
        trustedSenders={[]}
        resolvedTheme="light"
        fontSize={14}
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

    const cardBtn = screen.getByText("cloud_spec.pdf").closest("button")!;
    expect(container.querySelector(".rf-attach-cloud-icon")).toBeTruthy();

    // Single click opens in-app preview modal and NEVER writes to Downloads
    fireEvent.click(cardBtn);
    await waitFor(() => expect(previewCalls.length).toBe(1), { timeout: 1500 });
    expect(extractCalls.length).toBe(0);
    expect(await screen.findByText("已从服务器按需取回预览正文")).toBeTruthy();

    // Close preview modal
    fireEvent.click(screen.getByRole("button", { name: "关闭预览" }));

    // Explicit Download button writes to Downloads and shows in-progress, while cloud icon stays per is_cached=false
    fireEvent.click(screen.getByRole("button", { name: "下载 cloud_spec.pdf" }));
    await waitFor(() => expect(screen.getByText("正在下载...")).toBeTruthy());
    expect(extractCalls.length).toBe(1);

    pending.resolve?.("C:\\Downloads\\cloud_spec.pdf");
    await waitFor(() => expect(screen.queryByText("正在下载...")).toBeNull());
    expect(container.querySelector(".rf-attach-cloud-icon")).toBeTruthy();
  });

  it("retries double-click system open on failure without calling extractAttachment, while card click still opens preview", async () => {
    let openAttempts = 0;
    const extractCalls: unknown[] = [];
    const previewCalls: unknown[] = [];
    mockIPC((cmd, args) => {
      if (cmd === "get_draft") return null;
      if (cmd === "open_attachment_with_system_app") {
        openAttempts += 1;
        if (openAttempts === 1) {
          return Promise.reject(new Error("IMAP connection reset"));
        }
        return "C:\\cache\\spec.pdf";
      }
      if (cmd === "extract_attachment_to_downloads") {
        extractCalls.push(args);
        return "C:\\Downloads\\spec.pdf";
      }
      if (cmd === "read_attachment_preview") {
        previewCalls.push(args);
        return {
          filename: "spec.pdf",
          content_type: "text/plain",
          size_bytes: 4096,
          kind: "text",
          data_uri: null,
          text_content: "预览仍可用",
          message: null,
        };
      }
      return null;
    });

    const d = sampleDetail({
      header: {
        ...sampleDetail().header,
        id: "msg_open_fail",
        sync_state: "body_only",
        has_attachment: true,
      },
      attachments: [
        {
          id: "att_open_1",
          message_id: "msg_open_fail",
          filename: "spec.pdf",
          content_type: "application/pdf",
          size_bytes: 4096,
          content_id: null,
          part_index: 0,
          imap_section: "2",
          is_cached: false,
          is_inline: false,
        },
      ],
    });

    render(
      <ReadingPane
        detail={d}
        allLabels={[]}
        trustedSenders={[]}
        resolvedTheme="light"
        fontSize={14}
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

    const cardBtn = screen.getByText("spec.pdf").closest("button")!;
    fireEvent.doubleClick(cardBtn);
    await waitFor(() => expect(screen.getByText("打开失败")).toBeTruthy());
    expect(openAttempts).toBe(1);

    // Clicking the card body in failed state still opens in-app preview
    fireEvent.click(cardBtn);
    await waitFor(() => expect(previewCalls.length).toBe(1), { timeout: 1500 });
    expect(extractCalls.length).toBe(0);
    expect(await screen.findByText("预览仍可用")).toBeTruthy();
    fireEvent.click(await screen.findByRole("button", { name: "关闭预览" }));

    // Clicking explicit Retry button repeats open_attachment_with_system_app (NOT extract_attachment_to_downloads)
    fireEvent.click(screen.getByRole("button", { name: "重试" }));
    await waitFor(() => expect(openAttempts).toBe(2));
    await waitFor(() => expect(screen.queryByText("打开失败")).toBeNull());
    expect(extractCalls.length).toBe(0);
  });

  it("cancels pending single-click preview timer when switching to another message", async () => {
    const previewCalls: unknown[] = [];
    mockIPC((cmd, args) => {
      if (cmd === "get_draft") return null;
      if (cmd === "read_attachment_preview") {
        previewCalls.push(args);
        return {
          filename: "old.pdf",
          content_type: "text/plain",
          size_bytes: 1024,
          kind: "text",
          data_uri: null,
          text_content: "old",
          message: null,
        };
      }
      return null;
    });

    const firstMsg = sampleDetail({
      header: { ...sampleDetail().header, id: "msg_switch_1", has_attachment: true },
      attachments: [
        {
          id: "att_sw_1",
          message_id: "msg_switch_1",
          filename: "old.pdf",
          content_type: "application/pdf",
          size_bytes: 1024,
          content_id: null,
          part_index: 0,
          imap_section: null,
          is_cached: true,
          is_inline: false,
        },
      ],
    });
    const secondMsg = sampleDetail({
      header: { ...sampleDetail().header, id: "msg_switch_2", subject: "第二封邮件", has_attachment: false },
      attachments: [],
    });

    const commonProps = {
      allLabels: [],
      trustedSenders: [],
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

    const { rerender } = render(<ReadingPane detail={firstMsg} {...commonProps} />);
    fireEvent.click(screen.getByText("old.pdf").closest("button")!);

    // Switch message before 220ms debounce elapses
    rerender(<ReadingPane detail={secondMsg} {...commonProps} />);
    await new Promise((r) => setTimeout(r, 320));
    expect(previewCalls.length).toBe(0);
  });

  it("renders consistent attachment bar inside stacked conversation cards", () => {
    mockIPC((cmd) => {
      if (cmd === "get_draft") return null;
      return null;
    });

    const base = sampleDetail();
    const convDetail: RenderedMessage = {
      ...base,
      thread: [
        {
          header: { ...base.header, id: "m_stack_1", from_name: "甲", from_addr: "a@example.com" },
          text_body: "无附件消息",
          sanitized_html: "<p>无附件消息</p>",
          attachments: [],
          body_loaded: true,
          reply_to: null,
          warnings: [],
        },
        {
          header: { ...base.header, id: "m_stack_2", from_name: "乙", from_addr: "b@example.com", has_attachment: true, sync_state: "body_only" },
          text_body: "含附件消息",
          sanitized_html: "<p>含附件消息</p>",
          attachments: [
            {
              id: "att_stack_1",
              message_id: "m_stack_2",
              filename: "方案附图.pdf",
              content_type: "application/pdf",
              size_bytes: 204800,
              content_id: null,
              part_index: 0,
              imap_section: "2",
              is_cached: false,
              is_inline: false,
            },
          ],
          body_loaded: true,
          reply_to: null,
          warnings: [],
        },
      ],
    };

    const { container } = render(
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

    // Top-level .rf-reading-attach-bar is not duplicated in stacked mode
    expect(container.querySelector(".rf-reading-attach-bar")).toBeNull();
    // Expanded stacked card renders the same AttachmentStrip bar with summary, Save All, and cloud icon
    const cardAttach = container.querySelector(".rf-conv-card-attach");
    expect(cardAttach).toBeTruthy();
    expect(screen.getByText("1 个附件 · 200.0 KB")).toBeTruthy();
    expect(screen.getByRole("button", { name: "全部保存" })).toBeTruthy();
    expect(cardAttach?.querySelector(".rf-attach-cloud-icon")).toBeTruthy();
  });
});
