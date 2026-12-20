# 03 — Email Provider Presets & MIME/Charset Quirks (Clean-Room Spec)

Derived from `7.2.25.600/Info/ServerConf.txt` (153 lines), `MXServerConf.txt`, and `Template/SysTemplate/*.mht`. **Tencent Exmail (`exmail.qq.com` / `qqbizdomain`) and POP3 are permanently excluded** per project scope; RustyFox is strictly IMAP + SMTP end-to-end.

## 1. Mainstream IMAP + SMTP Autoconfig Presets (Updated to Modern Implicit TLS / STARTTLS)

| Domain(s) | IMAP Host | IMAP Port / TLS | SMTP Host | SMTP Port / TLS | Username Format | Special Protocol Flags (Verified) |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| `qq.com`, `foxmail.com`, `vip.qq.com` | `imap.qq.com` | `993` (Implicit TLS) | `smtp.qq.com` | `465` (Implicit TLS) | Full email (`IMAPEntireAddress=1`) | Requires QQ Mail authorization code (授权码); Foxmail legacy `ServerConf.txt` listed port 143+SSL, RustyFox enforces modern 993 TLS |
| `163.com` | `imap.163.com` | `993` (Implicit TLS) | `smtp.163.com` | `465` (Implicit TLS) | Full email (`IMAPEntireAddress=1`) | **Must send RFC 2971 IMAP `ID` command** on connect (`name`, `version`, `vendor`) to prevent `Unsafe Login` rejection; requires authorization code |
| `126.com` | `imap.126.com` | `993` (Implicit TLS) | `smtp.126.com` | `465` (Implicit TLS) | Full email | Same NetEase RFC 2971 IMAP `ID` requirement |
| `vip.163.com` | `imap.vip.163.com` | `993` (Implicit TLS) | `smtp.vip.163.com` | `465` (Implicit TLS) | Full email | Same NetEase RFC 2971 IMAP `ID` requirement |
| `yeah.net` | `imap.yeah.net` | `993` (Implicit TLS) | `smtp.yeah.net` | `465` (Implicit TLS) | Full email | Same NetEase RFC 2971 IMAP `ID` requirement |
| `139.com` | `imap.139.com` | `993` (Implicit TLS) | `smtp.139.com` | `465` (Implicit TLS) | Full email | Standard IMAP/SMTP |
| `189.cn` | `imap.189.cn` | `993` (Implicit TLS) | `smtp.189.cn` | `465` (Implicit TLS) | Full email | Standard IMAP/SMTP |
| `aliyun.com` | `imap.aliyun.com` | `993` (Implicit TLS) | `smtp.aliyun.com` | `465` (Implicit TLS) | Full email | Standard IMAP/SMTP |
| `sina.com`, `sina.cn`, `vip.sina.com` | `imap.sina.com` | `993` (Implicit TLS) | `smtp.sina.com` | `465` (Implicit TLS) | Full email | Standard IMAP/SMTP |
| `gmail.com`, `googlemail.com` | `imap.gmail.com` | `993` (Implicit TLS) | `smtp.gmail.com` | `465` (Implicit TLS) | Full email | **`auto_append_sent = false`** (`IMAPMoveToSentBox=0` in Foxmail `ServerConf.txt` — Gmail automatically copies SMTP-sent messages into `[Gmail]/Sent Mail`; client must NOT append a duplicate) |
| `icloud.com`, `me.com`, `mac.com` | `imap.mail.me.com` | `993` (Implicit TLS) | `smtp.mail.me.com` | `587` (STARTTLS) | Full email | App-specific password required |
| `outlook.com`, `hotmail.com`, `live.com`, `live.cn` | `outlook.office365.com` | `993` (Implicit TLS) | `smtp-mail.outlook.com` | `587` (STARTTLS) | Full email | Modern OAuth2 / App Password endpoint (Foxmail's legacy `ServerConf.txt` still held deprecated `live.com` POP3 entries) |

### Fallback Discovery
For domains not in the built-in table, RustyFox queries DNS SRV records per **RFC 6186** (`_imaps._tcp.<domain>`, `_submissions._tcp.<domain>`) and falls back to manual IMAP/SMTP setup.

## 2. Chinese & Real-World MIME / Encoding Quirks (Input to Phase 2 `rust-anything` Oracle #1)
Observed across Foxmail `SysTemplate` (`charset="GB2312"`, `=?GB2312?B?...?=`, `quoted-printable`) and real Chinese mail servers (QQ/163/126/Foxmail senders):
1. **GB2312 / GBK / GB18030 Decoding & Mislabeling**:
   - Legacy senders label headers or bodies `GB2312` or `GBK` while actually emitting **GB18030** codepoints (e.g., `€`, rare CJK characters). Always decode `gb2312` and `gbk` via `GB18030` (superset per WHATWG Encoding Standard).
   - Some mailers omit charset or mislabel raw GB18030 bytes as `ISO-8859-1` / `us-ascii`: when raw non-ASCII bytes are present in headers or filenames, try strict UTF-8 first, then fall back to `GB18030` before `Windows-1252`.
2. **Malformed RFC 2047 Encoded-Words**:
   - Adjacent encoded-words separated by whitespace must strip inter-word whitespace per RFC 2047 §6.2, **while preserving whitespace between an encoded-word and plain ASCII text**.
   - Broken mailers split a single multibyte UTF-8 or GB18030 character across two adjacent RFC 2047 chunks with the same charset -> concatenate raw decoded bytes of adjacent same-charset encoded-words **before** character decoding.
   - Missing space before/after encoded-words (e.g., `Re:=?UTF-8?B?...?=`) -> decode permissively instead of emitting raw `=?UTF-8?...`.
3. **RFC 2231 & Raw Attachment Filenames**:
   - Support RFC 2231 `filename*=UTF-8''...` and numbered continuations (`filename*0*=UTF-8''...; filename*1*=...` and non-encoded `filename*0="..."; filename*1="..."`).
   - Support non-standard RFC 2047 encoded-words inside quoted `Content-Disposition: filename="=?GB18030?B?...?="` (very common from Foxmail/QQ/163).
   - Sanitize decoded filenames before disk save (strip path separators, `..`, Windows reserved names `CON`/`NUL`/`PRN`/`AUX`/`COM1`–`LPT9`, and control chars).
4. **IMAP Folder Names (RFC 3501 Modified UTF-7)**:
   - Chinese mail servers (`163.com`, `qq.com`, custom Dovecot/Cyrus) return folder names encoded in Modified UTF-7 (e.g., `&XfJT0ZAB-` = `已发送`, `&g0l6P3ux-` = `草稿箱`, `&V4NXPpCuTvY-` = `垃圾邮件`, `&XfJSIJZk-` = `已删除`).
   - Map `SPECIAL-USE` attributes (`\Sent`, `\Drafts`, `\Trash`, `\Junk`, `\Archive`) first, then fall back to known English + Simplified/Traditional Chinese folder name aliases.

## 3. Reply / Forward Quote & Signature Templates
Observed in `Template/SysTemplate/HTML邮件.mht`, `英文邮件.mht`, `纯文本邮件.txt`, and `Foxmail.exe` markers (`FMSigSeperator`, `FMOriginalContent`):
- **Signature Separator**:
  - Plaintext: `\r\n\r\n--------------\r\n<signature>`
  - HTML: `<hr id="FMSigSeperator" style="width: 210px; height: 1px; border: 0; background-color: #d6d3cd;" />`
- **Reply / Forward Header Block**:
  - Clean separator matching Foxmail convention:
    - Chinese locale: `------------------ 原始邮件 ------------------`
    - English locale: `------------------ Original ------------------`
  - Metadata block (`发件人` / `发送时间` / `收件人` / `抄送` / `主题`, or English equivalents) wrapped in a semantic `<blockquote class="rf-quote">` so RustyFox's reading pane can automatically collapse/expand it cleanly.
- **Subject Normalization for Threading**:
  - Strip repeating prefixes case-insensitively: `Re:`, `Fwd:`, `Fw:`, `回复:`, `答复:`, `转发:`, fullwidth colons `：`, and optional `[External]` / numbered `Re[2]:` markers.

## 4. Search Query DSL (Input to Phase 2 `rust-anything` Oracle #2)
- Structured operators: `from:`, `to:`, `cc:`, `subject:`, `folder:`, `label:`, `has:attachment`, `is:unread`, `is:read`, `is:starred`, `before:YYYY-MM-DD`, `after:YYYY-MM-DD`, quoted phrases `"exact phrase"`, and negation `-term` / `-from:foo`.
- **CJK Dual-Path Routing**:
  - Tokens with `>= 3` characters (CJK or Latin) route to SQLite `FTS5` `trigram` index (`messages_fts MATCH ...`).
  - Tokens with `1–2` CJK characters route to normalized column `LIKE` predicates (`subject`, `from_addr`, `to_addrs`, `text_body`, `attachment_names`) so single-character (`税`, `单`) and two-character (`发票`, `合同`, `报价`) Chinese searches always hit accurately without trigram misses.
