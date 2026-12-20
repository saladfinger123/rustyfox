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
import type {
  Account,
  AttachmentCenterItem,
  AttachmentKindFilter,
  AttachmentSortBy,
} from "../types";
import { formatShortDate } from "../utils/mail";
import { AttachmentPreviewModal } from "./AttachmentPreviewModal";

interface AttachmentsTabProps {
  accounts: Account[];
  onLocateMessage: (item: AttachmentCenterItem) => void;
}

const KIND_TABS: { id: AttachmentKindFilter; label: string }[] = [
  { id: "all", label: "全部" },
  { id: "pdf", label: "PDF" },
  { id: "doc", label: "文档" },
  { id: "sheet", label: "表格" },
  { id: "image", label: "图片" },
  { id: "archive", label: "压缩包" },
  { id: "other", label: "其他" },
];

const PAGE_LIMIT = 80;

function formatSize(bytes: number): string {
  if (bytes >= 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  if (bytes >= 1024) return `${Math.round(bytes / 1024)} KB`;
  return `${bytes} B`;
}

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
        toast.error(`加载附件列表失败：${String(err)}`);
      } finally {
        setLoading(false);
        setLoadingMore(false);
      }
    },
    [debouncedQuery, kind, accountId, sortBy],
  );

  useEffect(() => {
    void loadAttachments(0, false);
  }, [loadAttachments]);

  const handleSaveAs = async (item: AttachmentCenterItem) => {
    try {
      const dest = await api.pickSaveAttachmentPath(item.filename);
      if (!dest) return;
      const saved = await api.extractAttachmentToPath(item.message_id, item.part_index, dest);
      toast.success(`已保存附件至 ${saved}`);
    } catch (err) {
      toast.error(`另存附件失败：${String(err)}`);
    }
  };

  return (
    <div className="rf-panel-tab" style={{ padding: "14px 18px", overflowY: "auto" }}>
      <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 10, marginBottom: 12 }}>
        <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
          <Paperclip size={16} />
          <h2 style={{ margin: 0, fontSize: 15, fontWeight: 600 }}>附件管理中心</h2>
          <span className="mono tabular" style={{ fontSize: 11.5, color: "var(--ink-tertiary)" }}>
            共 {total} 个附件（按需从本地 .eml 提取，零重复占用空间）
          </span>
        </div>
        <button
          type="button"
          className="rf-btn-secondary"
          disabled={loading}
          onClick={() => void loadAttachments(0, false)}
        >
          <RefreshCw size={12} />
          <span>刷新</span>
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
              {tab.label}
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
              placeholder="搜索文件名、主题或发件人..."
            />
          </div>
          <select
            className="rf-input"
            style={{ height: 28, width: 150 }}
            value={accountId}
            onChange={(e) => setAccountId(e.target.value)}
            aria-label="按账户筛选附件"
          >
            <option value="">全部账户</option>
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
            aria-label="附件排序方式"
          >
            <option value="date_desc">时间：最新优先</option>
            <option value="date_asc">时间：最早优先</option>
            <option value="size_desc">大小：从大到小</option>
            <option value="size_asc">大小：从小到大</option>
            <option value="name_asc">名称：A → Z</option>
          </select>
        </div>
      </div>

      {loading && items.length === 0 ? (
        <div className="rf-empty-state">正在扫描附件索引...</div>
      ) : items.length === 0 ? (
        <div className="rf-empty-state">未找到符合条件的附件</div>
      ) : (
        <div className="rf-attach-center-list">
          <div className="rf-attach-center-header">
            <span>文件名</span>
            <span>所属邮件与发件人</span>
            <span>大小</span>
            <span>日期</span>
            <span>操作</span>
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
                  {item.subject || "(无主题)"}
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
                  title="应用内预览"
                >
                  <Eye size={11} />
                  <span>预览</span>
                </button>
                <button
                  type="button"
                  className="rf-btn-secondary"
                  style={{ height: 24, padding: "0 7px", fontSize: 11 }}
                  onClick={() => void handleSaveAs(item)}
                  title="另存为…"
                >
                  <Download size={11} />
                  <span>另存为</span>
                </button>
                <button
                  type="button"
                  className="rf-icon-btn"
                  style={{ width: 24, height: 24 }}
                  onClick={() => onLocateMessage(item)}
                  title="定位原邮件"
                  aria-label="定位原邮件"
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
                {loadingMore ? "加载中..." : `加载更多（已显示 ${items.length} / ${total}）`}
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
