import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  Archive,
  ArrowUpDown,
  Bell,
  Calendar,
  Check,
  ChevronDown,
  ChevronLeft,
  ChevronRight,
  ChevronUp,
  Clock,
  FileText,
  Filter,
  Folder as FolderIcon,
  FolderInput,
  Inbox,
  Mail,
  MailOpen,
  Paperclip,
  Pin,
  Plus,
  RefreshCw,
  Search,
  Send,
  Server,
  Settings,
  ShieldAlert,
  Star,
  Trash2,
  Users,
  X,
} from "lucide-react";
import { localizeFolderName, useI18n } from "../i18n";
import { ProviderLogo } from "./ProviderLogo";
import { RollingNumber, useVerticalRowGlide } from "../motion/microInteractions";
import { animateFolderAbsorb } from "../motion/signatureMotion";
import type {
  Account,
  AccountConnectionStatus,
  DragMessagesPayload,
  Folder,
  FolderSortMode,
  FolderSyncDivergence,
  LabelWithCounts,
  PinnedSidebarItem,
  ResolvedLanguage,
  SettingsSection,
  ShellStatus,
  ShortcutScheme,
  WorkspaceTab,
} from "../types";
import { getSchemeLabel } from "../utils/mail";
import type { RoutineSyncState } from "./StatusBar";
import { useClampedMenuPosition } from "./WorkspaceContextMenus";

const FOLDER_DRAG_MIME = "application/x-rustyfox-folder";
const LABEL_DRAG_MIME = "application/x-rustyfox-label";

export const FOLDER_ROLE_RANK: Record<Folder["role"], number> = {
  inbox: 0,
  sent: 1,
  drafts: 2,
  archive: 3,
  junk: 4,
  trash: 5,
  custom: 6,
};

export const ACCOUNT_DOT_SWATCHES = [
  "#2563eb",
  "#0891b2",
  "#16a34a",
  "#d97706",
  "#c2410c",
  "#64748b",
] as const;

export const LABEL_SWATCHES = [
  "#2563eb",
  "#0891b2",
  "#16a34a",
  "#65a30d",
  "#d97706",
  "#ea580c",
  "#dc2626",
  "#db2777",
  "#64748b",
] as const;

type QuickViewId = "unified_inbox" | "all" | "unread" | "starred" | "has_attachment" | "today";

interface SidebarProps {
  railCollapsed: boolean;
  railWidth?: number;
  specialView: string | null;
  activeSpecialQueue?: "scheduled" | "followups" | null;
  scheduledCount?: number;
  dueFollowupCount?: number;
  activeFollowupCount?: number;
  onSelectSpecialQueue?: (queue: "scheduled" | "followups") => void;
  activeFolderId: string | null;
  suppressFolderHighlight?: boolean;
  activeTabKind?: WorkspaceTab["kind"];
  activeAccountsSection?: "accounts" | "archive";
  settingsActive?: boolean;
  accounts: Account[];
  accountOrder?: string[];
  accountColors?: Record<string, string>;
  accountStatuses?: Record<string, AccountConnectionStatus>;
  syncingAccounts?: Record<string, boolean>;
  foldersByAccount: Record<string, Folder[]>;
  divergencesByFolder?: Record<string, FolderSyncDivergence>;
  hiddenFolderIds?: Record<string, string[]>;
  draftCountsByAccount?: Record<string, number>;
  folderSortMode?: FolderSortMode;
  folderManualOrders?: Record<string, string[]>;
  collapsedAccounts?: Record<string, boolean>;
  collapsedParents?: Record<string, boolean>;
  viewsCollapsed?: boolean;
  labelsCollapsed?: boolean;
  footerExpanded?: boolean;
  labels: LabelWithCounts[];
  labelOrder?: string[];
  pinnedItems?: PinnedSidebarItem[];
  shortcutScheme: ShortcutScheme;
  strokeW: number;
  draggingPayload: DragMessagesPayload | null;
  mcpStatus?: ShellStatus | null;
  mcpActive?: boolean;
  onOpenMcpTab?: () => void;
  routineSync?: RoutineSyncState | null;
  onOpenSyncStatus?: () => void;
  onToggleCollapse: () => void;
  onChangeRailWidth?: (width: number) => void;
  onToggleViewsCollapsed?: () => void;
  onToggleLabelsCollapsed?: () => void;
  onToggleFooterExpanded?: () => void;
  onToggleAccountCollapsed?: (accountId: string) => void;
  onToggleParentCollapsed?: (key: string) => void;
  onSelectSpecialView: (view: QuickViewId) => void;
  onSelectFolder: (accountId: string, folderId: string) => void;
  onJumpToLabel: (labelName: string) => void;
  onOpenSingletonTab: (
    kind: "filters_labels" | "mcp" | "accounts_archive" | "contacts" | "attachments",
    section?: "accounts" | "archive",
  ) => void;
  onOpenSettings: (section?: SettingsSection) => void;
  onOpenFolderContextMenu: (account: Account, folder: Folder, x: number, y: number) => void;
  onOpenAccountContextMenu?: (account: Account, x: number, y: number) => void;
  onOpenLabelContextMenu?: (label: LabelWithCounts, x: number, y: number) => void;
  onRequestCreateFolder: (accountId: string, parentFolder?: Folder | null) => void;
  onSyncAccount?: (accountId: string) => void;
  onDropMessagesToFolder: (ids: string[], targetFolderId: string) => void;
  onChangeFolderSortMode?: (mode: FolderSortMode) => void;
  onReorderAccountFolders?: (accountId: string, orderedIds: string[]) => void;
  onResetAccountFolderOrder?: (accountId: string) => void;
  onReorderLabels?: (orderedIds: string[]) => void;
  onTogglePinItem?: (item: PinnedSidebarItem) => void;
}

export interface FolderRowNode {
  folder: Folder;
  depth: number;
  leafLabel: string;
  hasChildren: boolean;
  parentKey: string;
  siblingIds: string[];
  siblingIndex: number;
}

function roleIcon(role: Folder["role"], strokeW: number) {
  switch (role) {
    case "inbox":
      return (
        <span className="rf-nav-icon tone-inbox">
          <Inbox size={14} strokeWidth={strokeW} />
        </span>
      );
    case "sent":
      return (
        <span className="rf-nav-icon">
          <Send size={14} strokeWidth={strokeW} />
        </span>
      );
    case "drafts":
      return (
        <span className="rf-nav-icon">
          <FileText size={14} strokeWidth={strokeW} />
        </span>
      );
    case "junk":
      return (
        <span className="rf-nav-icon">
          <ShieldAlert size={14} strokeWidth={strokeW} />
        </span>
      );
    case "archive":
      return (
        <span className="rf-nav-icon">
          <Archive size={14} strokeWidth={strokeW} />
        </span>
      );
    case "trash":
      return (
        <span className="rf-nav-icon">
          <Trash2 size={14} strokeWidth={strokeW} />
        </span>
      );
    default:
      return (
        <span className="rf-nav-icon">
          <FolderIcon size={14} strokeWidth={strokeW} />
        </span>
      );
  }
}

function viewIcon(view: QuickViewId, strokeW: number) {
  switch (view) {
    case "unified_inbox":
      return (
        <span className="rf-nav-icon tone-inbox">
          <Inbox size={14} strokeWidth={strokeW} />
        </span>
      );
    case "all":
      return (
        <span className="rf-nav-icon">
          <Mail size={14} strokeWidth={strokeW} />
        </span>
      );
    case "unread":
      return (
        <span className="rf-nav-icon">
          <MailOpen size={14} strokeWidth={strokeW} />
        </span>
      );
    case "starred":
      return (
        <span className="rf-nav-icon tone-star">
          <Star size={14} strokeWidth={strokeW} />
        </span>
      );
    case "has_attachment":
      return (
        <span className="rf-nav-icon">
          <Paperclip size={14} strokeWidth={strokeW} />
        </span>
      );
    case "today":
      return (
        <span className="rf-nav-icon">
          <Calendar size={14} strokeWidth={strokeW} />
        </span>
      );
  }
}

function getFolderLeafLabel(fld: Folder, lang: ResolvedLanguage): string {
  const localized = localizeFolderName(fld.role, fld.display_name, lang);
  return fld.role === "custom" && localized.includes("/")
    ? (localized.split("/").pop() ?? localized)
    : localized;
}

export function sortByManualOrder<T extends { id: string }>(items: T[], manualOrder: string[]): T[] {
  if (manualOrder.length === 0) return items;
  const rankMap = new Map<string, number>();
  manualOrder.forEach((id, idx) => rankMap.set(id, idx));
  return [...items].sort((a, b) => {
    const ra = rankMap.get(a.id);
    const rb = rankMap.get(b.id);
    if (ra !== undefined && rb !== undefined) return ra - rb;
    if (ra !== undefined) return -1;
    if (rb !== undefined) return 1;
    return 0;
  });
}

export function sortFolderSiblings(
  siblings: Folder[],
  sortMode: FolderSortMode,
  manualOrder: string[],
  lang: ResolvedLanguage,
): Folder[] {
  const rankMap = new Map<string, number>();
  manualOrder.forEach((id, idx) => rankMap.set(id, idx));
  const compareDefault = (a: Folder, b: Folder): number => {
    const roleDiff = FOLDER_ROLE_RANK[a.role] - FOLDER_ROLE_RANK[b.role];
    if (roleDiff !== 0) return roleDiff;
    const nameDiff = getFolderLeafLabel(a, lang).localeCompare(
      getFolderLeafLabel(b, lang),
      lang,
      { numeric: true, sensitivity: "base" },
    );
    if (nameDiff !== 0) return nameDiff;
    return a.id.localeCompare(b.id);
  };

  return [...siblings].sort((a, b) => {
    if (sortMode === "manual") {
      const ra = rankMap.get(a.id);
      const rb = rankMap.get(b.id);
      if (ra !== undefined && rb !== undefined && ra !== rb) return ra - rb;
      if (ra !== undefined && rb === undefined) return -1;
      if (ra === undefined && rb !== undefined) return 1;
      return compareDefault(a, b);
    }
    const roleDiff = FOLDER_ROLE_RANK[a.role] - FOLDER_ROLE_RANK[b.role];
    if (roleDiff !== 0) return roleDiff;
    if (sortMode === "name_desc") {
      const nameDiff = getFolderLeafLabel(b, lang).localeCompare(
        getFolderLeafLabel(a, lang),
        lang,
        { numeric: true, sensitivity: "base" },
      );
      return nameDiff !== 0 ? nameDiff : a.id.localeCompare(b.id);
    }
    if (sortMode === "unread_desc") {
      const unreadDiff = (b.unread_count || 0) - (a.unread_count || 0);
      if (unreadDiff !== 0) return unreadDiff;
    }
    return compareDefault(a, b);
  });
}

export function filterVisibleFolders(
  folders: Folder[],
  hiddenIds: Set<string>,
  query: string,
  lang: ResolvedLanguage,
): Folder[] {
  const visible = hiddenIds.size === 0 ? folders : folders.filter((f) => !hiddenIds.has(f.id));
  const needle = query.trim().toLowerCase();
  if (!needle) return visible;

  const byDisplay = new Map<string, Folder>();
  for (const f of visible) {
    byDisplay.set(f.display_name, f);
  }
  const keepIds = new Set<string>();
  for (const f of visible) {
    const localized = localizeFolderName(f.role, f.display_name, lang).toLowerCase();
    const raw = f.display_name.toLowerCase();
    if (localized.includes(needle) || raw.includes(needle)) {
      keepIds.add(f.id);
      // Keep ancestor nodes visible so tree hierarchy remains intelligible while filtering.
      if (f.role === "custom") {
        const parts = f.display_name.split("/");
        for (let i = parts.length - 1; i >= 1; i--) {
          const ancestor = byDisplay.get(parts.slice(0, i).join("/"));
          if (ancestor) keepIds.add(ancestor.id);
        }
      }
    }
  }
  return visible.filter((f) => keepIds.has(f.id));
}

export function buildFolderTreeRows(
  folders: Folder[],
  collapsedParents: Record<string, boolean>,
  lang: ResolvedLanguage,
  sortMode: FolderSortMode = "default",
  manualOrder: string[] = [],
): FolderRowNode[] {
  const displaySet = new Set(folders.map((f) => f.display_name));
  const childrenByParent = new Map<string, Folder[]>();

  const findParentKey = (fld: Folder): string => {
    if (fld.role !== "custom") return "";
    const parts = fld.display_name.split("/");
    for (let i = parts.length - 1; i >= 1; i--) {
      const candidate = parts.slice(0, i).join("/");
      if (displaySet.has(candidate)) return candidate;
    }
    return "";
  };

  for (const fld of folders) {
    const parentKey = findParentKey(fld);
    const list = childrenByParent.get(parentKey);
    if (list) list.push(fld);
    else childrenByParent.set(parentKey, [fld]);
  }

  const rows: FolderRowNode[] = [];
  const visit = (parentKey: string, depth: number) => {
    const rawChildren = childrenByParent.get(parentKey);
    if (!rawChildren || rawChildren.length === 0) return;
    const sorted = sortFolderSiblings(rawChildren, sortMode, manualOrder, lang);
    const siblingIds = sorted.map((f) => f.id);
    sorted.forEach((fld, siblingIndex) => {
      const directChildren = childrenByParent.get(fld.display_name);
      const hasChildren = Boolean(directChildren && directChildren.length > 0);
      rows.push({
        folder: fld,
        depth,
        leafLabel: getFolderLeafLabel(fld, lang),
        hasChildren,
        parentKey,
        siblingIds,
        siblingIndex,
      });
      if (hasChildren && !collapsedParents[`${fld.account_id}:${fld.display_name}`]) {
        visit(fld.display_name, depth + 1);
      }
    });
  };
  visit("", 0);
  return rows;
}

export function reorderFolderIds(
  siblingIds: string[],
  dragId: string,
  targetId: string,
  position: "before" | "after",
): string[] {
  if (dragId === targetId) return siblingIds;
  const fromIdx = siblingIds.indexOf(dragId);
  const targetIdx = siblingIds.indexOf(targetId);
  if (fromIdx < 0 || targetIdx < 0) return siblingIds;
  const next = siblingIds.filter((id) => id !== dragId);
  const adjustedTarget = next.indexOf(targetId);
  const insertAt = position === "before" ? adjustedTarget : adjustedTarget + 1;
  next.splice(insertAt, 0, dragId);
  return next;
}

export function moveFolderIdByOffset(
  siblingIds: string[],
  folderId: string,
  delta: -1 | 1,
): string[] {
  const idx = siblingIds.indexOf(folderId);
  const dest = idx + delta;
  if (idx < 0 || dest < 0 || dest >= siblingIds.length) return siblingIds;
  const next = [...siblingIds];
  [next[idx], next[dest]] = [next[dest], next[idx]];
  return next;
}

export function computeUpdatedAccountFolderOrder(
  folders: Folder[],
  prevManualOrder: string[],
  prevSortMode: FolderSortMode,
  nextSiblingIds: string[],
  lang: ResolvedLanguage,
): string[] {
  const fullOrder = buildFolderTreeRows(folders, {}, lang, prevSortMode, prevManualOrder).map(
    (r) => r.folder.id,
  );
  const siblingSet = new Set(nextSiblingIds);
  let cursor = 0;
  return fullOrder.map((id) => (siblingSet.has(id) ? nextSiblingIds[cursor++] : id));
}

export function Sidebar({
  railCollapsed,
  railWidth = 224,
  specialView,
  activeSpecialQueue = null,
  scheduledCount = 0,
  dueFollowupCount = 0,
  activeFollowupCount = 0,
  onSelectSpecialQueue,
  activeFolderId,
  suppressFolderHighlight = false,
  activeTabKind,
  activeAccountsSection,
  settingsActive = false,
  accounts,
  accountOrder = [],
  accountColors = {},
  accountStatuses = {},
  syncingAccounts = {},
  foldersByAccount,
  divergencesByFolder = {},
  hiddenFolderIds = {},
  draftCountsByAccount = {},
  folderSortMode = "default",
  folderManualOrders = {},
  collapsedAccounts: controlledCollapsedAccounts,
  collapsedParents: controlledCollapsedParents,
  viewsCollapsed: controlledViewsCollapsed,
  labelsCollapsed: controlledLabelsCollapsed,
  footerExpanded: controlledFooterExpanded,
  labels,
  labelOrder = [],
  pinnedItems = [],
  shortcutScheme,
  strokeW,
  draggingPayload,
  mcpStatus = null,
  mcpActive = false,
  onOpenMcpTab,
  routineSync = null,
  onOpenSyncStatus,
  onToggleCollapse,
  onChangeRailWidth,
  onToggleViewsCollapsed,
  onToggleLabelsCollapsed,
  onToggleFooterExpanded,
  onToggleAccountCollapsed,
  onToggleParentCollapsed,
  onSelectSpecialView,
  onSelectFolder,
  onJumpToLabel,
  onOpenSingletonTab,
  onOpenSettings,
  onOpenFolderContextMenu,
  onOpenAccountContextMenu,
  onOpenLabelContextMenu,
  onRequestCreateFolder,
  onSyncAccount,
  onDropMessagesToFolder,
  onChangeFolderSortMode,
  onReorderAccountFolders,
  onResetAccountFolderOrder,
  onReorderLabels,
  onTogglePinItem,
}: SidebarProps) {
  const [dropFolderId, setDropFolderId] = useState<string | null>(null);
  const [draggingFolder, setDraggingFolder] = useState<{
    accountId: string;
    folderId: string;
    parentKey: string;
    siblingIds: string[];
  } | null>(null);
  const [folderDropHint, setFolderDropHint] = useState<{
    folderId: string;
    position: "before" | "after";
  } | null>(null);
  const [draggingLabelId, setDraggingLabelId] = useState<string | null>(null);
  const [labelDropHint, setLabelDropHint] = useState<{
    labelId: string;
    position: "before" | "after";
  } | null>(null);
  const [sortMenu, setSortMenu] = useState<{ accountId: string; x: number; y: number } | null>(null);
  const sortMenuRef = useRef<HTMLDivElement | null>(null);
  const [viewMenu, setViewMenu] = useState<{ viewId: QuickViewId; x: number; y: number } | null>(null);
  const viewMenuRef = useRef<HTMLDivElement | null>(null);
  const [folderFilter, setFolderFilter] = useState("");
  const [resizing, setResizing] = useState(false);
  const resizeCleanupRef = useRef<(() => void) | null>(null);

  // Uncontrolled fallbacks for isolated callers/tests that do not pass persistence props.
  const [localCollapsedParents, setLocalCollapsedParents] = useState<Record<string, boolean>>({});
  const [localCollapsedAccounts, setLocalCollapsedAccounts] = useState<Record<string, boolean>>({});
  const [localViewsCollapsed, setLocalViewsCollapsed] = useState(false);
  const [localLabelsCollapsed, setLocalLabelsCollapsed] = useState(false);
  const [localFooterExpanded, setLocalFooterExpanded] = useState(false);

  const collapsedParents = controlledCollapsedParents ?? localCollapsedParents;
  const collapsedAccounts = controlledCollapsedAccounts ?? localCollapsedAccounts;
  const viewsCollapsed = controlledViewsCollapsed ?? localViewsCollapsed;
  const labelsCollapsed = controlledLabelsCollapsed ?? localLabelsCollapsed;
  const footerExpanded = controlledFooterExpanded ?? localFooterExpanded;

  const toggleParent = (key: string) => {
    if (onToggleParentCollapsed) onToggleParentCollapsed(key);
    else setLocalCollapsedParents((prev) => ({ ...prev, [key]: !prev[key] }));
  };
  const toggleAccount = (accountId: string) => {
    if (onToggleAccountCollapsed) onToggleAccountCollapsed(accountId);
    else setLocalCollapsedAccounts((prev) => ({ ...prev, [accountId]: !prev[accountId] }));
  };
  const toggleViews = () => {
    if (onToggleViewsCollapsed) onToggleViewsCollapsed();
    else setLocalViewsCollapsed((v) => !v);
  };
  const toggleLabels = () => {
    if (onToggleLabelsCollapsed) onToggleLabelsCollapsed();
    else setLocalLabelsCollapsed((v) => !v);
  };
  const toggleFooter = () => {
    if (onToggleFooterExpanded) onToggleFooterExpanded();
    else setLocalFooterExpanded((v) => !v);
  };

  const { lang, t } = useI18n();
  const dismissSortMenu = useCallback(() => setSortMenu(null), []);
  const sortMenuPos = useClampedMenuPosition(sortMenu?.x, sortMenu?.y, sortMenuRef, dismissSortMenu);
  const dismissViewMenu = useCallback(() => setViewMenu(null), []);
  const viewMenuPos = useClampedMenuPosition(viewMenu?.x, viewMenu?.y, viewMenuRef, dismissViewMenu);

  useEffect(() => {
    if (!sortMenu && !viewMenu) return;
    const onOutside = (e: MouseEvent) => {
      const target = e.target as Node;
      if (sortMenu && sortMenuRef.current && sortMenuRef.current.contains(target)) return;
      if (viewMenu && viewMenuRef.current && viewMenuRef.current.contains(target)) return;
      dismissSortMenu();
      dismissViewMenu();
    };
    const onBlur = () => {
      dismissSortMenu();
      dismissViewMenu();
    };
    const onScrollCapture = (e: Event) => {
      if (e.target instanceof Element && e.target.closest(".rf-popover-menu")) return;
      dismissSortMenu();
      dismissViewMenu();
    };
    window.addEventListener("mousedown", onOutside, true);
    window.addEventListener("blur", onBlur);
    window.addEventListener("resize", onBlur);
    window.addEventListener("scroll", onScrollCapture, true);
    return () => {
      window.removeEventListener("mousedown", onOutside, true);
      window.removeEventListener("blur", onBlur);
      window.removeEventListener("resize", onBlur);
      window.removeEventListener("scroll", onScrollCapture, true);
    };
  }, [sortMenu, viewMenu, dismissSortMenu, dismissViewMenu]);

  useEffect(() => () => resizeCleanupRef.current?.(), []);

  useEffect(() => {
    const clearDrop = () => {
      setDropFolderId(null);
      setDraggingFolder(null);
      setFolderDropHint(null);
      setDraggingLabelId(null);
      setLabelDropHint(null);
    };
    window.addEventListener("dragend", clearDrop);
    window.addEventListener("drop", clearDrop);
    return () => {
      window.removeEventListener("dragend", clearDrop);
      window.removeEventListener("drop", clearDrop);
    };
  }, []);

  const orderedAccounts = useMemo(
    () => sortByManualOrder(accounts, accountOrder),
    [accounts, accountOrder],
  );
  const orderedLabels = useMemo(() => sortByManualOrder(labels, labelOrder), [labels, labelOrder]);

  const totalFolders = useMemo(
    () => Object.values(foldersByAccount).reduce((sum, list) => sum + list.length, 0),
    [foldersByAccount],
  );
  const showFolderFilter = !railCollapsed && totalFolders >= 12;

  const unifiedInboxUnread = useMemo(() => {
    let sum = 0;
    for (const list of Object.values(foldersByAccount)) {
      for (const f of list) {
        if (f.role === "inbox") sum += f.unread_count || 0;
      }
    }
    return sum;
  }, [foldersByAccount]);

  const totalUnread = useMemo(() => {
    let sum = 0;
    for (const list of Object.values(foldersByAccount)) {
      for (const f of list) {
        if (f.role === "trash" || f.role === "junk" || f.role === "drafts") continue;
        sum += f.unread_count || 0;
      }
    }
    return sum;
  }, [foldersByAccount]);

  const viewLabel = (id: QuickViewId): string => {
    switch (id) {
      case "unified_inbox":
        return t("sidebar.unifiedInbox");
      case "all":
        return t("sidebar.allMail");
      case "unread":
        return t("sidebar.unreadMail");
      case "starred":
        return t("sidebar.starredMail");
      case "has_attachment":
        return t("sidebar.withAttachment");
      case "today":
        return t("sidebar.todayMail");
    }
  };

  const resolvedPinned = useMemo(() => {
    const acctMap = new Map(accounts.map((a) => [a.id, a]));
    const lblMap = new Map(orderedLabels.map((l) => [l.id, l]));
    const out: Array<
      | { key: string; kind: "view"; id: QuickViewId; label: string }
      | { key: string; kind: "folder"; account: Account; folder: Folder; label: string }
      | { key: string; kind: "label"; labelObj: LabelWithCounts }
    > = [];
    for (const item of pinnedItems) {
      if (item.kind === "view") {
        out.push({ key: `view:${item.id}`, kind: "view", id: item.id, label: viewLabel(item.id) });
      } else if (item.kind === "folder") {
        const acct = acctMap.get(item.accountId);
        const hiddenSet = hiddenFolderIds[item.accountId] ?? [];
        if (hiddenSet.includes(item.folderId)) continue;
        const fld = (foldersByAccount[item.accountId] ?? []).find((f) => f.id === item.folderId);
        if (acct && fld) {
          out.push({
            key: `folder:${acct.id}:${fld.id}`,
            kind: "folder",
            account: acct,
            folder: fld,
            label: getFolderLeafLabel(fld, lang),
          });
        }
      } else if (item.kind === "label") {
        const lbl = lblMap.get(item.labelId) ?? orderedLabels.find((l) => l.name === item.labelName);
        if (lbl) out.push({ key: `label:${lbl.id}`, kind: "label", labelObj: lbl });
      }
    }
    return out;
  }, [pinnedItems, accounts, foldersByAccount, hiddenFolderIds, orderedLabels, lang, t]);

  const formatAccountStatusTip = (acct: Account): string => {
    const st = accountStatuses[acct.id];
    const isSyncing = Boolean(syncingAccounts[acct.id] || st?.state === "syncing");
    const effective = isSyncing ? "syncing" : (st?.state ?? "offline");
    const label =
      effective === "connected"
        ? t("sidebar.accountStatusConnected")
        : effective === "syncing"
          ? t("sidebar.accountStatusSyncing")
          : effective === "polling"
            ? t("sidebar.accountStatusPolling")
            : effective === "auth_error"
              ? t("sidebar.accountStatusAuthError")
              : effective === "error"
                ? t("sidebar.accountStatusError")
                : t("sidebar.accountStatusOffline");
    const syncTime = st?.last_sync_ts
      ? t("sidebar.accountStatusLastSync", {
          time: new Date(st.last_sync_ts * 1000).toLocaleTimeString(lang, {
            hour: "2-digit",
            minute: "2-digit",
          }),
        })
      : t("sidebar.accountStatusNeverSynced");
    return st?.last_error ? `${label} · ${syncTime}\n${st.last_error}` : `${label} · ${syncTime}`;
  };

  const startResize = (e: React.MouseEvent<HTMLDivElement>) => {
    if (e.button !== 0 || !onChangeRailWidth || railCollapsed) return;
    e.preventDefault();
    resizeCleanupRef.current?.();
    const startX = e.clientX;
    const startWidth = railWidth;
    setResizing(true);
    const onMove = (mv: MouseEvent) => {
      onChangeRailWidth(Math.max(180, Math.min(420, Math.round(startWidth + mv.clientX - startX))));
    };
    const cleanup = () => {
      setResizing(false);
      window.removeEventListener("mousemove", onMove);
      window.removeEventListener("mouseup", cleanup);
      window.removeEventListener("blur", cleanup);
      if (resizeCleanupRef.current === cleanup) resizeCleanupRef.current = null;
    };
    resizeCleanupRef.current = cleanup;
    window.addEventListener("mousemove", onMove);
    window.addEventListener("mouseup", cleanup);
    window.addEventListener("blur", cleanup);
  };

  const quickViews: QuickViewId[] = ["unified_inbox", "all", "unread", "starred", "has_attachment", "today"];
  const railRef = useRef<HTMLElement | null>(null);
  const railScrollRef = useRef<HTMLDivElement | null>(null);
  const railGlideRef = useRef<HTMLDivElement | null>(null);
  const activeNavKey = suppressFolderHighlight
    ? null
    : activeSpecialQueue
      ? `queue:${activeSpecialQueue}`
      : specialView
        ? `view:${specialView}`
        : activeFolderId
          ? `folder:${activeFolderId}`
          : activeTabKind ?? null;
  useVerticalRowGlide(railScrollRef, railGlideRef, ".rf-nav-item.active", activeNavKey, !railCollapsed);

  return (
    <>
      <aside
        ref={railRef}
        className={`rf-rail${railCollapsed ? " collapsed" : ""}`}
        style={!railCollapsed ? { width: railWidth } : undefined}
        aria-label={t("sidebar.navAria")}
      >
        <div ref={railScrollRef} className="rf-rail-scroll">
          <div ref={railGlideRef} className="rf-rail-glide" aria-hidden="true" />
          {/* Views heading */}
          <div className="rf-rail-section-title" style={{ paddingTop: 2 }}>
            {!railCollapsed && (
              <button
                type="button"
                className="rf-rail-acct-toggle"
                aria-expanded={!viewsCollapsed}
                onClick={toggleViews}
              >
                {viewsCollapsed ? <ChevronRight size={11} /> : <ChevronDown size={11} />}
                <span>{t("sidebar.viewsHeading")}</span>
              </button>
            )}
            <button
              type="button"
              className="rf-icon-btn"
              style={{ width: 22, height: 22 }}
              onClick={onToggleCollapse}
              aria-label={railCollapsed ? t("sidebar.expandAria") : t("sidebar.collapseAria")}
              title={railCollapsed ? t("sidebar.expandAria") : t("sidebar.collapseAria")}
            >
              {railCollapsed ? <ChevronRight size={13} /> : <ChevronLeft size={13} />}
            </button>
          </div>

          {(!viewsCollapsed || railCollapsed) &&
            quickViews.map((vid) => {
              const isActive = !suppressFolderHighlight && !activeSpecialQueue && specialView === vid;
              const badge =
                vid === "unified_inbox"
                  ? unifiedInboxUnread
                  : vid === "unread"
                    ? totalUnread
                    : 0;
              return (
                <button
                  key={vid}
                  type="button"
                  className={`rf-nav-item${isActive ? " active" : ""}`}
                  aria-current={isActive ? "page" : undefined}
                  onClick={() => onSelectSpecialView(vid)}
                  onContextMenu={(e) => {
                    if (!onTogglePinItem || railCollapsed) return;
                    e.preventDefault();
                    e.stopPropagation();
                    dismissSortMenu();
                    setViewMenu({ viewId: vid, x: e.clientX, y: e.clientY });
                  }}
                  title={badge > 0 ? `${viewLabel(vid)} (${badge})` : viewLabel(vid)}
                >
                  <span className="rf-nav-left">
                    {viewIcon(vid, strokeW)}
                    {!railCollapsed && <span className="rf-nav-label">{viewLabel(vid)}</span>}
                  </span>
                  {!railCollapsed && badge > 0 && (
                    <span className="rf-badge-count">
                      <RollingNumber value={badge} />
                    </span>
                  )}
                  {railCollapsed && badge > 0 && <span className="rf-collapsed-dot" />}
                </button>
              );
            })}

          {(!viewsCollapsed || railCollapsed) &&
            onSelectSpecialQueue &&
            (scheduledCount > 0 || activeSpecialQueue === "scheduled") && (
              <button
                type="button"
                className={`rf-nav-item${activeSpecialQueue === "scheduled" ? " active" : ""}`}
                aria-current={activeSpecialQueue === "scheduled" ? "page" : undefined}
                data-testid="sidebar-scheduled-entry"
                onClick={() => onSelectSpecialQueue("scheduled")}
                title={
                  scheduledCount > 0
                    ? `${t("sidebar.scheduledQueue")} (${scheduledCount})`
                    : t("sidebar.scheduledQueue")
                }
              >
                <span className="rf-nav-left">
                  <Clock size={14} strokeWidth={strokeW} />
                  {!railCollapsed && <span className="rf-nav-label">{t("sidebar.scheduledQueue")}</span>}
                </span>
                {!railCollapsed && scheduledCount > 0 && (
                  <span className="rf-badge-count">
                    <RollingNumber value={scheduledCount} />
                  </span>
                )}
                {railCollapsed && scheduledCount > 0 && <span className="rf-collapsed-dot" />}
              </button>
            )}

          {(!viewsCollapsed || railCollapsed) &&
            onSelectSpecialQueue &&
            (activeFollowupCount > 0 || activeSpecialQueue === "followups") && (
              <button
                type="button"
                className={`rf-nav-item${activeSpecialQueue === "followups" ? " active" : ""}`}
                aria-current={activeSpecialQueue === "followups" ? "page" : undefined}
                data-testid="sidebar-followups-entry"
                onClick={() => onSelectSpecialQueue("followups")}
                title={
                  activeFollowupCount > 0
                    ? `${t("sidebar.followupsQueue")} (${dueFollowupCount > 0 ? dueFollowupCount : activeFollowupCount})`
                    : t("sidebar.followupsQueue")
                }
              >
                <span className="rf-nav-left">
                  <Bell size={14} strokeWidth={strokeW} />
                  {!railCollapsed && <span className="rf-nav-label">{t("sidebar.followupsQueue")}</span>}
                </span>
                {!railCollapsed && activeFollowupCount > 0 && (
                  <span className={`rf-badge-count${dueFollowupCount > 0 ? " is-accent" : ""}`}>
                    <RollingNumber value={dueFollowupCount > 0 ? dueFollowupCount : activeFollowupCount} />
                  </span>
                )}
                {railCollapsed && activeFollowupCount > 0 && (
                  <span className={`rf-collapsed-dot${dueFollowupCount > 0 ? " is-accent" : ""}`} />
                )}
              </button>
            )}

          {/* Pinned / Favorites section — rendered only when non-empty */}
          {!railCollapsed && resolvedPinned.length > 0 && (
            <div style={{ marginTop: 4 }}>
              <div className="rf-rail-section-title">
                <span style={{ display: "inline-flex", alignItems: "center", gap: 4 }}>
                  <Pin size={10} />
                  <span>{t("sidebar.pinnedHeading")}</span>
                </span>
              </div>
              {resolvedPinned.map((pin) => {
                if (pin.kind === "view") {
                  const isActive = specialView === pin.id;
                  return (
                    <button
                      key={pin.key}
                      type="button"
                      className={`rf-nav-item${isActive ? " active" : ""}`}
                      onClick={() => onSelectSpecialView(pin.id)}
                      onContextMenu={(e) => {
                        if (!onTogglePinItem) return;
                        e.preventDefault();
                        e.stopPropagation();
                        dismissSortMenu();
                        setViewMenu({ viewId: pin.id, x: e.clientX, y: e.clientY });
                      }}
                      title={pin.label}
                    >
                      <span className="rf-nav-left">
                        {viewIcon(pin.id, strokeW)}
                        <span className="rf-nav-label">{pin.label}</span>
                      </span>
                    </button>
                  );
                }
                if (pin.kind === "folder") {
                  const isActive =
                    !suppressFolderHighlight &&
                    !activeSpecialQueue &&
                    !specialView &&
                    activeFolderId === pin.folder.id;
                  const count =
                    pin.folder.role === "drafts"
                      ? (draftCountsByAccount[pin.account.id] ?? 0)
                      : pin.folder.unread_count;
                  return (
                    <button
                      key={pin.key}
                      type="button"
                      className={`rf-nav-item${isActive ? " active" : ""}`}
                      onClick={() => onSelectFolder(pin.account.id, pin.folder.id)}
                      onContextMenu={(e) => {
                        e.preventDefault();
                        e.stopPropagation();
                        onOpenFolderContextMenu(pin.account, pin.folder, e.clientX, e.clientY);
                      }}
                      title={`${pin.account.display_name} / ${pin.label}`}
                    >
                      <span className="rf-nav-left">
                        {roleIcon(pin.folder.role, strokeW)}
                        <span className="rf-nav-label">{pin.label}</span>
                      </span>
                      {count > 0 && (
                        <span className="rf-badge-count">
                          <RollingNumber value={count} />
                        </span>
                      )}
                    </button>
                  );
                }
                const isActive = specialView === `label:${pin.labelObj.name}`;
                return (
                  <button
                    key={pin.key}
                    type="button"
                    className={`rf-nav-item${isActive ? " active" : ""}`}
                    onClick={() => onJumpToLabel(pin.labelObj.name)}
                    onContextMenu={(e) => {
                      if (!onOpenLabelContextMenu) return;
                      e.preventDefault();
                      e.stopPropagation();
                      onOpenLabelContextMenu(pin.labelObj, e.clientX, e.clientY);
                    }}
                    title={pin.labelObj.name}
                  >
                    <span className="rf-nav-left">
                      <span className="rf-label-dot" style={{ background: pin.labelObj.color }} />
                      <span className="rf-nav-label">{pin.labelObj.name}</span>
                    </span>
                    {pin.labelObj.total_count > 0 && (
                      <span className="rf-badge-count">
                        {pin.labelObj.unread_count > 0
                          ? `${pin.labelObj.unread_count}/${pin.labelObj.total_count}`
                          : pin.labelObj.total_count}
                      </span>
                    )}
                  </button>
                );
              })}
            </div>
          )}

          {/* Lightweight on-demand folder filter (only when expanded & >= 12 folders) */}
          {showFolderFilter && (
            <div className="rf-rail-filter-wrap">
              <Search size={11} />
              <input
                type="text"
                className="rf-rail-filter-input"
                value={folderFilter}
                onChange={(e) => setFolderFilter(e.target.value)}
                placeholder={t("sidebar.filterFoldersPlaceholder")}
                aria-label={t("sidebar.filterFoldersPlaceholder")}
              />
              {folderFilter && (
                <button
                  type="button"
                  className="rf-icon-btn"
                  style={{ width: 16, height: 16 }}
                  aria-label={t("sidebar.filterFoldersClear")}
                  onClick={() => setFolderFilter("")}
                >
                  <X size={10} />
                </button>
              )}
            </div>
          )}

          {/* Accounts + Folders */}
          {orderedAccounts.map((acct, acctIdx) => {
            const rawFolders = foldersByAccount[acct.id] ?? [];
            const hiddenSet = new Set(hiddenFolderIds[acct.id] ?? []);
            const activeFilter = showFolderFilter ? folderFilter : "";
            const folders = filterVisibleFolders(rawFolders, hiddenSet, activeFilter, lang);
            const manualOrder = folderManualOrders[acct.id] ?? [];
            const effectiveCollapsedParents = activeFilter.trim() ? {} : collapsedParents;
            const treeRows = buildFolderTreeRows(
              folders,
              effectiveCollapsedParents,
              lang,
              folderSortMode,
              manualOrder,
            );
            const acctCollapsed = !railCollapsed && Boolean(collapsedAccounts[acct.id]) && !activeFilter.trim();
            const acctUnread = rawFolders.reduce((sum, f) => {
              if (f.role === "trash" || f.role === "junk" || f.role === "drafts") return sum;
              return sum + (f.unread_count || 0);
            }, 0);
            const acctColor = accountColors[acct.id];
            const acctStatusState = syncingAccounts[acct.id]
              ? "syncing"
              : (accountStatuses[acct.id]?.state ?? "offline");
            const isSyncingAcct = Boolean(syncingAccounts[acct.id] || acctStatusState === "syncing");

            return (
              <div key={acct.id} style={{ marginTop: 6 }}>
                {railCollapsed ? (
                  acctIdx > 0 && <div className="rf-rail-sep" title={acct.display_name || acct.email} />
                ) : (
                  <div
                    className="rf-rail-section-title"
                    onContextMenu={(e) => {
                      if (!onOpenAccountContextMenu) return;
                      e.preventDefault();
                      e.stopPropagation();
                      onOpenAccountContextMenu(acct, e.clientX, e.clientY);
                    }}
                  >
                    <button
                      type="button"
                      className="rf-rail-acct-toggle"
                      aria-expanded={!acctCollapsed}
                      onClick={() => toggleAccount(acct.id)}
                      title={acct.email}
                    >
                      {acctCollapsed ? <ChevronRight size={11} /> : <ChevronDown size={11} />}
                      {acctColor && (
                        <span className="rf-rail-acct-dot" style={{ background: acctColor }} />
                      )}
                      <ProviderLogo
                        imapHost={acct.imap_host}
                        kind={acct.kind}
                        size={16}
                        decorative
                        className="rf-rail-acct-logo"
                      />
                      <span className="rf-nav-label">
                        {acct.kind === "local_archive" ? acct.display_name : acct.email}
                      </span>
                    </button>
                    <div style={{ display: "inline-flex", alignItems: "center", gap: 3, flexShrink: 0 }}>
                      {acctCollapsed && acctUnread > 0 && (
                        <span className="rf-badge-count">{acctUnread}</span>
                      )}
                      {acct.kind === "imap" && (
                        <span
                          className={`rf-conn-dot ${acctStatusState}`}
                          title={formatAccountStatusTip(acct)}
                          aria-label={formatAccountStatusTip(acct)}
                        />
                      )}
                      {acct.kind === "local_archive" && (
                        <span className="rf-badge-tag">{t("sidebar.archiveBadge")}</span>
                      )}
                      {acct.kind === "imap" && onSyncAccount && (
                        <button
                          type="button"
                          className={`rf-icon-btn rf-rail-hover-btn${isSyncingAcct ? " always-visible" : ""}`}
                          style={{ width: 20, height: 20 }}
                          disabled={isSyncingAcct}
                          onClick={(e) => {
                            e.stopPropagation();
                            onSyncAccount(acct.id);
                          }}
                          aria-label={t("sidebar.syncAccountAria", { account: acct.display_name })}
                          title={t("sidebar.syncAccountTitle")}
                        >
                          <RefreshCw size={11} className={isSyncingAcct ? "spin" : undefined} />
                        </button>
                      )}
                      {onChangeFolderSortMode && (
                        <button
                          type="button"
                          className="rf-icon-btn"
                          style={{ width: 20, height: 20 }}
                          onClick={(e) => {
                            e.stopPropagation();
                            const rect = e.currentTarget.getBoundingClientRect();
                            setSortMenu((prev) =>
                              prev?.accountId === acct.id
                                ? null
                                : { accountId: acct.id, x: rect.left, y: rect.bottom + 4 },
                            );
                          }}
                          aria-label={t("sidebar.sortFoldersAria", { account: acct.display_name })}
                          aria-haspopup="menu"
                          aria-expanded={sortMenu?.accountId === acct.id}
                          title={t("sidebar.sortFoldersTitle")}
                        >
                          <ArrowUpDown size={11} />
                        </button>
                      )}
                      <button
                        type="button"
                        className="rf-icon-btn"
                        style={{ width: 20, height: 20 }}
                        onClick={() => onRequestCreateFolder(acct.id, null)}
                        aria-label={t("sidebar.newFolderAria", { account: acct.display_name })}
                        title={t("sidebar.newFolderTitle")}
                      >
                        <Plus size={12} />
                      </button>
                    </div>
                  </div>
                )}

                {!acctCollapsed && activeFilter.trim() && treeRows.length === 0 && (
                  <div className="rf-rail-empty-note">{t("sidebar.noMatchingFolders")}</div>
                )}

                {!acctCollapsed &&
                  treeRows.map(({ folder: fld, depth, leafLabel, hasChildren, parentKey, siblingIds }) => {
                    const isCurrent =
                      !suppressFolderHighlight &&
                      !activeSpecialQueue &&
                      !specialView &&
                      activeFolderId === fld.id;
                    const displayCount =
                      fld.role === "drafts"
                        ? (draftCountsByAccount[acct.id] ?? 0)
                        : fld.unread_count;
                    const dragFolderIds = draggingPayload?.folderIds;
                    const sameOnlyFolder = dragFolderIds
                      ? dragFolderIds.length === 1 && dragFolderIds[0] === fld.id
                      : draggingPayload?.folderId === fld.id;
                    const canDropMail = Boolean(
                      !draggingFolder &&
                        !draggingLabelId &&
                        draggingPayload &&
                        draggingPayload.accountId === acct.id &&
                        !sameOnlyFolder &&
                        fld.role !== "drafts",
                    );
                    const canDropFolder = Boolean(
                      onReorderAccountFolders &&
                        draggingFolder &&
                        draggingFolder.accountId === acct.id &&
                        draggingFolder.parentKey === parentKey &&
                        draggingFolder.folderId !== fld.id,
                    );
                    const isDropTarget = canDropMail && dropFolderId === fld.id;
                    const isDraggingSelf = draggingFolder?.folderId === fld.id;
                    const dropHintPos =
                      canDropFolder && folderDropHint?.folderId === fld.id
                        ? folderDropHint.position
                        : null;
                    const collapseKey = `${acct.id}:${fld.display_name}`;
                    const isParentCollapsed = Boolean(collapsedParents[collapseKey]);
                    const itemClasses = [
                      "rf-nav-item",
                      isCurrent ? "active" : "",
                      isDropTarget ? "drop-target" : "",
                      isDraggingSelf ? "dragging-folder" : "",
                      dropHintPos === "before" ? "drop-before" : "",
                      dropHintPos === "after" ? "drop-after" : "",
                    ]
                      .filter(Boolean)
                      .join(" ");

                    const divergence = divergencesByFolder[fld.id];
                    const baseRowTitle =
                      fld.role === "drafts"
                        ? t("sidebar.draftCountTitle", {
                            account: acct.display_name,
                            folder: leafLabel,
                            count: displayCount,
                          })
                        : displayCount > 0
                          ? `${acct.display_name} / ${leafLabel} (${displayCount})`
                          : `${acct.display_name} / ${leafLabel}`;
                    const rowTitle = divergence
                      ? `${baseRowTitle} · ${t("divergence.sidebarTooltip", { count: divergence.missing_count })}`
                      : baseRowTitle;
                    const dragProps = {
                      draggable: Boolean(onReorderAccountFolders && !railCollapsed && !draggingPayload),
                      onDragStart: (e: React.DragEvent<HTMLElement>) => {
                        if (!onReorderAccountFolders || railCollapsed || draggingPayload) return;
                        e.dataTransfer.setData(FOLDER_DRAG_MIME, fld.id);
                        e.dataTransfer.effectAllowed = "move";
                        setDraggingFolder({
                          accountId: acct.id,
                          folderId: fld.id,
                          parentKey,
                          siblingIds,
                        });
                      },
                      onDragEnd: () => {
                        setDraggingFolder(null);
                        setFolderDropHint(null);
                      },
                      onContextMenu: (e: React.MouseEvent<HTMLElement>) => {
                        e.preventDefault();
                        e.stopPropagation();
                        onOpenFolderContextMenu(acct, fld, e.clientX, e.clientY);
                      },
                      onDragOver: (e: React.DragEvent<HTMLElement>) => {
                        if (canDropFolder) {
                          e.preventDefault();
                          e.dataTransfer.dropEffect = "move";
                          const rect = e.currentTarget.getBoundingClientRect();
                          const position: "before" | "after" =
                            e.clientY - rect.top < rect.height / 2 ? "before" : "after";
                          if (
                            folderDropHint?.folderId !== fld.id ||
                            folderDropHint.position !== position
                          ) {
                            setFolderDropHint({ folderId: fld.id, position });
                          }
                          return;
                        }
                        if (!canDropMail) return;
                        e.preventDefault();
                        e.dataTransfer.dropEffect = "move";
                        if (dropFolderId !== fld.id) setDropFolderId(fld.id);
                      },
                      onDragLeave: (e: React.DragEvent<HTMLElement>) => {
                        if (e.currentTarget.contains(e.relatedTarget as Node | null)) return;
                        if (dropFolderId === fld.id) setDropFolderId(null);
                        if (folderDropHint?.folderId === fld.id) setFolderDropHint(null);
                      },
                      onDrop: (e: React.DragEvent<HTMLElement>) => {
                        if (canDropFolder && draggingFolder && onReorderAccountFolders) {
                          e.preventDefault();
                          e.stopPropagation();
                          const rect = e.currentTarget.getBoundingClientRect();
                          const position: "before" | "after" =
                            folderDropHint?.folderId === fld.id
                              ? folderDropHint.position
                              : e.clientY - rect.top < rect.height / 2
                                ? "before"
                                : "after";
                          const nextSiblings = reorderFolderIds(
                            draggingFolder.siblingIds,
                            draggingFolder.folderId,
                            fld.id,
                            position,
                          );
                          const updatedOrder = computeUpdatedAccountFolderOrder(
                            rawFolders,
                            manualOrder,
                            folderSortMode,
                            nextSiblings,
                            lang,
                          );
                          setDraggingFolder(null);
                          setFolderDropHint(null);
                          onReorderAccountFolders(acct.id, updatedOrder);
                          return;
                        }
                        if (!canDropMail || !draggingPayload) return;
                        e.preventDefault();
                        setDropFolderId(null);
                        animateFolderAbsorb(e.currentTarget);
                        onDropMessagesToFolder(draggingPayload.ids, fld.id);
                      },
                    };

                    if (!railCollapsed && hasChildren) {
                      return (
                        <div
                          key={fld.id}
                          className={`${itemClasses} rf-nav-item-split`}
                          data-folder-id={fld.id}
                          data-folder-role={fld.role}
                          data-account-id={acct.id}
                          style={depth > 0 ? { paddingLeft: 6 + depth * 12 } : { paddingLeft: 6 }}
                          {...dragProps}
                        >
                          <button
                            type="button"
                            className="rf-nav-chevron-btn"
                            aria-expanded={!isParentCollapsed}
                            aria-label={leafLabel}
                            onClick={(e) => {
                              e.stopPropagation();
                              toggleParent(collapseKey);
                            }}
                          >
                            {isParentCollapsed ? <ChevronRight size={11} /> : <ChevronDown size={11} />}
                          </button>
                          <button
                            type="button"
                            className="rf-nav-main-btn"
                            aria-current={isCurrent ? "page" : undefined}
                            onClick={() => onSelectFolder(acct.id, fld.id)}
                            title={rowTitle}
                          >
                            <span className="rf-nav-left">
                              {roleIcon(fld.role, strokeW)}
                              <span className="rf-nav-label">{leafLabel}</span>
                              {divergence && (
                                <span
                                  className="rf-divergence-dot"
                                  data-testid={`folder-divergence-dot-${fld.id}`}
                                  title={t("divergence.sidebarTooltip", { count: divergence.missing_count })}
                                  aria-label={t("divergence.sidebarTooltip", { count: divergence.missing_count })}
                                />
                              )}
                            </span>
                            {displayCount > 0 && (
                              <span className="rf-badge-count">
                                <RollingNumber value={displayCount} />
                              </span>
                            )}
                          </button>
                        </div>
                      );
                    }

                    return (
                      <button
                        key={fld.id}
                        type="button"
                        className={itemClasses}
                        data-folder-id={fld.id}
                        data-folder-role={fld.role}
                        data-account-id={acct.id}
                        style={!railCollapsed && depth > 0 ? { paddingLeft: 10 + depth * 12 } : undefined}
                        aria-current={isCurrent ? "page" : undefined}
                        aria-label={railCollapsed ? rowTitle : undefined}
                        {...dragProps}
                        onClick={() => onSelectFolder(acct.id, fld.id)}
                        title={rowTitle}
                      >
                        <span className="rf-nav-left">
                          {roleIcon(fld.role, strokeW)}
                          {!railCollapsed && <span className="rf-nav-label">{leafLabel}</span>}
                          {!railCollapsed && divergence && (
                            <span
                              className="rf-divergence-dot"
                              data-testid={`folder-divergence-dot-${fld.id}`}
                              title={t("divergence.sidebarTooltip", { count: divergence.missing_count })}
                              aria-label={t("divergence.sidebarTooltip", { count: divergence.missing_count })}
                            />
                          )}
                        </span>
                        {!railCollapsed && displayCount > 0 && (
                          <span className="rf-badge-count">
                            <RollingNumber value={displayCount} />
                          </span>
                        )}
                        {railCollapsed && divergence ? (
                          <span
                            className="rf-collapsed-dot rf-collapsed-dot-warn"
                            data-testid={`folder-divergence-dot-${fld.id}`}
                            title={t("divergence.sidebarTooltip", { count: divergence.missing_count })}
                          />
                        ) : (
                          railCollapsed && displayCount > 0 && <span className="rf-collapsed-dot" />
                        )}
                      </button>
                    );
                  })}
              </div>
            );
          })}

          {/* Colored Labels Group — collapsible & tightened when empty */}
          <div style={{ marginTop: orderedLabels.length === 0 ? 4 : 8 }}>
            <div
              className="rf-rail-section-title"
              style={orderedLabels.length === 0 ? { paddingTop: 6, paddingBottom: 2 } : undefined}
            >
              {!railCollapsed && (
                <button
                  type="button"
                  className="rf-rail-acct-toggle"
                  aria-expanded={!labelsCollapsed}
                  onClick={toggleLabels}
                >
                  {labelsCollapsed ? <ChevronRight size={11} /> : <ChevronDown size={11} />}
                  <span>{t("sidebar.labelsHeading")}</span>
                </button>
              )}
              <button
                type="button"
                className="rf-icon-btn"
                style={{ width: 22, height: 22 }}
                onClick={() => onOpenSingletonTab("filters_labels")}
                aria-label={t("sidebar.manageLabelsTitle")}
                title={t("sidebar.manageLabelsTitle")}
              >
                <Plus size={12} />
              </button>
            </div>
            {(!labelsCollapsed || railCollapsed) && orderedLabels.length === 0 && !railCollapsed && (
              <div className="rf-rail-empty-note">{t("sidebar.noLabels")}</div>
            )}
            {(!labelsCollapsed || railCollapsed) &&
              orderedLabels.map((lbl) => {
                const isDraggingLbl = draggingLabelId === lbl.id;
                const dropLblPos =
                  draggingLabelId &&
                  draggingLabelId !== lbl.id &&
                  labelDropHint?.labelId === lbl.id
                    ? labelDropHint.position
                    : null;
                const lblClasses = [
                  "rf-nav-item",
                  specialView === `label:${lbl.name}` ? "active" : "",
                  isDraggingLbl ? "dragging-folder" : "",
                  dropLblPos === "before" ? "drop-before" : "",
                  dropLblPos === "after" ? "drop-after" : "",
                ]
                  .filter(Boolean)
                  .join(" ");

                return (
                  <button
                    key={lbl.id}
                    type="button"
                    className={lblClasses}
                    aria-current={specialView === `label:${lbl.name}` ? "page" : undefined}
                    draggable={Boolean(onReorderLabels && !railCollapsed && !draggingPayload)}
                    onDragStart={(e) => {
                      if (!onReorderLabels || railCollapsed || draggingPayload) return;
                      e.dataTransfer.setData(LABEL_DRAG_MIME, lbl.id);
                      e.dataTransfer.effectAllowed = "move";
                      setDraggingLabelId(lbl.id);
                    }}
                    onDragEnd={() => {
                      setDraggingLabelId(null);
                      setLabelDropHint(null);
                    }}
                    onDragOver={(e) => {
                      if (!draggingLabelId || draggingLabelId === lbl.id || !onReorderLabels) return;
                      e.preventDefault();
                      e.dataTransfer.dropEffect = "move";
                      const rect = e.currentTarget.getBoundingClientRect();
                      const position: "before" | "after" =
                        e.clientY - rect.top < rect.height / 2 ? "before" : "after";
                      if (labelDropHint?.labelId !== lbl.id || labelDropHint.position !== position) {
                        setLabelDropHint({ labelId: lbl.id, position });
                      }
                    }}
                    onDragLeave={(e) => {
                      if (e.currentTarget.contains(e.relatedTarget as Node | null)) return;
                      if (labelDropHint?.labelId === lbl.id) setLabelDropHint(null);
                    }}
                    onDrop={(e) => {
                      if (!draggingLabelId || draggingLabelId === lbl.id || !onReorderLabels) return;
                      e.preventDefault();
                      e.stopPropagation();
                      const rect = e.currentTarget.getBoundingClientRect();
                      const position: "before" | "after" =
                        labelDropHint?.labelId === lbl.id
                          ? labelDropHint.position
                          : e.clientY - rect.top < rect.height / 2
                            ? "before"
                            : "after";
                      const currentIds = orderedLabels.map((x) => x.id);
                      const nextOrder = reorderFolderIds(currentIds, draggingLabelId, lbl.id, position);
                      setDraggingLabelId(null);
                      setLabelDropHint(null);
                      onReorderLabels(nextOrder);
                    }}
                    onClick={() => onJumpToLabel(lbl.name)}
                    onContextMenu={(e) => {
                      if (!onOpenLabelContextMenu) return;
                      e.preventDefault();
                      e.stopPropagation();
                      onOpenLabelContextMenu(lbl, e.clientX, e.clientY);
                    }}
                    title={t("sidebar.labelCountTitle", { name: lbl.name, count: lbl.total_count })}
                  >
                    <span className="rf-nav-left">
                      <span className="rf-label-dot" style={{ background: lbl.color }} />
                      {!railCollapsed && <span className="rf-nav-label">{lbl.name}</span>}
                    </span>
                    {!railCollapsed && lbl.total_count > 0 && (
                      <span className="rf-badge-count">
                        {lbl.unread_count > 0 ? `${lbl.unread_count}/${lbl.total_count}` : lbl.total_count}
                      </span>
                    )}
                  </button>
                );
              })}
          </div>
        </div>

        {/* Footer — pinned at bottom; single-row quiet icon bar by default, expandable to full labeled list */}
        <div className={`rf-rail-footer${footerExpanded && !railCollapsed ? " expanded" : ""}`}>
          {!railCollapsed && !footerExpanded ? (
            <div className="rf-rail-footer-bar">
              <button
                type="button"
                className={`rf-rail-icon-tool${activeTabKind === "attachments" ? " active" : ""}`}
                onClick={() => onOpenSingletonTab("attachments")}
                aria-label={t("sidebar.attachments")}
                title={t("sidebar.attachmentsTip")}
              >
                <Paperclip size={14} strokeWidth={strokeW} />
              </button>
              <button
                type="button"
                className={`rf-rail-icon-tool${activeTabKind === "contacts" ? " active" : ""}`}
                onClick={() => onOpenSingletonTab("contacts")}
                aria-label={t("sidebar.contacts")}
                title={t("sidebar.contactsTip")}
              >
                <Users size={14} strokeWidth={strokeW} />
              </button>
              <button
                type="button"
                className={`rf-rail-icon-tool${activeTabKind === "filters_labels" ? " active" : ""}`}
                onClick={() => onOpenSingletonTab("filters_labels")}
                aria-label={t("sidebar.filtersLabels")}
                title={t("sidebar.filtersLabelsTip")}
              >
                <Filter size={14} strokeWidth={strokeW} />
              </button>
              <button
                type="button"
                className={`rf-rail-icon-tool${activeTabKind === "accounts_archive" && activeAccountsSection === "accounts" ? " active" : ""}`}
                onClick={() => onOpenSingletonTab("accounts_archive", "accounts")}
                aria-label={t("sidebar.accounts")}
                title={t("sidebar.accountsTip")}
              >
                <Server size={14} strokeWidth={strokeW} />
              </button>
              <button
                type="button"
                className={`rf-rail-icon-tool${activeTabKind === "accounts_archive" && activeAccountsSection === "archive" ? " active" : ""}`}
                onClick={() => onOpenSingletonTab("accounts_archive", "archive")}
                aria-label={t("sidebar.importArchive")}
                title={t("sidebar.importArchiveTip")}
              >
                <FolderInput size={14} strokeWidth={strokeW} />
              </button>
              <button
                type="button"
                className={`rf-rail-icon-tool${settingsActive ? " active" : ""}`}
                onClick={() => onOpenSettings()}
                aria-label={t("sidebar.settings")}
                title={t("sidebar.settingsTip")}
              >
                <Settings size={14} strokeWidth={strokeW} />
              </button>
              <button
                type="button"
                className="rf-rail-icon-tool rf-rail-icon-expand"
                onClick={toggleFooter}
                aria-expanded={false}
                aria-label={t("sidebar.footerExpandAria")}
                title={t("sidebar.footerExpandTitle")}
              >
                <ChevronUp size={13} strokeWidth={strokeW} />
              </button>
            </div>
          ) : (
            <>
              <button
                type="button"
                className={`rf-nav-item${activeTabKind === "attachments" ? " active" : ""}`}
                onClick={() => onOpenSingletonTab("attachments")}
                aria-label={t("sidebar.attachments")}
                title={t("sidebar.attachmentsTip")}
              >
                <span className="rf-nav-left">
                  <Paperclip size={15} strokeWidth={strokeW} />
                  {!railCollapsed && <span className="rf-nav-label">{t("sidebar.attachments")}</span>}
                </span>
              </button>
              <button
                type="button"
                className={`rf-nav-item${activeTabKind === "contacts" ? " active" : ""}`}
                onClick={() => onOpenSingletonTab("contacts")}
                aria-label={t("sidebar.contacts")}
                title={t("sidebar.contactsTip")}
              >
                <span className="rf-nav-left">
                  <Users size={15} strokeWidth={strokeW} />
                  {!railCollapsed && <span className="rf-nav-label">{t("sidebar.contacts")}</span>}
                </span>
              </button>
              <button
                type="button"
                className={`rf-nav-item${activeTabKind === "filters_labels" ? " active" : ""}`}
                onClick={() => onOpenSingletonTab("filters_labels")}
                aria-label={t("sidebar.filtersLabels")}
                title={t("sidebar.filtersLabelsTip")}
              >
                <span className="rf-nav-left">
                  <Filter size={15} strokeWidth={strokeW} />
                  {!railCollapsed && <span className="rf-nav-label">{t("sidebar.filtersLabels")}</span>}
                </span>
              </button>
              <button
                type="button"
                className={`rf-nav-item${activeTabKind === "accounts_archive" && activeAccountsSection === "accounts" ? " active" : ""}`}
                onClick={() => onOpenSingletonTab("accounts_archive", "accounts")}
                aria-label={t("sidebar.accounts")}
                title={t("sidebar.accountsTip")}
              >
                <span className="rf-nav-left">
                  <Plus size={15} strokeWidth={strokeW} />
                  {!railCollapsed && <span className="rf-nav-label">{t("sidebar.accounts")}</span>}
                </span>
              </button>
              <button
                type="button"
                className={`rf-nav-item${activeTabKind === "accounts_archive" && activeAccountsSection === "archive" ? " active" : ""}`}
                onClick={() => onOpenSingletonTab("accounts_archive", "archive")}
                aria-label={t("sidebar.importArchive")}
                title={t("sidebar.importArchiveTip")}
              >
                <span className="rf-nav-left">
                  <FolderInput size={15} strokeWidth={strokeW} />
                  {!railCollapsed && <span className="rf-nav-label">{t("sidebar.importArchive")}</span>}
                </span>
              </button>
              <div className="rf-rail-footer-settings-row">
                <button
                  type="button"
                  className={`rf-nav-item${settingsActive ? " active" : ""}`}
                  style={{ flex: 1, marginBottom: 0 }}
                  onClick={() => onOpenSettings()}
                  aria-label={t("sidebar.settings")}
                  title={t("sidebar.settingsTip")}
                >
                  <span className="rf-nav-left">
                    <Settings size={15} strokeWidth={strokeW} />
                    {!railCollapsed && <span className="rf-nav-label">{t("sidebar.settings")}</span>}
                  </span>
                </button>
                {!railCollapsed && (
                  <button
                    type="button"
                    className="rf-icon-btn"
                    style={{ width: 24, height: 26, flexShrink: 0 }}
                    onClick={toggleFooter}
                    aria-expanded
                    aria-label={t("sidebar.footerCollapseAria")}
                    title={t("sidebar.footerCollapseTitle")}
                  >
                    <ChevronDown size={13} />
                  </button>
                )}
              </div>
              {!railCollapsed && (
                <div className="rf-rail-meta">
                  <div>{t("sidebar.footerTitle")}</div>
                  <div>{t("sidebar.footerShortcuts", { scheme: getSchemeLabel(shortcutScheme, lang) })}</div>
                </div>
              )}
            </>
          )}
          {(onOpenMcpTab || (!railCollapsed && routineSync)) && (
            <div className="rf-rail-status-row">
              {onOpenMcpTab ? (() => {
                const mcpMode = mcpStatus?.mcp_mode ?? "RO";
                const mcpRunning = mcpStatus ? mcpStatus.mcp_running : true;
                const isRw = mcpMode === "RW";
                const isAbnormal = !mcpRunning && mcpMode !== "OFF";
                const isOff = mcpMode === "OFF";
                const endpoint = mcpStatus?.mcp_endpoint ?? "127.0.0.1:47291";
                const label = isAbnormal ? "MCP · ERR" : `MCP · ${mcpMode}`;
                const toneClass = isAbnormal ? " err" : isRw ? " warn" : isOff ? " off" : "";
                return (
                  <button
                    type="button"
                    className={`rf-rail-mcp-btn${toneClass}${mcpActive ? " active" : ""}`}
                    onClick={onOpenMcpTab}
                    title={`${t("titlebar.mcpTooltip")} (${endpoint})`}
                    aria-label={`${label} (${endpoint})`}
                  >
                    <span
                      className={`rf-mcp-dot${isAbnormal ? " err" : isRw ? " rw" : isOff ? " off" : " ro"}`}
                      aria-hidden="true"
                    />
                    {!railCollapsed && <span className="mono">{label}</span>}
                  </button>
                );
              })() : (
                <span />
              )}
              {!railCollapsed && routineSync && (
                <button
                  type="button"
                  className={`rf-rail-sync-inline ${routineSync.kind}`}
                  role="status"
                  aria-live="polite"
                  title={routineSync.tooltip}
                  aria-label={routineSync.detail}
                  onClick={() => (onOpenSyncStatus ?? (() => onOpenSingletonTab("accounts_archive", "accounts")))()}
                >
                  {routineSync.kind === "syncing" ? (
                    <RefreshCw size={11} strokeWidth={strokeW} className="spin" aria-hidden="true" />
                  ) : (
                    <Check size={11} strokeWidth={strokeW} aria-hidden="true" />
                  )}
                  <span>{routineSync.shortLabel}</span>
                </button>
              )}
            </div>
          )}
        </div>

        {sortMenu && onChangeFolderSortMode && (
          <div
            ref={sortMenuRef}
            className="rf-popover-menu"
            role="menu"
            style={{ left: sortMenuPos.pos.left, top: sortMenuPos.pos.top }}
            onClick={(e) => e.stopPropagation()}
            onMouseDown={(e) => e.stopPropagation()}
            onKeyDown={sortMenuPos.handleMenuKeyDown}
          >
            {(
              [
                ["default", t("sidebar.folderSortDefault")],
                ["name_asc", t("sidebar.folderSortNameAsc")],
                ["name_desc", t("sidebar.folderSortNameDesc")],
                ["unread_desc", t("sidebar.folderSortUnreadDesc")],
                ["manual", t("sidebar.folderSortManual")],
              ] as Array<[FolderSortMode, string]>
            ).map(([mode, label]) => (
              <button
                key={mode}
                type="button"
                role="menuitem"
                className={`rf-popover-item${folderSortMode === mode ? " active" : ""}`}
                onClick={() => {
                  onChangeFolderSortMode(mode);
                  dismissSortMenu();
                }}
              >
                <span>{label}</span>
                {folderSortMode === mode && <Check size={12} />}
              </button>
            ))}
            {(folderSortMode !== "default" ||
              (folderManualOrders[sortMenu.accountId]?.length ?? 0) > 0) &&
              onResetAccountFolderOrder && (
                <>
                  <div className="rf-popover-sep" />
                  <button
                    type="button"
                    role="menuitem"
                    className="rf-popover-item"
                    onClick={() => {
                      const aid = sortMenu.accountId;
                      dismissSortMenu();
                      onResetAccountFolderOrder(aid);
                    }}
                  >
                    <span>{t("sidebar.folderSortReset")}</span>
                  </button>
                </>
              )}
          </div>
        )}
        {viewMenu && onTogglePinItem && (
          <div
            ref={viewMenuRef}
            className="rf-popover-menu"
            role="menu"
            style={{ left: viewMenuPos.pos.left, top: viewMenuPos.pos.top }}
            onClick={(e) => e.stopPropagation()}
            onMouseDown={(e) => e.stopPropagation()}
            onKeyDown={viewMenuPos.handleMenuKeyDown}
          >
            <button
              type="button"
              role="menuitem"
              className="rf-popover-item"
              onClick={() => {
                const vid = viewMenu.viewId;
                dismissViewMenu();
                onTogglePinItem({ kind: "view", id: vid });
              }}
            >
              <span>
                {pinnedItems.some((p) => p.kind === "view" && p.id === viewMenu.viewId)
                  ? t("ctx.unpinFromFavorites")
                  : t("ctx.pinToFavorites")}
              </span>
            </button>
          </div>
        )}
      </aside>
      {!railCollapsed && onChangeRailWidth && (
        <div
          className={`rf-rail-resizer${resizing ? " dragging" : ""}`}
          role="separator"
          aria-orientation="vertical"
          aria-label={t("sidebar.resizeAria")}
          aria-valuemin={180}
          aria-valuemax={420}
          aria-valuenow={railWidth}
          tabIndex={0}
          onMouseDown={startResize}
          onDoubleClick={() => onChangeRailWidth(224)}
          onKeyDown={(e) => {
            if (e.key === "ArrowLeft") {
              e.preventDefault();
              onChangeRailWidth(railWidth - 16);
            } else if (e.key === "ArrowRight") {
              e.preventDefault();
              onChangeRailWidth(railWidth + 16);
            }
          }}
        />
      )}
    </>
  );
}
