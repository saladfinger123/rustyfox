import pathlib, shutil, sqlite3

data_dir = pathlib.Path(r"C:\Users\yulin\AppData\Local\Temp\rustyfox_gate_mail_send")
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
conn.commit()
conn.close()
