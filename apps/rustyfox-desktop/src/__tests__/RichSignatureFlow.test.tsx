import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { I18nProvider } from "../i18n";
import { api } from "../api";
import { AccountFormPanel, makeDefaultSyncPolicy } from "../components/AccountFormPanel";
import { ComposeTab } from "../components/ComposeTab";
import { ReadingPane } from "../components/ReadingPane";
import { SignatureManager } from "../components/SignatureManager";
import type { Account, ComposeData, RenderedMessage, Signature } from "../types";
import {
  buildSignatureMarkerHtml,
  localSanitizeSignatureHtml,
  signatureToBlockAttrs,
} from "../utils/signatures";

const LOGO_B64 =
  "iVBORw0KGgoAAAANSUhEUgAAAHgAAAAoCAYAAAA16j4lAAAA40lEQVR42u3b3QnCMBSA0T67gBO4hHM4giO4heu4X0REKCK1f9F703Phey89LQk07UopndrNTQAswIoPvD+cSo1ux93ogCQEnoIMJCnwWGQgiYHHIANJDvwNGUgDwEPIQAIDP2Yp8tCF/vIBzN7qwP1Zggw4IPCnmYsMuEHgPjLgRoFfyIAbBn6/MAXZRQMGDDgD8BoDOCjwmjMXeMpnx2z9FbjGAA4E7A3eAHCENRiwXbQAAwYMGDDgCsDny7XoGWDAMU50AE4CPOdMljW44VOVgAELsAALMGDA/vAXYAFWDeA79G8kAxU3nIgAAAAASUVORK5CYII=";
const LOGO_URI = `data:image/png;base64,${LOGO_B64}`;

const BUSINESS_SIG_HTML = `<table cellpadding="0" cellspacing="0" border="0" width="520" bgcolor="#ffffff" style="border-collapse: collapse; font-family: Arial, sans-serif; color: #222222;"><tbody><tr><td width="136" valign="top" style="padding-right: 12px;"><img src="${LOGO_URI}" width="120" height="40" alt="Northstar Logo" style="display: block; border: 0;"></td><td valign="top" style="padding-left: 12px;"><div style="font-size: 15px; font-weight: bold; color: #172554;">Lin Chen</div><div style="font-size: 12px; color: #475569;">Northstar Process Ltd. · <a href="https://northstar.example.com" rel="noopener noreferrer">northstar.example.com</a></div></td></tr></tbody></table>`;

const TEST_ACCOUNTS: Account[] = [
  {
    id: "acc_1",
    kind: "imap",
    email: "lin@northstar.example.com",
    display_name: "Lin Chen",
    imap_host: "imap.example.com",
    imap_port: 993,
    imap_tls: "implicit_tls",
    smtp_host: "smtp.example.com",
    smtp_port: 465,
    smtp_tls: "implicit_tls",
    username: "lin@northstar.example.com",
    send_imap_id: false,
    auto_append_sent: true,
  },
  {
    id: "acc_2",
    kind: "imap",
    email: "alex@beacon.example.com",
    display_name: "Alex Rivera",
    imap_host: "imap.example.com",
    imap_port: 993,
    imap_tls: "implicit_tls",
    smtp_host: "smtp.example.com",
    smtp_port: 465,
    smtp_tls: "implicit_tls",
    username: "alex@beacon.example.com",
    send_imap_id: false,
    auto_append_sent: true,
  },
];

const TEST_SIGNATURES: Signature[] = [
  {
    id: "sig_biz",
    name: "商务表格签名",
    account_id: "acc_1",
    html_body: BUSINESS_SIG_HTML,
    text_body: "Lin Chen\nNorthstar Process Ltd. · northstar.example.com",
    is_default_new: true,
    is_default_reply: false,
    include_separator: false,
    updated_at: 100,
  },
  {
    id: "sig_reply",
    name: "简洁回复",
    account_id: "acc_2",
    html_body: "<p>Best regards,<br/>Alex Rivera</p>",
    text_body: "Best regards,\nAlex Rivera",
    is_default_new: true,
    is_default_reply: true,
    include_separator: true,
    updated_at: 101,
  },
];

function wrap(ui: React.ReactElement) {
  return <I18nProvider locale="zh-CN">{ui}</I18nProvider>;
}

describe("Rich HTML Signatures End-to-End Flows", () => {
  beforeEach(() => {
    vi.restoreAllMocks();
    // Standard jsdom ProseMirror selection geometry shim
    if (typeof Range !== "undefined" && !Range.prototype.getClientRects) {
      Range.prototype.getClientRects = () => ({ length: 0, item: () => null, [Symbol.iterator]: function* () {} }) as unknown as DOMRectList;
      Range.prototype.getBoundingClientRect = () => new DOMRect(0, 0, 0, 0);
    }
    if (typeof Element !== "undefined" && !Element.prototype.getClientRects) {
      Element.prototype.getClientRects = () => ({ length: 0, item: () => null, [Symbol.iterator]: function* () {} }) as unknown as DOMRectList;
    }
    vi.spyOn(api, "sanitizeSignatureHtml").mockImplementation(async (raw) =>
      localSanitizeSignatureHtml(raw),
    );
    vi.spyOn(api, "validateSignatureImage").mockImplementation(async (uri) => uri);
  });

  afterEach(() => {
    cleanup();
  });

  it("SignatureManager preserves exact HTML verbatim when saving without editing and supports source mode round-trip", async () => {
    const upsertSpy = vi.spyOn(api, "upsertSignature").mockImplementation(async (input) => ({
      id: input.id ?? "sig_saved",
      name: input.name,
      account_id: input.account_id ?? null,
      html_body: input.html_body,
      text_body: input.text_body,
      is_default_new: Boolean(input.is_default_new),
      is_default_reply: Boolean(input.is_default_reply),
      include_separator: input.include_separator ?? false,
      updated_at: 200,
    }));

    const onChanged = vi.fn().mockResolvedValue(undefined);
    render(
      wrap(
        <SignatureManager
          accounts={TEST_ACCOUNTS}
          signatures={TEST_SIGNATURES}
          onChanged={onChanged}
        />,
      ),
    );

    // 1. Click Save immediately without editing -> exact DB html_body preserved verbatim
    fireEvent.click(screen.getByRole("button", { name: "保存签名修改" }));
    await waitFor(() => expect(upsertSpy).toHaveBeenCalledTimes(1));
    expect(upsertSpy.mock.calls[0][0].html_body).toBe(BUSINESS_SIG_HTML);
    expect(upsertSpy.mock.calls[0][0].include_separator).toBe(false);

    // 2. Switch to HTML Source mode, paste HTML with remote image, switch back to Visual -> missing-image banner appears
    fireEvent.click(screen.getByRole("tab", { name: "HTML 源码" }));
    const sourceArea = screen.getByLabelText("签名 HTML 源码编辑区") as HTMLTextAreaElement;
    expect(sourceArea.value).toBe(BUSINESS_SIG_HTML);

    const withRemote = `<table><tr><td><img src="https://cdn.example.com/missing.png" width="140" height="44" alt="Remote Banner"></td><td><b>Updated Name</b></td></tr></table>`;
    fireEvent.change(sourceArea, { target: { value: withRemote } });
    fireEvent.click(screen.getByRole("tab", { name: "可视化" }));

    await waitFor(() => {
      expect(screen.getByRole("alert").textContent).toContain("有 1 张图片需要补上");
    });

    // 3. New signature defaults include_separator to OFF
    fireEvent.click(screen.getByRole("button", { name: "新建" }));
    const sepCheckbox = screen.getByLabelText("在签名前显示分隔线") as HTMLInputElement;
    expect(sepCheckbox.checked).toBe(false);
  });

  it("SignatureManager replaces missing image placeholder while preserving original width/height", async () => {
    const missingSig: Signature = {
      id: "sig_missing",
      name: "待补图签名",
      account_id: "acc_1",
      html_body: `<table><tbody><tr><td><img data-rf-missing-img="1" data-rf-missing-reason="remote" width="140" height="44" alt="Company Logo" style="display: block;"></td><td>Lin Chen</td></tr></tbody></table>`,
      text_body: "Lin Chen",
      is_default_new: false,
      is_default_reply: false,
      include_separator: false,
      updated_at: 300,
    };

    const upsertSpy = vi.spyOn(api, "upsertSignature").mockImplementation(async (input) => ({
      id: input.id ?? "sig_missing",
      name: input.name,
      account_id: input.account_id ?? null,
      html_body: input.html_body,
      text_body: input.text_body,
      is_default_new: Boolean(input.is_default_new),
      is_default_reply: Boolean(input.is_default_reply),
      include_separator: input.include_separator ?? false,
      updated_at: 301,
    }));

    const { container } = render(
      wrap(
        <SignatureManager
          accounts={TEST_ACCOUNTS}
          signatures={[missingSig]}
          onChanged={vi.fn().mockResolvedValue(undefined)}
        />,
      ),
    );

    expect(screen.getByRole("alert").textContent).toContain("有 1 张图片需要补上");

    // Simulate selecting a replacement PNG file via the hidden replace <input type="file">
    const fileInputs = container.querySelectorAll<HTMLInputElement>('input[type="file"]');
    const replaceInput = fileInputs[1];
    const pngBytes = Uint8Array.from(atob(LOGO_B64), (c) => c.charCodeAt(0));
    const pngFile = new File([pngBytes], "logo.png", { type: "image/png" });
    fireEvent.change(replaceInput, { target: { files: [pngFile] } });

    await waitFor(() => {
      expect(screen.queryByRole("alert")).toBeNull();
    });

    fireEvent.click(screen.getByRole("button", { name: "保存签名修改" }));
    await waitFor(() => expect(upsertSpy).toHaveBeenCalledTimes(1));
    const savedHtml = upsertSpy.mock.calls[0][0].html_body;
    expect(savedHtml).toContain("data:image/png;base64,");
    expect(savedHtml).toContain('width="140"');
    expect(savedHtml).toContain('height="44"');
    expect(savedHtml).not.toContain("data-rf-missing-img");
  });

  it("ComposeTab renders atomic signature block, switches signature/account, supports undo/redo, and sends clean cid MIME payload", async () => {
    const sendSpy = vi.spyOn(api, "sendEmail").mockResolvedValue({
      message_id: "m_sent_1",
      eml_rel_path: "Mail/acc_1/Sent/2026-12/1.eml",
      mode: "demo",
    });
    vi.spyOn(api, "checkOutgoingRecipients").mockResolvedValue([]);

    let composeState: ComposeData = {
      accountId: "acc_1",
      to: "partner@beacon.example.com",
      cc: "",
      bcc: "",
      subject: "Q2 Schedule",
      htmlBody: `<p>请查收最新排期。</p>${buildSignatureMarkerHtml(signatureToBlockAttrs(TEST_SIGNATURES[0]))}`,
      textBody: "请查收最新排期。",
      quotedHtml: `<div class="rf-quote-wrap"><div class="rf-quote-divider">---- 原始邮件 ----</div><blockquote class="rf-quote"><p>原邮件内容</p></blockquote></div>`,
      references: [],
      attachments: [],
      signatureId: "sig_biz",
      composeKind: "reply",
      dirty: true,
    };

    const { rerender } = render(
      wrap(
        <ComposeTab
          tabId="cmp_1"
          data={composeState}
          accounts={TEST_ACCOUNTS}
          signatures={TEST_SIGNATURES}
          undoSendSecs={0}
          onChange={(updater) => {
            composeState = updater(composeState);
          }}
          onSent={vi.fn()}
        />,
      ),
    );

    // Atomic signature block renders isolated iframe (not flattened into Tiptap paragraphs)
    await waitFor(() => {
      expect(screen.getByRole("button", { name: "仅修改本封签名" })).toBeTruthy();
    });

    // Switch signature to none, then switch back to sig_biz -> verify undo/redo works without losing table
    const sigSelect = screen.getByLabelText("选择邮件签名") as HTMLSelectElement;
    fireEvent.change(sigSelect, { target: { value: "" } });
    await waitFor(() => {
      expect(screen.queryByRole("button", { name: "仅修改本封签名" })).toBeNull();
    });

    // Click Undo button -> atomic signature block comes right back!
    fireEvent.click(screen.getByRole("button", { name: /^撤销/ }));
    await waitFor(() => {
      expect(screen.getByRole("button", { name: "仅修改本封签名" })).toBeTruthy();
    });

    // Sync latest composeState into rerendered props before sending
    rerender(
      wrap(
        <ComposeTab
          tabId="cmp_1"
          data={composeState}
          accounts={TEST_ACCOUNTS}
          signatures={TEST_SIGNATURES}
          undoSendSecs={0}
          onChange={(updater) => {
            composeState = updater(composeState);
          }}
          onSent={vi.fn()}
        />,
      ),
    );

    // Send email -> verify outgoing payload has nested table, logo dimensions, deduplicated inline cid, no internal attrs
    fireEvent.click(screen.getByRole("button", { name: /发送/ }));
    await waitFor(() => expect(sendSpy).toHaveBeenCalledTimes(1));
    const payload = sendSpy.mock.calls[0][0];
    expect(payload.html_body).toContain('cellpadding="0"');
    expect(payload.html_body).toContain('width="120"');
    expect(payload.html_body).toContain('height="40"');
    expect(payload.html_body).toContain("https://northstar.example.com");
    expect(payload.html_body).not.toContain("data-rf-signature");
    expect(payload.html_body).not.toContain("FMSigSeperator");
    expect(payload.html_body).not.toContain("data-cid=");
    expect(payload.attachments?.length).toBe(1);
    expect(payload.attachments?.[0].is_inline).toBe(true);
    expect(payload.html_body).toContain(`src="cid:${payload.attachments?.[0].content_id}"`);
    // Signature appears BEFORE quoted original message
    expect(payload.html_body!.indexOf("Lin Chen")).toBeLessThan(
      payload.html_body!.indexOf("原邮件内容"),
    );
  });

  it("ComposeTab supports per-email signature edit without mutating templates, account switch, and legacy draft reopen", async () => {
    const upsertSpy = vi.spyOn(api, "upsertSignature");
    const saveDraftSpy = vi.spyOn(api, "saveDraft").mockResolvedValue({
      id: "drf_1",
      account_id: "acc_1",
      to_addrs: "partner@beacon.example.com",
      cc_addrs: "",
      bcc_addrs: "",
      subject: "Draft Test",
      html_body: "",
      text_body: "",
      in_reply_to: null,
      updated_at: 500,
      followup_delay_secs: null,
      followup_remind_at: null,
    });

    // Reopen a legacy v0.4.4 draft containing <hr id="FMSigSeperator">
    let legacyState: ComposeData = {
      accountId: "acc_1",
      to: "partner@beacon.example.com",
      cc: "",
      bcc: "",
      subject: "Legacy Draft",
      htmlBody: `<p>Old draft text</p><div data-rf-signature="1" data-rf-sig-id="sig_legacy"><hr id="FMSigSeperator" style="width:210px" /><p>Old Signature</p></div>`,
      textBody: "Old draft text",
      references: [],
      attachments: [],
      draftId: "drf_old",
      signatureId: "sig_legacy",
      composeKind: "draft",
      dirty: false,
    };

    render(
      wrap(
        <ComposeTab
          tabId="cmp_legacy"
          data={legacyState}
          accounts={TEST_ACCOUNTS}
          signatures={TEST_SIGNATURES}
          undoSendSecs={0}
          onChange={(updater) => {
            legacyState = updater(legacyState);
          }}
          onSent={vi.fn()}
        />,
      ),
    );

    // Exactly 1 atomic signature block rendered (never duplicated!)
    const editButtons = await screen.findAllByRole("button", { name: "仅修改本封签名" });
    expect(editButtons.length).toBe(1);

    // Open "Edit for this email only" modal, switch to source mode, modify, and apply
    fireEvent.click(editButtons[0]);
    const dialog = await screen.findByRole("dialog");
    expect(dialog).toBeTruthy();
    fireEvent.click(screen.getByRole("tab", { name: "HTML 源码" }));
    const srcArea = screen.getByLabelText("签名 HTML 源码编辑区") as HTMLTextAreaElement;
    fireEvent.change(srcArea, { target: { value: "<p><b>Per-Email Custom Sig</b></p>" } });
    fireEvent.click(screen.getByRole("button", { name: "应用到本封邮件" }));

    await waitFor(() => {
      expect(screen.queryByRole("dialog")).toBeNull();
    });
    // Saved signature templates were NOT modified
    expect(upsertSpy).not.toHaveBeenCalled();

    // Save draft -> verify custom per-email signature persisted cleanly
    fireEvent.click(screen.getByRole("button", { name: /存草稿/ }));
    await waitFor(() => expect(saveDraftSpy).toHaveBeenCalledTimes(1));
    expect(saveDraftSpy.mock.calls[0][0].html_body).toContain("Per-Email Custom Sig");

    // Switch account from acc_1 -> acc_2 -> switches to acc_2's default signature (sig_reply)
    const fromSelect = screen.getByLabelText("发件账户") as HTMLSelectElement;
    fireEvent.change(fromSelect, { target: { value: "acc_2" } });
    await waitFor(() => {
      expect(legacyState.accountId).toBe("acc_2");
      expect(legacyState.signatureId).toBe("sig_reply");
    });
  });

  it("AccountFormPanel replaces plaintext textarea with signature preview, edit/choose/create links, and one-click legacy conversion", async () => {
    vi.spyOn(api, "listPresets").mockResolvedValue([]);
    vi.spyOn(api, "getAccountSyncPolicy").mockResolvedValue(makeDefaultSyncPolicy("acc_1"));
    vi.spyOn(api, "getFolderRoleOverrides").mockResolvedValue([]);

    const onOpenSig = vi.fn();
    const { container } = render(
      wrap(
        <AccountFormPanel
          editingAccount={TEST_ACCOUNTS[0]}
          canGoBack
          folders={[]}
          signatures={{}}
          namedSignatures={TEST_SIGNATURES}
          onCancel={vi.fn()}
          onOpenSignatureSettings={onOpenSig}
          onAccountSaved={vi.fn()}
          onSignatureSaved={vi.fn()}
          onDataChanged={vi.fn()}
        />,
      ),
    );

    // No plaintext textarea for signature!
    expect(container.querySelector("textarea")).toBeNull();
    // Shows signature preview iframe + Edit & Choose buttons
    expect(screen.getByTitle("当前账户签名预览")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "编辑签名" }));
    expect(onOpenSig).toHaveBeenCalledWith({ signatureId: "sig_biz" });

    cleanup();

    // Legacy plaintext signature only -> shows one-click Convert button preserving full text
    const upsertSpy = vi.spyOn(api, "upsertSignature").mockResolvedValue({
      id: "sig_converted_1",
      name: "Alex Rivera",
      account_id: "acc_2",
      html_body: "<p>Line 1<br/>Line 2</p>",
      text_body: "Line 1\nLine 2",
      is_default_new: true,
      is_default_reply: true,
      include_separator: true,
      updated_at: 400,
    });
    const setLegacySpy = vi.spyOn(api, "setAccountSignature").mockResolvedValue(undefined);
    const onOpenSigLegacy = vi.fn();

    render(
      wrap(
        <AccountFormPanel
          editingAccount={TEST_ACCOUNTS[1]}
          canGoBack
          folders={[]}
          signatures={{ acc_2: "Line 1\nLine 2" }}
          namedSignatures={[]}
          onCancel={vi.fn()}
          onOpenSignatureSettings={onOpenSigLegacy}
          onAccountSaved={vi.fn()}
          onSignatureSaved={vi.fn()}
          onDataChanged={vi.fn()}
        />,
      ),
    );

    fireEvent.click(screen.getByRole("button", { name: "转为富文本签名" }));
    await waitFor(() => expect(upsertSpy).toHaveBeenCalledTimes(1));
    expect(upsertSpy.mock.calls[0][0].text_body).toBe("Line 1\nLine 2");
    expect(upsertSpy.mock.calls[0][0].html_body).toContain("Line 1<br/>Line 2");
    expect(setLegacySpy).toHaveBeenCalledWith("acc_2", "");
    expect(onOpenSigLegacy).toHaveBeenCalledWith({ signatureId: "sig_converted_1" });
  });

  it("ComposeTab inserts newly chosen signature BEFORE an inlined quote block (quoteEditInline)", async () => {
    const sendSpy = vi.spyOn(api, "sendEmail").mockResolvedValue({
      message_id: "m_inline_quote",
      eml_rel_path: "Mail/acc_1/Sent/2026-12/inline.eml",
      mode: "demo",
    });
    vi.spyOn(api, "checkOutgoingRecipients").mockResolvedValue([]);

    let composeState: ComposeData = {
      accountId: "acc_1",
      to: "partner@beacon.example.com",
      cc: "",
      bcc: "",
      subject: "Re: Inline Quote Order",
      htmlBody: "<p>感谢反馈，请看如下确认。</p>",
      textBody: "感谢反馈，请看如下确认。",
      quotedHtml: `<div class="rf-quote-wrap"><p class="rf-quote-divider">-------- 原始邮件 --------</p><blockquote class="rf-quote"><p>这是被转成可编辑正文的引用内容</p></blockquote></div>`,
      references: [],
      attachments: [],
      signatureId: null,
      composeKind: "reply",
      dirty: true,
    };

    const { rerender } = render(
      wrap(
        <ComposeTab
          tabId="cmp_inline_quote"
          data={composeState}
          accounts={TEST_ACCOUNTS}
          signatures={TEST_SIGNATURES}
          undoSendSecs={0}
          onChange={(updater) => {
            composeState = updater(composeState);
          }}
          onSent={vi.fn()}
        />,
      ),
    );

    // 1. Click "转为可编辑正文" so quote lives inside editor doc
    fireEvent.click(await screen.findByRole("button", { name: "转为可编辑正文" }));

    // 2. Now select a signature -> must insert BEFORE the quote divider & blockquote!
    const sigSelect = screen.getByLabelText("选择邮件签名") as HTMLSelectElement;
    fireEvent.change(sigSelect, { target: { value: "sig_biz" } });
    await waitFor(() => {
      expect(screen.getByRole("button", { name: "仅修改本封签名" })).toBeTruthy();
    });

    rerender(
      wrap(
        <ComposeTab
          tabId="cmp_inline_quote"
          data={composeState}
          accounts={TEST_ACCOUNTS}
          signatures={TEST_SIGNATURES}
          undoSendSecs={0}
          onChange={(updater) => {
            composeState = updater(composeState);
          }}
          onSent={vi.fn()}
        />,
      ),
    );

    fireEvent.click(screen.getByRole("button", { name: /发送/ }));
    await waitFor(() => expect(sendSpy).toHaveBeenCalledTimes(1));
    const sentHtml = sendSpy.mock.calls[0][0].html_body ?? "";
    expect(sentHtml).toContain("Lin Chen");
    expect(sentHtml).toContain("这是被转成可编辑正文的引用内容");
    expect(sentHtml.indexOf("Lin Chen")).toBeLessThan(sentHtml.indexOf("原始邮件"));
    expect(sentHtml.indexOf("Lin Chen")).toBeLessThan(
      sentHtml.indexOf("这是被转成可编辑正文的引用内容"),
    );
  });

  it("ComposeTab and ReadingPane QuickReply prompt before sending when signature has missing images", async () => {
    const missingSig: Signature = {
      id: "sig_missing_send",
      name: "缺图商务签名",
      account_id: "acc_1",
      html_body: `<table><tbody><tr><td><img data-rf-missing-img="1" data-rf-missing-reason="remote" width="120" height="40" alt="Logo"></td><td>Lin Chen</td></tr></tbody></table>`,
      text_body: "Lin Chen",
      is_default_new: true,
      is_default_reply: true,
      include_separator: false,
      updated_at: 600,
    };

    const sendSpy = vi.spyOn(api, "sendEmail").mockResolvedValue({
      message_id: "m_missing_ok",
      eml_rel_path: "Mail/acc_1/Sent/2026-12/m.eml",
      mode: "demo",
    });
    vi.spyOn(api, "checkOutgoingRecipients").mockResolvedValue([]);

    let composeState: ComposeData = {
      accountId: "acc_1",
      to: "partner@beacon.example.com",
      cc: "",
      bcc: "",
      subject: "Missing Image Guard",
      htmlBody: `<p>正文内容</p>${buildSignatureMarkerHtml(signatureToBlockAttrs(missingSig))}`,
      textBody: "正文内容",
      references: [],
      attachments: [],
      signatureId: missingSig.id,
      composeKind: "new",
      dirty: true,
    };

    render(
      wrap(
        <ComposeTab
          tabId="cmp_missing_guard"
          data={composeState}
          accounts={TEST_ACCOUNTS}
          signatures={[missingSig]}
          undoSendSecs={0}
          onChange={(updater) => {
            composeState = updater(composeState);
          }}
          onSent={vi.fn()}
        />,
      ),
    );

    // 1. ComposeTab: clicking Send opens confirmation dialog instead of silently stripping placeholder
    fireEvent.click(screen.getByRole("button", { name: /发送/ }));
    expect(await screen.findByText("签名中还有未补上的图片")).toBeTruthy();
    expect(sendSpy).not.toHaveBeenCalled();

    // Go back -> still not sent
    fireEvent.click(screen.getByRole("button", { name: "返回补图" }));
    await waitFor(() => {
      expect(screen.queryByText("签名中还有未补上的图片")).toBeNull();
    });
    expect(sendSpy).not.toHaveBeenCalled();

    // Send again -> click "忽略并继续发送" -> sends cleanly without placeholder tag
    fireEvent.click(screen.getByRole("button", { name: /发送/ }));
    expect(await screen.findByText("签名中还有未补上的图片")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "忽略并继续发送" }));
    await waitFor(() => expect(sendSpy).toHaveBeenCalledTimes(1));
    expect(sendSpy.mock.calls[0][0].html_body).not.toContain("data-rf-missing-img");

    cleanup();

    // 2. ReadingPane QuickReply: also prompts before sending when default reply signature has missing images
    const quickSendSpy = vi.fn().mockResolvedValue(undefined);
    const sampleDetail: RenderedMessage = {
      header: {
        id: "m_qr_1",
        account_id: "acc_1",
        folder_id: "inbox",
        subject: "Project Update",
        from_addr: "partner@beacon.example.com",
        from_name: "Partner",
        to_addrs: "lin@northstar.example.com",
        cc_addrs: "",
        date_ts: 1700000000,
        snippet: "Please confirm.",
        is_read: true,
        is_starred: false,
        has_attachment: false,
        rfc_message_id: "<m1@beacon.example.com>",
        in_reply_to: null,
        thread_id: "th_1",
        eml_rel_path: "Mail/acc_1/INBOX/2026-12/m_qr_1.eml",
        size_bytes: 1024,
        content_sha256: "abc123",
        imap_uid: null,
        references: [],
        sync_state: "full",
        sender_auth: "unverifiable",
      },
      sanitized_html: "<p>Please confirm.</p>",
      text_body: "Please confirm.",
      attachments: [],
      labels: [],
      thread: [],
      warnings: [],
      reply_to: null,
      one_click_unsubscribe_url: null,
      auth_info: null,
    };

    render(
      wrap(
        <ReadingPane
          detail={sampleDetail}
          allLabels={[]}
          trustedSenders={[]}
          accounts={TEST_ACCOUNTS}
          signatures={[missingSig]}
          resolvedTheme="light"
          fontSize={14}
          onZoom={vi.fn()}
          onSelectMessage={vi.fn()}
          onReply={vi.fn()}
          onMailto={vi.fn()}
          onQuickSend={quickSendSpy}
          onTrustSender={vi.fn().mockResolvedValue(undefined)}
          onToggleStar={vi.fn()}
          onToggleRead={vi.fn()}
          onToggleLabel={vi.fn().mockResolvedValue(undefined)}
          onClickLabelFilter={vi.fn()}
          onMoveRole={vi.fn()}
        />,
      ),
    );

    const qrInput = screen.getByPlaceholderText(/Partner/);
    fireEvent.focus(qrInput);
    fireEvent.change(qrInput, { target: { value: "已收到，谢谢！" } });
    fireEvent.click(screen.getByRole("button", { name: "发送" }));

    expect(await screen.findByText("签名中还有未补上的图片")).toBeTruthy();
    expect(quickSendSpy).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole("button", { name: "返回补图" }));
    await waitFor(() => {
      expect(screen.queryByText("签名中还有未补上的图片")).toBeNull();
    });
    expect(quickSendSpy).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole("button", { name: "发送" }));
    expect(await screen.findByText("签名中还有未补上的图片")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "忽略并继续发送" }));
    await waitFor(() => expect(quickSendSpy).toHaveBeenCalledTimes(1));
  });
});
