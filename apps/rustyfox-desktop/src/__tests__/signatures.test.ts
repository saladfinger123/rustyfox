import { describe, expect, it } from "vitest";
import type { ComposeAttachment, Signature } from "../types";
import {
  SIG_SEPARATOR_TEXT,
  applySignatureToHtml,
  buildQuickReplyWithSignature,
  buildSignatureBlockHtml,
  buildSignatureBlockText,
  buildSignatureIframeSrcDoc,
  buildSignatureMarkerHtml,
  countMissingSignatureImages,
  expandSignatureBlocksInHtml,
  extractSignatureAttrsFromElement,
  hydrateDraftInlineImages,
  isSafeSignatureLinkHref,
  localSanitizeSignatureHtml,
  prepareComposeHtmlAndAttachments,
  prepareHtmlForCidSend,
  resolveDefaultSignature,
  resolveEffectiveSignature,
  restoreMissingImgPlaceholders,
  signatureHtmlToText,
  signatureToBlockAttrs,
} from "../utils/signatures";

const FICTIONAL_LOGO_B64 =
  "iVBORw0KGgoAAAANSUhEUgAAAHgAAAAoCAYAAAA16j4lAAAA40lEQVR42u3b3QnCMBSA0T67gBO4hHM4giO4heu4X0REKCK1f9F703Phey89LQk07UopndrNTQAswIoPvD+cSo1ux93ogCQEnoIMJCnwWGQgiYHHIANJDvwNGUgDwEPIQAIDP2Yp8tCF/vIBzN7qwP1Zggw4IPCnmYsMuEHgPjLgRoFfyIAbBn6/MAXZRQMGDDgD8BoDOCjwmjMXeMpnx2z9FbjGAA4E7A3eAHCENRiwXbQAAwYMGDDgCsDny7XoGWDAMU50AE4CPOdMljW44VOVgAELsAALMGDA/vAXYAFWDeA79G8kAxU3nIgAAAAASUVORK5CYII=";
const FICTIONAL_LOGO_URI = `data:image/png;base64,${FICTIONAL_LOGO_B64}`;

const BUSINESS_NESTED_TABLE_HTML = `<table cellpadding="0" cellspacing="0" border="0" width="520" bgcolor="#ffffff" style="border-collapse: collapse; font-family: Arial, sans-serif; color: #222222;"><tbody><tr><td width="136" valign="top" align="left" style="padding: 4px 14px 4px 0; border-right: 2px solid #b43a0a;"><img src="${FICTIONAL_LOGO_URI}" width="120" height="40" alt="Northstar Process Ltd." style="display: block; border: 0;"></td><td valign="top" style="padding-left: 14px;"><table cellpadding="0" cellspacing="0" border="0" width="100%"><tbody><tr><td style="font-size: 15px; font-weight: bold; color: #172554;">Lin Chen</td></tr><tr><td style="font-size: 12px; color: #475569;">Principal Systems Engineer</td></tr><tr><td style="font-size: 12px;">Tel: +1 555-0142</td><td style="font-size: 12px;"><a href="https://northstar.example.com" rel="noopener noreferrer" style="color: #0b63a8;">northstar.example.com</a></td></tr></tbody></table></td></tr></tbody></table>`;

const sigGlobal: Signature = {
  id: "sig_global",
  name: "全局默认",
  account_id: null,
  html_body: "<p>Best regards,<br/>Global Team</p>",
  text_body: "Best regards,\nGlobal Team",
  is_default_new: true,
  is_default_reply: false,
  include_separator: true,
  updated_at: 1,
};

const sigAcctNew: Signature = {
  id: "sig_acct_new",
  name: "商务表格签名",
  account_id: "acc_1",
  html_body: BUSINESS_NESTED_TABLE_HTML,
  text_body: "Lin Chen\nPrincipal Systems Engineer\nTel: +1 555-0142 | northstar.example.com",
  is_default_new: true,
  is_default_reply: false,
  include_separator: false,
  updated_at: 2,
};

const sigAcctReply: Signature = {
  id: "sig_acct_reply",
  name: "简洁回复签名",
  account_id: "acc_1",
  html_body: "<p>祝好，林晨</p>",
  text_body: "祝好，林晨",
  is_default_new: false,
  is_default_reply: true,
  include_separator: true,
  updated_at: 3,
};

describe("signatures utils", () => {
  it("prefers account-scoped default over global default and falls back to legacy plaintext", () => {
    const all = [sigGlobal, sigAcctNew, sigAcctReply];
    expect(resolveDefaultSignature(all, "acc_1", "new")?.id).toBe("sig_acct_new");
    expect(resolveDefaultSignature(all, "acc_1", "reply")?.id).toBe("sig_acct_reply");
    expect(resolveDefaultSignature(all, "acc_1", "forward")?.id).toBe("sig_acct_reply");
    expect(resolveDefaultSignature(all, "acc_other", "new")?.id).toBe("sig_global");
    expect(resolveDefaultSignature(all, "acc_other", "reply")).toBeNull();

    const legacy = resolveEffectiveSignature([], { acc_legacy: "Legacy Line 1\nLegacy Line 2" }, "acc_legacy", "new");
    expect(legacy?.kind).toBe("legacy");
    if (legacy?.kind === "legacy") {
      expect(legacy.text).toContain("Legacy Line 1");
      expect(legacy.html).toContain("<br/>");
    }
  });

  it("inserts atomic signature before quote block and respects per-signature separator toggle", () => {
    const quoteHtml = `<p>你好，已确认。</p><div class="rf-quote-wrap"><div class="rf-quote-divider">---- 原始邮件 ----</div><blockquote class="rf-quote">原正文</blockquote></div>`;
    const withSig1 = applySignatureToHtml(quoteHtml, sigAcctNew);
    expect(withSig1).toContain("你好，已确认。");
    expect(withSig1.indexOf('data-rf-signature="1"')).toBeLessThan(withSig1.indexOf("rf-quote-wrap"));

    // Expanded outgoing HTML for sigAcctNew (include_separator=false) has NO separator & NO internal attrs
    const expandedSend1 = expandSignatureBlocksInHtml(withSig1, "send");
    expect(expandedSend1).not.toContain("<hr");
    expect(expandedSend1).not.toContain("FMSigSeperator");
    expect(expandedSend1).not.toContain("data-rf-signature");
    expect(expandedSend1).toContain('cellpadding="0"');
    expect(expandedSend1).toContain('width="120"');
    expect(expandedSend1).toContain('height="40"');

    // Switching to sigAcctReply (include_separator=true) emits clean <hr> without FMSigSeperator ID
    const withSig2 = applySignatureToHtml(withSig1, sigAcctReply);
    expect((withSig2.match(/data-rf-signature="1"/g) ?? []).length).toBe(1);
    const expandedSend2 = expandSignatureBlocksInHtml(withSig2, "send");
    expect(expandedSend2).toContain("<hr");
    expect(expandedSend2).not.toContain("FMSigSeperator");
    expect(expandedSend2).toContain("祝好，林晨");
    expect(expandedSend2).not.toContain("Northstar Process Ltd.");

    // Clearing signature removes signature block cleanly
    const cleared = applySignatureToHtml(withSig2, null);
    expect(cleared).toContain("你好，已确认。");
    expect(cleared).toContain("原正文");
    expect(cleared).not.toContain("data-rf-signature");
  });

  it("formats text signature block respecting include_separator and converts nested tables readably", () => {
    expect(buildSignatureBlockText(sigAcctReply)).toBe(`${SIG_SEPARATOR_TEXT}祝好，林晨`);
    expect(buildSignatureBlockText(sigAcctNew)).toBe(
      `\r\n\r\nLin Chen\nPrincipal Systems Engineer\nTel: +1 555-0142 | northstar.example.com`,
    );
    expect(buildSignatureBlockText(null)).toBe("");
    expect(buildSignatureBlockHtml(sigAcctReply)).toContain('data-rf-sig-separator="1"');
    expect(buildSignatureBlockHtml(sigAcctNew)).not.toContain("<hr");

    const plain = signatureHtmlToText(BUSINESS_NESTED_TABLE_HTML);
    expect(plain).toContain("Lin Chen\nPrincipal Systems Engineer\nTel: +1 555-0142 | northstar.example.com");
    expect(plain).not.toContain("555-0142northstar");
  });

  it("deduplicates identical signature images into one cid: inline attachment and strips internal attrs on send", () => {
    const doubleLogoHtml = `<p>正文内容</p>${buildSignatureMarkerHtml({
      sigId: "sig_multi",
      rawHtml: `${BUSINESS_NESTED_TABLE_HTML}<img src="${FICTIONAL_LOGO_URI}" width="60" height="20" alt="Small Logo">`,
      includeSeparator: false,
    })}`;

    const sent = prepareComposeHtmlAndAttachments(doubleLogoHtml, [], "send");
    expect(sent.attachments.length).toBe(1);
    expect(sent.attachments[0].is_inline).toBe(true);
    expect(sent.attachments[0].content_id).toBeTruthy();
    const cid = sent.attachments[0].content_id!;
    const cidMatches = sent.html.match(new RegExp(`src="cid:${cid.replace(".", "\\.")}"`, "g")) ?? [];
    expect(cidMatches.length).toBe(2);
    expect(sent.html).not.toContain("data:image/png");
    expect(sent.html).not.toContain("data-cid=");
    expect(sent.html).not.toContain("data-rf-signature");
    expect(sent.html).not.toContain("FMSigSeperator");
    expect(sent.html).toContain('width="120"');
    expect(sent.html).toContain('height="40"');
    expect(sent.html).toContain('cellpadding="0"');
  });

  it("round-trips draft save -> reopen with inline cid images and supports legacy v0.4.4 drafts", () => {
    // 1. New rich signature draft round-trip
    const composeHtml = `<p>请审批方案。</p>${buildSignatureMarkerHtml(signatureToBlockAttrs(sigAcctNew))}`;
    const saved = prepareComposeHtmlAndAttachments(composeHtml, [], "draft");
    expect(saved.attachments.length).toBe(1);
    expect(saved.html).toContain('data-rf-signature="1"');
    expect(saved.html).toContain('data-rf-sig-sep="0"');
    expect(saved.html).toContain(`src="cid:${saved.attachments[0].content_id}"`);

    const reopened = hydrateDraftInlineImages(saved.html, saved.attachments);
    expect(reopened).toContain(FICTIONAL_LOGO_URI);
    const doc = new DOMParser().parseFromString(reopened, "text/html");
    const sigEl = doc.body.querySelector('[data-rf-signature="1"]')!;
    const restoredAttrs = extractSignatureAttrsFromElement(sigEl);
    expect(restoredAttrs.sigId).toBe("sig_acct_new");
    expect(restoredAttrs.includeSeparator).toBe(false);
    expect(restoredAttrs.rawHtml).toContain('cellpadding="0"');
    expect(restoredAttrs.rawHtml).toContain('width="120"');

    // 2. Old v0.4.4 draft with <hr id="FMSigSeperator">
    const legacyDraft = `<p>Old draft body</p><div data-rf-signature="1" data-rf-sig-id="sig_old"><hr id="FMSigSeperator" style="width:210px" /><p>Old Sig</p></div>`;
    const legacyDoc = new DOMParser().parseFromString(legacyDraft, "text/html");
    const legacyAttrs = extractSignatureAttrsFromElement(
      legacyDoc.body.querySelector('[data-rf-signature="1"]')!,
    );
    expect(legacyAttrs.sigId).toBe("sig_old");
    expect(legacyAttrs.includeSeparator).toBe(true);
    expect(legacyAttrs.rawHtml).toBe("<p>Old Sig</p>");
  });

  it("builds quick-reply payload with rich HTML signature, cid inline image, and readable text", () => {
    const quick = buildQuickReplyWithSignature("收到，马上处理。", {
      kind: "named",
      signature: sigAcctNew,
    });
    expect(quick.html_body).toContain("收到，马上处理。");
    expect(quick.html_body).toContain('cellpadding="0"');
    expect(quick.html_body).toContain("src=\"cid:");
    expect(quick.html_body).not.toContain("data-rf-signature");
    expect(quick.attachments.length).toBe(1);
    expect(quick.attachments[0].is_inline).toBe(true);
    expect(quick.text_body).toContain("收到，马上处理。");
    expect(quick.text_body).toContain("Tel: +1 555-0142 | northstar.example.com");
  });

  it("local fallback sanitizer blocks hostile payloads and marks remote/local/cid images as placeholders", () => {
    const hostile = `<div class="moz-signature" onclick="alert(1)"><script>evil()</script><img src="https://cdn.example.com/a.png" width="100" height="30"><img src="file:///C:/secret.png" width="50" height="50"><img src="cid:old@mail"><img src="data:image/svg+xml;base64,PHN2Zz4="><a href="javascript:alert(1)">Bad</a><a href="https://northstar.example.com">Ok</a></div>`;
    const res = localSanitizeSignatureHtml(hostile);
    expect(res.html_body).not.toContain("<script");
    expect(res.html_body).not.toContain("onclick");
    expect(res.html_body).not.toContain("moz-signature");
    expect(res.html_body).not.toContain("cdn.example.com");
    expect(res.html_body).not.toContain("secret.png");
    expect(res.html_body).not.toContain("image/svg");
    expect(res.html_body).not.toContain("javascript:");
    expect(res.html_body).toContain("https://northstar.example.com");
    expect(countMissingSignatureImages(res.html_body)).toBe(3);
  });

  it("round-trips inline cid images between data URIs and cid: src for draft persistence", () => {
    const atts: ComposeAttachment[] = [
      {
        id: "a1",
        filename: "clip.png",
        content_type: "image/png",
        size_bytes: 120,
        content_id: "img123@rustyfox",
        is_inline: true,
        data_uri: "data:image/png;base64,AAAA",
      },
    ];
    const editorHtml = `<p>截图如下：</p><img src="data:image/png;base64,AAAA" data-cid="img123@rustyfox" />`;
    const forSend = prepareHtmlForCidSend(editorHtml, atts, true);
    expect(forSend).toContain('src="cid:img123@rustyfox"');
    expect(forSend).not.toContain("data:image/png;base64,AAAA");
    expect(forSend).not.toContain("data-cid=");

    const rehydrated = hydrateDraftInlineImages(forSend, atts);
    expect(rehydrated).toContain('src="data:image/png;base64,AAAA"');
    expect(rehydrated).toContain('data-cid="img123@rustyfox"');
  });

  it("blocks CSS escape/comment url() bypasses, inlines Word <style> rules, and allows safe tel: links", () => {
    const cssBypass = `<p style="color: #112233; background: \\75rl(https://t.example.com/x); background-color: u/**/rl(https://t.example.com/y);">Text</p>`;
    const resBypass = localSanitizeSignatureHtml(cssBypass);
    expect(resBypass.html_body).toContain("#112233");
    expect(resBypass.html_body.toLowerCase()).not.toContain("t.example.com");
    expect(resBypass.html_body.toLowerCase()).not.toContain("url(");

    const wordDoc = `<html><head><style><!--
      p.MsoNormal { margin: 0cm; font-size: 10pt; color: #1f4e79; }
    --></style></head><body><p class="MsoNormal">Lin</p><p class="MsoNormal" style="color: #990000;">Override</p></body></html>`;
    const resWord = localSanitizeSignatureHtml(wordDoc);
    expect(resWord.html_body).toContain("margin: 0cm");
    expect(resWord.html_body).toContain("font-size: 10pt");
    expect(resWord.html_body).toContain("#1f4e79");
    expect(resWord.html_body).toContain("#990000");

    const telHtml = `<a href="tel:+1 555-0142;ext=108">Call</a><a href="tel:javascript:alert(1)">Bad</a>`;
    const resTel = localSanitizeSignatureHtml(telHtml);
    expect(resTel.html_body).toContain('href="tel:+1 555-0142;ext=108"');
    expect(resTel.html_body).not.toContain("javascript:");

    expect(isSafeSignatureLinkHref("tel:+86 10-5550-0142")).toBe(true);
    expect(isSafeSignatureLinkHref("https://northstar.example.com")).toBe(true);
    expect(isSafeSignatureLinkHref("mailto:lin@northstar.example.com")).toBe(true);
    expect(isSafeSignatureLinkHref("tel:javascript:alert(1)")).toBe(false);
    expect(isSafeSignatureLinkHref("javascript:alert(1)")).toBe(false);
  });

  it("renders clean non-img missing-image placeholder boxes and restores canonical img tags verbatim", () => {
    const missingHtml = `<table><tbody><tr><td><img data-rf-missing-img="1" data-rf-missing-reason="remote" width="140" height="44" alt="Northstar Logo"></td><td>Lin Chen</td></tr></tbody></table>`;
    const srcDoc = buildSignatureIframeSrcDoc(missingHtml, {
      editable: true,
      missingLabel: "点击补图",
    });
    const parsed = new DOMParser().parseFromString(srcDoc, "text/html");
    const canvas = parsed.getElementById("rf-sig-canvas")!;
    // Zero broken <img> elements inside rendered iframe; clean placeholder box preserves 140x44
    expect(canvas.querySelectorAll("img").length).toBe(0);
    const box = canvas.querySelector<HTMLElement>('[data-rf-missing-wrap="1"]')!;
    expect(box).toBeTruthy();
    expect(box.style.width).toBe("140px");
    expect(box.style.height).toBe("44px");
    expect(box.textContent).toContain("点击补图");
    expect(box.querySelector(".rf-missing-img-glyph")).toBeTruthy();

    // Restoring placeholders recovers exact canonical <img data-rf-missing-img="1">
    restoreMissingImgPlaceholders(canvas);
    const restoredImg = canvas.querySelector('img[data-rf-missing-img="1"]')!;
    expect(restoredImg).toBeTruthy();
    expect(restoredImg.getAttribute("width")).toBe("140");
    expect(restoredImg.getAttribute("height")).toBe("44");
    expect(restoredImg.getAttribute("alt")).toBe("Northstar Logo");
  });
});
