import { describe, expect, it } from "vitest";
import type { ComposeAttachment, Signature } from "../types";
import {
  SIG_SEPARATOR_TEXT,
  applySignatureToHtml,
  buildSignatureBlockHtml,
  buildSignatureBlockText,
  hydrateDraftInlineImages,
  prepareHtmlForCidSend,
  resolveDefaultSignature,
} from "../utils/signatures";

const sigGlobal: Signature = {
  id: "sig_global",
  name: "全局默认",
  account_id: null,
  html_body: "<p>Best regards,<br/>Global Team</p>",
  text_body: "Best regards,\nGlobal Team",
  is_default_new: true,
  is_default_reply: false,
  updated_at: 1,
};

const sigAcctNew: Signature = {
  id: "sig_acct_new",
  name: "工作新邮件签名",
  account_id: "acc_1",
  html_body: "<p><strong>张三</strong> · 研发部</p>",
  text_body: "张三 · 研发部",
  is_default_new: true,
  is_default_reply: false,
  updated_at: 2,
};

const sigAcctReply: Signature = {
  id: "sig_acct_reply",
  name: "简洁回复签名",
  account_id: "acc_1",
  html_body: "<p>祝好，张三</p>",
  text_body: "祝好，张三",
  is_default_new: false,
  is_default_reply: true,
  updated_at: 3,
};

describe("signatures utils", () => {
  it("prefers account-scoped default over global default for new/reply", () => {
    const all = [sigGlobal, sigAcctNew, sigAcctReply];
    expect(resolveDefaultSignature(all, "acc_1", "new")?.id).toBe("sig_acct_new");
    expect(resolveDefaultSignature(all, "acc_1", "reply")?.id).toBe("sig_acct_reply");
    expect(resolveDefaultSignature(all, "acc_1", "forward")?.id).toBe("sig_acct_reply");
    expect(resolveDefaultSignature(all, "acc_other", "new")?.id).toBe("sig_global");
    expect(resolveDefaultSignature(all, "acc_other", "reply")).toBeNull();
  });

  it("inserts signature before quote block and replaces existing signature cleanly without losing body", () => {
    const quoteHtml = `<p>你好，已确认。</p><div class="rf-quote-divider">---- 原始邮件 ----</div><blockquote class="rf-quote">原正文</blockquote>`;
    const withSig1 = applySignatureToHtml(quoteHtml, sigAcctNew);
    expect(withSig1).toContain('id="FMSigSeperator"');
    expect(withSig1).toContain("你好，已确认。");
    expect(withSig1.indexOf('data-rf-signature="1"')).toBeLessThan(withSig1.indexOf("rf-quote-divider"));

    // Switching signature replaces ONLY the signature block and preserves body + quote
    const withSig2 = applySignatureToHtml(withSig1, sigAcctReply);
    expect(withSig2).toContain("你好，已确认。");
    expect(withSig2).toContain("祝好，张三");
    expect(withSig2).not.toContain("研发部");
    expect((withSig2.match(/data-rf-signature="1"/g) ?? []).length).toBe(1);

    // Clearing signature removes signature block cleanly
    const cleared = applySignatureToHtml(withSig2, null);
    expect(cleared).toContain("你好，已确认。");
    expect(cleared).toContain("原正文");
    expect(cleared).not.toContain("data-rf-signature");
  });

  it("formats text signature block with standard Foxmail separator", () => {
    expect(buildSignatureBlockText(sigAcctReply)).toBe(`${SIG_SEPARATOR_TEXT}祝好，张三`);
    expect(buildSignatureBlockText(null)).toBe("");
    expect(buildSignatureBlockHtml(sigAcctReply)).toContain("FMSigSeperator");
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
    const forSend = prepareHtmlForCidSend(editorHtml, atts);
    expect(forSend).toContain('src="cid:img123@rustyfox"');
    expect(forSend).not.toContain("data:image/png;base64,AAAA");

    const rehydrated = hydrateDraftInlineImages(forSend, atts);
    expect(rehydrated).toContain('src="data:image/png;base64,AAAA"');
    expect(rehydrated).toContain('data-cid="img123@rustyfox"');
  });
});
