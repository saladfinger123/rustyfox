import { forwardRef, useEffect, useImperativeHandle, useMemo, useRef, useState } from "react";
import { X } from "lucide-react";
import { api } from "../api";
import { useI18n } from "../i18n";
import type { ContactSuggestion } from "../types";
import { extractBareEmail, parseEmailList } from "../utils/mail";

export interface RecipientInputHandle {
  /** Synchronously commits any pending typed text and returns the merged comma-separated list. */
  flush: () => string;
  /** Focuses the underlying recipient text input. */
  focus: () => void;
}

interface RecipientInputProps {
  value: string;
  placeholder?: string;
  ariaLabel: string;
  disabled?: boolean;
  onChange: (nextValue: string) => void;
  onFieldFocus?: () => void;
}

const SIMPLE_EMAIL_RE = /^[^\s@]+@[^\s@]+\.[^\s@]+$/;

export function isValidRecipientEntry(entry: string): boolean {
  const bare = extractBareEmail(entry);
  return SIMPLE_EMAIL_RE.test(bare);
}

function formatSuggestionEntry(item: ContactSuggestion): string {
  const name = item.display_name.trim().replace(/[<>",;]/g, "");
  if (!name || name.toLowerCase() === item.email.toLowerCase()) {
    return item.email;
  }
  return `${name} <${item.email}>`;
}

export const RecipientInput = forwardRef<RecipientInputHandle, RecipientInputProps>(function RecipientInput(
  { value, placeholder, ariaLabel, disabled = false, onChange, onFieldFocus },
  ref,
) {
  const { t } = useI18n();
  const [draftText, setDraftText] = useState("");
  const draftTextRef = useRef("");
  const [focused, setFocused] = useState(false);
  const [suggestions, setSuggestions] = useState<ContactSuggestion[]>([]);
  const [highlightIdx, setHighlightIdx] = useState(0);
  const reqSeqRef = useRef(0);
  const suggestionsQueryRef = useRef<string | null>(null);
  const userNavigatedRef = useRef(false);
  const inputRef = useRef<HTMLInputElement | null>(null);
  const wrapperRef = useRef<HTMLDivElement | null>(null);

  const pills = useMemo(() => parseEmailList(value), [value]);
  const pillsRef = useRef(pills);
  pillsRef.current = pills;
  const existingEmails = useMemo(
    () => new Set(pills.map((p) => extractBareEmail(p))),
    [pills],
  );

  const updateDraftText = (next: string) => {
    draftTextRef.current = next;
    userNavigatedRef.current = false;
    suggestionsQueryRef.current = null;
    setSuggestions([]);
    setDraftText(next);
  };

  useEffect(() => {
    if (!focused || disabled) {
      suggestionsQueryRef.current = null;
      setSuggestions([]);
      return;
    }
    const q = draftText.trim();
    const seq = ++reqSeqRef.current;
    const timer = window.setTimeout(() => {
      void api
        .suggestContacts(q, 8 + existingEmails.size)
        .then((items) => {
          if (reqSeqRef.current !== seq) return;
          const filtered = items
            .filter((item) => !existingEmails.has(item.email.toLowerCase()))
            .slice(0, 8);
          suggestionsQueryRef.current = q;
          setSuggestions(filtered);
          setHighlightIdx(0);
        })
        .catch(() => {
          if (reqSeqRef.current === seq) {
            suggestionsQueryRef.current = null;
            setSuggestions([]);
          }
        });
    }, 120);
    return () => window.clearTimeout(timer);
  }, [draftText, focused, disabled, existingEmails]);

  const mergeEntries = (base: string[], raw: string): string[] => {
    const incoming = parseEmailList(raw);
    if (incoming.length === 0) return base;
    const seen = new Set(base.map((p) => extractBareEmail(p)));
    const merged = [...base];
    for (const item of incoming) {
      const bare = extractBareEmail(item);
      if (!seen.has(bare)) {
        seen.add(bare);
        merged.push(item);
      }
    }
    return merged;
  };

  const commitRawEntries = (raw: string): string => {
    const current = pillsRef.current;
    const merged = mergeEntries(current, raw);
    const joined = merged.join(", ");
    if (joined !== current.join(", ")) {
      pillsRef.current = merged;
      onChange(joined);
    }
    return joined;
  };

  useImperativeHandle(
    ref,
    () => ({
      flush: () => {
        const pending = draftTextRef.current;
        if (pending.trim()) {
          const joined = commitRawEntries(pending);
          updateDraftText("");
          setSuggestions([]);
          return joined;
        }
        return pillsRef.current.join(", ");
      },
      focus: () => {
        inputRef.current?.focus();
      },
    }),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [onChange],
  );

  const removePillAt = (idx: number) => {
    const next = pills.filter((_, i) => i !== idx);
    pillsRef.current = next;
    onChange(next.join(", "));
  };

  const pickSuggestion = (item: ContactSuggestion) => {
    commitRawEntries(formatSuggestionEntry(item));
    updateDraftText("");
    setSuggestions([]);
    inputRef.current?.focus();
  };

  return (
    <div
      ref={wrapperRef}
      className="rf-recipient-wrap"
      onClick={() => {
        if (!disabled) inputRef.current?.focus();
      }}
    >
      {pills.map((entry, idx) => {
        const valid = isValidRecipientEntry(entry);
        return (
          <span
            key={`${entry}_${idx}`}
            className={`rf-recipient-pill${valid ? "" : " invalid"}`}
            title={valid ? entry : t("recipient.invalidTitle", { entry })}
            onDoubleClick={(e) => {
              if (disabled) return;
              e.stopPropagation();
              removePillAt(idx);
              updateDraftText(entry);
              inputRef.current?.focus();
            }}
          >
            <span className="rf-recipient-pill-text">{entry}</span>
            <button
              type="button"
              className="rf-recipient-pill-x"
              disabled={disabled}
              aria-label={t("recipient.removeAria", { entry })}
              onClick={(e) => {
                e.stopPropagation();
                removePillAt(idx);
              }}
            >
              <X size={10} />
            </button>
          </span>
        );
      })}
      <input
        ref={inputRef}
        className="rf-recipient-input"
        aria-label={ariaLabel}
        disabled={disabled}
        value={draftText}
        placeholder={pills.length === 0 ? placeholder : ""}
        onFocus={() => {
          setFocused(true);
          onFieldFocus?.();
        }}
        onBlur={(e) => {
          if (!wrapperRef.current?.contains(e.relatedTarget as Node | null)) {
            if (draftTextRef.current.trim()) {
              commitRawEntries(draftTextRef.current);
              updateDraftText("");
            }
            setFocused(false);
            setSuggestions([]);
          }
        }}
        onChange={(e) => {
          const val = e.target.value;
          const nativeEvt = e.nativeEvent as InputEvent | undefined;
          if (nativeEvt?.isComposing) {
            updateDraftText(val);
            return;
          }
          if (/[,;，；\n]/.test(val)) {
            const normalized = val.replace(/\r?\n/g, ";");
            const endsWithSep = /[,;，；]\s*$/.test(normalized);
            const parts = parseEmailList(normalized);
            if (parts.length > 1 || (endsWithSep && parts.length === 1)) {
              const tail = endsWithSep ? "" : (parts.pop() ?? "");
              const head = parts.join(", ");
              if (head.trim()) commitRawEntries(head);
              updateDraftText(tail);
              return;
            }
          }
          updateDraftText(val);
        }}
        onPaste={(e) => {
          const pasted = e.clipboardData.getData("text");
          if (/[,;，；\n]/.test(pasted)) {
            e.preventDefault();
            const pending = draftTextRef.current.trim();
            const merged = (pending ? `${pending}, ${pasted}` : pasted).replace(/\r?\n/g, ";");
            commitRawEntries(merged);
            updateDraftText("");
          }
        }}
        onKeyDown={(e) => {
          if (e.nativeEvent.isComposing || e.keyCode === 229) return;
          if (e.key === "ArrowDown" && suggestions.length > 0) {
            e.preventDefault();
            userNavigatedRef.current = true;
            setHighlightIdx((i) => (i + 1) % suggestions.length);
            return;
          }
          if (e.key === "ArrowUp" && suggestions.length > 0) {
            e.preventDefault();
            userNavigatedRef.current = true;
            setHighlightIdx((i) => (i - 1 + suggestions.length) % suggestions.length);
            return;
          }
          if (e.key === "Escape" && suggestions.length > 0) {
            e.preventDefault();
            e.stopPropagation();
            e.nativeEvent.stopImmediatePropagation?.();
            userNavigatedRef.current = false;
            suggestionsQueryRef.current = null;
            setSuggestions([]);
            return;
          }
          if (e.key === "Enter" && !e.ctrlKey && !e.metaKey) {
            const trimmed = draftTextRef.current.trim();
            const hasFreshSuggestions =
              suggestions.length > 0 && suggestionsQueryRef.current === trimmed;
            const typedCompleteValid = trimmed.length > 0 && isValidRecipientEntry(trimmed);
            if (hasFreshSuggestions && (userNavigatedRef.current || !typedCompleteValid)) {
              e.preventDefault();
              pickSuggestion(suggestions[highlightIdx] ?? suggestions[0]);
              return;
            }
            if (trimmed.length > 0) {
              e.preventDefault();
              commitRawEntries(draftTextRef.current);
              updateDraftText("");
              return;
            }
          }
          if (e.key === "Tab" && !e.ctrlKey && !e.metaKey) {
            const trimmed = draftTextRef.current.trim();
            const hasFreshSuggestions =
              suggestions.length > 0 && suggestionsQueryRef.current === trimmed;
            const typedCompleteValid = trimmed.length > 0 && isValidRecipientEntry(trimmed);
            if (
              hasFreshSuggestions &&
              (userNavigatedRef.current || (!typedCompleteValid && (trimmed.length > 0 || highlightIdx > 0)))
            ) {
              e.preventDefault();
              pickSuggestion(suggestions[highlightIdx] ?? suggestions[0]);
              return;
            }
            if (trimmed.length > 0) {
              // Commit pending entry while letting Tab move focus naturally
              commitRawEntries(draftTextRef.current);
              updateDraftText("");
              return;
            }
          }
          if (e.key === "Backspace" && draftTextRef.current.length === 0 && pills.length > 0) {
            e.preventDefault();
            removePillAt(pills.length - 1);
          }
        }}
      />

      {focused && !disabled && suggestions.length > 0 && (
        <div className="rf-recipient-dropdown" role="listbox" aria-label={t("recipient.suggestionsAria")}>
          {suggestions.map((item, idx) => (
            <button
              key={item.email}
              type="button"
              role="option"
              aria-selected={idx === highlightIdx}
              className={`rf-recipient-option${idx === highlightIdx ? " active" : ""}`}
              onMouseEnter={() => setHighlightIdx(idx)}
              onMouseDown={(e) => {
                e.preventDefault();
                pickSuggestion(item);
              }}
            >
              <div style={{ display: "flex", alignItems: "center", gap: 6, minWidth: 0 }}>
                <strong style={{ fontSize: 12.5, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
                  {item.display_name || item.email}
                </strong>
                {item.group_name && <span className="rf-badge-tag">{item.group_name}</span>}
                {!item.is_saved_contact && (
                  <span style={{ fontSize: 10.5, color: "var(--ink-tertiary)" }}>
                    {t("recipient.historyBadge")}
                  </span>
                )}
              </div>
              <span className="mono" style={{ fontSize: 11.5, color: "var(--ink-secondary)" }}>
                {item.email}
              </span>
            </button>
          ))}
        </div>
      )}
    </div>
  );
});
