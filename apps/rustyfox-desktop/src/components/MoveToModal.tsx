import { useEffect, useMemo, useRef, useState } from "react";
import {
  Archive,
  Clock,
  FileText,
  Folder as FolderIcon,
  FolderInput,
  Inbox,
  Search,
  Send,
  ShieldAlert,
  Trash2,
  X,
} from "lucide-react";
import { acquireScrollLock, useAnimatedPresence } from "../hooks/useAnimatedPresence";
import { localizeFolderName, useI18n } from "../i18n";
import type { Account, Folder } from "../types";
import { FOLDER_ROLE_RANK } from "./Sidebar";

const RECENT_MOVE_FOLDERS_KEY = "rf.recentMoveFolders";
const MAX_RECENT_MOVE_FOLDERS = 5;

export function readRecentMoveFolderIds(): string[] {
  try {
    const raw = localStorage.getItem(RECENT_MOVE_FOLDERS_KEY);
    if (!raw) return [];
    const parsed: unknown = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    return parsed
      .filter((x): x is string => typeof x === "string" && x.length > 0)
      .slice(0, MAX_RECENT_MOVE_FOLDERS);
  } catch {
    return [];
  }
}

export function recordRecentMoveFolder(folderId: string): string[] {
  const prev = readRecentMoveFolderIds();
  const next = [folderId, ...prev.filter((id) => id !== folderId)].slice(
    0,
    MAX_RECENT_MOVE_FOLDERS,
  );
  try {
    localStorage.setItem(RECENT_MOVE_FOLDERS_KEY, JSON.stringify(next));
  } catch {
    // Ignore storage quota errors
  }
  return next;
}

function folderIcon(role: Folder["role"]) {
  switch (role) {
    case "inbox":
      return <Inbox size={13} />;
    case "sent":
      return <Send size={13} />;
    case "drafts":
      return <FileText size={13} />;
    case "archive":
      return <Archive size={13} />;
    case "junk":
      return <ShieldAlert size={13} />;
    case "trash":
      return <Trash2 size={13} />;
    default:
      return <FolderIcon size={13} />;
  }
}

export interface MoveToModalProps {
  open: boolean;
  targetCount: number;
  allMatching?: boolean;
  accounts: Account[];
  folders: Folder[];
  targetAccountIds: string[];
  currentFolderId?: string | null;
  onSelectFolder: (folderId: string) => Promise<void> | void;
  onClose: () => void;
}

interface FolderChoice {
  folder: Folder;
  accountName: string;
  label: string;
  section: "recent" | "all";
  disabled: boolean;
}

export function MoveToModal({
  open,
  targetCount,
  allMatching = false,
  accounts,
  folders,
  targetAccountIds,
  currentFolderId = null,
  onSelectFolder,
  onClose,
}: MoveToModalProps) {
  const { t, lang } = useI18n();
  const { mounted, state, onTransitionEnd } = useAnimatedPresence(open);
  const inputRef = useRef<HTMLInputElement | null>(null);
  const itemRefs = useRef<Array<HTMLButtonElement | null>>([]);
  const previousFocusRef = useRef<HTMLElement | null>(null);

  const [query, setQuery] = useState("");
  const [recentIds, setRecentIds] = useState<string[]>([]);
  const [activeIdx, setActiveIdx] = useState(0);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (!open) return;
    previousFocusRef.current = document.activeElement as HTMLElement | null;
    setQuery("");
    setActiveIdx(0);
    setBusy(false);
    setRecentIds(readRecentMoveFolderIds());
    const releaseLock = acquireScrollLock();
    const timer = window.setTimeout(() => {
      inputRef.current?.focus();
    }, 0);
    return () => {
      window.clearTimeout(timer);
      releaseLock();
      previousFocusRef.current?.focus();
    };
  }, [open]);

  const accountMap = useMemo(() => new Map(accounts.map((a) => [a.id, a])), [accounts]);
  const singleAccountMode = targetAccountIds.length === 1;
  const scopedAccountSet = useMemo(
    () => (targetAccountIds.length > 0 ? new Set(targetAccountIds) : null),
    [targetAccountIds],
  );

  const candidateFolders = useMemo(() => {
    const filtered = folders.filter((f) => {
      if (f.role === "drafts") return false;
      if (scopedAccountSet && !scopedAccountSet.has(f.account_id)) return false;
      return true;
    });
    return [...filtered].sort((a, b) => {
      if (a.account_id !== b.account_id) {
        const na = accountMap.get(a.account_id)?.display_name ?? a.account_id;
        const nb = accountMap.get(b.account_id)?.display_name ?? b.account_id;
        return na.localeCompare(nb, lang);
      }
      const rDiff = FOLDER_ROLE_RANK[a.role] - FOLDER_ROLE_RANK[b.role];
      if (rDiff !== 0) return rDiff;
      return localizeFolderName(a.role, a.display_name, lang).localeCompare(
        localizeFolderName(b.role, b.display_name, lang),
        lang,
        { numeric: true, sensitivity: "base" },
      );
    });
  }, [folders, scopedAccountSet, accountMap, lang]);

  const choices: FolderChoice[] = useMemo(() => {
    const needle = query.trim().toLowerCase();
    const toChoice = (folder: Folder, section: "recent" | "all"): FolderChoice => {
      const accountName = accountMap.get(folder.account_id)?.display_name ?? "";
      const label = localizeFolderName(folder.role, folder.display_name, lang);
      const disabled = Boolean(
        currentFolderId && singleAccountMode && folder.id === currentFolderId,
      );
      return { folder, accountName, label, section, disabled };
    };

    if (needle) {
      return candidateFolders
        .map((f) => toChoice(f, "all"))
        .filter((c) => {
          const hay = `${c.label} ${c.folder.display_name} ${c.accountName}`.toLowerCase();
          return hay.includes(needle);
        });
    }

    const byId = new Map(candidateFolders.map((f) => [f.id, f]));
    const recentChoices: FolderChoice[] = [];
    const seenRecent = new Set<string>();
    for (const rid of recentIds) {
      const fld = byId.get(rid);
      if (!fld) continue;
      if (currentFolderId && singleAccountMode && fld.id === currentFolderId) continue;
      seenRecent.add(fld.id);
      recentChoices.push(toChoice(fld, "recent"));
    }

    const allChoices = candidateFolders
      .filter((f) => !seenRecent.has(f.id))
      .map((f) => toChoice(f, "all"));

    return [...recentChoices, ...allChoices];
  }, [candidateFolders, query, recentIds, accountMap, lang, currentFolderId, singleAccountMode]);

  useEffect(() => {
    const firstEnabled = choices.findIndex((c) => !c.disabled);
    setActiveIdx(firstEnabled >= 0 ? firstEnabled : 0);
  }, [query, open, choices.length]);

  useEffect(() => {
    itemRefs.current[activeIdx]?.scrollIntoView?.({ block: "nearest" });
  }, [activeIdx]);

  const handlePick = async (choice: FolderChoice) => {
    if (choice.disabled || busy) return;
    setBusy(true);
    try {
      recordRecentMoveFolder(choice.folder.id);
      await onSelectFolder(choice.folder.id);
      onClose();
    } finally {
      setBusy(false);
    }
  };

  const moveCursor = (delta: number) => {
    if (choices.length === 0) return;
    let next = activeIdx;
    for (let step = 0; step < choices.length; step += 1) {
      next = (next + delta + choices.length) % choices.length;
      if (!choices[next].disabled) {
        setActiveIdx(next);
        return;
      }
    }
  };

  if (!mounted) return null;

  const recentChoices = choices.filter((c) => c.section === "recent");
  const allChoices = choices.filter((c) => c.section === "all");
  const multiAccountHint = !singleAccountMode && targetAccountIds.length > 1;

  return (
    <div
      className="rf-modal-backdrop"
      data-state={state}
      onClick={() => !busy && onClose()}
      onTransitionEnd={onTransitionEnd}
    >
      <div
        className="rf-modal-box rf-moveto-modal"
        data-state={state}
        role="dialog"
        aria-modal="true"
        aria-label={t("moveTo.title")}
        onClick={(e) => e.stopPropagation()}
        onKeyDown={(e) => {
          if (e.nativeEvent.isComposing || e.keyCode === 229) return;
          if (e.key === "Escape") {
            e.preventDefault();
            e.stopPropagation();
            if (!busy) onClose();
          } else if (e.key === "ArrowDown") {
            e.preventDefault();
            moveCursor(1);
          } else if (e.key === "ArrowUp") {
            e.preventDefault();
            moveCursor(-1);
          } else if (e.key === "Home") {
            e.preventDefault();
            const first = choices.findIndex((c) => !c.disabled);
            if (first >= 0) setActiveIdx(first);
          } else if (e.key === "End") {
            e.preventDefault();
            for (let i = choices.length - 1; i >= 0; i -= 1) {
              if (!choices[i].disabled) {
                setActiveIdx(i);
                break;
              }
            }
          } else if (e.key === "Enter") {
            e.preventDefault();
            const picked = choices[activeIdx];
            if (picked && !picked.disabled) {
              void handlePick(picked);
            }
          }
        }}
      >
        <div className="rf-moveto-header">
          <div style={{ display: "inline-flex", alignItems: "center", gap: 6, minWidth: 0 }}>
            <FolderInput size={14} />
            <strong style={{ fontSize: 13 }}>{t("moveTo.title")}</strong>
            <span className="mono tabular" style={{ fontSize: 11, color: "var(--ink-tertiary)" }}>
              {allMatching
                ? t("list.selectedAllMatching", { count: targetCount })
                : t("moveTo.countLabel", { count: targetCount })}
            </span>
          </div>
          <button
            type="button"
            className="rf-icon-btn"
            style={{ width: 24, height: 24 }}
            onClick={() => !busy && onClose()}
            aria-label={t("common.close")}
          >
            <X size={13} />
          </button>
        </div>

        <div className="rf-moveto-search">
          <Search size={13} style={{ color: "var(--ink-tertiary)", flexShrink: 0 }} />
          <input
            ref={inputRef}
            className="rf-search-input"
            aria-label={t("moveTo.searchAria")}
            placeholder={t("moveTo.searchPlaceholder")}
            value={query}
            onChange={(e) => setQuery(e.target.value)}
          />
          {query && (
            <button
              type="button"
              className="rf-icon-btn"
              style={{ width: 20, height: 20 }}
              onClick={() => setQuery("")}
              aria-label={t("titlebar.clearSearchAria")}
            >
              <X size={11} />
            </button>
          )}
        </div>

        {multiAccountHint && (
          <div className="rf-moveto-note">{t("moveTo.multiAccountHint")}</div>
        )}

        <div className="rf-moveto-list" role="listbox" aria-label={t("moveTo.listAria")}>
          {choices.length === 0 ? (
            <div className="rf-moveto-empty">{t("moveTo.empty")}</div>
          ) : (
            <>
              {recentChoices.length > 0 && (
                <div className="rf-moveto-group-label">
                  <Clock size={11} />
                  <span>{t("moveTo.recentHeading")}</span>
                </div>
              )}
              {recentChoices.map((choice, idx) => (
                <button
                  key={`recent_${choice.folder.id}`}
                  ref={(el) => {
                    itemRefs.current[idx] = el;
                  }}
                  type="button"
                  role="option"
                  aria-selected={activeIdx === idx}
                  disabled={choice.disabled || busy}
                  className={`rf-moveto-item${activeIdx === idx ? " active" : ""}`}
                  onMouseEnter={() => !choice.disabled && setActiveIdx(idx)}
                  onClick={() => void handlePick(choice)}
                >
                  <span className="rf-moveto-item-left">
                    {folderIcon(choice.folder.role)}
                    <span className="rf-moveto-item-name">{choice.label}</span>
                  </span>
                  {!singleAccountMode && choice.accountName && (
                    <span className="rf-moveto-item-acct">{choice.accountName}</span>
                  )}
                </button>
              ))}

              {allChoices.length > 0 && (
                <div className="rf-moveto-group-label">
                  <FolderIcon size={11} />
                  <span>{t("moveTo.allFoldersHeading")}</span>
                </div>
              )}
              {allChoices.map((choice, offset) => {
                const idx = recentChoices.length + offset;
                return (
                  <button
                    key={choice.folder.id}
                    ref={(el) => {
                      itemRefs.current[idx] = el;
                    }}
                    type="button"
                    role="option"
                    aria-selected={activeIdx === idx}
                    disabled={choice.disabled || busy}
                    className={`rf-moveto-item${activeIdx === idx ? " active" : ""}`}
                    onMouseEnter={() => !choice.disabled && setActiveIdx(idx)}
                    onClick={() => void handlePick(choice)}
                  >
                    <span className="rf-moveto-item-left">
                      {folderIcon(choice.folder.role)}
                      <span className="rf-moveto-item-name">{choice.label}</span>
                    </span>
                    <span className="rf-moveto-item-right">
                      {choice.disabled && (
                        <span className="rf-moveto-current-tag">{t("moveTo.currentTag")}</span>
                      )}
                      {!singleAccountMode && choice.accountName && (
                        <span className="rf-moveto-item-acct">{choice.accountName}</span>
                      )}
                    </span>
                  </button>
                );
              })}
            </>
          )}
        </div>

        <div className="rf-moveto-footer mono">
          <span>↑/↓ {t("moveTo.hintNavigate")}</span>
          <span>Enter {t("moveTo.hintMove")}</span>
          <span>Esc {t("common.cancel")}</span>
        </div>
      </div>
    </div>
  );
}
