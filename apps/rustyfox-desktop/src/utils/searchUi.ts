import type { TranslateFn } from "../i18n";
import type {
  LocalCoverageReason,
  SearchFilterDraft,
  SearchLocalCoverage,
  SearchMatchField,
  SearchWarning,
  SyncTimeWindow,
} from "../types";

export const EMPTY_SEARCH_FILTER_DRAFT: SearchFilterDraft = {
  from: [],
  exclude_from: [],
  to: [],
  cc: [],
  subject: [],
  keywords: [],
  exclude_terms: [],
  after: null,
  before: null,
  folder: null,
  label: null,
  is_unread: null,
  is_starred: null,
  has_attachment: null,
  filenames: [],
  filetypes: [],
  larger: null,
  smaller: null,
};

export interface ActiveFilterChip {
  key: string;
  label: string;
  /** Mutates a cloned SearchFilterDraft to remove just this chip. */
  removeFromDraft: (draft: SearchFilterDraft) => SearchFilterDraft;
}

/**
 * Returns true when the user appears to be mid-typing an operator token
 * (unclosed quote, trailing `op:`, partial date like `after:2026-1`, etc.)
 * so we do not flash warnings before they finish typing.
 */
export function isHalfTypedSearchInput(raw: string): boolean {
  const trimmedEnd = raw.trimEnd();
  if (!trimmedEnd) return false;

  // Unclosed double quote
  let quoteCount = 0;
  for (let i = 0; i < trimmedEnd.length; i += 1) {
    if (trimmedEnd[i] === '"' && (i === 0 || trimmedEnd[i - 1] !== "\\")) {
      quoteCount += 1;
    }
  }
  if (quoteCount % 2 === 1) return true;

  // Inspect only the last whitespace-delimited token
  const lastTok = trimmedEnd.split(/\s+/).pop() ?? "";
  if (!lastTok) return false;

  // Trailing known operator with empty value (e.g. `from:`, `after：`, `larger:`)
  if (/^-?(?:from|to|cc|subject|folder|label|has|is|before|after|filename|filetype|larger|smaller)[:：]$/i.test(lastTok)) {
    return true;
  }

  // Partial date in after:/before: (e.g. `after:2026`, `after:2026-1`, `after:2026/12/`, `after:7`)
  const dateOp = /^(?:after|before)[:：](.+)$/i.exec(lastTok);
  if (dateOp) {
    const v = dateOp[1];
    if (/^\d{1,4}$/.test(v)) return true;
    if (/^\d{4}[-/]\d{0,2}$/.test(v)) return true;
    if (/^\d{4}[-/]\d{1,2}[-/]$/.test(v)) return true;
  }

  // Partial keyword in has: or is:
  const isOp = /^-?is[:：]([a-z]+)$/i.exec(lastTok);
  if (isOp) {
    const v = isOp[1].toLowerCase();
    const candidates = ["unread", "read", "starred", "flagged"];
    if (!candidates.includes(v) && candidates.some((c) => c.startsWith(v))) {
      return true;
    }
  }
  const hasOp = /^-?has[:：]([a-z]+)$/i.exec(lastTok);
  if (hasOp) {
    const v = hasOp[1].toLowerCase();
    if (v !== "attachment" && "attachment".startsWith(v)) {
      return true;
    }
  }

  // Partial size decimal (e.g. `larger:5.`)
  if (/^(?:larger|smaller)[:：]\d+\.$/i.test(lastTok)) {
    return true;
  }

  return false;
}

export function formatSearchWarningMessage(warning: SearchWarning, t: TranslateFn): string {
  const op = (warning.operator ?? "").toLowerCase();
  if (warning.kind === "unsupported_negation") {
    return t("search.warnUnsupportedNegation", { raw: warning.raw });
  }
  if (warning.kind === "unsupported_operator") {
    return t("search.warnUnsupportedOperator", {
      op: warning.operator || warning.raw,
      raw: warning.raw,
    });
  }
  // Invalid value for known operator — give concrete plain-language guidance
  if (!warning.value) {
    return t("search.warnMissingValue", { raw: warning.raw });
  }
  if (op === "after" || op === "before") {
    return t("search.warnInvalidDate", { raw: warning.raw });
  }
  if (op === "larger" || op === "smaller") {
    return t("search.warnInvalidSize", { raw: warning.raw });
  }
  if (op === "is") {
    return t("search.warnInvalidStatus", { raw: warning.raw });
  }
  if (op === "has") {
    return t("search.warnInvalidHas", { raw: warning.raw });
  }
  if (op === "filetype") {
    return t("search.warnInvalidFiletype", { raw: warning.raw });
  }
  return t("search.warnInvalidGeneric", { raw: warning.raw });
}

export function filetypeDisplayLabel(ft: string, t: TranslateFn): string {
  switch (ft.toLowerCase()) {
    case "pdf":
      return "PDF";
    case "word":
      return "Word";
    case "excel":
      return "Excel";
    case "ppt":
      return "PPT";
    case "image":
      return t("search.ftImage");
    case "archive":
      return t("search.ftArchive");
    case "document":
      return t("search.ftDocument");
    default:
      return `.${ft.toLowerCase()}`;
  }
}

export function dateValueDisplayLabel(val: string, t: TranslateFn): string {
  const m = /^(\d+)([dwmy])$/i.exec(val.trim());
  if (!m) return val;
  const n = Number(m[1]);
  const unit = m[2].toLowerCase();
  if (unit === "d") return t("search.relDays", { count: n });
  if (unit === "w") return t("search.relWeeks", { count: n });
  if (unit === "m") return t("search.relMonths", { count: n });
  return t("search.relYears", { count: n });
}

/**
 * Build removable condition chips for the compact search strip.
 * Deliberately excludes `is_unread === true`, `has_attachment === true`, and `is_starred === true`
 * because those three are already represented by the synchronized quick-toggle pills in the same strip.
 */
export function buildActiveFilterChips(
  draft: SearchFilterDraft,
  t: TranslateFn,
): ActiveFilterChip[] {
  const chips: ActiveFilterChip[] = [];

  draft.from.forEach((v, idx) => {
    chips.push({
      key: `from:${idx}:${v}`,
      label: t("search.chipFrom", { val: v }),
      removeFromDraft: (d) => ({ ...d, from: d.from.filter((_, i) => i !== idx) }),
    });
  });

  draft.exclude_from.forEach((v, idx) => {
    chips.push({
      key: `exfrom:${idx}:${v}`,
      label: t("search.chipExcludeFrom", { val: v }),
      removeFromDraft: (d) => ({
        ...d,
        exclude_from: d.exclude_from.filter((_, i) => i !== idx),
      }),
    });
  });

  draft.to.forEach((v, idx) => {
    chips.push({
      key: `to:${idx}:${v}`,
      label: t("search.chipTo", { val: v }),
      removeFromDraft: (d) => ({ ...d, to: d.to.filter((_, i) => i !== idx) }),
    });
  });

  draft.cc.forEach((v, idx) => {
    chips.push({
      key: `cc:${idx}:${v}`,
      label: t("search.chipCc", { val: v }),
      removeFromDraft: (d) => ({ ...d, cc: d.cc.filter((_, i) => i !== idx) }),
    });
  });

  draft.subject.forEach((v, idx) => {
    chips.push({
      key: `subj:${idx}:${v}`,
      label: t("search.chipSubject", { val: v }),
      removeFromDraft: (d) => ({ ...d, subject: d.subject.filter((_, i) => i !== idx) }),
    });
  });

  if (draft.after) {
    const val = draft.after;
    const isRel = /^\d+[dwmy]$/i.test(val);
    chips.push({
      key: `after:${val}`,
      label: isRel
        ? t("search.chipRecent", { val: dateValueDisplayLabel(val, t) })
        : t("search.chipAfter", { val }),
      removeFromDraft: (d) => ({ ...d, after: null }),
    });
  }

  if (draft.before) {
    const val = draft.before;
    const isRel = /^\d+[dwmy]$/i.test(val);
    chips.push({
      key: `before:${val}`,
      label: isRel
        ? t("search.chipOlderThan", { val: dateValueDisplayLabel(val, t) })
        : t("search.chipBefore", { val }),
      removeFromDraft: (d) => ({ ...d, before: null }),
    });
  }

  if (draft.folder) {
    chips.push({
      key: `folder:${draft.folder}`,
      label: t("search.chipFolder", { val: draft.folder }),
      removeFromDraft: (d) => ({ ...d, folder: null }),
    });
  }

  if (draft.label) {
    chips.push({
      key: `label:${draft.label}`,
      label: t("search.chipLabel", { val: draft.label }),
      removeFromDraft: (d) => ({ ...d, label: null }),
    });
  }

  if (draft.is_unread === false) {
    chips.push({
      key: "is:read",
      label: t("search.chipReadOnly"),
      removeFromDraft: (d) => ({ ...d, is_unread: null }),
    });
  }

  if (draft.is_starred === false) {
    chips.push({
      key: "-is:starred",
      label: t("search.chipUnstarred"),
      removeFromDraft: (d) => ({ ...d, is_starred: null }),
    });
  }

  if (draft.has_attachment === false) {
    chips.push({
      key: "-has:attachment",
      label: t("search.chipNoAttach"),
      removeFromDraft: (d) => ({ ...d, has_attachment: null }),
    });
  }

  draft.filenames.forEach((v, idx) => {
    chips.push({
      key: `fname:${idx}:${v}`,
      label: t("search.chipFilename", { val: v }),
      removeFromDraft: (d) => ({ ...d, filenames: d.filenames.filter((_, i) => i !== idx) }),
    });
  });

  draft.filetypes.forEach((v, idx) => {
    chips.push({
      key: `ft:${idx}:${v}`,
      label: t("search.chipFiletype", { val: filetypeDisplayLabel(v, t) }),
      removeFromDraft: (d) => ({ ...d, filetypes: d.filetypes.filter((_, i) => i !== idx) }),
    });
  });

  if (draft.larger) {
    chips.push({
      key: `larger:${draft.larger}`,
      label: t("search.chipLarger", { val: draft.larger }),
      removeFromDraft: (d) => ({ ...d, larger: null }),
    });
  }

  if (draft.smaller) {
    chips.push({
      key: `smaller:${draft.smaller}`,
      label: t("search.chipSmaller", { val: draft.smaller }),
      removeFromDraft: (d) => ({ ...d, smaller: null }),
    });
  }

  draft.exclude_terms.forEach((v, idx) => {
    chips.push({
      key: `ex:${idx}:${v}`,
      label: t("search.chipExclude", { val: v }),
      removeFromDraft: (d) => ({
        ...d,
        exclude_terms: d.exclude_terms.filter((_, i) => i !== idx),
      }),
    });
  });

  return chips;
}

export function countStructuredFilters(draft: SearchFilterDraft): number {
  let n = 0;
  n += draft.from.length + draft.exclude_from.length + draft.to.length + draft.cc.length;
  n += draft.subject.length + draft.exclude_terms.length;
  n += draft.filenames.length + draft.filetypes.length;
  if (draft.after) n += 1;
  if (draft.before) n += 1;
  if (draft.folder) n += 1;
  if (draft.label) n += 1;
  if (draft.is_unread !== null) n += 1;
  if (draft.is_starred !== null) n += 1;
  if (draft.has_attachment !== null) n += 1;
  if (draft.larger) n += 1;
  if (draft.smaller) n += 1;
  return n;
}

export function countMoreSectionFilters(draft: SearchFilterDraft): number {
  let n = 0;
  n += draft.to.length + draft.cc.length + draft.exclude_terms.length + draft.exclude_from.length;
  n += draft.filenames.length;
  if (draft.label) n += 1;
  if (draft.larger) n += 1;
  if (draft.smaller) n += 1;
  // Custom absolute dates or non-preset relative dates
  if (draft.after && draft.after !== "7d" && draft.after !== "30d") n += 1;
  if (draft.before) n += 1;
  // Custom extensions outside the 6 quick categories
  const quickCats = new Set(["pdf", "word", "excel", "ppt", "image", "archive"]);
  n += draft.filetypes.filter((ft) => !quickCats.has(ft.toLowerCase())).length;
  return n;
}

/** Estimate rendered pill width (px) when a chip is not currently mounted/measured. */
export function estimateFilterChipWidth(label: string): number {
  let textWidth = 0;
  for (const ch of label) {
    textWidth += ch.charCodeAt(0) > 0x7f ? 11.5 : 6.6;
  }
  return Math.min(186, Math.ceil(textWidth + 32));
}

/**
 * Compute how many leading extra chips fit within `maxRows` alongside the fixed
 * quick-toggle pills (`leadingWidths`), keeping the `+N` button and `clear` button
 * inside the last row when overflowing.
 */
export function computeVisibleExtraChipCount(
  containerWidth: number,
  leadingWidths: number[],
  extraWidths: number[],
  clearWidth: number,
  moreWidth: number,
  gap = 6,
  maxRows = 2,
): number {
  if (extraWidths.length === 0 || containerWidth <= 0) {
    return extraWidths.length;
  }

  const fitsSequence = (widths: number[]): boolean => {
    let row = 1;
    let x = 0;
    for (const rawW of widths) {
      const w = Math.min(rawW, containerWidth);
      if (x === 0) {
        x = w;
      } else if (x + gap + w <= containerWidth + 0.5) {
        x += gap + w;
      } else {
        row += 1;
        if (row > maxRows) return false;
        x = w;
      }
    }
    return true;
  };

  if (fitsSequence([...leadingWidths, ...extraWidths, clearWidth])) {
    return extraWidths.length;
  }

  for (let k = extraWidths.length - 1; k >= 0; k -= 1) {
    if (fitsSequence([...leadingWidths, ...extraWidths.slice(0, k), moreWidth, clearWidth])) {
      return k;
    }
  }
  return 0;
}

export function matchFieldBadgeLabel(field: SearchMatchField, t: TranslateFn): string | null {
  switch (field) {
    case "body":
      return null;
    case "subject":
      return t("search.matchSubject");
    case "from":
      return t("search.matchFrom");
    case "to":
      return t("search.matchTo");
    case "cc":
      return t("search.matchCc");
    case "attachment":
      return t("search.matchAttachment");
  }
}

function timeWindowPlainLabel(win: SyncTimeWindow | null, t: TranslateFn): string {
  switch (win) {
    case "days7":
      return t("search.covWinDays", { count: 7 });
    case "days30":
      return t("search.covWinDays", { count: 30 });
    case "days90":
      return t("search.covWinDays", { count: 90 });
    case "days180":
      return t("search.covWinDays", { count: 180 });
    case "days365":
      return t("search.covWinDays", { count: 365 });
    case "since_date":
      return t("search.covWinSinceDate");
    case "new_only":
      return t("search.covWinNewOnly");
    default:
      return t("search.covWinLimited");
  }
}

export function formatLocalCoverageReasons(
  cov: SearchLocalCoverage,
  t: TranslateFn,
): string[] {
  const out: string[] = [];
  for (const r of cov.reasons as LocalCoverageReason[]) {
    switch (r) {
      case "time_window_limited":
        out.push(timeWindowPlainLabel(cov.limited_time_window, t));
        break;
      case "headers_only_messages":
        out.push(
          cov.headers_only_count > 0
            ? t("search.covHeadersOnlyCount", { count: cov.headers_only_count })
            : t("search.covHeadersOnlyPolicy"),
        );
        break;
      case "incomplete_folder_sync":
        out.push(
          cov.incomplete_folder_count > 0
            ? t("search.covIncompleteFoldersCount", { count: cov.incomplete_folder_count })
            : t("search.covIncompleteFolders"),
        );
        break;
      case "excluded_folders":
        out.push(t("search.covExcludedFolders"));
        break;
      case "retention_pruning":
        out.push(t("search.covRetentionPruning"));
        break;
      case "never_synced":
        out.push(t("search.covNeverSynced"));
        break;
    }
  }
  return out;
}
