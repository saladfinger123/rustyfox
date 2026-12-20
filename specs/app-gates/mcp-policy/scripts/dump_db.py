import json, pathlib, sqlite3

data_dir = pathlib.Path(r"C:\Users\yulin\AppData\Local\Temp\rustyfox_gate_mcp_policy")
conn = sqlite3.connect(data_dir / "rustyfox.db")
drafts = conn.execute("SELECT account_id, subject, text_body FROM drafts ORDER BY subject ASC").fetchall()
msgs = conn.execute("SELECT subject, to_addrs FROM messages ORDER BY subject ASC").fetchall()
audits = conn.execute("SELECT tool_name, allowed, outcome FROM mcp_audit_log ORDER BY id ASC").fetchall()
conn.close()
print(
    json.dumps(
        {
            "drafts": [{"account_id": a, "subject": s, "text_body": b} for a, s, b in drafts],
            "messages": [{"subject": s, "to_addrs": t} for s, t in msgs],
            "audit": [{"tool": t, "allowed": bool(al), "outcome": o} for t, al, o in audits],
        },
        ensure_ascii=False,
        sort_keys=True,
    )
)
