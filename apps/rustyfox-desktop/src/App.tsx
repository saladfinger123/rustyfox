import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import DOMPurify from "dompurify";
import { Group, Panel, Separator } from "react-resizable-panels";
import { Toaster, toast } from "sonner";
import { api, isTauriRuntime } from "./api";
import { AccountsAndArchiveTab } from "./components/AccountsAndArchiveTab";
import { AttachmentsTab } from "./components/AttachmentsTab";
import { CommandPalette } from "./components/CommandPalette";
import { ComposeTab } from "./components/ComposeTab";
import { ConfirmDialog } from "./components/ConfirmDialog";
import { ContactsTab } from "./components/ContactsTab";
import { FiltersAndLabelsTab } from "./components/FiltersAndLabelsTab";
import { MailList } from "./components/MailList";
import { McpTab } from "./components/McpTab";
import { RawSourceModal } from "./components/RawSourceModal";
import { ReadingPane } from "./components/ReadingPane";
import { SettingsTab } from "./components/SettingsTab";
import { Sidebar } from "./components/Sidebar";
import { TitleBar } from "./components/TitleBar";
import { useMailbox } from "./hooks/useMailbox";
import { useSettings } from "./hooks/useSettings";
import { useShortcuts } from "./hooks/useShortcuts";
import type {
  Account,
  ComposeAttachment,
  ComposeData,
  Draft,
  DragMessagesPayload,
  Folder,
  MessageHeader,
  RenderedMessage,
  SettingsSection,
  WorkspaceTab,
} from "./types";
import {
  buildReplySubject,
  escapeHtmlInline,
  extractBareEmail,
  formatPlaintextQuote,
  getPreviewQueryParam,
  parseEmailList,
} from "./utils/mail";
import {
  applySignatureToHtml,
  buildSignatureBlockText,
  hydrateDraftInlineImages,
  prepareHtmlForCidSend,
  resolveDefaultSignature,
} from "./utils/signatures";

function buildInitialTabs(): { tabs: WorkspaceTab[]; activeId: string } {
  const base: WorkspaceTab[] = [{ id: "mail", kind: "mail", title: "邮件", closable: false }];
  const tabParam = getPreviewQueryParam("tab");
  if (tabParam === "compose") {
    base.push({
      id: "cmp_preview",
      kind: "compose",
      title: "回复：2026年Q3增值税专用发票确认",
      closable: true,
      compose: {
        accountId: "demo_acc_1",
        to: "finance@partner.cn",
        cc: "ops@partner.cn",
        bcc: "",
        subject: "回复：2026年Q3增值税专用发票确认",
        htmlBody: "<p>周明你好，</p><p>附件中的发票明细与预算表已核对无误，可安排本月开票。</p>",
        textBody: "周明你好，附件中的发票明细与预算表已核对无误，可安排本月开票。",
        references: [],
        attachments: [],
        dirty: true,
      },
    });
    return { tabs: base, activeId: "cmp_preview" };
  }
  if (tabParam === "filters") {
    base.push({ id: "tab_filters_labels", kind: "filters_labels", title: "过滤器与标签", closable: true });
    return { tabs: base, activeId: "tab_filters_labels" };
  }
  if (tabParam === "mcp") {
    base.push({ id: "tab_mcp", kind: "mcp", title: "MCP 与审计", closable: true });
    return { tabs: base, activeId: "tab_mcp" };
  }
  if (tabParam === "contacts") {
    base.push({ id: "tab_contacts", kind: "contacts", title: "通讯录", closable: true });
    return { tabs: base, activeId: "tab_contacts" };
  }
  if (tabParam === "attachments") {
    base.push({ id: "tab_attachments", kind: "attachments", title: "附件中心", closable: true });
    return { tabs: base, activeId: "tab_attachments" };
  }
  if (tabParam === "accounts" || tabParam === "archive") {
    base.push({
      id: "tab_accounts_archive",
      kind: "accounts_archive",
      title: "账户与归档",
      closable: true,
      section: tabParam === "archive" ? "archive" : "accounts",
    });
    return { tabs: base, activeId: "tab_accounts_archive" };
  }
  if (tabParam === "message") {
    base.push({
      id: "msg_tab_demo_m1",
      kind: "message",
      title: "2026年Q3增值税专用发票确认与预算清单",
      closable: true,
      messageId: "demo_m1",
    });
    return { tabs: base, activeId: "msg_tab_demo_m1" };
  }
  if (tabParam === "settings") {
    const secParam = getPreviewQueryParam("section");
    const validSec: SettingsSection =
      secParam === "general" ||
      secParam === "reading_compose" ||
      secParam === "privacy" ||
      secParam === "shortcuts" ||
      secParam === "storage_about"
        ? secParam
        : "general";
    base.push({
      id: "tab_settings",
      kind: "settings",
      title: "软件设置",
      closable: true,
      section: validSec,
    });
    return { tabs: base, activeId: "tab_settings" };
  }
  return { tabs: base, activeId: "mail" };
}

export function App() {
  const [railCollapsed, setRailCollapsed] = useState(false);

  // Thunderbird-style Workspace Tabs
  const initialTabs = useMemo(() => buildInitialTabs(), []);
  const [tabs, setTabs] = useState<WorkspaceTab[]>(initialTabs.tabs);
  const [activeTabId, setActiveTabId] = useState<string>(initialTabs.activeId);
  const activeTab = useMemo(() => tabs.find((t) => t.id === activeTabId) ?? tabs[0], [tabs, activeTabId]);

  const [overflowMenuOpen, setOverflowMenuOpen] = useState(false);
  const [tabContextMenu, setTabContextMenu] = useState<{ tabId: string; x: number; y: number } | null>(null);
  const [mailContextMenu, setMailContextMenu] = useState<{
    msg: MessageHeader;
    x: number;
    y: number;
    threadIds?: string[];
  } | null>(null);
  const [folderContextMenu, setFolderContextMenu] = useState<{
    account: Account;
    folder: Folder;
    x: number;
    y: number;
  } | null>(null);
  const [draggingPayload, setDraggingPayload] = useState<DragMessagesPayload | null>(null);
  const [folderNameModal, setFolderNameModal] = useState<
    | { mode: "create"; accountId: string; parentFolder: Folder | null; value: string }
    | { mode: "rename"; folder: Folder; value: string }
    | null
  >(null);
  const [savingFolderModal, setSavingFolderModal] = useState(false);
  const [folderDeleteTarget, setFolderDeleteTarget] = useState<Folder | null>(null);
  const [deletingFolder, setDeletingFolder] = useState(false);
  const [emptyTrashTarget, setEmptyTrashTarget] = useState<Folder | null>(null);
  const [emptyingTrash, setEmptyingTrash] = useState(false);
  const [bulkLabelMenuOpen, setBulkLabelMenuOpen] = useState(false);
  const [singleLabelMenuTrigger, setSingleLabelMenuTrigger] = useState(0);
  const [dirtyCloseTabId, setDirtyCloseTabId] = useState<string | null>(null);
  const [savingDirtyTab, setSavingDirtyTab] = useState(false);
  const [windowCloseConfirmOpen, setWindowCloseConfirmOpen] = useState(false);
  const [savingWindowClose, setSavingWindowClose] = useState(false);
  const [permDeleteTarget, setPermDeleteTarget] = useState<{ ids: string[]; subject: string } | null>(null);
  const [deletingPerm, setDeletingPerm] = useState(false);
  const [rawSourceTarget, setRawSourceTarget] = useState<{ id: string; subject: string } | null>(null);
  const [cmdkOpen, setCmdkOpen] = useState(() => getPreviewQueryParam("cmdk") === "1");
  const [isMaximized, setIsMaximized] = useState(false);

  const tabsRef = useRef(tabs);
  tabsRef.current = tabs;
  const allowWindowCloseRef = useRef(false);
  const searchInputRef = useRef<HTMLInputElement | null>(null);
  const scrollToIndexRef = useRef<((index: number) => void) | null>(null);
  const snapTimerRef = useRef<number | null>(null);
  const markReadTimerRef = useRef<number | null>(null);
  const selectedIdRef = useRef<string | null>(null);

  const settings = useSettings();
  const closeToTrayRef = useRef(settings.closeToTray);
  closeToTrayRef.current = settings.closeToTray;

  const mailbox = useMailbox({
    activeMessageTabId: activeTab?.kind === "message" ? activeTab.messageId : null,
    conversationMode: settings.conversationMode,
    mailSort: settings.mailSort,
  });
  selectedIdRef.current = mailbox.selectedId;

  useEffect(() => {
    document.documentElement.setAttribute(
      "data-mica",
      mailbox.status?.mica_applied && isTauriRuntime() ? "true" : "false",
    );
  }, [mailbox.status?.mica_applied]);

  // Keep Windows system tray tooltip synced with total unread count (excluding Trash/Junk/Drafts)
  useEffect(() => {
    const totalUnread = mailbox.allFolders.reduce((sum, f) => {
      if (f.role === "trash" || f.role === "junk" || f.role === "drafts") return sum;
      return sum + (f.unread_count || 0);
    }, 0);
    void api.updateTrayUnreadCount(totalUnread).catch(() => {});
  }, [mailbox.allFolders]);

  // Cancel any pending delayed mark-read timer on folder/view/mode change or unmount
  useEffect(() => {
    return () => {
      if (markReadTimerRef.current) {
        window.clearTimeout(markReadTimerRef.current);
        markReadTimerRef.current = null;
      }
    };
  }, [
    mailbox.activeFolderId,
    mailbox.specialView,
    mailbox.isDraftsView,
    activeTabId,
    settings.markReadOnSelect,
  ]);

  const selectMessageByUser = useCallback(
    (msgId: string, isReadHint?: boolean) => {
      if (markReadTimerRef.current) {
        window.clearTimeout(markReadTimerRef.current);
        markReadTimerRef.current = null;
      }
      mailbox.setSelectedId(msgId);
      selectedIdRef.current = msgId;

      const msg = mailbox.messages.find((m) => m.id === msgId);
      const alreadyRead = isReadHint ?? msg?.is_read ?? true;
      if (alreadyRead || settings.markReadOnSelect === "manual") return;

      if (settings.markReadOnSelect === "immediate") {
        void mailbox.handleToggleRead(msgId, true);
        return;
      }
      markReadTimerRef.current = window.setTimeout(() => {
        markReadTimerRef.current = null;
        if (selectedIdRef.current === msgId) {
          void mailbox.handleToggleRead(msgId, true);
        }
      }, 1000);
    },
    [mailbox, settings.markReadOnSelect],
  );

  // Track Tauri window maximize state + intercept close when unsaved compose tabs exist
  useEffect(() => {
    if (!isTauriRuntime()) return;
    const win = getCurrentWindow();
    void win.isMaximized().then(setIsMaximized).catch(() => {});
    let unlistenResize: (() => void) | undefined;
    let unlistenClose: (() => void) | undefined;
    void win
      .onResized(() => {
        void win.isMaximized().then(setIsMaximized).catch(() => {});
      })
      .then((fn) => {
        unlistenResize = fn;
      })
      .catch(() => {});
    void win
      .onCloseRequested((event) => {
        if (allowWindowCloseRef.current) return;
        if (closeToTrayRef.current) {
          event.preventDefault();
          void win.hide();
          return;
        }
        const hasDirty = tabsRef.current.some((t) => t.kind === "compose" && t.compose.dirty);
        if (hasDirty) {
          event.preventDefault();
          setWindowCloseConfirmOpen(true);
        }
      })
      .then((fn) => {
        unlistenClose = fn;
      })
      .catch(() => {});
    return () => {
      if (unlistenResize) unlistenResize();
      if (unlistenClose) unlistenClose();
    };
  }, []);

  // Dismiss context menus on outside click
  useEffect(() => {
    const closeMenus = () => {
      setTabContextMenu(null);
      setMailContextMenu(null);
      setFolderContextMenu(null);
      setOverflowMenuOpen(false);
      setBulkLabelMenuOpen(false);
    };
    window.addEventListener("click", closeMenus);
    return () => window.removeEventListener("click", closeMenus);
  }, []);

  const activeFolderLabel = useMemo(() => {
    if (mailbox.debouncedQuery.trim()) return `搜索：${mailbox.debouncedQuery.trim()}`;
    if (mailbox.specialView?.startsWith("label:")) return `标签：${mailbox.specialView.slice(6)}`;
    if (mailbox.specialView === "all") return "全部邮件";
    if (mailbox.specialView === "unread") return "未读邮件";
    if (mailbox.specialView === "starred") return "星标邮件";
    return mailbox.activeFolder?.display_name ?? "邮件";
  }, [mailbox.debouncedQuery, mailbox.specialView, mailbox.activeFolder]);

  // Tab openers & close handlers
  const openSingletonTab = useCallback(
    (
      kind: "filters_labels" | "mcp" | "accounts_archive" | "contacts" | "attachments",
      section?: "accounts" | "archive",
    ) => {
      const id =
        kind === "filters_labels"
          ? "tab_filters_labels"
          : kind === "mcp"
            ? "tab_mcp"
            : kind === "contacts"
              ? "tab_contacts"
              : kind === "attachments"
                ? "tab_attachments"
                : "tab_accounts_archive";
      setTabs((prev) => {
        const exists = prev.find((t) => t.id === id);
        if (exists) {
          if (kind === "accounts_archive" && section) {
            return prev.map((t) => (t.id === id && t.kind === "accounts_archive" ? { ...t, section } : t));
          }
          return prev;
        }
        if (kind === "filters_labels") {
          return [...prev, { id: "tab_filters_labels", kind: "filters_labels", title: "过滤器与标签", closable: true }];
        }
        if (kind === "contacts") {
          return [...prev, { id: "tab_contacts", kind: "contacts", title: "通讯录", closable: true }];
        }
        if (kind === "attachments") {
          return [...prev, { id: "tab_attachments", kind: "attachments", title: "附件中心", closable: true }];
        }
        if (kind === "mcp") {
          return [...prev, { id: "tab_mcp", kind: "mcp", title: "MCP 与审计", closable: true }];
        }
        return [
          ...prev,
          { id: "tab_accounts_archive", kind: "accounts_archive", title: "账户与归档", closable: true, section: section ?? "accounts" },
        ];
      });
      setActiveTabId(id);
    },
    [],
  );

  const openSettingsTab = useCallback((section?: SettingsSection) => {
    setTabs((prev) => {
      const exists = prev.find((t) => t.id === "tab_settings");
      if (exists) {
        if (section) {
          return prev.map((t) =>
            t.id === "tab_settings" && t.kind === "settings" ? { ...t, section } : t,
          );
        }
        return prev;
      }
      return [
        ...prev,
        { id: "tab_settings", kind: "settings", title: "软件设置", closable: true, section: section ?? "general" },
      ];
    });
    setActiveTabId("tab_settings");
  }, []);

  const openComposeTab = useCallback(
    (init?: Partial<ComposeData> & { title?: string }) => {
      const imapAccounts = mailbox.accounts.filter((a) => a.kind === "imap");
      const chosenAcct =
        imapAccounts.find((a) => a.id === init?.accountId)?.id ??
        imapAccounts.find((a) => a.id === settings.defaultSendAccountId)?.id ??
        imapAccounts.find((a) => a.id === mailbox.activeAccountId)?.id ??
        imapAccounts[0]?.id ??
        "";
      if (!chosenAcct) {
        toast.error("尚未配置可发信的邮箱账户，请先在「账户管理」中添加账户");
        openSingletonTab("accounts_archive", "accounts");
        return;
      }

      const composeKind = init?.composeKind ?? "new";
      let htmlBody = init?.htmlBody ?? "<p></p>";
      let textBody = init?.textBody ?? "";
      let signatureId: string | null = init?.signatureId ?? null;

      if (!init?.draftId) {
        const defaultNamedSig = resolveDefaultSignature(mailbox.signatures, chosenAcct, composeKind);
        if (defaultNamedSig) {
          signatureId = defaultNamedSig.id;
          htmlBody = applySignatureToHtml(htmlBody, defaultNamedSig);
          const sigText = buildSignatureBlockText(defaultNamedSig);
          if (sigText) {
            textBody = textBody ? `${textBody}${sigText}` : sigText;
          }
        } else {
          const legacySig = mailbox.signaturesByAccount[chosenAcct]?.trim() ?? "";
          if (legacySig) {
            const sigHtml = `<div data-rf-signature="1"><hr id="FMSigSeperator" style="width: 210px; height: 1px; border: 0; background-color: #d6d3cd; margin: 12px 0 8px 0;" /><p>${escapeHtmlInline(legacySig).replace(/\r?\n/g, "<br/>")}</p></div>`;
            const sigText = `\r\n\r\n--------------\r\n${legacySig}`;
            if (!init?.htmlBody && !init?.textBody) {
              htmlBody = `<p></p>${sigHtml}`;
              textBody = sigText;
            } else if (htmlBody.startsWith("<p></p>")) {
              htmlBody = `<p></p>${sigHtml}${htmlBody.slice("<p></p>".length)}`;
              textBody = `${sigText}${textBody}`;
            } else {
              htmlBody = `${htmlBody}${sigHtml}`;
              textBody = `${textBody}${sigText}`;
            }
          }
        }
      }

      const id = init?.draftId ? `cmp_draft_${init.draftId}` : `cmp_${Date.now()}`;
      setTabs((prev) => {
        if (prev.some((t) => t.id === id)) return prev;
        return [
          ...prev,
          {
            id,
            kind: "compose",
            title: init?.title || init?.subject || "新邮件",
            closable: true,
            compose: {
              accountId: chosenAcct,
              to: init?.to ?? "",
              cc: init?.cc ?? "",
              bcc: init?.bcc ?? "",
              subject: init?.subject ?? "",
              htmlBody,
              textBody,
              inReplyTo: init?.inReplyTo ?? null,
              references: init?.references ?? [],
              attachments: init?.attachments ?? [],
              draftId: init?.draftId ?? null,
              signatureId,
              composeKind,
              dirty: Boolean(init?.dirty),
            },
          },
        ];
      });
      setActiveTabId(id);
    },
    [
      mailbox.accounts,
      mailbox.activeAccountId,
      mailbox.signatures,
      mailbox.signaturesByAccount,
      openSingletonTab,
      settings.defaultSendAccountId,
    ],
  );

  const openDraftInCompose = useCallback(
    (d: Draft) => {
      void api
        .listDraftAttachments(d.id)
        .catch(() => [])
        .then((persisted) => {
          const atts: ComposeAttachment[] = persisted.map((p) => ({
            id: p.id,
            draft_attachment_id: p.id,
            filename: p.filename,
            content_type: p.content_type,
            size_bytes: p.size_bytes,
            content_id: p.content_id ?? undefined,
            is_inline: p.is_inline,
            data_uri: p.data_uri ?? undefined,
          }));
          const rawHtml = d.html_body || `<p>${escapeHtmlInline(d.text_body).replace(/\r?\n/g, "<br/>")}</p>`;
          const hydratedHtml = hydrateDraftInlineImages(rawHtml, atts);
          openComposeTab({
            draftId: d.id,
            accountId: d.account_id,
            to: d.to_addrs,
            cc: d.cc_addrs,
            bcc: d.bcc_addrs,
            subject: d.subject,
            htmlBody: hydratedHtml,
            textBody: d.text_body,
            inReplyTo: d.in_reply_to,
            attachments: atts,
            title: d.subject || "未命名草稿",
          });
        });
    },
    [openComposeTab],
  );

  const openMessageTab = useCallback((messageId: string, subject: string) => {
    const id = `msg_tab_${messageId}`;
    setTabs((prev) => {
      if (prev.some((t) => t.id === id)) return prev;
      return [...prev, { id, kind: "message", title: subject || "(无主题)", closable: true, messageId }];
    });
    setActiveTabId(id);
  }, []);

  const forceCloseTab = useCallback((tabId: string) => {
    setTabs((prev) => {
      const idx = prev.findIndex((t) => t.id === tabId);
      if (idx <= 0) return prev;
      const next = prev.filter((t) => t.id !== tabId);
      setActiveTabId((cur) => (cur === tabId ? (next[Math.min(idx, next.length - 1)]?.id ?? "mail") : cur));
      return next;
    });
  }, []);

  const requestCloseTab = useCallback(
    (tabId: string) => {
      const target = tabs.find((t) => t.id === tabId);
      if (!target || !target.closable) return;
      if (target.kind === "compose" && target.compose.dirty) {
        setDirtyCloseTabId(tabId);
        return;
      }
      forceCloseTab(tabId);
    },
    [tabs, forceCloseTab],
  );

  const closeOtherTabs = (keepId: string) => {
    setTabs((prev) =>
      prev.filter((t) => !t.closable || t.id === keepId || (t.kind === "compose" && t.compose.dirty)),
    );
    setActiveTabId(keepId);
  };

  const closeTabsToRight = (pivotId: string) => {
    const idx = tabs.findIndex((t) => t.id === pivotId);
    if (idx < 0) return;
    setTabs((prev) =>
      prev.filter((t, i) => i <= idx || !t.closable || (t.kind === "compose" && t.compose.dirty)),
    );
    const activeIdx = tabs.findIndex((t) => t.id === activeTabId);
    if (activeIdx > idx) setActiveTabId(pivotId);
  };

  const handleReplyAction = useCallback(
    (mode: "reply" | "reply_all" | "forward", msg: RenderedMessage) => {
      const subject = buildReplySubject(msg.header.subject, mode);
      const replyTarget = msg.reply_to?.trim() || msg.header.from_addr;
      const chosenImap =
        mailbox.accounts.find((a) => a.id === msg.header.account_id && a.kind === "imap") ??
        mailbox.accounts.find((a) => a.kind === "imap");
      const selfAddr = chosenImap?.email.trim().toLowerCase() ?? "";
      const replyTargetBare = extractBareEmail(replyTarget);

      let to = "";
      let cc = "";
      if (mode === "reply") {
        to = replyTarget;
      } else if (mode === "reply_all") {
        to = replyTarget;
        const seen = new Set<string>();
        const mergedCc: string[] = [];
        for (const entry of [
          ...parseEmailList(msg.header.to_addrs),
          ...parseEmailList(msg.header.cc_addrs),
        ]) {
          const bare = extractBareEmail(entry);
          if (!bare || bare === selfAddr || bare === replyTargetBare || seen.has(bare)) continue;
          seen.add(bare);
          mergedCc.push(entry);
        }
        cc = mergedCc.join(", ");
      }

      const references =
        mode === "forward"
          ? []
          : Array.from(
              new Set([
                ...(msg.header.references ?? []),
                ...(msg.header.rfc_message_id ? [msg.header.rfc_message_id] : []),
              ]),
            );

      const attachments =
        mode === "forward"
          ? msg.attachments.map((att) => ({
              id: `fwd_${msg.header.id}_${att.part_index}`,
              filename: att.filename,
              content_type: att.content_type,
              size_bytes: att.size_bytes,
              source_message_id: msg.header.id,
              source_part_index: att.part_index,
            }))
          : [];

      const fromDisplay = msg.header.from_name
        ? `${msg.header.from_name} <${msg.header.from_addr}>`
        : msg.header.from_addr;
      const dateDisplay = new Date(msg.header.date_ts * 1000).toLocaleString();
      const plainHeader = `在 ${dateDisplay}，${fromDisplay} 写道：`;

      void api
        .buildReplyQuote({
          chinese_locale: true,
          from: fromDisplay,
          date_display: dateDisplay,
          to: msg.header.to_addrs,
          subject: msg.header.subject,
          original_html: msg.sanitized_html,
          original_text: msg.text_body,
        })
        .then((quoteFragment) => {
          const cleanQuote = DOMPurify.sanitize(quoteFragment, {
            USE_PROFILES: { html: true },
            FORBID_TAGS: ["script", "iframe", "object", "embed", "form"],
            FORBID_ATTR: ["onerror", "onload", "onclick", "onmouseover"],
          });
          openComposeTab({
            accountId: chosenImap?.id ?? msg.header.account_id,
            to,
            cc,
            bcc: "",
            subject,
            htmlBody: `<p></p>${cleanQuote}`,
            textBody: formatPlaintextQuote(plainHeader, msg.text_body),
            inReplyTo: mode === "forward" ? null : msg.header.rfc_message_id,
            references,
            attachments,
            composeKind: mode === "forward" ? "forward" : "reply",
          });
        })
        .catch((err) => {
          toast.error(`生成引用内容失败：${String(err)}`);
        });
    },
    [mailbox.accounts, openComposeTab],
  );

  const handlePopOutQuickReply = useCallback(
    (msg: RenderedMessage, quickText: string) => {
      const subject = buildReplySubject(msg.header.subject, "reply");
      const replyTarget = msg.reply_to?.trim() || msg.header.from_addr;
      const chosenImap =
        mailbox.accounts.find((a) => a.id === msg.header.account_id && a.kind === "imap") ??
        mailbox.accounts.find((a) => a.kind === "imap");
      const references = Array.from(
        new Set([
          ...(msg.header.references ?? []),
          ...(msg.header.rfc_message_id ? [msg.header.rfc_message_id] : []),
        ]),
      );
      const fromDisplay = msg.header.from_name
        ? `${msg.header.from_name} <${msg.header.from_addr}>`
        : msg.header.from_addr;
      const dateDisplay = new Date(msg.header.date_ts * 1000).toLocaleString();
      const plainHeader = `在 ${dateDisplay}，${fromDisplay} 写道：`;
      const leadHtml = quickText.trim()
        ? `<p>${escapeHtmlInline(quickText).replace(/\r?\n/g, "<br/>")}</p>`
        : "<p></p>";
      const leadText = quickText.trim()
        ? `${quickText}${formatPlaintextQuote(plainHeader, msg.text_body)}`
        : formatPlaintextQuote(plainHeader, msg.text_body);

      void api
        .buildReplyQuote({
          chinese_locale: true,
          from: fromDisplay,
          date_display: dateDisplay,
          to: msg.header.to_addrs,
          subject: msg.header.subject,
          original_html: msg.sanitized_html,
          original_text: msg.text_body,
        })
        .then((quoteFragment) => {
          const cleanQuote = DOMPurify.sanitize(quoteFragment, {
            USE_PROFILES: { html: true },
            FORBID_TAGS: ["script", "iframe", "object", "embed", "form"],
            FORBID_ATTR: ["onerror", "onload", "onclick", "onmouseover"],
          });
          openComposeTab({
            accountId: chosenImap?.id ?? msg.header.account_id,
            to: replyTarget,
            cc: "",
            bcc: "",
            subject,
            htmlBody: `${leadHtml}${cleanQuote}`,
            textBody: leadText,
            inReplyTo: msg.header.rfc_message_id,
            references,
            composeKind: "reply",
            dirty: quickText.trim().length > 0,
          });
        })
        .catch(() => {
          openComposeTab({
            accountId: chosenImap?.id ?? msg.header.account_id,
            to: replyTarget,
            subject,
            htmlBody: leadHtml,
            textBody: leadText,
            inReplyTo: msg.header.rfc_message_id,
            references,
            composeKind: "reply",
            dirty: quickText.trim().length > 0,
          });
        });
    },
    [mailbox.accounts, openComposeTab],
  );

  const jumpToLabelFilter = useCallback(
    (labelName: string) => {
      setActiveTabId("mail");
      mailbox.setSearchInput("");
      mailbox.setSpecialView(`label:${labelName}`);
      mailbox.setActiveFolderId(null);
    },
    [mailbox],
  );

  const hasModalOpen =
    cmdkOpen ||
    Boolean(tabContextMenu) ||
    Boolean(mailContextMenu) ||
    Boolean(folderContextMenu) ||
    Boolean(folderNameModal) ||
    Boolean(folderDeleteTarget) ||
    Boolean(emptyTrashTarget) ||
    Boolean(dirtyCloseTabId) ||
    windowCloseConfirmOpen ||
    Boolean(permDeleteTarget) ||
    Boolean(rawSourceTarget);

  const jumpToMessageTarget = useCallback(
    (target: { account_id: string; folder_id: string; message_id: string }) => {
      mailbox.setSpecialView(null);
      mailbox.setSearchInput("");
      mailbox.setActiveAccountId(target.account_id);
      mailbox.setActiveFolderId(target.folder_id);
      mailbox.setSelectedId(target.message_id);
      setActiveTabId("mail");
    },
    [mailbox],
  );

  // Listen for Windows system tray menu actions, tray wake-to-message, and new-mail-arrived events
  const openComposeTabRef = useRef(openComposeTab);
  openComposeTabRef.current = openComposeTab;
  const syncAllAccountsRef = useRef<() => void>(() => {});
  syncAllAccountsRef.current = () => {
    const imaps = mailbox.accounts.filter((a) => a.kind === "imap");
    if (imaps.length === 0) {
      void mailbox.handleSyncActive();
      return;
    }
    void Promise.allSettled(imaps.map((a) => api.syncAccount(a.id))).then(() => {
      void mailbox.refreshShellAndAccounts();
      void mailbox.refreshMessages();
    });
  };
  const jumpToMessageTargetRef = useRef(jumpToMessageTarget);
  jumpToMessageTargetRef.current = jumpToMessageTarget;
  const openMailtoPayloadRef = useRef<(payload: {
    to: string;
    cc: string;
    bcc: string;
    subject: string;
    body: string;
  }) => void>(() => {});
  openMailtoPayloadRef.current = (payload) => {
    const htmlBody = payload.body.trim()
      ? `<p>${escapeHtmlInline(payload.body).replace(/\r?\n/g, "<br/>")}</p>`
      : "<p></p>";
    openComposeTabRef.current({
      to: payload.to,
      cc: payload.cc,
      bcc: payload.bcc,
      subject: payload.subject,
      htmlBody,
      textBody: payload.body,
    });
  };
  const coldMailtoDrainedRef = useRef(false);

  useEffect(() => {
    if (!isTauriRuntime()) return;
    let cancelled = false;
    const unlisteners: (() => void)[] = [];
    void Promise.all([
      listen<string>("tray-action", (evt) => {
        const action = evt.payload;
        if (action === "compose") {
          openComposeTabRef.current();
        } else if (action === "sync_all") {
          syncAllAccountsRef.current();
          toast.info("正在后台同步全部 IMAP 账户...");
        } else if (action === "quit") {
          const hasDirty = tabsRef.current.some((t) => t.kind === "compose" && t.compose.dirty);
          if (hasDirty) {
            const win = getCurrentWindow();
            void win.unminimize().then(() => win.show()).then(() => win.setFocus()).catch(() => {});
            setWindowCloseConfirmOpen(true);
          } else {
            allowWindowCloseRef.current = true;
            void api.quitApp();
          }
        }
      }),
      listen<{ account_id: string; folder_id: string; message_id: string }>("open-message", (evt) => {
        if (evt.payload?.message_id) {
          jumpToMessageTargetRef.current(evt.payload);
        }
      }),
      listen<{ to: string; cc: string; bcc: string; subject: string; body: string }>(
        "open-mailto",
        (evt) => {
          if (evt.payload) {
            openMailtoPayloadRef.current(evt.payload);
          }
        },
      ),
      listen<{
        count: number;
        account_id: string;
        folder_id: string;
        message_id: string;
        title: string;
        body: string;
      }>("new-mail-arrived", (evt) => {
        const p = evt.payload;
        if (!p?.message_id) return;
        toast(p.title, {
          description: p.body,
          action: {
            label: "查看",
            onClick: () => jumpToMessageTargetRef.current(p),
          },
        });
      }),
    ]).then((fns) => {
      if (cancelled) {
        fns.forEach((fn) => fn());
      } else {
        unlisteners.push(...fns);
      }
    });
    return () => {
      cancelled = true;
      unlisteners.forEach((fn) => fn());
    };
  }, []);

  // Drain any cold-start `mailto:` deep-link once shell & accounts have initialized
  useEffect(() => {
    if (!isTauriRuntime() || !mailbox.status || coldMailtoDrainedRef.current) return;
    coldMailtoDrainedRef.current = true;
    void api
      .takePendingMailto()
      .then((payload) => {
        if (payload) {
          openMailtoPayloadRef.current(payload);
        }
      })
      .catch(() => {});
  }, [mailbox.status]);

  useShortcuts({
    activeTab,
    activeTabId,
    tabs,
    shortcutScheme: settings.shortcutScheme,
    messages: mailbox.messages,
    selectedId: mailbox.selectedId,
    checkedIds: mailbox.checkedIds,
    labels: mailbox.labels,
    detail: mailbox.detail,
    tabDetails: mailbox.tabDetails,
    hasModalOpen,
    onSelectTab: setActiveTabId,
    onRequestCloseTab: requestCloseTab,
    onOpenCompose: () => openComposeTab(),
    onOpenMessageTab: openMessageTab,
    onOpenSingletonTab: openSingletonTab,
    onOpenSettings: openSettingsTab,
    onToggleCmdk: () => setCmdkOpen((v) => !v),
    onDismissOverlays: () => {
      setCmdkOpen(false);
      setTabContextMenu(null);
      setMailContextMenu(null);
      setFolderContextMenu(null);
      setFolderNameModal(null);
      setFolderDeleteTarget(null);
      setEmptyTrashTarget(null);
      setBulkLabelMenuOpen(false);
      setDirtyCloseTabId(null);
      setPermDeleteTarget(null);
      setRawSourceTarget(null);
    },
    onToggleLayout: settings.toggleLayout,
    onZoomFont: settings.zoomFont,
    onSyncActive: mailbox.handleSyncActive,
    onFocusSearch: () => {
      setActiveTabId("mail");
      window.setTimeout(() => searchInputRef.current?.focus(), 0);
    },
    onSelectMessage: (id) => selectMessageByUser(id),
    onScrollToIndex: (idx) => scrollToIndexRef.current?.(idx),
    onReplyAction: handleReplyAction,
    onMoveRole: mailbox.handleMoveRole,
    onRequestPermanentDelete: (msg) =>
      setPermDeleteTarget({ ids: [msg.header.id], subject: msg.header.subject }),
    onToggleStar: mailbox.handleToggleStar,
    onToggleRead: mailbox.handleToggleRead,
    onToggleBulkLabelMenu: () => setBulkLabelMenuOpen((v) => !v),
    onOpenSingleLabelMenu: () => setSingleLabelMenuTrigger((n) => n + 1),
    onOpenRawSource: (msg) => setRawSourceTarget({ id: msg.header.id, subject: msg.header.subject }),
  });

  // Window control handlers
  const handleMinimize = () => {
    if (isTauriRuntime()) void getCurrentWindow().minimize();
  };
  const handleToggleMax = () => {
    if (snapTimerRef.current) window.clearTimeout(snapTimerRef.current);
    if (isTauriRuntime()) void getCurrentWindow().toggleMaximize();
  };
  const handleClose = () => {
    if (isTauriRuntime()) void getCurrentWindow().close();
  };
  const handleMaximizeMouseEnter = () => {
    if (!isTauriRuntime()) return;
    if (snapTimerRef.current) window.clearTimeout(snapTimerRef.current);
    snapTimerRef.current = window.setTimeout(() => {
      void getCurrentWindow()
        .setFocus()
        .then(() => api.showSnapOverlay())
        .catch(() => {});
    }, 620);
  };
  const handleMaximizeMouseLeave = () => {
    if (snapTimerRef.current) window.clearTimeout(snapTimerRef.current);
  };

  const dirtyTab = tabs.find((t) => t.id === dirtyCloseTabId && t.kind === "compose");
  const currentCommandDetail =
    activeTab?.kind === "message" ? (mailbox.tabDetails[activeTab.messageId] ?? null) : mailbox.detail;

  return (
    <div className="rf-app">
      <Toaster position="bottom-right" theme={settings.resolvedTheme} richColors={false} />

      <TitleBar
        tabs={tabs}
        activeTabId={activeTabId}
        overflowMenuOpen={overflowMenuOpen}
        searchInput={mailbox.searchInput}
        searchInputRef={searchInputRef}
        status={mailbox.status}
        syncing={mailbox.syncing}
        density={settings.density}
        layout={settings.layout}
        accent={settings.accent}
        themePref={settings.themePref}
        isMaximized={isMaximized}
        strokeW={settings.strokeW}
        onOpenCompose={() => openComposeTab()}
        onSelectTab={setActiveTabId}
        onRequestCloseTab={requestCloseTab}
        onOpenTabContextMenu={(tabId, x, y) => setTabContextMenu({ tabId, x, y })}
        onToggleOverflowMenu={() => setOverflowMenuOpen((v) => !v)}
        onCloseOverflowMenu={() => setOverflowMenuOpen(false)}
        onSearchInputChange={mailbox.setSearchInput}
        onOpenCmdk={() => setCmdkOpen(true)}
        onOpenMcpTab={() => openSingletonTab("mcp")}
        onSyncActive={() => void mailbox.handleSyncActive()}
        onToggleDensity={settings.toggleDensity}
        onToggleLayout={settings.toggleLayout}
        onToggleAccent={settings.toggleAccent}
        onCycleTheme={settings.cycleTheme}
        onMinimize={handleMinimize}
        onToggleMax={handleToggleMax}
        onMaximizeMouseEnter={handleMaximizeMouseEnter}
        onMaximizeMouseLeave={handleMaximizeMouseLeave}
        onCloseWindow={handleClose}
      />

      {/* Main Body — Keep each Compose tab mounted with its own key to preserve isolated editor & undo stack */}
      <div className="rf-body">
        {tabs
          .filter((t): t is Extract<WorkspaceTab, { kind: "compose" }> => t.kind === "compose")
          .map((ctab) => (
            <div
              key={ctab.id}
              style={{
                display: activeTab.id === ctab.id ? "flex" : "none",
                flex: 1,
                minHeight: 0,
                minWidth: 0,
              }}
            >
              <ComposeTab
                tabId={ctab.id}
                data={ctab.compose}
                accounts={mailbox.accounts}
                signatures={mailbox.signatures}
                confirmShortcutSend={settings.confirmShortcutSend}
                autoSaveSecs={settings.composeAutoSaveSecs}
                undoSendSecs={settings.undoSendSecs}
                onChange={(updater, nextTitle) => {
                  setTabs((prev) =>
                    prev.map((t) =>
                      t.id === ctab.id && t.kind === "compose"
                        ? { ...t, title: nextTitle ?? t.title, compose: updater(t.compose) }
                        : t,
                    ),
                  );
                }}
                onSent={(tid) => {
                  forceCloseTab(tid);
                  void mailbox.refreshMessages();
                }}
              />
            </div>
          ))}

        {activeTab.kind === "compose" ? null : activeTab.kind === "message" ? (
          <ReadingPane
            detail={mailbox.tabDetails[activeTab.messageId] ?? null}
            allLabels={mailbox.labels}
            trustedSenders={mailbox.trustedSenders}
            resolvedTheme={settings.resolvedTheme}
            fontSize={settings.fontSize}
            collapseQuotesDefault={settings.collapseQuotesDefault}
            confirmShortcutSend={settings.confirmShortcutSend}
            conversationMode={settings.conversationMode}
            highlightQuery={mailbox.debouncedQuery}
            isStandaloneTab
            labelMenuTrigger={singleLabelMenuTrigger}
            onZoom={settings.zoomFont}
            onSelectMessage={(id) => {
              setTabs((prev) =>
                prev.map((t) => (t.id === activeTab.id && t.kind === "message" ? { ...t, messageId: id } : t)),
              );
            }}
            onViewSource={(msg) => setRawSourceTarget({ id: msg.header.id, subject: msg.header.subject })}
            onReply={handleReplyAction}
            onMailto={(to, subject) => openComposeTab({ to, subject: subject ?? "" })}
            onQuickSend={mailbox.handleQuickSend}
            onPopOutQuickReply={handlePopOutQuickReply}
            onTrustSender={mailbox.handleTrustSender}
            onToggleStar={(id, starred) => void mailbox.handleToggleStar(id, starred)}
            onToggleRead={(id, read) => void mailbox.handleToggleRead(id, read)}
            onToggleLabel={(mid, lbl, attach) => mailbox.handleToggleLabel([mid], lbl, attach)}
            onClickLabelFilter={jumpToLabelFilter}
            onMoveRole={(id, role) => {
              void mailbox.handleMoveRole([id], role);
              forceCloseTab(activeTab.id);
            }}
          />
        ) : activeTab.kind === "filters_labels" ? (
          <FiltersAndLabelsTab
            accounts={mailbox.accounts}
            folders={mailbox.allFolders}
            labels={mailbox.labels}
            onDataChanged={() => {
              void mailbox.refreshShellAndAccounts();
              void mailbox.refreshMessages();
            }}
            onJumpToLabel={jumpToLabelFilter}
          />
        ) : activeTab.kind === "accounts_archive" ? (
          <AccountsAndArchiveTab
            section={activeTab.section}
            accounts={mailbox.accounts}
            folders={mailbox.allFolders}
            signatures={mailbox.signaturesByAccount}
            onChangeSection={(sec) =>
              setTabs((prev) =>
                prev.map((t) => (t.id === activeTab.id && t.kind === "accounts_archive" ? { ...t, section: sec } : t)),
              )
            }
            onDataChanged={() => {
              void mailbox.refreshShellAndAccounts();
              void mailbox.refreshMessages();
            }}
            onSignatureSaved={() => void mailbox.refreshShellAndAccounts()}
          />
        ) : activeTab.kind === "contacts" ? (
          <ContactsTab onComposeTo={(to) => openComposeTab({ to })} />
        ) : activeTab.kind === "attachments" ? (
          <AttachmentsTab
            accounts={mailbox.accounts}
            onLocateMessage={(item) => {
              mailbox.setSpecialView(null);
              mailbox.setSearchInput("");
              mailbox.setActiveAccountId(item.account_id);
              mailbox.setActiveFolderId(item.folder_id);
              mailbox.setSelectedId(item.message_id);
              setActiveTabId("mail");
            }}
          />
        ) : activeTab.kind === "mcp" ? (
          <McpTab onPolicySaved={() => void mailbox.refreshShellAndAccounts()} />
        ) : activeTab.kind === "settings" ? (
          <SettingsTab
            section={activeTab.section}
            status={mailbox.status}
            accounts={mailbox.accounts}
            signatures={mailbox.signatures}
            labels={mailbox.labels}
            trustedSenders={mailbox.trustedSenders}
            strokeW={settings.strokeW}
            themePref={settings.themePref}
            accent={settings.accent}
            density={settings.density}
            layout={settings.layout}
            shortcutScheme={settings.shortcutScheme}
            fontSize={settings.fontSize}
            collapseQuotesDefault={settings.collapseQuotesDefault}
            markReadOnSelect={settings.markReadOnSelect}
            confirmShortcutSend={settings.confirmShortcutSend}
            composeAutoSaveSecs={settings.composeAutoSaveSecs}
            undoSendSecs={settings.undoSendSecs}
            closeToTray={settings.closeToTray}
            desktopNotifications={settings.desktopNotifications}
            defaultSendAccountId={settings.defaultSendAccountId}
            onChangeSection={(sec) =>
              setTabs((prev) =>
                prev.map((t) => (t.id === activeTab.id && t.kind === "settings" ? { ...t, section: sec } : t)),
              )
            }
            onSetThemePref={settings.setThemePref}
            onSetAccent={settings.setAccent}
            onSetDensity={settings.setDensity}
            onSetLayout={settings.setLayout}
            onSetShortcutScheme={settings.setShortcutScheme}
            onSetFontSize={settings.setFontSize}
            onSetCollapseQuotesDefault={settings.setCollapseQuotesDefault}
            onSetMarkReadOnSelect={settings.setMarkReadOnSelect}
            onSetConfirmShortcutSend={settings.setConfirmShortcutSend}
            onSetComposeAutoSaveSecs={settings.setComposeAutoSaveSecs}
            onSetUndoSendSecs={settings.setUndoSendSecs}
            onSetCloseToTray={settings.setCloseToTray}
            onSetDesktopNotifications={settings.setDesktopNotifications}
            onSetDefaultSendAccountId={settings.setDefaultSendAccountId}
            onResetPreferences={settings.resetPreferences}
            onRefreshSignatures={mailbox.refreshSignatures}
            onTrustSender={mailbox.handleTrustSender}
            onUntrustSender={mailbox.handleUntrustSender}
            onRebuildIndex={mailbox.handleRebuildIndex}
            onJumpToWorkspaceTab={openSingletonTab}
          />
        ) : (
          /* Pinned Main "邮件" Tab */
          <>
            <Sidebar
              railCollapsed={railCollapsed}
              specialView={mailbox.specialView}
              activeFolderId={mailbox.activeFolderId}
              settingsActive={false}
              accounts={mailbox.accounts}
              foldersByAccount={mailbox.foldersByAccount}
              labels={mailbox.labels}
              shortcutScheme={settings.shortcutScheme}
              strokeW={settings.strokeW}
              draggingPayload={draggingPayload}
              onToggleCollapse={() => setRailCollapsed((v) => !v)}
              onSelectSpecialView={(view) => {
                mailbox.setSpecialView(view);
                mailbox.setActiveFolderId(null);
              }}
              onSelectFolder={(accountId, folderId) => {
                mailbox.setSpecialView(null);
                mailbox.setActiveAccountId(accountId);
                mailbox.setActiveFolderId(folderId);
              }}
              onJumpToLabel={jumpToLabelFilter}
              onOpenSingletonTab={openSingletonTab}
              onOpenSettings={openSettingsTab}
              onOpenFolderContextMenu={(account, folder, x, y) =>
                setFolderContextMenu({ account, folder, x, y })
              }
              onRequestCreateFolder={(accountId, parentFolder) =>
                setFolderNameModal({
                  mode: "create",
                  accountId,
                  parentFolder: parentFolder ?? null,
                  value: "",
                })
              }
              onDropMessagesToFolder={(ids, targetFolderId) => {
                setDraggingPayload(null);
                void mailbox.handleMoveToFolder(ids, targetFolderId);
              }}
            />

            <Group
              key={settings.layout}
              orientation={settings.layout === "right" ? "horizontal" : "vertical"}
              className="rf-split-root"
            >
              <Panel defaultSize={settings.layout === "right" ? "35%" : "42%"} minSize="22%" maxSize="65%">
                <MailList
                  activeFolderLabel={activeFolderLabel}
                  isDraftsView={mailbox.isDraftsView}
                  density={settings.density}
                  conversationMode={settings.conversationMode}
                  mailSort={settings.mailSort}
                  searchInput={mailbox.searchInput}
                  messages={mailbox.messages}
                  threads={mailbox.threads}
                  totalMessages={mailbox.totalMessages}
                  hasMoreMessages={mailbox.hasMoreMessages}
                  loadingMessages={mailbox.loadingMessages}
                  messagesError={mailbox.messagesError}
                  loadingMore={mailbox.loadingMore}
                  drafts={mailbox.drafts}
                  labels={mailbox.labels}
                  labelsByMsg={mailbox.labelsByMsg}
                  selectedId={mailbox.selectedId}
                  checkedIds={mailbox.checkedIds}
                  bulkLabelMenuOpen={bulkLabelMenuOpen}
                  scrollToIndexRef={scrollToIndexRef}
                  onToggleConversationMode={settings.toggleConversationMode}
                  onSetMailSort={settings.setMailSort}
                  onToggleOperatorChip={mailbox.toggleOperatorChip}
                  onToggleBulkLabelMenu={() => setBulkLabelMenuOpen((v) => !v)}
                  onCloseBulkLabelMenu={() => setBulkLabelMenuOpen(false)}
                  onToggleLabel={mailbox.handleToggleLabel}
                  onMoveRole={mailbox.handleMoveRole}
                  onBulkSetFlags={mailbox.handleBulkSetFlags}
                  onClearChecked={() => mailbox.setCheckedIds(new Set())}
                  onSetCheckedIds={mailbox.setCheckedIds}
                  onToggleCheck={mailbox.toggleCheck}
                  onSelectMessage={(m) => selectMessageByUser(m.id, m.is_read)}
                  onOpenMessageTab={openMessageTab}
                  onOpenMailContextMenu={(msg, x, y, threadIds) => {
                    mailbox.setSelectedId(msg.id);
                    setMailContextMenu({ msg, x, y, threadIds });
                  }}
                  onToggleStar={mailbox.handleToggleStar}
                  onOpenCompose={openComposeTab}
                  onOpenDraft={openDraftInCompose}
                  onOpenSingletonTab={openSingletonTab}
                  onDeleteDraft={mailbox.handleDeleteDraft}
                  onDragStartMessages={setDraggingPayload}
                  onDragEndMessages={() => setDraggingPayload(null)}
                  onLoadMore={mailbox.loadMoreMessages}
                  onRetryMessages={mailbox.refreshMessages}
                />
              </Panel>

              <Separator className={settings.layout === "right" ? "rf-resize-handle-v" : "rf-resize-handle-h"} />

              <Panel minSize="30%">
                <ReadingPane
                  detail={mailbox.detail}
                  loading={mailbox.loadingDetail}
                  error={mailbox.detailError}
                  allLabels={mailbox.labels}
                  trustedSenders={mailbox.trustedSenders}
                  resolvedTheme={settings.resolvedTheme}
                  fontSize={settings.fontSize}
                  collapseQuotesDefault={settings.collapseQuotesDefault}
                  confirmShortcutSend={settings.confirmShortcutSend}
                  conversationMode={settings.conversationMode}
                  highlightQuery={mailbox.debouncedQuery}
                  labelMenuTrigger={singleLabelMenuTrigger}
                  onZoom={settings.zoomFont}
                  onSelectMessage={(id) => selectMessageByUser(id)}
                  onOpenInTab={openMessageTab}
                  onViewSource={(msg) => setRawSourceTarget({ id: msg.header.id, subject: msg.header.subject })}
                  onReply={handleReplyAction}
                  onMailto={(to, subject) => openComposeTab({ to, subject: subject ?? "" })}
                  onQuickSend={mailbox.handleQuickSend}
                  onPopOutQuickReply={handlePopOutQuickReply}
                  onTrustSender={mailbox.handleTrustSender}
                  onToggleStar={(id, starred) => void mailbox.handleToggleStar(id, starred)}
                  onToggleRead={(id, read) => void mailbox.handleToggleRead(id, read)}
                  onToggleLabel={(mid, lbl, attach) => mailbox.handleToggleLabel([mid], lbl, attach)}
                  onClickLabelFilter={jumpToLabelFilter}
                  onMoveRole={(id, role) => void mailbox.handleMoveRole([id], role)}
                />
              </Panel>
            </Group>
          </>
        )}
      </div>

      {/* Tab Right-Click Context Menu */}
      {tabContextMenu && (
        <div
          className="rf-popover-menu"
          role="menu"
          style={{ left: tabContextMenu.x, top: tabContextMenu.y }}
          onClick={(e) => e.stopPropagation()}
        >
          <button
            type="button"
            role="menuitem"
            className="rf-popover-item"
            disabled={tabContextMenu.tabId === "mail"}
            onClick={() => {
              requestCloseTab(tabContextMenu.tabId);
              setTabContextMenu(null);
            }}
          >
            <span>关闭当前标签</span>
            <span className="mono" style={{ fontSize: 10, color: "var(--ink-tertiary)" }}>Ctrl+W</span>
          </button>
          <button
            type="button"
            role="menuitem"
            className="rf-popover-item"
            onClick={() => {
              closeOtherTabs(tabContextMenu.tabId);
              setTabContextMenu(null);
            }}
          >
            <span>关闭其他标签</span>
          </button>
          <button
            type="button"
            role="menuitem"
            className="rf-popover-item"
            onClick={() => {
              closeTabsToRight(tabContextMenu.tabId);
              setTabContextMenu(null);
            }}
          >
            <span>关闭右侧标签</span>
          </button>
        </div>
      )}

      {/* Mail List Row Right-Click Context Menu */}
      {mailContextMenu && (
        <div
          className="rf-popover-menu"
          role="menu"
          style={{ left: mailContextMenu.x, top: mailContextMenu.y }}
          onClick={(e) => e.stopPropagation()}
        >
          <button
            type="button"
            role="menuitem"
            className="rf-popover-item"
            onClick={() => {
              openMessageTab(mailContextMenu.msg.id, mailContextMenu.msg.subject);
              setMailContextMenu(null);
            }}
          >
            <span>在新标签页中打开</span>
          </button>
          <button
            type="button"
            role="menuitem"
            className="rf-popover-item"
            onClick={() => {
              setRawSourceTarget({ id: mailContextMenu.msg.id, subject: mailContextMenu.msg.subject });
              setMailContextMenu(null);
            }}
          >
            <span>查看原始源码</span>
            <span className="mono" style={{ fontSize: 10, color: "var(--ink-tertiary)" }}>Ctrl+Alt+U</span>
          </button>
          <button
            type="button"
            role="menuitem"
            className="rf-popover-item"
            onClick={() => {
              void mailbox.handleToggleRead(mailContextMenu.msg.id, !mailContextMenu.msg.is_read);
              setMailContextMenu(null);
            }}
          >
            <span>{mailContextMenu.msg.is_read ? "标为未读" : "标为已读"}</span>
          </button>
          <button
            type="button"
            role="menuitem"
            className="rf-popover-item"
            onClick={() => {
              void mailbox.handleToggleStar(mailContextMenu.msg.id, !mailContextMenu.msg.is_starred);
              setMailContextMenu(null);
            }}
          >
            <span>{mailContextMenu.msg.is_starred ? "取消星标" : "加星标"}</span>
          </button>
          <div className="rf-popover-sep" />
          {mailbox.labels.slice(0, 5).map((lbl) => {
            const has = (mailbox.labelsByMsg[mailContextMenu.msg.id] ?? []).some((x) => x.id === lbl.id);
            return (
              <button
                key={lbl.id}
                type="button"
                role="menuitem"
                className="rf-popover-item"
                onClick={() => {
                  void mailbox.handleToggleLabel([mailContextMenu.msg.id], lbl.name, !has);
                  setMailContextMenu(null);
                }}
              >
                <span style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
                  <span className="rf-label-dot" style={{ background: lbl.color }} />
                  <span>{has ? `移除「${lbl.name}」` : `贴标「${lbl.name}」`}</span>
                </span>
              </button>
            );
          })}
          <div className="rf-popover-sep" />
          <button
            type="button"
            role="menuitem"
            className="rf-popover-item"
            onClick={() => {
              const ids = mailContextMenu.threadIds?.length ? mailContextMenu.threadIds : [mailContextMenu.msg.id];
              void mailbox.handleMoveRole(ids, "archive");
              setMailContextMenu(null);
            }}
          >
            <span>{mailContextMenu.threadIds && mailContextMenu.threadIds.length > 1 ? `归档整个会话 (${mailContextMenu.threadIds.length})` : "归档"}</span>
          </button>
          <button
            type="button"
            role="menuitem"
            className="rf-popover-item"
            onClick={() => {
              const ids = mailContextMenu.threadIds?.length ? mailContextMenu.threadIds : [mailContextMenu.msg.id];
              void mailbox.handleMoveRole(ids, "junk");
              setMailContextMenu(null);
            }}
          >
            <span>标为垃圾邮件（移入 Junk）</span>
          </button>
          <button
            type="button"
            role="menuitem"
            className="rf-popover-item"
            onClick={() => {
              const msg = mailContextMenu.msg;
              setMailContextMenu(null);
              void mailbox.handleRejectSender(msg);
            }}
          >
            <span>拒收此发件人（建规则并移入垃圾邮件）</span>
          </button>
          <button
            type="button"
            role="menuitem"
            className="rf-popover-item"
            onClick={() => {
              const ids = mailContextMenu.threadIds?.length ? mailContextMenu.threadIds : [mailContextMenu.msg.id];
              void mailbox.handleMoveRole(ids, "trash");
              setMailContextMenu(null);
            }}
          >
            <span>{mailContextMenu.threadIds && mailContextMenu.threadIds.length > 1 ? `删除整个会话 (${mailContextMenu.threadIds.length})` : "移至已删除"}</span>
          </button>
          {mailbox.activeFolder?.role === "trash" && (
            <button
              type="button"
              role="menuitem"
              className="rf-popover-item"
              onClick={() => {
                setPermDeleteTarget({
                  ids: [mailContextMenu.msg.id],
                  subject: mailContextMenu.msg.subject,
                });
                setMailContextMenu(null);
              }}
            >
              <span>彻底删除</span>
            </button>
          )}
        </div>
      )}

      {/* Folder Right-Click Context Menu */}
      {folderContextMenu && (
        <div
          className="rf-popover-menu"
          role="menu"
          style={{ left: folderContextMenu.x, top: folderContextMenu.y }}
          onClick={(e) => e.stopPropagation()}
        >
          <button
            type="button"
            role="menuitem"
            className="rf-popover-item"
            onClick={() => {
              const target = folderContextMenu;
              setFolderContextMenu(null);
              setFolderNameModal({
                mode: "create",
                accountId: target.account.id,
                parentFolder: target.folder.role === "custom" ? target.folder : null,
                value: "",
              });
            }}
          >
            <span>
              {folderContextMenu.folder.role === "custom" ? "在此目录下新建子文件夹" : "新建文件夹"}
            </span>
          </button>
          <button
            type="button"
            role="menuitem"
            className="rf-popover-item"
            onClick={() => {
              const fid = folderContextMenu.folder.id;
              setFolderContextMenu(null);
              void mailbox.handleMarkFolderAllRead(fid);
            }}
          >
            <span>全部标为已读</span>
          </button>
          {folderContextMenu.folder.role === "custom" && (
            <>
              <div className="rf-popover-sep" />
              <button
                type="button"
                role="menuitem"
                className="rf-popover-item"
                onClick={() => {
                  const fld = folderContextMenu.folder;
                  const leaf = fld.display_name.split("/").pop() ?? fld.display_name;
                  setFolderContextMenu(null);
                  setFolderNameModal({ mode: "rename", folder: fld, value: leaf });
                }}
              >
                <span>重命名文件夹</span>
              </button>
              <button
                type="button"
                role="menuitem"
                className="rf-popover-item"
                onClick={() => {
                  const fld = folderContextMenu.folder;
                  setFolderContextMenu(null);
                  setFolderDeleteTarget(fld);
                }}
              >
                <span>删除文件夹</span>
              </button>
            </>
          )}
          {folderContextMenu.folder.role === "trash" && (
            <>
              <div className="rf-popover-sep" />
              <button
                type="button"
                role="menuitem"
                className="rf-popover-item"
                onClick={() => {
                  const fld = folderContextMenu.folder;
                  setFolderContextMenu(null);
                  setEmptyTrashTarget(fld);
                }}
              >
                <span>清空已删除</span>
              </button>
            </>
          )}
        </div>
      )}

      {/* Create / Rename Folder Modal */}
      {folderNameModal && (
        <div
          className="rf-modal-backdrop"
          role="dialog"
          aria-modal="true"
          aria-labelledby="rf-folder-modal-title"
          onClick={() => !savingFolderModal && setFolderNameModal(null)}
        >
          <div className="rf-modal-box" onClick={(e) => e.stopPropagation()}>
            <strong id="rf-folder-modal-title" style={{ fontSize: 14 }}>
              {folderNameModal.mode === "create"
                ? folderNameModal.parentFolder
                  ? `在「${folderNameModal.parentFolder.display_name}」下新建子文件夹`
                  : "新建文件夹"
                : `重命名文件夹「${folderNameModal.folder.display_name}」`}
            </strong>
            <input
              autoFocus
              className="rf-input"
              aria-label="文件夹名称"
              value={folderNameModal.value}
              disabled={savingFolderModal}
              placeholder="输入文件夹名称（不含 / 或 \\）"
              onChange={(e) =>
                setFolderNameModal((prev) => (prev ? { ...prev, value: e.target.value } : null))
              }
              onKeyDown={(e) => {
                if (e.key === "Escape") {
                  e.preventDefault();
                  if (!savingFolderModal) setFolderNameModal(null);
                } else if (e.key === "Enter") {
                  e.preventDefault();
                  const trimmed = folderNameModal.value.trim();
                  if (!trimmed || savingFolderModal) return;
                  setSavingFolderModal(true);
                  const op =
                    folderNameModal.mode === "create"
                      ? mailbox.handleCreateFolder(
                          folderNameModal.accountId,
                          trimmed,
                          folderNameModal.parentFolder?.id ?? null,
                        )
                      : mailbox.handleRenameFolder(folderNameModal.folder.id, trimmed);
                  void op
                    .then(() => setFolderNameModal(null))
                    .catch((err) => toast.error(`操作失败：${String(err)}`))
                    .finally(() => setSavingFolderModal(false));
                }
              }}
            />
            <div style={{ display: "flex", justifyContent: "flex-end", gap: 8 }}>
              <button
                type="button"
                className="rf-btn-secondary"
                disabled={savingFolderModal}
                onClick={() => setFolderNameModal(null)}
              >
                取消
              </button>
              <button
                type="button"
                className="rf-btn-primary"
                disabled={savingFolderModal || !folderNameModal.value.trim()}
                onClick={() => {
                  const trimmed = folderNameModal.value.trim();
                  if (!trimmed) return;
                  setSavingFolderModal(true);
                  const op =
                    folderNameModal.mode === "create"
                      ? mailbox.handleCreateFolder(
                          folderNameModal.accountId,
                          trimmed,
                          folderNameModal.parentFolder?.id ?? null,
                        )
                      : mailbox.handleRenameFolder(folderNameModal.folder.id, trimmed);
                  void op
                    .then(() => setFolderNameModal(null))
                    .catch((err) => toast.error(`操作失败：${String(err)}`))
                    .finally(() => setSavingFolderModal(false));
                }}
              >
                {savingFolderModal ? "处理中..." : folderNameModal.mode === "create" ? "创建" : "重命名"}
              </button>
            </div>
          </div>
        </div>
      )}

      {/* Delete Custom Folder Confirmation */}
      <ConfirmDialog
        open={Boolean(folderDeleteTarget)}
        title="确认删除文件夹？"
        description={
          folderDeleteTarget
            ? `将从本地与服务器删除文件夹「${folderDeleteTarget.display_name}」及其中的全部邮件，删除后不可恢复。`
            : ""
        }
        cancelLabel="取消"
        confirmLabel={deletingFolder ? "删除中..." : "确认删除"}
        confirmDanger
        busy={deletingFolder}
        onCancel={() => setFolderDeleteTarget(null)}
        onConfirm={() => {
          if (!folderDeleteTarget) return;
          setDeletingFolder(true);
          void mailbox
            .handleDeleteFolder(folderDeleteTarget.id)
            .then(() => setFolderDeleteTarget(null))
            .catch((err) => toast.error(`删除文件夹失败：${String(err)}`))
            .finally(() => setDeletingFolder(false));
        }}
      />

      {/* Empty Trash Confirmation */}
      <ConfirmDialog
        open={Boolean(emptyTrashTarget)}
        title="确认清空废纸篓？"
        description={
          emptyTrashTarget
            ? `将永久清空「${emptyTrashTarget.display_name}」中的全部邮件，删除后不可恢复。`
            : ""
        }
        cancelLabel="取消"
        confirmLabel={emptyingTrash ? "清空中..." : "清空已删除"}
        confirmDanger
        busy={emptyingTrash}
        onCancel={() => setEmptyTrashTarget(null)}
        onConfirm={() => {
          if (!emptyTrashTarget) return;
          setEmptyingTrash(true);
          void mailbox
            .handleEmptyTrashFolder(emptyTrashTarget.id)
            .then(() => setEmptyTrashTarget(null))
            .catch((err) => toast.error(`清空废纸篓失败：${String(err)}`))
            .finally(() => setEmptyingTrash(false));
        }}
      />

      {/* Unsaved Compose Tab Close Confirmation */}
      <ConfirmDialog
        open={Boolean(dirtyTab && dirtyTab.kind === "compose")}
        title="草稿尚未保存"
        description={
          dirtyTab && dirtyTab.kind === "compose"
            ? `标签页「${dirtyTab.title}」存在未保存的编辑内容，关闭前是否存入草稿箱？`
            : ""
        }
        cancelLabel="取消"
        secondaryLabel="丢弃并关闭"
        secondaryDanger
        confirmLabel={savingDirtyTab ? "保存中..." : "存草稿并关闭"}
        busy={savingDirtyTab}
        onCancel={() => setDirtyCloseTabId(null)}
        onSecondary={() => {
          if (!dirtyTab) return;
          const id = dirtyTab.id;
          setDirtyCloseTabId(null);
          forceCloseTab(id);
        }}
        onConfirm={() => {
          if (!dirtyTab || dirtyTab.kind !== "compose") return;
          const c = dirtyTab.compose;
          const id = dirtyTab.id;
          setSavingDirtyTab(true);
          void api
            .saveDraft({
              id: c.draftId ?? null,
              account_id: c.accountId,
              to_addrs: c.to,
              cc_addrs: c.cc,
              bcc_addrs: c.bcc,
              subject: c.subject,
              html_body: prepareHtmlForCidSend(c.htmlBody, c.attachments),
              text_body: c.textBody,
              in_reply_to: c.inReplyTo ?? null,
              attachments: c.attachments.map((att) => ({
                id: att.id,
                filename: att.filename,
                content_type: att.content_type,
                base64: att.draft_attachment_id ? undefined : att.base64,
                source_message_id: att.source_message_id,
                source_part_index: att.source_part_index,
                draft_attachment_id: att.draft_attachment_id,
                content_id: att.content_id,
                is_inline: att.is_inline,
              })),
            })
            .then(() => {
              toast.success("已存入草稿箱");
              setDirtyCloseTabId(null);
              forceCloseTab(id);
              void mailbox.refreshMessages();
            })
            .catch((err) => {
              toast.error(`保存草稿失败，标签页未关闭：${String(err)}`);
            })
            .finally(() => {
              setSavingDirtyTab(false);
            });
        }}
      />

      {/* Window Close Unsaved Drafts Confirmation */}
      <ConfirmDialog
        open={windowCloseConfirmOpen}
        title="存在未保存的写信标签页"
        description={`当前有 ${tabs.filter((t) => t.kind === "compose" && t.compose.dirty).length} 个写信标签页包含未保存内容，是否在退出前全部存入草稿箱？`}
        cancelLabel="取消"
        secondaryLabel="丢弃全部并退出"
        secondaryDanger
        confirmLabel={savingWindowClose ? "保存中..." : "全部存草稿并退出"}
        busy={savingWindowClose}
        onCancel={() => setWindowCloseConfirmOpen(false)}
        onSecondary={() => {
          allowWindowCloseRef.current = true;
          setWindowCloseConfirmOpen(false);
          if (isTauriRuntime()) void api.quitApp();
        }}
        onConfirm={() => {
          const dirtyCompose = tabs.filter(
            (t): t is Extract<WorkspaceTab, { kind: "compose" }> =>
              t.kind === "compose" && t.compose.dirty,
          );
          setSavingWindowClose(true);
          void (async () => {
            try {
              for (const t of dirtyCompose) {
                const c = t.compose;
                await api.saveDraft({
                  id: c.draftId ?? null,
                  account_id: c.accountId,
                  to_addrs: c.to,
                  cc_addrs: c.cc,
                  bcc_addrs: c.bcc,
                  subject: c.subject,
                  html_body: prepareHtmlForCidSend(c.htmlBody, c.attachments),
                  text_body: c.textBody,
                  in_reply_to: c.inReplyTo ?? null,
                  attachments: c.attachments.map((att) => ({
                    id: att.id,
                    filename: att.filename,
                    content_type: att.content_type,
                    base64: att.draft_attachment_id ? undefined : att.base64,
                    source_message_id: att.source_message_id,
                    source_part_index: att.source_part_index,
                    draft_attachment_id: att.draft_attachment_id,
                    content_id: att.content_id,
                    is_inline: att.is_inline,
                  })),
                });
              }
              allowWindowCloseRef.current = true;
              setWindowCloseConfirmOpen(false);
              if (isTauriRuntime()) await api.quitApp();
            } catch (err) {
              toast.error(`保存草稿失败，已取消退出：${String(err)}`);
            } finally {
              setSavingWindowClose(false);
            }
          })();
        }}
      />

      {/* Permanent Delete Confirmation (Shift+Delete / Trash Context Menu) */}
      <ConfirmDialog
        open={Boolean(permDeleteTarget)}
        title="确认彻底删除邮件？"
        description={
          permDeleteTarget
            ? `此操作将从本地与服务器永久删除「${permDeleteTarget.subject || "(无主题)"}」，删除后不可恢复。`
            : ""
        }
        cancelLabel="取消"
        confirmLabel={deletingPerm ? "删除中..." : "彻底删除"}
        confirmDanger
        busy={deletingPerm}
        onCancel={() => setPermDeleteTarget(null)}
        onConfirm={() => {
          if (!permDeleteTarget) return;
          const ids = permDeleteTarget.ids;
          setDeletingPerm(true);
          void mailbox
            .handleDeletePermanently(ids)
            .then(() => {
              setPermDeleteTarget(null);
            })
            .finally(() => {
              setDeletingPerm(false);
            });
        }}
      />

      {/* Raw Email Source Modal (Ctrl+Alt+U) */}
      <RawSourceModal
        open={Boolean(rawSourceTarget)}
        messageId={rawSourceTarget?.id ?? null}
        subject={rawSourceTarget?.subject ?? ""}
        onClose={() => setRawSourceTarget(null)}
      />

      {/* Command Palette (Ctrl+K) */}
      <CommandPalette
        open={cmdkOpen}
        onClose={() => setCmdkOpen(false)}
        themePref={settings.themePref}
        density={settings.density}
        accent={settings.accent}
        layout={settings.layout}
        shortcutScheme={settings.shortcutScheme}
        canViewRawSource={Boolean(currentCommandDetail)}
        onCompose={() => openComposeTab()}
        onSync={() => void mailbox.handleSyncActive()}
        onViewRawSource={() => {
          if (currentCommandDetail) {
            setRawSourceTarget({
              id: currentCommandDetail.header.id,
              subject: currentCommandDetail.header.subject,
            });
          }
        }}
        onCycleTheme={settings.cycleTheme}
        onToggleDensity={settings.toggleDensity}
        onToggleAccent={settings.toggleAccent}
        onToggleLayout={settings.toggleLayout}
        onCycleShortcuts={settings.cycleShortcutScheme}
        onOpenMcpTab={() => openSingletonTab("mcp")}
        onOpenAccountsTab={() => openSingletonTab("accounts_archive", "accounts")}
        onOpenArchiveTab={() => openSingletonTab("accounts_archive", "archive")}
        onOpenFiltersTab={() => openSingletonTab("filters_labels")}
        onOpenContactsTab={() => openSingletonTab("contacts")}
        onOpenAttachmentsTab={() => openSingletonTab("attachments")}
        onOpenSettings={openSettingsTab}
        onRebuildIndex={() => void mailbox.handleRebuildIndex()}
      />
    </div>
  );
}
