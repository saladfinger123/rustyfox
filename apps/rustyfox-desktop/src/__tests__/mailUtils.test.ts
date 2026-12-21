import { describe, expect, it } from "vitest";
import {
  buildReplySubject,
  escapeHtmlInline,
  extractBareEmail,
  formatPlaintextQuote,
  parseEmailList,
} from "../utils/mail";

describe("mail utility helpers", () => {
  it("parses comma/semicolon/Chinese-comma separated recipient lists cleanly", () => {
    expect(
      parseEmailList('"Doe, John" <john@example.com>, alice@example.com; 张三 <zhang@cn.org>，li@test.io'),
    ).toEqual([
      '"Doe, John" <john@example.com>',
      "alice@example.com",
      "张三 <zhang@cn.org>",
      "li@test.io",
    ]);
    expect(parseEmailList("   ")).toEqual([]);
  });

  it("extracts bare lowercase email addresses from display strings", () => {
    expect(extractBareEmail("周明 · 财务部 <Finance@Partner.CN>")).toBe("finance@partner.cn");
    expect(extractBareEmail("  ALICE@EXAMPLE.COM  ")).toBe("alice@example.com");
  });

  it("builds idempotent reply/forward subjects across English and Chinese prefixes", () => {
    expect(buildReplySubject("季度预算", "reply")).toBe("回复：季度预算");
    expect(buildReplySubject("Re: 季度预算", "reply")).toBe("回复：季度预算");
    expect(buildReplySubject("Re[2]: Aw: [External] 季度预算", "reply")).toBe("回复：季度预算");
    expect(buildReplySubject("回复：季度预算", "reply_all")).toBe("回复：季度预算");
    expect(buildReplySubject("季度预算", "forward")).toBe("转发：季度预算");
    expect(buildReplySubject("Fwd: 季度预算", "forward")).toBe("转发：季度预算");
    expect(buildReplySubject("转发：季度预算", "forward")).toBe("转发：季度预算");
  });

  it("escapes inline HTML and formats quoted plaintext lines", () => {
    expect(escapeHtmlInline(`<script>"&'</script>`)).toBe("&lt;script&gt;&quot;&amp;&#39;&lt;/script&gt;");
    const quoted = formatPlaintextQuote("在 2026-12-20，Alice 写道：", "第一行\n第二行");
    expect(quoted).toContain("> 第一行");
    expect(quoted).toContain("> 第二行");
  });
});
