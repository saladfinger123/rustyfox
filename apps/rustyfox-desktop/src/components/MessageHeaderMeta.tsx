import { useCallback, useEffect, useId, useMemo, useRef, useState } from "react";
import type React from "react";
import {
  AlertTriangle,
  ChevronDown,
  ChevronRight,
  Cloud,
  Copy,
  Folder as FolderIcon,
  Search,
  Shield,
  X,
} from "lucide-react";
import { toast } from "sonner";
import { api } from "../api";
import { localizeFolderName, useI18n } from "../i18n";
import type { Account, Contact, Folder, MessageHeader, MessageWarning } from "../types";
import {
  dedupeAddresses,
  formatAddressFull,
  formatAddressListCopy,
  formatShortDate,
  formatSize,
  getEmailDomain,
  parseAddressEntry,
  parseAddressList,
  type ParsedAddress,
} from "../utils/mail";
import { useClampedMenuPosition } from "./WorkspaceContextMenus";

export type HeaderAddrRole = "from" | "reply_to" | "to" | "cc";

type AddrMenuState =
  | {
      kind: "addr";
      role: HeaderAddrRole;
      addr: ParsedAddress;
      rowAddrs: ParsedAddress[];
      x: number;
      y: number;
    }
  | {
      kind: "row";
      role: HeaderAddrRole;
      rowAddrs: ParsedAddress[];
      x: number;
      y: number;
    };

export interface SubjectMenuState {
  x: number;
  y: number;
}

function formatDateTimeShort(ts: number): string {
  const d = new Date(ts * 1000);
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

function formatDateTimeFullLocal(ts: number, lang: string): string {
  try {
    return new Date(ts * 1000).toLocaleString(lang, {
      year: "numeric",
      month: "2-digit",
      day: "2-digit",
      weekday: "short",
      hour: "2-digit",
      minute: "2-digit",
      second: "2-digit",
      hour12: false,
    });
  } catch {
    return formatDateTimeShort(ts);
  }
}

function formatDateTimeUtc(ts: number): string {
  const d = new Date(ts * 1000);
  return d.toISOString().replace("T", " ").slice(0, 19) + " UTC";
}

function buildFromAddress(header: MessageHeader): ParsedAddress {
  const rawAddr = header.from_addr.trim();
  const rawName = (header.from_name ?? "").trim();
  if (rawName && rawAddr) {
    return parseAddressEntry(`${rawName} <${rawAddr}>`);
  }
  return parseAddressEntry(rawAddr || rawName);
}

function useMenuDismiss(
  open: boolean,
  menuRef: React.RefObject<HTMLDivElement | null>,
  onDismiss: () => void,
) {
  useEffect(() => {
    if (!open) return;
    const onOutsideMouseDown = (e: MouseEvent) => {
      if (menuRef.current && menuRef.current.contains(e.target as Node)) return;
      onDismiss();
    };
    const onOutsideContextMenu = (e: MouseEvent) => {
      if (menuRef.current && menuRef.current.contains(e.target as Node)) return;
      onDismiss();
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        onDismiss();
      }
    };
    const onScrollCapture = (e: Event) => {
      if (e.target instanceof Element && e.target.closest(".rf-popover-menu")) return;
      onDismiss();
    };
    window.addEventListener("mousedown", onOutsideMouseDown, true);
    window.addEventListener("contextmenu", onOutsideContextMenu, true);
    window.addEventListener("keydown", onKeyDown, true);
    window.addEventListener("blur", onDismiss);
    window.addEventListener("resize", onDismiss);
    window.addEventListener("scroll", onScrollCapture, true);
    return () => {
      window.removeEventListener("mousedown", onOutsideMouseDown, true);
      window.removeEventListener("contextmenu", onOutsideContextMenu, true);
      window.removeEventListener("keydown", onKeyDown, true);
      window.removeEventListener("blur", onDismiss);
      window.removeEventListener("resize", onDismiss);
      window.removeEventListener("scroll", onScrollCapture, true);
    };
  }, [open, menuRef, onDismiss]);
}

function copyText(
  text: string,
  successMsg: string,
  copyFailed: (err: string) => string,
): void {
  if (!navigator.clipboard?.writeText) {
    toast.error(copyFailed("clipboard unavailable"));
    return;
  }
  void navigator.clipboard
    .writeText(text)
    .then(() => toast.success(successMsg))
    .catch((err) => toast.error(copyFailed(String(err))));
}

function truncatePreview(value: string, max = 42): string {
  return value.length > max ? `${value.slice(0, max)}…` : value;
}

interface AddressLinkProps {
  addr: ParsedAddress;
  role: HeaderAddrRole;
  rowAddrs: ParsedAddress[];
  isFrom?: boolean;
  isSelf?: boolean;
  isDup?: boolean;
  isWarn?: boolean;
  isTrusted?: boolean;
  matchState?: "none" | "match" | "dim";
  onMailto: (to: string) => void;
  onOpenAddrMenu: (
    e: React.MouseEvent,
    role: HeaderAddrRole,
    addr: ParsedAddress,
    rowAddrs: ParsedAddress[],
  ) => void;
}

function AddressLink({
  addr,
  role,
  rowAddrs,
  isFrom = false,
  isSelf = false,
  isDup = false,
  isWarn = false,
  isTrusted = false,
  matchState = "none",
  onMailto,
  onOpenAddrMenu,
}: AddressLinkProps) {
  const { t } = useI18n();
  if (!addr.valid) {
    return (
      <span
        className="rf-addr-plain"
        onClick={(e) => e.stopPropagation()}
      >
        {addr.raw}
      </span>
    );
  }
  const hasDistinctName = Boolean(
    addr.name && addr.name.toLowerCase() !== addr.address.toLowerCase(),
  );
  const full = formatAddressFull(addr);
  const tips: string[] = [full];
  if (isWarn) tips.push(t("reading.displayNameSpoofWarn"));
  if (isDup) tips.push(t("reading.dupInToTip"));
  if (isTrusted) tips.push(t("reading.trustedTip"));

  const cls = [
    "rf-addr-link",
    isFrom ? "is-from" : "",
    isDup ? "is-dup" : "",
    isWarn ? "is-warn" : "",
    matchState === "match" ? "is-match" : "",
    matchState === "dim" ? "is-dimmed" : "",
  ]
    .filter(Boolean)
    .join(" ");

  return (
    <a
      href={`mailto:${encodeURIComponent(addr.address)}`}
      className={cls}
      title={tips.join("\n")}
      onClick={(e) => {
        e.preventDefault();
        e.stopPropagation();
        onMailto(addr.address);
      }}
      onContextMenu={(e) => {
        e.preventDefault();
        e.stopPropagation();
        onOpenAddrMenu(e, role, addr, rowAddrs);
      }}
    >
      <span className="rf-addr-name">{hasDistinctName ? addr.name : addr.address}</span>
      {hasDistinctName && (
        <span className="rf-addr-email-muted">&lt;{addr.address}&gt;</span>
      )}
      {isSelf && <span className="rf-hdr-self-badge">{t("reading.meBadge")}</span>}
    </a>
  );
}

export interface MessageHeaderMetaProps {
  header: MessageHeader;
  replyTo?: string | null;
  warnings?: MessageWarning[];
  variant?: "main" | "compact";
  compactRightSlot?: React.ReactNode;
  expanded: boolean;
  onToggleExpanded: () => void;
  accounts?: Account[];
  folders?: Folder[];
  trustedSenders?: string[];
  blockedTrackerCount?: number;
  strokeW: number;
  onMailto: (to: string) => void;
  onReplyOnly?: (targetAddr: string) => void;
  onSearchAddress?: (query: string) => void;
  onOpenContacts?: (query?: string) => void;
  onTrustSender?: (addr: string) => Promise<void> | void;
  onUntrustSender?: (addr: string) => Promise<void> | void;
  onRejectSender?: (header: MessageHeader) => Promise<void> | void;
  onSelectFolder?: (accountId: string, folderId: string) => void;
}

export function MessageHeaderMeta({
  header,
  replyTo = null,
  warnings,
  variant = "main",
  compactRightSlot,
  expanded,
  onToggleExpanded,
  accounts = [],
  folders = [],
  trustedSenders = [],
  blockedTrackerCount = 0,
  strokeW,
  onMailto,
  onReplyOnly,
  onSearchAddress,
  onOpenContacts,
  onTrustSender,
  onUntrustSender,
  onRejectSender,
  onSelectFolder,
}: MessageHeaderMetaProps) {
  const { t, lang } = useI18n();
  const panelId = useId();
  const isCompact = variant === "compact";
  const [filterText, setFilterText] = useState("");
  const [menuState, setMenuState] = useState<AddrMenuState | null>(null);
  const [existingContact, setExistingContact] = useState<Contact | null>(null);
  const contactLookupSeqRef = useRef(0);
  const menuRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    setFilterText("");
    setMenuState(null);
    setExistingContact(null);
  }, [header.id]);

  const dismissMenu = useCallback(() => {
    setMenuState(null);
  }, []);

  useMenuDismiss(menuState !== null, menuRef, dismissMenu);
  const menuPos = useClampedMenuPosition(menuState?.x, menuState?.y, menuRef, dismissMenu);

  const fromAddr = useMemo(
    () => buildFromAddress(header),
    [header.from_name, header.from_addr],
  );
  const replyToAddrs = useMemo(
    () => (replyTo && replyTo.trim() ? parseAddressList(replyTo) : []),
    [replyTo],
  );
  const toAddrs = useMemo(() => parseAddressList(header.to_addrs), [header.to_addrs]);
  const ccAddrs = useMemo(() => parseAddressList(header.cc_addrs), [header.cc_addrs]);

  const toBareSet = useMemo(
    () => new Set(toAddrs.filter((a) => a.valid).map((a) => a.address.toLowerCase())),
    [toAddrs],
  );
  const selfEmails = useMemo(
    () => new Set(accounts.map((a) => a.email.trim().toLowerCase()).filter(Boolean)),
    [accounts],
  );
  const trustedSet = useMemo(
    () => new Set(trustedSenders.map((s) => s.trim().toLowerCase()).filter(Boolean)),
    [trustedSenders],
  );

  const allParties = useMemo(
    () =>
      dedupeAddresses(
        [fromAddr, ...replyToAddrs, ...toAddrs, ...ccAddrs].filter((a) => a.valid),
      ),
    [fromAddr, replyToAddrs, toAddrs, ccAddrs],
  );

  const uniqueRecipientCount = useMemo(
    () => dedupeAddresses([...toAddrs, ...ccAddrs].filter((a) => a.valid)).length,
    [toAddrs, ccAddrs],
  );

  const replyToMismatch = useMemo(() => {
    if (warnings?.some((w) => w.kind === "reply_to_mismatch")) return true;
    if (replyToAddrs.length === 0) return false;
    const fromLower = fromAddr.valid ? fromAddr.address.toLowerCase() : "";
    return replyToAddrs.some(
      (a) => a.valid && a.address.toLowerCase() !== fromLower,
    );
  }, [warnings, replyToAddrs, fromAddr]);

  const displayNameSpoof = useMemo(() => {
    if (warnings?.some((w) => w.kind === "display_name_spoof")) return true;
    if (!fromAddr.valid || !fromAddr.name) return false;
    if (!fromAddr.name.includes("@")) return false;
    return fromAddr.name.trim().toLowerCase() !== fromAddr.address.toLowerCase();
  }, [warnings, fromAddr]);

  const securityLineText = useMemo(() => {
    if (!warnings || warnings.length === 0) return null;
    const parts: string[] = [];
    for (const w of warnings) {
      if (w.kind === "auth_failed") {
        parts.push(t("reading.warnAuthFailed"));
      } else if (w.kind === "lookalike_sender_domain") {
        parts.push(
          t("reading.warnLookalikeDomain", {
            domain: w.subject_value,
            ref: w.reference_value ?? "",
          }),
        );
      }
    }
    return parts.length > 0 ? parts.join(" · ") : null;
  }, [warnings, t]);

  const matchedFolder = useMemo(
    () => folders.find((f) => f.id === header.folder_id) ?? null,
    [folders, header.folder_id],
  );

  const dateTooltip = useMemo(
    () =>
      t("reading.utcTooltip", {
        local: formatDateTimeFullLocal(header.date_ts, lang),
        utc: formatDateTimeUtc(header.date_ts),
      }),
    [header.date_ts, lang, t],
  );

  const normalizedFilter = filterText.trim().toLowerCase();
  const showFilterBox = !isCompact && expanded && uniqueRecipientCount >= 10;

  const getMatchState = useCallback(
    (addr: ParsedAddress): "none" | "match" | "dim" => {
      if (!normalizedFilter || !showFilterBox) return "none";
      const hit =
        addr.address.toLowerCase().includes(normalizedFilter) ||
        addr.name.toLowerCase().includes(normalizedFilter) ||
        addr.domain.toLowerCase().includes(normalizedFilter);
      return hit ? "match" : "dim";
    },
    [normalizedFilter, showFilterBox],
  );

  const filterMatchCount = useMemo(() => {
    if (!normalizedFilter || !showFilterBox) return 0;
    return [...toAddrs, ...ccAddrs].filter(
      (a) =>
        a.address.toLowerCase().includes(normalizedFilter) ||
        a.name.toLowerCase().includes(normalizedFilter) ||
        a.domain.toLowerCase().includes(normalizedFilter),
    ).length;
  }, [normalizedFilter, showFilterBox, toAddrs, ccAddrs]);

  const lookupExistingContact = useCallback((email: string) => {
    const seq = ++contactLookupSeqRef.current;
    setExistingContact(null);
    const target = email.trim().toLowerCase();
    if (!target) return;
    void api
      .listContacts(target)
      .then((list) => {
        if (contactLookupSeqRef.current !== seq) return;
        const hit = Array.isArray(list)
          ? (list.find((c) => c.email.trim().toLowerCase() === target) ?? null)
          : null;
        setExistingContact(hit);
      })
      .catch(() => {
        if (contactLookupSeqRef.current === seq) setExistingContact(null);
      });
  }, []);

  const openAddrMenu = useCallback(
    (
      e: React.MouseEvent,
      role: HeaderAddrRole,
      addr: ParsedAddress,
      rowAddrs: ParsedAddress[],
    ) => {
      setMenuState({ kind: "addr", role, addr, rowAddrs, x: e.clientX, y: e.clientY });
      lookupExistingContact(addr.address);
    },
    [lookupExistingContact],
  );

  const openRowMenu = useCallback(
    (e: React.MouseEvent, role: HeaderAddrRole, rowAddrs: ParsedAddress[]) => {
      e.preventDefault();
      e.stopPropagation();
      setExistingContact(null);
      setMenuState({ kind: "row", role, rowAddrs, x: e.clientX, y: e.clientY });
    },
    [],
  );

  const doCopy = useCallback(
    (value: string, label?: string) => {
      copyText(
        value,
        label ?? t("addrCtx.copied", { value: truncatePreview(value) }),
        (err) => t("addrCtx.copyFailed", { err }),
      );
    },
    [t],
  );

  const handleAddContact = useCallback(
    async (addr: ParsedAddress) => {
      const cleanEmail = addr.address.trim().toLowerCase();
      try {
        const list = await api.listContacts(cleanEmail);
        const hit = Array.isArray(list)
          ? list.find((c) => c.email.trim().toLowerCase() === cleanEmail)
          : undefined;
        if (hit) {
          toast.info(
            t("addrCtx.contactExists", { email: cleanEmail, name: hit.display_name }),
            onOpenContacts
              ? {
                  action: {
                    label: t("addrCtx.contactActionOpen"),
                    onClick: () => onOpenContacts(cleanEmail),
                  },
                }
              : undefined,
          );
          return;
        }
        const savedName = addr.name.trim() || cleanEmail.split("@")[0];
        await api.upsertContact({
          display_name: savedName,
          email: cleanEmail,
          group_name: "",
          notes: "",
        });
        toast.success(
          t("addrCtx.contactAdded", { name: savedName }),
          onOpenContacts
            ? {
                action: {
                  label: t("addrCtx.contactActionOpen"),
                  onClick: () => onOpenContacts(cleanEmail),
                },
              }
            : undefined,
        );
      } catch (err) {
        toast.error(t("addrCtx.contactFailed", { err: String(err) }));
      }
    },
    [onOpenContacts, t],
  );

  // Pick up to 2 leading recipients + self address (if not already included) for compact summary.
  const summaryToPreview = useMemo(() => {
    if (toAddrs.length <= 3) return { items: toAddrs, hiddenCount: 0 };
    const picked: ParsedAddress[] = toAddrs.slice(0, 2);
    const selfInRest = toAddrs
      .slice(2)
      .find((a) => a.valid && selfEmails.has(a.address.toLowerCase()));
    if (selfInRest) picked.push(selfInRest);
    return { items: picked, hiddenCount: Math.max(0, toAddrs.length - picked.length) };
  }, [toAddrs, selfEmails]);

  const summaryCcSelf = useMemo(
    () => ccAddrs.find((a) => a.valid && selfEmails.has(a.address.toLowerCase())) ?? null,
    [ccAddrs, selfEmails],
  );

  const renderAddrRow = (
    role: HeaderAddrRole,
    label: string,
    addrs: ParsedAddress[],
    options?: { warnText?: string; isFrom?: boolean; checkDup?: boolean },
  ) => {
    const useScroll = addrs.length > 8;
    const isFrom = Boolean(options?.isFrom);
    return (
      <>
        <div
          className="rf-hdr-label"
          onContextMenu={(e) => openRowMenu(e, role, addrs)}
        >
          {isFrom ? (
            <button
              type="button"
              className="rf-hdr-label-btn"
              aria-expanded={expanded}
              aria-controls={panelId}
              aria-label={t("reading.headerCollapse")}
              title={t("reading.headerCollapse")}
              onClick={(e) => {
                e.stopPropagation();
                onToggleExpanded();
              }}
            >
              <ChevronDown size={12} strokeWidth={strokeW} />
              <span>{label}</span>
            </button>
          ) : (
            <span>
              {label}
              {addrs.length > 1 ? `(${addrs.length})` : ""}
            </span>
          )}
        </div>
        <div
          className="rf-hdr-row-value"
          onContextMenu={(e) => openRowMenu(e, role, addrs)}
        >
          <div className={`rf-hdr-addrs${useScroll ? " rf-hdr-addrs-scroll" : ""}`}>
            {addrs.map((addr, idx) => {
              const lower = addr.valid ? addr.address.toLowerCase() : "";
              const isSelf = Boolean(lower && selfEmails.has(lower));
              const isDup = Boolean(options?.checkDup && lower && toBareSet.has(lower));
              const isWarn = Boolean(isFrom && displayNameSpoof);
              const isTrusted = Boolean(lower && trustedSet.has(lower));
              return (
                <span key={`${role}_${lower || addr.raw}_${idx}`} style={{ display: "inline-flex", alignItems: "baseline" }}>
                  <AddressLink
                    addr={addr}
                    role={role}
                    rowAddrs={addrs}
                    isFrom={isFrom}
                    isSelf={isSelf}
                    isDup={isDup}
                    isWarn={isWarn}
                    isTrusted={isTrusted}
                    matchState={isFrom ? "none" : getMatchState(addr)}
                    onMailto={onMailto}
                    onOpenAddrMenu={openAddrMenu}
                  />
                  {idx < addrs.length - 1 && <span className="rf-hdr-addr-sep">,</span>}
                </span>
              );
            })}
            {options?.warnText && (
              <span className="rf-hdr-warn-inline" title={options.warnText}>
                <AlertTriangle size={11} strokeWidth={strokeW} />
                <span>{options.warnText}</span>
              </span>
            )}
          </div>
          {addrs.length > 1 && (
            <button
              type="button"
              className="rf-hdr-copy-row"
              title={t("reading.copyRowTip")}
              aria-label={t("reading.copyRowTip")}
              onClick={(e) => {
                e.stopPropagation();
                doCopy(
                  formatAddressListCopy(addrs, ", "),
                  t("addrCtx.copiedCount", { count: addrs.length }),
                );
              }}
            >
              <Copy size={11} strokeWidth={strokeW} />
              <span>{t("reading.copyRowBtn")}</span>
            </button>
          )}
        </div>
      </>
    );
  };

  const activeMenuIsTrusted =
    menuState?.kind === "addr" &&
    menuState.addr.valid &&
    trustedSet.has(menuState.addr.address.toLowerCase());
  const activeMenuIsSelf =
    menuState?.kind === "addr" &&
    menuState.addr.valid &&
    selfEmails.has(menuState.addr.address.toLowerCase());
  const activeMenuHasDistinctName =
    menuState?.kind === "addr" &&
    menuState.addr.valid &&
    Boolean(
      menuState.addr.name &&
        menuState.addr.name.toLowerCase() !== menuState.addr.address.toLowerCase(),
    );

  return (
    <div className={`rf-hdr-meta${isCompact ? " compact" : ""}`}>
      {securityLineText && (
        <div
          role="status"
          style={{
            display: "flex",
            alignItems: "center",
            gap: 6,
            fontSize: 11.5,
            lineHeight: 1.4,
            color: "var(--status-danger)",
            marginBottom: 4,
          }}
        >
          <AlertTriangle size={12} strokeWidth={strokeW} style={{ flexShrink: 0 }} />
          <span>{securityLineText}</span>
        </div>
      )}
      {!expanded ? (
        <div
          className="rf-hdr-summary"
          onClick={onToggleExpanded}
        >
          <div className="rf-hdr-summary-top">
            <div className="rf-hdr-summary-left">
              {isCompact && null}
              <AddressLink
                addr={fromAddr}
                role="from"
                rowAddrs={[fromAddr]}
                isFrom
                isSelf={fromAddr.valid && selfEmails.has(fromAddr.address.toLowerCase())}
                isWarn={displayNameSpoof}
                isTrusted={fromAddr.valid && trustedSet.has(fromAddr.address.toLowerCase())}
                onMailto={onMailto}
                onOpenAddrMenu={openAddrMenu}
              />
              {(replyToMismatch || displayNameSpoof) && (
                <span
                  className="rf-hdr-warn-inline"
                  title={
                    displayNameSpoof
                      ? t("reading.displayNameSpoofWarn")
                      : t("reading.replyToMismatch")
                  }
                >
                  <AlertTriangle size={12} strokeWidth={strokeW} />
                </span>
              )}
              <button
                type="button"
                className="rf-hdr-toggle"
                aria-expanded={false}
                aria-controls={panelId}
                aria-label={t("reading.headerExpand")}
                title={t("reading.headerExpand")}
                onClick={(e) => {
                  e.stopPropagation();
                  onToggleExpanded();
                }}
              >
                <ChevronRight size={13} strokeWidth={strokeW} />
              </button>
            </div>
            {isCompact && compactRightSlot ? (
              <div className="rf-hdr-summary-right">{compactRightSlot}</div>
            ) : !isCompact ? (
              <div className="rf-hdr-summary-right">
                <span className="tabular" title={dateTooltip}>
                  {formatShortDate(header.date_ts, lang)}
                </span>
                {blockedTrackerCount > 0 && (
                  <span
                    className="rf-hdr-sync-pill rf-hdr-tracker-pill"
                    title={t("reading.blockedTrackersTip", { count: blockedTrackerCount })}
                  >
                    <Shield size={11} strokeWidth={strokeW} aria-hidden="true" />
                    <span>{t("reading.blockedTrackersShort", { count: blockedTrackerCount })}</span>
                  </span>
                )}
                {header.imap_uid === null ? (
                  <span className="rf-hdr-sync-pill">{t("reading.localArchiveTag")}</span>
                ) : header.sync_state === "headers_only" ? (
                  <span className="rf-hdr-sync-pill" title={t("reading.headersOnlyTagTip")}>
                    <Cloud size={11} strokeWidth={strokeW} />
                    <span>{t("reading.headersOnlyTag")}</span>
                  </span>
                ) : header.sync_state === "body_only" ? (
                  <span className="rf-hdr-sync-pill" title={t("reading.bodyOnlyTagTip")}>
                    <Cloud size={11} strokeWidth={strokeW} />
                    <span>{t("reading.bodyOnlyTag")}</span>
                  </span>
                ) : null}
              </div>
            ) : null}
          </div>

          {(toAddrs.length > 0 || ccAddrs.length > 0) && (
            <div
              className="rf-hdr-summary-recipients"
              onContextMenu={(e) =>
                openRowMenu(e, toAddrs.length > 0 ? "to" : "cc", toAddrs.length > 0 ? toAddrs : ccAddrs)
              }
            >
              {toAddrs.length > 0 && (
                <>
                  <span>{t("reading.toShort")}</span>
                  {summaryToPreview.items.map((addr, idx) => (
                    <span
                      key={`sum_to_${addr.address || addr.raw}_${idx}`}
                      style={{ display: "inline-flex", alignItems: "baseline" }}
                    >
                      <AddressLink
                        addr={addr}
                        role="to"
                        rowAddrs={toAddrs}
                        isSelf={addr.valid && selfEmails.has(addr.address.toLowerCase())}
                        isTrusted={addr.valid && trustedSet.has(addr.address.toLowerCase())}
                        onMailto={onMailto}
                        onOpenAddrMenu={openAddrMenu}
                      />
                      {idx < summaryToPreview.items.length - 1 && (
                        <span className="rf-hdr-addr-sep">,</span>
                      )}
                    </span>
                  ))}
                  {summaryToPreview.hiddenCount > 0 && (
                    <button
                      type="button"
                      className="rf-hdr-count-btn tabular"
                      onClick={(e) => {
                        e.stopPropagation();
                        onToggleExpanded();
                      }}
                    >
                      {t("reading.andOthers", { count: toAddrs.length })}
                    </button>
                  )}
                </>
              )}
              {ccAddrs.length > 0 && (
                <>
                  {toAddrs.length > 0 && <span className="rf-hdr-addr-sep">·</span>}
                  <span>{t("reading.ccShort")}</span>
                  {summaryCcSelf && (
                    <AddressLink
                      addr={summaryCcSelf}
                      role="cc"
                      rowAddrs={ccAddrs}
                      isSelf
                      isDup={toBareSet.has(summaryCcSelf.address.toLowerCase())}
                      onMailto={onMailto}
                      onOpenAddrMenu={openAddrMenu}
                    />
                  )}
                  <button
                    type="button"
                    className="rf-hdr-count-btn tabular"
                    onClick={(e) => {
                      e.stopPropagation();
                      onToggleExpanded();
                    }}
                  >
                    {t("reading.personCount", { count: ccAddrs.length })}
                  </button>
                </>
              )}
            </div>
          )}
        </div>
      ) : (
        <div id={panelId} className="rf-hdr-grid">
          {renderAddrRow("from", t("reading.fromColon"), [fromAddr], {
            isFrom: true,
            warnText: displayNameSpoof ? t("reading.displayNameSpoofWarn") : undefined,
          })}
          {replyToMismatch &&
            renderAddrRow("reply_to", t("reading.replyToColon"), replyToAddrs, {
              warnText: t("reading.replyToMismatch"),
            })}
          {toAddrs.length > 0 && renderAddrRow("to", t("reading.toColon"), toAddrs)}
          {ccAddrs.length > 0 &&
            renderAddrRow("cc", t("reading.ccColon"), ccAddrs, { checkDup: true })}

          {showFilterBox && (
            <>
              <div className="rf-hdr-label" />
              <div className="rf-hdr-row-value" style={{ alignItems: "center", justifyContent: "flex-start" }}>
                <div className="rf-hdr-filter-wrap">
                  <Search size={11} strokeWidth={strokeW} style={{ color: "var(--ink-tertiary)", flexShrink: 0 }} />
                  <input
                    type="text"
                    className="rf-hdr-filter-input"
                    aria-label={t("reading.filterRecipientsAria")}
                    placeholder={t("reading.filterRecipientsPlaceholder")}
                    value={filterText}
                    onChange={(e) => setFilterText(e.target.value)}
                    onKeyDown={(e) => {
                      if (e.key === "Escape" && filterText) {
                        e.preventDefault();
                        e.stopPropagation();
                        setFilterText("");
                      }
                    }}
                  />
                  {filterText && (
                    <button
                      type="button"
                      className="rf-hdr-filter-clear"
                      aria-label={t("reading.clearRecipientFilter")}
                      onClick={() => setFilterText("")}
                    >
                      <X size={11} />
                    </button>
                  )}
                </div>
                {normalizedFilter && filterMatchCount === 0 && (
                  <span style={{ fontSize: 11, color: "var(--ink-tertiary)" }}>
                    {t("reading.filterRecipientsEmpty")}
                  </span>
                )}
              </div>
            </>
          )}

          {!isCompact && (
            <>
              <div className="rf-hdr-label">{t("reading.dateColon")}</div>
              <div className="rf-hdr-details-row">
                <span className="tabular" title={dateTooltip}>
                  {formatDateTimeFullLocal(header.date_ts, lang)}
                </span>
                {blockedTrackerCount > 0 && (
                  <span
                    className="rf-hdr-sync-pill rf-hdr-tracker-pill"
                    title={t("reading.blockedTrackersTip", { count: blockedTrackerCount })}
                  >
                    <Shield size={11} strokeWidth={strokeW} aria-hidden="true" />
                    <span>{t("reading.blockedTrackersShort", { count: blockedTrackerCount })}</span>
                  </span>
                )}
                {header.size_bytes > 0 && (
                  <span className="tabular" style={{ color: "var(--ink-tertiary)" }}>
                    {formatSize(header.size_bytes)}
                  </span>
                )}
                {matchedFolder && onSelectFolder && (
                  <button
                    type="button"
                    className="rf-hdr-folder-btn"
                    title={t("reading.jumpFolderTip", {
                      name: localizeFolderName(matchedFolder.role, matchedFolder.display_name, lang),
                    })}
                    onClick={() => onSelectFolder(matchedFolder.account_id, matchedFolder.id)}
                  >
                    <FolderIcon size={11} strokeWidth={strokeW} />
                    <span>{localizeFolderName(matchedFolder.role, matchedFolder.display_name, lang)}</span>
                  </button>
                )}
                <span
                  style={{ color: "var(--ink-tertiary)", display: "inline-flex", alignItems: "center", gap: 3 }}
                  title={
                    header.imap_uid === null
                      ? undefined
                      : header.sync_state === "headers_only"
                        ? t("reading.headersOnlyTagTip")
                        : header.sync_state === "body_only"
                          ? t("reading.bodyOnlyTagTip")
                          : undefined
                  }
                >
                  {header.imap_uid === null ? (
                    t("reading.localArchiveTag")
                  ) : header.sync_state === "headers_only" ? (
                    <>
                      <Cloud size={11} strokeWidth={strokeW} />
                      <span>{t("reading.headersOnlyTag")}</span>
                    </>
                  ) : header.sync_state === "body_only" ? (
                    <>
                      <Cloud size={11} strokeWidth={strokeW} />
                      <span>{t("reading.bodyOnlyTag")}</span>
                    </>
                  ) : (
                    t("reading.syncedTag")
                  )}
                </span>
                {header.rfc_message_id && (
                  <button
                    type="button"
                    className="rf-hdr-msgid-btn"
                    title={`${header.rfc_message_id}\n${t("reading.copyMsgIdTip")}`}
                    onClick={() =>
                      doCopy(
                        header.rfc_message_id ?? "",
                        t("addrCtx.copied", { value: truncatePreview(header.rfc_message_id ?? "") }),
                      )
                    }
                  >
                    <span className="rf-hdr-msgid-text">{header.rfc_message_id}</span>
                    <Copy size={10} strokeWidth={strokeW} style={{ flexShrink: 0 }} />
                  </button>
                )}
              </div>
            </>
          )}
        </div>
      )}

      {menuState && (
        <div
          ref={menuRef}
          className="rf-popover-menu rf-addr-popover-menu"
          role="menu"
          style={{ left: menuPos.pos.left, top: menuPos.pos.top }}
          onClick={(e) => e.stopPropagation()}
          onMouseDown={(e) => e.stopPropagation()}
          onContextMenu={(e) => e.preventDefault()}
          onKeyDown={menuPos.handleMenuKeyDown}
        >
          {menuState.kind === "addr" && (
            <>
              <div
                className="rf-popover-header mono"
                title={
                  existingContact?.group_name
                    ? `${formatAddressFull(menuState.addr)} · ${existingContact.group_name}`
                    : formatAddressFull(menuState.addr)
                }
              >
                {formatAddressFull(menuState.addr)}
                {existingContact?.group_name ? ` · ${existingContact.group_name}` : ""}
              </div>

              <button
                type="button"
                role="menuitem"
                className="rf-popover-item"
                onClick={() => {
                  const val = menuState.addr.address;
                  dismissMenu();
                  doCopy(val);
                }}
              >
                <span>{t("addrCtx.copyEmail")}</span>
              </button>

              {activeMenuHasDistinctName && (
                <button
                  type="button"
                  role="menuitem"
                  className="rf-popover-item"
                  onClick={() => {
                    const val = formatAddressFull(menuState.addr);
                    dismissMenu();
                    doCopy(val);
                  }}
                >
                  <span>{t("addrCtx.copyFull")}</span>
                </button>
              )}

              {menuState.addr.domain && (
                <button
                  type="button"
                  role="menuitem"
                  className="rf-popover-item"
                  onClick={() => {
                    const dom = menuState.addr.domain || getEmailDomain(menuState.addr.address);
                    dismissMenu();
                    doCopy(dom);
                  }}
                >
                  <span>{t("addrCtx.copyDomain", { domain: menuState.addr.domain })}</span>
                </button>
              )}
            </>
          )}

          {menuState.rowAddrs.length > (menuState.kind === "addr" ? 1 : 0) && (
            <>
              <button
                type="button"
                role="menuitem"
                className="rf-popover-item"
                onClick={() => {
                  const list = menuState.rowAddrs;
                  dismissMenu();
                  doCopy(
                    formatAddressListCopy(list, ", "),
                    t("addrCtx.copiedCount", { count: list.length }),
                  );
                }}
              >
                <span>{t("addrCtx.copyRowComma", { count: menuState.rowAddrs.length })}</span>
              </button>
              <button
                type="button"
                role="menuitem"
                className="rf-popover-item"
                onClick={() => {
                  const list = menuState.rowAddrs;
                  dismissMenu();
                  doCopy(
                    formatAddressListCopy(list, "; "),
                    t("addrCtx.copiedCount", { count: list.length }),
                  );
                }}
              >
                <span>{t("addrCtx.copyRowSemicolon", { count: menuState.rowAddrs.length })}</span>
              </button>
            </>
          )}

          {allParties.length > 1 && (
            <button
              type="button"
              role="menuitem"
              className="rf-popover-item"
              onClick={() => {
                dismissMenu();
                doCopy(
                  formatAddressListCopy(allParties, ", "),
                  t("addrCtx.copiedCount", { count: allParties.length }),
                );
              }}
            >
              <span>{t("addrCtx.copyAllParties", { count: allParties.length })}</span>
            </button>
          )}

          {menuState.kind === "row" && (
            <>
              <div className="rf-popover-sep" />
              <button
                type="button"
                role="menuitem"
                className="rf-popover-item"
                onClick={() => {
                  dismissMenu();
                  onToggleExpanded();
                }}
              >
                <span>{expanded ? t("reading.headerCollapse") : t("reading.headerExpand")}</span>
              </button>
            </>
          )}

          {menuState.kind === "addr" && (
            <>
              <div className="rf-popover-sep" />
              <button
                type="button"
                role="menuitem"
                className="rf-popover-item"
                onClick={() => {
                  const val = menuState.addr.address;
                  dismissMenu();
                  onMailto(val);
                }}
              >
                <span>{t("addrCtx.composeTo")}</span>
              </button>
              {onReplyOnly && (
                <button
                  type="button"
                  role="menuitem"
                  className="rf-popover-item"
                  onClick={() => {
                    const val = formatAddressFull(menuState.addr);
                    dismissMenu();
                    onReplyOnly(val);
                  }}
                >
                  <span>{t("addrCtx.replyOnly")}</span>
                </button>
              )}

              {onSearchAddress && (
                <>
                  <div className="rf-popover-sep" />
                  <button
                    type="button"
                    role="menuitem"
                    className="rf-popover-item"
                    onClick={() => {
                      const val = menuState.addr.address.toLowerCase();
                      dismissMenu();
                      onSearchAddress(`from:${val}`);
                    }}
                  >
                    <span>{t("addrCtx.findFrom")}</span>
                  </button>
                  <button
                    type="button"
                    role="menuitem"
                    className="rf-popover-item"
                    onClick={() => {
                      const val = menuState.addr.address.toLowerCase();
                      dismissMenu();
                      onSearchAddress(`to:${val}`);
                    }}
                  >
                    <span>{t("addrCtx.findTo")}</span>
                  </button>
                  <button
                    type="button"
                    role="menuitem"
                    className="rf-popover-item"
                    onClick={() => {
                      const val = menuState.addr.address.toLowerCase();
                      dismissMenu();
                      onSearchAddress(`cc:${val}`);
                    }}
                  >
                    <span>{t("addrCtx.findCc")}</span>
                  </button>
                </>
              )}

              <div className="rf-popover-sep" />
              {existingContact && onOpenContacts ? (
                <button
                  type="button"
                  role="menuitem"
                  className="rf-popover-item"
                  onClick={() => {
                    const email = existingContact.email;
                    dismissMenu();
                    onOpenContacts(email);
                  }}
                >
                  <span>{t("addrCtx.viewContact")}</span>
                </button>
              ) : (
                <button
                  type="button"
                  role="menuitem"
                  className="rf-popover-item"
                  onClick={() => {
                    const addr = menuState.addr;
                    dismissMenu();
                    void handleAddContact(addr);
                  }}
                >
                  <span>{t("addrCtx.addContact")}</span>
                </button>
              )}

              {((activeMenuIsTrusted && onUntrustSender) ||
                (!activeMenuIsTrusted && onTrustSender) ||
                (menuState.role === "from" && onRejectSender && !activeMenuIsSelf)) && (
                <>
                  <div className="rf-popover-sep" />
                  {activeMenuIsTrusted && onUntrustSender ? (
                    <button
                      type="button"
                      role="menuitem"
                      className="rf-popover-item"
                      onClick={() => {
                        const val = menuState.addr.address;
                        dismissMenu();
                        void onUntrustSender(val);
                      }}
                    >
                      <span>{t("addrCtx.untrustSender")}</span>
                    </button>
                  ) : !activeMenuIsTrusted && onTrustSender ? (
                    <button
                      type="button"
                      role="menuitem"
                      className="rf-popover-item"
                      onClick={() => {
                        const val = menuState.addr.address;
                        dismissMenu();
                        void onTrustSender(val);
                      }}
                    >
                      <span>{t("addrCtx.trustSender")}</span>
                    </button>
                  ) : null}
                  {menuState.role === "from" && onRejectSender && !activeMenuIsSelf && (
                    <button
                      type="button"
                      role="menuitem"
                      className="rf-popover-item"
                      onClick={() => {
                        dismissMenu();
                        void onRejectSender(header);
                      }}
                    >
                      <span>{t("addrCtx.rejectSender")}</span>
                    </button>
                  )}
                </>
              )}
            </>
          )}
        </div>
      )}
    </div>
  );
}

interface SubjectContextMenuProps {
  menu: SubjectMenuState | null;
  header: MessageHeader;
  onDismiss: () => void;
}

export function SubjectContextMenu({ menu, header, onDismiss }: SubjectContextMenuProps) {
  const { t } = useI18n();
  const menuRef = useRef<HTMLDivElement | null>(null);
  useMenuDismiss(menu !== null, menuRef, onDismiss);
  const pos = useClampedMenuPosition(menu?.x, menu?.y, menuRef, onDismiss);

  if (!menu) return null;

  const doCopy = (value: string) => {
    copyText(
      value,
      t("addrCtx.copied", { value: truncatePreview(value) }),
      (err) => t("addrCtx.copyFailed", { err }),
    );
  };

  return (
    <div
      ref={menuRef}
      className="rf-popover-menu rf-addr-popover-menu"
      role="menu"
      style={{ left: pos.pos.left, top: pos.pos.top }}
      onClick={(e) => e.stopPropagation()}
      onMouseDown={(e) => e.stopPropagation()}
      onContextMenu={(e) => e.preventDefault()}
      onKeyDown={pos.handleMenuKeyDown}
    >
      <button
        type="button"
        role="menuitem"
        className="rf-popover-item"
        onClick={() => {
          onDismiss();
          doCopy(header.subject);
        }}
      >
        <span>{t("addrCtx.copySubject")}</span>
      </button>
      {header.rfc_message_id && (
        <button
          type="button"
          role="menuitem"
          className="rf-popover-item"
          onClick={() => {
            const val = header.rfc_message_id ?? "";
            onDismiss();
            doCopy(val);
          }}
        >
          <span>{t("addrCtx.copyMessageId")}</span>
        </button>
      )}
      {header.eml_rel_path && (
        <button
          type="button"
          role="menuitem"
          className="rf-popover-item"
          onClick={() => {
            const val = header.eml_rel_path;
            onDismiss();
            doCopy(val);
          }}
        >
          <span>{t("addrCtx.copyEmlPath")}</span>
        </button>
      )}
    </div>
  );
}
