import { describe, expect, it } from "vitest";
import {
  buildReplySubject,
  dedupeAddresses,
  detectLinkDomainMismatch,
  escapeHtmlInline,
  extractBareEmail,
  formatAddressFull,
  formatAddressListCopy,
  formatPlaintextQuote,
  getEmailDomain,
  parseAddressEntry,
  parseAddressList,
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

  it("parses, normalizes redundant names, deduplicates, and formats address lists", () => {
    expect(parseAddressEntry('"Doe, John" <john@example.com>')).toEqual({
      raw: '"Doe, John" <john@example.com>',
      name: "Doe, John",
      address: "john@example.com",
      domain: "example.com",
      valid: true,
    });
    expect(parseAddressEntry("dup@corp.cn <dup@corp.cn>")).toEqual({
      raw: "dup@corp.cn <dup@corp.cn>",
      name: "",
      address: "dup@corp.cn",
      domain: "corp.cn",
      valid: true,
    });
    expect(parseAddressEntry("undisclosed-recipients:;").valid).toBe(false);
    expect(getEmailDomain("User@Sub.Example.ORG")).toBe("sub.example.org");

    const parsed = parseAddressList(
      '张三 <zhang@cn.org>, dup@corp.cn <dup@corp.cn>, ZHANG@cn.org, "Bob \\"B\\"" <bob@test.io>',
    );
    expect(parsed).toHaveLength(4);
    expect(formatAddressFull(parsed[1])).toBe("dup@corp.cn");
    expect(parsed[3].name).toBe('Bob "B"');

    const deduped = dedupeAddresses(parsed);
    expect(deduped).toHaveLength(3);
    expect(formatAddressListCopy(deduped, "; ")).toBe(
      "张三 <zhang@cn.org>; dup@corp.cn; Bob \"B\" <bob@test.io>",
    );
    expect(formatAddressListCopy(deduped, ", ")).toBe(
      "张三 <zhang@cn.org>, dup@corp.cn, Bob \"B\" <bob@test.io>",
    );
  });

  it("flags mismatched link domains while allowing subdomains, two-level suffixes, and prose", () => {
    expect(
      detectLinkDomainMismatch("https://bank.example.com/login", "https://evil-phish.net/steal"),
    ).toEqual({ displayedHost: "bank.example.com", actualHost: "evil-phish.net" });
    expect(
      detectLinkDomainMismatch("www.contoso.com", "https://click.tracker.io/r?u=1"),
    ).toEqual({ displayedHost: "www.contoso.com", actualHost: "click.tracker.io" });
    expect(
      detectLinkDomainMismatch("https://contoso.com", "https://portal.contoso.com/login"),
    ).toBeNull();
    expect(
      detectLinkDomainMismatch("https://portal.corp.com.tw/pay", "https://auth.corp.com.tw/ok"),
    ).toBeNull();
    expect(
      detectLinkDomainMismatch("Click here to view invoice", "https://click.mailchimp.com/track"),
    ).toBeNull();
  });
});
