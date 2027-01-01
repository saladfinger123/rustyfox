import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  Archive,
  Clock,
  Copy,
  ExternalLink,
  Eye,
  Filter,
  FolderSearch,
  Mail,
  MailOpen,
  Paperclip,
  PenSquare,
  Reply,
  ReplyAll,
  Search,
  Tag,
  User,
  X,
} from "lucide-react";
import { toast } from "sonner";
import { api } from "../api";
import { acquireScrollLock, useAnimatedPresence } from "../hooks/useAnimatedPresence";
import { useI18n, type TranslateFn } from "../i18n";
import { useVerticalRowGlide } from "../motion/microInteractions";
import type {
  AccentMode,
  Account,
  AttachmentCenterItem,
  CommandPaletteFilterChip,
  CommandPaletteTab,
  Contact,
  DensityMode,
  LabelWithCounts,
  LanguagePreference,
  MessageHeader,
  PaneLayout,
  RecentPaletteItem,
  RenderedMessage,
  SearchMatchContext,
  SearchWarning,
  SettingsSection,
  ShortcutScheme,
  ThemePreference,
} from "../types";
import { formatShortDate, formatSize, getSchemeLabel } from "../utils/mail";
import { formatSearchWarningMessage, isHalfTypedSearchInput } from "../utils/searchUi";
import { AttachmentPreviewModal } from "./AttachmentPreviewModal";

const RECENT_ITEMS_KEY = "rf.recentPaletteItems";
const MAX_RECENT_ITEMS = 8;

export function readRecentPaletteItems(): RecentPaletteItem[] {
  try {
    const raw = localStorage.getItem(RECENT_ITEMS_KEY);
    if (!raw) return [];
    const parsed: unknown = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    return parsed.slice(0, MAX_RECENT_ITEMS) as RecentPaletteItem[];
  } catch {
    return [];
  }
}

export function recordRecentPaletteItem(item: RecentPaletteItem): void {
  try {
    const prev = readRecentPaletteItems();
    const keyOf = (it: RecentPaletteItem) =>
      it.kind === "mail" ? `m:${it.id}` : `a:${it.messageId}:${it.partIndex}`;
    const targetKey = keyOf(item);
    const next = [item, ...prev.filter((it) => keyOf(it) !== targetKey)].slice(0, MAX_RECENT_ITEMS);
    localStorage.setItem(RECENT_ITEMS_KEY, JSON.stringify(next));
  } catch {
    // Ignore storage quota errors
  }
}

function isoDateDaysAgo(days: number): string {
  const d = new Date();
  d.setDate(d.getDate() - days);
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
}

export function compilePaletteQuery(
  rawText: string,
  chips: CommandPaletteFilterChip[],
): { query: string; accountId: string | null } {
  const cleanedText = rawText.replace(/(?:^|\s)\/[^\s]*$/, "").trim();
  const tokens: string[] = [];
  let accountId: string | null = null;
  const hasInText = (re: RegExp) => re.test(cleanedText);
  for (const chip of chips) {
    switch (chip.kind) {
      case "unread":
        if (!hasInText(/(?:^|\s)is[:：]unread(?=\s|$)/i)) tokens.push("is:unread");
        break;
      case "starred":
        if (!hasInText(/(?:^|\s)is[:：](?:starred|flagged)(?=\s|$)/i)) tokens.push("is:starred");
        break;
      case "has_attachment":
        if (!hasInText(/(?:^|\s)has[:：]attachment(?=\s|$)/i)) tokens.push("has:attachment");
        break;
      case "account":
        accountId = chip.accountId;
        break;
      case "label":
        tokens.push(chip.name.includes(" ") ? `label:"${chip.name}"` : `label:${chip.name}`);
        break;
      case "range":
        if (chip.range === "today") {
          tokens.push(`after:${isoDateDaysAgo(0)}`);
        } else if (chip.range === "7d") {
          tokens.push("after:7d");
        } else {
          tokens.push("after:30d");
        }
        break;
    }
  }
  if (cleanedText) tokens.push(cleanedText);
  return { query: tokens.join(" ").trim(), accountId };
}

interface CommandItemDef {
  id: string;
  label: string;
  shortcut?: string;
  group: string;
  run: () => void;
}

type PaletteRow =
  | { key: string; group: string; kind: "recent_mail"; item: Extract<RecentPaletteItem, { kind: "mail" }> }
  | {
      key: string;
      group: string;
      kind: "recent_attach";
      item: Extract<RecentPaletteItem, { kind: "attachment" }>;
    }
  | { key: string; group: string; kind: "mail"; msg: MessageHeader }
  | { key: string; group: string; kind: "contact"; contact: Contact }
  | { key: string; group: string; kind: "attachment"; att: AttachmentCenterItem }
  | { key: string; group: string; kind: "command"; cmd: CommandItemDef };

type SlashMode = "root" | "account" | "label" | "range";

interface SlashOption {
  id: string;
  label: string;
  hint?: string;
  run: () => void;
}

const TAB_ORDER: CommandPaletteTab[] = ["all", "mail", "contacts", "attachments"];

function chipDisplayLabel(chip: CommandPaletteFilterChip, t: TranslateFn): string {
  switch (chip.kind) {
    case "unread":
      return t("cmdk.filterUnread");
    case "starred":
      return t("cmdk.filterStarred");
    case "has_attachment":
      return t("cmdk.filterHasAttachment");
    case "account":
      return t("cmdk.chipAccountPrefix", { name: chip.label });
    case "label":
      return t("cmdk.chipLabelPrefix", { name: chip.name });
    case "range":
      return chip.range === "today"
        ? t("cmdk.rangeToday")
        : chip.range === "7d"
          ? t("cmdk.range7d")
          : t("cmdk.range30d");
  }
}

function formatPreviewTime(ts: number): string {
  if (!ts) return "";
  const d = new Date(ts * 1000);
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

export interface CommandPaletteProps {
  open: boolean;
  onClose: () => void;
  languagePref?: LanguagePreference;
  themePref: ThemePreference;
  density: DensityMode;
  accent: AccentMode;
  layout: PaneLayout;
  shortcutScheme: ShortcutScheme;
  canViewRawSource?: boolean;
  canMoveSelection?: boolean;
  accounts?: Account[];
  labels?: LabelWithCounts[];
  onCompose: (init?: { to?: string; subject?: string }) => void;
  onSync: () => void;
  onViewRawSource?: () => void;
  onOpenMoveTo?: () => void;
  onCycleLanguage?: () => void;
  onCycleTheme: () => void;
  onToggleDensity: () => void;
  onToggleAccent: () => void;
  onToggleLayout: () => void;
  onCycleShortcuts: () => void;
  onOpenMcpTab: () => void;
  onOpenAccountsTab: () => void;
  onOpenArchiveTab: () => void;
  onOpenFiltersTab: () => void;
  onOpenContactsTab: () => void;
  onOpenAttachmentsTab: () => void;
  onOpenSettings: (section?: SettingsSection) => void;
  onRebuildIndex: () => void;
  onCheckUpdate?: () => void;
  onLocateMessage?: (target: { messageId: string; accountId: string; folderId: string }) => void;
  onApplySearchToMainList?: (query: string, accountId: string | null) => void;
  onReplyMessageById?: (messageId: string, mode: "reply" | "reply_all") => void;
  onArchiveMessage?: (messageId: string) => Promise<void> | void;
  onToggleReadMessage?: (messageId: string, read: boolean) => Promise<void> | void;
  onToggleLabelMessage?: (messageId: string, labelName: string, attach: boolean) => Promise<void> | void;
}

export function CommandPalette({
  open,
  onClose,
  languagePref = "system",
  themePref,
  density,
  accent,
  layout,
  shortcutScheme,
  canViewRawSource = false,
  canMoveSelection = false,
  accounts = [],
  labels = [],
  onCompose,
  onSync,
  onViewRawSource,
  onOpenMoveTo,
  onCycleLanguage,
  onCycleTheme,
  onToggleDensity,
  onToggleAccent,
  onToggleLayout,
  onCycleShortcuts,
  onOpenMcpTab,
  onOpenAccountsTab,
  onOpenArchiveTab,
  onOpenFiltersTab,
  onOpenContactsTab,
  onOpenAttachmentsTab,
  onOpenSettings,
  onRebuildIndex,
  onCheckUpdate,
  onLocateMessage,
  onApplySearchToMainList,
  onReplyMessageById,
  onArchiveMessage,
  onToggleReadMessage,
  onToggleLabelMessage,
}: CommandPaletteProps) {
  const { lang, t } = useI18n();
  const previousFocusRef = useRef<HTMLElement | null>(null);
  const dialogRef = useRef<HTMLDivElement | null>(null);
  const inputRef = useRef<HTMLInputElement | null>(null);
  const resultsRef = useRef<HTMLDivElement | null>(null);
  const cmdkGlideRef = useRef<HTMLDivElement | null>(null);
  const rowRefs = useRef<Record<string, HTMLDivElement | null>>({});
  const searchSeqRef = useRef(0);
  const previewSeqRef = useRef(0);
  const previewCacheRef = useRef<Record<string, RenderedMessage | null>>({});

  const { mounted, state, onTransitionEnd } = useAnimatedPresence(open);

  const [tab, setTab] = useState<CommandPaletteTab>("all");
  const [inputValue, setInputValue] = useState("");
  const [chips, setChips] = useState<CommandPaletteFilterChip[]>([]);
  const [activeIndex, setActiveIndex] = useState(0);

  const [slashMode, setSlashMode] = useState<SlashMode>("root");
  const [slashIndex, setSlashIndex] = useState(0);

  const [recentItems, setRecentItems] = useState<RecentPaletteItem[]>([]);
  const [mailResults, setMailResults] = useState<MessageHeader[]>([]);
  const [mailMatchContexts, setMailMatchContexts] = useState<Record<string, SearchMatchContext>>({});
  const [mailWarnings, setMailWarnings] = useState<SearchWarning[]>([]);
  const [contactResults, setContactResults] = useState<Contact[]>([]);
  const [attachmentResults, setAttachmentResults] = useState<AttachmentCenterItem[]>([]);
  const [searching, setSearching] = useState(false);

  const [previewMsgId, setPreviewMsgId] = useState<string | null>(null);
  const [previewDetail, setPreviewDetail] = useState<RenderedMessage | null>(null);
  const [previewLoading, setPreviewLoading] = useState(false);

  const [actionMenuForKey, setActionMenuForKey] = useState<string | null>(null);
  const [labelSubmenuForKey, setLabelSubmenuForKey] = useState<string | null>(null);
  const [previewAttachTarget, setPreviewAttachTarget] = useState<{
    messageId: string;
    partIndex: number;
    filename: string;
  } | null>(null);

  // Reset transient state when opened
  useEffect(() => {
    if (!open) return;
    setTab("all");
    setInputValue("");
    setChips([]);
    setActiveIndex(0);
    setSlashMode("root");
    setSlashIndex(0);
    setActionMenuForKey(null);
    setLabelSubmenuForKey(null);
    setRecentItems(readRecentPaletteItems());
    previewCacheRef.current = {};
    setPreviewDetail(null);
    setPreviewMsgId(null);
  }, [open]);

  const slashMatch = useMemo(() => inputValue.match(/(?:^|\s)\/([^\s]*)$/), [inputValue]);
  const slashActive = Boolean(slashMatch);
  const slashFilter = slashMatch ? slashMatch[1].toLowerCase() : "";

  useEffect(() => {
    if (!slashActive) {
      setSlashMode("root");
      setSlashIndex(0);
    }
  }, [slashActive]);

  const addChipAndStripSlash = useCallback((chip: CommandPaletteFilterChip) => {
    setChips((prev) => {
      const dup = prev.some((existing) => {
        if (existing.kind !== chip.kind) return false;
        if (existing.kind === "account" && chip.kind === "account") {
          return existing.accountId === chip.accountId;
        }
        if (existing.kind === "label" && chip.kind === "label") {
          return existing.name.toLowerCase() === chip.name.toLowerCase();
        }
        if (existing.kind === "range" && chip.kind === "range") {
          return true;
        }
        return true;
      });
      if (dup && chip.kind !== "range") return prev;
      if (chip.kind === "range") {
        return [...prev.filter((c) => c.kind !== "range"), chip];
      }
      if (chip.kind === "account") {
        return [...prev.filter((c) => c.kind !== "account"), chip];
      }
      return [...prev, chip];
    });
    setInputValue((prev) => prev.replace(/(?:^|\s)\/[^\s]*$/, "").trimStart());
    setSlashMode("root");
    setSlashIndex(0);
    inputRef.current?.focus();
  }, []);

  const slashOptions = useMemo<SlashOption[]>(() => {
    if (!slashActive) return [];
    if (slashMode === "account") {
      return accounts
        .filter((a) => !slashFilter || a.display_name.toLowerCase().includes(slashFilter) || a.email.toLowerCase().includes(slashFilter))
        .map((a) => ({
          id: `acct_${a.id}`,
          label: a.display_name || a.email,
          hint: a.email,
          run: () => addChipAndStripSlash({ kind: "account", accountId: a.id, label: a.display_name || a.email }),
        }));
    }
    if (slashMode === "label") {
      return labels
        .filter((l) => !slashFilter || l.name.toLowerCase().includes(slashFilter))
        .map((l) => ({
          id: `lbl_${l.id}`,
          label: l.name,
          run: () => addChipAndStripSlash({ kind: "label", name: l.name }),
        }));
    }
    if (slashMode === "range") {
      return (
        [
          ["today", t("cmdk.rangeToday")],
          ["7d", t("cmdk.range7d")],
          ["30d", t("cmdk.range30d")],
        ] as const
      ).map(([range, label]) => ({
        id: `rng_${range}`,
        label,
        run: () => addChipAndStripSlash({ kind: "range", range }),
      }));
    }
    const base: SlashOption[] = [
      {
        id: "unread",
        label: t("cmdk.filterUnread"),
        hint: "is:unread",
        run: () => addChipAndStripSlash({ kind: "unread" }),
      },
      {
        id: "starred",
        label: t("cmdk.filterStarred"),
        hint: "is:starred",
        run: () => addChipAndStripSlash({ kind: "starred" }),
      },
      {
        id: "has_attachment",
        label: t("cmdk.filterHasAttachment"),
        hint: "has:attachment",
        run: () => addChipAndStripSlash({ kind: "has_attachment" }),
      },
    ];
    if (accounts.length > 0) {
      base.push({
        id: "account",
        label: t("cmdk.filterAccount"),
        hint: "→",
        run: () => {
          setSlashMode("account");
          setSlashIndex(0);
          setInputValue((prev) => prev.replace(/(?:^|\s)\/[^\s]*$/, (m) => (m.startsWith(" ") ? " /" : "/")));
        },
      });
    }
    if (labels.length > 0) {
      base.push({
        id: "label",
        label: t("cmdk.filterLabel"),
        hint: "→",
        run: () => {
          setSlashMode("label");
          setSlashIndex(0);
          setInputValue((prev) => prev.replace(/(?:^|\s)\/[^\s]*$/, (m) => (m.startsWith(" ") ? " /" : "/")));
        },
      });
    }
    base.push({
      id: "range",
      label: t("cmdk.filterRange"),
      hint: "→",
      run: () => {
        setSlashMode("range");
        setSlashIndex(0);
        setInputValue((prev) => prev.replace(/(?:^|\s)\/[^\s]*$/, (m) => (m.startsWith(" ") ? " /" : "/")));
      },
    });
    if (!slashFilter) return base;
    return base.filter(
      (opt) =>
        opt.label.toLowerCase().includes(slashFilter) ||
        opt.id.toLowerCase().includes(slashFilter) ||
        (opt.hint?.toLowerCase().includes(slashFilter) ?? false),
    );
  }, [slashActive, slashMode, slashFilter, accounts, labels, t, addChipAndStripSlash]);

  useEffect(() => {
    setSlashIndex(0);
  }, [slashFilter, slashOptions.length]);

  const compiled = useMemo(() => compilePaletteQuery(inputValue, chips), [inputValue, chips]);
  const cleanTextQuery = useMemo(() => inputValue.replace(/(?:^|\s)\/[^\s]*$/, "").trim(), [inputValue]);
  const hasSearchInput = Boolean(cleanTextQuery || chips.length > 0);

  // Run parallel unified search across mail, contacts, and attachments
  useEffect(() => {
    if (!open) return;
    if (!hasSearchInput && tab === "all") {
      setMailResults([]);
      setMailMatchContexts({});
      setMailWarnings([]);
      setContactResults([]);
      setAttachmentResults([]);
      setSearching(false);
      return;
    }
    const seq = ++searchSeqRef.current;
    setSearching(true);
    const timer = window.setTimeout(() => {
      const wantMail = tab === "all" || tab === "mail";
      const wantContacts = tab === "all" || tab === "contacts";
      const wantAtts = tab === "all" || tab === "attachments";
      const mailLimit = compiled.accountId ? 40 : 12;

      void Promise.all([
        wantMail
          ? api
              .searchMessages({
                query: compiled.query,
                accountId: compiled.accountId,
                limit: mailLimit,
                offset: 0,
              })
              .then((page) => ({
                items: compiled.accountId
                  ? page.items.filter((m) => m.account_id === compiled.accountId).slice(0, 12)
                  : page.items,
                matchContexts: page.match_contexts ?? {},
                warnings: page.warnings ?? [],
              }))
              .catch(() => ({
                items: [] as MessageHeader[],
                matchContexts: {} as Record<string, SearchMatchContext>,
                warnings: [] as SearchWarning[],
              }))
          : Promise.resolve({
              items: [] as MessageHeader[],
              matchContexts: {} as Record<string, SearchMatchContext>,
              warnings: [] as SearchWarning[],
            }),
        wantContacts
          ? api
              .listContacts(cleanTextQuery || undefined)
              .then((list) => list.slice(0, 8))
              .catch(() => [] as Contact[])
          : Promise.resolve([] as Contact[]),
        wantAtts
          ? api
              .listAttachmentsCenter({
                query: cleanTextQuery,
                accountId: compiled.accountId,
                limit: 10,
                offset: 0,
              })
              .then((page) => page.items)
              .catch(() => [] as AttachmentCenterItem[])
          : Promise.resolve([] as AttachmentCenterItem[]),
      ])
        .then(([mailData, contacts, atts]) => {
          if (searchSeqRef.current !== seq) return;
          setMailResults(mailData.items);
          setMailMatchContexts(mailData.matchContexts);
          setMailWarnings(mailData.warnings);
          setContactResults(contacts);
          setAttachmentResults(atts);
        })
        .finally(() => {
          if (searchSeqRef.current === seq) setSearching(false);
        });
    }, hasSearchInput ? 140 : 0);

    return () => window.clearTimeout(timer);
  }, [open, tab, hasSearchInput, compiled.query, compiled.accountId, cleanTextQuery]);

  const themeLabel =
    themePref === "system"
      ? t("theme.system")
      : themePref === "light"
        ? t("theme.light")
        : t("theme.dark");
  const langLabel =
    languagePref === "system"
      ? t("lang.system")
      : languagePref === "zh-CN"
        ? t("lang.zhCN")
        : t("lang.enUS");

  const runAndClose = useCallback(
    (fn: () => void) => {
      fn();
      onClose();
    },
    [onClose],
  );

  const allCommands = useMemo<CommandItemDef[]>(() => {
    const items: CommandItemDef[] = [
      {
        id: "cmd_compose",
        label: t("cmdk.newCompose"),
        shortcut: shortcutScheme === "gmail" ? "C" : "Ctrl+N",
        group: t("cmdk.groupMailTabs"),
        run: () => runAndClose(() => onCompose()),
      },
      {
        id: "cmd_sync",
        label: t("cmdk.syncNow"),
        shortcut: shortcutScheme === "outlook" ? "F9" : "F5",
        group: t("cmdk.groupMailTabs"),
        run: () => runAndClose(onSync),
      },
    ];
    if (canMoveSelection && onOpenMoveTo) {
      items.push({
        id: "cmd_move_to",
        label: t("cmdk.moveToFolder"),
        shortcut: "V",
        group: t("cmdk.groupMailTabs"),
        run: () => runAndClose(onOpenMoveTo),
      });
    }
    if (canViewRawSource && onViewRawSource) {
      items.push({
        id: "cmd_raw",
        label: t("cmdk.viewRawSource"),
        shortcut: "Ctrl+Alt+U",
        group: t("cmdk.groupMailTabs"),
        run: () => runAndClose(onViewRawSource),
      });
    }
    items.push(
      {
        id: "cmd_atts",
        label: t("cmdk.openAttachments"),
        group: t("cmdk.groupMailTabs"),
        run: () => runAndClose(onOpenAttachmentsTab),
      },
      {
        id: "cmd_contacts",
        label: t("cmdk.openContacts"),
        group: t("cmdk.groupMailTabs"),
        run: () => runAndClose(onOpenContactsTab),
      },
      {
        id: "cmd_filters",
        label: t("cmdk.openFilters"),
        group: t("cmdk.groupMailTabs"),
        run: () => runAndClose(onOpenFiltersTab),
      },
      {
        id: "cmd_settings",
        label: t("cmdk.openSettings"),
        shortcut: "Ctrl+,",
        group: t("cmdk.groupMailTabs"),
        run: () => runAndClose(() => onOpenSettings()),
      },
      {
        id: "cmd_sec_gen",
        label: t("cmdk.secGeneral"),
        group: t("cmdk.groupSettings"),
        run: () => runAndClose(() => onOpenSettings("general")),
      },
      {
        id: "cmd_sec_read",
        label: t("cmdk.secReadingCompose"),
        group: t("cmdk.groupSettings"),
        run: () => runAndClose(() => onOpenSettings("reading_compose")),
      },
      {
        id: "cmd_sec_sig",
        label: t("cmdk.secSignatures"),
        group: t("cmdk.groupSettings"),
        run: () => runAndClose(() => onOpenSettings("signatures")),
      },
      {
        id: "cmd_sec_priv",
        label: t("cmdk.secPrivacy"),
        group: t("cmdk.groupSettings"),
        run: () => runAndClose(() => onOpenSettings("privacy")),
      },
      {
        id: "cmd_sec_keys",
        label: t("cmdk.secShortcuts"),
        shortcut: "?",
        group: t("cmdk.groupSettings"),
        run: () => runAndClose(() => onOpenSettings("shortcuts")),
      },
      {
        id: "cmd_sec_about",
        label: t("cmdk.secStorageAbout"),
        group: t("cmdk.groupSettings"),
        run: () => runAndClose(() => onOpenSettings("storage_about")),
      },
    );
    if (onCycleLanguage) {
      items.push({
        id: "cmd_lang",
        label: t("cmdk.cycleLanguage", { lang: langLabel }),
        group: t("cmdk.groupAppearance"),
        run: () => runAndClose(onCycleLanguage),
      });
    }
    items.push(
      {
        id: "cmd_theme",
        label: t("cmdk.cycleTheme", { theme: themeLabel }),
        group: t("cmdk.groupAppearance"),
        run: () => runAndClose(onCycleTheme),
      },
      {
        id: "cmd_density",
        label: t("cmdk.toggleDensity", {
          density: density === "compact" ? t("density.compact") : t("density.comfortable"),
        }),
        group: t("cmdk.groupAppearance"),
        run: () => runAndClose(onToggleDensity),
      },
      {
        id: "cmd_accent",
        label: t("cmdk.toggleAccent", {
          accent: accent === "blue" ? t("accent.blue") : t("accent.copper"),
        }),
        group: t("cmdk.groupAppearance"),
        run: () => runAndClose(onToggleAccent),
      },
      {
        id: "cmd_layout",
        label: t("cmdk.toggleLayout", {
          layout: layout === "right" ? t("layout.right") : t("layout.bottom"),
        }),
        shortcut: "Ctrl+Shift+L",
        group: t("cmdk.groupAppearance"),
        run: () => runAndClose(onToggleLayout),
      },
      {
        id: "cmd_shortcuts",
        label: t("cmdk.cycleShortcuts", { scheme: getSchemeLabel(shortcutScheme, lang) }),
        group: t("cmdk.groupAppearance"),
        run: () => runAndClose(onCycleShortcuts),
      },
      {
        id: "cmd_mcp",
        label: t("cmdk.openMcp"),
        group: t("cmdk.groupMcpArchive"),
        run: () => runAndClose(onOpenMcpTab),
      },
      {
        id: "cmd_accts",
        label: t("cmdk.openAccounts"),
        group: t("cmdk.groupMcpArchive"),
        run: () => runAndClose(onOpenAccountsTab),
      },
      {
        id: "cmd_arch",
        label: t("cmdk.openArchive"),
        group: t("cmdk.groupMcpArchive"),
        run: () => runAndClose(onOpenArchiveTab),
      },
      {
        id: "cmd_rebuild",
        label: t("cmdk.rebuildIndex"),
        group: t("cmdk.groupMcpArchive"),
        run: () => runAndClose(onRebuildIndex),
      },
    );
    if (onCheckUpdate) {
      items.push({
        id: "cmd_update",
        label: t("cmdk.checkUpdate"),
        group: t("cmdk.groupMcpArchive"),
        run: () => runAndClose(onCheckUpdate),
      });
    }
    return items;
  }, [
    t,
    shortcutScheme,
    canMoveSelection,
    onOpenMoveTo,
    canViewRawSource,
    onViewRawSource,
    onCompose,
    onSync,
    onOpenAttachmentsTab,
    onOpenContactsTab,
    onOpenFiltersTab,
    onOpenSettings,
    onCycleLanguage,
    langLabel,
    onCycleTheme,
    themeLabel,
    onToggleDensity,
    density,
    onToggleAccent,
    accent,
    onToggleLayout,
    layout,
    onCycleShortcuts,
    lang,
    onOpenMcpTab,
    onOpenAccountsTab,
    onOpenArchiveTab,
    onRebuildIndex,
    onCheckUpdate,
    runAndClose,
  ]);

  const rows = useMemo<PaletteRow[]>(() => {
    const out: PaletteRow[] = [];
    const qLower = cleanTextQuery.toLowerCase();

    if (tab === "all" && !hasSearchInput) {
      for (const rec of recentItems) {
        if (rec.kind === "mail") {
          out.push({ key: `rec_m_${rec.id}`, group: t("cmdk.groupRecent"), kind: "recent_mail", item: rec });
        } else {
          out.push({
            key: `rec_a_${rec.messageId}_${rec.partIndex}`,
            group: t("cmdk.groupRecent"),
            kind: "recent_attach",
            item: rec,
          });
        }
      }
      for (const cmd of allCommands) {
        out.push({ key: cmd.id, group: cmd.group, kind: "command", cmd });
      }
      return out;
    }

    if (tab === "all" || tab === "mail") {
      for (const msg of mailResults) {
        out.push({ key: `m_${msg.id}`, group: t("cmdk.groupMailResults"), kind: "mail", msg });
      }
    }
    if (tab === "all" || tab === "contacts") {
      for (const contact of contactResults) {
        out.push({
          key: `c_${contact.id}`,
          group: t("cmdk.groupContactResults"),
          kind: "contact",
          contact,
        });
      }
    }
    if (tab === "all" || tab === "attachments") {
      for (const att of attachmentResults) {
        out.push({
          key: `a_${att.message_id}_${att.part_index}`,
          group: t("cmdk.groupAttachmentResults"),
          kind: "attachment",
          att,
        });
      }
    }
    if (tab === "all" && chips.length === 0) {
      for (const cmd of allCommands) {
        if (!qLower || cmd.label.toLowerCase().includes(qLower) || cmd.group.toLowerCase().includes(qLower)) {
          out.push({ key: cmd.id, group: cmd.group, kind: "command", cmd });
        }
      }
    }
    return out;
  }, [tab, hasSearchInput, recentItems, allCommands, mailResults, contactResults, attachmentResults, cleanTextQuery, chips.length, t]);

  useEffect(() => {
    setActiveIndex((prev) => (rows.length === 0 ? 0 : Math.min(prev, rows.length - 1)));
  }, [rows.length]);

  const activeRow = rows[activeIndex] ?? null;
  const activeRowKey = activeRow?.key ?? null;
  const actionMenuOpen = Boolean(activeRowKey && actionMenuForKey === activeRowKey);
  const labelSubmenuOpen = Boolean(actionMenuOpen && labelSubmenuForKey === activeRowKey);

  // Live preview card for focused mail rows (strictly plain text, zero remote images)
  const focusedMailId =
    activeRow?.kind === "mail"
      ? activeRow.msg.id
      : activeRow?.kind === "recent_mail"
        ? activeRow.item.id
        : null;

  useEffect(() => {
    if (!open || !focusedMailId) {
      setPreviewMsgId(null);
      setPreviewDetail(null);
      setPreviewLoading(false);
      return;
    }
    setPreviewMsgId(focusedMailId);
    if (focusedMailId in previewCacheRef.current) {
      setPreviewDetail(previewCacheRef.current[focusedMailId] ?? null);
      setPreviewLoading(false);
      return;
    }
    const seq = ++previewSeqRef.current;
    setPreviewLoading(true);
    const timer = window.setTimeout(() => {
      void api
        .getMessageDetail(focusedMailId)
        .then((d) => {
          previewCacheRef.current[focusedMailId] = d;
          if (previewSeqRef.current === seq) {
            setPreviewDetail(d);
          }
        })
        .catch(() => {
          if (previewSeqRef.current === seq) setPreviewDetail(null);
        })
        .finally(() => {
          if (previewSeqRef.current === seq) setPreviewLoading(false);
        });
    }, 100);
    return () => window.clearTimeout(timer);
  }, [open, focusedMailId]);

  const executeRow = useCallback(
    (row: PaletteRow) => {
      if (row.kind === "command") {
        row.cmd.run();
        return;
      }
      if (row.kind === "mail") {
        recordRecentPaletteItem({
          kind: "mail",
          id: row.msg.id,
          title: row.msg.subject || t("common.noSubject"),
          subtitle: row.msg.from_name || row.msg.from_addr,
          accountId: row.msg.account_id,
          folderId: row.msg.folder_id,
        });
        onLocateMessage?.({
          messageId: row.msg.id,
          accountId: row.msg.account_id,
          folderId: row.msg.folder_id,
        });
        onClose();
        return;
      }
      if (row.kind === "recent_mail") {
        recordRecentPaletteItem(row.item);
        onLocateMessage?.({
          messageId: row.item.id,
          accountId: row.item.accountId,
          folderId: row.item.folderId,
        });
        onClose();
        return;
      }
      if (row.kind === "contact") {
        onCompose({ to: row.contact.email });
        onClose();
        return;
      }
      if (row.kind === "attachment") {
        recordRecentPaletteItem({
          kind: "attachment",
          messageId: row.att.message_id,
          partIndex: row.att.part_index,
          filename: row.att.filename,
          contentType: row.att.content_type,
          sizeBytes: row.att.size_bytes,
          subject: row.att.subject,
          accountId: row.att.account_id,
          folderId: row.att.folder_id,
        });
        setPreviewAttachTarget({
          messageId: row.att.message_id,
          partIndex: row.att.part_index,
          filename: row.att.filename,
        });
        return;
      }
      if (row.kind === "recent_attach") {
        recordRecentPaletteItem(row.item);
        setPreviewAttachTarget({
          messageId: row.item.messageId,
          partIndex: row.item.partIndex,
          filename: row.item.filename,
        });
      }
    },
    [onClose, onCompose, onLocateMessage, t],
  );

  const runRowActionKey = useCallback(
    (key: string, shiftKey: boolean) => {
      if (!activeRow) return false;
      const lk = key.toLowerCase();
      if (activeRow.kind === "mail" || activeRow.kind === "recent_mail") {
        const msgId = activeRow.kind === "mail" ? activeRow.msg.id : activeRow.item.id;
        const isRead = activeRow.kind === "mail" ? activeRow.msg.is_read : true;
        if (lk === "r" && shiftKey) {
          onReplyMessageById?.(msgId, "reply_all");
          onClose();
          return true;
        }
        if (lk === "r" && !shiftKey) {
          onReplyMessageById?.(msgId, "reply");
          onClose();
          return true;
        }
        if (lk === "e") {
          void onArchiveMessage?.(msgId);
          onClose();
          return true;
        }
        if (lk === "u") {
          void onToggleReadMessage?.(msgId, !isRead);
          setMailResults((prev) => prev.map((m) => (m.id === msgId ? { ...m, is_read: !isRead } : m)));
          setActionMenuForKey(null);
          return true;
        }
        if (lk === "l") {
          setLabelSubmenuForKey((cur) => (cur === activeRow.key ? null : activeRow.key));
          return true;
        }
      } else if (activeRow.kind === "contact") {
        const email = activeRow.contact.email;
        if (lk === "c") {
          onCompose({ to: email });
          onClose();
          return true;
        }
        if (lk === "f") {
          onApplySearchToMainList?.(email, null);
          onClose();
          return true;
        }
        if (lk === "y") {
          void navigator.clipboard
            ?.writeText(email)
            .then(() => toast.success(t("cmdk.emailCopied", { email })))
            .catch((err) => toast.error(t("modal.opFailed", { err: String(err) })));
          setActionMenuForKey(null);
          return true;
        }
      } else if (activeRow.kind === "attachment" || activeRow.kind === "recent_attach") {
        const messageId =
          activeRow.kind === "attachment" ? activeRow.att.message_id : activeRow.item.messageId;
        const partIndex =
          activeRow.kind === "attachment" ? activeRow.att.part_index : activeRow.item.partIndex;
        const filename =
          activeRow.kind === "attachment" ? activeRow.att.filename : activeRow.item.filename;
        const accountId =
          activeRow.kind === "attachment" ? activeRow.att.account_id : activeRow.item.accountId;
        const folderId =
          activeRow.kind === "attachment" ? activeRow.att.folder_id : activeRow.item.folderId;
        if (lk === "p") {
          setActionMenuForKey(null);
          setPreviewAttachTarget({ messageId, partIndex, filename });
          return true;
        }
        if (lk === "o") {
          void api
            .openAttachmentWithSystemApp(messageId, partIndex, filename)
            .catch((err) => toast.error(t("reading.openAttachmentFailed", { err: String(err) })));
          onClose();
          return true;
        }
        if (lk === "g") {
          onLocateMessage?.({ messageId, accountId, folderId });
          onClose();
          return true;
        }
      }
      return false;
    },
    [
      activeRow,
      onApplySearchToMainList,
      onArchiveMessage,
      onClose,
      onCompose,
      onLocateMessage,
      onReplyMessageById,
      onToggleReadMessage,
      t,
    ],
  );

  const keyStateRef = useRef({
    onClose,
    actionMenuOpen,
    labelSubmenuOpen,
    slashActive,
    slashMode,
    runRowActionKey,
    previewAttachTarget,
  });
  keyStateRef.current = {
    onClose,
    actionMenuOpen,
    labelSubmenuOpen,
    slashActive,
    slashMode,
    runRowActionKey,
    previewAttachTarget,
  };

  // Focus capture/restore and scroll lock run strictly on open transitions.
  useEffect(() => {
    if (!open) return;
    previousFocusRef.current = document.activeElement as HTMLElement | null;
    const releaseScroll = acquireScrollLock();
    const focusTimer = window.setTimeout(() => {
      inputRef.current?.focus();
    }, 0);
    const onWinKeyDown = (e: KeyboardEvent) => {
      if (e.isComposing || e.keyCode === 229) return;
      const ks = keyStateRef.current;
      if (ks.previewAttachTarget) return;
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopImmediatePropagation();
        if (ks.labelSubmenuOpen) {
          setLabelSubmenuForKey(null);
        } else if (ks.actionMenuOpen) {
          setActionMenuForKey(null);
        } else if (ks.slashActive && ks.slashMode !== "root") {
          setSlashMode("root");
          setSlashIndex(0);
        } else {
          ks.onClose();
        }
        return;
      }
      if ((e.ctrlKey || e.metaKey) && !e.shiftKey && !e.altKey && e.key.toLowerCase() === "k") {
        e.preventDefault();
        e.stopImmediatePropagation();
        ks.onClose();
        return;
      }
      if (e.key === "Tab" && !e.ctrlKey && !e.metaKey && !e.altKey) {
        const container = dialogRef.current;
        if (!container) return;
        const focusable = Array.from(
          container.querySelectorAll<HTMLElement>(
            'button:not([disabled]), input:not([disabled]), [tabindex]:not([tabindex="-1"])',
          ),
        ).filter((el) => el.offsetParent !== null);
        if (focusable.length === 0) return;
        const first = focusable[0];
        const last = focusable[focusable.length - 1];
        const active = document.activeElement as HTMLElement | null;
        if (!container.contains(active) || (e.shiftKey && (active === first || active === container))) {
          e.preventDefault();
          last.focus();
        } else if (!e.shiftKey && active === last) {
          e.preventDefault();
          first.focus();
        }
        return;
      }
      if ((e.ctrlKey || e.metaKey) && !e.altKey && e.key === "Tab") {
        e.preventDefault();
        e.stopImmediatePropagation();
        setTab((cur) => {
          const idx = TAB_ORDER.indexOf(cur);
          const nextIdx = e.shiftKey
            ? (idx - 1 + TAB_ORDER.length) % TAB_ORDER.length
            : (idx + 1) % TAB_ORDER.length;
          return TAB_ORDER[nextIdx];
        });
        setActiveIndex(0);
        return;
      }
      if (ks.actionMenuOpen && !e.ctrlKey && !e.metaKey && !e.altKey && !ks.labelSubmenuOpen) {
        if (ks.runRowActionKey(e.key, e.shiftKey)) {
          e.preventDefault();
          e.stopImmediatePropagation();
        }
      }
    };
    window.addEventListener("keydown", onWinKeyDown, true);
    return () => {
      window.clearTimeout(focusTimer);
      window.removeEventListener("keydown", onWinKeyDown, true);
      releaseScroll();
      const active = document.activeElement;
      if (!active || active === document.body || dialogRef.current?.contains(active)) {
        previousFocusRef.current?.focus();
      }
    };
  }, [open]);

  useEffect(() => {
    if (!activeRow) return;
    rowRefs.current[activeRow.key]?.scrollIntoView?.({ block: "nearest" });
  }, [activeRow]);

  useVerticalRowGlide(
    resultsRef,
    cmdkGlideRef,
    ".rf-cmdk-row.selected",
    activeRow?.key ?? null,
    open && mounted,
  );

  if (!mounted && !previewAttachTarget) return null;

  const canOpenActions = Boolean(
    activeRow &&
      (activeRow.kind === "mail" ||
        activeRow.kind === "recent_mail" ||
        activeRow.kind === "contact" ||
        activeRow.kind === "attachment" ||
        activeRow.kind === "recent_attach"),
  );

  // Group contiguous rows by heading
  const renderedGroups: { heading: string; entries: { row: PaletteRow; flatIdx: number }[] }[] = [];
  rows.forEach((row, flatIdx) => {
    const last = renderedGroups[renderedGroups.length - 1];
    if (last && last.heading === row.group) {
      last.entries.push({ row, flatIdx });
    } else {
      renderedGroups.push({ heading: row.group, entries: [{ row, flatIdx }] });
    }
  });

  const showPreview = Boolean(focusedMailId);

  return (
    <>
      {mounted && (
        <div
          className="rf-cmdk-backdrop"
          data-state={state}
          onTransitionEnd={onTransitionEnd}
          onClick={onClose}
        >
          <div
            ref={dialogRef}
            className={`rf-cmdk-dialog rf-cmdk-unified${showPreview ? " with-preview" : ""}`}
            tabIndex={-1}
            data-state={state}
            role="dialog"
            aria-modal="true"
            aria-label={t("cmdk.dialogAria")}
            onClick={(e) => e.stopPropagation()}
            onKeyDown={(e) => {
              if (e.nativeEvent.isComposing || e.keyCode === 229) return;
              if (e.key === "ArrowDown") {
                e.preventDefault();
                if (actionMenuOpen) return;
                if (slashActive && slashOptions.length > 0) {
                  setSlashIndex((i) => (i + 1) % slashOptions.length);
                } else if (rows.length > 0) {
                  setActiveIndex((i) => (i + 1) % rows.length);
                }
                return;
              }
              if (e.key === "ArrowUp") {
                e.preventDefault();
                if (actionMenuOpen) return;
                if (slashActive && slashOptions.length > 0) {
                  setSlashIndex((i) => (i - 1 + slashOptions.length) % slashOptions.length);
                } else if (rows.length > 0) {
                  setActiveIndex((i) => (i - 1 + rows.length) % rows.length);
                }
                return;
              }
              if (
                (e.key === "ArrowLeft" || e.key === "ArrowRight") &&
                inputValue === "" &&
                !slashActive &&
                !actionMenuOpen &&
                !e.ctrlKey &&
                !e.metaKey &&
                !e.altKey
              ) {
                e.preventDefault();
                setTab((cur) => {
                  const idx = TAB_ORDER.indexOf(cur);
                  return TAB_ORDER[
                    e.key === "ArrowRight"
                      ? (idx + 1) % TAB_ORDER.length
                      : (idx - 1 + TAB_ORDER.length) % TAB_ORDER.length
                  ];
                });
                setActiveIndex(0);
                return;
              }
              if (e.key === "Backspace" && inputValue === "" && chips.length > 0) {
                e.preventDefault();
                setChips((prev) => prev.slice(0, -1));
                return;
              }
              if (e.nativeEvent.isComposing || e.keyCode === 229) return;
              if (e.key === "Enter" && (e.ctrlKey || e.metaKey) && !e.altKey) {
                e.preventDefault();
                if (onApplySearchToMainList && (compiled.query || compiled.accountId)) {
                  onApplySearchToMainList(compiled.query, compiled.accountId);
                  onClose();
                }
                return;
              }
              if (e.key === "Enter" && e.altKey && !e.ctrlKey && !e.metaKey) {
                e.preventDefault();
                if (canOpenActions && activeRowKey) {
                  setActionMenuForKey((cur) => (cur === activeRowKey ? null : activeRowKey));
                  setLabelSubmenuForKey(null);
                }
                return;
              }
              if (e.key === "Enter" && !e.altKey && !e.ctrlKey && !e.metaKey) {
                e.preventDefault();
                if (slashActive && slashOptions[slashIndex]) {
                  slashOptions[slashIndex].run();
                } else if (activeRow) {
                  executeRow(activeRow);
                }
              }
            }}
          >
            {/* Input row with inline filter chips */}
            <div className="rf-cmdk-input-wrap">
              <Search size={14} style={{ color: "var(--ink-tertiary)", flexShrink: 0 }} />
              {chips.map((chip, idx) => (
                <span key={`${chip.kind}_${idx}`} className="rf-cmdk-chip">
                  <span>{chipDisplayLabel(chip, t)}</span>
                  <button
                    type="button"
                    className="rf-cmdk-chip-remove"
                    aria-label={t("cmdk.removeChipAria")}
                    onClick={() => setChips((prev) => prev.filter((_, i) => i !== idx))}
                  >
                    <X size={10} />
                  </button>
                </span>
              ))}
              <input
                ref={inputRef}
                className="rf-cmdk-search-input"
                aria-label={t("cmdk.label")}
                value={inputValue}
                onChange={(e) => {
                  setInputValue(e.target.value);
                  setActiveIndex(0);
                }}
                placeholder={t("cmdk.searchPlaceholderUnified")}
              />
            </div>

            {/* 4-tab bar */}
            {mailWarnings.length > 0 && !isHalfTypedSearchInput(inputValue) && (
              <div className="rf-cmdk-warning-bar" role="status">
                <span>{formatSearchWarningMessage(mailWarnings[0], t)}</span>
              </div>
            )}
            <div className="rf-cmdk-tabs" role="tablist" aria-label={t("cmdk.dialogAria")}>
              {TAB_ORDER.map((tabId) => {
                const label =
                  tabId === "all"
                    ? t("cmdk.tabAll")
                    : tabId === "mail"
                      ? t("cmdk.tabMail")
                      : tabId === "contacts"
                        ? t("cmdk.tabContacts")
                        : t("cmdk.tabAttachments");
                return (
                  <button
                    key={tabId}
                    type="button"
                    role="tab"
                    aria-selected={tab === tabId}
                    className={`rf-cmdk-tab${tab === tabId ? " active" : ""}`}
                    onClick={() => {
                      setTab(tabId);
                      setActiveIndex(0);
                      inputRef.current?.focus();
                    }}
                  >
                    {label}
                  </button>
                );
              })}
            </div>

            {/* Inline / filter picker */}
            {slashActive && (
              <div className="rf-cmdk-slash-menu" role="listbox" aria-label={t("cmdk.groupFilterSuggestions")}>
                <div className="rf-cmdk-group-head">{t("cmdk.groupFilterSuggestions")}</div>
                {slashOptions.length === 0 ? (
                  <div className="rf-cmdk-empty-inline">{t("cmdk.noResultsForTab")}</div>
                ) : (
                  slashOptions.map((opt, idx) => (
                    <button
                      key={opt.id}
                      type="button"
                      role="option"
                      aria-selected={idx === slashIndex}
                      className={`rf-cmdk-slash-item${idx === slashIndex ? " selected" : ""}`}
                      onMouseEnter={() => setSlashIndex(idx)}
                      onClick={opt.run}
                    >
                      <span style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
                        <Filter size={12} />
                        <span>{opt.label}</span>
                      </span>
                      {opt.hint && (
                        <span className="mono" style={{ fontSize: 10.5, color: "var(--ink-tertiary)" }}>
                          {opt.hint}
                        </span>
                      )}
                    </button>
                  ))
                )}
              </div>
            )}

            {/* Main split body: results + optional live mail preview card */}
            <div className="rf-cmdk-body">
              <div ref={resultsRef} className="rf-cmdk-results" role="listbox">
                <div ref={cmdkGlideRef} className="rf-cmdk-glide" aria-hidden="true" />
                {renderedGroups.length === 0 ? (
                  <div className="rf-cmdk-empty">
                    {searching ? t("common.loading") : t("cmdk.noResultsForTab")}
                  </div>
                ) : (
                  renderedGroups.map((group) => (
                    <div key={group.heading} className="rf-cmdk-group">
                      <div className="rf-cmdk-group-head">{group.heading}</div>
                      {group.entries.map(({ row, flatIdx }) => {
                        const isSelected = flatIdx === activeIndex;
                        return (
                          <div
                            key={row.key}
                            ref={(el) => {
                              rowRefs.current[row.key] = el;
                            }}
                            role="option"
                            aria-selected={isSelected}
                            className={`rf-cmdk-row${isSelected ? " selected" : ""}`}
                            onMouseEnter={() => setActiveIndex(flatIdx)}
                            onClick={() => executeRow(row)}
                          >
                            {row.kind === "command" && (
                              <>
                                <span className="rf-cmdk-row-main">
                                  <span className="rf-cmdk-row-title">{row.cmd.label}</span>
                                </span>
                                {row.cmd.shortcut && (
                                  <span className="rf-search-kbd">{row.cmd.shortcut}</span>
                                )}
                              </>
                            )}
                            {row.kind === "recent_mail" && (
                              <>
                                <span className="rf-cmdk-row-main">
                                  <Clock size={12} style={{ color: "var(--ink-tertiary)", flexShrink: 0 }} />
                                  <span className="rf-cmdk-row-title">{row.item.title}</span>
                                  <span className="rf-cmdk-row-sub">{row.item.subtitle}</span>
                                </span>
                              </>
                            )}
                            {row.kind === "recent_attach" && (
                              <>
                                <span className="rf-cmdk-row-main">
                                  <Paperclip size={12} style={{ color: "var(--ink-tertiary)", flexShrink: 0 }} />
                                  <span className="rf-cmdk-row-title">{row.item.filename}</span>
                                  <span className="rf-cmdk-row-sub">{row.item.subject}</span>
                                </span>
                                <span className="tabular" style={{ fontSize: 10.5, color: "var(--ink-tertiary)" }}>
                                  {formatSize(row.item.sizeBytes)}
                                </span>
                              </>
                            )}
                            {row.kind === "mail" && (
                              <>
                                <span className="rf-cmdk-row-main">
                                  {row.msg.is_read ? (
                                    <MailOpen size={12} style={{ color: "var(--ink-tertiary)", flexShrink: 0 }} />
                                  ) : (
                                    <Mail size={12} style={{ color: "var(--accent)", flexShrink: 0 }} />
                                  )}
                                  <span className="rf-cmdk-row-title" style={row.msg.is_read ? undefined : { fontWeight: 600 }}>
                                    {row.msg.subject || t("common.noSubject")}
                                  </span>
                                  <span className="rf-cmdk-row-sub">
                                    {mailMatchContexts[row.msg.id]?.excerpt ||
                                      row.msg.from_name ||
                                      row.msg.from_addr}
                                  </span>
                                </span>
                                <span className="tabular" style={{ fontSize: 10.5, color: "var(--ink-tertiary)", flexShrink: 0 }}>
                                  {formatShortDate(row.msg.date_ts)}
                                </span>
                              </>
                            )}
                            {row.kind === "contact" && (
                              <>
                                <span className="rf-cmdk-row-main">
                                  <User size={12} style={{ color: "var(--ink-tertiary)", flexShrink: 0 }} />
                                  <span className="rf-cmdk-row-title">{row.contact.display_name || row.contact.email}</span>
                                  <span className="rf-cmdk-row-sub mono">{row.contact.email}</span>
                                </span>
                              </>
                            )}
                            {row.kind === "attachment" && (
                              <>
                                <span className="rf-cmdk-row-main">
                                  <Paperclip size={12} style={{ color: "var(--ink-tertiary)", flexShrink: 0 }} />
                                  <span className="rf-cmdk-row-title">{row.att.filename}</span>
                                  <span className="rf-cmdk-row-sub">{row.att.subject}</span>
                                </span>
                                <span className="tabular" style={{ fontSize: 10.5, color: "var(--ink-tertiary)", flexShrink: 0 }}>
                                  {formatSize(row.att.size_bytes)}
                                </span>
                              </>
                            )}
                          </div>
                        );
                      })}
                    </div>
                  ))
                )}

                {/* Inline Alt+Enter Action Overlay */}
                {actionMenuOpen && activeRow && (
                  <div className="rf-cmdk-action-overlay" role="menu" aria-label={t("cmdk.actionMenuAria")}>
                    <div className="rf-cmdk-group-head">{t("cmdk.actionMenuAria")}</div>
                    {(activeRow.kind === "mail" || activeRow.kind === "recent_mail") && !labelSubmenuOpen && (
                      <>
                        <button type="button" role="menuitem" className="rf-popover-item" onClick={() => runRowActionKey("r", false)}>
                          <span style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
                            <Reply size={12} />
                            <span>{t("cmdk.actReply")}</span>
                          </span>
                          <span className="rf-search-kbd">R</span>
                        </button>
                        <button type="button" role="menuitem" className="rf-popover-item" onClick={() => runRowActionKey("r", true)}>
                          <span style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
                            <ReplyAll size={12} />
                            <span>{t("cmdk.actReplyAll")}</span>
                          </span>
                          <span className="rf-search-kbd">Shift+R</span>
                        </button>
                        <button type="button" role="menuitem" className="rf-popover-item" onClick={() => runRowActionKey("e", false)}>
                          <span style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
                            <Archive size={12} />
                            <span>{t("cmdk.actArchive")}</span>
                          </span>
                          <span className="rf-search-kbd">E</span>
                        </button>
                        <button type="button" role="menuitem" className="rf-popover-item" onClick={() => runRowActionKey("u", false)}>
                          <span style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
                            <MailOpen size={12} />
                            <span>{t("cmdk.actToggleRead")}</span>
                          </span>
                          <span className="rf-search-kbd">U</span>
                        </button>
                        <button type="button" role="menuitem" className="rf-popover-item" onClick={() => runRowActionKey("l", false)}>
                          <span style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
                            <Tag size={12} />
                            <span>{t("cmdk.actLabels")}</span>
                          </span>
                          <span className="rf-search-kbd">L</span>
                        </button>
                      </>
                    )}
                    {(activeRow.kind === "mail" || activeRow.kind === "recent_mail") && labelSubmenuOpen && (
                      <>
                        {labels.map((lbl) => {
                          const msgId = activeRow.kind === "mail" ? activeRow.msg.id : activeRow.item.id;
                          return (
                            <button
                              key={lbl.id}
                              type="button"
                              role="menuitem"
                              className="rf-popover-item"
                              onClick={() => {
                                void onToggleLabelMessage?.(msgId, lbl.name, true);
                                setLabelSubmenuForKey(null);
                                setActionMenuForKey(null);
                              }}
                            >
                              <span style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
                                <span className="rf-label-dot" style={{ background: lbl.color }} />
                                <span>{lbl.name}</span>
                              </span>
                            </button>
                          );
                        })}
                      </>
                    )}
                    {activeRow.kind === "contact" && (
                      <>
                        <button type="button" role="menuitem" className="rf-popover-item" onClick={() => runRowActionKey("c", false)}>
                          <span style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
                            <PenSquare size={12} />
                            <span>{t("cmdk.actCompose")}</span>
                          </span>
                          <span className="rf-search-kbd">C</span>
                        </button>
                        <button type="button" role="menuitem" className="rf-popover-item" onClick={() => runRowActionKey("f", false)}>
                          <span style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
                            <FolderSearch size={12} />
                            <span>{t("cmdk.actFilterContact")}</span>
                          </span>
                          <span className="rf-search-kbd">F</span>
                        </button>
                        <button type="button" role="menuitem" className="rf-popover-item" onClick={() => runRowActionKey("y", false)}>
                          <span style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
                            <Copy size={12} />
                            <span>{t("cmdk.actCopyEmail")}</span>
                          </span>
                          <span className="rf-search-kbd">Y</span>
                        </button>
                      </>
                    )}
                    {(activeRow.kind === "attachment" || activeRow.kind === "recent_attach") && (
                      <>
                        <button type="button" role="menuitem" className="rf-popover-item" onClick={() => runRowActionKey("p", false)}>
                          <span style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
                            <Eye size={12} />
                            <span>{t("cmdk.actPreviewAttach")}</span>
                          </span>
                          <span className="rf-search-kbd">P</span>
                        </button>
                        <button type="button" role="menuitem" className="rf-popover-item" onClick={() => runRowActionKey("o", false)}>
                          <span style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
                            <ExternalLink size={12} />
                            <span>{t("cmdk.actOpenSystemAttach")}</span>
                          </span>
                          <span className="rf-search-kbd">O</span>
                        </button>
                        <button type="button" role="menuitem" className="rf-popover-item" onClick={() => runRowActionKey("g", false)}>
                          <span style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
                            <Mail size={12} />
                            <span>{t("cmdk.actLocateMsg")}</span>
                          </span>
                          <span className="rf-search-kbd">G</span>
                        </button>
                      </>
                    )}
                  </div>
                )}
              </div>

              {/* Right-side live mail preview card (never loads remote images) */}
              {showPreview && (
                <aside className="rf-cmdk-preview" aria-label={t("cmdk.groupMailResults")}>
                  {previewLoading && previewDetail?.header.id !== previewMsgId ? (
                    <div className="rf-cmdk-preview-empty">{t("common.loading")}</div>
                  ) : previewDetail && previewDetail.header.id === previewMsgId ? (
                    <>
                      <div className="rf-cmdk-preview-subject">
                        {previewDetail.header.subject || t("common.noSubject")}
                      </div>
                      <div className="rf-cmdk-preview-meta">
                        <span>{previewDetail.header.from_name || previewDetail.header.from_addr}</span>
                        <span className="tabular">{formatPreviewTime(previewDetail.header.date_ts)}</span>
                      </div>
                      <div className="rf-cmdk-preview-body">
                        {previewDetail.text_body?.trim()
                          ? previewDetail.text_body.trim().slice(0, 600)
                          : previewDetail.header.snippet || t("cmdk.previewNoBody")}
                      </div>
                      {previewDetail.sanitized_html && /<img[^>]+src=["']https?:/i.test(previewDetail.sanitized_html) && (
                        <div className="rf-cmdk-preview-note">{t("cmdk.previewRemoteBlocked")}</div>
                      )}
                      {previewDetail.attachments.length > 0 && (
                        <div className="rf-cmdk-preview-atts">
                          <div className="rf-cmdk-group-head" style={{ padding: 0 }}>
                            {t("cmdk.previewAttachments", { count: previewDetail.attachments.length })}
                          </div>
                          {previewDetail.attachments.map((att) => (
                            <div key={att.id} className="rf-cmdk-preview-att-chip">
                              <Paperclip size={11} />
                              <span style={{ overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
                                {att.filename}
                              </span>
                              <span className="tabular" style={{ color: "var(--ink-tertiary)", flexShrink: 0 }}>
                                {formatSize(att.size_bytes)}
                              </span>
                            </div>
                          ))}
                        </div>
                      )}
                    </>
                  ) : activeRow?.kind === "mail" ? (
                    <>
                      <div className="rf-cmdk-preview-subject">
                        {activeRow.msg.subject || t("common.noSubject")}
                      </div>
                      <div className="rf-cmdk-preview-meta">
                        <span>{activeRow.msg.from_name || activeRow.msg.from_addr}</span>
                        <span className="tabular">{formatPreviewTime(activeRow.msg.date_ts)}</span>
                      </div>
                      <div className="rf-cmdk-preview-body">
                        {activeRow.msg.snippet || t("cmdk.previewNoBody")}
                      </div>
                    </>
                  ) : (
                    <div className="rf-cmdk-preview-empty">{t("cmdk.previewNoBody")}</div>
                  )}
                </aside>
              )}
            </div>

            <div className="rf-cmdk-footer">
              <span>{t("cmdk.footerHints")}</span>
            </div>
          </div>
        </div>
      )}

      <AttachmentPreviewModal
        open={previewAttachTarget !== null}
        messageId={previewAttachTarget?.messageId ?? null}
        partIndex={previewAttachTarget?.partIndex ?? null}
        filename={previewAttachTarget?.filename ?? ""}
        onClose={() => setPreviewAttachTarget(null)}
      />
    </>
  );
}
