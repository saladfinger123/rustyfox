import { useCallback, useEffect, useState } from "react";
import {
  Archive,
  Download,
  ExternalLink,
  Eye,
  File,
  FileSpreadsheet,
  FileText,
  Image as ImageIcon,
  Paperclip,
  RefreshCw,
  Search,
} from "lucide-react";
import { toast } from "sonner";
import { api } from "../api";
import { useI18n, type I18nKey } from "../i18n";
import type {
  Account,
  AttachmentCenterItem,
  AttachmentKindFilter,
  AttachmentSortBy,
} from "../types";
import { formatShortDate, formatSize } from "../utils/mail";
import { AttachmentPreviewModal } from "./AttachmentPreviewModal";

interface AttachmentsTabProps {
  accounts: Account[];
  onLocateMessage: (item: AttachmentCenterItem) => void;
}

const KIND_TABS: { id: AttachmentKindFilter; labelKey?: I18nKey; fixedLabel?: string }[] = [
  { id: "all", labelKey: "attach.kindAll" },
  { id: "pdf", fixedLabel: "PDF" },
  { id: "doc", labelKey: "attach.kindDoc" },
  { id: "sheet", labelKey: "attach.kindSheet" },
  { id: "image", labelKey: "attach.kindImage" },
  { id: "archive", labelKey: "attach.kindArchive" },
  { id: "other", labelKey: "attach.kindOther" },
];

const PAGE_LIMIT = 80;

function attachmentIcon(item: AttachmentCenterItem) {
  const lower = `${item.filename} ${item.content_type}`.toLowerCase();
  if (lower.includes("image/") || /\.(png|jpe?g|gif|webp|bmp)$/.test(item.filename.toLowerCase())) {
    return <ImageIcon size={15} />;
  }
  if (/\.(xlsx?|csv|ods)$/.test(item.filename.toLowerCase()) || lower.includes("spreadsheet") || lower.includes("excel")) {
    return <FileSpreadsheet size={15} />;
  }
  if (/\.(zip|rar|7z|tar|gz|tgz)$/.test(item.filename.toLowerCase()) || lower.includes("zip")) {
    return <Archive size={15} />;
  }
  if (/\.(pdf|docx?|txt|md|pptx?|rtf)$/.test(item.filename.toLowerCase()) || lower.includes("pdf")) {
    return <FileText size={15} />;
  }
  return <File size={15} />;
}

export function AttachmentsTab({ accounts, onLocateMessage }: AttachmentsTabProps) {
  const { t } = useI18n();
  const [kind, setKind] = useState<AttachmentKindFilter>("all");
  const [accountId, setAccountId] = useState<string>("");
  const [sortBy, setSortBy] = useState<AttachmentSortBy>("date_desc");
  const [queryInput, setQueryInput] = useState("");
  const [debouncedQuery, setDebouncedQuery] = useState("");
  const [items, setItems] = useState<AttachmentCenterItem[]>([]);
  const [total, setTotal] = useState(0);
  const [hasMore, setHasMore] = useState(false);
  const [loading, setLoading] = useState(false);
  const [loadingMore, setLoadingMore] = useState(false);
  const [previewTarget, setPreviewTarget] = useState<AttachmentCenterItem | null>(null);

  useEffect(() => {
    const t = window.setTimeout(() => setDebouncedQuery(queryInput), 180);
    return () => window.clearTimeout(t);
  }, [queryInput]);

  const loadAttachments = useCallback(
    async (offset = 0, append = false) => {
      if (append) setLoadingMore(true);
      else setLoading(true);
      try {
        const page = await api.listAttachmentsCenter({
          query: debouncedQuery,
          kind,
          accountId: accountId || null,
          sortBy,
          limit: PAGE_LIMIT,
          offset,
        });
        setTotal(page.total);
        setHasMore(page.has_more);
        setItems((prev) => (append ? [...prev, ...page.items] : page.items));
      } catch (err) {
        toast.error(t("attach.loadFailed", { err: String(err) }));
      } finally {
        setLoading(false);
        setLoadingMore(false);
      }
    },
    [debouncedQuery, kind, accountId, sortBy, t],
  );

  useEffect(() => {
    void loadAttachments(0, false);
  }, [loadAttachments]);

  const handleSaveAs = async (item: AttachmentCenterItem) => {
    try {
      const dest = await api.pickSaveAttachmentPath(item.filename);
      if (!dest) return;
      const saved = await api.extractAttachmentToPath(item.message_id, item.part_index, dest);
      toast.success(t("preview.savedTo", { path: saved }));
    } catch (err) {
      toast.error(t("attach.saveAsFailed", { err: String(err) }));
    }
  };

  return (
    <div className="rf-panel-tab" style={{ padding: "14px 18px", overflowY: "auto" }}>
      <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 10, marginBottom: 12 }}>
        <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
          <Paperclip size={16} />
          <h2 style={{ margin: 0, fontSize: 15, fontWeight: 600 }}>{t("attach.title")}</h2>
          <span className="mono tabular" style={{ fontSize: 11.5, color: "var(--ink-tertiary)" }}>
            {t("attach.subtitle", { total })}
          </span>
        </div>
        <button
          type="button"
          className="rf-btn-secondary"
          disabled={loading}
          onClick={() => void loadAttachments(0, false)}
        >
          <RefreshCw size={12} />
          <span>{t("common.refresh")}</span>
        </button>
      </div>

      {/* Category tabs + Search + Account + Sort */}
      <div
        style={{
          display: "flex",
          flexWrap: "wrap",
          alignItems: "center",
          justifyContent: "space-between",
          gap: 10,
          marginBottom: 12,
        }}
      >
        <div style={{ display: "flex", gap: 4, flexWrap: "wrap" }}>
          {KIND_TABS.map((tab) => (
            <button
              key={tab.id}
              type="button"
              className={`rf-chip${kind === tab.id ? " active" : ""}`}
              aria-pressed={kind === tab.id}
              onClick={() => setKind(tab.id)}
            >
              {tab.fixedLabel ?? (tab.labelKey ? t(tab.labelKey) : "")}
            </button>
          ))}
        </div>

        <div style={{ display: "flex", alignItems: "center", gap: 6, flexWrap: "wrap" }}>
          <div style={{ position: "relative", width: 220 }}>
            <Search
              size={12}
              style={{
                position: "absolute",
                left: 8,
                top: "50%",
                transform: "translateY(-50%)",
                color: "var(--ink-tertiary)",
                pointerEvents: "none",
              }}
            />
            <input
              className="rf-input"
              style={{ paddingLeft: 26, width: "100%", height: 28 }}
              value={queryInput}
              onChange={(e) => setQueryInput(e.target.value)}
              placeholder={t("attach.searchPlaceholder")}
            />
          </div>
          <select
            className="rf-input"
            style={{ height: 28, width: 150 }}
            value={accountId}
            onChange={(e) => setAccountId(e.target.value)}
            aria-label={t("attach.filterAccountAria")}
          >
            <option value="">{t("attach.allAccounts")}</option>
            {accounts.map((a) => (
              <option key={a.id} value={a.id}>
                {a.display_name}
              </option>
            ))}
          </select>
          <select
            className="rf-input"
            style={{ height: 28, width: 132 }}
            value={sortBy}
            onChange={(e) => setSortBy(e.target.value as AttachmentSortBy)}
            aria-label={t("attach.sortAria")}
          >
            <option value="date_desc">{t("attach.sortDateDesc")}</option>
            <option value="date_asc">{t("attach.sortDateAsc")}</option>
            <option value="size_desc">{t("attach.sortSizeDesc")}</option>
            <option value="size_asc">{t("attach.sortSizeAsc")}</option>
            <option value="name_asc">{t("attach.sortNameAsc")}</option>
          </select>
        </div>
      </div>

      {loading && items.length === 0 ? (
        <div className="rf-empty-state">{t("attach.scanning")}</div>
      ) : items.length === 0 ? (
        <div className="rf-empty-state">{t("attach.empty")}</div>
      ) : (
        <div className="rf-attach-center-list">
          <div className="rf-attach-center-header">
            <span>{t("attach.colFilename")}</span>
            <span>{t("attach.colMessageSender")}</span>
            <span>{t("attach.colSize")}</span>
            <span>{t("attach.colDate")}</span>
            <span>{t("attach.colActions")}</span>
          </div>
          {items.map((item) => (
            <div key={item.id} className="rf-attach-center-row">
              <div style={{ display: "flex", alignItems: "center", gap: 8, minWidth: 0 }}>
                <span style={{ color: "var(--ink-secondary)", flexShrink: 0 }}>{attachmentIcon(item)}</span>
                <div style={{ minWidth: 0 }}>
                  <div
                    style={{
                      fontSize: 12.5,
                      fontWeight: 500,
                      overflow: "hidden",
                      textOverflow: "ellipsis",
                      whiteSpace: "nowrap",
                    }}
                    title={item.filename}
                  >
                    {item.filename}
                  </div>
                  <div className="mono" style={{ fontSize: 10.5, color: "var(--ink-tertiary)" }}>
                    {item.content_type}
                  </div>
                </div>
              </div>

              <div style={{ minWidth: 0 }}>
                <div
                  style={{
                    fontSize: 12,
                    overflow: "hidden",
                    textOverflow: "ellipsis",
                    whiteSpace: "nowrap",
                  }}
                  title={item.subject}
                >
                  {item.subject || t("common.noSubject")}
                </div>
                <div
                  style={{
                    fontSize: 11,
                    color: "var(--ink-tertiary)",
                    overflow: "hidden",
                    textOverflow: "ellipsis",
                    whiteSpace: "nowrap",
                  }}
                >
                  {item.from_name || item.from_addr}
                </div>
              </div>

              <span className="mono tabular" style={{ fontSize: 11.5, color: "var(--ink-secondary)" }}>
                {formatSize(item.size_bytes)}
              </span>

              <span className="mono tabular" style={{ fontSize: 11.5, color: "var(--ink-tertiary)" }}>
                {formatShortDate(item.date_ts)}
              </span>

              <div style={{ display: "flex", alignItems: "center", gap: 4 }}>
                <button
                  type="button"
                  className="rf-btn-secondary"
                  style={{ height: 24, padding: "0 7px", fontSize: 11 }}
                  onClick={() => setPreviewTarget(item)}
                  title={t("attach.previewTitle")}
                >
                  <Eye size={11} />
                  <span>{t("attach.previewBtn")}</span>
                </button>
                <button
                  type="button"
                  className="rf-btn-secondary"
                  style={{ height: 24, padding: "0 7px", fontSize: 11 }}
                  onClick={() => void handleSaveAs(item)}
                  title={t("preview.saveAsEllipsis")}
                >
                  <Download size={11} />
                  <span>{t("attach.saveAsBtn")}</span>
                </button>
                <button
                  type="button"
                  className="rf-icon-btn"
                  style={{ width: 24, height: 24 }}
                  onClick={() => onLocateMessage(item)}
                  title={t("attach.locateMsg")}
                  aria-label={t("attach.locateMsg")}
                >
                  <ExternalLink size={12} />
                </button>
              </div>
            </div>
          ))}

          {hasMore && (
            <div style={{ display: "flex", justifyContent: "center", padding: "12px 0" }}>
              <button
                type="button"
                className="rf-btn-secondary"
                disabled={loadingMore}
                onClick={() => void loadAttachments(items.length, true)}
              >
                {loadingMore
                  ? t("common.loading")
                  : t("attach.loadMore", { shown: items.length, total })}
              </button>
            </div>
          )}
        </div>
      )}

      <AttachmentPreviewModal
        open={previewTarget !== null}
        messageId={previewTarget?.message_id ?? null}
        partIndex={previewTarget?.part_index ?? null}
        filename={previewTarget?.filename ?? ""}
        onClose={() => setPreviewTarget(null)}
      />
    </div>
  );
}
