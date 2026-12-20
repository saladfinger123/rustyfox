import json, pathlib, sqlite3

data_dir = pathlib.Path(r"C:\Users\yulin\AppData\Local\Temp\rustyfox_gate_mail_send")
conn = sqlite3.connect(data_dir / "rustyfox.db")
msgs = conn.execute(
    "SELECT subject, from_addr, to_addrs, is_read, eml_rel_path FROM messages ORDER BY subject ASC"
).fetchall()
out = []
for subj, from_addr, to_addrs, is_read, eml_rel in msgs:
    exists = (data_dir / eml_rel).is_file() if eml_rel else False
    out.append(
        {
            "subject": subj,
            "from_addr": from_addr,
            "to_addrs": to_addrs,
            "is_read": bool(is_read),
            "eml_exists": exists,
            "eml_suffix": pathlib.Path(eml_rel).suffix,
        }
    )
conn.close()
print(json.dumps({"messages": out}, ensure_ascii=False, sort_keys=True))
