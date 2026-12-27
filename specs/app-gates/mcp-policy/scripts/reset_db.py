import pathlib, shutil, sqlite3

data_dir = pathlib.Path(r"C:\Users\yulin\AppData\Local\Temp\rustyfox_gate_mcp_policy")
if data_dir.exists():
    shutil.rmtree(data_dir)
data_dir.mkdir(parents=True, exist_ok=True)
(data_dir / "Mail").mkdir(exist_ok=True)

schema = (
    pathlib.Path(r"c:\Users\yulin\Documents\Projects\rox\crates\rustyfox-storage\migrations\0001_init.sql")
    .read_text(encoding="utf-8")
)
conn = sqlite3.connect(data_dir / "rustyfox.db")
conn.executescript(schema)
conn.execute(
    """INSERT INTO accounts (
        id, kind, email, display_name, imap_host, imap_port, imap_tls,
        smtp_host, smtp_port, smtp_tls, username, send_imap_id, auto_append_sent, created_at
    ) VALUES ('acc1', 'imap', 'alice@qq.com', 'Alice', 'imap.qq.com', 993, 'implicit_tls',
              'smtp.qq.com', 465, 'implicit_tls', 'alice@qq.com', 0, 1, 1700000000)"""
)
conn.execute(
    """INSERT INTO folders (id, account_id, imap_name, display_name, role, uid_validity, last_uid, unread_count)
       VALUES ('fld_inbox', 'acc1', 'INBOX', '收件箱', 'inbox', 1, 1, 1)"""
)
conn.execute(
    """INSERT INTO messages (
        id, account_id, folder_id, imap_uid, rfc_message_id, in_reply_to, references_json,
        thread_id, subject, from_name, from_addr, to_addrs, cc_addrs, date_ts, snippet,
        is_read, is_starred, has_attachment, size_bytes, eml_rel_path, content_sha256, search_norm
    ) VALUES (
        'm1', 'acc1', 'fld_inbox', 1, '<m1@qq.com>', NULL, '[]',
        'thr_m1', '2026年Q3增值税发票', '财务部', 'finance@partner.cn', 'alice@qq.com', '', 1782000000,
        '请核对发票金额', 0, 0, 0, 120, 'Mail/acc1/INBOX/2026-06/1782000000_m1.eml', 'sha_m1',
        '2026年q3增值税发票 财务部 finance@partner.cn alice@qq.com 请核对发票金额'
    )"""
)
conn.execute(
    "INSERT INTO message_bodies (message_id, text_body, html_body) VALUES ('m1', '请核对发票金额', NULL)"
)
conn.execute(
    "INSERT INTO messages_fts (message_id, subject, from_addr, to_addrs, text_body, attachment_names) VALUES ('m1', '2026年Q3增值税发票', '财务部 finance@partner.cn', 'alice@qq.com', '请核对发票金额', '')"
)
conn.commit()
conn.close()

(data_dir / "policy_ro.toml").write_text(
    "[permissions]\nallow_read = true\nallow_draft = true\nallow_send = false\n",
    encoding="utf-8",
)
(data_dir / "policy_rw.toml").write_text(
    "[permissions]\nallow_read = true\nallow_draft = true\nallow_send = true\n[limits]\nmax_sends_per_hour = 10\n",
    encoding="utf-8",
)
(data_dir / "policy_ask.toml").write_text(
    "[permissions]\nallow_read = true\nallow_draft = true\nallow_send = \"ask\"\n",
    encoding="utf-8",
)
