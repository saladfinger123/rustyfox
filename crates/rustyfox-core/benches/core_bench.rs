use std::sync::LazyLock;

use divan::{Bencher, black_box, counter::BytesCount};
use encoding_rs::GB18030;
use rustyfox_core::{
    eml::{ParseEmlParams, parse_eml_bytes},
    html::sanitize_email_html,
    mime::{decode_mutf7_folder, decode_rfc2047_header, encode_mutf7_folder},
    search::{compile_fts5_trigram_match, parse_search_query},
};

#[global_allocator]
static ALLOC: divan::AllocProfiler = divan::AllocProfiler::system();

static SIMPLE_UTF8_EML: &[u8] = concat!(
    "From: Alice Zhang <alice@example.com>\r\n",
    "To: Bob Li <bob@example.com>\r\n",
    "Subject: =?UTF-8?B?6LSi5Yqh5oql6KGo5Lu2MjAyNi0xMg==?=\r\n",
    "Date: Sun, 20 Dec 2026 10:00:00 +0800\r\n",
    "Message-ID: <bench-utf8-001@example.com>\r\n",
    "MIME-Version: 1.0\r\n",
    "Content-Type: text/plain; charset=utf-8\r\n\r\n",
    "您好，附件为2026年12月对账单与项目进展摘要，请查收。\r\n",
    "Please review the attached reconciliation schedule before Friday.\r\n",
    "Best regards,\r\nAlice\r\n"
)
.as_bytes();

static GB18030_MULTIPART_EML: LazyLock<Vec<u8>> = LazyLock::new(|| {
    let body_text = "财务部同事：\r\n请核对本月增值税专用发票与采购付款明细，合计金额 128,400.00 元。\r\n";
    let (gb_body, _, _) = GB18030.encode(body_text);
    let mut raw = Vec::with_capacity(4096);
    raw.extend_from_slice(
        b"From: =?GB18030?B?1cW28Q==?= <finance@corp.cn>\r\n\
          To: <ops@corp.cn>\r\n\
          Subject: =?GB18030?B?t6LTqs+ivP62r7/J?=\r\n\
          Date: Sun, 20 Dec 2026 09:30:00 +0800\r\n\
          Message-ID: <bench-gb-002@corp.cn>\r\n\
          MIME-Version: 1.0\r\n\
          Content-Type: multipart/mixed; boundary=\"rf-bench-bound\"\r\n\r\n\
          --rf-bench-bound\r\n\
          Content-Type: text/plain; charset=GB18030\r\n\
          Content-Transfer-Encoding: 8bit\r\n\r\n",
    );
    raw.extend_from_slice(&gb_body);
    raw.extend_from_slice(
        b"\r\n--rf-bench-bound\r\n\
          Content-Type: application/pdf; name=\"invoice_202612.pdf\"\r\n\
          Content-Disposition: attachment; filename=\"invoice_202612.pdf\"\r\n\
          Content-Transfer-Encoding: base64\r\n\r\n",
    );
    // ~1.5 KB base64 payload
    let chunk = b"JVBERi0xLjQKJcOkw7zDtsOfCjIgMCBvYmoKPDwvTGVuZ3RoIDQ4Pj5zdHJlYW0K\r\n";
    for _ in 0..24 {
        raw.extend_from_slice(chunk);
    }
    raw.extend_from_slice(b"\r\n--rf-bench-bound--\r\n");
    raw
});

static NEWSLETTER_HTML: LazyLock<String> = LazyLock::new(|| {
    let mut s = String::with_capacity(16_384);
    s.push_str(
        r##"<html><body><script>alert('xss')</script><table bgcolor="#ffffff" cellpadding="8" cellspacing="0" width="600">"##,
    );
    for i in 0..45 {
        s.push_str(&format!(
            r##"<tr><td bgcolor="#f5f5f5" style="font-size:13px;color:#18181b;" onclick="steal()">
               <img src="cid:logo@rf" width="24" height="24"/>
               <a href="https://example.com/item/{i}">项目周报第 {i} 期：供应链与交付里程碑</a>
               <a href="javascript:evil()">bad</a></td></tr>"##
        ));
    }
    s.push_str("</table></body></html>");
    s
});

#[divan::bench]
fn parse_eml_simple_utf8(bencher: Bencher) {
    bencher
        .counter(BytesCount::of_slice(SIMPLE_UTF8_EML))
        .bench_local(|| {
            parse_eml_bytes(
                black_box(SIMPLE_UTF8_EML),
                ParseEmlParams {
                    id: "m_utf8".to_string(),
                    account_id: "acct_1",
                    folder_id: "fld_inbox",
                    imap_uid: Some(42),
                    eml_rel_path: "acct_1/INBOX/2026-12/m_utf8.eml".to_string(),
                    content_sha256: "abc".to_string(),
                    is_read: false,
                    is_starred: false,
                },
            )
        });
}

#[divan::bench]
fn parse_eml_gb18030_multipart_with_attachments(bencher: Bencher) {
    let raw = GB18030_MULTIPART_EML.as_slice();
    bencher
        .counter(BytesCount::of_slice(raw))
        .bench_local(|| {
            parse_eml_bytes(
                black_box(raw),
                ParseEmlParams {
                    id: "m_gb".to_string(),
                    account_id: "acct_1",
                    folder_id: "fld_inbox",
                    imap_uid: Some(43),
                    eml_rel_path: "acct_1/INBOX/2026-12/m_gb.eml".to_string(),
                    content_sha256: "def".to_string(),
                    is_read: true,
                    is_starred: false,
                },
            )
        });
}

#[divan::bench]
fn sanitize_email_html_newsletter(bencher: Bencher) {
    let html = NEWSLETTER_HTML.as_str();
    bencher
        .counter(BytesCount::of_str(html))
        .bench_local(|| sanitize_email_html(black_box(html)));
}

#[divan::bench]
fn decode_rfc2047_and_mutf7_roundtrip() -> (String, String, String) {
    let hdr = decode_rfc2047_header(black_box(
        "=?UTF-8?B?6LSi5Yqh5oql6KGo?= =?GB18030?B?t6LTqs+ivP62r7/J?=",
    ));
    let enc = encode_mutf7_folder(black_box("工作/财务&法务归档-2026"));
    let dec = decode_mutf7_folder(black_box(&enc));
    (hdr, enc, dec)
}

#[divan::bench]
fn parse_and_compile_cjk_search() -> Vec<String> {
    let queries = [
        "税",
        "发票",
        "财务报表",
        "from:alice@example.com has:attachment after:2026-01-01 发票 \"季度对账\"",
    ];
    queries
        .iter()
        .map(|q| {
            let parsed = parse_search_query(black_box(q));
            compile_fts5_trigram_match(&parsed.fts_terms)
        })
        .collect()
}

fn main() {
    divan::main();
}
