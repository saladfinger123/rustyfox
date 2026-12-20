import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import DOMPurify from "dompurify";
import { Group, Panel, Separator } from "react-resizable-panels";
import { Toaster, toast } from "sonner";
import { api, isTauriRuntime } from "./api";
import { AccountsAndArchiveTab } from "./components/AccountsAndArchiveTab";
import { AttachmentsTab } from "./components/AttachmentsTab";
import { ComposeTab } from "./components/ComposeTab";
import { ContactsTab } from "./components/ContactsTab";
import { FiltersAndLabelsTab } from "./components/FiltersAndLabelsTab";
import { MailList } from "./components/MailList";
import { McpTab } from "./components/McpTab";
import { ReadingPane } from "./components/ReadingPane";
import { SettingsTab } from "./components/SettingsTab";
import { Sidebar } from "./components/Sidebar";
import { TitleBar } from "./components/TitleBar";
import {
  WorkspaceContextMenus,
  type FolderContextMenuState,
  type MailContextMenuState,
  type TabContextMenuState,
} from "./components/WorkspaceContextMenus";
import { WorkspaceModals, type FolderNameModalState } from "./components/WorkspaceModals";
import { useMailbox } from "./hooks/useMailbox";
import { useNativeWindowBridge } from "./hooks/useNativeWindowBridge";
import { useSettings } from "./hooks/useSettings";
import { useShortcuts } from "./hooks/useShortcuts";
import type {
  ComposeAttachment,
  ComposeData,
  Draft,
  DragMessagesPayload,
  RenderedMessage,
  SettingsSection,
  UpdateCheckResult,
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
  const [tabContextMenu, setTabContextMenu] = useState<TabContextMenuState | null>(null);
  const [mailContextMenu, setMailContextMenu] = useState<MailContextMenuState | null>(null);
  const [folderContextMenu, setFolderContextMenu] = useState<FolderContextMenuState | null>(null);
  const [draggingPayload, setDraggingPayload] = useState<DragMessagesPayload | null>(null);
  const [folderNameModal, setFolderNameModal] = useState<FolderNameModalState | null>(null);
  const [folderDeleteTarget, setFolderDeleteTarget] = useState<
    import("./types").Folder | null
  >(null);
  const [emptyTrashTarget, setEmptyTrashTarget] = useState<
    import("./types").Folder | null
  >(null);
  const [bulkLabelMenuOpen, setBulkLabelMenuOpen] = useState(false);
  const [singleLabelMenuTrigger, setSingleLabelMenuTrigger] = useState(0);
  const [dirtyCloseTabId, setDirtyCloseTabId] = useState<string | null>(null);
  const [windowCloseConfirmOpen, setWindowCloseConfirmOpen] = useState(false);
  const [permDeleteTarget, setPermDeleteTarget] = useState<{ ids: string[]; subject: string } | null>(null);
  const [rawSourceTarget, setRawSourceTarget] = useState<{ id: string; subject: string } | null>(null);
  const [cmdkOpen, setCmdkOpen] = useState(() => getPreviewQueryParam("cmdk") === "1");
  const [availableUpdate, setAvailableUpdate] = useState<UpdateCheckResult | null>(null);
  const [updateCheckTrigger, setUpdateCheckTrigger] = useState(0);

  const tabsRef = useRef(tabs);
  tabsRef.current = tabs;
  const searchInputRef = useRef<HTMLInputElement | null>(null);
  const scrollToIndexRef = useRef<((index: number) => void) | null>(null);
  const markReadTimerRef = useRef<number | null>(null);
  const selectedIdRef = useRef<string | null>(null);

  const settings = useSettings();

  const mailbox = useMailbox({
    activeMessageTabId: activeTab?.kind === "message" ? activeTab.messageId : null,
    conversationMode: settings.conversationMode,
    mailSort: settings.mailSort,
  });
  selectedIdRef.current = mailbox.selectedId;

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

  const {
    isMaximized,
    allowWindowCloseRef,
    handleMinimize,
    handleToggleMax,
    handleMaximizeMouseEnter,
    handleMaximizeMouseLeave,
    handleClose,
  } = useNativeWindowBridge({
    status: mailbox.status,
    accounts: mailbox.accounts,
    allFolders: mailbox.allFolders,
    tabsRef,
    closeToTray: settings.closeToTray,
    onOpenComposeTab: openComposeTab,
    onSyncActive: mailbox.handleSyncActive,
    onRefreshShellAndAccounts: mailbox.refreshShellAndAccounts,
    onRefreshMessages: mailbox.refreshMessages,
    onJumpToMessageTarget: jumpToMessageTarget,
    onRequestWindowCloseConfirm: () => setWindowCloseConfirmOpen(true),
  });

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

  // Silent one-shot startup update check (5s after mount) when enabled in real Tauri runtime
  useEffect(() => {
    if (!isTauriRuntime() || !settings.autoCheckUpdates || !mailbox.status || mailbox.status.demo_mode) {
      return;
    }
    let cancelled = false;
    const timer = window.setTimeout(() => {
      void api
        .checkForUpdate()
        .then((res) => {
          if (cancelled || !res.available || !res.version) return;
          setAvailableUpdate(res);
          toast(`发现 RustyFox 新版本 v${res.version}`, {
            description: "可前往设置 -> 存储与关于查看说明并安装更新。",
            action: {
              label: "查看更新",
              onClick: () => openSettingsTab("storage_about"),
            },
          });
        })
        .catch(() => {});
    }, 5000);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [settings.autoCheckUpdates, mailbox.status?.demo_mode, openSettingsTab]);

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
            autoCheckUpdates={settings.autoCheckUpdates}
            defaultSendAccountId={settings.defaultSendAccountId}
            hasDirtyComposeTabs={tabs.some((t) => t.kind === "compose" && t.compose.dirty)}
            initialUpdateInfo={availableUpdate}
            updateCheckTrigger={updateCheckTrigger}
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
            onSetAutoCheckUpdates={settings.setAutoCheckUpdates}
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

      <WorkspaceContextMenus
        tabContextMenu={tabContextMenu}
        mailContextMenu={mailContextMenu}
        folderContextMenu={folderContextMenu}
        labels={mailbox.labels}
        labelsByMsg={mailbox.labelsByMsg}
        activeFolderRole={mailbox.activeFolder?.role}
        onDismissTabMenu={() => setTabContextMenu(null)}
        onDismissMailMenu={() => setMailContextMenu(null)}
        onDismissFolderMenu={() => setFolderContextMenu(null)}
        onRequestCloseTab={requestCloseTab}
        onCloseOtherTabs={closeOtherTabs}
        onCloseTabsToRight={closeTabsToRight}
        onOpenMessageTab={openMessageTab}
        onViewRawSource={setRawSourceTarget}
        onToggleRead={mailbox.handleToggleRead}
        onToggleStar={mailbox.handleToggleStar}
        onToggleLabel={mailbox.handleToggleLabel}
        onMoveRole={mailbox.handleMoveRole}
        onRejectSender={mailbox.handleRejectSender}
        onRequestPermDelete={setPermDeleteTarget}
        onOpenFolderNameModal={setFolderNameModal}
        onMarkFolderAllRead={mailbox.handleMarkFolderAllRead}
        onRequestDeleteFolder={setFolderDeleteTarget}
        onRequestEmptyTrash={setEmptyTrashTarget}
      />

      <WorkspaceModals
        folderNameModal={folderNameModal}
        setFolderNameModal={setFolderNameModal}
        folderDeleteTarget={folderDeleteTarget}
        setFolderDeleteTarget={setFolderDeleteTarget}
        emptyTrashTarget={emptyTrashTarget}
        setEmptyTrashTarget={setEmptyTrashTarget}
        dirtyCloseTabId={dirtyCloseTabId}
        setDirtyCloseTabId={setDirtyCloseTabId}
        windowCloseConfirmOpen={windowCloseConfirmOpen}
        setWindowCloseConfirmOpen={setWindowCloseConfirmOpen}
        permDeleteTarget={permDeleteTarget}
        setPermDeleteTarget={setPermDeleteTarget}
        rawSourceTarget={rawSourceTarget}
        setRawSourceTarget={setRawSourceTarget}
        cmdkOpen={cmdkOpen}
        setCmdkOpen={setCmdkOpen}
        tabs={tabs}
        allowWindowCloseRef={allowWindowCloseRef}
        themePref={settings.themePref}
        density={settings.density}
        accent={settings.accent}
        layout={settings.layout}
        shortcutScheme={settings.shortcutScheme}
        canViewRawSource={Boolean(currentCommandDetail)}
        onCreateFolder={mailbox.handleCreateFolder}
        onRenameFolder={mailbox.handleRenameFolder}
        onDeleteFolder={mailbox.handleDeleteFolder}
        onEmptyTrashFolder={mailbox.handleEmptyTrashFolder}
        onForceCloseTab={forceCloseTab}
        onRefreshMessages={mailbox.refreshMessages}
        onDeletePermanently={mailbox.handleDeletePermanently}
        onCompose={() => openComposeTab()}
        onSync={() => void mailbox.handleSyncActive()}
        onViewCurrentRawSource={() => {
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
        onCheckUpdate={() => {
          openSettingsTab("storage_about");
          setUpdateCheckTrigger((n) => n + 1);
        }}
      />
    </div>
  );
}
