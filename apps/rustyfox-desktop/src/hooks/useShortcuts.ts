import { useEffect } from "react";
import { triggerStarBurst } from "../motion/microInteractions";
import type {
  BulkQueryAction,
  LabelWithCounts,
  MessageHeader,
  RenderedMessage,
  SettingsSection,
  ShortcutScheme,
  ThreadSummary,
  WorkspaceTab,
} from "../types";
import { findRowIndex, type ListItemEntry } from "./listSelection";

interface UseShortcutsParams {
  activeTab: WorkspaceTab | undefined;
  activeTabId: string;
  tabs: WorkspaceTab[];
  shortcutScheme: ShortcutScheme;
  conversationMode?: boolean;
  messages: MessageHeader[];
  threads?: ThreadSummary[];
  listItems?: ListItemEntry[];
  selectedId: string | null;
  checkedIds: Set<string>;
  allMatchingSelected?: boolean;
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
  onFindInMessage?: () => void;
  onSelectMessage: (id: string) => void;
  onMoveActiveByDelta?: (delta: number, extendRange?: boolean) => void;
  onMoveActiveToEdge?: (edge: "start" | "end", extendRange?: boolean) => void;
  onSelectAllLoaded?: () => void;
  onClearSelection?: () => void;
  onUndo?: () => Promise<void> | void;
  onBulkQueryAction?: (action: BulkQueryAction, labelName?: string, opts?: { repeat?: boolean }) => Promise<void> | void;
  onScrollToIndex: (index: number) => void;
  onReplyAction: (mode: "reply" | "reply_all" | "forward", msg: RenderedMessage) => void;
  onOpenMoveTo?: () => void;
  onMoveRole: (ids: string[], role: "archive" | "trash", opts?: { repeat?: boolean }) => Promise<void> | void;
  onRequestPermanentDelete: (ids: string[], subject: string, allMatching?: boolean) => void;
  onToggleStar: (id: string, starred: boolean) => Promise<void> | void;
  onToggleRead: (id: string, read: boolean) => Promise<void> | void;
  onSetCheckedIds?: (next: Set<string>) => void;
  onToggleBulkLabelMenu: () => void;
  onOpenSingleLabelMenu: () => void;
  onOpenRawSource: (msg: RenderedMessage) => void;
}

export function useShortcuts({
  activeTab,
  activeTabId,
  tabs,
  shortcutScheme,
  conversationMode = false,
  messages,
  threads = [],
  listItems,
  selectedId,
  checkedIds,
  allMatchingSelected = false,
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
  onFindInMessage,
  onSelectMessage,
  onMoveActiveByDelta,
  onMoveActiveToEdge,
  onSelectAllLoaded,
  onClearSelection,
  onUndo,
  onBulkQueryAction,
  onScrollToIndex,
  onReplyAction,
  onOpenMoveTo,
  onMoveRole,
  onRequestPermanentDelete,
  onToggleStar,
  onToggleRead,
  onSetCheckedIds,
  onToggleBulkLabelMenu,
  onOpenSingleLabelMenu,
  onOpenRawSource,
}: UseShortcutsParams) {
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.isComposing || e.keyCode === 229 || e.defaultPrevented) return;
      const hasActiveModalDialog = Boolean(
        document.querySelector('[role="dialog"][aria-modal="true"], [role="alertdialog"][aria-modal="true"]'),
      );
      if (hasActiveModalDialog) {
        // Active modal dialogs own Escape (including busy guards) and block background shortcuts.
        return;
      }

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
      if (ctrl && !e.altKey && !e.shiftKey && key === "k") {
        e.preventDefault();
        onToggleCmdk();
        return;
      }
      if (ctrl && !e.altKey && !e.shiftKey && key === "w") {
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
      if (ctrl && !e.altKey && !e.shiftKey && /^[1-9]$/.test(e.key)) {
        e.preventDefault();
        const num = Number(e.key);
        const dest = num === 9 ? tabs[tabs.length - 1] : tabs[num - 1];
        if (dest) onSelectTab(dest.id);
        return;
      }
      if (ctrl && !e.altKey && !e.shiftKey && key === "n") {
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
        if (activeTab?.kind === "mail" && (checkedIds.size > 0 || allMatchingSelected)) {
          e.preventDefault();
          if (onClearSelection) onClearSelection();
          else onSetCheckedIds?.(new Set());
          return;
        }
        if (activeTab?.kind === "compose" && !inInput) {
          e.preventDefault();
          onRequestCloseTab(activeTab.id);
          return;
        }
        onDismissOverlays();
        return;
      }

      if (inInput) return;

      const hasOpenMenu = Boolean(document.querySelector('[role="menu"], .rf-popover-menu'));
      if (hasOpenMenu) return;

      // Ctrl+Z in non-input areas undoes the latest mail action (move/delete/archive/read/star).
      if (
        ctrl &&
        !e.shiftKey &&
        !e.altKey &&
        key === "z" &&
        (activeTab?.kind === "mail" || activeTab?.kind === "message") &&
        onUndo
      ) {
        e.preventDefault();
        void onUndo();
        return;
      }

      // Ctrl+A selects all loaded rows on Mail tab (never letting Chromium select page chrome text)
      if (ctrl && !e.shiftKey && !e.altKey && key === "a" && activeTab?.kind === "mail") {
        e.preventDefault();
        if (onSelectAllLoaded) {
          onSelectAllLoaded();
        } else if (onSetCheckedIds) {
          const allIds = conversationMode ? threads.flatMap((t) => t.message_ids) : messages.map((m) => m.id);
          if (allIds.length > 0) {
            onSetCheckedIds(new Set(allIds));
          }
        }
        return;
      }

      // Search focus (all schemes support Ctrl+E / F3 / /)
      if ((ctrl && !e.shiftKey && !e.altKey && key === "e") || e.key === "F3") {
        e.preventDefault();
        onFocusSearch();
        return;
      }

      // Single-key and modifier mail shortcuts only on Mail or standalone Message tab
      if (activeTab?.kind !== "mail" && activeTab?.kind !== "message") return;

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
        onFindInMessage?.();
        return;
      }
      if (ctrl && e.shiftKey && !e.altKey && key === "f" && currentDetail) {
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

      const navRows = conversationMode ? threads.map((t) => t.latest_message) : messages;
      const effectiveItems: ListItemEntry[] =
        listItems ??
        (conversationMode
          ? threads.map((t) => ({ key: t.latest_message.id, ids: t.message_ids }))
          : messages.map((m) => ({ key: m.id, ids: [m.id] })));
      const selectedNavIndex = findRowIndex(effectiveItems, selectedId);
      const inNonListRegion =
        target instanceof Element && Boolean(target.closest(".rf-rail, .rf-reading-pane"));
      const hasMulti = activeTab.kind === "mail" && (checkedIds.size > 0 || allMatchingSelected);

      const activeMessageHeader = (() => {
        if (selectedId) {
          const fromList = navRows.find((m) => m.id === selectedId);
          if (fromList) return fromList;
          const fromMessages = messages.find((m) => m.id === selectedId);
          if (fromMessages) return fromMessages;
        }
        return currentDetail?.header ?? null;
      })();

      const activeTargetIds = (): string[] => {
        if (activeTab.kind === "mail" && checkedIds.size > 0) {
          return Array.from(checkedIds);
        }
        if (activeTab.kind === "mail" && selectedId) {
          const idx = findRowIndex(effectiveItems, selectedId);
          if (idx >= 0) return [...effectiveItems[idx].ids];
          return [selectedId];
        }
        if (conversationMode && currentDetail) {
          const thr = threads.find((t) => t.message_ids.includes(currentDetail.header.id));
          if (thr && thr.message_ids.length > 0) return thr.message_ids;
        }
        return currentDetail ? [currentDetail.header.id] : [];
      };

      if (e.key === "/" && !ctrl && !e.altKey) {
        e.preventDefault();
        onFocusSearch();
      } else if (e.key === "?" && !ctrl && !e.altKey) {
        e.preventDefault();
        onOpenSettings("shortcuts");
      } else if (shortcutScheme === "gmail" && key === "c" && !ctrl && !e.altKey) {
        e.preventDefault();
        onOpenCompose();
      } else if (
        (key === "j" || (e.key === "ArrowDown" && !inNonListRegion)) &&
        !ctrl &&
        !e.altKey &&
        activeTab.kind === "mail"
      ) {
        e.preventDefault();
        const extend = e.key === "ArrowDown" && e.shiftKey;
        if (onMoveActiveByDelta) {
          onMoveActiveByDelta(1, extend);
        } else {
          const nextIdx = selectedNavIndex < 0 ? 0 : Math.min(navRows.length - 1, selectedNavIndex + 1);
          if (navRows[nextIdx]) {
            onSelectMessage(navRows[nextIdx].id);
            onScrollToIndex(nextIdx);
          }
        }
      } else if (
        (key === "k" || (e.key === "ArrowUp" && !inNonListRegion)) &&
        !ctrl &&
        !e.altKey &&
        activeTab.kind === "mail"
      ) {
        e.preventDefault();
        const extend = e.key === "ArrowUp" && e.shiftKey;
        if (onMoveActiveByDelta) {
          onMoveActiveByDelta(-1, extend);
        } else {
          const prevIdx = selectedNavIndex <= 0 ? 0 : selectedNavIndex - 1;
          if (navRows[prevIdx]) {
            onSelectMessage(navRows[prevIdx].id);
            onScrollToIndex(prevIdx);
          }
        }
      } else if (
        (e.key === "Home" || e.key === "End") &&
        !ctrl &&
        !e.altKey &&
        !inNonListRegion &&
        activeTab.kind === "mail"
      ) {
        e.preventDefault();
        const edge = e.key === "Home" ? "start" : "end";
        if (onMoveActiveToEdge) {
          onMoveActiveToEdge(edge, e.shiftKey);
        } else if (navRows.length > 0) {
          const idx = edge === "start" ? 0 : navRows.length - 1;
          onSelectMessage(navRows[idx].id);
          onScrollToIndex(idx);
        }
      } else if (
        (e.key === "PageDown" || e.key === "PageUp") &&
        !ctrl &&
        !e.altKey &&
        !inNonListRegion &&
        activeTab.kind === "mail"
      ) {
        e.preventDefault();
        const step = e.key === "PageDown" ? 10 : -10;
        if (onMoveActiveByDelta) {
          onMoveActiveByDelta(step, e.shiftKey);
        } else if (navRows.length > 0) {
          const base = selectedNavIndex < 0 ? 0 : selectedNavIndex;
          const idx = Math.max(0, Math.min(navRows.length - 1, base + step));
          onSelectMessage(navRows[idx].id);
          onScrollToIndex(idx);
        }
      } else if (
        (e.key === "Enter" || (shortcutScheme === "gmail" && key === "o")) &&
        !ctrl &&
        !e.altKey &&
        activeTab.kind === "mail" &&
        activeMessageHeader &&
        target?.tagName !== "BUTTON"
      ) {
        e.preventDefault();
        onOpenMessageTab(activeMessageHeader.id, activeMessageHeader.subject);
      } else if (
        ((shortcutScheme !== "outlook" && key === "s") || (shortcutScheme === "outlook" && e.key === "Insert")) &&
        !ctrl &&
        !e.altKey &&
        (activeMessageHeader || hasMulti)
      ) {
        e.preventDefault();
        if (activeTab.kind === "mail" && allMatchingSelected && onBulkQueryAction) {
          void onBulkQueryAction("star");
        } else {
          const ids = activeTargetIds();
          const nextStar = !(activeMessageHeader?.is_starred ?? false);
          if (nextStar && activeTab.kind === "mail" && typeof document !== "undefined") {
            const activeRow = document.querySelector<HTMLElement>('.rf-mail-row[data-active="true"]');
            const starTarget =
              activeRow?.querySelector<HTMLElement>(".rf-row-star, .rf-row-meta") ?? activeRow;
            if (starTarget) triggerStarBurst(starTarget);
          }
          for (const id of ids) void onToggleStar(id, nextStar);
        }
      } else if (
        key === "v" &&
        !ctrl &&
        !e.altKey &&
        !e.shiftKey &&
        (activeMessageHeader || hasMulti) &&
        onOpenMoveTo
      ) {
        e.preventDefault();
        onOpenMoveTo();
      } else if (
        ((shortcutScheme !== "outlook" && key === "e") || (shortcutScheme === "outlook" && e.key === "Backspace")) &&
        !ctrl &&
        !e.altKey &&
        (activeMessageHeader || hasMulti)
      ) {
        if (activeTab.kind === "mail" && allMatchingSelected && onBulkQueryAction) {
          e.preventDefault();
          if (e.repeat) void onBulkQueryAction("archive", undefined, { repeat: true });
          else void onBulkQueryAction("archive");
        } else {
          const ids = activeTargetIds();
          if (ids.length > 0) {
            e.preventDefault();
            if (e.repeat) void onMoveRole(ids, "archive", { repeat: true });
            else void onMoveRole(ids, "archive");
          }
        }
      } else if (e.key === "Delete" && e.shiftKey && (activeMessageHeader || hasMulti)) {
        if (activeTab.kind === "mail" && allMatchingSelected) {
          e.preventDefault();
          onRequestPermanentDelete([], "", true);
        } else {
          const ids = activeTargetIds();
          if (ids.length > 0) {
            e.preventDefault();
            onRequestPermanentDelete(ids, activeMessageHeader?.subject ?? "", false);
          }
        }
      } else if (
        (e.key === "Delete" || (shortcutScheme === "gmail" && e.key === "#")) &&
        !ctrl &&
        !e.altKey &&
        (activeMessageHeader || hasMulti)
      ) {
        if (activeTab.kind === "mail" && allMatchingSelected && onBulkQueryAction) {
          e.preventDefault();
          if (e.repeat) void onBulkQueryAction("trash", undefined, { repeat: true });
          else void onBulkQueryAction("trash");
        } else {
          const ids = activeTargetIds();
          if (ids.length > 0) {
            e.preventDefault();
            if (e.repeat) void onMoveRole(ids, "trash", { repeat: true });
            else void onMoveRole(ids, "trash");
          }
        }
      } else if (key === "r" && !ctrl && !e.altKey && currentDetail && !hasMulti && shortcutScheme !== "outlook") {
        e.preventDefault();
        onReplyAction("reply", currentDetail);
      } else if (key === "a" && !ctrl && !e.altKey && currentDetail && !hasMulti && shortcutScheme !== "outlook") {
        e.preventDefault();
        onReplyAction("reply_all", currentDetail);
      } else if (key === "f" && !ctrl && !e.altKey && currentDetail && !hasMulti && shortcutScheme !== "outlook") {
        e.preventDefault();
        onReplyAction("forward", currentDetail);
      } else if (key === "l" && !ctrl && !e.altKey && !e.shiftKey) {
        e.preventDefault();
        if (hasMulti && labels.length > 0 && activeTab.kind === "mail") {
          onToggleBulkLabelMenu();
        } else if (currentDetail && !hasMulti) {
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
    allMatchingSelected,
    checkedIds,
    conversationMode,
    detail,
    hasModalOpen,
    labels.length,
    listItems,
    messages,
    onBulkQueryAction,
    onClearSelection,
    onDismissOverlays,
    onFocusSearch,
    onMoveActiveByDelta,
    onMoveActiveToEdge,
    onOpenMoveTo,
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
    onSelectAllLoaded,
    onSelectMessage,
    onSelectTab,
    onSetCheckedIds,
    onSyncActive,
    onToggleBulkLabelMenu,
    onToggleCmdk,
    onToggleLayout,
    onToggleRead,
    onToggleStar,
    onUndo,
    onZoomFont,
    selectedId,
    shortcutScheme,
    tabDetails,
    tabs,
    threads,
  ]);
}
