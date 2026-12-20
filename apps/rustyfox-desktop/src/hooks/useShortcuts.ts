import { useEffect } from "react";
import type { LabelWithCounts, MessageHeader, RenderedMessage, SettingsSection, ShortcutScheme, WorkspaceTab } from "../types";

interface UseShortcutsParams {
  activeTab: WorkspaceTab | undefined;
  activeTabId: string;
  tabs: WorkspaceTab[];
  shortcutScheme: ShortcutScheme;
  messages: MessageHeader[];
  selectedId: string | null;
  checkedIds: Set<string>;
  labels: LabelWithCounts[];
  detail: RenderedMessage | null;
  tabDetails: Record<string, RenderedMessage>;
  hasModalOpen: boolean;
  onSelectTab: (tabId: string) => void;
  onRequestCloseTab: (tabId: string) => void;
  onOpenCompose: () => void;
  onOpenMessageTab: (messageId: string, subject: string) => void;
  onOpenSingletonTab: (
    kind: "filters_labels" | "mcp" | "accounts_archive" | "contacts" | "attachments",
    section?: "accounts" | "archive",
  ) => void;
  onOpenSettings: (section?: SettingsSection) => void;
  onToggleCmdk: () => void;
  onDismissOverlays: () => void;
  onToggleLayout: () => void;
  onZoomFont: (delta: number) => void;
  onSyncActive: () => Promise<void> | void;
  onFocusSearch: () => void;
  onSelectMessage: (id: string) => void;
  onScrollToIndex: (index: number) => void;
  onReplyAction: (mode: "reply" | "reply_all" | "forward", msg: RenderedMessage) => void;
  onMoveRole: (ids: string[], role: "archive" | "trash") => Promise<void> | void;
  onRequestPermanentDelete: (msg: RenderedMessage) => void;
  onToggleStar: (id: string, starred: boolean) => Promise<void> | void;
  onToggleRead: (id: string, read: boolean) => Promise<void> | void;
  onToggleBulkLabelMenu: () => void;
  onOpenSingleLabelMenu: () => void;
  onOpenRawSource: (msg: RenderedMessage) => void;
}

export function useShortcuts({
  activeTab,
  activeTabId,
  tabs,
  shortcutScheme,
  messages,
  selectedId,
  checkedIds,
  labels,
  detail,
  tabDetails,
  hasModalOpen,
  onSelectTab,
  onRequestCloseTab,
  onOpenCompose,
  onOpenMessageTab,
  onOpenSingletonTab,
  onOpenSettings,
  onToggleCmdk,
  onDismissOverlays,
  onToggleLayout,
  onZoomFont,
  onSyncActive,
  onFocusSearch,
  onSelectMessage,
  onScrollToIndex,
  onReplyAction,
  onMoveRole,
  onRequestPermanentDelete,
  onToggleStar,
  onToggleRead,
  onToggleBulkLabelMenu,
  onOpenSingleLabelMenu,
  onOpenRawSource,
}: UseShortcutsParams) {
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      const target = e.target as HTMLElement | null;
      const inInput =
        Boolean(target) &&
        (target!.tagName === "INPUT" ||
          target!.tagName === "TEXTAREA" ||
          target!.tagName === "SELECT" ||
          target!.isContentEditable);

      const ctrl = e.ctrlKey || e.metaKey;
      const key = e.key.toLowerCase();

      const currentDetail =
        activeTab?.kind === "message" ? (tabDetails[activeTab.messageId] ?? null) : detail;

      // Global shortcuts (work in all tabs)
      if (ctrl && !e.altKey && !e.shiftKey && e.key === ",") {
        e.preventDefault();
        onOpenSettings();
        return;
      }
      if (ctrl && !e.altKey && key === "k") {
        e.preventDefault();
        onToggleCmdk();
        return;
      }
      if (ctrl && !e.altKey && key === "w") {
        e.preventDefault();
        onRequestCloseTab(activeTabId);
        return;
      }
      if (ctrl && !e.altKey && e.key === "Tab") {
        e.preventDefault();
        const idx = tabs.findIndex((t) => t.id === activeTabId);
        if (idx >= 0 && tabs.length > 1) {
          const nextIdx = e.shiftKey ? (idx - 1 + tabs.length) % tabs.length : (idx + 1) % tabs.length;
          onSelectTab(tabs[nextIdx].id);
        }
        return;
      }
      if (ctrl && !e.altKey && /^[1-9]$/.test(e.key)) {
        e.preventDefault();
        const num = Number(e.key);
        const dest = num === 9 ? tabs[tabs.length - 1] : tabs[num - 1];
        if (dest) onSelectTab(dest.id);
        return;
      }
      if (ctrl && !e.altKey && key === "n") {
        e.preventDefault();
        onOpenCompose();
        return;
      }
      if (ctrl && !e.altKey && e.shiftKey && key === "l") {
        e.preventDefault();
        onToggleLayout();
        return;
      }
      if (ctrl && !e.altKey && e.shiftKey && (e.key === ">" || e.key === ".")) {
        e.preventDefault();
        onZoomFont(1);
        return;
      }
      if (ctrl && !e.altKey && e.shiftKey && (e.key === "<" || e.key === ",")) {
        e.preventDefault();
        onZoomFont(-1);
        return;
      }
      if (ctrl && e.altKey && key === "u" && currentDetail) {
        e.preventDefault();
        onOpenRawSource(currentDetail);
        return;
      }
      if (e.key === "F5" || e.key === "F9") {
        e.preventDefault();
        void onSyncActive();
        return;
      }
      if (e.key === "Escape") {
        if (hasModalOpen) {
          e.preventDefault();
          onDismissOverlays();
          return;
        }
        if (activeTab?.kind === "compose") {
          e.preventDefault();
          onRequestCloseTab(activeTab.id);
          return;
        }
        onDismissOverlays();
        return;
      }

      if (inInput) return;

      // Search focus (all schemes support Ctrl+E / F3 / /)
      if ((ctrl && !e.shiftKey && !e.altKey && key === "e") || e.key === "F3") {
        e.preventDefault();
        onFocusSearch();
        return;
      }

      // Modifier mail actions (Default / Outlook / Gmail)
      if (ctrl && !e.shiftKey && !e.altKey && key === "r" && currentDetail) {
        e.preventDefault();
        onReplyAction("reply", currentDetail);
        return;
      }
      if (ctrl && e.shiftKey && !e.altKey && key === "r" && currentDetail) {
        e.preventDefault();
        onReplyAction("reply_all", currentDetail);
        return;
      }
      if (ctrl && !e.shiftKey && !e.altKey && key === "f" && currentDetail) {
        e.preventDefault();
        onReplyAction("forward", currentDetail);
        return;
      }
      if (ctrl && !e.shiftKey && !e.altKey && key === "q" && currentDetail) {
        e.preventDefault();
        void onToggleRead(currentDetail.header.id, true);
        return;
      }
      if (ctrl && !e.shiftKey && !e.altKey && key === "u" && currentDetail) {
        e.preventDefault();
        void onToggleRead(currentDetail.header.id, false);
        return;
      }

      // Single-key shortcuts only on Mail or standalone Message tab
      if (activeTab?.kind !== "mail" && activeTab?.kind !== "message") return;

      if (e.key === "/" && !ctrl && !e.altKey) {
        e.preventDefault();
        onFocusSearch();
      } else if (e.key === "?" && !ctrl && !e.altKey) {
        e.preventDefault();
        onOpenSettings("shortcuts");
      } else if (shortcutScheme === "gmail" && key === "c" && !ctrl && !e.altKey) {
        e.preventDefault();
        onOpenCompose();
      } else if ((key === "j" || e.key === "ArrowDown") && !ctrl && !e.altKey && activeTab.kind === "mail") {
        e.preventDefault();
        const idx = messages.findIndex((m) => m.id === selectedId);
        const nextIdx = idx < 0 ? 0 : Math.min(messages.length - 1, idx + 1);
        if (messages[nextIdx]) {
          onSelectMessage(messages[nextIdx].id);
          onScrollToIndex(nextIdx);
        }
      } else if ((key === "k" || e.key === "ArrowUp") && !ctrl && !e.altKey && activeTab.kind === "mail") {
        e.preventDefault();
        const idx = messages.findIndex((m) => m.id === selectedId);
        const prevIdx = idx <= 0 ? 0 : idx - 1;
        if (messages[prevIdx]) {
          onSelectMessage(messages[prevIdx].id);
          onScrollToIndex(prevIdx);
        }
      } else if (
        (e.key === "Enter" || (shortcutScheme === "gmail" && key === "o")) &&
        !ctrl &&
        !e.altKey &&
        activeTab.kind === "mail" &&
        currentDetail &&
        target?.tagName !== "BUTTON"
      ) {
        e.preventDefault();
        onOpenMessageTab(currentDetail.header.id, currentDetail.header.subject);
      } else if (
        ((shortcutScheme !== "outlook" && key === "s") || (shortcutScheme === "outlook" && e.key === "Insert")) &&
        !ctrl &&
        !e.altKey &&
        currentDetail
      ) {
        e.preventDefault();
        void onToggleStar(currentDetail.header.id, !currentDetail.header.is_starred);
      } else if (
        ((shortcutScheme !== "outlook" && key === "e") || (shortcutScheme === "outlook" && e.key === "Backspace")) &&
        !ctrl &&
        !e.altKey &&
        currentDetail
      ) {
        e.preventDefault();
        void onMoveRole([currentDetail.header.id], "archive");
      } else if (e.key === "Delete" && e.shiftKey && currentDetail) {
        e.preventDefault();
        onRequestPermanentDelete(currentDetail);
      } else if (
        (e.key === "Delete" || (shortcutScheme === "gmail" && e.key === "#")) &&
        !ctrl &&
        !e.altKey &&
        currentDetail
      ) {
        e.preventDefault();
        void onMoveRole([currentDetail.header.id], "trash");
      } else if (key === "r" && !ctrl && !e.altKey && currentDetail && shortcutScheme !== "outlook") {
        e.preventDefault();
        onReplyAction("reply", currentDetail);
      } else if (key === "a" && !ctrl && !e.altKey && currentDetail && shortcutScheme !== "outlook") {
        e.preventDefault();
        onReplyAction("reply_all", currentDetail);
      } else if (key === "f" && !ctrl && !e.altKey && currentDetail && shortcutScheme !== "outlook") {
        e.preventDefault();
        onReplyAction("forward", currentDetail);
      } else if (key === "l" && !ctrl && !e.altKey && !e.shiftKey) {
        e.preventDefault();
        if (checkedIds.size > 0 && labels.length > 0 && activeTab.kind === "mail") {
          onToggleBulkLabelMenu();
        } else if (currentDetail) {
          onOpenSingleLabelMenu();
        } else {
          onOpenSingletonTab("filters_labels");
        }
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [
    activeTab,
    activeTabId,
    checkedIds.size,
    detail,
    hasModalOpen,
    labels.length,
    messages,
    onDismissOverlays,
    onFocusSearch,
    onMoveRole,
    onOpenCompose,
    onOpenMessageTab,
    onOpenRawSource,
    onOpenSettings,
    onOpenSingleLabelMenu,
    onOpenSingletonTab,
    onReplyAction,
    onRequestCloseTab,
    onRequestPermanentDelete,
    onScrollToIndex,
    onSelectMessage,
    onSelectTab,
    onSyncActive,
    onToggleBulkLabelMenu,
    onToggleCmdk,
    onToggleLayout,
    onToggleRead,
    onToggleStar,
    onZoomFont,
    selectedId,
    shortcutScheme,
    tabDetails,
    tabs,
  ]);
}
