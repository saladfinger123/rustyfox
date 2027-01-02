use std::path::Path;

use rustyfox_core::{
    filters::{FilterAction, FilterCondition, FilterField, FilterMatchMode, FilterOp, FilterRule},
    model::{
        Account, AccountKind, AccountSyncPolicy, AttachmentMeta, Draft, Folder, FolderRole,
        MessageDetail, MessageHeader, MessageSyncState, SyncDownloadScope, SyncTimeWindow, TlsMode,
    },
};
use rustyfox_storage::{EmlStore, McpAuditRecord, StorageStore};

use crate::state::prepare_demo_dir;

fn build_demo_meeting_invite_eml() -> Vec<u8> {
    concat!(
        "From: 林薇 · 产品组 <lin.wei@team.example.org>\r\n",
        "To: demo@rustyfox.local\r\n",
        "Subject: 邀请：Q1 客户端迭代路线图评审会\r\n",
        "Message-ID: <demo8-invite@team.example.org>\r\n",
        "MIME-Version: 1.0\r\n",
        "Content-Type: multipart/alternative; boundary=\"----=_RustyFox_Demo_Cal_001\"\r\n",
        "\r\n",
        "------=_RustyFox_Demo_Cal_001\r\n",
        "Content-Type: text/plain; charset=\"utf-8\"\r\n",
        "\r\n",
        "各位好，请准时参加下周二的 Q1 客户端迭代路线图评审会，议程包括离线同步、搜索体验与安全策略复盘。\r\n",
        "------=_RustyFox_Demo_Cal_001\r\n",
        "Content-Type: text/html; charset=\"utf-8\"\r\n",
        "\r\n",
        "<div><p>各位好，</p><p>请准时参加下周二的 <strong>Q1 客户端迭代路线图评审会</strong>，重点讨论以下三项议题：</p><ul><li>阅读区交互与会议日程展示细节</li><li>大归档本地索引性能基线</li><li>MCP 只读扩展与隐私边界复查</li></ul></div>\r\n",
        "------=_RustyFox_Demo_Cal_001\r\n",
        "Content-Type: text/calendar; method=REQUEST; charset=\"utf-8\"\r\n",
        "\r\n",
        "BEGIN:VCALENDAR\r\n",
        "PRODID:-//Example Org//Calendar Demo//EN\r\n",
        "VERSION:2.0\r\n",
        "METHOD:REQUEST\r\n",
        "BEGIN:VEVENT\r\n",
        "UID:demo-roadmap-review-2027@team.example.org\r\n",
        "SEQUENCE:0\r\n",
        "DTSTAMP:20270102T060000Z\r\n",
        "DTSTART;TZID=Asia/Shanghai:20270112T140000\r\n",
        "DTEND;TZID=Asia/Shanghai:20270112T150000\r\n",
        "RRULE:FREQ=WEEKLY;BYDAY=TU;COUNT=6\r\n",
        "SUMMARY:Q1 客户端迭代路线图评审会\r\n",
        "LOCATION:线上会议室 · Teams\r\n",
        "X-MICROSOFT-SKYPETEAMSMEETINGURL:https://teams.microsoft.com/l/meetup-join/example-roadmap-review\r\n",
        "ORGANIZER;CN=\"林薇\":mailto:lin.wei@team.example.org\r\n",
        "ATTENDEE;ROLE=REQ-PARTICIPANT;PARTSTAT=ACCEPTED;CN=\"Sam\":mailto:demo@rustyfox.local\r\n",
        "ATTENDEE;ROLE=REQ-PARTICIPANT;PARTSTAT=NEEDS-ACTION;CN=\"陈工\":mailto:chen@team.example.org\r\n",
        "ATTENDEE;ROLE=OPT-PARTICIPANT;PARTSTAT=TENTATIVE;CN=\"赵明\":mailto:zhao@team.example.org\r\n",
        "STATUS:CONFIRMED\r\n",
        "END:VEVENT\r\n",
        "END:VCALENDAR\r\n",
        "------=_RustyFox_Demo_Cal_001--\r\n"
    )
    .as_bytes()
    .to_vec()
}

fn build_demo_multipart_invoice_eml(text_body: &str) -> Vec<u8> {
    // Real RFC 5322 multipart/mixed payload so clicking attachment chips in Demo Mode
    // extracts genuine bytes on-demand via `extract_attachment_bytes`.
    let boundary = "----=_RustyFox_Demo_Part_001";
    format!(
        "From: 周明 · 财务部 <finance@partner.cn>\r\n\
         To: demo@rustyfox.local\r\n\
         Cc: ops@partner.cn\r\n\
         Subject: 2026年Q3增值税专用发票确认与预算清单\r\n\
         Message-ID: <demo1@partner.cn>\r\n\
         MIME-Version: 1.0\r\n\
         Content-Type: multipart/mixed; boundary=\"{boundary}\"\r\n\
         \r\n\
         --{boundary}\r\n\
         Content-Type: text/plain; charset=\"utf-8\"\r\n\
         \r\n\
         {text_body}\r\n\
         --{boundary}\r\n\
         Content-Type: text/csv; name=\"2026预算清单.csv\"\r\n\
         Content-Disposition: attachment; filename=\"2026预算清单.csv\"\r\n\
         Content-Transfer-Encoding: base64\r\n\
         \r\n\
         77u/6aG555uuLOaAvehineOAgQrmirHkuJzljLrmioDmnK/mnI3liqHotLksMTI4MDAwLjAwCkFSTTY06YCC6YWN5LiO6aqM5pS25pSv5oyBLDQyMDAwLjAwCg==\r\n\
         --{boundary}\r\n\
         Content-Type: application/pdf; name=\"增值税发票_2026Q3.pdf\"\r\n\
         Content-Disposition: attachment; filename=\"增值税发票_2026Q3.pdf\"\r\n\
         Content-Transfer-Encoding: base64\r\n\
         \r\n\
         JVBERi0xLjQKJSBSdXN0eUZveCBEZW1vIEludm9pY2UgUERGIDEuNAolJUVPRgo=\r\n\
         --{boundary}--\r\n"
    )
    .into_bytes()
}

pub(crate) fn seed_demo_data(data_dir: &Path) -> Result<(), String> {
    prepare_demo_dir(data_dir)?;
    let store =
        StorageStore::open_file(&data_dir.join("rustyfox.db")).map_err(|e| e.to_string())?;
    let eml_store = EmlStore::new(data_dir).map_err(|e| e.to_string())?;

    store
        .upsert_account(&Account {
            id: "demo_acc_1".into(),
            kind: AccountKind::Imap,
            email: "demo@rustyfox.local".into(),
            display_name: "Sam".into(),
            imap_host: "imap.qq.com".into(),
            imap_port: 993,
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "smtp.qq.com".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: "demo@rustyfox.local".into(),
            send_imap_id: false,
            auto_append_sent: true,
        })
        .map_err(|e| e.to_string())?;

    store
        .upsert_account(&Account::new_local_archive(
            "demo_archive_tb",
            "Thunderbird 历史归档",
        ))
        .map_err(|e| e.to_string())?;

    let folders = [
        ("demo_inbox", "demo_acc_1", "INBOX", "收件箱", FolderRole::Inbox),
        ("demo_sent", "demo_acc_1", "Sent", "已发送", FolderRole::Sent),
        ("demo_drafts", "demo_acc_1", "Drafts", "草稿箱", FolderRole::Drafts),
        ("demo_archive", "demo_acc_1", "Archive", "归档", FolderRole::Archive),
        ("demo_trash", "demo_acc_1", "Trash", "已删除", FolderRole::Trash),
        ("arch_2025", "demo_archive_tb", "2025/项目合同", "2025/项目合同", FolderRole::Custom),
    ];
    for (id, aid, imap_name, display_name, role) in folders {
        store
            .upsert_folder(&Folder {
                id: id.into(),
                account_id: aid.into(),
                imap_name: imap_name.into(),
                display_name: display_name.into(),
                role,
                uid_validity: Some(100),
                last_uid: 10,
                unread_count: 0,
            })
            .map_err(|e| e.to_string())?;
    }

    let html_invoice = "<div>\
        <p>你好，</p>\
        <p>请核对附件中的 <strong>2026年Q3增值税专用发票</strong> 与 <strong>2026预算清单.csv</strong>，如有税号或金额出入请直接回复此邮件，或联系 <a href=\"mailto:finance@partner.cn\">finance@partner.cn</a>。</p>\
        <table cellpadding=\"7\" cellspacing=\"0\" border=\"1\" style=\"border-collapse: collapse; border-color: #d4d1c9; font-size: 13px; margin: 12px 0; width: 100%; max-width: 540px;\">\
        <tr bgcolor=\"#f3f2ef\"><th align=\"left\">费用明细</th><th align=\"right\">不含税金额</th><th align=\"right\">税额 (6%)</th></tr>\
        <tr><td>华东区技术服务费</td><td align=\"right\">¥128,000.00</td><td align=\"right\">¥7,680.00</td></tr>\
        <tr><td>ARM64 适配与验收支持</td><td align=\"right\">¥42,000.00</td><td align=\"right\">¥2,520.00</td></tr>\
        </table>\
        <p>参考对账入口：<a href=\"https://example.com/invoice-check\">打开对账页面</a>（外链由系统默认浏览器打开，远程追踪像素与脚本已被 CSP 拦截）。</p>\
        <img src=\"https://tracker.example.com/pixel.png\" alt=\"远程追踪像素\" />\
        <script>alert('blocked')</script>\
        </div>";

    let html_arch = "<div>\
        <p>团队好，</p>\
        <p>本次架构评审确认三项基线：</p>\
        <ol>\
        <li>协议聚焦 <strong>IMAP + SMTP</strong>，彻底移除 POP3 与腾讯企业邮箱分支；</li>\
        <li>邮件主存储以标准 RFC 5322 <code>.eml</code> 目录树为单一事实源，SQLite FTS5 支持随时 <code>rebuild-index</code>；</li>\
        <li>MCP 写操作默认关闭，仅通过本地设置或 <code>mcp_policy.toml</code> 显式授权，全部写入审计日志。</li>\
        </ol>\
        <blockquote>原始会议纪要：建议优先覆盖 63.7 GB Thunderbird 离线归档的流式 <code>import-mbox</code> 场景，单文件 20 GB 不可整文件加载进内存。</blockquote>\
        </div>";

    let html_reply = "<div>\
        <p>已确认，周五 14:00 同步 Windows 11 ARM64 NSIS 安装包与实测报告。</p>\
        <blockquote>在 2026-12-20 09:30，陈工 &lt;chen@163.com&gt; 写道：<br/>本次架构评审确认三项基线：IMAP+SMTP 单轨、开放 .eml 存储、MCP 默认只读。</blockquote>\
        </div>";

    let demo_specs: Vec<(MessageDetail, &'static str, Option<Vec<u8>>)> = vec![
        (
            MessageDetail {
                header: MessageHeader {
                    id: "demo_m1".into(),
                    account_id: "demo_acc_1".into(),
                    folder_id: "demo_inbox".into(),
                    imap_uid: Some(101),
                    rfc_message_id: Some("<demo1@partner.cn>".into()),
                    in_reply_to: None,
                    references: vec![],
                    thread_id: "thr_demo_1".into(),
                    subject: "2026年Q3增值税专用发票确认与预算清单".into(),
                    from_name: Some("周明 · 财务部".into()),
                    from_addr: "finance@partner.cn".into(),
                    to_addrs: "demo@rustyfox.local".into(),
                    cc_addrs: "ops@partner.cn".into(),
                    date_ts: 1_797_758_000,
                    snippet: "请核对附件中的 2026年Q3增值税专用发票 与 2026预算清单.csv，周五前确认。".into(),
                    is_read: false,
                    is_starred: true,
                    has_attachment: true,
                    size_bytes: 184_320,
                    eml_rel_path: String::new(),
                    content_sha256: String::new(),
                    sync_state: MessageSyncState::Full,
                    sender_auth: rustyfox_core::model::SenderAuthStatus::Unverifiable,
                },
                text_body: "你好，请核对 2026 年 Q3 增值税专用发票及预算表，确认无误后请在周五前回复。".into(),
                html_body: Some(html_invoice.into()),
                attachments: vec![
                    AttachmentMeta {
                        id: "att_1".into(),
                        message_id: "demo_m1".into(),
                        filename: "2026预算清单.csv".into(),
                        content_type: "text/csv".into(),
                        size_bytes: 94,
                        content_id: None,
                        part_index: 0,
                        imap_section: None,
                        is_cached: true,
                        is_inline: false,
                    },
                    AttachmentMeta {
                        id: "att_2".into(),
                        message_id: "demo_m1".into(),
                        filename: "增值税发票_2026Q3.pdf".into(),
                        content_type: "application/pdf".into(),
                        size_bytes: 45,
                        content_id: None,
                        part_index: 1,
                        imap_section: None,
                        is_cached: true,
                        is_inline: false,
                    },
                ],
            },
            "INBOX",
            Some(build_demo_multipart_invoice_eml(
                "你好，请核对 2026 年 Q3 增值税专用发票及预算表，确认无误后请在周五前回复。",
            )),
        ),
        (
            MessageDetail {
                header: MessageHeader {
                    id: "demo_m2".into(),
                    account_id: "demo_acc_1".into(),
                    folder_id: "demo_inbox".into(),
                    imap_uid: Some(102),
                    rfc_message_id: Some("<demo2@163.com>".into()),
                    in_reply_to: None,
                    references: vec![],
                    thread_id: "thr_demo_2".into(),
                    subject: "RustyFox Windows ARM64 架构评审纪要".into(),
                    from_name: Some("陈工".into()),
                    from_addr: "chen@163.com".into(),
                    to_addrs: "demo@rustyfox.local".into(),
                    cc_addrs: "linhua@qq.com".into(),
                    date_ts: 1_797_742_000,
                    snippet: "本次架构评审确认 IMAP+SMTP 单轨、开放 .eml 存储、中文双路径检索与 MCP 审计日志。".into(),
                    is_read: true,
                    is_starred: false,
                    has_attachment: false,
                    size_bytes: 6_400,
                    eml_rel_path: String::new(),
                    content_sha256: String::new(),
                    sync_state: MessageSyncState::Full,
                    sender_auth: rustyfox_core::model::SenderAuthStatus::Unverifiable,
                },
                text_body: "团队好，本次架构评审确认 IMAP+SMTP 单轨、标准 .eml 目录树存储与 MCP 审计日志。".into(),
                html_body: Some(html_arch.into()),
                attachments: vec![],
            },
            "INBOX",
            None,
        ),
        (
            MessageDetail {
                header: MessageHeader {
                    id: "demo_m3".into(),
                    account_id: "demo_acc_1".into(),
                    folder_id: "demo_inbox".into(),
                    imap_uid: Some(103),
                    rfc_message_id: Some("<demo3@qq.com>".into()),
                    in_reply_to: Some("<demo2@163.com>".into()),
                    references: vec!["<demo2@163.com>".into()],
                    thread_id: "thr_demo_2".into(),
                    subject: "回复：RustyFox Windows ARM64 架构评审纪要".into(),
                    from_name: Some("林华".into()),
                    from_addr: "linhua@qq.com".into(),
                    to_addrs: "demo@rustyfox.local".into(),
                    cc_addrs: "chen@163.com".into(),
                    date_ts: 1_797_752_000,
                    snippet: "已确认，周五 14:00 同步 Windows 11 ARM64 NSIS 安装包与实测报告。".into(),
                    is_read: false,
                    is_starred: false,
                    has_attachment: false,
                    size_bytes: 2_800,
                    eml_rel_path: String::new(),
                    content_sha256: String::new(),
                    sync_state: MessageSyncState::Full,
                    sender_auth: rustyfox_core::model::SenderAuthStatus::Unverifiable,
                },
                text_body: "已确认，周五 14:00 同步 Windows 11 ARM64 NSIS 安装包与实测报告。".into(),
                html_body: Some(html_reply.into()),
                attachments: vec![],
            },
            "INBOX",
            None,
        ),
        (
            MessageDetail {
                header: MessageHeader {
                    id: "demo_m4".into(),
                    account_id: "demo_acc_1".into(),
                    folder_id: "demo_inbox".into(),
                    imap_uid: Some(104),
                    rfc_message_id: Some("<demo4@github.com>".into()),
                    in_reply_to: None,
                    references: vec![],
                    thread_id: "thr_demo_4".into(),
                    subject: "[rustyfox] Release v0.2.0-arm64 build checklist".into(),
                    from_name: Some("GitHub Actions".into()),
                    from_addr: "noreply@github.com".into(),
                    to_addrs: "demo@rustyfox.local".into(),
                    cc_addrs: String::new(),
                    date_ts: 1_797_660_000,
                    snippet: "PE Machine 0xAA64 verified for rustyfox.exe, rustyfox-mcp.exe, rustyfox-cli.exe.".into(),
                    is_read: true,
                    is_starred: false,
                    has_attachment: false,
                    size_bytes: 1_900,
                    eml_rel_path: String::new(),
                    content_sha256: String::new(),
                    sync_state: MessageSyncState::Full,
                    sender_auth: rustyfox_core::model::SenderAuthStatus::Unverifiable,
                },
                text_body: "All three Windows ARM64 binaries passed PE 0xAA64 header verification and clippy -D warnings.".into(),
                html_body: None,
                attachments: vec![],
            },
            "INBOX",
            None,
        ),
        (
            MessageDetail {
                header: MessageHeader {
                    id: "demo_m5".into(),
                    account_id: "demo_archive_tb".into(),
                    folder_id: "arch_2025".into(),
                    imap_uid: None,
                    rfc_message_id: Some("<arch2025@vendor.cn>".into()),
                    in_reply_to: None,
                    references: vec![],
                    thread_id: "thr_arch_1".into(),
                    subject: "【历史归档】2025年度设备采购合同扫描件（GB18030）".into(),
                    from_name: Some("采购部档案".into()),
                    from_addr: "procurement@vendor.cn".into(),
                    to_addrs: "demo@rustyfox.local".into(),
                    cc_addrs: String::new(),
                    date_ts: 1_750_000_000,
                    snippet: "此邮件由 Thunderbird mbox 流式导入至本地归档账户，无 IMAP UID 依赖，可直接全文检索。".into(),
                    is_read: true,
                    is_starred: true,
                    has_attachment: false,
                    size_bytes: 4_200,
                    eml_rel_path: String::new(),
                    content_sha256: String::new(),
                    sync_state: MessageSyncState::Full,
                    sender_auth: rustyfox_core::model::SenderAuthStatus::Unverifiable,
                },
                text_body: "此邮件由 Thunderbird mbox 流式导入至本地归档账户，保留原始 RFC 5322 .eml 文件，可随时导出为标准 mbox 或重建索引。".into(),
                html_body: None,
                attachments: vec![],
            },
            "2025/项目合同",
            None,
        ),
        (
            MessageDetail {
                header: MessageHeader {
                    id: "demo_m8".into(),
                    account_id: "demo_acc_1".into(),
                    folder_id: "demo_inbox".into(),
                    imap_uid: Some(108),
                    rfc_message_id: Some("<demo8-invite@team.example.org>".into()),
                    in_reply_to: None,
                    references: vec![],
                    thread_id: "thr_demo_8".into(),
                    subject: "邀请：Q1 客户端迭代路线图评审会".into(),
                    from_name: Some("林薇 · 产品组".into()),
                    from_addr: "lin.wei@team.example.org".into(),
                    to_addrs: "demo@rustyfox.local".into(),
                    cc_addrs: String::new(),
                    date_ts: 1_798_880_000,
                    snippet: "请准时参加下周二的 Q1 客户端迭代路线图评审会（含日历邀请）。".into(),
                    is_read: false,
                    is_starred: false,
                    has_attachment: false,
                    size_bytes: 2_400,
                    eml_rel_path: String::new(),
                    content_sha256: String::new(),
                    sync_state: MessageSyncState::Full,
                    sender_auth: rustyfox_core::model::SenderAuthStatus::Pass,
                },
                text_body: "各位好，请准时参加下周二的 Q1 客户端迭代路线图评审会，议程包括离线同步、搜索体验与安全策略复盘。".into(),
                html_body: Some(
                    "<div><p>各位好，</p><p>请准时参加下周二的 <strong>Q1 客户端迭代路线图评审会</strong>，重点讨论以下三项议题：</p><ul><li>阅读区交互与会议日程展示细节</li><li>大归档本地索引性能基线</li><li>MCP 只读扩展与隐私边界复查</li></ul></div>"
                        .into(),
                ),
                attachments: vec![],
            },
            "INBOX",
            Some(build_demo_meeting_invite_eml()),
        ),
    ];

    for (mut detail, folder_seg, custom_raw) in demo_specs {
        let raw_bytes = custom_raw.unwrap_or_else(|| {
            format!(
                "From: {} <{}>\r\nTo: {}\r\nSubject: {}\r\nMessage-ID: {}\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n{}\r\n",
                detail.header.from_name.as_deref().unwrap_or(""),
                detail.header.from_addr,
                detail.header.to_addrs,
                detail.header.subject,
                detail.header.rfc_message_id.as_deref().unwrap_or("<demo@local>"),
                detail.text_body
            )
            .into_bytes()
        });
        let (rel_path, sha256) = eml_store
            .write_eml(
                &detail.header.account_id,
                folder_seg,
                detail.header.date_ts,
                &detail.header.id,
                &raw_bytes,
            )
            .map_err(|e| e.to_string())?;
        detail.header.eml_rel_path = rel_path;
        detail.header.content_sha256 = sha256;
        store.insert_message(&detail).map_err(|e| e.to_string())?;
        let _ = store.index_calendar_event_from_raw_eml(
            &detail.header.id,
            &detail.header.account_id,
            &detail.header.from_addr,
            &raw_bytes,
        );
    }

    // Seed partial-sync demo messages (BodyOnly and HeadersOnly) without writing partial .eml files
    store
        .insert_message(&MessageDetail {
            header: MessageHeader {
                id: "demo_m6".into(),
                account_id: "demo_acc_1".into(),
                folder_id: "demo_inbox".into(),
                imap_uid: Some(105),
                rfc_message_id: Some("<demo6@partner.cn>".into()),
                in_reply_to: None,
                references: vec![],
                thread_id: "thr_demo_6".into(),
                subject: "Q4 云资源扩容报价单（仅缓存正文）".into(),
                from_name: Some("云架构组".into()),
                from_addr: "cloud-ops@partner.cn".into(),
                to_addrs: "demo@rustyfox.local".into(),
                cc_addrs: String::new(),
                date_ts: 1_797_640_000,
                snippet: "正文已按「仅正文」策略缓存至本地；点击附件栏中的云端附件可按需下载。".into(),
                is_read: true,
                is_starred: false,
                has_attachment: true,
                size_bytes: 2_680_000,
                eml_rel_path: String::new(),
                content_sha256: String::new(),
                sync_state: MessageSyncState::BodyOnly,
                sender_auth: rustyfox_core::model::SenderAuthStatus::Unverifiable,
            },
            text_body: "你好，已整理 Q4 云资源扩容报价汇总。邮件正文已离线缓存，较大附件仅在查看或双击打开时按需拉取。".into(),
            html_body: Some(
                "<div><p>你好，</p><p>已整理 <strong>Q4 云资源扩容报价汇总</strong>。本封演示邮件处于 <code>body_only</code> 状态，附件尚未落盘，点击附件栏中的云端附件即可按需下载。</p></div>"
                    .into(),
            ),
            attachments: vec![AttachmentMeta {
                id: "att_demo_6".into(),
                message_id: "demo_m6".into(),
                filename: "Q4扩容预算明细_2.5MB.pdf".into(),
                content_type: "application/pdf".into(),
                size_bytes: 2_580_000,
                content_id: None,
                part_index: 0,
                imap_section: Some("2".into()),
                is_cached: false,
                is_inline: false,
            }],
        })
        .map_err(|e| e.to_string())?;

    store
        .insert_message(&MessageDetail {
            header: MessageHeader {
                id: "demo_m7".into(),
                account_id: "demo_acc_1".into(),
                folder_id: "demo_inbox".into(),
                imap_uid: Some(106),
                rfc_message_id: Some("<demo7@partner.cn>".into()),
                in_reply_to: None,
                references: vec![],
                thread_id: "thr_demo_7".into(),
                subject: "月度安全合规巡检汇总（仅标题）".into(),
                from_name: Some("安全中心".into()),
                from_addr: "security@partner.cn".into(),
                to_addrs: "demo@rustyfox.local".into(),
                cc_addrs: String::new(),
                date_ts: 1_797_630_000,
                snippet: "此封邮件仅同步了信头摘要，点击「加载正文」或启用自动拉取即可查看完整内容。".into(),
                is_read: true,
                is_starred: false,
                has_attachment: false,
                size_bytes: 48_000,
                eml_rel_path: String::new(),
                content_sha256: String::new(),
                sync_state: MessageSyncState::HeadersOnly,
                sender_auth: rustyfox_core::model::SenderAuthStatus::Unverifiable,
            },
            text_body: String::new(),
            html_body: None,
            attachments: vec![],
        })
        .map_err(|e| e.to_string())?;

    let mut demo_policy = AccountSyncPolicy::default_for_account("demo_acc_1");
    demo_policy.time_window = SyncTimeWindow::Days30;
    demo_policy.download_scope = SyncDownloadScope::BodyOnly;
    store
        .upsert_account_sync_policy(&demo_policy)
        .map_err(|e| e.to_string())?;

    // Demo colored labels & assignments
    let _ = store.upsert_label(Some("lbl_finance"), "财务发票", "#d97706");
    let _ = store.upsert_label(Some("lbl_arch"), "架构评审", "#2563eb");
    let _ = store.upsert_label(Some("lbl_contract"), "合同归档", "#16a34a");
    let _ = store.add_label_to_message("demo_m1", "财务发票");
    let _ = store.add_label_to_message("demo_m2", "架构评审");
    let _ = store.add_label_to_message("demo_m3", "架构评审");
    let _ = store.add_label_to_message("demo_m5", "合同归档");

    // Demo filter rules
    let _ = store.upsert_filter(&FilterRule {
        id: "flt_demo_invoice".into(),
        name: "财务发票自动贴标并星标".into(),
        enabled: true,
        priority: 10,
        match_mode: FilterMatchMode::All,
        account_id: None,
        conditions: vec![
            FilterCondition {
                field: FilterField::Subject,
                op: FilterOp::Contains,
                value: "发票".into(),
            },
            FilterCondition {
                field: FilterField::HasAttachment,
                op: FilterOp::IsTrue,
                value: String::new(),
            },
        ],
        actions: vec![
            FilterAction::AddLabel {
                label_name: "财务发票".into(),
            },
            FilterAction::Star,
        ],
        stop_processing: true,
        created_at: 1_797_700_000,
        updated_at: 1_797_700_000,
    });
    let _ = store.upsert_filter(&FilterRule {
        id: "flt_demo_ci".into(),
        name: "GitHub 构建通知自动标为已读".into(),
        enabled: true,
        priority: 20,
        match_mode: FilterMatchMode::Any,
        account_id: Some("demo_acc_1".into()),
        conditions: vec![FilterCondition {
            field: FilterField::From,
            op: FilterOp::Contains,
            value: "noreply@github.com".into(),
        }],
        actions: vec![FilterAction::MarkRead],
        stop_processing: false,
        created_at: 1_797_700_100,
        updated_at: 1_797_700_100,
    });

    store
        .save_draft(&Draft {
            id: "demo_draft_1".into(),
            account_id: "demo_acc_1".into(),
            to_addrs: "finance@partner.cn".into(),
            cc_addrs: "ops@partner.cn".into(),
            bcc_addrs: String::new(),
            subject: "回复：2026年Q3增值税专用发票确认".into(),
            html_body: "<p>周明你好，两笔金额已核对无误，可安排开票。</p>".into(),
            text_body: "周明你好，两笔金额已核对无误，可安排开票。".into(),
            in_reply_to: Some("<demo1@partner.cn>".into()),
            updated_at: 1_797_759_000,
            followup_delay_secs: None,
            followup_remind_at: None,
        })
        .map_err(|e| e.to_string())?;

    let _ = store.record_mcp_audit(&McpAuditRecord {
        ts: 1_797_758_500,
        transport: "http",
        tool_name: "search_messages",
        account_id: Some("demo_acc_1"),
        args_digest: "query=发票",
        allowed: true,
        outcome: "ok",
        detail: "returned 1 message(s)",
    });
    let _ = store.record_mcp_audit(&McpAuditRecord {
        ts: 1_797_758_900,
        transport: "stdio",
        tool_name: "send_email",
        account_id: Some("demo_acc_1"),
        args_digest: "to=finance@partner.cn",
        allowed: false,
        outcome: "denied",
        detail: "policy denied: permissions.allow_send = false",
    });

    store
        .refresh_folder_unread_counts()
        .map_err(|e| e.to_string())?;
    Ok(())
}
