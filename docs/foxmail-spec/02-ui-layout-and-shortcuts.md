# 02 — Foxmail UI Layout, Conversation Mechanics & Keyboard Shortcuts (Clean-Room Spec)

Derived from REA static inspection of `7.2.25.600/Template/Conversation/*`, `Template/HtmlEditor/Compose/*`, and `Languages/{Chinese,English}.lgb`. Visual presentation in RustyFox follows `docs/DESIGN.md` (modern anti-AI-slop Windows 11 native craft); this document defines the **functional workflow and keyboard muscle memory** to preserve.

## 1. Workspace Structure
- **Tabbed Top Chrome**:
  - Pinned primary `邮件` (Mail) tab + dynamic **Compose** and **Read-in-Tab** tabs.
  - Supports next tab, previous tab, close active tab, middle-click close, and unsaved draft indicator.
- **3-Pane Mail Workspace (with Layout Switcher)**:
  - **Pane 1 (Account & Folder Tree)**: Unified/Smart views (`全部收件箱`, `未读`, `星标`, `草稿箱`, `已发送`, `废纸篓`) + per-account IMAP folders + Labels.
  - **Pane 2 (Message List)**: High-density list (`Compact 44px` default matching Foxmail scan density; `Comfortable 60px` optional) with unread marker, star/stick, attachment clip, date/time column, quick filter bar, and multi-select bulk actions.
  - **Pane 3 (Conversation Reading Pane + Docked Quick Reply)**:
    - Can toggle layout orientation (`Change layout`: right reading pane / bottom reading pane / list-only).

## 2. Conversation & Reading Pane Behaviors (Observed in `Template/Conversation/Main.js`)
1. **Collapsible Thread Entries (`mail_entry_head.html`)**:
   - Older messages in a thread collapse into a compact single-row preview bar showing: unread dot, sender display name, single-line abstract snippet, attachment icon, and short date/time.
   - Clicking a collapsed header expands the full message body; clicking an expanded header collapses it back.
2. **Collapsible Quoted Content (`mail_entry_content_blockquote.html`)**:
   - Quoted reply blocks inside a message body render with a compact toggle bar (`显示引用文字` / `隐藏引用文字`, `~160–200ms` transition).
3. **Inline Docked Quick Reply (`mail_fastreply.html`)**:
   - Anchored at the bottom of the reading pane with:
     - Recipient summary (`收件人: ...`)
     - Plaintext/lightweight reply editor with **200ms debounced draft autosave**
     - One-click **Pop-out to Full Compose Tab** button (`compose_button`)
     - `取消` (`Cancel`) and `发送` (`Send`, disabled when empty)
4. **Collapsible Attachment Strip (`mail_entry_info_attachments_area.html`)**:
   - Compact attachment chips showing filename + size + quick preview / save-as / save-all; collapses cleanly when attachment count exceeds 1 row with an expand count toggle.
5. **Reading-Pane Search Hit Highlighting (`_foxmailHighlightInTextNode`)**:
   - When opening a message from search results, matching query terms are highlighted safely inside text nodes without breaking HTML structure.
6. **Reading-Pane Font Zoom**:
   - `Ctrl+Shift+>` enlarges reading font size; `Ctrl+Shift+<` reduces reading font size (observed in both `Chinese.lgb` and `Main.js` `ZoomFontSize`).

## 3. Keyboard Shortcut Registry (Derived from `TShortCutManagerFrame`)
Foxmail ships three switchable preset profiles (`Default`, `Outlook`, `Gmail`) plus optional send-shortcut confirmation (`Confirm when using keyboard shortcut to send message`). RustyFox implements the core mail & compose action table with **Foxmail Default** active out of the box and preset switching in Settings:

### Main Workspace Shortcuts
| Action ID | Foxmail Action Name | Default Key | Outlook Style | Gmail Style |
| :--- | :--- | :--- | :--- | :--- |
| `mail.new` | New (`写邮件`) | `Ctrl+N` | `Ctrl+N` | `C` |
| `mail.open` | Open mail in tab | `Enter` | `Ctrl+O` | `O` / `Enter` |
| `mail.sync_current` | Receive current account | `F5` | `F9` | `Shift+I` |
| `mail.sync_all` | Receive all accounts | `Ctrl+F5` | `Ctrl+M` | `Ctrl+Shift+R` |
| `mail.reply` | Reply | `Ctrl+R` | `Ctrl+R` | `R` |
| `mail.reply_all` | Reply All | `Ctrl+Shift+R` | `Ctrl+Shift+R` | `A` |
| `mail.forward` | Forward | `Ctrl+F` (when reading) / `Ctrl+Shift+F` | `Ctrl+F` | `F` |
| `mail.quick_reply` | Focus Quick Reply | `R` | `Alt+R` | `Shift+R` |
| `mail.mark_read` | Mark as read | `Ctrl+Q` | `Ctrl+Q` | `Shift+I` |
| `mail.mark_unread` | Mark as unread | `Ctrl+U` | `Ctrl+U` | `Shift+U` |
| `mail.star` | Stick / Star | `S` | `Insert` | `S` |
| `mail.archive` | Archive message | `Ctrl+E` | `Backspace` | `E` |
| `mail.delete` | Move to Trash | `Delete` | `Delete` | `#` |
| `mail.delete_permanent` | Permanent Delete | `Shift+Delete` | `Shift+Delete` | `Shift+Delete` |
| `mail.view_source` | View raw EML source | `Ctrl+Alt+U` | `Ctrl+Alt+U` | `Ctrl+Alt+U` |
| `nav.inbox` | Return to Inbox | `Ctrl+1` | `Ctrl+1` | `G then I` |
| `nav.drafts` | Return to Drafts | `Ctrl+2` | `Ctrl+2` | `G then D` |
| `nav.sent` | Return to Sent | `Ctrl+3` | `Ctrl+3` | `G then T` |
| `nav.search` | Focus search box | `Ctrl+E` / `F3` / `/` | `Ctrl+E` | `/` |
| `nav.command_palette` | Command Palette (RustyFox) | `Ctrl+K` | `Ctrl+K` | `Ctrl+K` |
| `tab.next` / `tab.prev` | Next / Previous tab | `Ctrl+Tab` / `Ctrl+Shift+Tab` | Same | Same |
| `tab.close` | Close active tab | `Ctrl+W` | `Ctrl+W` | `Ctrl+W` |
| `view.zoom_in` / `view.zoom_out` | Enlarge / Reduce reading font | `Ctrl+Shift+>` / `Ctrl+Shift+<` | Same | Same |
| `view.toggle_layout` | Change reading pane layout | `Ctrl+Shift+L` | `Ctrl+Shift+L` | `Ctrl+Shift+L` |

### Compose Tab Shortcuts
| Action ID | Foxmail Action Name | Key |
| :--- | :--- | :--- |
| `compose.save` | Save draft | `Ctrl+S` |
| `compose.send` | Send mail (respects optional confirm toggle) | `Ctrl+Enter` |
| `compose.close` | Close compose tab (prompts if dirty) | `Esc` / `Ctrl+W` |
| `compose.attach` | Insert attachment | `Ctrl+Shift+A` |
| `compose.focus_to` | Focus `To` field | `Alt+T` |
| `compose.focus_cc` | Focus `Cc` field | `Alt+C` |
| `compose.focus_subject` | Focus `Subject` field | `Alt+S` |

*(Note: Shortcuts never fire while focus is inside `<input>`, `<textarea>`, or TipTap `contenteditable` unless explicitly bound with `Ctrl`/`Alt` modifiers such as `Ctrl+S`, `Ctrl+Enter`, `Ctrl+K`.)*

## 4. Mail Rules / Filter Model (Observed in `Chinese.lgb` / `English.lgb`)
- **Conditions**:
  - `from` / `sender_domain` contains/equals
  - `to` / `cc` contains
  - `subject` contains
  - `body` contains
  - `has_attachment` boolean
  - `size_kb >= N` or `size_kb < N`
- **Actions**:
  - Move to folder (`转移至...` / `转移至已删除`)
  - Apply label (`打标签`)
  - Mark as read / unread (`标为已读` / `标为未读`)
  - Star / flag (`星标置顶`)
  - Delete to trash (`Delete to trash`)
