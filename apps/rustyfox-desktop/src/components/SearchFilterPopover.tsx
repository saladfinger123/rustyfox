import {
  AlertTriangle,
  Bookmark,
  Check,
  ChevronDown,
  ChevronRight,
  Pencil,
  RotateCcw,
  Trash2,
  X,
} from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { api } from "../api";
import { useI18n } from "../i18n";
import type {
  Account,
  Folder,
  LabelWithCounts,
  SavedSearch,
  SearchFilterDraft,
  SearchScope,
} from "../types";
import { getPreviewQueryParam } from "../utils/mail";
import {
  EMPTY_SEARCH_FILTER_DRAFT,
  countMoreSectionFilters,
} from "../utils/searchUi";

export interface SearchFilterApplyPayload {
  query: string;
  scope: SearchScope;
  accountId: string | null;
  folderId: string | null;
}

interface SearchFilterPopoverProps {
  open: boolean;
  initialMoreExpanded?: boolean;
  currentQuery: string;
  currentScope: SearchScope;
  activeAccountId: string | null;
  activeFolderId: string | null;
  accounts: Account[];
  foldersByAccount: Record<string, Folder[]>;
  labels: LabelWithCounts[];
  savedSearches: SavedSearch[];
  onClose: () => void;
  onApply: (payload: SearchFilterApplyPayload) => void;
  onSavePreset: (params: {
    id?: string | null;
    name: string;
    query: string;
    accountId: string | null;
    folderId: string | null;
  }) => Promise<SavedSearch | null>;
  onRenamePreset: (id: string, name: string) => Promise<void>;
  onDeletePreset: (id: string) => Promise<void>;
}

const QUICK_FILETYPES = ["pdf", "word", "excel", "ppt", "image", "archive"] as const;
const QUICK_FILETYPE_SET = new Set<string>(QUICK_FILETYPES);

type SizeUnit = "K" | "M";

function splitSizeInput(raw: string | null | undefined): { num: string; unit: SizeUnit } {
  if (!raw) return { num: "", unit: "M" };
  const m = /^(\d+(?:\.\d+)?)\s*([kmgb]?b?)$/i.exec(raw.trim());
  if (!m) return { num: raw.trim(), unit: "M" };
  const u = m[2].toUpperCase();
  if (u === "K" || u === "KB") return { num: m[1], unit: "K" };
  if (u === "G" || u === "GB") {
    const n = Number(m[1]);
    return { num: Number.isFinite(n) ? String(n * 1024) : m[1], unit: "M" };
  }
  return { num: m[1], unit: "M" };
}

function encodeScopeSelect(scope: SearchScope, accountId: string | null, folderId: string | null): string {
  if (scope === "folder" && accountId && folderId) return `folder:${accountId}:${folderId}`;
  if (scope === "account" && accountId) return `account:${accountId}`;
  return "all";
}

function decodeScopeSelect(val: string): {
  scope: SearchScope;
  accountId: string | null;
  folderId: string | null;
} {
  if (val.startsWith("folder:")) {
    const rest = val.slice(7);
    const sep = rest.indexOf(":");
    if (sep > 0) {
      return {
        scope: "folder",
        accountId: rest.slice(0, sep),
        folderId: rest.slice(sep + 1),
      };
    }
  }
  if (val.startsWith("account:")) {
    return {
      scope: "account",
      accountId: val.slice(8),
      folderId: null,
    };
  }
  return { scope: "all", accountId: null, folderId: null };
}

function splitListField(raw: string): string[] {
  return raw
    .split(/[,，;\n]+/)
    .map((s) => s.trim())
    .filter(Boolean);
}

function splitSpaceKeywords(raw: string): string[] {
  const out: string[] = [];
  const re = /"((?:\\.|[^"\\])*)"|(\S+)/g;
  let m: RegExpExecArray | null;
  while ((m = re.exec(raw)) !== null) {
    const v = (m[1] ?? m[2] ?? "").replace(/\\(["\\])/g, "$1").trim();
    if (v) out.push(v);
  }
  return out;
}

export function SearchFilterPopover({
  open,
  initialMoreExpanded = false,
  currentQuery,
  currentScope,
  activeAccountId,
  activeFolderId,
  accounts,
  foldersByAccount,
  labels,
  savedSearches,
  onClose,
  onApply,
  onSavePreset,
  onRenamePreset,
  onDeletePreset,
}: SearchFilterPopoverProps) {
  const { t } = useI18n();
  const panelRef = useRef<HTMLDivElement | null>(null);
  const firstInputRef = useRef<HTMLInputElement | null>(null);
  const saveNameInputRef = useRef<HTMLInputElement | null>(null);
  const renameInputRef = useRef<HTMLInputElement | null>(null);
  const parseSeqRef = useRef(0);

  const [moreExpanded, setMoreExpanded] = useState(initialMoreExpanded);
  const [fromText, setFromText] = useState("");
  const [excludeFrom, setExcludeFrom] = useState<string[]>([]);
  const [toText, setToText] = useState("");
  const [ccText, setCcText] = useState("");
  const [subjectText, setSubjectText] = useState("");
  const [keywordsText, setKeywordsText] = useState("");
  const [excludeText, setExcludeText] = useState("");
  const [dateMode, setDateMode] = useState<"any" | "7d" | "30d" | "custom">("any");
  const [afterDate, setAfterDate] = useState("");
  const [beforeDate, setBeforeDate] = useState("");
  const [scopeVal, setScopeVal] = useState("all");
  const [textFolderOp, setTextFolderOp] = useState<string | null>(null);
  const [labelVal, setLabelVal] = useState("");
  const [isUnread, setIsUnread] = useState<boolean | null>(null);
  const [isStarred, setIsStarred] = useState<boolean | null>(null);
  const [hasAttachment, setHasAttachment] = useState<boolean | null>(null);
  const [filenameText, setFilenameText] = useState("");
  const [selectedFiletypes, setSelectedFiletypes] = useState<string[]>([]);
  const [customExtText, setCustomExtText] = useState("");
  const [largerNum, setLargerNum] = useState("");
  const [largerUnit, setLargerUnit] = useState<SizeUnit>("M");
  const [smallerNum, setSmallerNum] = useState("");
  const [smallerUnit, setSmallerUnit] = useState<SizeUnit>("M");

  // Saved preset inline states
  const [savingOpen, setSavingOpen] = useState(false);
  const [saveName, setSaveName] = useState("");
  const [editingPresetId, setEditingPresetId] = useState<string | null>(null);
  const [renamingId, setRenamingId] = useState<string | null>(null);
  const [renameText, setRenameText] = useState("");
  const [brokenPreset, setBrokenPreset] = useState<SavedSearch | null>(null);
  const [busy, setBusy] = useState(false);

  const populateFromDraft = useCallback(
    (draft: SearchFilterDraft, nextScope: string, autoExpandMore: boolean) => {
      setFromText(draft.from.join(", "));
      setExcludeFrom(draft.exclude_from);
      setToText(draft.to.join(", "));
      setCcText(draft.cc.join(", "));
      setSubjectText(draft.subject.join(" "));
      setKeywordsText(
        draft.keywords
          .map((k) => (/\s/.test(k) ? `"${k.replace(/"/g, '\\"')}"` : k))
          .join(" "),
      );
      setExcludeText(
        draft.exclude_terms
          .map((k) => (/\s/.test(k) ? `"${k.replace(/"/g, '\\"')}"` : k))
          .join(" "),
      );

      if (!draft.after && !draft.before) {
        setDateMode("any");
        setAfterDate("");
        setBeforeDate("");
      } else if (draft.after === "7d" && !draft.before) {
        setDateMode("7d");
        setAfterDate("");
        setBeforeDate("");
      } else if (draft.after === "30d" && !draft.before) {
        setDateMode("30d");
        setAfterDate("");
        setBeforeDate("");
      } else {
        setDateMode("custom");
        setAfterDate(draft.after ?? "");
        setBeforeDate(draft.before ?? "");
      }

      setScopeVal(nextScope);
      setTextFolderOp(draft.folder);
      setLabelVal(draft.label ?? "");
      setIsUnread(draft.is_unread);
      setIsStarred(draft.is_starred);
      setHasAttachment(draft.has_attachment);
      setFilenameText(draft.filenames.join(", "));

      const quickFts = draft.filetypes.filter((ft) => QUICK_FILETYPE_SET.has(ft.toLowerCase()));
      const extraExts = draft.filetypes.filter((ft) => !QUICK_FILETYPE_SET.has(ft.toLowerCase()));
      setSelectedFiletypes(quickFts);
      setCustomExtText(extraExts.join(", "));

      const lg = splitSizeInput(draft.larger);
      setLargerNum(lg.num);
      setLargerUnit(lg.unit);
      const sm = splitSizeInput(draft.smaller);
      setSmallerNum(sm.num);
      setSmallerUnit(sm.unit);

      if (autoExpandMore) {
        setMoreExpanded(initialMoreExpanded || countMoreSectionFilters(draft) > 0);
      }
    },
    [initialMoreExpanded],
  );

  // Sync form from backend parser every time popover opens
  useEffect(() => {
    if (!open) return;
    setSavingOpen(false);
    setSaveName("");
    setEditingPresetId(null);
    setRenamingId(null);
    setRenameText("");
    if (getPreviewQueryParam("brokenPreset") === "1") {
      setBrokenPreset(savedSearches.find((s) => s.scope_status !== "valid") ?? null);
    } else {
      setBrokenPreset(null);
    }

    const seq = ++parseSeqRef.current;
    const initScope = encodeScopeSelect(currentScope, activeAccountId, activeFolderId);
    setScopeVal(initScope);

    if (!currentQuery.trim()) {
      populateFromDraft(EMPTY_SEARCH_FILTER_DRAFT, initScope, true);
    } else {
      void api
        .parseSearchQuery(currentQuery)
        .then((res) => {
          if (parseSeqRef.current !== seq) return;
          populateFromDraft(res.draft, initScope, true);
        })
        .catch(() => {
          if (parseSeqRef.current !== seq) return;
          populateFromDraft(EMPTY_SEARCH_FILTER_DRAFT, initScope, true);
        });
    }

    window.setTimeout(() => {
      firstInputRef.current?.focus();
    }, 20);
  }, [open, currentQuery, currentScope, activeAccountId, activeFolderId, populateFromDraft]);

  useEffect(() => {
    if (savingOpen) {
      window.setTimeout(() => saveNameInputRef.current?.focus(), 0);
    }
  }, [savingOpen]);

  useEffect(() => {
    if (renamingId) {
      window.setTimeout(() => {
        renameInputRef.current?.focus();
        renameInputRef.current?.select();
      }, 0);
    }
  }, [renamingId]);

  // Close on outside click
  useEffect(() => {
    if (!open) return;
    const onDocMouseDown = (e: MouseEvent) => {
      const target = e.target as HTMLElement | null;
      if (!target) return;
      if (panelRef.current?.contains(target)) return;
      if (target.closest("[data-search-filter-trigger]")) return;
      onClose();
    };
    document.addEventListener("mousedown", onDocMouseDown);
    return () => document.removeEventListener("mousedown", onDocMouseDown);
  }, [open, onClose]);

  const buildDraftFromForm = useCallback((): SearchFilterDraft => {
    let after: string | null = null;
    let before: string | null = null;
    if (dateMode === "7d") {
      after = "7d";
    } else if (dateMode === "30d") {
      after = "30d";
    } else if (dateMode === "custom") {
      after = afterDate.trim() || null;
      before = beforeDate.trim() || null;
    }

    const customExts = splitListField(customExtText)
      .map((s) => s.replace(/^\.+/, "").toLowerCase())
      .filter(Boolean);
    const filetypes = Array.from(new Set([...selectedFiletypes, ...customExts]));

    const cleanLarger = largerNum.trim() ? `${largerNum.trim()}${largerUnit}` : null;
    const cleanSmaller = smallerNum.trim() ? `${smallerNum.trim()}${smallerUnit}` : null;

    const decodedScope = decodeScopeSelect(scopeVal);
    // When user picked an explicit account/folder scope in the dropdown, clear any conflicting `folder:` text operator.
    const folderOp = decodedScope.scope === "folder" ? null : textFolderOp;

    return {
      from: splitListField(fromText),
      exclude_from: excludeFrom,
      to: splitListField(toText),
      cc: splitListField(ccText),
      subject: subjectText.trim() ? [subjectText.trim()] : [],
      keywords: splitSpaceKeywords(keywordsText),
      exclude_terms: splitSpaceKeywords(excludeText),
      after,
      before,
      folder: folderOp,
      label: labelVal.trim() || null,
      is_unread: isUnread,
      is_starred: isStarred,
      has_attachment: hasAttachment,
      filenames: splitListField(filenameText),
      filetypes,
      larger: cleanLarger,
      smaller: cleanSmaller,
    };
  }, [
    dateMode,
    afterDate,
    beforeDate,
    customExtText,
    selectedFiletypes,
    largerNum,
    largerUnit,
    smallerNum,
    smallerUnit,
    scopeVal,
    textFolderOp,
    fromText,
    excludeFrom,
    toText,
    ccText,
    subjectText,
    keywordsText,
    excludeText,
    labelVal,
    isUnread,
    isStarred,
    hasAttachment,
    filenameText,
  ]);

  const hiddenMoreCount = useMemo(() => {
    let n = 0;
    if (toText.trim()) n += 1;
    if (ccText.trim()) n += 1;
    if (keywordsText.trim()) n += 1;
    if (excludeText.trim()) n += 1;
    if (labelVal.trim()) n += 1;
    if (filenameText.trim()) n += 1;
    if (customExtText.trim()) n += 1;
    if (largerNum.trim()) n += 1;
    if (smallerNum.trim()) n += 1;
    if (dateMode === "custom" && (afterDate.trim() || beforeDate.trim())) n += 1;
    return n;
  }, [
    toText,
    ccText,
    keywordsText,
    excludeText,
    labelVal,
    filenameText,
    customExtText,
    largerNum,
    smallerNum,
    dateMode,
    afterDate,
    beforeDate,
  ]);

  const handleApply = useCallback(async () => {
    if (busy) return;
    setBusy(true);
    try {
      const draft = buildDraftFromForm();
      const query = await api.formatSearchQuery(draft);
      const decoded = decodeScopeSelect(scopeVal);
      onApply({
        query,
        scope: decoded.scope,
        accountId: decoded.accountId,
        folderId: decoded.folderId,
      });
      onClose();
    } finally {
      setBusy(false);
    }
  }, [busy, buildDraftFromForm, scopeVal, onApply, onClose]);

  const handleSaveCurrentPreset = useCallback(async () => {
    const cleanName = saveName.trim();
    if (!cleanName || busy) return;
    setBusy(true);
    try {
      const draft = buildDraftFromForm();
      const query = await api.formatSearchQuery(draft);
      const decoded = decodeScopeSelect(scopeVal);
      const saved = await onSavePreset({
        id: editingPresetId,
        name: cleanName,
        query,
        accountId: decoded.accountId,
        folderId: decoded.folderId,
      });
      if (saved) {
        setSavingOpen(false);
        setSaveName("");
        setEditingPresetId(null);
        setBrokenPreset(null);
      }
    } finally {
      setBusy(false);
    }
  }, [saveName, busy, buildDraftFromForm, scopeVal, onSavePreset, editingPresetId]);

  const handleReset = useCallback(() => {
    populateFromDraft(EMPTY_SEARCH_FILTER_DRAFT, "all", false);
    setBrokenPreset(null);
    setEditingPresetId(null);
  }, [populateFromDraft]);

  const handleClickPreset = useCallback(
    (preset: SavedSearch) => {
      if (preset.scope_status !== "valid") {
        // Never silently widen a deleted account/folder preset into All Mail!
        setBrokenPreset(preset);
        return;
      }
      setBrokenPreset(null);
      const scope: SearchScope = preset.folder_id
        ? "folder"
        : preset.account_id
          ? "account"
          : "all";
      onApply({
        query: preset.query,
        scope,
        accountId: preset.account_id,
        folderId: preset.folder_id,
      });
      onClose();
    },
    [onApply, onClose],
  );

  const handleStartFixBrokenPreset = useCallback(
    async (preset: SavedSearch) => {
      try {
        const parsed = await api.parseSearchQuery(preset.query);
        const fallbackScope =
          preset.scope_status === "missing_folder" &&
          preset.account_id &&
          accounts.some((a) => a.id === preset.account_id)
            ? `account:${preset.account_id}`
            : "all";
        populateFromDraft(parsed.draft, fallbackScope, true);
      } catch {
        populateFromDraft(EMPTY_SEARCH_FILTER_DRAFT, "all", false);
      }
      setEditingPresetId(preset.id);
      setSaveName(preset.name);
      setSavingOpen(true);
      setBrokenPreset(null);
    },
    [accounts, populateFromDraft],
  );

  const toggleFiletype = (ft: string) => {
    setSelectedFiletypes((prev) =>
      prev.includes(ft) ? prev.filter((x) => x !== ft) : [...prev, ft],
    );
  };

  if (!open) return null;

  return (
    <div
      ref={panelRef}
      className="rf-filter-popover"
      role="dialog"
      aria-label={t("search.filterPanelAria")}
      onKeyDown={(e) => {
        if (e.nativeEvent.isComposing || e.keyCode === 229) return;
        if (e.key === "Escape") {
          e.preventDefault();
          e.stopPropagation();
          if (renamingId) {
            setRenamingId(null);
            setRenameText("");
          } else if (savingOpen) {
            setSavingOpen(false);
            setEditingPresetId(null);
          } else if (brokenPreset) {
            setBrokenPreset(null);
          } else {
            onClose();
          }
        }
      }}
    >
      <div className="rf-filter-popover-header">
        <span className="rf-filter-popover-title">{t("search.panelTitle")}</span>
        <button
          type="button"
          className="rf-icon-btn"
          style={{ width: 22, height: 22 }}
          onClick={onClose}
          aria-label={t("common.close")}
        >
          <X size={13} />
        </button>
      </div>

      {/* Saved Presets Strip */}
      {savedSearches.length > 0 && (
        <div className="rf-saved-presets-bar" aria-label={t("search.savedTitle")}>
          <span className="rf-saved-presets-label">
            <Bookmark size={11} />
            <span>{t("search.savedTitle")}</span>
          </span>
          <div className="rf-saved-presets-list">
            {savedSearches.map((preset) => {
              const isBroken = preset.scope_status !== "valid";
              if (renamingId === preset.id) {
                return (
                  <div key={preset.id} className="rf-saved-rename-inline">
                    <input
                      ref={renameInputRef}
                      type="text"
                      className="rf-filter-input rf-filter-input-xs"
                      value={renameText}
                      onChange={(e) => setRenameText(e.target.value)}
                      onKeyDown={(e) => {
                        if (e.nativeEvent.isComposing || e.keyCode === 229) return;
                        if (e.key === "Enter") {
                          e.preventDefault();
                          const trimmed = renameText.trim();
                          if (trimmed) {
                            void onRenamePreset(preset.id, trimmed).then(() => {
                              setRenamingId(null);
                              setRenameText("");
                            });
                          }
                        }
                      }}
                    />
                    <button
                      type="button"
                      className="rf-icon-btn"
                      style={{ width: 20, height: 20 }}
                      aria-label={t("common.save")}
                      onClick={() => {
                        const trimmed = renameText.trim();
                        if (trimmed) {
                          void onRenamePreset(preset.id, trimmed).then(() => {
                            setRenamingId(null);
                            setRenameText("");
                          });
                        }
                      }}
                    >
                      <Check size={11} />
                    </button>
                  </div>
                );
              }
              return (
                <div
                  key={preset.id}
                  className={`rf-saved-pill${isBroken ? " is-broken" : ""}`}
                >
                  <button
                    type="button"
                    className="rf-saved-pill-main"
                    onClick={() => handleClickPreset(preset)}
                    title={
                      isBroken
                        ? preset.scope_status === "missing_account"
                          ? t("search.savedMissingAccountTag")
                          : t("search.savedMissingFolderTag")
                        : preset.query || preset.folder_label || preset.account_label
                    }
                  >
                    {isBroken && <AlertTriangle size={11} className="rf-saved-warn-icon" />}
                    <span>{preset.name}</span>
                  </button>
                  <span className="rf-saved-pill-actions">
                    <button
                      type="button"
                      className="rf-saved-pill-icon"
                      aria-label={t("search.renameAria", { name: preset.name })}
                      title={t("search.renameAria", { name: preset.name })}
                      onClick={(e) => {
                        e.stopPropagation();
                        setRenamingId(preset.id);
                        setRenameText(preset.name);
                      }}
                    >
                      <Pencil size={10} />
                    </button>
                    <button
                      type="button"
                      className="rf-saved-pill-icon danger"
                      aria-label={t("search.deleteAria", { name: preset.name })}
                      title={t("search.deleteAria", { name: preset.name })}
                      onClick={(e) => {
                        e.stopPropagation();
                        if (brokenPreset?.id === preset.id) setBrokenPreset(null);
                        void onDeletePreset(preset.id);
                      }}
                    >
                      <Trash2 size={10} />
                    </button>
                  </span>
                </div>
              );
            })}
          </div>
        </div>
      )}

      {/* Deleted account/folder explicit resolution prompt (never silently widens to All Mail) */}
      {brokenPreset && (
        <div className="rf-saved-broken-banner" role="alert">
          <div className="rf-saved-broken-text">
            <AlertTriangle size={13} style={{ flexShrink: 0, marginTop: 1 }} />
            <span>
              {brokenPreset.scope_status === "missing_account"
                ? t("search.savedMissingAccountDesc", {
                    name: brokenPreset.name,
                    scope: brokenPreset.account_label || brokenPreset.account_id || "",
                  })
                : t("search.savedMissingFolderDesc", {
                    name: brokenPreset.name,
                    scope: brokenPreset.folder_label || brokenPreset.folder_id || "",
                  })}
            </span>
          </div>
          <div className="rf-saved-broken-actions">
            <button
              type="button"
              className="rf-chip active"
              onClick={() => void handleStartFixBrokenPreset(brokenPreset)}
            >
              {t("search.savedUpdateScopeBtn")}
            </button>
            <button
              type="button"
              className="rf-chip"
              onClick={() => {
                onApply({
                  query: brokenPreset.query,
                  scope: "all",
                  accountId: null,
                  folderId: null,
                });
                setBrokenPreset(null);
                onClose();
              }}
            >
              {t("search.savedRunAllOnceBtn")}
            </button>
            <button
              type="button"
              className="rf-chip"
              onClick={() => {
                const targetId = brokenPreset.id;
                setBrokenPreset(null);
                void onDeletePreset(targetId);
              }}
            >
              {t("search.savedDeleteBrokenBtn")}
            </button>
          </div>
        </div>
      )}

      {/* Scrollable Form Body + Pinned Footer */}
      <form
        className="rf-filter-popover-form"
        onSubmit={(e) => {
          e.preventDefault();
          void handleApply();
        }}
      >
        <div className="rf-filter-popover-body">
        <div className="rf-filter-grid">
          <label className="rf-filter-field">
            <span className="rf-filter-label">{t("search.fieldFrom")}</span>
            <input
              ref={firstInputRef}
              type="text"
              className="rf-filter-input"
              value={fromText}
              onChange={(e) => setFromText(e.target.value)}
              placeholder={t("search.fieldFromPlaceholder")}
            />
          </label>

          <label className="rf-filter-field">
            <span className="rf-filter-label">{t("search.fieldSubject")}</span>
            <input
              type="text"
              className="rf-filter-input"
              value={subjectText}
              onChange={(e) => setSubjectText(e.target.value)}
              placeholder={t("search.fieldSubjectPlaceholder")}
            />
          </label>
        </div>

        {/* Date quick pills */}
        <div className="rf-filter-row">
          <span className="rf-filter-label">{t("search.fieldDate")}</span>
          <div className="rf-filter-pills" role="radiogroup" aria-label={t("search.fieldDate")}>
            {(
              [
                ["any", t("search.dateAny")],
                ["7d", t("search.date7d")],
                ["30d", t("search.date30d")],
                ["custom", t("search.dateCustom")],
              ] as const
            ).map(([val, lbl]) => (
              <button
                key={val}
                type="button"
                role="radio"
                aria-checked={dateMode === val}
                className={`rf-chip${dateMode === val ? " active" : ""}`}
                onClick={() => {
                  setDateMode(val);
                  if (val === "custom") setMoreExpanded(true);
                }}
              >
                {lbl}
              </button>
            ))}
          </div>
        </div>

        {/* Scope / Folder selector (binds explicit account_id + folder_id, avoiding folder: name collisions) */}
        <label className="rf-filter-field">
          <span className="rf-filter-label">{t("search.fieldScope")}</span>
          <select
            className="rf-filter-select"
            value={scopeVal}
            onChange={(e) => setScopeVal(e.target.value)}
            aria-label={t("search.fieldScope")}
          >
            <option value="all">{t("search.scopeAllMail")}</option>
            {accounts.map((acct) => {
              const folders = foldersByAccount[acct.id] ?? [];
              const acctLabel = acct.display_name || acct.email;
              return (
                <optgroup key={acct.id} label={acctLabel}>
                  <option value={`account:${acct.id}`}>
                    {acctLabel}
                    {t("search.scopeAccountSuffix")}
                  </option>
                  {folders.map((fld) => (
                    <option key={fld.id} value={`folder:${acct.id}:${fld.id}`}>
                      {acctLabel} / {fld.display_name || fld.imap_name}
                    </option>
                  ))}
                </optgroup>
              );
            })}
          </select>
        </label>

        {/* Status & Attachment toggles */}
        <div className="rf-filter-row">
          <span className="rf-filter-label">{t("search.fieldFlags")}</span>
          <div className="rf-filter-pills">
            <button
              type="button"
              className={`rf-chip${isUnread === true ? " active" : ""}`}
              aria-pressed={isUnread === true}
              onClick={() => setIsUnread((v) => (v === true ? null : true))}
            >
              {t("search.flagUnread")}
            </button>
            <button
              type="button"
              className={`rf-chip${isUnread === false ? " active" : ""}`}
              aria-pressed={isUnread === false}
              onClick={() => setIsUnread((v) => (v === false ? null : false))}
            >
              {t("search.flagRead")}
            </button>
            <button
              type="button"
              className={`rf-chip${isStarred === true ? " active" : ""}`}
              aria-pressed={isStarred === true}
              onClick={() => setIsStarred((v) => (v === true ? null : true))}
            >
              {t("search.flagStarred")}
            </button>
            <button
              type="button"
              className={`rf-chip${hasAttachment === true ? " active" : ""}`}
              aria-pressed={hasAttachment === true}
              onClick={() => setHasAttachment((v) => (v === true ? null : true))}
            >
              {t("search.flagHasAttach")}
            </button>
          </div>
        </div>

        {/* Attachment type quick pills */}
        <div className="rf-filter-row">
          <span className="rf-filter-label">{t("search.fieldFiletype")}</span>
          <div className="rf-filter-pills">
            {(
              [
                ["pdf", "PDF"],
                ["word", "Word"],
                ["excel", "Excel"],
                ["ppt", "PPT"],
                ["image", t("search.ftImage")],
                ["archive", t("search.ftArchive")],
              ] as const
            ).map(([ft, lbl]) => (
              <button
                key={ft}
                type="button"
                className={`rf-chip${selectedFiletypes.includes(ft) ? " active" : ""}`}
                aria-pressed={selectedFiletypes.includes(ft)}
                onClick={() => toggleFiletype(ft)}
              >
                {lbl}
              </button>
            ))}
          </div>
        </div>

        {/* Progressive disclosure toggle: More conditions */}
        <button
          type="button"
          className="rf-filter-more-toggle"
          aria-expanded={moreExpanded}
          onClick={() => setMoreExpanded((v) => !v)}
        >
          {moreExpanded ? <ChevronDown size={13} /> : <ChevronRight size={13} />}
          <span>{moreExpanded ? t("search.lessFilters") : t("search.moreFilters")}</span>
          {!moreExpanded && hiddenMoreCount > 0 && (
            <span className="rf-filter-more-badge tabular">{hiddenMoreCount}</span>
          )}
        </button>

        {moreExpanded && (
          <div className="rf-filter-more-section">
            <div className="rf-filter-grid">
              <label className="rf-filter-field">
                <span className="rf-filter-label">{t("search.fieldTo")}</span>
                <input
                  type="text"
                  className="rf-filter-input"
                  value={toText}
                  onChange={(e) => setToText(e.target.value)}
                  placeholder={t("search.fieldToPlaceholder")}
                />
              </label>

              <label className="rf-filter-field">
                <span className="rf-filter-label">{t("search.fieldCc")}</span>
                <input
                  type="text"
                  className="rf-filter-input"
                  value={ccText}
                  onChange={(e) => setCcText(e.target.value)}
                  placeholder={t("search.fieldCcPlaceholder")}
                />
              </label>

              <label className="rf-filter-field">
                <span className="rf-filter-label">{t("search.fieldKeywords")}</span>
                <input
                  type="text"
                  className="rf-filter-input"
                  value={keywordsText}
                  onChange={(e) => setKeywordsText(e.target.value)}
                  placeholder={t("search.fieldKeywordsPlaceholder")}
                />
              </label>

              <label className="rf-filter-field">
                <span className="rf-filter-label">{t("search.fieldExclude")}</span>
                <input
                  type="text"
                  className="rf-filter-input"
                  value={excludeText}
                  onChange={(e) => setExcludeText(e.target.value)}
                  placeholder={t("search.fieldExcludePlaceholder")}
                />
              </label>

              <label className="rf-filter-field">
                <span className="rf-filter-label">{t("search.dateFrom")}</span>
                <input
                  type="date"
                  className="rf-filter-input"
                  value={/^\d{4}-\d{2}-\d{2}$/.test(afterDate) ? afterDate : ""}
                  onChange={(e) => {
                    setAfterDate(e.target.value);
                    if (e.target.value) setDateMode("custom");
                  }}
                />
              </label>

              <label className="rf-filter-field">
                <span className="rf-filter-label">{t("search.dateTo")}</span>
                <input
                  type="date"
                  className="rf-filter-input"
                  value={/^\d{4}-\d{2}-\d{2}$/.test(beforeDate) ? beforeDate : ""}
                  onChange={(e) => {
                    setBeforeDate(e.target.value);
                    if (e.target.value) setDateMode("custom");
                  }}
                />
              </label>

              <label className="rf-filter-field">
                <span className="rf-filter-label">{t("search.fieldLabel")}</span>
                <select
                  className="rf-filter-select"
                  value={labelVal}
                  onChange={(e) => setLabelVal(e.target.value)}
                  aria-label={t("search.fieldLabel")}
                >
                  <option value="">{t("search.labelAny")}</option>
                  {labels.map((l) => (
                    <option key={l.id} value={l.name}>
                      {l.name}
                    </option>
                  ))}
                </select>
              </label>

              <label className="rf-filter-field">
                <span className="rf-filter-label">{t("search.fieldFilename")}</span>
                <input
                  type="text"
                  className="rf-filter-input"
                  value={filenameText}
                  onChange={(e) => setFilenameText(e.target.value)}
                  placeholder={t("search.fieldFilenamePlaceholder")}
                />
              </label>

              <label className="rf-filter-field">
                <span className="rf-filter-label">{t("search.fieldCustomExt")}</span>
                <input
                  type="text"
                  className="rf-filter-input"
                  value={customExtText}
                  onChange={(e) => setCustomExtText(e.target.value)}
                  placeholder={t("search.fieldCustomExtPlaceholder")}
                />
              </label>

              <div className="rf-filter-field">
                <span className="rf-filter-label">{t("search.fieldSize")}</span>
                <div className="rf-filter-size-row">
                  <div className="rf-filter-size-pair">
                    <span className="rf-filter-size-tag">{t("search.sizeLarger")}</span>
                    <input
                      type="text"
                      inputMode="decimal"
                      className="rf-filter-input rf-filter-size-input"
                      aria-label={t("search.sizeLarger")}
                      value={largerNum}
                      onChange={(e) => setLargerNum(e.target.value)}
                      placeholder={t("search.sizePlaceholder")}
                    />
                    <select
                      className="rf-filter-select rf-filter-unit-select"
                      aria-label={`${t("search.sizeLarger")} unit`}
                      value={largerUnit}
                      onChange={(e) => setLargerUnit(e.target.value as SizeUnit)}
                    >
                      <option value="K">KB</option>
                      <option value="M">MB</option>
                    </select>
                  </div>
                  <div className="rf-filter-size-pair">
                    <span className="rf-filter-size-tag">{t("search.sizeSmaller")}</span>
                    <input
                      type="text"
                      inputMode="decimal"
                      className="rf-filter-input rf-filter-size-input"
                      aria-label={t("search.sizeSmaller")}
                      value={smallerNum}
                      onChange={(e) => setSmallerNum(e.target.value)}
                      placeholder={t("search.sizePlaceholder")}
                    />
                    <select
                      className="rf-filter-select rf-filter-unit-select"
                      aria-label={`${t("search.sizeSmaller")} unit`}
                      value={smallerUnit}
                      onChange={(e) => setSmallerUnit(e.target.value as SizeUnit)}
                    >
                      <option value="K">KB</option>
                      <option value="M">MB</option>
                    </select>
                  </div>
                </div>
              </div>
            </div>
          </div>
        )}
        </div>

        {/* Inline save-as-preset row */}
        {savingOpen && (
          <div className="rf-filter-save-row">
            <input
              ref={saveNameInputRef}
              type="text"
              className="rf-filter-input"
              value={saveName}
              onChange={(e) => setSaveName(e.target.value)}
              placeholder={t("search.saveNamePlaceholder")}
              onKeyDown={(e) => {
                if (e.nativeEvent.isComposing || e.keyCode === 229) return;
                if (e.key === "Enter") {
                  e.preventDefault();
                  void handleSaveCurrentPreset();
                }
              }}
            />
            <button
              type="button"
              className="rf-btn-primary"
              disabled={!saveName.trim() || busy}
              onClick={() => void handleSaveCurrentPreset()}
            >
              {t("search.saveConfirmBtn")}
            </button>
          </div>
        )}

        {/* Footer actions */}
        <div className="rf-filter-popover-footer">
          <div className="rf-filter-footer-left">
            <button type="button" className="rf-btn-ghost" onClick={handleReset}>
              <RotateCcw size={12} />
              <span>{t("search.resetBtn")}</span>
            </button>
            <button
              type="button"
              className="rf-btn-ghost"
              onClick={() => {
                setSavingOpen((v) => !v);
                setEditingPresetId(null);
              }}
            >
              <Bookmark size={12} />
              <span>{t("search.saveCurrentBtn")}</span>
            </button>
          </div>
          <div className="rf-filter-footer-right">
            <button type="button" className="rf-btn-secondary" onClick={onClose}>
              {t("search.cancelBtn")}
            </button>
            <button type="submit" className="rf-btn-primary" disabled={busy}>
              {t("search.applyBtn")}
            </button>
          </div>
        </div>
      </form>
    </div>
  );
}
